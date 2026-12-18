//! A minimal HTTP/1.1 JSON client over `std::net::TcpStream`.
//!
//! [`HttpApi`] implements [`super::Api`] for `http://` URLs with connect, read,
//! and write timeouts. It parses the status line, the headers, and bodies
//! framed by `Content-Length` or `Transfer-Encoding: chunked`.
//!
//! TLS/https is deliberately out of scope for this example: a real app would
//! put a crate such as `reqwest` or `ureq` behind the same [`super::Api`]
//! trait instead of this module.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use super::json::{self, Json, new_note_to_json, note_from_json, page_from_json};
use super::{Api, ApiError, NewNote, Note, Page, url_encode};

/// The parsed head of an HTTP response: status code and headers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Head {
    /// The numeric status code, for example `200`.
    pub(crate) status: u16,
    /// The headers as `(name, value)` pairs; names are lowercased.
    pub(crate) headers: Vec<(String, String)>,
}

impl Head {
    /// Returns the first header value for `name`, case-insensitively.
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// Parses a response head from the front of `bytes`.
///
/// Returns the head and the byte index where the body starts (directly after
/// the blank line). Anything after that index belongs to the body and may
/// already be read ahead.
pub(crate) fn parse_head(bytes: &[u8]) -> Result<(Head, usize), ApiError> {
    let end = find_subslice(bytes, b"\r\n\r\n")
        .ok_or_else(|| ApiError::Decode(String::from("Header incomplete")))?;
    let text = std::str::from_utf8(&bytes[..end])
        .map_err(|_| ApiError::Decode(String::from("Header is not UTF-8")))?;
    let mut lines = text.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| ApiError::Decode(String::from("Missing status line")))?;
    let status = parse_status_line(status_line)?;
    let mut headers = Vec::new();
    for line in lines {
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| ApiError::Decode(format!("Header without colon: {line:?}")))?;
        let name = name.trim().to_ascii_lowercase();
        if name.is_empty() {
            return Err(ApiError::Decode(format!("Header without name: {line:?}")));
        }
        headers.push((name, String::from(value.trim())));
    }
    Ok((Head { status, headers }, end + 4))
}

fn parse_status_line(line: &str) -> Result<u16, ApiError> {
    let mut parts = line.split_whitespace();
    let version = parts
        .next()
        .ok_or_else(|| ApiError::Decode(String::from("Empty status line")))?;
    if !version.starts_with("HTTP/") {
        return Err(ApiError::Decode(format!(
            "Not an HTTP status line: {line:?}"
        )));
    }
    let code = parts
        .next()
        .ok_or_else(|| ApiError::Decode(format!("Status code missing: {line:?}")))?;
    code.parse::<u16>()
        .map_err(|_| ApiError::Decode(format!("Invalid status code: {code:?}")))
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Reads a complete body from `reader` according to the framing headers.
///
/// Chunked bodies are decoded; `Content-Length` bodies are read exactly;
/// without either header the body runs until the peer closes the connection.
pub(crate) fn read_body(reader: &mut dyn Read, head: &Head) -> Result<Vec<u8>, ApiError> {
    let chunked = head
        .header("transfer-encoding")
        .is_some_and(|value| value.to_ascii_lowercase().contains("chunked"));
    if chunked {
        return read_chunked(reader);
    }
    if let Some(length) = head.header("content-length") {
        let length: usize = length
            .trim()
            .parse()
            .map_err(|_| ApiError::Decode(format!("Invalid Content-Length: {length:?}")))?;
        let mut body = vec![0_u8; length];
        reader
            .read_exact(&mut body)
            .map_err(|error| map_io(&error, "Body"))?;
        return Ok(body);
    }
    let mut body = Vec::new();
    reader
        .read_to_end(&mut body)
        .map_err(|error| map_io(&error, "Body"))?;
    Ok(body)
}

fn read_chunked(reader: &mut dyn Read) -> Result<Vec<u8>, ApiError> {
    let mut body = Vec::new();
    loop {
        let line = read_line(reader)?;
        let size_text = line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_text, 16)
            .map_err(|_| ApiError::Decode(format!("Invalid chunk size: {line:?}")))?;
        if size == 0 {
            // Trailers follow until an empty line; they are ignored here.
            loop {
                let trailer = read_line(reader)?;
                if trailer.is_empty() {
                    return Ok(body);
                }
            }
        }
        let start = body.len();
        body.resize(start + size, 0);
        reader
            .read_exact(&mut body[start..])
            .map_err(|error| map_io(&error, "Chunk"))?;
        let mut crlf = [0_u8; 2];
        reader
            .read_exact(&mut crlf)
            .map_err(|error| map_io(&error, "Chunk"))?;
        if &crlf != b"\r\n" {
            return Err(ApiError::Decode(String::from(
                "Chunk without trailing CRLF",
            )));
        }
    }
}

fn read_line(reader: &mut dyn Read) -> Result<String, ApiError> {
    let mut line = Vec::new();
    loop {
        let mut byte = [0_u8; 1];
        match reader.read(&mut byte) {
            Ok(0) => {
                return Err(ApiError::Decode(String::from(
                    "Unexpected end while reading a line",
                )));
            }
            Ok(_) => {
                if byte[0] == b'\n' {
                    if line.last() == Some(&b'\r') {
                        line.pop();
                    }
                    return String::from_utf8(line)
                        .map_err(|_| ApiError::Decode(String::from("Line is not UTF-8")));
                }
                line.push(byte[0]);
                if line.len() > 8192 {
                    return Err(ApiError::Decode(String::from("Line too long")));
                }
            }
            Err(error) => return Err(map_io(&error, "Line")),
        }
    }
}

fn map_io(error: &std::io::Error, what: &str) -> ApiError {
    match error.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => ApiError::Timeout,
        _ => ApiError::Network(format!("{what}: {error}")),
    }
}

/// A blocking HTTP/1.1 JSON client for one `http://` base URL.
///
/// The client speaks to one server per instance; every method of [`Api`]
/// opens a fresh connection with `Connection: close`.
///
/// # Example
///
/// ```rust
/// use notes_api::HttpApi;
/// use std::time::Duration;
///
/// let api = HttpApi::new("http://127.0.0.1:8080", Duration::from_secs(5))
///     .expect("valid base URL");
/// assert_eq!(api.base_url(), "http://127.0.0.1:8080");
/// ```
pub struct HttpApi {
    host: String,
    port: u16,
    timeout: Duration,
}

impl HttpApi {
    /// Creates a client for a base URL of the form `http://host[:port]`.
    ///
    /// `https://` URLs are rejected: TLS is out of scope for this example.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::HttpApi;
    /// use std::time::Duration;
    ///
    /// assert!(HttpApi::new("http://localhost:3000", Duration::from_secs(1)).is_ok());
    /// assert!(HttpApi::new("http://localhost", Duration::from_secs(1)).is_ok());
    /// assert!(HttpApi::new("https://localhost", Duration::from_secs(1)).is_err());
    /// assert!(HttpApi::new("ftp://localhost", Duration::from_secs(1)).is_err());
    /// ```
    pub fn new(base_url: &str, timeout: Duration) -> Result<Self, ApiError> {
        let rest = base_url.strip_prefix("http://").ok_or_else(|| {
            ApiError::Network(format!(
                "only http:// is supported, not {base_url:?} (TLS is out of scope for this example)"
            ))
        })?;
        let authority = rest.split('/').next().unwrap_or("");
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) => {
                let port = port
                    .parse::<u16>()
                    .map_err(|_| ApiError::Network(format!("Invalid port in {base_url:?}")))?;
                (host, port)
            }
            None => (authority, 80),
        };
        if host.is_empty() {
            return Err(ApiError::Network(format!("Host missing in {base_url:?}")));
        }
        Ok(Self {
            host: String::from(host),
            port,
            timeout,
        })
    }

    /// Returns the base URL this client was created with.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::HttpApi;
    /// use std::time::Duration;
    ///
    /// let api = HttpApi::new("http://127.0.0.1:8080", Duration::from_secs(5))
    ///     .expect("valid base URL");
    /// assert_eq!(api.base_url(), "http://127.0.0.1:8080");
    /// ```
    pub fn base_url(&self) -> String {
        format!("http://{}:{}", self.host, self.port)
    }

    /// Runs one request and returns the status code and the decoded body.
    fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&Json>,
    ) -> Result<(u16, Vec<u8>), ApiError> {
        let address = (self.host.as_str(), self.port)
            .to_socket_addrs()
            .map_err(|error| ApiError::Network(format!("DNS: {error}")))?
            .next()
            .ok_or_else(|| ApiError::Network(String::from("DNS: no address")))?;
        let mut stream = TcpStream::connect_timeout(&address, self.timeout)
            .map_err(|error| map_io(&error, "Connect"))?;
        stream
            .set_read_timeout(Some(self.timeout))
            .map_err(|error| ApiError::Network(format!("Setting timeout: {error}")))?;
        stream
            .set_write_timeout(Some(self.timeout))
            .map_err(|error| ApiError::Network(format!("Setting timeout: {error}")))?;

        let payload = body.map(json::stringify);
        let mut request = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}:{}\r\nAccept: application/json\r\nConnection: close\r\n",
            self.host, self.port
        );
        if let Some(payload) = &payload {
            request.push_str("Content-Type: application/json\r\n");
            request.push_str(&format!("Content-Length: {}\r\n", payload.len()));
        }
        request.push_str("\r\n");
        stream
            .write_all(request.as_bytes())
            .and_then(|()| {
                if let Some(payload) = &payload {
                    stream.write_all(payload.as_bytes())
                } else {
                    Ok(())
                }
            })
            .and_then(|()| stream.flush())
            .map_err(|error| map_io(&error, "Write"))?;

        // Read until the head is complete; anything beyond it is body.
        let mut received = Vec::new();
        let (head, body_start) = loop {
            if let Ok((head, body_start)) = parse_head(&received) {
                break (head, body_start);
            }
            if received.len() > 65536 {
                return Err(ApiError::Decode(String::from("Header too large")));
            }
            let mut chunk = [0_u8; 4096];
            let read = stream
                .read(&mut chunk)
                .map_err(|error| map_io(&error, "Read"))?;
            if read == 0 {
                return Err(ApiError::Decode(String::from(
                    "Connection closed before the end of the header",
                )));
            }
            received.extend_from_slice(&chunk[..read]);
        };
        let leftover = received[body_start..].to_vec();
        let mut body_reader = leftover.as_slice().chain(&stream);
        let body = read_body(&mut body_reader, &head)?;
        Ok((head.status, body))
    }

    /// Decodes a JSON body or reports the status error.
    fn decode<T>(
        status: u16,
        body: &[u8],
        expected: &[u16],
        map: impl FnOnce(&Json) -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        if !expected.contains(&status) {
            return Err(ApiError::Status(status));
        }
        let text = std::str::from_utf8(body)
            .map_err(|_| ApiError::Decode(String::from("Body is not UTF-8")))?;
        let value = json::parse(text).map_err(|error| ApiError::Decode(error.to_string()))?;
        map(&value)
    }
}

impl Api for HttpApi {
    fn list(&self, query: &str, page: u32) -> Result<Page<Note>, ApiError> {
        let path = format!("/notes?q={}&page={page}", url_encode(query));
        let (status, body) = self.request("GET", &path, None)?;
        Self::decode(status, &body, &[200], page_from_json)
    }

    fn get(&self, id: u64) -> Result<Note, ApiError> {
        let (status, body) = self.request("GET", &format!("/notes/{id}"), None)?;
        Self::decode(status, &body, &[200], note_from_json)
    }

    fn create(&self, note: &NewNote) -> Result<Note, ApiError> {
        let (status, body) = self.request("POST", "/notes", Some(&new_note_to_json(note)))?;
        Self::decode(status, &body, &[200, 201], note_from_json)
    }

    fn update(&self, id: u64, note: &NewNote) -> Result<Note, ApiError> {
        let (status, body) = self.request(
            "PUT",
            &format!("/notes/{id}"),
            Some(&new_note_to_json(note)),
        )?;
        Self::decode(status, &body, &[200], note_from_json)
    }

    fn delete(&self, id: u64) -> Result<(), ApiError> {
        let (status, _) = self.request("DELETE", &format!("/notes/{id}"), None)?;
        // A 204 carries no body, so only the status is checked here.
        if matches!(status, 200 | 204) {
            Ok(())
        } else {
            Err(ApiError::Status(status))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(source: &str) -> Head {
        let (head, _) = parse_head(source.as_bytes()).expect("valid head");
        head
    }

    #[test]
    fn parses_status_and_headers() {
        let (head, body_start) =
            parse_head(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nX-A: b \r\n\r\nhello")
                .expect("parse");
        assert_eq!(head.status, 200);
        assert_eq!(head.header("content-length"), Some("5"));
        assert_eq!(head.header("X-A"), Some("b"));
        assert_eq!(head.header("missing"), None);
        assert_eq!(body_start, 47);
        assert_eq!(
            &b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nX-A: b \r\n\r\nhello"[body_start..],
            b"hello"
        );
    }

    #[test]
    fn parses_status_without_reason_phrase() {
        assert_eq!(head("HTTP/1.1 204\r\n\r\n").status, 204);
        assert_eq!(head("HTTP/1.0 404 Not Found\r\n\r\n").status, 404);
    }

    #[test]
    fn rejects_malformed_heads() {
        for source in [
            &b""[..],
            b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n",
            b"NOPE 200 OK\r\n\r\n",
            b"HTTP/1.1\r\n\r\n",
            b"HTTP/1.1 abc OK\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nBad Header\r\n\r\n",
            b"HTTP/1.1 200 OK\r\n: value\r\n\r\n",
        ] {
            assert!(parse_head(source).is_err(), "input {source:?} must fail");
        }
    }

    #[test]
    fn reads_content_length_body() {
        let head = head("HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n");
        let mut reader = &b"helloREST"[..];
        let body = read_body(&mut reader, &head).expect("body");
        assert_eq!(body, b"hello");
        assert_eq!(reader.len(), 4, "the read-ahead stays in the reader");
    }

    #[test]
    fn reads_body_until_eof_without_length() {
        let head = head("HTTP/1.1 200 OK\r\n\r\n");
        let mut reader = &b"rest"[..];
        assert_eq!(read_body(&mut reader, &head).expect("body"), b"rest");
    }

    #[test]
    fn decodes_chunked_bodies() {
        let head = head("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n");
        let mut reader = &b"4\r\nWiki\r\n5;ext=1\r\npedia\r\n0\r\nX-T: 1\r\n\r\n"[..];
        assert_eq!(read_body(&mut reader, &head).expect("body"), b"Wikipedia");
    }

    #[test]
    fn decodes_empty_chunked_body() {
        let head = head("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n");
        let mut reader = &b"0\r\n\r\n"[..];
        assert_eq!(read_body(&mut reader, &head).expect("body"), b"");
    }

    #[test]
    fn rejects_malformed_chunked_bodies() {
        let head = head("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n");
        for source in [
            &b"z\r\nWiki\r\n0\r\n\r\n"[..],
            b"4\r\nWiki\r\n0\r\n", // truncated before the final CRLF
            b"4\r\nWikiXX",        // missing CRLF after the chunk
            b"4\r\nWik",           // truncated chunk data
        ] {
            let mut reader = source;
            assert!(
                read_body(&mut reader, &head).is_err(),
                "input {source:?} must fail"
            );
        }
    }

    #[test]
    fn rejects_bad_content_length() {
        let bad_length = head("HTTP/1.1 200 OK\r\nContent-Length: lots\r\n\r\n");
        let mut reader = &b"hello"[..];
        assert!(read_body(&mut reader, &bad_length).is_err());
        let too_long = head("HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n");
        let mut reader = &b"short"[..];
        assert!(read_body(&mut reader, &too_long).is_err());
    }

    #[test]
    fn url_encode_escapes_reserved_characters() {
        assert_eq!(url_encode("a b&c=d"), "a%20b%26c%3Dd");
        assert_eq!(url_encode("å"), "%C3%A5");
        assert_eq!(url_encode("ok-1_~.x"), "ok-1_~.x");
        assert_eq!(url_encode(""), "");
        assert_eq!(crate::api::url_decode("a%20b%26c%3Dd"), "a b&c=d");
        assert_eq!(crate::api::url_decode("%C3%A5"), "å");
        assert_eq!(crate::api::url_decode("a+b"), "a b");
        assert_eq!(crate::api::url_decode("100%"), "100%");
    }

    #[test]
    fn base_url_validation() {
        let api = HttpApi::new("http://example.com:8080", Duration::from_secs(1)).expect("ok");
        assert_eq!(api.base_url(), "http://example.com:8080");
        let api = HttpApi::new("http://example.com", Duration::from_secs(1)).expect("ok");
        assert_eq!(api.base_url(), "http://example.com:80");
        assert!(HttpApi::new("https://example.com", Duration::from_secs(1)).is_err());
        assert!(HttpApi::new("http://", Duration::from_secs(1)).is_err());
        assert!(HttpApi::new("http://host:abc", Duration::from_secs(1)).is_err());
    }
}
