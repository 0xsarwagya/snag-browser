use css::{self, Stylesheet};
use dom::{Node, NodeKind};
use font::Fonts;
use html;
use image::Images;
use js::Runtime;
use layout::{self, Page};
use net;
use style::Styler;
use url::Url;

pub struct Tab {
    pub url: Url,
    pub title: String,
    document: Node,
    styler: Styler,
    images: Images,
    script: Runtime,
    pub page: Page,
}

impl Tab {
    pub fn load(url: &Url, fonts: &Fonts, width: f32, height: f32) -> Result<Tab, String> {
        let response = try!(net::fetch(url));
        let parsed = html::parse(&response.text());
        let sheets = stylesheets(&parsed, &response.url);
        let images = Images::fetch_all(&parsed, &response.url);
        let script = Runtime::new();
        script.load(&parsed, &response.url);
        for (source_url, source) in scripts(&parsed, &response.url) {
            script.run(&source, &source_url);
        }
        script.ready();
        script.tick();
        let document = script.take_changes().unwrap_or(parsed);
        let title = document.find_element("title")
            .map(|title| title.text_content().trim().to_string())
            .unwrap_or(response.url.to_string());
        let styler = Styler::new(sheets);
        let page = {
            let styled = styler.style(&document);
            layout::layout(&styled, fonts, &images, width, height)
        };
        Ok(Tab {
            url: response.url,
            title: title,
            document: document,
            styler: styler,
            images: images,
            script: script,
            page: page,
        })
    }

    pub fn click(&mut self, node_id: usize, fonts: &Fonts, width: f32, height: f32) -> bool {
        let is_prevented = self.script.click(node_id);
        self.apply_script_changes(fonts, width, height);
        is_prevented
    }

    pub fn tick(&mut self, fonts: &Fonts, width: f32, height: f32) -> bool {
        self.script.tick();
        self.apply_script_changes(fonts, width, height)
    }

    fn apply_script_changes(&mut self, fonts: &Fonts, width: f32, height: f32) -> bool {
        match self.script.take_changes() {
            Some(document) => {
                self.document = document;
                self.relayout(fonts, width, height);
                true
            }
            None => false,
        }
    }

    pub fn relayout(&mut self, fonts: &Fonts, width: f32, height: f32) {
        let styled = self.styler.style(&self.document);
        self.page = layout::layout(&styled, fonts, &self.images, width, height);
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

fn scripts(document: &Node, base: &Url) -> Vec<(String, String)> {
    let mut found = Vec::new();
    collect_scripts(document, base, &mut found);
    found
}

fn collect_scripts(node: &Node, base: &Url, found: &mut Vec<(String, String)>) {
    if let NodeKind::Element(ref element) = node.kind {
        if element.tag == "script" && is_classic_script(element.attributes.get("type")) {
            match element.attributes.get("src") {
                Some(source) => {
                    let fetched = base.join(source).and_then(|url| net::fetch(&url));
                    if let Ok(response) = fetched {
                        found.push((response.url.to_string(), response.text()));
                    }
                }
                None => found.push((base.to_string(), node.text_content())),
            }
        }
    }
    for child in &node.children {
        collect_scripts(child, base, found);
    }
}

fn is_classic_script(script_type: Option<&String>) -> bool {
    match script_type.map(|kind| kind.trim().to_lowercase()) {
        None => true,
        Some(kind) => kind.is_empty() || kind == "text/javascript" || kind == "application/javascript",
    }
}
