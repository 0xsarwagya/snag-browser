use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use security_framework::secure_transport::ClientBuilder;

use url::Url;

const MAX_REDIRECTS: usize = 8;
const USER_AGENT: &'static str = "snag/0.1";
const TIMEOUT_SECONDS: u64 = 15;

pub struct Response {
    pub url: Url,
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
}

impl Response {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

pub fn fetch(url: &Url) -> Result<Response, String> {
    let mut current = url.clone();
    for _ in 0..MAX_REDIRECTS {
        let response = try!(fetch_once(&current));
        match response.redirect_to {
            Some(location) => current = try!(current.join(&location)),
            None => return Ok(response.response),
        }
    }
    Err(format!("too many redirects from {}", url))
}

struct RawResponse {
    response: Response,
    redirect_to: Option<String>,
}

fn fetch_once(url: &Url) -> Result<RawResponse, String> {
    if url.scheme == "file" {
        return read_file(url);
    }
    let stream = try!(connect(url).map_err(|e| format!("cannot reach {}: {}", url.host, e)));
    request(url, stream).map_err(|e| format!("request to {} failed: {}", url, e))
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

fn request(url: &Url, mut stream: Box<Stream>) -> io::Result<RawResponse> {
    let host = if url.is_default_port() {
        url.host.clone()
    } else {
        format!("{}:{}", url.host, url.port)
    };
    try!(write!(stream,
                "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: {}\r\nAccept: text/html,*/*\r\n\
                 Accept-Encoding: identity\r\nConnection: close\r\n\r\n",
                url.path,
                host,
                USER_AGENT));
    try!(stream.flush());
    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    try!(reader.read_line(&mut status_line));
    let status = status_line.split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0);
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
            body: body,
        },
        redirect_to: None,
    })
}
