use std::cmp::min;

use dom::{Attributes, Node, NodeKind};

const VOID_ELEMENTS: &'static [&'static str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

const RAW_TEXT_ELEMENTS: &'static [&'static str] = &["script", "style", "textarea", "title"];

const CLOSES_PARAGRAPH: &'static [&'static str] = &[
    "address", "article", "aside", "blockquote", "div", "dl", "fieldset", "footer", "form", "h1",
    "h2", "h3", "h4", "h5", "h6", "header", "hr", "main", "nav", "ol", "p", "pre", "section",
    "table", "ul",
];

const LIST_ITEM: &'static [&'static str] = &["li"];
const DEFINITION_ITEM: &'static [&'static str] = &["dt", "dd"];
const TABLE_ROW: &'static [&'static str] = &["tr", "td", "th"];
const TABLE_CELL: &'static [&'static str] = &["td", "th"];
const OPTION: &'static [&'static str] = &["option"];
const NONE: &'static [&'static str] = &[];

pub fn parse(source: &str) -> Node {
    let mut builder = TreeBuilder::new();
    let mut tokenizer = Tokenizer {
        input: source,
        position: 0,
    };
    while let Some(token) = tokenizer.next_token() {
        if let Token::StartTag(ref name, _, false) = token {
            if RAW_TEXT_ELEMENTS.contains(&&name[..]) {
                let text = tokenizer.consume_raw_text(name);
                builder.process(token.clone());
                builder.process(Token::Text(text));
                builder.process(Token::EndTag(name.clone()));
                continue;
            }
        }
        builder.process(token);
    }
    builder.finish()
}

#[derive(Clone, Debug)]
enum Token {
    StartTag(String, Attributes, bool),
    EndTag(String),
    Text(String),
}

struct Tokenizer<'a> {
    input: &'a str,
    position: usize,
}

impl<'a> Tokenizer<'a> {
    fn rest(&self) -> &'a str {
        &self.input[self.position..]
    }

    fn next_token(&mut self) -> Option<Token> {
        loop {
            let rest = self.rest();
            if rest.is_empty() {
                return None;
            }
            if rest.starts_with("<!--") {
                self.skip_past("-->");
            } else if rest.starts_with("<!") || rest.starts_with("<?") {
                self.skip_past(">");
            } else if rest.starts_with("</") {
                self.position += 2;
                let name = self.consume_name();
                self.skip_past(">");
                if !name.is_empty() {
                    return Some(Token::EndTag(name));
                }
            } else if rest.starts_with('<') && starts_tag_name(&rest[1..]) {
                self.position += 1;
                return Some(self.consume_start_tag());
            } else {
                let first = rest.chars().next().map_or(1, |c| c.len_utf8());
                let end = rest[first..].find('<').map(|index| index + first).unwrap_or(rest.len());
                self.position += end;
                return Some(Token::Text(decode_entities(&rest[..end])));
            }
        }
    }

    fn consume_start_tag(&mut self) -> Token {
        let name = self.consume_name();
        let mut attributes = Attributes::new();
        loop {
            self.skip_whitespace();
            let rest = self.rest();
            if rest.is_empty() {
                return Token::StartTag(name, attributes, false);
            }
            if rest.starts_with("/>") {
                self.position += 2;
                return Token::StartTag(name, attributes, true);
            }
            if rest.starts_with('>') {
                self.position += 1;
                return Token::StartTag(name, attributes, false);
            }
            let attribute_name = self.consume_attribute_name();
            if attribute_name.is_empty() {
                self.position += rest.chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                continue;
            }
            self.skip_whitespace();
            let value = if self.rest().starts_with('=') {
                self.position += 1;
                self.skip_whitespace();
                self.consume_attribute_value()
            } else {
                String::new()
            };
            attributes.entry(attribute_name).or_insert(value);
        }
    }

    fn consume_name(&mut self) -> String {
        let rest = self.rest();
        let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '-' || c == ':'))
            .unwrap_or(rest.len());
        self.position += end;
        rest[..end].to_lowercase()
    }

    fn consume_attribute_name(&mut self) -> String {
        let rest = self.rest();
        let end = rest.find(|c: char| c.is_whitespace() || c == '=' || c == '>' || c == '/')
            .unwrap_or(rest.len());
        self.position += end;
        rest[..end].to_lowercase()
    }

    fn consume_attribute_value(&mut self) -> String {
        let rest = self.rest();
        let quote = rest.chars().next();
        if quote == Some('"') || quote == Some('\'') {
            let quote = quote.unwrap();
            let end = rest[1..].find(quote).map(|index| index + 1).unwrap_or(rest.len());
            self.position += min(end + 1, rest.len());
            return decode_entities(&rest[1..end]);
        }
        let end = rest.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(rest.len());
        self.position += end;
        decode_entities(&rest[..end])
    }

    fn consume_raw_text(&mut self, tag: &str) -> String {
        let rest = self.rest();
        let closing = format!("</{}", tag);
        let end = rest.to_lowercase().find(&closing).unwrap_or(rest.len());
        self.position += end;
        self.skip_past(">");
        let text = &rest[..end];
        if tag == "script" || tag == "style" {
            text.to_string()
        } else {
            decode_entities(text)
        }
    }

    fn skip_whitespace(&mut self) {
        let rest = self.rest();
        self.position += rest.len() - rest.trim_left().len();
    }

    fn skip_past(&mut self, marker: &str) {
        let rest = self.rest();
        self.position += rest.find(marker).map(|index| index + marker.len()).unwrap_or(rest.len());
    }
}

fn starts_tag_name(text: &str) -> bool {
    text.chars().next().map_or(false, |c| c.is_alphabetic())
}

struct OpenElement {
    tag: String,
    attributes: Attributes,
    children: Vec<Node>,
}

struct TreeBuilder {
    stack: Vec<OpenElement>,
}

impl TreeBuilder {
    fn new() -> TreeBuilder {
        TreeBuilder {
            stack: vec![OpenElement {
                tag: "#document".to_string(),
                attributes: Attributes::new(),
                children: Vec::new(),
            }],
        }
    }

    fn process(&mut self, token: Token) {
        match token {
            Token::Text(text) => self.current().children.push(Node::text(text)),
            Token::StartTag(tag, attributes, self_closing) => {
                self.close_implied(&tag);
                if self_closing || VOID_ELEMENTS.contains(&&tag[..]) {
                    self.current().children.push(Node::element(tag, attributes, Vec::new()));
                } else {
                    self.stack.push(OpenElement {
                        tag: tag,
                        attributes: attributes,
                        children: Vec::new(),
                    });
                }
            }
            Token::EndTag(tag) => {
                if self.stack.iter().skip(1).any(|open| open.tag == tag) {
                    while self.stack.last().map_or(false, |open| open.tag != tag) {
                        self.pop();
                    }
                    self.pop();
                }
            }
        }
    }

    fn close_implied(&mut self, tag: &str) {
        let closes: &[&str] = match tag {
            "li" => LIST_ITEM,
            "dt" | "dd" => DEFINITION_ITEM,
            "tr" => TABLE_ROW,
            "td" | "th" => TABLE_CELL,
            "option" => OPTION,
            _ => NONE,
        };
        if !closes.is_empty() {
            let boundary = ["ul", "ol", "dl", "table", "select"];
            let position = self.stack.iter().rposition(|open| {
                closes.contains(&&open.tag[..]) || boundary.contains(&&open.tag[..])
            });
            if let Some(index) = position {
                if closes.contains(&&self.stack[index].tag[..]) {
                    while self.stack.len() > index {
                        self.pop();
                    }
                }
            }
        }
        if CLOSES_PARAGRAPH.contains(&tag) && self.stack.iter().any(|open| open.tag == "p") {
            while self.stack.last().map_or(false, |open| open.tag != "p") {
                self.pop();
            }
            self.pop();
        }
    }

    fn current(&mut self) -> &mut OpenElement {
        self.stack.last_mut().unwrap()
    }

    fn pop(&mut self) {
        if self.stack.len() > 1 {
            let open = self.stack.pop().unwrap();
            let node = Node::element(open.tag, open.attributes, open.children);
            self.current().children.push(node);
        }
    }

    fn finish(mut self) -> Node {
        while self.stack.len() > 1 {
            self.pop();
        }
        let document = self.stack.pop().unwrap();
        let mut children = document.children;
        let html_index = children.iter().position(|child| is_tag(child, "html"));
        match html_index {
            Some(index) => children.remove(index),
            None => Node::element("html".to_string(), Attributes::new(), children),
        }
    }
}

fn is_tag(node: &Node, tag: &str) -> bool {
    match node.kind {
        NodeKind::Element(ref element) => element.tag == tag,
        _ => false,
    }
}

fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut decoded = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        decoded.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest.find(';').and_then(|end| if end <= 10 { Some(end) } else { None });
        match end.and_then(|end| decode_entity(&rest[1..end]).map(|c| (end, c))) {
            Some((end, c)) => {
                decoded.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                decoded.push('&');
                rest = &rest[1..];
            }
        }
    }
    decoded.push_str(rest);
    decoded
}

fn decode_entity(name: &str) -> Option<char> {
    if name.starts_with("#x") || name.starts_with("#X") {
        return u32::from_str_radix(&name[2..], 16).ok().and_then(::std::char::from_u32);
    }
    if name.starts_with('#') {
        return name[1..].parse::<u32>().ok().and_then(::std::char::from_u32);
    }
    let c = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "copy" => '\u{a9}',
        "reg" => '\u{ae}',
        "middot" => '\u{b7}',
        "laquo" => '\u{ab}',
        "raquo" => '\u{bb}',
        "ndash" => '\u{2013}',
        "mdash" => '\u{2014}',
        "lsquo" => '\u{2018}',
        "rsquo" => '\u{2019}',
        "ldquo" => '\u{201c}',
        "rdquo" => '\u{201d}',
        "bull" => '\u{2022}',
        "hellip" => '\u{2026}',
        "trade" => '\u{2122}',
        "times" => '\u{d7}',
        _ => return None,
    };
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn wraps_fragments_in_html() {
        assert_eq!(parse("<p>hi</p>").text_content(), "hi");
    }

    #[test]
    fn closes_open_list_items() {
        let document = parse("<ul><li>one<li>two</ul>");
        assert_eq!(document.find_element("ul").unwrap().children.len(), 2);
    }

    #[test]
    fn keeps_script_text_raw() {
        let document = parse("<script>if (a < b) {}</script>");
        assert_eq!(document.find_element("script").unwrap().text_content(), "if (a < b) {}");
    }

    #[test]
    fn decodes_entities() {
        assert_eq!(parse("a &amp; b &#8212; c").text_content(), "a & b \u{2014} c");
    }

    #[test]
    fn reads_unquoted_attributes() {
        let document = parse("<a href=/x class='y'>z</a>");
        let link = document.find_element("a").unwrap();
        assert_eq!(format!("{:?}", link.kind).contains("/x"), true);
    }
}
