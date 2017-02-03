use std::cell::RefCell;
use std::collections::HashMap;
use std::mem;

use css::Color;
use dom::{Element, NodeKind};
use font::{Fonts, FontSpec};
use paint::Command;
use style::{Align, ComputedStyle, Display, Position, Size, StyledNode};

const MARKER_GAP: f32 = 6.0;
const FIELD_WIDTH: f32 = 150.0;
const FIELD_PADDING: f32 = 4.0;

pub struct LinkArea {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub href: String,
}

#[derive(Default)]
pub struct Layer {
    pub commands: Vec<Command>,
    pub links: Vec<LinkArea>,
}

pub struct Page {
    pub content: Layer,
    pub fixed: Layer,
    pub height: f32,
    pub background: Color,
}

impl Layer {
    pub fn link_at(&self, x: f32, y: f32) -> Option<&str> {
        self.links
            .iter()
            .rev()
            .find(|area| x >= area.x && x < area.x + area.width && y >= area.y && y < area.y + area.height)
            .map(|area| &area.href[..])
    }

    fn translate_from(&mut self, mark: (usize, usize), dx: f32, dy: f32) {
        for command in &mut self.commands[mark.0..] {
            command.translate(dx, dy);
        }
        for link in &mut self.links[mark.1..] {
            link.x += dx;
            link.y += dy;
        }
    }

    fn mark(&self) -> (usize, usize) {
        (self.commands.len(), self.links.len())
    }
}

#[derive(Clone, Copy)]
struct ContainingBlock {
    x: f32,
    y: f32,
    width: f32,
    height: Option<f32>,
}

pub fn layout(root: &StyledNode, fonts: &Fonts, viewport_width: f32, viewport_height: f32) -> Page {
    let viewport = ContainingBlock {
        x: 0.0,
        y: 0.0,
        width: viewport_width,
        height: Some(viewport_height),
    };
    let mut engine = Engine {
        fonts: fonts,
        widths: RefCell::new(HashMap::new()),
        layer: Layer::default(),
        overlay: Layer::default(),
        fixed: Layer::default(),
        first_baseline: None,
        viewport: viewport,
        positioned: vec![viewport],
    };
    let height = engine.block(root, 0.0, 0.0, viewport_width, 0);
    let mut content = engine.layer;
    content.commands.extend(engine.overlay.commands);
    content.links.extend(engine.overlay.links);
    Page {
        content: content,
        fixed: engine.fixed,
        height: height,
        background: page_background(root),
    }
}

fn page_background(root: &StyledNode) -> Color {
    let body = root.children.iter().find(|child| element_tag(child) == Some("body"));
    let candidates = [Some(root.style.background), body.map(|body| body.style.background)];
    candidates.iter()
        .filter_map(|color| *color)
        .find(|color| !color.is_transparent())
        .unwrap_or(Color::rgb(255, 255, 255))
}

fn element_tag<'a>(node: &'a StyledNode) -> Option<&'a str> {
    match node.node.kind {
        NodeKind::Element(ref element) => Some(&element.tag[..]),
        NodeKind::Text(_) => None,
    }
}

fn is_block_level(node: &StyledNode) -> bool {
    match node.style.display {
        Display::None => false,
        _ if node.style.placement.is_out_of_flow() => true,
        Display::Block | Display::ListItem | Display::TableRow | Display::TableCell => true,
        Display::Inline => node.children.iter().any(is_block_level),
    }
}

enum Item<'a> {
    Word(String, &'a ComputedStyle),
    Space(&'a ComputedStyle),
    Field(String, &'a ComputedStyle),
    Break,
}

struct Fragment<'a> {
    text: String,
    width: f32,
    style: &'a ComputedStyle,
    is_field: bool,
}

struct Engine<'f> {
    fonts: &'f Fonts,
    widths: RefCell<HashMap<(String, FontSpec), f32>>,
    layer: Layer,
    overlay: Layer,
    fixed: Layer,
    first_baseline: Option<f32>,
    viewport: ContainingBlock,
    positioned: Vec<ContainingBlock>,
}

impl<'f> Engine<'f> {
    fn block(&mut self, node: &StyledNode, x: f32, y: f32, containing_width: f32, list_index: usize) -> f32 {
        let style = &node.style;
        let resolve = |size: Size| style.resolve(size, containing_width);
        let border_left = resolve(style.border.left);
        let border_right = resolve(style.border.right);
        let border_top = resolve(style.border.top);
        let border_bottom = resolve(style.border.bottom);
        let padding_left = resolve(style.padding.left);
        let padding_right = resolve(style.padding.right);
        let padding_top = resolve(style.padding.top);
        let padding_bottom = resolve(style.padding.bottom);
        let mut margin_left = resolve(style.margin.left);
        let margin_right = resolve(style.margin.right);
        let margin_top = resolve(style.margin.top);
        let margin_bottom = resolve(style.margin.bottom);
        let chrome = border_left + border_right + padding_left + padding_right;

        let mut width = match style.width {
            Size::Auto => containing_width - margin_left - margin_right - chrome,
            size => resolve(size),
        };
        if style.max_width != Size::Auto {
            width = width.min(resolve(style.max_width));
        }
        width = width.max(0.0);
        let centered = style.margin.left == Size::Auto && style.margin.right == Size::Auto;
        if centered {
            margin_left = ((containing_width - width - chrome) / 2.0).max(0.0);
        }

        let box_x = x + margin_left;
        let box_y = y + margin_top;
        let content_x = box_x + border_left + padding_left;
        let content_y = box_y + border_top + padding_top;
        let background_index = self.layer.commands.len();
        let establishes_containing_block = style.placement.position != Position::Static;
        if establishes_containing_block {
            self.positioned.push(ContainingBlock {
                x: box_x + border_left,
                y: box_y + border_top,
                width: width + padding_left + padding_right,
                height: match style.height {
                    Size::Px(px) => Some(px + padding_top + padding_bottom),
                    _ => None,
                },
            });
        }

        let outer_baseline = self.first_baseline.take();
        let flow_height = if style.display == Display::TableRow {
            self.row(node, content_x, content_y, width)
        } else {
            self.children(node, content_x, content_y, width)
        };
        let content_height = flow_height.max(fixed_height(style.min_height)).max(fixed_height(style.height));
        if establishes_containing_block {
            self.positioned.pop();
        }
        if style.display == Display::ListItem && style.list_marker {
            let baseline = self.first_baseline;
            self.marker(style, content_x, content_y, baseline, list_index);
        }
        self.first_baseline = outer_baseline.or(self.first_baseline);

        let box_width = width + chrome;
        let box_height = content_height + padding_top + padding_bottom + border_top + border_bottom;
        let mut decorations = Vec::new();
        if !style.background.is_transparent() {
            decorations.push(rect(box_x, box_y, box_width, box_height, style.background));
        }
        let color = style.border_color;
        decorations.push(rect(box_x, box_y, box_width, border_top, color));
        decorations.push(rect(box_x, box_y + box_height - border_bottom, box_width, border_bottom, color));
        decorations.push(rect(box_x, box_y, border_left, box_height, color));
        decorations.push(rect(box_x + box_width - border_right, box_y, border_right, box_height, color));
        for (offset, decoration) in decorations.into_iter().filter(has_area).enumerate() {
            self.layer.commands.insert(background_index + offset, decoration);
        }
        margin_top + box_height + margin_bottom
    }

    fn children(&mut self, node: &StyledNode, x: f32, y: f32, width: f32) -> f32 {
        let mut cursor = y;
        let mut inline_items = Vec::new();
        let mut list_index = 0;
        for child in &node.children {
            if child.style.display == Display::None {
                continue;
            }
            if is_block_level(child) {
                cursor += self.inline(&inline_items, x, cursor, width, node.style.text_align);
                inline_items.clear();
                if child.style.placement.is_out_of_flow() {
                    self.out_of_flow(child, x, cursor);
                    continue;
                }
                if child.style.display == Display::ListItem {
                    list_index += 1;
                }
                let mark = self.layer.mark();
                cursor += self.block(child, x, cursor, width, list_index);
                if child.style.placement.position == Position::Relative {
                    let (dx, dy) = relative_offset(&child.style, width);
                    self.layer.translate_from(mark, dx, dy);
                }
            } else {
                collect_inline(child, &mut inline_items);
            }
        }
        cursor += self.inline(&inline_items, x, cursor, width, node.style.text_align);
        cursor - y
    }

    fn out_of_flow(&mut self, node: &StyledNode, static_x: f32, static_y: f32) {
        let style = &node.style;
        let is_fixed = style.placement.position == Position::Fixed;
        let containing = if is_fixed { self.viewport } else { *self.positioned.last().unwrap() };
        let inset = style.placement.inset;
        let resolve = |size: Size| style.resolve(size, containing.width);
        let available = match (style.width, inset.left, inset.right) {
            (Size::Auto, Size::Auto, _) | (Size::Auto, _, Size::Auto) => {
                let fit = self.preferred_width(node) + horizontal_chrome(style, containing.width);
                fit.min(containing.width)
            }
            (Size::Auto, left, right) => containing.width - resolve(left) - resolve(right),
            _ => containing.width,
        };
        let x = match (inset.left, inset.right) {
            (Size::Auto, Size::Auto) => static_x,
            (Size::Auto, right) => containing.x + containing.width - resolve(right) - available,
            (left, _) => containing.x + resolve(left),
        };
        let saved = mem::replace(&mut self.layer, Layer::default());
        let height = self.block(node, x, 0.0, available, 0);
        let y = match (inset.top, inset.bottom, containing.height) {
            (Size::Auto, Size::Auto, _) | (Size::Auto, _, None) => static_y,
            (Size::Auto, bottom, Some(containing_height)) => {
                containing.y + containing_height - resolve(bottom) - height
            }
            (top, _, _) => containing.y + resolve(top),
        };
        let mut placed = mem::replace(&mut self.layer, saved);
        placed.translate_from((0, 0), 0.0, y);
        let target = if is_fixed { &mut self.fixed } else { &mut self.overlay };
        target.commands.extend(placed.commands);
        target.links.extend(placed.links);
    }

    fn row(&mut self, node: &StyledNode, x: f32, y: f32, width: f32) -> f32 {
        let cells: Vec<&StyledNode> = node.children
            .iter()
            .filter(|child| child.style.display == Display::TableCell)
            .collect();
        let widths = self.column_widths(&cells, width);
        let mut cell_x = x;
        let mut height: f32 = 0.0;
        for (cell, cell_width) in cells.iter().zip(widths) {
            height = height.max(self.block(cell, cell_x, y, cell_width, 0));
            cell_x += cell_width;
        }
        height
    }

    fn column_widths(&self, cells: &[&StyledNode], width: f32) -> Vec<f32> {
        let preferred: Vec<f32> = cells.iter()
            .map(|cell| {
                let style = &cell.style;
                let edges = [style.padding.left, style.padding.right, style.border.left, style.border.right];
                let chrome = edges.iter().fold(0.0, |sum, &edge| sum + style.resolve(edge, width));
                match style.width {
                    Size::Auto => self.preferred_width(cell) + chrome,
                    size => style.resolve(size, width) + chrome,
                }
            })
            .collect();
        let total = preferred.iter().fold(0.0, |sum, cell_width| sum + cell_width);
        let last_auto = cells.iter().rposition(|cell| cell.style.width == Size::Auto);
        preferred.iter()
            .enumerate()
            .map(|(index, &cell_width)| {
                if total > width {
                    cell_width * width / total
                } else if Some(index) == last_auto {
                    cell_width + width - total
                } else {
                    cell_width
                }
            })
            .collect()
    }

    fn preferred_width(&self, node: &StyledNode) -> f32 {
        let mut items = Vec::new();
        let mut widest: f32 = 0.0;
        for child in &node.children {
            if is_block_level(child) {
                widest = widest.max(self.preferred_width(child));
            } else {
                collect_inline(child, &mut items);
            }
        }
        let inline_width = items.iter().fold(0.0, |sum, item| {
            sum +
            match *item {
                Item::Word(ref text, style) => self.measure(text, font_spec(style)),
                Item::Space(style) => self.measure(" ", font_spec(style)),
                Item::Field(..) => FIELD_WIDTH,
                Item::Break => 0.0,
            }
        });
        widest.max(inline_width)
    }

    fn marker(&mut self,
              style: &ComputedStyle,
              content_x: f32,
              content_y: f32,
              first_baseline: Option<f32>,
              list_index: usize) {
        let font = font_spec(style);
        let text = if style.ordered_list {
            format!("{}.", list_index)
        } else {
            "\u{2022}".to_string()
        };
        let width = self.measure(&text, font);
        let metrics = self.fonts.metrics(font);
        let line_height = style.font_size * style.line_height;
        let centered = content_y + (line_height - metrics.ascent - metrics.descent) / 2.0 + metrics.ascent;
        let baseline = first_baseline.unwrap_or(centered);
        self.layer.commands.push(Command::Text {
            x: content_x - width - MARKER_GAP,
            baseline: baseline,
            text: text,
            font: font,
            color: style.color,
        });
    }

    fn inline(&mut self, items: &[Item], x: f32, y: f32, width: f32, align: Align) -> f32 {
        let mut lines: Vec<Vec<Fragment>> = Vec::new();
        let mut line: Vec<Fragment> = Vec::new();
        let mut line_width = 0.0;
        let mut pending_space: Option<&ComputedStyle> = None;
        for item in items {
            match *item {
                Item::Break => {
                    lines.push(line);
                    line = Vec::new();
                    line_width = 0.0;
                    pending_space = None;
                }
                Item::Space(style) => {
                    if !line.is_empty() || style.preformatted {
                        pending_space = Some(style);
                    }
                }
                Item::Word(ref text, style) | Item::Field(ref text, style) => {
                    let is_field = match *item {
                        Item::Field(..) => true,
                        _ => false,
                    };
                    let font = font_spec(style);
                    let word_width = if is_field { FIELD_WIDTH } else { self.measure(text, font) };
                    let space_width = pending_space.map_or(0.0, |space| self.measure(" ", font_spec(space)));
                    let wraps = !style.preformatted && !line.is_empty() &&
                                line_width + space_width + word_width > width;
                    if wraps {
                        lines.push(line);
                        line = Vec::new();
                        line_width = 0.0;
                    } else if let Some(space_style) = pending_space {
                        line.push(Fragment {
                            text: " ".to_string(),
                            width: space_width,
                            style: space_style,
                            is_field: false,
                        });
                        line_width += space_width;
                    }
                    pending_space = None;
                    line.push(Fragment {
                        text: text.clone(),
                        width: word_width,
                        style: style,
                        is_field: is_field,
                    });
                    line_width += word_width;
                }
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        let mut cursor = y;
        for line in lines {
            cursor += self.line(merge(line), x, cursor, width, align);
        }
        cursor - y
    }

    fn line(&mut self, fragments: Vec<Fragment>, x: f32, y: f32, width: f32, align: Align) -> f32 {
        if fragments.is_empty() {
            return 0.0;
        }
        let mut ascent: f32 = 0.0;
        let mut descent: f32 = 0.0;
        let mut height: f32 = 0.0;
        for fragment in &fragments {
            let metrics = self.fonts.metrics(font_spec(fragment.style));
            ascent = ascent.max(metrics.ascent);
            descent = descent.max(metrics.descent);
            height = height.max(fragment.style.font_size * fragment.style.line_height);
        }
        height = height.max(ascent + descent);
        let baseline = y + (height - ascent - descent) / 2.0 + ascent;
        if self.first_baseline.is_none() {
            self.first_baseline = Some(baseline);
        }
        let used = fragments.iter().fold(0.0, |total, fragment| total + fragment.width);
        let mut cursor = x + match align {
            Align::Left => 0.0,
            Align::Center => ((width - used) / 2.0).max(0.0),
            Align::Right => (width - used).max(0.0),
        };
        for fragment in fragments {
            let style = fragment.style;
            if fragment.is_field {
                self.field(&fragment, cursor, y, height, baseline);
                cursor += fragment.width;
                continue;
            }
            if !style.background.is_transparent() {
                self.layer.commands.push(rect(cursor, y, fragment.width, height, style.background));
            }
            if style.underline {
                self.layer.commands.push(rect(cursor, baseline + 2.0, fragment.width, 1.0, style.color));
            }
            if let Some(ref href) = style.link {
                self.layer.links.push(LinkArea {
                    x: cursor,
                    y: y,
                    width: fragment.width,
                    height: height,
                    href: href.clone(),
                });
            }
            self.layer.commands.push(Command::Text {
                x: cursor,
                baseline: baseline,
                text: fragment.text,
                font: font_spec(style),
                color: style.color,
            });
            cursor += fragment.width;
        }
        height
    }

    fn field(&mut self, fragment: &Fragment, x: f32, y: f32, height: f32, baseline: f32) {
        let font = font_spec(fragment.style);
        let mut text = fragment.text.clone();
        while !text.is_empty() && self.measure(&text, font) > fragment.width - FIELD_PADDING * 2.0 {
            text.pop();
        }
        self.layer.commands.push(rect(x, y + 1.0, fragment.width, height - 2.0, Color::rgb(160, 160, 160)));
        self.layer.commands.push(rect(x + 1.0, y + 2.0, fragment.width - 2.0, height - 4.0, Color::rgb(255, 255, 255)));
        self.layer.commands.push(Command::Text {
            x: x + FIELD_PADDING,
            baseline: baseline,
            text: text,
            font: font,
            color: Color::rgb(117, 117, 117),
        });
    }

    fn measure(&self, text: &str, font: FontSpec) -> f32 {
        let key = (text.to_string(), font);
        if let Some(width) = self.widths.borrow().get(&key) {
            return *width;
        }
        let width = self.fonts.measure(text, font);
        self.widths.borrow_mut().insert(key, width);
        width
    }
}

fn merge(fragments: Vec<Fragment>) -> Vec<Fragment> {
    let mut merged: Vec<Fragment> = Vec::new();
    for fragment in fragments {
        let same_style = merged.last().map_or(false, |last| {
            !last.is_field && !fragment.is_field && same_run(last.style, fragment.style)
        });
        if same_style {
            let last = merged.last_mut().unwrap();
            last.text.push_str(&fragment.text);
            last.width += fragment.width;
        } else {
            merged.push(fragment);
        }
    }
    merged
}

fn same_run(a: &ComputedStyle, b: &ComputedStyle) -> bool {
    font_spec(a) == font_spec(b) && a.color == b.color && a.underline == b.underline &&
    a.background == b.background && a.link == b.link
}

fn collect_inline<'a>(node: &'a StyledNode, items: &mut Vec<Item<'a>>) {
    match node.node.kind {
        NodeKind::Text(ref text) => collect_text(text, &node.style, items),
        NodeKind::Element(ref element) => {
            match &element.tag[..] {
                "br" => items.push(Item::Break),
                "img" => {
                    if let Some(alt) = element.attributes.get("alt") {
                        if !alt.trim().is_empty() {
                            items.push(Item::Word(format!("[{}]", alt.trim()), &node.style));
                        }
                    }
                }
                "input" => collect_input(element, &node.style, items),
                _ => {
                    for child in &node.children {
                        if child.style.display != Display::None {
                            collect_inline(child, items);
                        }
                    }
                }
            }
        }
    }
}

fn collect_input<'a>(element: &Element, style: &'a ComputedStyle, items: &mut Vec<Item<'a>>) {
    let attribute = |name: &str| element.attributes.get(name).map(|value| value.trim().to_string());
    let input_type = attribute("type").unwrap_or(String::new()).to_lowercase();
    let value = attribute("value");
    match &input_type[..] {
        "hidden" => {}
        "checkbox" => items.push(Item::Word("\u{2610}".to_string(), style)),
        "radio" => items.push(Item::Word("\u{25cb}".to_string(), style)),
        "submit" | "button" | "reset" => {
            items.push(Item::Word(format!("[{}]", value.unwrap_or("Submit".to_string())), style))
        }
        _ => items.push(Item::Field(value.or(attribute("placeholder")).unwrap_or(String::new()), style)),
    }
}

fn collect_text<'a>(text: &str, style: &'a ComputedStyle, items: &mut Vec<Item<'a>>) {
    if style.preformatted {
        for (index, line) in text.split('\n').enumerate() {
            if index > 0 {
                items.push(Item::Break);
            }
            for (position, word) in line.split(' ').enumerate() {
                if position > 0 {
                    items.push(Item::Space(style));
                }
                if !word.is_empty() {
                    items.push(Item::Word(word.replace('\t', "    "), style));
                }
            }
        }
        return;
    }
    if text.starts_with(|c: char| c.is_whitespace()) {
        items.push(Item::Space(style));
    }
    let mut words = text.split_whitespace().peekable();
    while let Some(word) = words.next() {
        items.push(Item::Word(word.to_string(), style));
        if words.peek().is_some() || text.ends_with(|c: char| c.is_whitespace()) {
            items.push(Item::Space(style));
        }
    }
}

fn fixed_height(size: Size) -> f32 {
    match size {
        Size::Px(px) => px,
        _ => 0.0,
    }
}

fn horizontal_chrome(style: &ComputedStyle, containing_width: f32) -> f32 {
    let edges = [style.margin.left,
                 style.margin.right,
                 style.padding.left,
                 style.padding.right,
                 style.border.left,
                 style.border.right];
    edges.iter().fold(0.0, |sum, &edge| sum + style.resolve(edge, containing_width))
}

fn relative_offset(style: &ComputedStyle, containing_width: f32) -> (f32, f32) {
    let inset = style.placement.inset;
    let resolve = |size: Size| style.resolve(size, containing_width);
    let dx = if inset.left != Size::Auto { resolve(inset.left) } else { -resolve(inset.right) };
    let dy = if inset.top != Size::Auto { resolve(inset.top) } else { -resolve(inset.bottom) };
    (dx, dy)
}

fn font_spec(style: &ComputedStyle) -> FontSpec {
    FontSpec::new(style.font_size, style.bold, style.italic, style.monospace)
}

fn rect(x: f32, y: f32, width: f32, height: f32, color: Color) -> Command {
    Command::Rect {
        x: x,
        y: y,
        width: width,
        height: height,
        color: color,
    }
}

fn has_area(command: &Command) -> bool {
    match *command {
        Command::Rect { width, height, .. } => width > 0.0 && height > 0.0,
        Command::Text { .. } => true,
    }
}
