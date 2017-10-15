use std::rc::Rc;

use css::{self, Color, Compound, Declaration, Selector, Specificity, Stylesheet, Unit, Value};
use dom::{Element, Node, NodeKind};

const DEFAULT_FONT_SIZE: f32 = 16.0;
const USER_AGENT_CSS: &'static str = include_str!("ua.css");

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Display {
    Block,
    Inline,
    ListItem,
    TableRow,
    TableCell,
    Flex,
    InlineBlock,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Justify {
    Start,
    Center,
    End,
    SpaceBetween,
    SpaceAround,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CrossAlign {
    Stretch,
    Start,
    Center,
    End,
}

#[derive(Clone, Copy, Debug)]
pub struct Flex {
    pub column: bool,
    pub wrap: bool,
    pub justify: Justify,
    pub align: CrossAlign,
    pub grow: f32,
    pub basis: Size,
    pub gap: Size,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Position {
    Static,
    Relative,
    Absolute,
    Fixed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Float {
    None,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Clear {
    None,
    Left,
    Right,
    Both,
}

#[derive(Clone, Copy, Debug)]
pub struct Placement {
    pub position: Position,
    pub inset: Edges,
    pub float: Float,
    pub clear: Clear,
    pub contains_floats: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    Auto,
    Px(f32),
    Percent(f32),
}

#[derive(Clone, Copy, Debug)]
pub struct Edges {
    pub top: Size,
    pub right: Size,
    pub bottom: Size,
    pub left: Size,
}

#[derive(Clone, Debug)]
pub struct ComputedStyle {
    pub display: Display,
    pub color: Color,
    pub background: Color,
    pub font_size: f32,
    pub bold: bool,
    pub italic: bool,
    pub monospace: bool,
    pub underline: bool,
    pub preformatted: bool,
    pub line_height: f32,
    pub text_align: Align,
    pub list_marker: bool,
    pub ordered_list: bool,
    pub margin: Edges,
    pub padding: Edges,
    pub border: Edges,
    pub border_color: Color,
    pub width: Size,
    pub max_width: Size,
    pub height: Size,
    pub min_height: Size,
    pub placement: Placement,
    pub flex: Flex,
    pub is_visible: bool,
    pub link: Option<String>,
    pub node_id: Option<usize>,
}

pub struct StyledNode<'a> {
    pub node: &'a Node,
    pub style: ComputedStyle,
    pub children: Vec<StyledNode<'a>>,
}

impl Edges {
    fn uniform(size: Size) -> Edges {
        Edges {
            top: size,
            right: size,
            bottom: size,
            left: size,
        }
    }

    fn zero() -> Edges {
        Edges::uniform(Size::Px(0.0))
    }
}

impl Flex {
    fn initial() -> Flex {
        Flex {
            column: false,
            wrap: false,
            justify: Justify::Start,
            align: CrossAlign::Stretch,
            grow: 0.0,
            basis: Size::Auto,
            gap: Size::Px(0.0),
        }
    }
}

impl Placement {
    fn normal_flow() -> Placement {
        Placement {
            position: Position::Static,
            inset: Edges::uniform(Size::Auto),
            float: Float::None,
            clear: Clear::None,
            contains_floats: false,
        }
    }

    pub fn is_out_of_flow(&self) -> bool {
        self.position == Position::Absolute || self.position == Position::Fixed
    }
}

impl ComputedStyle {
    pub fn root() -> ComputedStyle {
        ComputedStyle {
            display: Display::Block,
            color: Color::rgb(0, 0, 0),
            background: Color { r: 0, g: 0, b: 0, a: 0 },
            font_size: DEFAULT_FONT_SIZE,
            bold: false,
            italic: false,
            monospace: false,
            underline: false,
            preformatted: false,
            line_height: 1.25,
            text_align: Align::Left,
            list_marker: true,
            ordered_list: false,
            margin: Edges::zero(),
            padding: Edges::zero(),
            border: Edges::zero(),
            border_color: Color::rgb(0, 0, 0),
            width: Size::Auto,
            max_width: Size::Auto,
            height: Size::Auto,
            min_height: Size::Auto,
            placement: Placement::normal_flow(),
            flex: Flex::initial(),
            is_visible: true,
            link: None,
            node_id: None,
        }
    }

    fn inherit(&self) -> ComputedStyle {
        let mut child = ComputedStyle::root();
        child.display = Display::Inline;
        child.color = self.color;
        child.font_size = self.font_size;
        child.bold = self.bold;
        child.italic = self.italic;
        child.monospace = self.monospace;
        child.underline = self.underline;
        child.preformatted = self.preformatted;
        child.line_height = self.line_height;
        child.text_align = self.text_align;
        child.list_marker = self.list_marker;
        child.ordered_list = self.ordered_list;
        child.border_color = self.color;
        child.is_visible = self.is_visible;
        child.link = self.link.clone();
        child.node_id = self.node_id;
        child
    }

    pub fn resolve(&self, size: Size, containing_width: f32) -> f32 {
        match size {
            Size::Auto => 0.0,
            Size::Px(px) => px,
            Size::Percent(percent) => containing_width * percent / 100.0,
        }
    }
}

pub struct Styler {
    sheets: Vec<(Origin, Rc<Stylesheet>)>,
}

#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Origin {
    UserAgent,
    Presentational,
    Author,
    Inline,
}

struct Matched<'a> {
    rank: (bool, Origin, Specificity, usize),
    declaration: &'a Declaration,
}

impl Styler {
    pub fn new(author_sheets: Vec<Rc<Stylesheet>>) -> Styler {
        let mut sheets = vec![(Origin::UserAgent, Rc::new(css::parse(USER_AGENT_CSS)))];
        for sheet in author_sheets {
            sheets.push((Origin::Author, sheet));
        }
        Styler { sheets: sheets }
    }

    pub fn style<'a>(&self, root: &'a Node) -> StyledNode<'a> {
        let mut ancestors = Vec::new();
        self.style_node(root, &ComputedStyle::root(), &mut ancestors)
    }

    fn style_node<'a>(&self,
                      node: &'a Node,
                      parent: &ComputedStyle,
                      ancestors: &mut Vec<&'a Element>)
                      -> StyledNode<'a> {
        let style = match node.kind {
            NodeKind::Element(ref element) => self.compute(element, parent, ancestors),
            NodeKind::Text(_) => text_style(parent),
        };
        let mut children = Vec::new();
        if let NodeKind::Element(ref element) = node.kind {
            if style.display != Display::None {
                ancestors.push(element);
                for child in &node.children {
                    children.push(self.style_node(child, &style, ancestors));
                }
                ancestors.pop();
            }
        }
        StyledNode {
            node: node,
            style: style,
            children: children,
        }
    }

    fn compute(&self, element: &Element, parent: &ComputedStyle, ancestors: &[&Element]) -> ComputedStyle {
        let mut style = parent.inherit();
        if let Some(node_id) = element.attributes.get("data-snag-id").and_then(|id| id.parse().ok()) {
            style.node_id = Some(node_id);
        }
        if element.tag == "a" {
            if let Some(href) = element.attributes.get("href") {
                style.link = Some(href.clone());
            }
        }
        let inline_declarations = element.attributes
            .get("style")
            .map(|text| css::parse_declarations(text))
            .unwrap_or(Vec::new());
        let hints = presentational_hints(element);
        let mut matched = self.matching_declarations(element, ancestors);
        for (order, declaration) in hints.iter().enumerate() {
            matched.push(Matched {
                rank: (false, Origin::Presentational, (0, 0, 0), order),
                declaration: declaration,
            });
        }
        for (order, declaration) in inline_declarations.iter().enumerate() {
            matched.push(Matched {
                rank: (declaration.important, Origin::Inline, (0, 0, 0), order),
                declaration: declaration,
            });
        }
        matched.sort_by(|a, b| a.rank.partial_cmp(&b.rank).unwrap());
        for entry in matched.iter().filter(|entry| is_font_size(entry.declaration)) {
            apply_font_size(&mut style, parent, &entry.declaration.values);
        }
        for entry in matched.iter().filter(|entry| entry.declaration.name != "font-size") {
            apply(&mut style, entry.declaration);
        }
        if element.attributes.contains_key("hidden") {
            style.display = Display::None;
        }
        style
    }

    fn matching_declarations<'s>(&'s self, element: &Element, ancestors: &[&Element]) -> Vec<Matched<'s>> {
        let mut matched = Vec::new();
        let mut order = 0;
        for &(origin, ref sheet) in &self.sheets {
            for rule in &sheet.rules {
                let specificity = rule.selectors
                    .iter()
                    .filter(|selector| selector_matches(selector, element, ancestors))
                    .map(|selector| selector.specificity())
                    .max();
                if let Some(specificity) = specificity {
                    for declaration in &rule.declarations {
                        order += 1;
                        matched.push(Matched {
                            rank: (declaration.important, origin, specificity, order),
                            declaration: declaration,
                        });
                    }
                }
            }
        }
        matched
    }
}

fn text_style(parent: &ComputedStyle) -> ComputedStyle {
    let mut style = parent.inherit();
    if parent.display == Display::Inline {
        style.background = parent.background;
    }
    style
}

fn presentational_hints(element: &Element) -> Vec<Declaration> {
    let mut css_text = String::new();
    for &(attribute, property) in PRESENTATIONAL_ATTRIBUTES {
        if let Some(value) = element.attributes.get(attribute) {
            let value = value.trim();
            let is_number = value.parse::<f32>().is_ok();
            let unit = if is_number && property == "width" { "px" } else { "" };
            css_text.push_str(&format!("{}: {}{};", property, value, unit));
        }
    }
    css::parse_declarations(&css_text)
}

const PRESENTATIONAL_ATTRIBUTES: &'static [(&'static str, &'static str)] = &[
    ("bgcolor", "background-color"),
    ("color", "color"),
    ("width", "width"),
    ("align", "text-align"),
];

fn selector_matches(selector: &Selector, element: &Element, ancestors: &[&Element]) -> bool {
    let (last, rest) = match selector.compounds.split_last() {
        Some(split) => split,
        None => return false,
    };
    if !compound_matches(last, element) {
        return false;
    }
    let mut remaining = rest.iter().rev().peekable();
    for ancestor in ancestors.iter().rev() {
        let is_match = match remaining.peek() {
            Some(compound) => compound_matches(compound, ancestor),
            None => break,
        };
        if is_match {
            remaining.next();
        }
    }
    remaining.peek().is_none()
}

fn compound_matches(compound: &Compound, element: &Element) -> bool {
    if compound.tag.as_ref().map_or(false, |tag| *tag != element.tag) {
        return false;
    }
    if compound.id.as_ref().map_or(false, |id| Some(id) != element.id()) {
        return false;
    }
    let classes = element.classes();
    compound.classes.iter().all(|class| classes.contains(&&class[..]))
}

fn is_font_size(declaration: &Declaration) -> bool {
    declaration.name == "font-size" || declaration.name == "font"
}

fn apply_font_size(style: &mut ComputedStyle, parent: &ComputedStyle, values: &[Value]) {
    for value in values {
        let (value, _) = split_font_size(value);
        let size = match value {
            Value::Length(px, Unit::Px) => Some(px),
            Value::Length(em, Unit::Em) => Some(em * parent.font_size),
            Value::Length(rem, Unit::Rem) => Some(rem * DEFAULT_FONT_SIZE),
            Value::Length(percent, Unit::Percent) => Some(percent * parent.font_size / 100.0),
            Value::Keyword(ref keyword) => keyword_font_size(keyword, parent.font_size),
            _ => None,
        };
        if let Some(size) = size {
            style.font_size = size;
            return;
        }
    }
}

fn split_font_size(value: &Value) -> (Value, Option<Value>) {
    if let Value::Keyword(ref keyword) = *value {
        if let Some(slash) = keyword.find('/') {
            return (css::parse_value(&keyword[..slash]), Some(css::parse_value(&keyword[slash + 1..])));
        }
    }
    (value.clone(), None)
}

fn keyword_font_size(keyword: &str, parent_size: f32) -> Option<f32> {
    match keyword {
        "xx-small" => Some(9.0),
        "x-small" => Some(10.0),
        "small" => Some(13.0),
        "medium" => Some(16.0),
        "large" => Some(18.0),
        "x-large" => Some(24.0),
        "xx-large" => Some(32.0),
        "smaller" => Some(parent_size * 0.83),
        "larger" => Some(parent_size * 1.2),
        _ => None,
    }
}

fn apply(style: &mut ComputedStyle, declaration: &Declaration) {
    let values = &declaration.values[..];
    let first = match values.first() {
        Some(value) => value,
        None => return,
    };
    let font_size = style.font_size;
    match &declaration.name[..] {
        "display" => {
            if let Some(display) = display_value(first) {
                style.display = display;
            }
            if *first == keyword("flow-root") {
                style.placement.contains_floats = true;
            }
        }
        "color" => {
            if let Value::Color(color) = *first {
                style.color = color;
                style.border_color = color;
            }
        }
        "background" | "background-color" => {
            for value in values {
                if let Value::Color(color) = *value {
                    style.background = color;
                }
            }
        }
        "font-weight" => {
            style.bold = match *first {
                Value::Keyword(ref keyword) => keyword == "bold" || keyword == "bolder",
                Value::Number(weight) => weight >= 600.0,
                _ => style.bold,
            }
        }
        "font-style" => style.italic = *first == keyword("italic") || *first == keyword("oblique"),
        "font-family" | "font" => {
            for value in values {
                if let (_, Some(line_height)) = split_font_size(value) {
                    style.line_height = match line_height {
                        Value::Number(factor) => factor,
                        Value::Length(px, Unit::Px) => px / font_size,
                        _ => style.line_height,
                    };
                }
                if let Value::Keyword(ref name) = *value {
                    if is_monospace_family(name) {
                        style.monospace = true;
                    }
                    if name == "bold" {
                        style.bold = true;
                    }
                    if name == "italic" {
                        style.italic = true;
                    }
                }
            }
        }
        "text-decoration" | "text-decoration-line" => style.underline = values.contains(&keyword("underline")),
        "text-align" => {
            style.text_align = match *first {
                Value::Keyword(ref align) if align == "center" => Align::Center,
                Value::Keyword(ref align) if align == "right" || align == "end" => Align::Right,
                _ => Align::Left,
            }
        }
        "white-space" => {
            style.preformatted = *first == keyword("pre") || *first == keyword("pre-wrap")
        }
        "line-height" => {
            style.line_height = match *first {
                Value::Number(factor) => factor,
                Value::Length(px, Unit::Px) => px / font_size,
                Value::Length(em, Unit::Em) => em,
                Value::Length(percent, Unit::Percent) => percent / 100.0,
                _ => style.line_height,
            }
        }
        "list-style" | "list-style-type" => {
            style.list_marker = !values.contains(&keyword("none"));
            style.ordered_list = values.iter().any(|value| {
                *value == keyword("decimal") || *value == keyword("lower-alpha") ||
                *value == keyword("upper-roman")
            });
        }
        "position" => {
            style.placement.position = match *first {
                Value::Keyword(ref keyword) if keyword == "relative" || keyword == "sticky" => Position::Relative,
                Value::Keyword(ref keyword) if keyword == "absolute" => Position::Absolute,
                Value::Keyword(ref keyword) if keyword == "fixed" => Position::Fixed,
                _ => Position::Static,
            }
        }
        "top" => style.placement.inset.top = size_value(first, font_size),
        "right" => style.placement.inset.right = size_value(first, font_size),
        "bottom" => style.placement.inset.bottom = size_value(first, font_size),
        "left" => style.placement.inset.left = size_value(first, font_size),
        "float" => {
            style.placement.float = match *first {
                Value::Keyword(ref keyword) if keyword == "left" => Float::Left,
                Value::Keyword(ref keyword) if keyword == "right" => Float::Right,
                _ => Float::None,
            }
        }
        "clear" => {
            style.placement.clear = match *first {
                Value::Keyword(ref keyword) if keyword == "left" => Clear::Left,
                Value::Keyword(ref keyword) if keyword == "right" => Clear::Right,
                Value::Keyword(ref keyword) if keyword == "both" => Clear::Both,
                _ => Clear::None,
            }
        }
        "overflow" | "overflow-x" | "overflow-y" => style.placement.contains_floats = *first != keyword("visible"),
        "flex-direction" => style.flex.column = keyword_starts(first, "column"),
        "flex-wrap" => style.flex.wrap = *first == keyword("wrap"),
        "flex-flow" => {
            style.flex.column = values.iter().any(|value| keyword_starts(value, "column"));
            style.flex.wrap = values.contains(&keyword("wrap"));
        }
        "justify-content" => {
            style.flex.justify = match *first {
                Value::Keyword(ref keyword) if keyword == "center" => Justify::Center,
                Value::Keyword(ref keyword) if keyword == "flex-end" || keyword == "end" => Justify::End,
                Value::Keyword(ref keyword) if keyword == "space-between" => Justify::SpaceBetween,
                Value::Keyword(ref keyword) if keyword == "space-around" || keyword == "space-evenly" => {
                    Justify::SpaceAround
                }
                _ => Justify::Start,
            }
        }
        "align-items" => {
            style.flex.align = match *first {
                Value::Keyword(ref keyword) if keyword == "center" => CrossAlign::Center,
                Value::Keyword(ref keyword) if keyword == "flex-start" || keyword == "start" => CrossAlign::Start,
                Value::Keyword(ref keyword) if keyword == "flex-end" || keyword == "end" => CrossAlign::End,
                _ => CrossAlign::Stretch,
            }
        }
        "flex-grow" => {
            if let Value::Number(grow) = *first {
                style.flex.grow = grow;
            }
        }
        "flex-basis" => style.flex.basis = size_value(first, font_size),
        "flex" => apply_flex_shorthand(style, values),
        "gap" | "column-gap" | "grid-gap" => style.flex.gap = size_value(first, font_size),
        "visibility" => style.is_visible = *first == keyword("visible"),
        "opacity" => {
            if let Value::Number(opacity) = *first {
                style.is_visible = opacity > 0.0;
            }
        }
        "height" => style.height = size_value(first, font_size),
        "min-height" => style.min_height = size_value(first, font_size),
        "width" => style.width = size_value(first, font_size),
        "max-width" => style.max_width = size_value(first, font_size),
        "margin" => style.margin = edges(values, font_size),
        "padding" => style.padding = edges(values, font_size),
        "border" => apply_border(style, values, &["top", "right", "bottom", "left"]),
        "border-width" => style.border = edges(values, font_size),
        "border-color" => {
            if let Value::Color(color) = *first {
                style.border_color = color;
            }
        }
        name => apply_side(style, name, first, values),
    }
}

fn apply_flex_shorthand(style: &mut ComputedStyle, values: &[Value]) {
    let font_size = style.font_size;
    match values.first() {
        Some(&Value::Keyword(ref keyword)) if keyword == "none" => style.flex.grow = 0.0,
        Some(&Value::Keyword(ref keyword)) if keyword == "auto" => style.flex.grow = 1.0,
        Some(&Value::Number(grow)) => {
            style.flex.grow = grow;
            style.flex.basis = match values.get(2).or(values.get(1)) {
                Some(&Value::Number(_)) | None => Size::Px(0.0),
                Some(basis) => size_value(basis, font_size),
            };
        }
        Some(basis) => style.flex.basis = size_value(basis, font_size),
        None => {}
    }
}

fn keyword_starts(value: &Value, prefix: &str) -> bool {
    match *value {
        Value::Keyword(ref keyword) => keyword.starts_with(prefix),
        _ => false,
    }
}

fn apply_side(style: &mut ComputedStyle, name: &str, first: &Value, values: &[Value]) {
    let font_size = style.font_size;
    let mut parts = name.splitn(2, '-');
    let property = parts.next().unwrap_or("");
    let rest = parts.next().unwrap_or("");
    let (side, suffix) = match rest.find('-') {
        Some(index) => (&rest[..index], &rest[index + 1..]),
        None => (rest, ""),
    };
    let size = size_value(first, font_size);
    match (property, suffix) {
        ("margin", "") => set_side(&mut style.margin, side, size),
        ("padding", "") => set_side(&mut style.padding, side, size),
        ("border", "width") => set_side(&mut style.border, side, size),
        ("border", "") => apply_border(style, values, &[side]),
        _ => {}
    }
}

fn apply_border(style: &mut ComputedStyle, values: &[Value], sides: &[&str]) {
    let mut width = Size::Px(3.0);
    for value in values {
        match *value {
            Value::Color(color) => style.border_color = color,
            Value::Length(px, Unit::Px) => width = Size::Px(px),
            Value::Number(number) if number == 0.0 => width = Size::Px(0.0),
            Value::Keyword(ref keyword) if keyword == "none" || keyword == "hidden" => width = Size::Px(0.0),
            Value::Keyword(ref keyword) if keyword == "thin" => width = Size::Px(1.0),
            _ => {}
        }
    }
    for side in sides {
        set_side(&mut style.border, side, width);
    }
}

fn set_side(edges: &mut Edges, side: &str, size: Size) {
    match side {
        "top" => edges.top = size,
        "right" => edges.right = size,
        "bottom" => edges.bottom = size,
        "left" => edges.left = size,
        _ => {}
    }
}

fn edges(values: &[Value], font_size: f32) -> Edges {
    let sizes: Vec<Size> = values.iter().map(|value| size_value(value, font_size)).collect();
    let pick = |index: usize| sizes[if index < sizes.len() { index } else { fallback_index(index, sizes.len()) }];
    Edges {
        top: pick(0),
        right: pick(1),
        bottom: pick(2),
        left: pick(3),
    }
}

fn fallback_index(index: usize, count: usize) -> usize {
    match (index, count) {
        (_, 1) | (2, _) => 0,
        _ => 1,
    }
}

fn size_value(value: &Value, font_size: f32) -> Size {
    match *value {
        Value::Length(px, Unit::Px) => Size::Px(px),
        Value::Length(em, Unit::Em) => Size::Px(em * font_size),
        Value::Length(rem, Unit::Rem) => Size::Px(rem * DEFAULT_FONT_SIZE),
        Value::Length(percent, Unit::Percent) => Size::Percent(percent),
        Value::Number(number) => Size::Px(number),
        _ => Size::Auto,
    }
}

fn display_value(value: &Value) -> Option<Display> {
    match *value {
        Value::Keyword(ref keyword) => {
            match &keyword[..] {
                "block" | "grid" | "table" | "flow-root" => Some(Display::Block),
                "flex" | "inline-flex" => Some(Display::Flex),
                "inline-block" => Some(Display::InlineBlock),
                "table-row-group" | "table-header-group" | "table-footer-group" => Some(Display::Block),
                "table-row" => Some(Display::TableRow),
                "table-cell" => Some(Display::TableCell),
                "inline" => Some(Display::Inline),
                "list-item" => Some(Display::ListItem),
                "none" => Some(Display::None),
                _ => None,
            }
        }
        _ => None,
    }
}

fn is_monospace_family(name: &str) -> bool {
    ["monospace", "mono", "courier", "menlo", "consolas", "monaco"].iter().any(|family| name.contains(family))
}

fn keyword(name: &str) -> Value {
    Value::Keyword(name.to_string())
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::{Display, Styler};
    use css;
    use html;

    fn styled_display(markup: &str, sheet: &str) -> Display {
        let document = html::parse(markup);
        let styler = Styler::new(vec![Rc::new(css::parse(sheet))]);
        let root = styler.style(&document);
        root.children[0].children[0].style.display
    }

    #[test]
    fn applies_user_agent_display() {
        assert_eq!(styled_display("<body><p>x</p></body>", ""), Display::Block);
    }

    #[test]
    fn author_rules_override_user_agent() {
        assert_eq!(styled_display("<body><p>x</p></body>", "p { display: inline }"), Display::Inline);
    }

    #[test]
    fn matches_descendant_selectors() {
        assert_eq!(styled_display("<body><p>x</p></body>", "body p { display: none }"), Display::None);
    }

    #[test]
    fn reads_unitless_line_height_from_font_shorthand() {
        let document = html::parse("<body><p>x</p></body>");
        let styler = Styler::new(vec![Rc::new(css::parse("p { font: 16px/1.5 sans-serif }"))]);
        let root = styler.style(&document);
        assert_eq!(root.children[0].children[0].style.line_height, 1.5);
    }

    #[test]
    fn computes_floats() {
        let document = html::parse("<body><p>x</p></body>");
        let styler = Styler::new(vec![Rc::new(css::parse("p { float: right }"))]);
        let root = styler.style(&document);
        assert_eq!(root.children[0].children[0].style.placement.float, super::Float::Right);
    }

    #[test]
    fn resolves_em_font_sizes() {
        let document = html::parse("<body><h1>x</h1></body>");
        let styler = Styler::new(Vec::new());
        let root = styler.style(&document);
        assert_eq!(root.children[0].children[0].style.font_size, 32.0);
    }
}
