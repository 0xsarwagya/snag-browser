use std::collections::HashMap;

pub type Attributes = HashMap<String, String>;

#[derive(Debug)]
pub struct Node {
    pub children: Vec<Node>,
    pub kind: NodeKind,
}

#[derive(Debug)]
pub enum NodeKind {
    Element(Element),
    Text(String),
}

#[derive(Debug)]
pub struct Element {
    pub tag: String,
    pub attributes: Attributes,
}

impl Node {
    pub fn text(content: String) -> Node {
        Node {
            children: Vec::new(),
            kind: NodeKind::Text(content),
        }
    }

    pub fn element(tag: String, attributes: Attributes, children: Vec<Node>) -> Node {
        Node {
            children: children,
            kind: NodeKind::Element(Element {
                tag: tag,
                attributes: attributes,
            }),
        }
    }

    pub fn find_element(&self, tag: &str) -> Option<&Node> {
        if let NodeKind::Element(ref element) = self.kind {
            if element.tag == tag {
                return Some(self);
            }
        }
        self.children.iter().filter_map(|child| child.find_element(tag)).next()
    }

    pub fn to_json(&self) -> String {
        match self.kind {
            NodeKind::Text(ref content) => json_string(content),
            NodeKind::Element(ref element) => {
                let attributes: Vec<String> = element.attributes
                    .iter()
                    .map(|(name, value)| format!("{}:{}", json_string(name), json_string(value)))
                    .collect();
                let children: Vec<String> = self.children.iter().map(Node::to_json).collect();
                format!("{{\"t\":{},\"a\":{{{}}},\"c\":[{}]}}",
                        json_string(&element.tag),
                        attributes.join(","),
                        children.join(","))
            }
        }
    }

    pub fn text_content(&self) -> String {
        match self.kind {
            NodeKind::Text(ref content) => content.clone(),
            NodeKind::Element(_) => {
                self.children.iter().map(|child| child.text_content()).collect::<Vec<_>>().concat()
            }
        }
    }
}

impl Element {
    pub fn id(&self) -> Option<&String> {
        self.attributes.get("id")
    }

    pub fn classes(&self) -> Vec<&str> {
        match self.attributes.get("class") {
            Some(classes) => classes.split_whitespace().collect(),
            None => Vec::new(),
        }
    }
}

pub fn json_string(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for character in text.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\u{2028}' | '\u{2029}' => quoted.push_str(&format!("\\u{:04x}", character as u32)),
            control if (control as u32) < 0x20 => quoted.push_str(&format!("\\u{:04x}", control as u32)),
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(test)]
mod tests {
    use super::json_string;

    #[test]
    fn escapes_json_strings() {
        assert_eq!(json_string("a\"b\\c\n\u{1}"), "\"a\\\"b\\\\c\\n\\u0001\"");
    }
}
