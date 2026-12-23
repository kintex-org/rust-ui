//! Header comments on copied component files.
//!
//! Every file `cargo rui add` writes starts with one comment line naming the
//! origin, version, and content hash, so humans see where the code came from
//! and `diff`/`update` can re-derive metadata. The authoritative record lives
//! in `.rui/lock.json`; the header is the human-readable and fallback copy.

/// Metadata parsed from or rendered into a file header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Header {
    /// Registry item name, for example `button`.
    pub(crate) name: String,
    /// Registry item version, for example `0.1.0`.
    pub(crate) version: String,
    /// Lowercase hex SHA-256 of the registry file content (without header).
    pub(crate) sha256: String,
    /// Source identifier, for example `registry`, `@acme`, or a URL.
    pub(crate) source: String,
}

/// Renders the first line of a copied file.
pub(crate) fn render(target: &str, header: &Header) -> String {
    format!(
        "// {target} — rui-registry name={} version={} sha256={} source={} (copied by cargo rui; freely editable)\n",
        header.name,
        header.version,
        header.sha256,
        encode_source(&header.source),
    )
}

/// Parses the header line of `content`.
///
/// Returns the header and the remaining content (everything after the first
/// line) when the first line is a rui-registry header, otherwise `None`.
pub(crate) fn parse(content: &str) -> Option<(Header, &str)> {
    let (first, rest) = content.split_once('\n')?;
    let marker = first.find("rui-registry ")?;
    if !first.trim_start().starts_with("//") {
        return None;
    }
    let mut name = None;
    let mut version = None;
    let mut sha256 = None;
    let mut source = None;
    for token in first[marker + "rui-registry ".len()..].split_whitespace() {
        if token.starts_with('(') {
            break;
        }
        let (key, value) = token.split_once('=')?;
        match key {
            "name" => name = Some(value.to_string()),
            "version" => version = Some(value.to_string()),
            "sha256" => sha256 = Some(value.to_string()),
            "source" => source = Some(decode_source(value)),
            _ => {}
        }
    }
    Some((
        Header {
            name: name?,
            version: version?,
            sha256: sha256?,
            source: source?,
        },
        rest,
    ))
}

/// Removes the header line when present, returning the raw file content.
pub(crate) fn strip(content: &str) -> &str {
    parse(content).map_or(content, |(_, rest)| rest)
}

fn encode_source(source: &str) -> String {
    source
        .replace('%', "%25")
        .replace(' ', "%20")
        .replace('(', "%28")
        .replace(')', "%29")
}

fn decode_source(source: &str) -> String {
    source
        .replace("%20", " ")
        .replace("%28", "(")
        .replace("%29", ")")
        .replace("%25", "%")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_header() {
        let header = Header {
            name: "button".to_string(),
            version: "0.1.0".to_string(),
            sha256: "abc123".to_string(),
            source: "@my registry".to_string(),
        };
        let line = render("src/ui/button.rs", &header);
        let content = format!("{line}pub fn Button() {{}}\n");
        let (parsed, rest) = parse(&content).expect("header parses");
        assert_eq!(parsed, header);
        assert_eq!(rest, "pub fn Button() {}\n");
        assert_eq!(strip(&content), "pub fn Button() {}\n");
    }

    #[test]
    fn ignores_plain_files() {
        assert!(parse("// just a comment\ncode\n").is_none());
        assert!(parse("no newline").is_none());
        assert_eq!(
            strip("// just a comment\ncode\n"),
            "// just a comment\ncode\n"
        );
    }

    #[test]
    fn strip_handles_crlf_files() {
        let header = Header {
            name: "button".to_string(),
            version: "0.1.0".to_string(),
            sha256: "abc123".to_string(),
            source: "registry".to_string(),
        };
        let line = render("src/ui/button.rs", &header).replace('\n', "\r\n");
        let content = format!("{line}pub fn Button() {{}}\r\n");
        let (parsed, rest) = parse(&content).expect("header parses");
        assert_eq!(parsed, header);
        assert_eq!(rest, "pub fn Button() {}\r\n");
        assert_eq!(strip(&content), "pub fn Button() {}\r\n");
    }
}
