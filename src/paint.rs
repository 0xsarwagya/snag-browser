use std::rc::Rc;

use css::Color;
use font::{Fonts, FontSpec, Surface};
use image::Image;

pub enum Command {
    Rect {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        color: Color,
    },
    Text {
        x: f32,
        baseline: f32,
        text: String,
        font: FontSpec,
        color: Color,
    },
    Image {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        image: Rc<Image>,
    },
}

impl Command {
    pub fn translate(&mut self, dx: f32, dy: f32) {
        match *self {
            Command::Rect { ref mut x, ref mut y, .. } => {
                *x += dx;
                *y += dy;
            }
            Command::Text { ref mut x, ref mut baseline, .. } => {
                *x += dx;
                *baseline += dy;
            }
            Command::Image { ref mut x, ref mut y, .. } => {
                *x += dx;
                *y += dy;
            }
        }
    }
}

pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

impl Canvas {
    pub fn new(width: usize, height: usize) -> Canvas {
        Canvas {
            width: width,
            height: height,
            pixels: vec![0x00ff_ffff; width * height],
        }
    }

    pub fn clear(&mut self, color: Color) {
        let pixel = pack(color);
        for value in self.pixels.iter_mut() {
            *value = pixel;
        }
    }

    pub fn fill_rect(&mut self, x: f32, y: f32, width: f32, height: f32, color: Color) {
        if color.a == 0 {
            return;
        }
        let left = clamp(x, self.width);
        let right = clamp(x + width, self.width);
        let top = clamp(y, self.height);
        let bottom = clamp(y + height, self.height);
        for row in top..bottom {
            let start = row * self.width;
            for pixel in &mut self.pixels[start + left..start + right] {
                *pixel = blend(*pixel, color);
            }
        }
    }

    pub fn paint(&mut self, commands: &[Command], fonts: &Fonts, scroll_y: f32, top: f32) {
        let visible_bottom = scroll_y + self.height as f32;
        let height = self.height;
        let surface = Surface::new(&mut self.pixels, self.width, height);
        for command in commands {
            match *command {
                Command::Rect { x, y, width: w, height: h, color } => {
                    if y + h >= scroll_y && y <= visible_bottom {
                        self.fill_rect(x, y - scroll_y + top, w, h, color);
                    }
                }
                Command::Text { x, baseline, ref text, font, color } => {
                    let screen_baseline = baseline - scroll_y + top;
                    if screen_baseline >= top && screen_baseline - font.size() <= height as f32 {
                        fonts.draw(&surface, text, x, screen_baseline, font, (color.r, color.g, color.b));
                    }
                }
                Command::Image { x, y, width: w, height: h, ref image } => {
                    if y + h >= scroll_y && y <= visible_bottom {
                        image.draw(&surface, x, y - scroll_y + top, w, h);
                    }
                }
            }
        }
    }
}

fn clamp(value: f32, limit: usize) -> usize {
    if value <= 0.0 {
        0
    } else if value >= limit as f32 {
        limit
    } else {
        value as usize
    }
}

pub fn pack(color: Color) -> u32 {
    ((color.r as u32) << 16) | ((color.g as u32) << 8) | color.b as u32
}

fn blend(pixel: u32, color: Color) -> u32 {
    if color.a == 255 {
        return pack(color);
    }
    let alpha = color.a as u32;
    let mix = |background: u32, foreground: u8| (foreground as u32 * alpha + background * (255 - alpha)) / 255;
    let r = mix((pixel >> 16) & 0xff, color.r);
    let g = mix((pixel >> 8) & 0xff, color.g);
    let b = mix(pixel & 0xff, color.b);
    (r << 16) | (g << 8) | b
}
