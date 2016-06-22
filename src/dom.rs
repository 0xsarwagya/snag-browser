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
