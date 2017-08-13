use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use security_framework::secure_transport::ClientBuilder;

use url::Url;

const MAX_REDIRECTS: usize = 8;
const USER_AGENT: &'static str = "snag/0.1";
const TIMEOUT_SECONDS: u64 = 15;

const MANAGED_HEADERS: &'static [&'static str] = &["host", "connection", "content-length", "accept-encoding",
                                                    "user-agent"];

pub type Headers = Vec<(String, String)>;

#[derive(Clone)]
pub struct Request {
    pub method: String,
    pub url: Url,
    pub headers: Headers,
    pub body: Vec<u8>,
}

impl Request {
    pub fn get(url: &Url) -> Request {
        Request {
            method: "GET".to_string(),
            url: url.clone(),
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    fn follow(&self, location: Url, status: u16) -> Request {
        let keeps_method = status == 307 || status == 308 || self.method == "GET" || self.method == "HEAD";
        if keeps_method {
            return Request { url: location, ..self.clone() };
        }
        Request::get(&location)
    }
}

pub struct Response {
    pub url: Url,
    pub status: u16,
    pub content_type: String,
    pub headers: Headers,
    pub body: Vec<u8>,
}

impl Response {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

pub fn fetch(url: &Url) -> Result<Response, String> {
    send(Request::get(url))
}

pub fn send(request: Request) -> Result<Response, String> {
    let first_url = request.url.clone();
    let mut current = request;
    for _ in 0..MAX_REDIRECTS {
        let response = try!(send_once(&current));
        match response.redirect_to {
            Some(location) => {
                let next = try!(current.url.join(&location));
                current = current.follow(next, response.response.status);
            }
            None => return Ok(response.response),
        }
    }
    Err(format!("too many redirects from {}", first_url))
}

struct RawResponse {
    response: Response,
    redirect_to: Option<String>,
}

fn send_once(request: &Request) -> Result<RawResponse, String> {
    let url = &request.url;
    if url.scheme == "file" {
        return read_file(url);
    }
    let stream = try!(connect(url).map_err(|e| format!("cannot reach {}: {}", url.host, e)));
    exchange(request, stream).map_err(|e| format!("request to {} failed: {}", url, e))
}

fn connect(url: &Url) -> io::Result<Box<Stream>> {
    let tcp = try!(TcpStream::connect((&url.host[..], url.port)));
    try!(tcp.set_read_timeout(Some(Duration::from_secs(TIMEOUT_SECONDS))));
    match &url.scheme[..] {
        "http" => Ok(Box::new(tcp)),
        "https" => {
            let tls = try!(ClientBuilder::new()
                .handshake(&url.host, tcp)
                .map_err(|e| io::Error::new(io::ErrorKind::Other, format!("tls: {:?}", e))));
            Ok(Box::new(tls))
        }
        scheme => Err(io::Error::new(io::ErrorKind::Other, format!("{} is not supported", scheme))),
    }
}

pub trait Stream: Read + Write {}

impl<T: Read + Write> Stream for T {}

fn exchange(request: &Request, mut stream: Box<Stream>) -> io::Result<RawResponse> {
    let url = &request.url;
    let host = if url.is_default_port() {
        url.host.clone()
    } else {
        format!("{}:{}", url.host, url.port)
    };
    let mut head = format!("{} {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: {}\r\nAccept-Encoding: identity\r\n\
                            Connection: close\r\n",
                           request.method,
                           url.path,
                           host,
                           USER_AGENT);
    let has_accept = request.headers.iter().any(|&(ref name, _)| name.to_lowercase() == "accept");
    if !has_accept {
        head.push_str("Accept: text/html,*/*\r\n");
    }
    for &(ref name, ref value) in &request.headers {
        if !MANAGED_HEADERS.contains(&&name.to_lowercase()[..]) {
            head.push_str(&format!("{}: {}\r\n", name, value));
        }
    }
    if !request.body.is_empty() || request.method != "GET" && request.method != "HEAD" {
        head.push_str(&format!("Content-Length: {}\r\n", request.body.len()));
    }
    head.push_str("\r\n");
    let mut message = head.into_bytes();
    message.extend_from_slice(&request.body);
    try!(stream.write_all(&message));
    try!(stream.flush());
    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    try!(reader.read_line(&mut status_line));
    let status = status_line.split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0);
    let mut headers = Vec::new();
    let mut content_type = String::new();
    let mut location = None;
    let mut content_length = None;
    let mut chunked = false;
    loop {
        let mut line = String::new();
        if try!(reader.read_line(&mut line)) == 0 || line.trim().is_empty() {
            break;
        }
        let (name, value) = match line.find(':') {
            Some(index) => (line[..index].trim().to_lowercase(), line[index + 1..].trim().to_string()),
            None => continue,
        };
        headers.push((name.clone(), value.clone()));
        match &name[..] {
            "content-type" => content_type = value,
            "location" => location = Some(value),
            "content-length" => content_length = value.parse::<usize>().ok(),
            "transfer-encoding" => chunked = value.to_lowercase().contains("chunked"),
            _ => {}
        }
    }
    let body = if chunked {
        try!(read_chunked(&mut reader))
    } else {
        try!(read_body(&mut reader, content_length))
    };
    let redirect_to = if status >= 300 && status < 400 { location } else { None };
    Ok(RawResponse {
        response: Response {
            url: url.clone(),
            status: status,
            content_type: content_type,
            headers: headers,
            body: body,
        },
        redirect_to: redirect_to,
    })
}

fn read_body<R: Read>(reader: &mut R, content_length: Option<usize>) -> io::Result<Vec<u8>> {
    let mut body = Vec::new();
    match content_length {
        Some(length) => try!(reader.by_ref().take(length as u64).read_to_end(&mut body)),
        None => try!(reader.read_to_end(&mut body)),
    };
    Ok(body)
}

fn read_chunked<R: BufRead>(reader: &mut R) -> io::Result<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let mut size_line = String::new();
        try!(reader.read_line(&mut size_line));
        let size_text = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_text, 16).unwrap_or(0);
        if size == 0 {
            return Ok(body);
        }
        try!(reader.by_ref().take(size as u64).read_to_end(&mut body));
        let mut line_end = String::new();
        try!(reader.read_line(&mut line_end));
    }
}

fn read_file(url: &Url) -> Result<RawResponse, String> {
    let mut body = Vec::new();
    try!(File::open(&url.path)
        .and_then(|mut file| file.read_to_end(&mut body))
        .map_err(|e| format!("cannot read {}: {}", url.path, e)));
    Ok(RawResponse {
        response: Response {
            url: url.clone(),
            status: 200,
            content_type: "text/html".to_string(),
            headers: Vec::new(),
            body: body,
        },
        redirect_to: None,
    })
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    use super::{send, Request};
    use url::Url;

    #[test]
    fn posts_bodies_with_their_length() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut received = [0; 1024];
            let length = stream.read(&mut received).unwrap();
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").unwrap();
            String::from_utf8_lossy(&received[..length]).into_owned()
        });
        let url = Url::parse(&format!("http://127.0.0.1:{}/form", address.port())).unwrap();
        let mut request = Request::get(&url);
        request.method = "POST".to_string();
        request.body = b"hello".to_vec();
        send(request).unwrap();
        assert!(server.join().unwrap().ends_with("Content-Length: 5\r\n\r\nhello"));
    }
}
