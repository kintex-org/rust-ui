//! Fetching registry content over the network.
//!
//! Only `https` URLs are allowed, plus plain `http` on loopback hosts
//! (`localhost`, `127.0.0.1`, `::1`) so local registries can be tested
//! without TLS. Fetching shells out to the system `curl`; the crate itself
//! keeps no HTTP/TLS dependency, and every response is size-capped because
//! registry content is untrusted.
//!
//! Redirects are followed manually, one hop at a time, and every hop is
//! validated against the transport policy: https never downgrades to http,
//! loopback http never redirects to a remote http host, and no other
//! protocol is ever used. curl runs with `-q` as its first argument (no
//! curlrc), `--globoff`, and a protocol allowlist; the response body is
//! read through a pipe that stops at the size limit instead of buffering
//! the whole response first.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::{Error, codes};

/// Maximum bytes accepted for one fetched document.
pub(crate) const MAX_FETCH_BYTES: u64 = 4 * 1024 * 1024;

/// Maximum redirect hops followed for one fetch.
const MAX_REDIRECTS: usize = 5;

static HEADER_COUNTER: AtomicU64 = AtomicU64::new(0);

/// The scheme and host of a parsed URL.
struct UrlParts {
    scheme: String,
    host: String,
}

/// Splits a URL into lowercase scheme and host, or returns `None` when the
/// URL is malformed (whitespace, control characters, userinfo tricks,
/// bad ports).
fn parse_url(url: &str) -> Option<UrlParts> {
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return None;
    }
    // Userinfo (`https://user@host/…`) must not hide the real host.
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, after)| after);
    let host = if let Some(bracketed) = host_port.strip_prefix('[') {
        let end = bracketed.find(']')?;
        let host = &bracketed[..end];
        let after = &bracketed[end + 1..];
        if !after.is_empty() && !after.starts_with(':') {
            return None;
        }
        host
    } else {
        let (host, port) = host_port
            .rsplit_once(':')
            .map_or((host_port, None), |(h, p)| (h, Some(p)));
        if let Some(port) = port
            && (port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
        host
    };
    if host.is_empty() {
        return None;
    }
    Some(UrlParts {
        scheme,
        host: host.to_ascii_lowercase(),
    })
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

/// Whether the URL points at a loopback host (http or https).
pub(crate) fn is_loopback_url(url: &str) -> bool {
    parse_url(url).is_some_and(|parts| is_loopback_host(&parts.host))
}

/// Whether the URL is an http(s) URL that does not point at a loopback
/// host — the "remote" case for registry sources and redirect hops.
pub(crate) fn is_remote_url(url: &str) -> bool {
    parse_url(url).is_some_and(|parts| {
        matches!(parts.scheme.as_str(), "http" | "https") && !is_loopback_host(&parts.host)
    })
}

/// Validates a registry URL against the transport policy.
///
/// Allowed: `https://<any host>` and `http(s)://<loopback>`. Everything
/// else — other schemes, plain http on remote hosts, URLs with whitespace or
/// control characters — fails with RUI0009.
pub(crate) fn validate_registry_url(url: &str) -> Result<(), Error> {
    let insecure = || {
        Error::new(
            codes::INSECURE_URL,
            format!("registry URL `{url}` is not allowed; use https, or http only on localhost"),
        )
    };
    let Some(parts) = parse_url(url) else {
        return Err(insecure());
    };
    match parts.scheme.as_str() {
        "https" => Ok(()),
        "http" if is_loopback_host(&parts.host) => Ok(()),
        _ => Err(insecure()),
    }
}

/// Validates one redirect hop against the transport policy.
///
/// The target must be an allowed registry URL on its own (which already
/// confines plain http to loopback hosts and rejects other protocols).
/// Additionally an https URL never redirects down to plain http, and a
/// redirect from a non-loopback host to a loopback host is refused
/// regardless of scheme, so remote content cannot make the CLI contact
/// local services. Loopback sources may redirect to loopback hosts and to
/// remote https URLs.
fn validate_redirect(from: &str, to: &str) -> Result<(), Error> {
    validate_registry_url(to)?;
    if let (Some(from_parts), Some(to_parts)) = (parse_url(from), parse_url(to)) {
        if from_parts.scheme == "https" && to_parts.scheme == "http" {
            return Err(Error::new(
                codes::INSECURE_URL,
                format!("refusing to follow a redirect from https down to http: `{to}`"),
            ));
        }
        if !is_loopback_host(&from_parts.host) && is_loopback_host(&to_parts.host) {
            return Err(Error::new(
                codes::INSECURE_URL,
                format!(
                    "refusing to follow a redirect from a remote host to the loopback address `{to}`"
                ),
            ));
        }
    }
    Ok(())
}

/// Resolves a `Location` header against the URL that produced it.
fn resolve_redirect(base: &str, location: &str) -> Result<String, Error> {
    let failed = || {
        Error::new(
            codes::FETCH_FAILED,
            format!("cannot resolve redirect `{location}` from {base}"),
        )
    };
    let location = location.trim();
    if location.is_empty() {
        return Err(failed());
    }
    if location.starts_with("https://") || location.starts_with("http://") {
        return Ok(location.to_string());
    }
    let Some(scheme_end) = base.find("://").map(|index| index + 3) else {
        return Err(failed());
    };
    let rest = &base[scheme_end..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let origin = &base[..scheme_end + authority_end];
    if let Some(stripped) = location.strip_prefix("//") {
        return Ok(format!("{}://{stripped}", &base[..scheme_end - 3]));
    }
    if location.starts_with('/') {
        return Ok(format!("{origin}{location}"));
    }
    if let Some(stripped) = location.strip_prefix('?') {
        let without_query = base.split(['?', '#']).next().unwrap_or(base);
        return Ok(format!("{without_query}?{stripped}"));
    }
    // Relative path: merge with the base directory and normalize.
    let base_path = &base[scheme_end + authority_end..];
    let base_path = base_path.split(['?', '#']).next().unwrap_or(base_path);
    let dir = match base_path.rfind('/') {
        Some(index) => &base_path[..=index],
        None => "/",
    };
    Ok(normalize_dot_segments(&format!("{origin}{dir}{location}")))
}

/// Lexically removes `.` and `..` segments from a URL path.
fn normalize_dot_segments(url: &str) -> String {
    let Some(scheme_end) = url.find("://").map(|index| index + 3) else {
        return url.to_string();
    };
    let rest = &url[scheme_end..];
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let origin = &url[..scheme_end + authority_end];
    let path = &url[scheme_end + authority_end..];
    let mut segments: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            segment => segments.push(segment),
        }
    }
    format!("{origin}/{}", segments.join("/"))
}

/// One fetch hop: either a final body or a redirect target.
enum Hop {
    Body(String),
    Redirect(String),
}

/// Fetches `url` as UTF-8 text, capped at `max_bytes`, following up to
/// [`MAX_REDIRECTS`] redirects with per-hop validation.
///
/// Failures to spawn `curl`, non-zero exit statuses, oversized responses,
/// redirect policy violations, and invalid UTF-8 all return an error naming
/// the remedy.
pub(crate) fn fetch_url(url: &str, max_bytes: u64) -> Result<String, Error> {
    validate_registry_url(url)?;
    let mut current = url.to_string();
    for _ in 0..MAX_REDIRECTS {
        match fetch_once(&current, max_bytes)? {
            Hop::Body(text) => return Ok(text),
            Hop::Redirect(location) => {
                let next = resolve_redirect(&current, &location)?;
                validate_redirect(&current, &next)?;
                current = next;
            }
        }
    }
    Err(Error::new(
        codes::FETCH_FAILED,
        format!("fetching {url} exceeded {MAX_REDIRECTS} redirects"),
    ))
}

/// Fetches one URL without following redirects.
fn fetch_once(url: &str, max_bytes: u64) -> Result<Hop, Error> {
    let counter = HEADER_COUNTER.fetch_add(1, Ordering::Relaxed);
    let header_path = std::env::temp_dir().join(format!(
        "cargo-rui-headers-{}-{counter}",
        std::process::id()
    ));
    let result = fetch_once_inner(url, max_bytes, &header_path);
    let _ = std::fs::remove_file(&header_path);
    result
}

fn fetch_once_inner(url: &str, max_bytes: u64, header_path: &Path) -> Result<Hop, Error> {
    let mut child = Command::new("curl")
        // `-q` must be the first argument: it disables the default curlrc,
        // which could otherwise inject proxies or extra protocols.
        .arg("-q")
        .args([
            "--silent",
            "--show-error",
            "--fail",
            "--globoff",
            "--max-time",
            "30",
            "--proto",
            "=https,http",
            "--max-filesize",
            &max_bytes.to_string(),
            "--dump-header",
            &header_path.display().to_string(),
            url,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            Error::new(
                codes::FETCH_FAILED,
                format!("cannot run curl to fetch {url}: {error}; install curl or use a local path registry"),
            )
        })?;

    // Read the body through a pipe capped at `max_bytes`: a server that
    // streams without a known length is cut off here, not after the whole
    // response was buffered.
    let mut stdout = child.stdout.take().expect("stdout was piped");
    let mut body: Vec<u8> = Vec::new();
    let mut chunk = [0_u8; 8192];
    let mut too_large = false;
    loop {
        match stdout.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                if body.len() + read > max_bytes as usize {
                    too_large = true;
                    break;
                }
                body.extend_from_slice(&chunk[..read]);
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Error::new(
                    codes::FETCH_FAILED,
                    format!("reading the response from {url} failed: {error}"),
                ));
            }
        }
    }
    if too_large {
        let _ = child.kill();
        let _ = child.wait();
        return Err(Error::new(
            codes::TOO_LARGE,
            format!("response from {url} exceeds the limit of {max_bytes} bytes"),
        ));
    }
    let output = child.wait_with_output().map_err(|error| {
        Error::new(
            codes::FETCH_FAILED,
            format!("cannot wait for curl fetching {url}: {error}"),
        )
    })?;
    if !output.status.success() {
        // curl exit 63 means the --max-filesize limit was hit; report it as
        // a size error regardless of curl version.
        if output.status.code() == Some(63) {
            return Err(Error::new(
                codes::TOO_LARGE,
                format!("response from {url} exceeds the limit of {max_bytes} bytes"),
            ));
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr = stderr.trim();
        return Err(Error::new(
            codes::FETCH_FAILED,
            format!("fetching {url} failed: {stderr}"),
        ));
    }

    let headers = std::fs::read_to_string(header_path).unwrap_or_default();
    let (status, location) = parse_last_response(&headers);
    if (300..400).contains(&status)
        && let Some(location) = location
    {
        return Ok(Hop::Redirect(location));
    }
    let text = String::from_utf8(body).map_err(|_| {
        Error::new(
            codes::FETCH_FAILED,
            format!("response from {url} is not valid UTF-8"),
        )
    })?;
    Ok(Hop::Body(text))
}

/// Extracts the status code and `Location` header of the last response
/// block in a curl `--dump-header` file.
fn parse_last_response(headers: &str) -> (u32, Option<String>) {
    let normalized = headers.replace("\r\n", "\n");
    let block = normalized
        .split("\n\n")
        .filter(|block| !block.trim().is_empty())
        .last()
        .unwrap_or("");
    let mut lines = block.lines();
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u32>().ok())
        .unwrap_or(0);
    let mut location = None;
    for line in lines {
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("location")
        {
            location = Some(value.trim().to_string());
        }
    }
    (status, location)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_https_and_loopback_http() {
        for url in [
            "https://example.com/registry/index.json",
            "https://localhost:8080/index.json",
            "http://localhost:8080/index.json",
            "http://127.0.0.1/index.json",
            "http://[::1]:9000/index.json",
        ] {
            assert!(validate_registry_url(url).is_ok(), "rejected {url}");
        }
    }

    #[test]
    fn rejects_insecure_urls() {
        for url in [
            "http://example.com/index.json",
            "http://localhost@evil.com/index.json",
            "ftp://example.com/index.json",
            "https:///index.json",
            "https://exa mple.com/index.json",
            "example.com/index.json",
            "https://example.com:abc/index.json",
        ] {
            let error = validate_registry_url(url).expect_err("must reject");
            assert_eq!(error.code, codes::INSECURE_URL, "wrong code for {url}");
        }
    }

    #[test]
    fn loopback_detection_covers_ipv4_ipv6_and_name() {
        assert!(is_loopback_url("http://127.0.0.1:8080/index.json"));
        assert!(is_loopback_url("http://localhost/index.json"));
        assert!(is_loopback_url("https://[::1]/index.json"));
        assert!(!is_loopback_url("https://example.com/index.json"));
        assert!(!is_loopback_url("http://127.0.0.1@evil.com/index.json"));
    }

    #[test]
    fn redirect_policy_blocks_downgrades_and_foreign_http() {
        // https never downgrades to http.
        let error = validate_redirect("https://example.com/a", "http://example.com/b")
            .expect_err("downgrade must be refused");
        assert_eq!(error.code, codes::INSECURE_URL);
        // Other protocols are refused outright.
        assert!(validate_redirect("https://example.com/a", "ftp://example.com/b").is_err());
        assert!(validate_redirect("https://example.com/a", "file:///etc/passwd").is_err());
        // Loopback http may not redirect to a remote http host…
        assert!(
            validate_redirect("http://127.0.0.1:8000/a", "http://192.0.2.1/b").is_err(),
            "remote http redirect must be refused"
        );
        // …but may redirect to another loopback http URL or to https.
        assert!(validate_redirect("http://127.0.0.1:8000/a", "http://localhost:9000/b").is_ok());
        assert!(validate_redirect("http://localhost:8000/a", "https://example.com/b").is_ok());
        assert!(validate_redirect("https://example.com/a", "https://other.example/b").is_ok());
    }

    #[test]
    fn redirects_from_remote_hosts_to_loopback_are_refused() {
        // A redirect from a non-loopback host to a loopback host is refused
        // regardless of scheme (review round 3, point 2).
        for target in [
            "https://localhost/b",
            "https://127.0.0.1/b",
            "https://[::1]/b",
            "http://localhost/b",
            "http://127.0.0.1:8080/b",
            "http://[::1]/b",
        ] {
            let error = validate_redirect("https://example.com/a", target)
                .expect_err("remote to loopback must be refused");
            assert_eq!(error.code, codes::INSECURE_URL, "wrong code for {target}");
        }
        // Loopback sources may still redirect to loopback hosts and to
        // remote https URLs.
        assert!(validate_redirect("http://127.0.0.1:8000/a", "http://localhost:9000/b").is_ok());
        assert!(validate_redirect("http://127.0.0.1:8000/a", "https://[::1]/b").is_ok());
        assert!(validate_redirect("https://localhost/a", "https://127.0.0.1/b").is_ok());
        assert!(validate_redirect("http://127.0.0.1:8000/a", "https://example.com/b").is_ok());
        // Remote to remote stays allowed.
        assert!(validate_redirect("https://example.com/a", "https://other.example/b").is_ok());
    }

    #[test]
    fn resolves_relative_redirect_locations() {
        let base = "https://example.com/reg/items/card.json";
        assert_eq!(
            resolve_redirect(base, "https://other.example/x.json").expect("absolute"),
            "https://other.example/x.json"
        );
        assert_eq!(
            resolve_redirect(base, "/reg/index.json").expect("root-relative"),
            "https://example.com/reg/index.json"
        );
        assert_eq!(
            resolve_redirect(base, "dep.json").expect("relative"),
            "https://example.com/reg/items/dep.json"
        );
        assert_eq!(
            resolve_redirect(base, "../index.json").expect("parent"),
            "https://example.com/reg/index.json"
        );
        assert_eq!(
            resolve_redirect(base, "//cdn.example/x.json").expect("scheme-relative"),
            "https://cdn.example/x.json"
        );
        assert!(resolve_redirect(base, "").is_err());
    }

    #[test]
    fn parses_last_response_block() {
        let headers = "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 302 Found\r\nLocation: /real/index.json\r\nContent-Length: 0\r\n\r\n";
        let (status, location) = parse_last_response(headers);
        assert_eq!(status, 302);
        assert_eq!(location.as_deref(), Some("/real/index.json"));
        let (status, location) =
            parse_last_response("HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\n");
        assert_eq!(status, 200);
        assert_eq!(location, None);
    }
}
