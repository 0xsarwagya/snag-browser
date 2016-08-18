extern crate security_framework;

mod browser;
mod css;
mod dom;
mod font;
mod html;
mod layout;
mod net;
mod paint;
mod style;
mod url;

use std::env;
use std::process;

const DEFAULT_PAGE: &'static str = "http://example.com/";

fn main() {
    let mut args = env::args().skip(1);
    let mut address = DEFAULT_PAGE.to_string();
    let mut screenshot = None;
    while let Some(arg) = args.next() {
        if arg == "--screenshot" {
            screenshot = args.next();
        } else {
            address = arg;
        }
    }
    let result = match screenshot {
        Some(path) => browser::screenshot(&address, &path),
        None => Err("usage: snag --screenshot <file.ppm> <url>".to_string()),
    };
    if let Err(error) = result {
        println!("snag: {}", error);
        process::exit(1);
    }
}
