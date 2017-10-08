use std::cell::RefCell;
use std::collections::HashMap;
use std::mem;
use std::rc::Rc;

use css::Color;
use dom::{Element, NodeKind};
use image::{Image, Images};
use font::{Fonts, FontSpec};
use paint::Command;
use style::{Align, Clear, ComputedStyle, CrossAlign, Display, Float, Justify, Position, Size, StyledNode};

const MARKER_GAP: f32 = 6.0;
const FIELD_WIDTH: f32 = 150.0;
const FIELD_PADDING: f32 = 4.0;

pub struct Area<T> {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub target: T,
}

impl<T> Area<T> {
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }

    fn translate(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
    }
}

#[derive(Clone, Copy, Default)]
struct Mark {
    commands: usize,
    links: usize,
    hits: usize,
}

#[derive(Default)]
pub struct Layer {
    pub commands: Vec<Command>,
    pub links: Vec<Area<String>>,
    pub hits: Vec<Area<usize>>,
}

pub struct Page {
    pub content: Layer,
    pub fixed: Layer,
    pub height: f32,
    pub background: Color,
}

impl Page {
    pub fn blank() -> Page {
        Page {
            content: Layer::default(),
            fixed: Layer::default(),
            height: 0.0,
            background: Color::rgb(255, 255, 255),
        }
    }
}

impl Layer {
    pub fn link_at(&self, x: f32, y: f32) -> Option<&str> {
        self.links.iter().rev().find(|area| area.contains(x, y)).map(|area| &area.target[..])
    }

    pub fn node_boxes(&self) -> HashMap<usize, (f32, f32, f32, f32)> {
        let mut boxes: HashMap<usize, (f32, f32, f32, f32)> = HashMap::new();
        for area in &self.hits {
            let edges = (area.x, area.y, area.x + area.width, area.y + area.height);
            let merged = match boxes.get(&area.target) {
                Some(&(left, top, right, bottom)) => {
                    (left.min(edges.0), top.min(edges.1), right.max(edges.2), bottom.max(edges.3))
                }
                None => edges,
            };
            boxes.insert(area.target, merged);
        }
        boxes
    }

    pub fn node_top(&self, node_id: usize) -> Option<f32> {
        self.hits
            .iter()
            .filter(|area| area.target == node_id)
            .map(|area| area.y)
            .fold(None, min_of)
    }

    pub fn node_at(&self, x: f32, y: f32) -> Option<usize> {
        self.hits.iter().rev().find(|area| area.contains(x, y)).map(|area| area.target)
    }

    fn append(&mut self, other: Layer) {
        self.commands.extend(other.commands);
        self.links.extend(other.links);
        self.hits.extend(other.hits);
    }

    fn translate_from(&mut self, mark: Mark, dx: f32, dy: f32) {
        let end = self.mark();
        self.translate_range(mark, end, dx, dy);
    }

    fn translate_range(&mut self, start: Mark, end: Mark, dx: f32, dy: f32) {
        for command in &mut self.commands[start.commands..end.commands] {
            command.translate(dx, dy);
        }
        for link in &mut self.links[start.links..end.links] {
            link.translate(dx, dy);
        }
        for hit in &mut self.hits[start.hits..end.hits] {
            hit.translate(dx, dy);
        }
    }

    fn truncate(&mut self, mark: Mark) {
        self.commands.truncate(mark.commands);
        self.links.truncate(mark.links);
        self.hits.truncate(mark.hits);
    }

    fn mark(&self) -> Mark {
        Mark {
            commands: self.commands.len(),
            links: self.links.len(),
            hits: self.hits.len(),
        }
    }
}

#[derive(Clone, Copy)]
struct FloatBox {
    side: Float,
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
}

impl FloatBox {
    fn spans(&self, y: f32) -> bool {
        self.top <= y && y < self.bottom
    }
}

#[derive(Clone, Copy)]
struct ContainingBlock {
    x: f32,
    y: f32,
    width: f32,
    height: Option<f32>,
}

pub fn layout(root: &StyledNode, fonts: &Fonts, images: &Images, viewport_width: f32, viewport_height: f32) -> Page {
    let viewport = ContainingBlock {
        x: 0.0,
        y: 0.0,
        width: viewport_width,
        height: Some(viewport_height),
    };
    let mut engine = Engine {
        fonts: fonts,
        images: images,
        widths: RefCell::new(HashMap::new()),
        layer: Layer::default(),
        overlay: Layer::default(),
        fixed: Layer::default(),
        first_baseline: None,
        viewport: viewport,
        positioned: vec![viewport],
        floats: Vec::new(),
    };
    let flow_height = engine.block(root, 0.0, 0.0, viewport_width, 0);
    let height = engine.floats.iter().fold(flow_height, |tallest, float| tallest.max(float.bottom));
    let mut content = engine.layer;
    content.append(engine.overlay);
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
        _ if node.style.placement.float != Float::None => true,
        Display::Block | Display::ListItem | Display::TableRow | Display::TableCell | Display::Flex => true,
        Display::InlineBlock => false,
        Display::Inline => node.children.iter().any(is_block_level),
    }
}

enum Item<'a> {
    Word(String, &'a ComputedStyle),
    Space(&'a ComputedStyle),
    Field(String, FieldTone, &'a ComputedStyle),
    Block(&'a StyledNode<'a>),
    Image(&'a StyledNode<'a>),
    Break,
}

enum FlexItem<'a> {
    Element(&'a StyledNode<'a>),
    Text(Vec<Item<'a>>, &'a ComputedStyle),
}

impl<'a> FlexItem<'a> {
    fn style(&self) -> &ComputedStyle {
        match *self {
            FlexItem::Element(node) => &node.style,
            FlexItem::Text(_, style) => style,
        }
    }
}

fn flex_items<'a>(node: &'a StyledNode<'a>) -> Vec<FlexItem<'a>> {
    let mut items = Vec::new();
    let mut text = Vec::new();
    for child in &node.children {
        let style = &child.style;
        if style.display == Display::None || style.placement.is_out_of_flow() {
            continue;
        }
        match child.node.kind {
            NodeKind::Element(_) => {
                if text.iter().any(is_word) {
                    items.push(FlexItem::Text(mem::replace(&mut text, Vec::new()), &node.style));
                }
                text.clear();
                items.push(FlexItem::Element(child));
            }
            NodeKind::Text(_) => collect_inline(child, &mut text),
        }
    }
    if text.iter().any(is_word) {
        items.push(FlexItem::Text(text, &node.style));
    }
    items
}

fn is_word(item: &Item) -> bool {
    match *item {
        Item::Word(..) | Item::Field(..) | Item::Block(_) | Item::Image(_) => true,
        Item::Space(_) | Item::Break => false,
    }
}

#[derive(Clone, Copy)]
enum FragmentKind<'a> {
    Text,
    Field(FieldTone),
    Block(&'a StyledNode<'a>),
    Image(&'a StyledNode<'a>),
}

#[derive(Clone, Copy)]
enum FieldTone {
    Value,
    Placeholder,
}

struct Fragment<'a> {
    text: String,
    width: f32,
    style: &'a ComputedStyle,
    kind: FragmentKind<'a>,
}

impl<'a> Fragment<'a> {
    fn is_text(&self) -> bool {
        match self.kind {
            FragmentKind::Text => true,
            _ => false,
        }
    }
}

struct Engine<'f> {
    fonts: &'f Fonts,
    images: &'f Images,
    widths: RefCell<HashMap<(String, FontSpec), f32>>,
    layer: Layer,
    overlay: Layer,
    fixed: Layer,
    first_baseline: Option<f32>,
    viewport: ContainingBlock,
    positioned: Vec<ContainingBlock>,
    floats: Vec<FloatBox>,
}

impl<'f> Engine<'f> {
    fn block(&mut self, node: &StyledNode, x: f32, y: f32, containing_width: f32, list_index: usize) -> f32 {
        let style = &node.style;
        let start = self.layer.mark();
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

        let floats_before = self.floats.len();
        let outer_baseline = self.first_baseline.take();
        let flow_height = match style.display {
            _ if is_image(node) => self.inline(&[Item::Image(node)], content_x, content_y, width, style.text_align),
            Display::TableRow => self.row(node, content_x, content_y, width),
            Display::Flex if style.flex.column => self.flex_column(node, content_x, content_y, width),
            Display::Flex => self.flex_row(node, content_x, content_y, width),
            _ => self.children(node, content_x, content_y, width),
        };
        if style.display == Display::Flex {
            for child in node.children.iter().filter(|child| child.style.placement.is_out_of_flow()) {
                self.out_of_flow(child, content_x, content_y);
            }
        }
        let mut content_height = flow_height.max(fixed_height(style.min_height)).max(fixed_height(style.height));
        if style.placement.contains_floats {
            for float in &self.floats[floats_before..] {
                content_height = content_height.max(float.bottom - content_y);
            }
        }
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
        if let Some(node_id) = style.node_id {
            self.layer.hits.insert(start.hits, area(box_x, box_y, box_width, box_height, node_id));
        }
        if !style.is_visible {
            self.layer.truncate(start);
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
                cursor = cursor.max(self.clearance(child.style.placement.clear));
                if child.style.placement.float != Float::None {
                    self.place_float(child, x, cursor, width);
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

    fn flex_row(&mut self, node: &StyledNode, x: f32, y: f32, width: f32) -> f32 {
        let flex = node.style.flex;
        let gap = node.style.resolve(flex.gap, width);
        let items = flex_items(node);
        let bases: Vec<f32> = items.iter().map(|item| self.flex_basis(item, width).min(width)).collect();
        let mut cursor = y;
        let mut start = 0;
        while start < items.len() {
            let mut end = start + 1;
            let mut used = bases[start];
            while end < items.len() && (!flex.wrap || used + gap + bases[end] <= width) {
                used += gap + bases[end];
                end += 1;
            }
            cursor += self.flex_line(&items[start..end], &bases[start..end], x, cursor, width, gap, flex.justify, flex.align);
            if end < items.len() {
                cursor += gap;
            }
            start = end;
        }
        cursor - y
    }

    fn flex_line(&mut self,
                 items: &[FlexItem],
                 bases: &[f32],
                 x: f32,
                 y: f32,
                 width: f32,
                 gap: f32,
                 justify: Justify,
                 align: CrossAlign)
                 -> f32 {
        let count = items.len() as f32;
        let total_base = bases.iter().fold(0.0, |sum, base| sum + base);
        let free = width - total_base - gap * (count - 1.0);
        let total_grow = items.iter().fold(0.0, |sum, item| sum + item.style().flex.grow);
        let sizes: Vec<f32> = bases.iter()
            .zip(items)
            .map(|(&base, item)| {
                if free > 0.0 && total_grow > 0.0 {
                    base + free * item.style().flex.grow / total_grow
                } else if free < 0.0 && total_base > 0.0 {
                    (base + free * base / total_base).max(0.0)
                } else {
                    base
                }
            })
            .collect();
        let leftover = if total_grow > 0.0 { 0.0 } else { free.max(0.0) };
        let (mut item_x, spacing) = match justify {
            Justify::Start => (x, gap),
            Justify::Center => (x + leftover / 2.0, gap),
            Justify::End => (x + leftover, gap),
            Justify::SpaceBetween if count > 1.0 => (x, gap + leftover / (count - 1.0)),
            Justify::SpaceBetween => (x, gap),
            Justify::SpaceAround => (x + leftover / count / 2.0, gap + leftover / count),
        };
        let mut placed = Vec::new();
        let mut line_height: f32 = 0.0;
        for (item, &size) in items.iter().zip(&sizes) {
            let start = self.layer.mark();
            let height = self.flex_item(item, item_x, y, size);
            placed.push((start, self.layer.mark(), height));
            line_height = line_height.max(height);
            item_x += size + spacing;
        }
        for &(start, end, height) in &placed {
            let dy = match align {
                CrossAlign::Center => (line_height - height) / 2.0,
                CrossAlign::End => line_height - height,
                CrossAlign::Start | CrossAlign::Stretch => 0.0,
            };
            if dy > 0.0 {
                self.layer.translate_range(start, end, 0.0, dy);
            }
        }
        line_height
    }

    fn flex_column(&mut self, node: &StyledNode, x: f32, y: f32, width: f32) -> f32 {
        let flex = node.style.flex;
        let gap = node.style.resolve(flex.gap, width);
        let mut cursor = y;
        for (index, item) in flex_items(node).iter().enumerate() {
            if index > 0 {
                cursor += gap;
            }
            let item_width = match flex.align {
                CrossAlign::Stretch => width,
                _ => self.flex_basis(item, width).min(width),
            };
            let offset = match flex.align {
                CrossAlign::Center => (width - item_width) / 2.0,
                CrossAlign::End => width - item_width,
                CrossAlign::Start | CrossAlign::Stretch => 0.0,
            };
            cursor += self.flex_item(item, x + offset, cursor, item_width);
        }
        cursor - y
    }

    fn flex_basis(&self, item: &FlexItem, width: f32) -> f32 {
        match *item {
            FlexItem::Text(ref items, _) => self.inline_width(items),
            FlexItem::Element(node) => {
                let style = &node.style;
                let chrome = horizontal_chrome(style, width);
                match (style.flex.basis, style.width) {
                    (Size::Auto, Size::Auto) => self.preferred_width(node) + chrome,
                    (Size::Auto, size) | (size, _) => style.resolve(size, width) + chrome,
                }
            }
        }
    }

    fn flex_item(&mut self, item: &FlexItem, x: f32, y: f32, width: f32) -> f32 {
        match *item {
            FlexItem::Text(ref items, style) => self.inline(items, x, y, width, style.text_align),
            FlexItem::Element(node) => self.block(node, x, y, width, 0),
        }
    }

    fn place_float(&mut self, node: &StyledNode, x: f32, y: f32, width: f32) {
        let style = &node.style;
        let fit = match style.width {
            Size::Auto => (self.preferred_width(node) + horizontal_chrome(style, width)).min(width),
            size => style.resolve(size, width) + horizontal_chrome(style, width),
        };
        let mut top = y;
        let (mut left, mut right) = self.float_edges(top, x, x + width);
        while right - left < fit {
            let next = self.floats.iter().filter(|float| float.spans(top)).map(|float| float.bottom).fold(None, min_of);
            match next {
                Some(bottom) => top = bottom,
                None => break,
            }
            let edges = self.float_edges(top, x, x + width);
            left = edges.0;
            right = edges.1;
        }
        let box_x = if style.placement.float == Float::Left { left } else { right - fit };
        let saved = mem::replace(&mut self.layer, Layer::default());
        let height = self.block(node, box_x, top, fit, 0);
        let placed = mem::replace(&mut self.layer, saved);
        self.overlay.append(placed);
        self.floats.push(FloatBox {
            side: style.placement.float,
            left: box_x,
            right: box_x + fit,
            top: top,
            bottom: top + height,
        });
    }

    fn float_edges(&self, y: f32, left: f32, right: f32) -> (f32, f32) {
        let mut edges = (left, right);
        for float in self.floats.iter().filter(|float| float.spans(y)) {
            if float.right <= left || float.left >= right {
                continue;
            }
            match float.side {
                Float::Left => edges.0 = edges.0.max(float.right),
                Float::Right => edges.1 = edges.1.min(float.left),
                Float::None => {}
            }
        }
        edges
    }

    fn clearance(&self, clear: Clear) -> f32 {
        self.floats
            .iter()
            .filter(|float| {
                match clear {
                    Clear::Both => true,
                    Clear::Left => float.side == Float::Left,
                    Clear::Right => float.side == Float::Right,
                    Clear::None => false,
                }
            })
            .fold(0.0, |lowest, float| lowest.max(float.bottom))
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
        placed.translate_from(Mark::default(), 0.0, y);
        let target = if is_fixed { &mut self.fixed } else { &mut self.overlay };
        target.append(placed);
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
        if node.style.display == Display::Flex {
            return self.preferred_flex_width(node);
        }
        let mut items = Vec::new();
        let mut widest: f32 = 0.0;
        for child in &node.children {
            if is_block_level(child) {
                widest = widest.max(self.preferred_width(child));
            } else {
                collect_inline(child, &mut items);
            }
        }
        widest.max(self.inline_width(&items))
    }

    fn image_box(&self, node: &StyledNode, containing_width: f32) -> Option<(Rc<Image>, f32, f32)> {
        let element = match node.node.kind {
            NodeKind::Element(ref element) => element,
            NodeKind::Text(_) => return None,
        };
        let image = match element.attributes.get("src").and_then(|source| self.images.get(source)) {
            Some(image) => image,
            None => return None,
        };
        let style = &node.style;
        let declared_width = match style.width {
            Size::Auto => None,
            size => Some(style.resolve(size, containing_width)),
        };
        let declared_height = match style.height {
            Size::Px(px) => Some(px),
            _ => element.attributes.get("height").and_then(|height| height.trim().parse::<f32>().ok()),
        };
        let ratio = if image.width > 0.0 { image.height / image.width } else { 1.0 };
        let (width, height) = match (declared_width, declared_height) {
            (Some(width), Some(height)) => (width, height),
            (Some(width), None) => (width, width * ratio),
            (None, Some(height)) => (height / ratio, height),
            (None, None) => (image.width, image.height),
        };
        let max_width = match style.max_width {
            Size::Auto => width,
            size => style.resolve(size, containing_width),
        };
        if width > max_width && max_width > 0.0 {
            return Some((image, max_width, height * max_width / width));
        }
        Some((image, width, height))
    }

    fn image(&mut self, fragment: &Fragment, image: Rc<Image>, x: f32, y: f32, width: f32, height: f32) {
        if let Some(ref href) = fragment.style.link {
            self.layer.links.push(area(x, y, width, height, href.clone()));
        }
        self.layer.commands.push(Command::Image {
            x: x,
            y: y,
            width: width,
            height: height,
            image: image,
        });
    }

    fn inline_block_width(&self, node: &StyledNode, width: f32) -> f32 {
        let style = &node.style;
        let chrome = horizontal_chrome(style, width);
        let content = match style.width {
            Size::Auto => self.preferred_width(node),
            size => style.resolve(size, width),
        };
        (content + chrome).min(width)
    }

    fn preferred_flex_width(&self, node: &StyledNode) -> f32 {
        let flex = node.style.flex;
        let gap = node.style.resolve(flex.gap, 0.0);
        let bases: Vec<f32> = flex_items(node).iter().map(|item| self.flex_basis(item, 0.0)).collect();
        if flex.column {
            return bases.iter().fold(0.0, |widest, &base| widest.max(base));
        }
        let gaps = gap * (bases.len().saturating_sub(1)) as f32;
        bases.iter().fold(gaps, |sum, base| sum + base)
    }

    fn inline_width(&self, items: &[Item]) -> f32 {
        items.iter().fold(0.0, |sum, item| {
            sum +
            match *item {
                Item::Word(ref text, style) => self.measure(text, font_spec(style)),
                Item::Space(style) => self.measure(" ", font_spec(style)),
                Item::Field(..) => FIELD_WIDTH,
                Item::Block(node) => self.preferred_width(node) + horizontal_chrome(&node.style, 0.0),
                Item::Image(node) => self.image_box(node, 0.0).map_or(0.0, |(_, width, _)| width),
                Item::Break => 0.0,
            }
        })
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
        let mut cursor = y;
        let (mut line_x, mut line_width) = self.line_box(cursor, x, width);
        let mut line: Vec<Fragment> = Vec::new();
        let mut used = 0.0;
        let mut pending_space: Option<&ComputedStyle> = None;
        for item in items {
            match *item {
                Item::Break => {
                    cursor += self.line(merge(mem::replace(&mut line, Vec::new())), line_x, cursor, line_width, align);
                    let next = self.line_box(cursor, x, width);
                    line_x = next.0;
                    line_width = next.1;
                    used = 0.0;
                    pending_space = None;
                }
                Item::Space(style) => {
                    if !line.is_empty() || style.preformatted {
                        pending_space = Some(style);
                    }
                }
                Item::Word(..) | Item::Field(..) | Item::Block(..) | Item::Image(..) => {
                    let (text, style, kind) = match *item {
                        Item::Word(ref text, style) => (text.clone(), style, FragmentKind::Text),
                        Item::Field(ref text, tone, style) => (text.clone(), style, FragmentKind::Field(tone)),
                        Item::Block(node) => (String::new(), &node.style, FragmentKind::Block(node)),
                        Item::Image(node) if self.image_box(node, width).is_some() => {
                            (String::new(), &node.style, FragmentKind::Image(node))
                        }
                        Item::Image(node) => {
                            match alt_text(node) {
                                Some(alt) => (alt, &node.style, FragmentKind::Text),
                                None => continue,
                            }
                        }
                        _ => unreachable!(),
                    };
                    let item_width = match kind {
                        FragmentKind::Text => self.measure(&text, font_spec(style)),
                        FragmentKind::Field(_) => FIELD_WIDTH,
                        FragmentKind::Block(node) => self.inline_block_width(node, width),
                        FragmentKind::Image(node) => self.image_box(node, width).map_or(0.0, |(_, width, _)| width),
                    };
                    let space_width = pending_space.map_or(0.0, |space| self.measure(" ", font_spec(space)));
                    let wraps = !style.preformatted && !line.is_empty() &&
                                used + space_width + item_width > line_width;
                    if wraps {
                        cursor += self.line(merge(mem::replace(&mut line, Vec::new())),
                                            line_x,
                                            cursor,
                                            line_width,
                                            align);
                        let next = self.line_box(cursor, x, width);
                        line_x = next.0;
                        line_width = next.1;
                        used = 0.0;
                    } else if let Some(space_style) = pending_space {
                        line.push(Fragment {
                            text: " ".to_string(),
                            width: space_width,
                            style: space_style,
                            kind: FragmentKind::Text,
                        });
                        used += space_width;
                    }
                    pending_space = None;
                    line.push(Fragment {
                        text: text,
                        width: item_width,
                        style: style,
                        kind: kind,
                    });
                    used += item_width;
                }
            }
        }
        cursor += self.line(merge(line), line_x, cursor, line_width, align);
        cursor - y
    }

    fn line_box(&self, y: f32, x: f32, width: f32) -> (f32, f32) {
        let (left, right) = self.float_edges(y, x, x + width);
        (left, (right - left).max(0.0))
    }

    fn line(&mut self, fragments: Vec<Fragment>, x: f32, y: f32, width: f32, align: Align) -> f32 {
        if fragments.is_empty() {
            return 0.0;
        }
        let mut ascent: f32 = 0.0;
        let mut descent: f32 = 0.0;
        let mut height: f32 = 0.0;
        let mut blocks = Vec::new();
        for fragment in &fragments {
            if let FragmentKind::Image(node) = fragment.kind {
                let image_height = self.image_box(node, width).map_or(0.0, |(_, _, height)| height);
                ascent = ascent.max(image_height);
                continue;
            }
            if let FragmentKind::Block(node) = fragment.kind {
                let saved = mem::replace(&mut self.layer, Layer::default());
                let outer_baseline = self.first_baseline.take();
                let block_height = self.block(node, 0.0, 0.0, fragment.width, 0);
                let inner_baseline = self.first_baseline.unwrap_or(block_height);
                self.first_baseline = outer_baseline;
                blocks.push((mem::replace(&mut self.layer, saved), inner_baseline));
                ascent = ascent.max(inner_baseline);
                descent = descent.max(block_height - inner_baseline);
                continue;
            }
            let metrics = self.fonts.metrics(font_spec(fragment.style));
            ascent = ascent.max(metrics.ascent);
            descent = descent.max(metrics.descent);
            height = height.max(fragment.style.font_size * fragment.style.line_height);
        }
        height = height.max(ascent + descent);
        let mut blocks = blocks.into_iter();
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
            if let Some(node_id) = style.node_id {
                self.layer.hits.push(area(cursor, y, fragment.width, height, node_id));
            }
            match fragment.kind {
                FragmentKind::Field(tone) => {
                    self.field(&fragment, tone, cursor, y, height, baseline);
                    cursor += fragment.width;
                    continue;
                }
                FragmentKind::Image(node) => {
                    if let Some((image, image_width, image_height)) = self.image_box(node, width) {
                        self.image(&fragment, image, cursor, baseline - image_height, image_width, image_height);
                    }
                    cursor += fragment.width;
                    continue;
                }
                FragmentKind::Block(_) => {
                    let (mut placed, inner_baseline) = blocks.next().unwrap();
                    placed.translate_from(Mark::default(), cursor, baseline - inner_baseline);
                    self.layer.append(placed);
                    cursor += fragment.width;
                    continue;
                }
                FragmentKind::Text => {}
            }
            if !style.background.is_transparent() {
                self.layer.commands.push(rect(cursor, y, fragment.width, height, style.background));
            }
            if style.underline {
                self.layer.commands.push(rect(cursor, baseline + 2.0, fragment.width, 1.0, style.color));
            }
            if let Some(ref href) = style.link {
                self.layer.links.push(area(cursor, y, fragment.width, height, href.clone()));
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

    fn field(&mut self, fragment: &Fragment, tone: FieldTone, x: f32, y: f32, height: f32, baseline: f32) {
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
            color: match tone {
                FieldTone::Value => Color::rgb(0, 0, 0),
                FieldTone::Placeholder => Color::rgb(117, 117, 117),
            },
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
            last.is_text() && fragment.is_text() && same_run(last.style, fragment.style)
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

fn collect_inline<'a>(node: &'a StyledNode<'a>, items: &mut Vec<Item<'a>>) {
    if node.style.display == Display::InlineBlock {
        items.push(Item::Block(node));
        return;
    }
    match node.node.kind {
        NodeKind::Text(ref text) => collect_text(text, &node.style, items),
        NodeKind::Element(ref element) => {
            match &element.tag[..] {
                "br" => items.push(Item::Break),
                "img" => items.push(Item::Image(node)),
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
        "checkbox" | "radio" => {
            let is_checked = element.attributes.contains_key("checked");
            let mark = match (&input_type[..], is_checked) {
                ("checkbox", true) => "\u{2611}",
                ("checkbox", false) => "\u{2610}",
                (_, true) => "\u{25c9}",
                (_, false) => "\u{25cb}",
            };
            items.push(Item::Word(mark.to_string(), style))
        }
        "submit" | "button" | "reset" => {
            items.push(Item::Word(format!("[{}]", value.unwrap_or("Submit".to_string())), style))
        }
        _ => {
            let is_focused = element.attributes.contains_key("data-snag-focused");
            let (shown, tone) = match value {
                Some(ref text) if !text.is_empty() && input_type == "password" => {
                    (text.chars().map(|_| '\u{2022}').collect(), FieldTone::Value)
                }
                Some(ref text) if !text.is_empty() => (text.clone(), FieldTone::Value),
                _ if is_focused => (String::new(), FieldTone::Value),
                _ => (attribute("placeholder").unwrap_or(String::new()), FieldTone::Placeholder),
            };
            let caret = if is_focused { "|" } else { "" };
            items.push(Item::Field(format!("{}{}", shown, caret), tone, style))
        }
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

fn is_image(node: &StyledNode) -> bool {
    match node.node.kind {
        NodeKind::Element(ref element) => element.tag == "img",
        NodeKind::Text(_) => false,
    }
}

fn area<T>(x: f32, y: f32, width: f32, height: f32, target: T) -> Area<T> {
    Area {
        x: x,
        y: y,
        width: width,
        height: height,
        target: target,
    }
}

fn alt_text(node: &StyledNode) -> Option<String> {
    match node.node.kind {
        NodeKind::Element(ref element) => {
            element.attributes
                .get("alt")
                .map(|alt| alt.trim())
                .and_then(|alt| if alt.is_empty() { None } else { Some(format!("[{}]", alt)) })
        }
        NodeKind::Text(_) => None,
    }
}

fn min_of(lowest: Option<f32>, value: f32) -> Option<f32> {
    Some(lowest.map_or(value, |current| current.min(value)))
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
        Command::Rect { width, height, .. } | Command::Image { width, height, .. } => width > 0.0 && height > 0.0,
        Command::Text { .. } => true,
    }
}

#[cfg(test)]
mod tests {
    use font::Fonts;
    use html;
    use image::Images;
    use style::Styler;
    use url::Url;

    #[test]
    fn finds_the_innermost_node_under_a_point() {
        let document = html::parse("<body data-snag-id=1><p data-snag-id=2>click <b data-snag-id=3>here</b></p></body>");
        let base = Url::parse("http://example.com/").unwrap();
        let styled = Styler::new(Vec::new()).style(&document);
        let page = super::layout(&styled, &Fonts::new(), &Images::fetch_all(&document, &base), 400.0, 300.0);
        let bold = page.content.hits.iter().find(|area| area.target == 3).unwrap();
        assert_eq!(page.content.node_at(bold.x + 1.0, bold.y + 1.0), Some(3));
    }
}
