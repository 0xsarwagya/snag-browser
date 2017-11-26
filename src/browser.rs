use std::cell::RefCell;
use std::cmp::{max, min};
use std::fs::File;
use std::io::Write;
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use minifb::{InputCallback, Key, KeyRepeat, MouseButton, MouseMode, Window, WindowOptions};

use css::Color;
use font::{Fonts, FontSpec};
use net::Request;
use paint::{Canvas, Command};
use tab::Tab;
use url::{self, Url};

const WIDTH: usize = 1024;
const HEIGHT: usize = 768;
const TOOLBAR_HEIGHT: f32 = 40.0;
const STATUS_HEIGHT: f32 = 22.0;
const LINE_SCROLL: f32 = 40.0;
const WHEEL_SCROLL: f32 = 12.0;
const FRAME: u64 = 16;
const MAX_SCRIPT_REDIRECTS: usize = 3;
const SCREENSHOT_SETTLE_FRAMES: usize = 600;
const SEARCH_URL: &'static str = "https://en.wikipedia.org/w/index.php?search=";

struct TypedChars {
    chars: Rc<RefCell<Vec<char>>>,
}

impl InputCallback for TypedChars {
    fn add_char(&mut self, code: u32) {
        if let Some(c) = ::std::char::from_u32(code) {
            self.chars.borrow_mut().push(c);
        }
    }
}

#[derive(Clone, PartialEq)]
struct View {
    scroll_y: f32,
    hovered: Option<String>,
    editing: bool,
    address: String,
    message: String,
    size: (usize, usize),
    generation: usize,
}

pub struct Browser {
    window: Window,
    canvas: Canvas,
    fonts: Fonts,
    tab: Option<Tab>,
    history: Vec<Url>,
    forward: Vec<Url>,
    scroll_y: f32,
    address: String,
    editing: bool,
    message: String,
    hovered: Option<String>,
    typed: Rc<RefCell<Vec<char>>>,
    mouse_was_down: bool,
    reported_scroll_y: f32,
    generation: usize,
    should_quit: bool,
}

impl Browser {
    pub fn run(address: &str) -> Result<(), String> {
        let mut options = WindowOptions::default();
        options.resize = true;
        let mut window = try!(Window::new("snag", WIDTH, HEIGHT, options).map_err(|e| format!("{:?}", e)));
        let typed = Rc::new(RefCell::new(Vec::new()));
        window.set_input_callback(Box::new(TypedChars { chars: typed.clone() }));
        let mut browser = Browser {
            window: window,
            canvas: Canvas::new(WIDTH, HEIGHT),
            fonts: Fonts::new(),
            tab: None,
            history: Vec::new(),
            forward: Vec::new(),
            scroll_y: 0.0,
            address: address.to_string(),
            editing: false,
            message: String::new(),
            hovered: None,
            typed: typed,
            mouse_was_down: false,
            reported_scroll_y: 0.0,
            generation: 0,
            should_quit: false,
        };
        browser.open(address);
        let mut painted = None;
        while browser.window.is_open() && !browser.should_quit {
            browser.handle_resize();
            browser.handle_keys();
            browser.handle_mouse();
            browser.run_timers();
            browser.follow_script_navigation();
            browser.sync_scroll();
            let view = browser.view();
            if painted.as_ref() != Some(&view) {
                browser.render();
                painted = Some(view);
            } else {
                browser.window.update();
            }
            thread::sleep(Duration::from_millis(FRAME));
        }
        Ok(())
    }

    fn open(&mut self, address: &str) {
        let address = if looks_like_search(address) {
            format!("{}{}", SEARCH_URL, url::encode_query(address.trim()))
        } else {
            address.to_string()
        };
        match Url::parse(&address) {
            Ok(url) => self.navigate(url),
            Err(error) => self.message = error,
        }
    }

    fn navigate(&mut self, url: Url) {
        self.navigate_to(Request::get(&url));
    }

    fn navigate_to(&mut self, request: Request) {
        let current = self.current_url();
        if let Some(ref current) = current {
            self.history.push(current.clone());
        }
        self.forward.clear();
        let is_fragment_change = request.method == "GET" && request.url.fragment.is_some() &&
                                 current.map_or(false, |current| current.is_same_document(&request.url));
        if is_fragment_change {
            self.go_to_fragment(request.url);
        } else {
            self.load_request(request);
        }
    }

    fn go_to_fragment(&mut self, url: Url) {
        self.address = url.to_string();
        let top = self.tab.as_mut().and_then(|tab| tab.go_to_fragment(url));
        if let Some(top) = top {
            self.scroll_y = 0.0;
            self.scroll_by(top);
        }
        self.generation += 1;
    }

    fn load(&mut self, url: Url) {
        self.load_request(Request::get(&url));
    }

    fn load_request(&mut self, request: Request) {
        self.address = request.url.to_string();
        self.message = format!("Loading {}\u{2026}", request.url);
        self.render();
        let viewport_height = self.viewport_height();
        match Tab::load(&request, &self.fonts, self.canvas.width as f32, viewport_height) {
            Ok(tab) => {
                self.address = tab.url.to_string();
                self.message.clear();
                self.scroll_y = 0.0;
                let fragment_top = tab.fragment_top();
                self.tab = Some(tab);
                self.scroll_by(fragment_top.unwrap_or(0.0));
                self.generation += 1;
            }
            Err(error) => self.message = error,
        }
    }

    fn back(&mut self) {
        if let Some(url) = self.history.pop() {
            if let Some(current) = self.current_url() {
                self.forward.push(current);
            }
            self.revisit(url);
        }
    }

    fn go_forward(&mut self) {
        if let Some(url) = self.forward.pop() {
            if let Some(current) = self.current_url() {
                self.history.push(current);
            }
            self.revisit(url);
        }
    }

    fn traverse(&mut self, step: i32) {
        for _ in 0..step.abs() {
            if step < 0 {
                self.back();
            } else {
                self.go_forward();
            }
        }
    }

    fn revisit(&mut self, url: Url) {
        let viewport_height = self.viewport_height();
        let width = self.canvas.width as f32;
        let is_popped = match self.tab {
            Some(ref mut tab) => tab.pop_state(&url, &self.fonts, width, viewport_height),
            None => false,
        };
        let is_same_document = self.current_url().map_or(false, |current| current.is_same_document(&url));
        if is_popped || (is_same_document && url.fragment.is_some()) {
            self.go_to_fragment(url);
        } else {
            self.load(url);
        }
    }

    fn current_url(&self) -> Option<Url> {
        self.tab.as_ref().map(|tab| tab.url.clone())
    }

    fn handle_resize(&mut self) {
        let (width, height) = self.window.get_size();
        if width == 0 || height == 0 || (width == self.canvas.width && height == self.canvas.height) {
            return;
        }
        self.canvas = Canvas::new(width, height);
        let viewport_height = self.viewport_height();
        if let Some(ref mut tab) = self.tab {
            tab.relayout(&self.fonts, width as f32, viewport_height);
        }
        self.generation += 1;
    }

    fn handle_keys(&mut self) {
        let typed: Vec<char> = ::std::mem::replace(&mut *self.typed.borrow_mut(), Vec::new());
        let command = self.window.is_key_down(Key::LeftSuper) || self.window.is_key_down(Key::RightSuper) ||
                      self.window.is_key_down(Key::LeftCtrl);
        if command && self.window.is_key_pressed(Key::L, KeyRepeat::No) {
            self.focus_address();
            return;
        }
        if self.editing {
            self.edit_address(&typed);
            return;
        }
        let has_focused_field = self.tab.as_ref().map_or(false, |tab| tab.has_focused_field());
        if has_focused_field && !command {
            self.type_into_page(&typed);
            return;
        }
        if self.window.is_key_pressed(Key::Escape, KeyRepeat::No) {
            self.should_quit = true;
        }
        let pressed = self.window.get_keys_pressed(KeyRepeat::Yes).unwrap_or(Vec::new());
        let viewport = self.viewport_height();
        for key in pressed {
            match key {
                Key::Down => self.scroll_by(LINE_SCROLL),
                Key::Up => self.scroll_by(-LINE_SCROLL),
                Key::PageDown | Key::Space => self.scroll_by(viewport - LINE_SCROLL),
                Key::PageUp => self.scroll_by(LINE_SCROLL - viewport),
                Key::Home => self.scroll_y = 0.0,
                Key::End => self.scroll_by(::std::f32::MAX),
                Key::Backspace => self.back(),
                Key::Left if command => self.back(),
                Key::Right if command => self.go_forward(),
                Key::R if command => self.reload(),
                _ => {}
            }
        }
    }

    fn type_into_page(&mut self, typed: &[char]) {
        let text: String = typed.iter().cloned().filter(|c| !c.is_control()).collect();
        let mut keys = Vec::new();
        if self.window.is_key_pressed(Key::Backspace, KeyRepeat::Yes) {
            keys.push("Backspace");
        }
        if self.window.is_key_pressed(Key::Enter, KeyRepeat::No) {
            keys.push("Enter");
        }
        if self.window.is_key_pressed(Key::Escape, KeyRepeat::No) {
            keys.push("Escape");
        }
        if text.is_empty() && keys.is_empty() {
            return;
        }
        let viewport_height = self.viewport_height();
        let width = self.canvas.width as f32;
        if let Some(ref mut tab) = self.tab {
            if !text.is_empty() {
                tab.type_text(&text, &self.fonts, width, viewport_height);
            }
            for key in keys {
                tab.press_key(key, &self.fonts, width, viewport_height);
            }
        }
        self.generation += 1;
    }

    fn focus_address(&mut self) {
        if !self.editing {
            self.editing = true;
            self.address.clear();
        }
    }

    fn edit_address(&mut self, typed: &[char]) {
        for &c in typed {
            if !c.is_control() {
                self.address.push(c);
            }
        }
        if self.window.is_key_pressed(Key::Backspace, KeyRepeat::Yes) {
            self.address.pop();
        }
        if self.window.is_key_pressed(Key::Enter, KeyRepeat::No) {
            self.editing = false;
            let address = self.address.clone();
            self.open(&address);
        }
        if self.window.is_key_pressed(Key::Escape, KeyRepeat::No) {
            self.editing = false;
            self.address = self.current_url().map_or(String::new(), |url| url.to_string());
        }
    }

    fn reload(&mut self) {
        if let Some(url) = self.current_url() {
            self.load(url);
        }
    }

    fn handle_mouse(&mut self) {
        if let Some((_, dy)) = self.window.get_scroll_wheel() {
            self.scroll_by(-dy * WHEEL_SCROLL);
        }
        let position = self.window.get_mouse_pos(MouseMode::Discard);
        let down = self.window.get_mouse_down(MouseButton::Left);
        let clicked = down && !self.mouse_was_down;
        self.mouse_was_down = down;
        let (x, y) = match position {
            Some(position) => position,
            None => return,
        };
        let target = self.link_at(x, y);
        self.hovered = target.clone();
        if !clicked {
            return;
        }
        if y < TOOLBAR_HEIGHT {
            self.focus_address();
            return;
        }
        self.editing = false;
        if self.dispatch_click(x, y) {
            return;
        }
        let destination = match (target, self.tab.as_ref()) {
            (Some(href), Some(tab)) => tab.url.join(&href),
            _ => return,
        };
        match destination {
            Ok(url) => self.navigate(url),
            Err(error) => self.message = error,
        }
    }

    fn run_timers(&mut self) {
        let viewport_height = self.viewport_height();
        let width = self.canvas.width as f32;
        let has_changed = match self.tab {
            Some(ref mut tab) => tab.tick(&self.fonts, width, viewport_height),
            None => false,
        };
        if has_changed {
            self.generation += 1;
        }
    }

    fn sync_scroll(&mut self) {
        let requested = self.tab.as_ref().and_then(|tab| tab.take_scroll_request());
        if let Some(target) = requested {
            self.scroll_y = 0.0;
            self.scroll_by(target);
        }
        if self.reported_scroll_y == self.scroll_y {
            return;
        }
        self.reported_scroll_y = self.scroll_y;
        let viewport_height = self.viewport_height();
        let width = self.canvas.width as f32;
        let scroll_y = self.scroll_y;
        if let Some(ref mut tab) = self.tab {
            tab.scrolled(scroll_y, &self.fonts, width, viewport_height);
        }
    }

    fn follow_script_navigation(&mut self) {
        let navigation = self.tab.as_mut().and_then(|tab| tab.take_navigation());
        if let Some(request) = navigation {
            self.navigate_to(request);
            return;
        }
        let left_entry = self.tab.as_mut().and_then(|tab| tab.take_left_entry());
        if let Some(url) = left_entry {
            self.history.push(url);
            self.forward.clear();
        }
        let traversal = self.tab.as_mut().and_then(|tab| tab.take_traversal());
        if let Some(step) = traversal {
            self.traverse(step);
            return;
        }
        let tab_address = self.tab.as_ref().map(|tab| tab.url.to_string());
        if let (false, Some(address)) = (self.editing, tab_address) {
            self.address = address;
        }
    }

    fn dispatch_click(&mut self, x: f32, y: f32) -> bool {
        let node_id = match self.node_at(x, y) {
            Some(node_id) => node_id,
            None => return false,
        };
        let viewport_height = self.viewport_height();
        let width = self.canvas.width as f32;
        let tab = match self.tab {
            Some(ref mut tab) => tab,
            None => return false,
        };
        let is_prevented = tab.click(node_id, &self.fonts, width, viewport_height);
        self.generation += 1;
        is_prevented
    }

    fn node_at(&self, x: f32, y: f32) -> Option<usize> {
        let tab = match self.tab {
            Some(ref tab) => tab,
            None => return None,
        };
        let screen_y = y - TOOLBAR_HEIGHT;
        tab.page
            .fixed
            .node_at(x, screen_y)
            .or_else(|| tab.page.content.node_at(x, screen_y + self.scroll_y))
    }

    fn link_at(&self, x: f32, y: f32) -> Option<String> {
        let tab = match self.tab {
            Some(ref tab) => tab,
            None => return None,
        };
        if y < TOOLBAR_HEIGHT || y > self.canvas.height as f32 - STATUS_HEIGHT {
            return None;
        }
        let screen_y = y - TOOLBAR_HEIGHT;
        tab.page
            .fixed
            .link_at(x, screen_y)
            .or_else(|| tab.page.content.link_at(x, screen_y + self.scroll_y))
            .map(|href| href.to_string())
    }

    fn viewport_height(&self) -> f32 {
        self.canvas.height as f32 - TOOLBAR_HEIGHT - STATUS_HEIGHT
    }

    fn scroll_by(&mut self, delta: f32) {
        let page_height = self.tab.as_ref().map_or(0.0, |tab| tab.page.height);
        let max_scroll = (page_height - self.viewport_height()).max(0.0);
        self.scroll_y = (self.scroll_y + delta).max(0.0).min(max_scroll);
    }

    fn view(&self) -> View {
        View {
            scroll_y: self.scroll_y,
            hovered: self.hovered.clone(),
            editing: self.editing,
            address: self.address.clone(),
            message: self.message.clone(),
            size: (self.canvas.width, self.canvas.height),
            generation: self.generation,
        }
    }

    fn render(&mut self) {
        let background = self.tab.as_ref().map_or(Color::rgb(255, 255, 255), |tab| tab.page.background);
        self.canvas.clear(background);
        if let Some(ref tab) = self.tab {
            self.canvas.paint(&tab.page.content.commands, &self.fonts, self.scroll_y, TOOLBAR_HEIGHT);
            self.canvas.paint(&tab.page.fixed.commands, &self.fonts, 0.0, TOOLBAR_HEIGHT);
        }
        let chrome = self.chrome();
        self.canvas.paint(&chrome, &self.fonts, 0.0, 0.0);
        self.window.update_with_buffer(&self.canvas.pixels);
    }

    fn chrome(&self) -> Vec<Command> {
        let width = self.canvas.width as f32;
        let height = self.canvas.height as f32;
        let ui_font = FontSpec::new(13.0, false, false, false);
        let field_color = if self.editing { Color::rgb(255, 255, 240) } else { Color::rgb(255, 255, 255) };
        let mut address = self.address.clone();
        if self.editing {
            address.push('|');
        }
        let mut commands = vec![
            fill(0.0, 0.0, width, TOOLBAR_HEIGHT, Color::rgb(228, 228, 232)),
            fill(0.0, TOOLBAR_HEIGHT - 1.0, width, 1.0, Color::rgb(180, 180, 186)),
            fill(10.0, 7.0, width - 20.0, TOOLBAR_HEIGHT - 14.0, Color::rgb(170, 170, 176)),
            fill(11.0, 8.0, width - 22.0, TOOLBAR_HEIGHT - 16.0, field_color),
            text(20.0, 25.0, address, ui_font, Color::rgb(30, 30, 30)),
        ];
        let status = if self.message.is_empty() { self.hovered.clone() } else { Some(self.message.clone()) };
        if let Some(status) = status {
            commands.push(fill(0.0, height - STATUS_HEIGHT, width, STATUS_HEIGHT, Color::rgb(238, 238, 240)));
            commands.push(fill(0.0, height - STATUS_HEIGHT, width, 1.0, Color::rgb(190, 190, 196)));
            commands.push(text(8.0, height - 7.0, status, ui_font, Color::rgb(60, 60, 60)));
        }
        commands
    }
}

fn looks_like_search(address: &str) -> bool {
    let address = address.trim();
    !address.contains("://") && (address.contains(' ') || !address.contains('.')) && !address.starts_with("localhost")
}

fn fill(x: f32, y: f32, width: f32, height: f32, color: Color) -> Command {
    Command::Rect {
        x: x,
        y: y,
        width: width,
        height: height,
        color: color,
    }
}

fn text(x: f32, baseline: f32, content: String, font: FontSpec, color: Color) -> Command {
    Command::Text {
        x: x,
        baseline: baseline,
        text: content,
        font: font,
        color: color,
    }
}

pub fn screenshot(address: &str, path: &str) -> Result<(), String> {
    let url = try!(Url::parse(address));
    let fonts = Fonts::new();
    let mut tab = try!(Tab::load(&Request::get(&url), &fonts, WIDTH as f32, HEIGHT as f32));
    for _ in 0..MAX_SCRIPT_REDIRECTS {
        let request = match tab.take_navigation() {
            Some(request) => request,
            None => break,
        };
        tab = try!(Tab::load(&request, &fonts, WIDTH as f32, HEIGHT as f32));
    }
    for _ in 0..SCREENSHOT_SETTLE_FRAMES {
        if !tab.is_waiting_for_requests() {
            break;
        }
        thread::sleep(Duration::from_millis(FRAME));
        tab.tick(&fonts, WIDTH as f32, HEIGHT as f32);
    }
    let height = min(max(tab.page.height.ceil() as usize, 1), HEIGHT * 8);
    let mut canvas = Canvas::new(WIDTH, height);
    canvas.clear(tab.page.background);
    canvas.paint(&tab.page.content.commands, &fonts, 0.0, 0.0);
    canvas.paint(&tab.page.fixed.commands, &fonts, 0.0, 0.0);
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
