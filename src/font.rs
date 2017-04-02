use std::cell::RefCell;
use std::collections::HashMap;
use std::os::raw::c_void;
use std::ptr;

pub type CFTypeRef = *const c_void;
type CFIndex = isize;
type CGFloat = f64;

const UTF8_ENCODING: u32 = 0x0800_0100;
const SKIP_FIRST_LITTLE_ENDIAN: u32 = 6 | (2 << 12);

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFBooleanTrue: CFTypeRef;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFRelease(object: CFTypeRef);
    fn CFStringCreateWithBytes(allocator: CFTypeRef,
                               bytes: *const u8,
                               length: CFIndex,
                               encoding: u32,
                               external: bool)
                               -> CFTypeRef;
    fn CFDictionaryCreate(allocator: CFTypeRef,
                          keys: *const CFTypeRef,
                          values: *const CFTypeRef,
                          count: CFIndex,
                          key_callbacks: *const c_void,
                          value_callbacks: *const c_void)
                          -> CFTypeRef;
    fn CFAttributedStringCreate(allocator: CFTypeRef, text: CFTypeRef, attributes: CFTypeRef) -> CFTypeRef;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGColorSpaceCreateDeviceRGB() -> CFTypeRef;
    fn CGBitmapContextCreate(data: *mut c_void,
                             width: usize,
                             height: usize,
                             bits_per_component: usize,
                             bytes_per_row: usize,
                             space: CFTypeRef,
                             bitmap_info: u32)
                             -> CFTypeRef;
    fn CGContextSetRGBFillColor(context: CFTypeRef, r: CGFloat, g: CGFloat, b: CGFloat, a: CGFloat);
    fn CGContextSetTextPosition(context: CFTypeRef, x: CGFloat, y: CGFloat);
}

#[link(name = "CoreText", kind = "framework")]
extern "C" {
    static kCTFontAttributeName: CFTypeRef;
    static kCTForegroundColorFromContextAttributeName: CFTypeRef;
    fn CTFontCreateWithName(name: CFTypeRef, size: CGFloat, matrix: *const c_void) -> CFTypeRef;
    fn CTFontGetAscent(font: CFTypeRef) -> CGFloat;
    fn CTFontGetDescent(font: CFTypeRef) -> CGFloat;
    fn CTLineCreateWithAttributedString(text: CFTypeRef) -> CFTypeRef;
    fn CTLineGetTypographicBounds(line: CFTypeRef,
                                  ascent: *mut CGFloat,
                                  descent: *mut CGFloat,
                                  leading: *mut CGFloat)
                                  -> f64;
    fn CTLineDraw(line: CFTypeRef, context: CFTypeRef);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FontSpec {
    pub size_tenths: u32,
    pub bold: bool,
    pub italic: bool,
    pub monospace: bool,
}

impl FontSpec {
    pub fn new(size: f32, bold: bool, italic: bool, monospace: bool) -> FontSpec {
        FontSpec {
            size_tenths: (size * 10.0).round() as u32,
            bold: bold,
            italic: italic,
            monospace: monospace,
        }
    }

    pub fn size(&self) -> f32 {
        self.size_tenths as f32 / 10.0
    }

    fn postscript_name(&self) -> &'static str {
        match (self.monospace, self.bold, self.italic) {
            (true, false, false) => "Menlo-Regular",
            (true, true, false) => "Menlo-Bold",
            (true, false, true) => "Menlo-Italic",
            (true, true, true) => "Menlo-BoldItalic",
            (false, false, false) => "Helvetica",
            (false, true, false) => "Helvetica-Bold",
            (false, false, true) => "Helvetica-Oblique",
            (false, true, true) => "Helvetica-BoldOblique",
        }
    }
}

pub struct Metrics {
    pub ascent: f32,
    pub descent: f32,
}

pub struct Fonts {
    cache: RefCell<HashMap<FontSpec, CFTypeRef>>,
}

pub struct Surface {
    context: CFTypeRef,
    height: usize,
}

impl Fonts {
    pub fn new() -> Fonts {
        Fonts { cache: RefCell::new(HashMap::new()) }
    }

    pub fn metrics(&self, spec: FontSpec) -> Metrics {
        let font = self.font(spec);
        unsafe {
            Metrics {
                ascent: CTFontGetAscent(font) as f32,
                descent: CTFontGetDescent(font) as f32,
            }
        }
    }

    pub fn measure(&self, text: &str, spec: FontSpec) -> f32 {
        let line = self.line(text, spec);
        unsafe {
            let width = CTLineGetTypographicBounds(line, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
            CFRelease(line);
            width as f32
        }
    }

    pub fn draw(&self, surface: &Surface, text: &str, x: f32, baseline: f32, spec: FontSpec, rgb: (u8, u8, u8)) {
        let line = self.line(text, spec);
        unsafe {
            CGContextSetRGBFillColor(surface.context,
                                     rgb.0 as CGFloat / 255.0,
                                     rgb.1 as CGFloat / 255.0,
                                     rgb.2 as CGFloat / 255.0,
                                     1.0);
            CGContextSetTextPosition(surface.context, x as CGFloat, (surface.height as f32 - baseline) as CGFloat);
            CTLineDraw(line, surface.context);
            CFRelease(line);
        }
    }

    fn font(&self, spec: FontSpec) -> CFTypeRef {
        let mut cache = self.cache.borrow_mut();
        let font = cache.entry(spec).or_insert_with(|| unsafe {
            let name = create_string(spec.postscript_name());
            let font = CTFontCreateWithName(name, spec.size() as CGFloat, ptr::null());
            CFRelease(name);
            font
        });
        *font
    }

    fn line(&self, text: &str, spec: FontSpec) -> CFTypeRef {
        let font = self.font(spec);
        unsafe {
            let string = create_string(text);
            let keys = [kCTFontAttributeName, kCTForegroundColorFromContextAttributeName];
            let values = [font, kCFBooleanTrue];
            let attributes = CFDictionaryCreate(ptr::null(),
                                                keys.as_ptr(),
                                                values.as_ptr(),
                                                2,
                                                &kCFTypeDictionaryKeyCallBacks,
                                                &kCFTypeDictionaryValueCallBacks);
            let attributed = CFAttributedStringCreate(ptr::null(), string, attributes);
            let line = CTLineCreateWithAttributedString(attributed);
            CFRelease(attributed);
            CFRelease(attributes);
            CFRelease(string);
            line
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        let mut cache = self.cache.borrow_mut();
        for (_, font) in cache.drain() {
            unsafe { CFRelease(font) };
        }
    }
}

impl Surface {
    pub fn new(pixels: &mut [u32], width: usize, height: usize) -> Surface {
        unsafe {
            let space = CGColorSpaceCreateDeviceRGB();
            let context = CGBitmapContextCreate(pixels.as_mut_ptr() as *mut c_void,
                                                width,
                                                height,
                                                8,
                                                width * 4,
                                                space,
                                                SKIP_FIRST_LITTLE_ENDIAN);
            CFRelease(space);
            Surface {
                context: context,
                height: height,
            }
        }
    }

    pub fn context(&self) -> CFTypeRef {
        self.context
    }

    pub fn height(&self) -> usize {
        self.height
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe { CFRelease(self.context) };
    }
}

unsafe fn create_string(text: &str) -> CFTypeRef {
    CFStringCreateWithBytes(ptr::null(), text.as_ptr(), text.len() as CFIndex, UTF8_ENCODING, false)
}
