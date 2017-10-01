use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub struct Url {
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub path: String,
    pub fragment: Option<String>,
}

impl Url {
    pub fn parse(input: &str) -> Result<Url, String> {
        let trimmed = input.trim();
        let (input, fragment) = split_fragment(trimmed);
        let (scheme, rest) = match input.find("://") {
            Some(index) => (input[..index].to_lowercase(), &input[index + 3..]),
            None => ("http".to_string(), input),
        };
        if scheme == "file" {
            return Ok(Url {
                scheme: scheme,
                host: String::new(),
                port: 0,
                path: rest.to_string(),
                fragment: fragment,
            });
        }
        let default_port = match &scheme[..] {
            "http" => 80,
            "https" => 443,
            _ => return Err(format!("unsupported scheme: {}", scheme)),
        };
        let (authority, path) = match rest.find(|c: char| c == '/' || c == '?' || c == '#') {
            Some(index) => (&rest[..index], &rest[index..]),
            None => (rest, "/"),
        };
        let (host, port) = match authority.rfind(':') {
            Some(index) => {
                let port = try!(authority[index + 1..]
                    .parse::<u16>()
                    .map_err(|_| format!("bad port in {}", input)));
                (&authority[..index], port)
            }
            None => (authority, default_port),
        };
        if host.is_empty() {
            return Err(format!("missing host in {}", input));
        }
        let path = if path.starts_with('/') {
            path.to_string()
        } else {
            format!("/{}", path)
        };
        Ok(Url {
            scheme: scheme,
            host: host.to_lowercase(),
            port: port,
            path: path,
            fragment: fragment,
        })
    }

    pub fn join(&self, href: &str) -> Result<Url, String> {
        let href = href.trim();
        if href.contains("://") {
            return Url::parse(href);
        }
        if href.starts_with("//") {
            return Url::parse(&format!("{}:{}", self.scheme, href));
        }
        let mut joined = self.clone();
        if href.is_empty() {
            return Ok(joined);
        }
        let (href, fragment) = split_fragment(href);
        joined.fragment = fragment;
        if href.is_empty() {
            return Ok(joined);
        }
        joined.path = if href.starts_with('/') {
            normalize(href)
        } else if href.starts_with('?') {
            let base = match self.path.find('?') {
                Some(index) => &self.path[..index],
                None => &self.path[..],
            };
            format!("{}{}", base, href)
        } else {
            let directory = match self.path.rfind('/') {
                Some(index) => &self.path[..index + 1],
                None => "/",
            };
            normalize(&format!("{}{}", directory, href))
        };
        Ok(joined)
    }

    pub fn without_fragment(&self) -> Url {
        Url { fragment: None, ..self.clone() }
    }

    pub fn is_same_document(&self, other: &Url) -> bool {
        self.without_fragment() == other.without_fragment()
    }

    pub fn is_default_port(&self) -> bool {
        (self.scheme == "http" && self.port == 80) || (self.scheme == "https" && self.port == 443)
    }
}

impl fmt::Display for Url {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let fragment = self.fragment.as_ref().map_or(String::new(), |fragment| format!("#{}", fragment));
        if self.scheme == "file" {
            return write!(f, "file://{}{}", self.path, fragment);
        }
        if self.is_default_port() {
            write!(f, "{}://{}{}{}", self.scheme, self.host, self.path, fragment)
        } else {
            write!(f, "{}://{}:{}{}{}", self.scheme, self.host, self.port, self.path, fragment)
        }
    }
}

pub fn encode_query(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'...b'Z' | b'a'...b'z' | b'0'...b'9' | b'-' | b'_' | b'.' | b'~' => encoded.push(byte as char),
            b' ' => encoded.push('+'),
            _ => encoded.push_str(&format!("%{:02X}", byte)),
        }
    }
    encoded
}

fn split_fragment(text: &str) -> (&str, Option<String>) {
    match text.find('#') {
        Some(index) => (&text[..index], Some(text[index + 1..].to_string())),
        None => (text, None),
    }
}

fn normalize(path: &str) -> String {
    let (path, query) = match path.find('?') {
        Some(index) => (&path[..index], &path[index..]),
        None => (path, ""),
    };
    let mut segments: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "." | "" => {}
            ".." => {
                segments.pop();
            }
            _ => segments.push(segment),
        }
    }
    let trailing_slash = path.ends_with('/') && !segments.is_empty();
    let mut normalized = format!("/{}", segments.join("/"));
    if trailing_slash {
        normalized.push('/');
    }
    normalized.push_str(query);
    normalized
}

#[cfg(test)]
mod tests {
    use super::Url;

    #[test]
    fn splits_off_the_fragment() {
        let url = Url::parse("http://example.com/page?x=1#History").unwrap();
        assert_eq!((url.fragment, url.path), (Some("History".to_string()), "/page?x=1".to_string()));
    }

    #[test]
    fn parses_host_port_and_path() {
        let url = Url::parse("http://Example.com:8080/a/b?q=1#top").unwrap();
        assert_eq!(url.to_string(), "http://example.com:8080/a/b?q=1#top");
    }

    #[test]
    fn defaults_to_http() {
        assert_eq!(Url::parse("example.com").unwrap().to_string(), "http://example.com/");
    }

    #[test]
    fn joins_relative_paths() {
        let base = Url::parse("http://example.com/docs/guide/index.html").unwrap();
        assert_eq!(base.join("../api.html").unwrap().to_string(), "http://example.com/docs/api.html");
    }

    #[test]
    fn encodes_query_text() {
        assert_eq!(super::encode_query("a&b c#d"), "a%26b+c%23d");
    }

    #[test]
    fn joins_protocol_relative_links() {
        let base = Url::parse("https://example.com/").unwrap();
        assert_eq!(base.join("//cdn.example.org/x").unwrap().to_string(), "https://cdn.example.org/x");
    }
}
