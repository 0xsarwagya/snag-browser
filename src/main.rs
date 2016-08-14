extern crate security_framework;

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

fn main() {
    let address = env::args().nth(1).unwrap_or("http://example.com/".to_string());
    let url = match url::Url::parse(&address) {
        Ok(url) => url,
        Err(error) => {
            println!("snag: {}", error);
            process::exit(2);
        }
    };
    match net::fetch(&url) {
        Ok(response) => {
            let document = html::parse(&response.text());
            println!("{} {}", response.status, response.url);
            println!("{}", document.text_content());
        }
        Err(error) => {
            println!("snag: {}", error);
            process::exit(1);
        }
    }
}
