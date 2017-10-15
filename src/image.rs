use std::collections::{HashMap, HashSet};
use std::os::raw::c_void;
use std::ptr;
use std::rc::Rc;
use std::thread;

use dom::{Node, NodeKind};
use font::{CFTypeRef, Surface};
use net;
use url::Url;

const MAX_IMAGES: usize = 32;

#[repr(C)]
struct CGRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFDataCreate(allocator: CFTypeRef, bytes: *const u8, length: isize) -> CFTypeRef;
    fn CFRelease(object: CFTypeRef);
}

#[link(name = "ImageIO", kind = "framework")]
extern "C" {
    fn CGImageSourceCreateWithData(data: CFTypeRef, options: CFTypeRef) -> CFTypeRef;
    fn CGImageSourceCreateImageAtIndex(source: CFTypeRef, index: usize, options: CFTypeRef) -> CFTypeRef;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGImageGetWidth(image: CFTypeRef) -> usize;
    fn CGImageGetHeight(image: CFTypeRef) -> usize;
    fn CGContextDrawImage(context: CFTypeRef, rect: CGRect, image: *const c_void);
}

pub struct Image {
    handle: CFTypeRef,
    pub width: f32,
    pub height: f32,
}

impl Image {
    pub fn decode(bytes: &[u8]) -> Option<Image> {
        unsafe {
            let data = CFDataCreate(ptr::null(), bytes.as_ptr(), bytes.len() as isize);
            let source = CGImageSourceCreateWithData(data, ptr::null());
            CFRelease(data);
            if source.is_null() {
                return None;
            }
            let handle = CGImageSourceCreateImageAtIndex(source, 0, ptr::null());
            CFRelease(source);
            if handle.is_null() {
                return None;
            }
            Some(Image {
                handle: handle,
                width: CGImageGetWidth(handle) as f32,
                height: CGImageGetHeight(handle) as f32,
            })
        }
    }

    pub fn draw(&self, surface: &Surface, x: f32, y: f32, width: f32, height: f32) {
        let rect = CGRect {
            x: x as f64,
            y: (surface.height() as f32 - y - height) as f64,
            width: width as f64,
            height: height as f64,
        };
        unsafe { CGContextDrawImage(surface.context(), rect, self.handle) };
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        unsafe { CFRelease(self.handle) };
    }
}

pub struct Images {
    base: Url,
    loaded: HashMap<String, Rc<Image>>,
    attempted: HashSet<String>,
}

impl Images {
    pub fn new(base: &Url) -> Images {
        Images {
            base: base.clone(),
            loaded: HashMap::new(),
            attempted: HashSet::new(),
        }
    }

    pub fn fetch_missing(&mut self, document: &Node) -> bool {
        let mut sources = Vec::new();
        collect_sources(document, &self.base, &mut sources);
        let remaining = MAX_IMAGES.saturating_sub(self.attempted.len());
        let missing: Vec<Url> = sources.into_iter()
            .filter(|url| !self.attempted.contains(&url.to_string()))
            .take(remaining)
            .collect();
        for url in &missing {
            self.attempted.insert(url.to_string());
        }
        let downloads: Vec<_> = missing.into_iter()
            .map(|url| thread::spawn(move || net::fetch(&url).ok().map(|response| (url.to_string(), response.body))))
            .collect();
        let mut has_loaded = false;
        for download in downloads {
            if let Ok(Some((key, bytes))) = download.join() {
                if let Some(image) = Image::decode(&bytes) {
                    self.loaded.insert(key, Rc::new(image));
                    has_loaded = true;
                }
            }
        }
        has_loaded
    }

    pub fn get(&self, source: &str) -> Option<Rc<Image>> {
        self.base.join(source).ok().and_then(|url| self.loaded.get(&url.to_string()).cloned())
    }
}

fn collect_sources(node: &Node, base: &Url, sources: &mut Vec<Url>) {
    if let NodeKind::Element(ref element) = node.kind {
        if element.tag == "img" {
            let source = element.attributes.get("src").and_then(|source| base.join(source).ok());
            if let Some(url) = source {
                if !sources.contains(&url) {
                    sources.push(url);
                }
            }
        }
    }
    for child in &node.children {
        collect_sources(child, base, sources);
    }
}

#[cfg(test)]
mod tests {
    use super::Image;

    const ONE_PIXEL_GIF: &'static [u8] = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\xff\xff\xff\x00\x00\x00!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";

    #[test]
    fn decodes_gif_dimensions() {
        let image = Image::decode(ONE_PIXEL_GIF).unwrap();
        assert_eq!((image.width, image.height), (1.0, 1.0));
    }

    #[test]
    fn rejects_bytes_that_are_not_an_image() {
        assert!(Image::decode(b"<html></html>").is_none());
    }
}
