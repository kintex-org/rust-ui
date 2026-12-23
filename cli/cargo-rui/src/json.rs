//! Minimal JSON value type with a parser and a compact serializer.
//!
//! The CLI speaks JSON with agents (`--json`) and reads registry items, so the
//! crate needs JSON without pulling in a serialization framework. Numbers keep
//! their raw literal, object keys keep insertion order, and parsing is capped
//! in depth and input size because registry content is untrusted.

use std::collections::HashMap;
use std::fmt;

/// A parsed JSON value.
///
/// Objects preserve the order of their keys; numbers preserve their original
/// literal so round-tripping never loses precision.
///
/// # Example
///
/// ```
/// use cargo_rui::json::Json;
///
/// let value = Json::parse(r#"{"ok":true,"n":3}"#).expect("valid json");
/// assert_eq!(value.get("ok").and_then(Json::as_bool), Some(true));
/// assert_eq!(value.get("n").and_then(Json::as_i64), Some(3));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    /// JSON `null`.
    Null,
    /// JSON `true` or `false`.
    Bool(bool),
    /// JSON number, kept as the raw literal.
    Number(String),
    /// JSON string.
    String(String),
    /// JSON array.
    Array(Vec<Json>),
    /// JSON object with insertion-ordered keys.
    Object(Vec<(String, Json)>),
}

/// Maximum nesting depth accepted by [`Json::parse`].
pub const MAX_DEPTH: usize = 64;

/// Maximum input size accepted by [`Json::parse`] in bytes.
pub const MAX_INPUT_BYTES: usize = 8 * 1024 * 1024;

impl Json {
    /// Parses a JSON document.
    ///
    /// Returns a human-readable error with the byte position on malformed
    /// input, on nesting deeper than [`MAX_DEPTH`], or on input larger than
    /// [`MAX_INPUT_BYTES`].
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::json::Json;
    ///
    /// assert!(Json::parse("[1, 2, 3]").is_ok());
    /// assert!(Json::parse("{not json}").is_err());
    /// ```
    pub fn parse(input: &str) -> Result<Json, String> {
        if input.len() > MAX_INPUT_BYTES {
            return Err(format!(
                "json input is {} bytes; the limit is {MAX_INPUT_BYTES}",
                input.len()
            ));
        }
        let mut parser = Parser {
            bytes: input.as_bytes(),
            pos: 0,
        };
        parser.skip_ws();
        let value = parser.value(0)?;
        parser.skip_ws();
        if parser.pos != parser.bytes.len() {
            return Err(parser.error("trailing characters after json value"));
        }
        Ok(value)
    }

    /// Returns the value of an object key, or `None` for other variants.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::json::Json;
    ///
    /// let value = Json::parse(r#"{"a":1}"#).expect("valid json");
    /// assert!(value.get("a").is_some());
    /// assert!(value.get("b").is_none());
    /// ```
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Returns the string contents, or `None` for other variants.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::json::Json;
    ///
    /// let value = Json::String("rui".to_string());
    /// assert_eq!(value.as_str(), Some("rui"));
    /// assert_eq!(Json::Null.as_str(), None);
    /// ```
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the boolean, or `None` for other variants.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::json::Json;
    ///
    /// assert_eq!(Json::Bool(true).as_bool(), Some(true));
    /// assert_eq!(Json::Null.as_bool(), None);
    /// ```
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// Returns the number as `i64`, or `None` when the variant is not a
    /// number or the literal is not an integer.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::json::Json;
    ///
    /// assert_eq!(Json::parse("42").ok().and_then(|v| v.as_i64()), Some(42));
    /// assert_eq!(Json::parse("1.5").ok().and_then(|v| v.as_i64()), None);
    /// ```
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Json::Number(raw) => raw.parse::<i64>().ok(),
            _ => None,
        }
    }

    /// Returns the number as `f64`, or `None` for other variants.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::json::Json;
    ///
    /// assert_eq!(Json::parse("1.5").ok().and_then(|v| v.as_f64()), Some(1.5));
    /// ```
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Json::Number(raw) => raw.parse::<f64>().ok(),
            _ => None,
        }
    }

    /// Returns the array elements, or `None` for other variants.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::json::Json;
    ///
    /// let value = Json::parse("[1,2]").expect("valid json");
    /// assert_eq!(value.as_array().map(<[Json]>::len), Some(2));
    /// ```
    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }

    /// Returns the object entries in insertion order, or `None` for other
    /// variants.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::json::Json;
    ///
    /// let value = Json::parse(r#"{"a":1}"#).expect("valid json");
    /// assert_eq!(value.as_object().map(<[(String, Json)]>::len), Some(1));
    /// ```
    pub fn as_object(&self) -> Option<&[(String, Json)]> {
        match self {
            Json::Object(entries) => Some(entries),
            _ => None,
        }
    }

    /// Builds an object from key-value pairs.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::json::Json;
    ///
    /// let value = Json::object(vec![("ok".to_string(), Json::Bool(true))]);
    /// assert_eq!(value.to_string(), r#"{"ok":true}"#);
    /// ```
    pub fn object(entries: Vec<(String, Json)>) -> Json {
        Json::Object(entries)
    }

    /// Builds an array from values.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::json::Json;
    ///
    /// let value = Json::array(vec![Json::from(1_u64), Json::from(2_u64)]);
    /// assert_eq!(value.to_string(), "[1,2]");
    /// ```
    pub fn array(items: Vec<Json>) -> Json {
        Json::Array(items)
    }

    /// Builds a string value.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::json::Json;
    ///
    /// assert_eq!(Json::string("a\"b").to_string(), r#""a\"b""#);
    /// ```
    pub fn string(value: impl Into<String>) -> Json {
        Json::String(value.into())
    }
}

impl fmt::Display for Json {
    /// Serializes the value as compact JSON.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::json::Json;
    ///
    /// let value = Json::object(vec![("k".to_string(), Json::Null)]);
    /// assert_eq!(format!("{value}"), r#"{"k":null}"#);
    /// ```
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_value(f, self)
    }
}

impl From<&str> for Json {
    /// Builds a string value from a string slice.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::json::Json;
    ///
    /// assert_eq!(Json::from("x").as_str(), Some("x"));
    /// ```
    fn from(value: &str) -> Self {
        Json::String(value.to_string())
    }
}

impl From<String> for Json {
    /// Builds a string value from an owned string.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::json::Json;
    ///
    /// assert_eq!(Json::from(String::from("x")).as_str(), Some("x"));
    /// ```
    fn from(value: String) -> Self {
        Json::String(value)
    }
}

impl From<bool> for Json {
    /// Builds a boolean value.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::json::Json;
    ///
    /// assert_eq!(Json::from(true).as_bool(), Some(true));
    /// ```
    fn from(value: bool) -> Self {
        Json::Bool(value)
    }
}

impl From<u64> for Json {
    /// Builds a number value from an unsigned integer.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::json::Json;
    ///
    /// assert_eq!(Json::from(7_u64).as_i64(), Some(7));
    /// ```
    fn from(value: u64) -> Self {
        Json::Number(value.to_string())
    }
}

impl From<usize> for Json {
    /// Builds a number value from a usize.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::json::Json;
    ///
    /// assert_eq!(Json::from(3_usize).to_string(), "3");
    /// ```
    fn from(value: usize) -> Self {
        Json::Number(value.to_string())
    }
}

impl From<i64> for Json {
    /// Builds a number value from a signed integer.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::json::Json;
    ///
    /// assert_eq!(Json::from(-2_i64).as_i64(), Some(-2));
    /// ```
    fn from(value: i64) -> Self {
        Json::Number(value.to_string())
    }
}

fn write_value(f: &mut fmt::Formatter<'_>, value: &Json) -> fmt::Result {
    match value {
        Json::Null => f.write_str("null"),
        Json::Bool(true) => f.write_str("true"),
        Json::Bool(false) => f.write_str("false"),
        Json::Number(raw) => f.write_str(raw),
        Json::String(text) => write_string(f, text),
        Json::Array(items) => {
            f.write_str("[")?;
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    f.write_str(",")?;
                }
                write_value(f, item)?;
            }
            f.write_str("]")
        }
        Json::Object(entries) => {
            f.write_str("{")?;
            for (index, (key, item)) in entries.iter().enumerate() {
                if index > 0 {
                    f.write_str(",")?;
                }
                write_string(f, key)?;
                f.write_str(":")?;
                write_value(f, item)?;
            }
            f.write_str("}")
        }
    }
}

fn write_string(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    f.write_str("\"")?;
    for ch in text.chars() {
        match ch {
            '"' => f.write_str("\\\"")?,
            '\\' => f.write_str("\\\\")?,
            '\n' => f.write_str("\\n")?,
            '\r' => f.write_str("\\r")?,
            '\t' => f.write_str("\\t")?,
            c if (c as u32) < 0x20 => write!(f, "\\u{:04x}", c as u32)?,
            c => write!(f, "{c}")?,
        }
    }
    f.write_str("\"")
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Parser<'_> {
    fn error(&self, message: &str) -> String {
        format!("{message} at byte {}", self.pos)
    }

    fn skip_ws(&mut self) {
        while self
            .bytes
            .get(self.pos)
            .is_some_and(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
        {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn value(&mut self, depth: usize) -> Result<Json, String> {
        if depth > MAX_DEPTH {
            return Err(self.error("json nesting too deep"));
        }
        match self.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => self.string().map(Json::String),
            Some(b't') => self.literal("true", Json::Bool(true)),
            Some(b'f') => self.literal("false", Json::Bool(false)),
            Some(b'n') => self.literal("null", Json::Null),
            Some(b'-' | b'0'..=b'9') => self.number().map(Json::Number),
            Some(_) => Err(self.error("unexpected character")),
            None => Err(self.error("unexpected end of input")),
        }
    }

    fn literal(&mut self, text: &str, value: Json) -> Result<Json, String> {
        if self.bytes[self.pos..].starts_with(text.as_bytes()) {
            self.pos += text.len();
            Ok(value)
        } else {
            Err(self.error("invalid literal"))
        }
    }

    fn number(&mut self) -> Result<String, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(self.error("invalid number")),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error("invalid number fraction"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error("invalid number exponent"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        Ok(String::from_utf8_lossy(&self.bytes[start..self.pos]).into_owned())
    }

    fn string(&mut self) -> Result<String, String> {
        debug_assert_eq!(self.peek(), Some(b'"'));
        self.pos += 1;
        let mut out = String::new();
        loop {
            match self.peek() {
                None => return Err(self.error("unterminated string")),
                Some(b'"') => {
                    self.pos += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.pos += 1;
                    let Some(escape) = self.peek() else {
                        return Err(self.error("unterminated escape"));
                    };
                    self.pos += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let first = self.hex4()?;
                            let code = if (0xD800..0xDC00).contains(&first) {
                                if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                    return Err(self.error("missing low surrogate"));
                                }
                                self.pos += 2;
                                let second = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&second) {
                                    return Err(self.error("invalid low surrogate"));
                                }
                                0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00)
                            } else {
                                first
                            };
                            let Some(ch) = char::from_u32(code) else {
                                return Err(self.error("invalid unicode escape"));
                            };
                            out.push(ch);
                        }
                        _ => return Err(self.error("invalid escape")),
                    }
                }
                Some(byte) if byte < 0x20 => {
                    return Err(self.error("control character in string"));
                }
                Some(_) => {
                    let start = self.pos;
                    while let Some(byte) = self.peek() {
                        if byte == b'"' || byte == b'\\' || byte < 0x20 {
                            break;
                        }
                        self.pos += 1;
                    }
                    let slice = &self.bytes[start..self.pos];
                    let Ok(text) = std::str::from_utf8(slice) else {
                        return Err(self.error("invalid utf-8 in string"));
                    };
                    out.push_str(text);
                }
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let mut value = 0_u32;
        for _ in 0..4 {
            let Some(byte) = self.peek() else {
                return Err(self.error("unterminated unicode escape"));
            };
            let digit = match byte {
                b'0'..=b'9' => (byte - b'0') as u32,
                b'a'..=b'f' => (byte - b'a') as u32 + 10,
                b'A'..=b'F' => (byte - b'A') as u32 + 10,
                _ => return Err(self.error("invalid unicode escape")),
            };
            value = value * 16 + digit;
            self.pos += 1;
        }
        Ok(value)
    }

    fn array(&mut self, depth: usize) -> Result<Json, String> {
        self.pos += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Json::Array(items));
        }
        loop {
            self.skip_ws();
            items.push(self.value(depth + 1)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Json::Array(items));
                }
                _ => return Err(self.error("expected `,` or `]` in array")),
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Json, String> {
        self.pos += 1;
        let mut entries: Vec<(String, Json)> = Vec::new();
        // Key -> index in `entries`, so duplicate detection stays O(1) per
        // key instead of scanning all previous keys.
        let mut seen: HashMap<String, usize> = HashMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Json::Object(entries));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(self.error("expected string key in object"));
            }
            let key = self.string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(self.error("expected `:` in object"));
            }
            self.pos += 1;
            self.skip_ws();
            let value = self.value(depth + 1)?;
            match seen.get(key.as_str()) {
                Some(&index) => entries[index].1 = value,
                None => {
                    seen.insert(key.clone(), entries.len());
                    entries.push((key, value));
                }
            }
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Json::Object(entries));
                }
                _ => return Err(self.error("expected `,` or `}` in object")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_preserves_values() {
        let source = r#"{"a":[1,2.5,null,true,"x\ny"],"b":{"c":-3e2},"a":2}"#;
        let value = Json::parse(source).expect("parses");
        // Duplicate keys keep the last value, first position.
        assert_eq!(value.get("a").and_then(Json::as_i64), Some(2));
        let serialized = value.to_string();
        let reparsed = Json::parse(&serialized).expect("reparses");
        assert_eq!(value, reparsed);
    }

    #[test]
    fn many_keys_parse_quickly_and_keep_duplicate_semantics() {
        // 200k distinct keys would need ~2e10 key comparisons with a linear
        // duplicate scan; the parser must track seen keys in a hash map.
        let mut source = String::from("{");
        for index in 0..200_000 {
            if index > 0 {
                source.push(',');
            }
            source.push_str(&format!("\"key{index}\":{index}"));
        }
        // A duplicate key keeps the first position and the last value.
        source.push_str(",\"key0\":-1}");
        let start = std::time::Instant::now();
        let value = Json::parse(&source).expect("parses");
        let elapsed = start.elapsed();
        assert!(elapsed.as_secs() < 10, "parsing 200k keys took {elapsed:?}");
        let entries = value.as_object().expect("object");
        assert_eq!(entries.len(), 200_000);
        assert_eq!(entries[0].0, "key0");
        assert_eq!(entries[0].1.as_i64(), Some(-1));
        assert_eq!(entries[1].0, "key1");
        assert_eq!(entries[199_999].0, "key199999");
        assert_eq!(value.get("key99999").and_then(Json::as_i64), Some(99999));
    }

    #[test]
    fn parses_unicode_escapes_and_surrogates() {
        let value = Json::parse(r#""Aé\ud83d\ude00""#).expect("parses");
        assert_eq!(value.as_str(), Some("Aé\u{1F600}"));
    }

    #[test]
    fn rejects_malformed_input() {
        for source in [
            "",
            "{",
            "[1,",
            "{\"a\":}",
            "01",
            "1.",
            "\"unterminated",
            "\"bad\\x\"",
            "true false",
            "{\"a\":1,}",
        ] {
            assert!(Json::parse(source).is_err(), "accepted {source:?}");
        }
    }

    #[test]
    fn rejects_excessive_depth() {
        let deep = "[".repeat(MAX_DEPTH + 2);
        assert!(Json::parse(&deep).is_err());
    }

    #[test]
    fn fuzz_parse_never_panics() {
        let mut state = 0x853c_49e6_d1a3_7b25_u64;
        let mut next = move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as u32
        };
        // Random bytes (lossy-decoded to valid UTF-8).
        for _ in 0..5000 {
            let len = (next() % 48) as usize;
            let bytes: Vec<u8> = (0..len).map(|_| (next() % 256) as u8).collect();
            let input = String::from_utf8_lossy(&bytes);
            let _ = Json::parse(&input);
        }
        // Random JSON-ish ASCII soup.
        let alphabet: &[u8] = b"{}[]\",:0123456789truefalsn.\\u\" \n\t-+.eE";
        for _ in 0..5000 {
            let len = (next() % 64) as usize;
            let input: String = (0..len)
                .map(|_| alphabet[(next() as usize) % alphabet.len()] as char)
                .collect();
            let _ = Json::parse(&input);
        }
        // Deep nesting beyond the limit must error, not overflow the stack.
        let deep = "[".repeat(100_000);
        assert!(Json::parse(&deep).is_err());
    }

    #[test]
    fn serializes_control_characters() {
        let value = Json::String("a\u{0001}b\tc".to_string());
        assert_eq!(value.to_string(), "\"a\\u0001b\\tc\"");
    }
}
