use std::cmp::min;

#[derive(Debug, Default)]
pub struct Stylesheet {
    pub rules: Vec<Rule>,
}

#[derive(Debug)]
pub struct Rule {
    pub selectors: Vec<Selector>,
    pub declarations: Vec<Declaration>,
}

#[derive(Clone, Debug, Default)]
pub struct Selector {
    pub compounds: Vec<Compound>,
}

#[derive(Clone, Debug, Default)]
pub struct Compound {
    pub tag: Option<String>,
    pub id: Option<String>,
    pub classes: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Declaration {
    pub name: String,
    pub values: Vec<Value>,
    pub important: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Keyword(String),
    Length(f32, Unit),
    Number(f32),
    Color(Color),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    Px,
    Em,
    Rem,
    Percent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

pub type Specificity = (usize, usize, usize);

impl Selector {
    pub fn specificity(&self) -> Specificity {
        self.compounds.iter().fold((0, 0, 0), |(ids, classes, tags), compound| {
            (ids + compound.id.iter().count(),
             classes + compound.classes.len(),
             tags + compound.tag.iter().count())
        })
    }
}

impl Color {
    pub fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r: r, g: g, b: b, a: 255 }
    }

    pub fn is_transparent(&self) -> bool {
        self.a == 0
    }
}

pub fn parse(source: &str) -> Stylesheet {
    let source = strip_comments(source);
    let mut rules = Vec::new();
    let mut rest = &source[..];
    while let Some(open) = rest.find('{') {
        let prelude = rest[..open].trim();
        let close = matching_brace(rest, open);
        let block = &rest[open + 1..close];
        if prelude.starts_with('@') {
            if prelude.starts_with("@media") && media_applies(prelude) {
                rules.extend(parse(block).rules);
            }
        } else {
            let selectors: Vec<Selector> = prelude.split(',').filter_map(parse_selector).collect();
            if !selectors.is_empty() {
                rules.push(Rule {
                    selectors: selectors,
                    declarations: parse_declarations(block),
                });
            }
        }
        rest = &rest[min(close + 1, rest.len())..];
        rest = skip_statement_at_rules(rest);
    }
    Stylesheet { rules: rules }
}

pub fn parse_declarations(block: &str) -> Vec<Declaration> {
    block.split(';').filter_map(parse_declaration).collect()
}

fn parse_declaration(text: &str) -> Option<Declaration> {
    let colon = match text.find(':') {
        Some(index) => index,
        None => return None,
    };
    let name = text[..colon].trim().to_lowercase();
    let mut value = text[colon + 1..].trim();
    let important = value.ends_with("!important");
    if important {
        value = value[..value.len() - "!important".len()].trim();
    }
    if name.is_empty() || value.is_empty() {
        return None;
    }
    Some(Declaration {
        name: name,
        values: parse_values(value),
        important: important,
    })
}

fn parse_values(text: &str) -> Vec<Value> {
    let mut values = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let end = token_end(rest);
        let token = rest[..end].trim_matches(',');
        if !token.is_empty() {
            values.push(parse_value(token));
        }
        rest = rest[end..].trim_left();
    }
    values
}

fn token_end(text: &str) -> usize {
    let mut depth = 0;
    for (index, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            c if c.is_whitespace() && depth == 0 => return index,
            _ => {}
        }
    }
    text.len()
}

pub fn parse_value(token: &str) -> Value {
    let lower = token.to_lowercase();
    if let Some(color) = parse_color(&lower) {
        return Value::Color(color);
    }
    let units: [(&str, Unit); 4] = [("px", Unit::Px), ("rem", Unit::Rem), ("em", Unit::Em), ("%", Unit::Percent)];
    for &(suffix, unit) in units.iter() {
        if lower.ends_with(suffix) {
            if let Ok(number) = lower[..lower.len() - suffix.len()].parse::<f32>() {
                return Value::Length(number, unit);
            }
        }
    }
    if lower.ends_with("pt") {
        if let Ok(number) = lower[..lower.len() - 2].parse::<f32>() {
            return Value::Length(number * 4.0 / 3.0, Unit::Px);
        }
    }
    match lower.parse::<f32>() {
        Ok(number) => Value::Number(number),
        Err(_) => Value::Keyword(lower.trim_matches(|c| c == '"' || c == '\'').to_string()),
    }
}

pub fn parse_color(text: &str) -> Option<Color> {
    if text.starts_with('#') {
        return parse_hex_color(&text[1..]);
    }
    if text.starts_with("rgb") {
        let open = match text.find('(') {
            Some(index) => index,
            None => return None,
        };
        let parts: Vec<f32> = text[open + 1..]
            .trim_right_matches(')')
            .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
            .filter(|part| !part.is_empty())
            .filter_map(|part| part.trim_right_matches('%').parse::<f32>().ok())
            .collect();
        if parts.len() < 3 {
            return None;
        }
        let alpha = if parts.len() > 3 { parts[3] } else { 1.0 };
        return Some(Color {
            r: clamp_channel(parts[0]),
            g: clamp_channel(parts[1]),
            b: clamp_channel(parts[2]),
            a: clamp_channel(alpha * 255.0),
        });
    }
    named_color(text)
}

fn clamp_channel(value: f32) -> u8 {
    value.max(0.0).min(255.0) as u8
}

fn parse_hex_color(hex: &str) -> Option<Color> {
    let digits: Vec<u8> = hex.chars().filter_map(|c| c.to_digit(16)).map(|d| d as u8).collect();
    if digits.len() != hex.len() {
        return None;
    }
    match digits.len() {
        3 | 4 => Some(Color {
            r: digits[0] * 17,
            g: digits[1] * 17,
            b: digits[2] * 17,
            a: if digits.len() == 4 { digits[3] * 17 } else { 255 },
        }),
        6 | 8 => Some(Color {
            r: digits[0] * 16 + digits[1],
            g: digits[2] * 16 + digits[3],
            b: digits[4] * 16 + digits[5],
            a: if digits.len() == 8 { digits[6] * 16 + digits[7] } else { 255 },
        }),
        _ => None,
    }
}

fn named_color(name: &str) -> Option<Color> {
    let (r, g, b) = match name {
        "black" => (0, 0, 0),
        "white" => (255, 255, 255),
        "red" => (255, 0, 0),
        "green" => (0, 128, 0),
        "blue" => (0, 0, 255),
        "yellow" => (255, 255, 0),
        "orange" => (255, 165, 0),
        "purple" => (128, 0, 128),
        "gray" | "grey" => (128, 128, 128),
        "silver" => (192, 192, 192),
        "maroon" => (128, 0, 0),
        "navy" => (0, 0, 128),
        "teal" => (0, 128, 128),
        "olive" => (128, 128, 0),
        "lime" => (0, 255, 0),
        "aqua" | "cyan" => (0, 255, 255),
        "fuchsia" | "magenta" => (255, 0, 255),
        "darkgray" | "darkgrey" => (169, 169, 169),
        "lightgray" | "lightgrey" => (211, 211, 211),
        "whitesmoke" => (245, 245, 245),
        "gainsboro" => (220, 220, 220),
        "dimgray" | "dimgrey" => (105, 105, 105),
        "crimson" => (220, 20, 60),
        "tomato" => (255, 99, 71),
        "coral" => (255, 127, 80),
        "salmon" => (250, 128, 114),
        "gold" => (255, 215, 0),
        "khaki" => (240, 230, 140),
        "beige" => (245, 245, 220),
        "ivory" => (255, 255, 240),
        "pink" => (255, 192, 203),
        "hotpink" => (255, 105, 180),
        "violet" => (238, 130, 238),
        "indigo" => (75, 0, 130),
        "brown" => (165, 42, 42),
        "chocolate" => (210, 105, 30),
        "tan" => (210, 180, 140),
        "darkred" => (139, 0, 0),
        "darkgreen" => (0, 100, 0),
        "darkblue" => (0, 0, 139),
        "royalblue" => (65, 105, 225),
        "steelblue" => (70, 130, 180),
        "skyblue" => (135, 206, 235),
        "lightblue" => (173, 216, 230),
        "lightgreen" => (144, 238, 144),
        "seagreen" => (46, 139, 87),
        "forestgreen" => (34, 139, 34),
        "slategray" | "slategrey" => (112, 128, 144),
        "aliceblue" => (240, 248, 255),
        "transparent" => return Some(Color { r: 0, g: 0, b: 0, a: 0 }),
        _ => return None,
    };
    Some(Color::rgb(r, g, b))
}

fn parse_selector(text: &str) -> Option<Selector> {
    let text = text.trim();
    if text.is_empty() || text.contains('[') || text.contains('+') || text.contains('~') {
        return None;
    }
    let mut compounds = Vec::new();
    for part in text.split(|c: char| c.is_whitespace() || c == '>') {
        if part.is_empty() {
            continue;
        }
        match parse_compound(part) {
            Some(compound) => compounds.push(compound),
            None => return None,
        }
    }
    if compounds.is_empty() {
        None
    } else {
        Some(Selector { compounds: compounds })
    }
}

fn parse_compound(text: &str) -> Option<Compound> {
    let text = match text.find(':') {
        Some(index) => {
            let pseudo = &text[index..];
            if pseudo != ":link" {
                return None;
            }
            &text[..index]
        }
        None => text,
    };
    let mut compound = Compound::default();
    let mut rest = text;
    while !rest.is_empty() {
        let marker = rest.chars().next().unwrap();
        let start = if marker == '#' || marker == '.' { 1 } else { 0 };
        let end = rest[start..].find(|c: char| c == '#' || c == '.').map(|i| i + start).unwrap_or(rest.len());
        let name = rest[start..end].to_lowercase();
        match marker {
            '#' => compound.id = Some(name),
            '.' => compound.classes.push(name),
            '*' => {}
            _ => compound.tag = Some(name),
        }
        rest = &rest[end..];
    }
    Some(compound)
}

fn media_applies(prelude: &str) -> bool {
    let query = prelude.to_lowercase();
    !query.contains("print") && !query.contains("max-width")
}

fn matching_brace(text: &str, open: usize) -> usize {
    let mut depth = 0;
    for (index, c) in text[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return open + index;
                }
            }
            _ => {}
        }
    }
    text.len()
}

fn skip_statement_at_rules(text: &str) -> &str {
    let mut rest = text.trim_left();
    while rest.starts_with('@') {
        let semicolon = rest.find(';');
        let brace = rest.find('{');
        match (semicolon, brace) {
            (Some(s), Some(b)) if s < b => rest = rest[s + 1..].trim_left(),
            (Some(s), None) => rest = rest[s + 1..].trim_left(),
            _ => break,
        }
    }
    rest
}

fn strip_comments(source: &str) -> String {
    let mut stripped = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(start) = rest.find("/*") {
        stripped.push_str(&rest[..start]);
        rest = match rest[start + 2..].find("*/") {
            Some(end) => &rest[start + 2 + end + 2..],
            None => "",
        };
    }
    stripped.push_str(rest);
    stripped
}

#[cfg(test)]
mod tests {
    use super::{parse, parse_color, Color, Unit, Value};

    #[test]
    fn skips_visited_rules() {
        assert!(parse("a:visited { color: gray }").rules.is_empty());
    }

    #[test]
    fn parses_rules_and_declarations() {
        let sheet = parse("h1, .title { color: #f00; margin: 0 auto }");
        assert_eq!(sheet.rules[0].declarations[1].values.len(), 2);
    }

    #[test]
    fn computes_specificity() {
        let sheet = parse("div#main .note a { color: red }");
        assert_eq!(sheet.rules[0].selectors[0].specificity(), (1, 1, 2));
    }

    #[test]
    fn parses_rgba_colors() {
        assert_eq!(parse_color("rgba(10, 20, 30, 0.5)"), Some(Color { r: 10, g: 20, b: 30, a: 127 }));
    }

    #[test]
    fn parses_lengths() {
        let sheet = parse("p { padding: 1.5em }");
        assert_eq!(sheet.rules[0].declarations[0].values[0], Value::Length(1.5, Unit::Em));
    }

    #[test]
    fn skips_comments_and_hover_rules() {
        let sheet = parse("/* x */ a:hover { color: red } a { color: blue }");
        assert_eq!(sheet.rules.len(), 1);
    }

    #[test]
    fn keeps_screen_media_rules() {
        let sheet = parse("@media screen { p { color: red } } @media print { p { color: blue } }");
        assert_eq!(sheet.rules.len(), 1);
    }
}
