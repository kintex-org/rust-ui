//! Minimal HTTP/1.1 request reader and response writer with strict limits.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use crate::config::InspectLimits;

/// Failure while reading an HTTP request from a client connection.
#[derive(Debug)]
pub(crate) enum HttpError {
    HeaderTooLarge,
    BodyTooLarge,
    ReadTimeout,
    Malformed(String),
    Io(String),
}

/// Parsed HTTP request head and body.
#[derive(Debug)]
pub(crate) struct HttpRequest {
    pub method: String,
    pub target: String,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpRequest {
    /// Returns the path portion of the request target (without query).
    pub fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or(&self.target)
    }

    /// Returns all values of a header in arrival order.
    pub fn headers(&self, name: &str) -> Vec<&str> {
        self.headers
            .iter()
            .filter(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
            .collect()
    }
}

/// Reads one complete HTTP request under the configured size and time limits.
pub(crate) fn read_request(
    stream: &mut TcpStream,
    limits: &InspectLimits,
) -> Result<HttpRequest, HttpError> {
    let deadline = Instant::now() + limits.read_timeout();
    let mut buffer = Vec::with_capacity(1024);
    let head_len;

    loop {
        if let Some(position) = find_subslice(&buffer, b"\r\n\r\n") {
            head_len = position + 4;
            if head_len > limits.max_header_bytes {
                return Err(HttpError::HeaderTooLarge);
            }
            break;
        }
        if buffer.len() > limits.max_header_bytes {
            return Err(HttpError::HeaderTooLarge);
        }
        let remaining = remaining(deadline)?;
        stream
            .set_read_timeout(Some(remaining))
            .map_err(|error| HttpError::Io(error.to_string()))?;
        let mut chunk = [0u8; 4096];
        match stream.read(&mut chunk) {
            Ok(0) => {
                return Err(HttpError::Malformed(String::from(
                    "connection closed before request headers were complete",
                )));
            }
            Ok(count) => {
                buffer.extend_from_slice(&chunk[..count]);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock
                    || error.kind() == io::ErrorKind::TimedOut =>
            {
                return Err(HttpError::ReadTimeout);
            }
            Err(error) => return Err(HttpError::Malformed(format!("read failed: {error}"))),
        }
    }

    let head = buffer[..head_len - 4].to_vec();
    let head_text = std::str::from_utf8(&head)
        .map_err(|_| HttpError::Malformed(String::from("request headers are not UTF-8")))?;
    let mut lines = head_text.split("\r\n");
    let request_line = lines
        .next()
        .ok_or_else(|| HttpError::Malformed(String::from("missing request line")))?;
    let mut parts = request_line.split(' ').filter(|part| !part.is_empty());
    let method = parts
        .next()
        .ok_or_else(|| HttpError::Malformed(String::from("missing HTTP method")))?;
    let target = parts
        .next()
        .ok_or_else(|| HttpError::Malformed(String::from("missing request target")))?;
    let version = parts
        .next()
        .ok_or_else(|| HttpError::Malformed(String::from("missing HTTP version")))?;
    if parts.next().is_some() {
        return Err(HttpError::Malformed(String::from(
            "too many tokens in request line",
        )));
    }
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Err(HttpError::Malformed(String::from(
            "unsupported HTTP version",
        )));
    }
    if target.len() > limits.max_header_bytes || !target.starts_with('/') {
        return Err(HttpError::Malformed(String::from("invalid request target")));
    }

    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            return Err(HttpError::Malformed(String::from(
                "folded header lines are not supported",
            )));
        }
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| HttpError::Malformed(String::from("header without colon")))?;
        if name.is_empty()
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
        {
            return Err(HttpError::Malformed(String::from("invalid header name")));
        }
        if value
            .bytes()
            .any(|byte| byte == 0 || byte == b'\r' || byte == b'\n')
        {
            return Err(HttpError::Malformed(String::from("invalid header value")));
        }
        if headers.len() >= 128 {
            return Err(HttpError::HeaderTooLarge);
        }
        headers.push((name.to_ascii_lowercase(), value.trim().to_string()));
    }

    if let Some(encoding) = headers
        .iter()
        .find(|(name, _)| name == "transfer-encoding")
        .map(|(_, value)| value.as_str())
    {
        return Err(HttpError::Malformed(format!(
            "unsupported Transfer-Encoding: {encoding}"
        )));
    }

    let mut content_length: Option<usize> = None;
    for (name, value) in &headers {
        if name != "content-length" {
            continue;
        }
        let length: usize = value
            .parse()
            .map_err(|_| HttpError::Malformed(String::from("invalid Content-Length")))?;
        if let Some(previous) = content_length
            && previous != length
        {
            return Err(HttpError::Malformed(String::from(
                "conflicting Content-Length headers",
            )));
        }
        content_length = Some(length);
    }
    let content_length = content_length.unwrap_or(0);
    if content_length > limits.max_body_bytes {
        return Err(HttpError::BodyTooLarge);
    }

    let total = head_len
        .checked_add(content_length)
        .ok_or(HttpError::BodyTooLarge)?;
    while buffer.len() < total {
        let remaining = remaining(deadline)?;
        stream
            .set_read_timeout(Some(remaining))
            .map_err(|error| HttpError::Io(error.to_string()))?;
        let wanted = (total - buffer.len()).min(4096);
        let mut chunk = vec![0u8; wanted];
        match stream.read(&mut chunk) {
            Ok(0) => {
                return Err(HttpError::Malformed(String::from(
                    "connection closed before request body was complete",
                )));
            }
            Ok(count) => buffer.extend_from_slice(&chunk[..count]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock
                    || error.kind() == io::ErrorKind::TimedOut =>
            {
                return Err(HttpError::ReadTimeout);
            }
            Err(error) => return Err(HttpError::Malformed(format!("read failed: {error}"))),
        }
    }

    Ok(HttpRequest {
        method: method.to_string(),
        target: target.to_string(),
        headers,
        body: buffer[head_len..total].to_vec(),
    })
}

fn remaining(deadline: Instant) -> Result<Duration, HttpError> {
    match deadline.checked_duration_since(Instant::now()) {
        Some(duration) if !duration.is_zero() => Ok(duration),
        _ => Err(HttpError::ReadTimeout),
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Writes a complete HTTP/1.1 response with `Connection: close`.
pub(crate) fn write_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: Option<&str>,
    extra_headers: &[(&str, &str)],
    body: &[u8],
) -> io::Result<()> {
    let reason = reason_phrase(status);
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    if let Some(content_type) = content_type {
        head.push_str(&format!("Content-Type: {content_type}\r\n"));
    }
    for (name, value) in extra_headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    if !body.is_empty() {
        stream.write_all(body)?;
    }
    stream.flush()
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Status",
    }
}
