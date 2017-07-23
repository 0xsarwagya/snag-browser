extern crate minifb;
extern crate security_framework;

mod browser;
mod css;
mod dom;
mod font;
mod html;
mod image;
mod js;
mod layout;
mod net;
mod paint;
mod style;
mod tab;
mod url;

use std::env;
use std::process;

use browser::Browser;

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
        None => Browser::run(&address),
    };
    if let Err(error) = result {
        println!("snag: {}", error);
        process::exit(1);
    }
}
