use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;

use css::{self, Stylesheet};
use dom::{Node, NodeKind};
use font::Fonts;
use html;
use image::Images;
use js::{HttpRequest, Navigation, QueuedScript, Runtime};
use layout::{self, Page};
use net::{self, Request, Response};
use style::Styler;
use url::Url;

const MAX_SCRIPT_ROUNDS: usize = 32;
const FORM_CONTENT_TYPE: &'static str = "application/x-www-form-urlencoded";

pub struct Tab {
    pub url: Url,
    pub title: String,
    document: Node,
    styler: Styler,
    images: Images,
    script: Runtime,
    navigation: Option<Request>,
    finished_requests: Receiver<(usize, Result<Response, String>)>,
    request_sender: Sender<(usize, Result<Response, String>)>,
    pending_requests: usize,
    has_focused_field: bool,
    pub page: Page,
}

impl Tab {
    pub fn load(request: &Request, fonts: &Fonts, width: f32, height: f32) -> Result<Tab, String> {
        let response = try!(net::send(request.clone()));
        let document = html::parse(&response.text());
        let script = Runtime::new();
        script.load(&document, &response.url);
        let (request_sender, finished_requests) = channel();
        let mut tab = Tab {
            title: response.url.to_string(),
            styler: Styler::new(stylesheets(&document, &response.url)),
            images: Images::fetch_all(&document, &response.url),
            url: response.url,
            document: document,
            script: script,
            navigation: None,
            finished_requests: finished_requests,
            request_sender: request_sender,
            pending_requests: 0,
            has_focused_field: false,
            page: Page::blank(),
        };
        tab.settle();
        tab.script.ready();
        tab.script.tick();
        tab.settle();
        tab.relayout(fonts, width, height);
        Ok(tab)
    }

    pub fn click(&mut self, node_id: usize, fonts: &Fonts, width: f32, height: f32) -> bool {
        let is_prevented = self.script.click(node_id);
        self.has_focused_field = self.script.has_focused_field();
        self.settle_and_relayout(fonts, width, height);
        is_prevented
    }

    pub fn has_focused_field(&self) -> bool {
        self.has_focused_field
    }

    pub fn type_text(&mut self, text: &str, fonts: &Fonts, width: f32, height: f32) {
        self.script.type_text(text);
        self.settle_and_relayout(fonts, width, height);
    }

    pub fn press_key(&mut self, key: &str, fonts: &Fonts, width: f32, height: f32) {
        self.script.press_key(key);
        self.has_focused_field = self.script.has_focused_field();
        self.settle_and_relayout(fonts, width, height);
    }

    fn settle_and_relayout(&mut self, fonts: &Fonts, width: f32, height: f32) {
        if self.settle() {
            self.relayout(fonts, width, height);
        }
    }

    pub fn tick(&mut self, fonts: &Fonts, width: f32, height: f32) -> bool {
        while let Ok((id, outcome)) = self.finished_requests.try_recv() {
            self.pending_requests -= 1;
            match outcome {
                Ok(response) => self.script.finish_request(id, &response),
                Err(_) => self.script.fail_request(id),
            }
        }
        self.script.tick();
        let has_changed = self.settle();
        if has_changed {
            self.relayout(fonts, width, height);
        }
        has_changed
    }

    pub fn take_navigation(&mut self) -> Option<Request> {
        self.navigation.take()
    }

    fn navigation_request(&self, navigation: Navigation) -> Option<Request> {
        let url = match self.url.join(&navigation.url) {
            Ok(url) => url,
            Err(_) => return None,
        };
        let mut request = Request::get(&url);
        if let Some(body) = navigation.post_body {
            request.method = "POST".to_string();
            request.headers.push(("Content-Type".to_string(), FORM_CONTENT_TYPE.to_string()));
            request.body = body.into_bytes();
        }
        Some(request)
    }

    pub fn is_waiting_for_requests(&self) -> bool {
        self.pending_requests > 0
    }

    fn start_request(&mut self, request: HttpRequest) {
        self.pending_requests += 1;
        let url = match self.url.join(&request.url) {
            Ok(url) => url,
            Err(error) => {
                let _ = self.request_sender.send((request.id, Err(error)));
                return;
            }
        };
        let outgoing = Request {
            method: request.method,
            url: url,
            headers: request.headers,
            body: request.body.into_bytes(),
        };
        let sender = self.request_sender.clone();
        let id = request.id;
        thread::spawn(move || {
            let _ = sender.send((id, net::send(outgoing)));
        });
    }

    pub fn relayout(&mut self, fonts: &Fonts, width: f32, height: f32) {
        let styled = self.styler.style(&self.document);
        self.page = layout::layout(&styled, fonts, &self.images, width, height);
    }

    fn settle(&mut self) -> bool {
        run_queued_scripts(&self.script, &self.url);
        for request in self.script.take_requests() {
            self.start_request(request);
        }
        if let Some(navigation) = self.script.take_navigation() {
            self.navigation = self.navigation_request(navigation);
        }
        if let Some(pushed) = self.script.take_pushed_url() {
            if let Ok(url) = self.url.join(&pushed) {
                self.script.set_url(&url);
                self.url = url;
            }
        }
        match self.script.take_changes() {
            Some(document) => {
                self.title = document.find_element("title")
                    .map(|title| title.text_content().trim().to_string())
                    .unwrap_or(self.url.to_string());
                self.document = document;
                true
            }
            None => false,
        }
    }
}

fn stylesheets(document: &Node, base: &Url) -> Vec<Stylesheet> {
    let mut sheets = Vec::new();
    collect_stylesheets(document, base, &mut sheets);
    sheets
}

fn collect_stylesheets(node: &Node, base: &Url, sheets: &mut Vec<Stylesheet>) {
    if let NodeKind::Element(ref element) = node.kind {
        match &element.tag[..] {
            "style" => sheets.push(css::parse(&node.text_content())),
            "link" => {
                let is_stylesheet = element.attributes
                    .get("rel")
                    .map_or(false, |rel| rel.to_lowercase().contains("stylesheet"));
                let href = element.attributes.get("href");
                if let (true, Some(href)) = (is_stylesheet, href) {
                    let fetched = base.join(href).and_then(|url| net::fetch(&url));
                    if let Ok(response) = fetched {
                        sheets.push(css::parse(&response.text()));
                    }
                }
            }
            _ => {}
        }
    }
    for child in &node.children {
        collect_stylesheets(child, base, sheets);
    }
}

fn run_queued_scripts(script: &Runtime, base: &Url) {
    for _ in 0..MAX_SCRIPT_ROUNDS {
        let queued = script.take_queued_scripts();
        if queued.is_empty() {
            return;
        }
        for request in &queued {
            run_queued_script(script, base, request);
        }
    }
}

fn run_queued_script(script: &Runtime, base: &Url, request: &QueuedScript) {
    let source = match request.source {
        Some(ref source) => base.join(source).and_then(|url| net::fetch(&url)),
        None => {
            script.run_queued(request, &base.to_string(), &request.text);
            return;
        }
    };
    match source {
        Ok(response) => script.run_queued(request, &response.url.to_string(), &response.text()),
        Err(_) => script.fail_queued(request),
    }
}
