use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;

use css::{self, Stylesheet};
use dom::{Node, NodeKind};
use font::Fonts;
use html;
use image::Images;
use js::{HistoryEntry, HttpRequest, Navigation, QueuedScript, Runtime};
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
    sheet_keys: Vec<String>,
    sheet_cache: HashMap<String, Rc<Stylesheet>>,
    images: Images,
    script: Runtime,
    navigation: Option<Request>,
    session_urls: Vec<Url>,
    left_entry: Option<Url>,
    traversal: Option<i32>,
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
            styler: Styler::new(Vec::new()),
            sheet_keys: Vec::new(),
            sheet_cache: HashMap::new(),
            images: Images::new(&response.url),
            url: response.url.clone(),
            document: document,
            script: script,
            navigation: None,
            session_urls: vec![response.url.clone()],
            left_entry: None,
            traversal: None,
            finished_requests: finished_requests,
            request_sender: request_sender,
            pending_requests: 0,
            has_focused_field: false,
            page: Page::blank(),
        };
        tab.settle();
        tab.refresh_resources();
        tab.relayout(fonts, width, height);
        tab.script.ready();
        tab.script.tick();
        tab.settle_and_relayout(fonts, width, height);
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

    fn record_history_entry(&mut self, entry: HistoryEntry) {
        let url = match self.url.join(&entry.url) {
            Ok(url) => url,
            Err(_) => return,
        };
        if !entry.is_replacement {
            self.left_entry = Some(self.url.clone());
        }
        self.script.set_url(&url);
        self.script.remember_state(&url);
        self.session_urls.push(url.clone());
        self.url = url;
    }

    pub fn take_left_entry(&mut self) -> Option<Url> {
        self.left_entry.take()
    }

    pub fn take_traversal(&mut self) -> Option<i32> {
        self.traversal.take()
    }

    pub fn pop_state(&mut self, url: &Url, fonts: &Fonts, width: f32, height: f32) -> bool {
        if !self.session_urls.contains(url) {
            return false;
        }
        self.script.pop_state(url);
        self.url = url.clone();
        self.settle_and_relayout(fonts, width, height);
        true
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

    pub fn go_to_fragment(&mut self, url: Url) -> Option<f32> {
        self.script.set_url(&url);
        self.script.dispatch_window_event("hashchange");
        self.url = url;
        self.settle();
        self.fragment_top()
    }

    pub fn fragment_top(&self) -> Option<f32> {
        let fragment = match self.url.fragment {
            Some(ref fragment) => fragment,
            None => return None,
        };
        find_anchor(&self.document, fragment).and_then(|node_id| self.page.content.node_top(node_id))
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
        self.page = {
            let styled = self.styler.style(&self.document);
            layout::layout(&styled, fonts, &self.images, width, height)
        };
        self.script.set_layout(&self.page, width, height);
    }

    pub fn scrolled(&mut self, scroll_y: f32, fonts: &Fonts, width: f32, height: f32) {
        self.script.set_scroll(scroll_y);
        self.settle_and_relayout(fonts, width, height);
    }

    pub fn take_scroll_request(&self) -> Option<f32> {
        self.script.take_scroll_request()
    }

    fn settle(&mut self) -> bool {
        run_queued_scripts(&self.script, &self.url);
        for request in self.script.take_requests() {
            self.start_request(request);
        }
        if let Some(navigation) = self.script.take_navigation() {
            self.navigation = self.navigation_request(navigation);
        }
        if let Some(entry) = self.script.take_history_entry() {
            self.record_history_entry(entry);
        }
        if let Some(step) = self.script.take_traversal() {
            self.traversal = Some(step);
        }
        match self.script.take_changes() {
            Some(document) => {
                self.title = document.find_element("title")
                    .map(|title| title.text_content().trim().to_string())
                    .unwrap_or(self.url.to_string());
                self.document = document;
                self.refresh_resources();
                true
            }
            None => false,
        }
    }

    fn refresh_resources(&mut self) {
        self.images.fetch_missing(&self.document);
        let sources = stylesheet_sources(&self.document, &self.url);
        let keys: Vec<String> = sources.iter().map(SheetSource::key).collect();
        if keys == self.sheet_keys {
            return;
        }
        for source in sources {
            let key = source.key();
            if !self.sheet_cache.contains_key(&key) {
                self.sheet_cache.insert(key, Rc::new(source.load()));
            }
        }
        self.styler = Styler::new(keys.iter().map(|key| self.sheet_cache[key].clone()).collect());
        self.sheet_keys = keys;
    }
}

enum SheetSource {
    Embedded(String),
    Linked(Url),
}

impl SheetSource {
    fn key(&self) -> String {
        match *self {
            SheetSource::Embedded(ref text) => format!("style:{}", text),
            SheetSource::Linked(ref url) => url.to_string(),
        }
    }

    fn load(&self) -> Stylesheet {
        match *self {
            SheetSource::Embedded(ref text) => css::parse(text),
            SheetSource::Linked(ref url) => {
                net::fetch(url).map(|response| css::parse(&response.text())).unwrap_or(Stylesheet::default())
            }
        }
    }
}

fn stylesheet_sources(document: &Node, base: &Url) -> Vec<SheetSource> {
    let mut sources = Vec::new();
    collect_stylesheet_sources(document, base, &mut sources);
    sources
}

fn collect_stylesheet_sources(node: &Node, base: &Url, sources: &mut Vec<SheetSource>) {
    if let NodeKind::Element(ref element) = node.kind {
        match &element.tag[..] {
            "style" => sources.push(SheetSource::Embedded(node.text_content())),
            "link" => {
                let is_stylesheet = element.attributes
                    .get("rel")
                    .map_or(false, |rel| rel.to_lowercase().contains("stylesheet"));
                let url = element.attributes.get("href").and_then(|href| base.join(href).ok());
                if let (true, Some(url)) = (is_stylesheet, url) {
                    sources.push(SheetSource::Linked(url));
                }
            }
            _ => {}
        }
    }
    for child in &node.children {
        collect_stylesheet_sources(child, base, sources);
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

fn find_anchor(node: &Node, fragment: &str) -> Option<usize> {
    if let NodeKind::Element(ref element) = node.kind {
        let is_named_anchor = element.tag == "a" && element.attributes.get("name").map_or(false, |name| name == fragment);
        if element.id().map_or(false, |id| id == fragment) || is_named_anchor {
            return element.attributes.get("data-snag-id").and_then(|id| id.parse().ok());
        }
    }
    node.children.iter().filter_map(|child| find_anchor(child, fragment)).next()
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::fs::File;
    use std::io::Write;

    use super::Tab;
    use font::Fonts;
    use net::Request;
    use url::Url;

    #[test]
    fn finds_the_top_of_a_fragment_target() {
        let path = env::temp_dir().join("snag-fragment-test.html");
        File::create(&path)
            .unwrap()
            .write_all(b"<body><div style='height: 2000px'></div><h2 id=history>History</h2></body>")
            .unwrap();
        let url = Url::parse(&format!("file://{}#history", path.display())).unwrap();
        let tab = Tab::load(&Request::get(&url), &Fonts::new(), 800.0, 600.0).unwrap();
        assert!(tab.fragment_top().unwrap() >= 2000.0);
    }
}
