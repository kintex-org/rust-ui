//! A tiny JSON reader and writer for the few types of the notes API.
//!
//! The workspace dependency rules do not allow apps to use `serde`, so this
//! module hand-rolls the small subset the API needs: null, booleans, numbers,
//! strings with the standard escapes, arrays, and objects. Numbers are stored
//! as `f64`, which is exact for every id and count this example produces.

use std::fmt;

use super::{ApiError, NewNote, Note, Page};

/// A parsed JSON value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Json {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// Any JSON number, stored as `f64`.
    Number(f64),
    /// A JSON string, already unescaped.
    String(String),
    /// A JSON array.
    Array(Vec<Json>),
    /// A JSON object; duplicate keys keep their last value on lookup.
    Object(Vec<(String, Json)>),
}

impl Json {
    /// Looks up a member of an object by key.
    pub(crate) fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(members) => members
                .iter()
                .rev()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    /// Returns the string value, if this is a string.
    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the number as `u64`, if this is a non-negative integer.
    pub(crate) fn as_u64(&self) -> Option<u64> {
        match self {
            Json::Number(value) if *value >= 0.0 && value.fract() == 0.0 => Some(*value as u64),
            _ => None,
        }
    }

    /// Returns the bool value, if this is a bool.
    pub(crate) fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// Returns the array items, if this is an array.
    pub(crate) fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }
}

/// A JSON syntax error with the byte position where parsing stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct JsonError {
    /// The error message.
    pub(crate) message: String,
    /// The byte offset in the input.
    pub(crate) position: usize,
}

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (Byte {})", self.message, self.position)
    }
}

/// Parses a complete JSON document; trailing content is an error.
pub(crate) fn parse(input: &str) -> Result<Json, JsonError> {
    let mut parser = Parser {
        bytes: input.as_bytes(),
        pos: 0,
    };
    parser.skip_ws();
    let value = parser.value()?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(parser.error("Unexpected character after the JSON document"));
    }
    Ok(value)
}

/// Serializes a value to compact JSON.
pub(crate) fn stringify(value: &Json) -> String {
    let mut out = String::new();
    write_value(value, &mut out);
    out
}

fn write_value(value: &Json, out: &mut String) {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(true) => out.push_str("true"),
        Json::Bool(false) => out.push_str("false"),
        Json::Number(number) => {
            if number.fract() == 0.0 && number.abs() < 9.0e15 {
                out.push_str(&format!("{}", *number as i64));
            } else {
                out.push_str(&format!("{number}"));
            }
        }
        Json::String(text) => write_string(text, out),
        Json::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_value(item, out);
            }
            out.push(']');
        }
        Json::Object(members) => {
            out.push('{');
            for (index, (key, value)) in members.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_string(key, out);
                out.push(':');
                write_value(value, out);
            }
            out.push('}');
        }
    }
}

fn write_string(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", ch as u32));
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Parser<'_> {
    fn error(&self, message: &str) -> JsonError {
        JsonError {
            message: String::from(message),
            position: self.pos,
        }
    }

    fn skip_ws(&mut self) {
        while matches!(self.bytes.get(self.pos), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn value(&mut self) -> Result<Json, JsonError> {
        match self.peek() {
            Some(b'n') => self.literal(b"null", Json::Null),
            Some(b't') => self.literal(b"true", Json::Bool(true)),
            Some(b'f') => self.literal(b"false", Json::Bool(false)),
            Some(b'"') => self.string().map(Json::String),
            Some(b'[') => self.array(),
            Some(b'{') => self.object(),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(self.error("Unexpected character")),
            None => Err(self.error("Unexpected end of input")),
        }
    }

    fn literal(&mut self, word: &[u8], value: Json) -> Result<Json, JsonError> {
        if self.bytes.len() >= self.pos + word.len()
            && &self.bytes[self.pos..self.pos + word.len()] == word
        {
            self.pos += word.len();
            Ok(value)
        } else {
            Err(self.error("Invalid literal"))
        }
    }

    fn string(&mut self) -> Result<String, JsonError> {
        self.pos += 1; // opening quote
        let mut out = String::new();
        loop {
            match self.peek() {
                None => return Err(self.error("Unterminated string")),
                Some(b'"') => {
                    self.pos += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.pos += 1;
                    let escape = self.peek().ok_or_else(|| self.error("Invalid escape"))?;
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
                            let code = self.hex4()?;
                            out.push(
                                char::from_u32(code)
                                    .ok_or_else(|| self.error("Invalid \\u escape"))?,
                            );
                        }
                        _ => return Err(self.error("Unknown escape")),
                    }
                }
                Some(byte) if byte < 0x20 => {
                    return Err(self.error("Control character in string"));
                }
                Some(_) => {
                    // Copy one UTF-8 encoded scalar value verbatim.
                    let start = self.pos;
                    let len = utf8_len(self.bytes[start]);
                    if start + len > self.bytes.len() {
                        return Err(self.error("Truncated UTF-8 sequence"));
                    }
                    let slice = &self.bytes[start..start + len];
                    let text = std::str::from_utf8(slice)
                        .map_err(|_| self.error("Invalid UTF-8 sequence"))?;
                    out.push_str(text);
                    self.pos += len;
                }
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, JsonError> {
        if self.pos + 4 > self.bytes.len() {
            return Err(self.error("Truncated \\u escape"));
        }
        let mut code = 0_u32;
        for _ in 0..4 {
            let digit = (self.bytes[self.pos] as char)
                .to_digit(16)
                .ok_or_else(|| self.error("Invalid hex digit"))?;
            code = code * 16 + digit;
            self.pos += 1;
        }
        Ok(code)
    }

    fn number(&mut self) -> Result<Json, JsonError> {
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
            _ => return Err(self.error("Invalid number")),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error("Invalid number"));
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
                return Err(self.error("Invalid number"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| self.error("Invalid number"))?;
        text.parse::<f64>()
            .map(Json::Number)
            .map_err(|_| self.error("Invalid number"))
    }

    fn array(&mut self) -> Result<Json, JsonError> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Json::Array(items));
        }
        loop {
            self.skip_ws();
            items.push(self.value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Json::Array(items));
                }
                _ => return Err(self.error("Expected ',' or ']'")),
            }
        }
    }

    fn object(&mut self) -> Result<Json, JsonError> {
        self.pos += 1; // '{'
        let mut members = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Json::Object(members));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(self.error("Expected object key"));
            }
            let key = self.string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(self.error("Expected ':'"));
            }
            self.pos += 1;
            self.skip_ws();
            let value = self.value()?;
            members.push((key, value));
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Json::Object(members));
                }
                _ => return Err(self.error("Expected ',' or '}'")),
            }
        }
    }
}

fn utf8_len(first: u8) -> usize {
    match first {
        0x00..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        _ => 4,
    }
}

/// Builds the JSON object of a note.
pub(crate) fn note_to_json(note: &Note) -> Json {
    Json::Object(vec![
        (String::from("id"), Json::Number(note.id as f64)),
        (String::from("title"), Json::String(note.title.clone())),
        (String::from("body"), Json::String(note.body.clone())),
        (String::from("done"), Json::Bool(note.done)),
    ])
}

/// Builds the JSON object of a create/update payload.
pub(crate) fn new_note_to_json(note: &NewNote) -> Json {
    Json::Object(vec![
        (String::from("title"), Json::String(note.title.clone())),
        (String::from("body"), Json::String(note.body.clone())),
        (String::from("done"), Json::Bool(note.done)),
    ])
}

fn decode_error(message: impl Into<String>) -> ApiError {
    ApiError::Decode(message.into())
}

/// Reads a note back from its JSON object.
pub(crate) fn note_from_json(value: &Json) -> Result<Note, ApiError> {
    let id = value
        .get("id")
        .and_then(Json::as_u64)
        .ok_or_else(|| decode_error("Note without numeric id"))?;
    let title = value
        .get("title")
        .and_then(Json::as_str)
        .ok_or_else(|| decode_error("Note without title"))?;
    let body = value
        .get("body")
        .and_then(Json::as_str)
        .ok_or_else(|| decode_error("Note without body"))?;
    let done = value
        .get("done")
        .and_then(Json::as_bool)
        .ok_or_else(|| decode_error("Note without done"))?;
    Ok(Note::new(id, title, body, done))
}

/// Reads a page of notes back from its JSON object.
pub(crate) fn page_from_json(value: &Json) -> Result<Page<Note>, ApiError> {
    let items = value
        .get("items")
        .and_then(Json::as_array)
        .ok_or_else(|| decode_error("Page without items"))?
        .iter()
        .map(note_from_json)
        .collect::<Result<Vec<_>, _>>()?;
    let page = value
        .get("page")
        .and_then(Json::as_u64)
        .ok_or_else(|| decode_error("Page without page"))? as u32;
    let per_page = value
        .get("per_page")
        .and_then(Json::as_u64)
        .ok_or_else(|| decode_error("Page without per_page"))? as u32;
    let total = value
        .get("total")
        .and_then(Json::as_u64)
        .ok_or_else(|| decode_error("Page without total"))? as usize;
    Ok(Page::new(items, page, per_page, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_value_kinds() {
        let value = parse(r#" {"a": null, "b": [true, false], "c": -12.5e2, "d": "x\ny"} "#)
            .expect("valid JSON");
        assert_eq!(value.get("a"), Some(&Json::Null));
        assert_eq!(
            value.get("b"),
            Some(&Json::Array(vec![Json::Bool(true), Json::Bool(false)]))
        );
        assert_eq!(value.get("c"), Some(&Json::Number(-1250.0)));
        assert_eq!(value.get("d").and_then(Json::as_str), Some("x\ny"));
    }

    #[test]
    fn parses_unicode_escapes_and_utf8() {
        let value = parse(r#""\u03c0\u00f1\u00e5 \u20ac""#).expect("escapes");
        assert_eq!(value.as_str(), Some("πñå €"));
        let value = parse("\"Greetings \u{1F600}\"").expect("utf8");
        assert_eq!(value.as_str(), Some("Greetings 😀"));
    }

    #[test]
    fn rejects_malformed_input() {
        for input in [
            "",
            "{",
            "[1,",
            "{\"a\":1,}",
            "{\"a\" 1}",
            "01",
            "1.",
            "\"abc",
            "\"a\nb\"",
            "tru",
            "nul",
            "[1 2]",
            "{\"a\":1} x",
            "\"\\q\"",
            "\"\\u12\"",
        ] {
            assert!(parse(input).is_err(), "input {input:?} must fail");
        }
    }

    #[test]
    fn error_positions_point_into_the_input() {
        let error = parse("{\"a\": 1,}").unwrap_err();
        assert_eq!(error.position, 8);
        assert!(error.to_string().contains("Byte 8"));
    }

    #[test]
    fn stringify_round_trips() {
        let source = r#"{"id":7,"title":"A \"quoted\" title\nline","body":"b","done":false,"items":[1,2.5,null]}"#;
        let value = parse(source).expect("valid JSON");
        assert_eq!(parse(&stringify(&value)).expect("round trip"), value);
    }

    #[test]
    fn stringify_escapes_control_characters() {
        let value = Json::String(String::from("a\u{0001}b\tc"));
        assert_eq!(stringify(&value), "\"a\\u0001b\\tc\"");
    }

    #[test]
    fn numbers_serialize_without_float_noise() {
        assert_eq!(stringify(&Json::Number(7.0)), "7");
        assert_eq!(stringify(&Json::Number(-3.0)), "-3");
        assert_eq!(stringify(&Json::Number(2.5)), "2.5");
    }

    #[test]
    fn note_mapping_round_trips() {
        let note = Note::new(42, "Title", "Line 1\nLine 2", true);
        let json = note_to_json(&note);
        assert_eq!(note_from_json(&json).expect("decode"), note);
        let text = stringify(&json);
        assert_eq!(
            note_from_json(&parse(&text).expect("parse")).expect("decode"),
            note
        );
    }

    #[test]
    fn note_mapping_rejects_missing_fields() {
        assert!(note_from_json(&Json::Object(vec![])).is_err());
        let wrong = Json::Object(vec![(
            String::from("id"),
            Json::String(String::from("seven")),
        )]);
        assert!(note_from_json(&wrong).is_err());
    }

    #[test]
    fn page_mapping_reads_all_fields() {
        let page = Page::new(
            vec![Note::new(1, "A", "", false), Note::new(2, "B", "", true)],
            2,
            20,
            45,
        );
        let json = Json::Object(vec![
            (
                String::from("items"),
                Json::Array(page.items.iter().map(note_to_json).collect()),
            ),
            (String::from("page"), Json::Number(2.0)),
            (String::from("per_page"), Json::Number(20.0)),
            (String::from("total"), Json::Number(45.0)),
        ]);
        assert_eq!(page_from_json(&json).expect("decode"), page);
        assert!(page_from_json(&Json::Object(vec![])).is_err());
    }

    #[test]
    fn new_note_mapping_writes_only_the_payload_fields() {
        let draft = NewNote::new("T", "B", true);
        let json = new_note_to_json(&draft);
        assert!(json.get("id").is_none());
        assert_eq!(json.get("title").and_then(Json::as_str), Some("T"));
        assert_eq!(json.get("done").and_then(Json::as_bool), Some(true));
    }

    #[test]
    fn duplicate_keys_keep_the_last_value() {
        let value = parse(r#"{"a":1,"a":2}"#).expect("parse");
        assert_eq!(value.get("a").and_then(Json::as_u64), Some(2));
    }
}
