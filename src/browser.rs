use std::cmp::{max, min};
use std::fs::File;
use std::io::Write;

use css::{self, Stylesheet};
use dom::{Node, NodeKind};
use font::Fonts;
use html;
use layout::{self, Page};
use net;
use paint::Canvas;
use style::Styler;
use url::Url;

const WIDTH: usize = 1024;
const HEIGHT: usize = 768;

pub struct Tab {
    pub url: Url,
    pub title: String,
    document: Node,
    styler: Styler,
    pub page: Page,
}

impl Tab {
    pub fn load(url: &Url, fonts: &Fonts, width: f32) -> Result<Tab, String> {
        let response = try!(net::fetch(url));
        let document = html::parse(&response.text());
        let sheets = stylesheets(&document, &response.url);
        let title = document.find_element("title")
            .map(|title| title.text_content().trim().to_string())
            .unwrap_or(response.url.to_string());
        let styler = Styler::new(sheets);
        let page = {
            let styled = styler.style(&document);
            layout::layout(&styled, fonts, width)
        };
        Ok(Tab {
            url: response.url,
            title: title,
            document: document,
            styler: styler,
            page: page,
        })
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

pub fn screenshot(address: &str, path: &str) -> Result<(), String> {
    let url = try!(Url::parse(address));
    let fonts = Fonts::new();
    let tab = try!(Tab::load(&url, &fonts, WIDTH as f32));
    let height = min(max(tab.page.height.ceil() as usize, 1), HEIGHT * 8);
    let mut canvas = Canvas::new(WIDTH, height);
    canvas.clear(tab.page.background);
    canvas.paint(&tab.page.commands, &fonts, 0.0, 0.0);
    write_ppm(&canvas, path).map_err(|e| format!("cannot write {}: {}", path, e))
}

fn write_ppm(canvas: &Canvas, path: &str) -> ::std::io::Result<()> {
    let mut file = try!(File::create(path));
    try!(write!(file, "P6\n{} {}\n255\n", canvas.width, canvas.height));
    let mut bytes = Vec::with_capacity(canvas.pixels.len() * 3);
    for pixel in &canvas.pixels {
        bytes.push((pixel >> 16) as u8);
        bytes.push((pixel >> 8) as u8);
        bytes.push(*pixel as u8);
    }
    file.write_all(&bytes)
}
