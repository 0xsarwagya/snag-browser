use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub struct Url {
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub path: String,
}

impl Url {
    pub fn parse(input: &str) -> Result<Url, String> {
        let input = input.trim();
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
            path: strip_fragment(&path).to_string(),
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
        if href.starts_with('#') || href.is_empty() {
            return Ok(joined);
        }
        let href = strip_fragment(href);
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

    pub fn is_default_port(&self) -> bool {
        (self.scheme == "http" && self.port == 80) || (self.scheme == "https" && self.port == 443)
    }
}

impl fmt::Display for Url {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if self.scheme == "file" {
            return write!(f, "file://{}", self.path);
        }
        if self.is_default_port() {
            write!(f, "{}://{}{}", self.scheme, self.host, self.path)
        } else {
            write!(f, "{}://{}:{}{}", self.scheme, self.host, self.port, self.path)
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

fn strip_fragment(path: &str) -> &str {
    match path.find('#') {
        Some(index) => &path[..index],
        None => path,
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
    fn parses_host_port_and_path() {
        let url = Url::parse("http://Example.com:8080/a/b?q=1#top").unwrap();
        assert_eq!(url.to_string(), "http://example.com:8080/a/b?q=1");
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
