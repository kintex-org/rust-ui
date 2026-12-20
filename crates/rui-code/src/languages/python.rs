use crate::TokenKind;
use crate::lex::{
    Emitter, LineLexer, State, advance_char, boxed, byte_at, char_at, is_ident_start,
    is_upper_snake, next_non_space, prev_non_space, scan_ident, scan_number, starts_uppercase,
};

pub(crate) fn lexer() -> Box<dyn LineLexer> {
    boxed(PythonState {
        mode: Mode::Normal,
        expect_fn: false,
        expect_type: false,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    Triple(char),
}

#[derive(Clone)]
struct PythonState {
    mode: Mode,
    expect_fn: bool,
    expect_type: bool,
}

impl State for PythonState {
    fn lex(&mut self, content: &str, out: &mut Emitter<'_>) {
        let len = content.len();
        let mut i = 0;
        while i < len {
            match self.mode {
                Mode::Triple(quote) => {
                    let start = i;
                    let (end, closed) = scan_triple(content, start, quote);
                    out.push(start, end, TokenKind::String);
                    if closed {
                        self.mode = Mode::Normal;
                    }
                    i = end;
                    continue;
                }
                Mode::Normal => {}
            }

            let Some(ch) = char_at(content, i) else {
                break;
            };
            if ch.is_whitespace() {
                let start = i;
                let mut j = i;
                while let Some(c) = char_at(content, j) {
                    if !c.is_whitespace() {
                        break;
                    }
                    j += c.len_utf8();
                }
                out.push(start, j, TokenKind::Plain);
                i = j;
                continue;
            }
            if ch == '#' {
                out.push(i, len, TokenKind::Comment);
                break;
            }
            if let Some((quote_pos, quote, triple, _raw)) = string_start(content, i) {
                let start = i;
                if triple {
                    let (end, closed) = scan_triple(content, quote_pos + 3, quote);
                    out.push(start, end, TokenKind::String);
                    if !closed {
                        self.mode = Mode::Triple(quote);
                    }
                    i = end;
                } else {
                    let (end, _closed) = scan_quoted(content, quote_pos + 1, quote);
                    out.push(start, end, TokenKind::String);
                    i = end;
                }
                continue;
            }
            if ch == '@' {
                let end_ident = scan_ident(content, i + 1);
                let end = if end_ident > i + 1 { end_ident } else { i + 1 };
                out.push(i, end, TokenKind::Attribute);
                i = end;
                continue;
            }
            if is_ident_start(ch) {
                let start = i;
                let end = scan_ident(content, i);
                let word = &content[start..end];
                i = end;
                if matches!(word, "True" | "False" | "None") {
                    out.push(start, end, TokenKind::Constant);
                    self.expect_fn = false;
                    self.expect_type = false;
                    continue;
                }
                if is_python_primitive(word) {
                    out.push(start, end, TokenKind::Type);
                    self.expect_fn = false;
                    self.expect_type = false;
                    continue;
                }
                if is_python_keyword(word) {
                    out.push(start, end, TokenKind::Keyword);
                    if word == "def" {
                        self.expect_fn = true;
                        self.expect_type = false;
                    } else if word == "class" {
                        self.expect_type = true;
                        self.expect_fn = false;
                    }
                    continue;
                }
                if self.expect_fn {
                    self.expect_fn = false;
                    self.expect_type = false;
                    out.push(start, end, TokenKind::Function);
                    continue;
                }
                if self.expect_type {
                    self.expect_type = false;
                    self.expect_fn = false;
                    out.push(start, end, TokenKind::Type);
                    continue;
                }
                let next = next_non_space(content, end).map(|(_, c)| c);
                let prev = prev_non_space(content, start).map(|(_, c)| c);
                if next == Some('(') {
                    out.push(start, end, TokenKind::Function);
                } else if prev == Some('.') {
                    out.push(start, end, TokenKind::Property);
                } else if is_upper_snake(word) {
                    out.push(start, end, TokenKind::Constant);
                } else if starts_uppercase(word) {
                    out.push(start, end, TokenKind::Type);
                } else {
                    out.push(start, end, TokenKind::Plain);
                }
                continue;
            }
            if ch.is_ascii_digit() {
                let end = scan_number(content, i);
                out.push(i, end, TokenKind::Number);
                i = end;
                continue;
            }
            if ch == '.' && byte_at(content, i + 1).is_some_and(|b| b.is_ascii_digit()) {
                let end = scan_number(content, i + 1);
                out.push(i, end, TokenKind::Number);
                i = end;
                continue;
            }
            let kind = if is_python_punctuation(ch) {
                TokenKind::Punctuation
            } else if is_python_operator(ch) {
                TokenKind::Operator
            } else {
                TokenKind::Plain
            };
            let next = advance_char(content, i);
            out.push(i, next, kind);
            i = next;
        }
    }
}

fn string_start(content: &str, i: usize) -> Option<(usize, char, bool, bool)> {
    let bytes = content.as_bytes();
    let len = bytes.len();
    if i >= len {
        return None;
    }
    if bytes[i] == b'\'' || bytes[i] == b'"' {
        let q = bytes[i];
        let quote = q as char;
        let triple = i + 2 < len && bytes[i + 1] == q && bytes[i + 2] == q;
        return Some((i, quote, triple, false));
    }
    let mut p = i;
    let mut count = 0;
    let mut raw = false;
    while p < len && count < 2 {
        let b = bytes[p].to_ascii_lowercase();
        if matches!(b, b'r' | b'u' | b'b' | b'f') {
            if b == b'r' {
                raw = true;
            }
            p += 1;
            count += 1;
        } else {
            break;
        }
    }
    if count == 0 || p >= len {
        return None;
    }
    let q = bytes[p];
    if q != b'\'' && q != b'"' {
        return None;
    }
    let quote = q as char;
    let triple = p + 2 < len && bytes[p + 1] == q && bytes[p + 2] == q;
    Some((p, quote, triple, raw))
}

fn scan_triple(content: &str, start: usize, quote: char) -> (usize, bool) {
    let bytes = content.as_bytes();
    let len = bytes.len();
    let q = quote as u8;
    let mut i = start.min(len);
    while i < len {
        let Some(ch) = char_at(content, i) else {
            break;
        };
        if ch == '\\' {
            if i + 1 >= len {
                return (len, false);
            }
            i += 1 + char_at(content, i + 1).map_or(1, char::len_utf8);
            continue;
        }
        if ch == quote && i + 2 < len && bytes[i + 1] == q && bytes[i + 2] == q {
            return (i + 3, true);
        }
        i += ch.len_utf8();
    }
    (len, false)
}

fn scan_quoted(content: &str, start: usize, quote: char) -> (usize, bool) {
    let len = content.len();
    let mut i = start.min(len);
    while i < len {
        let Some(ch) = char_at(content, i) else {
            break;
        };
        if ch == '\\' {
            if i + 1 >= len {
                return (len, false);
            }
            i += 1 + char_at(content, i + 1).map_or(1, char::len_utf8);
            continue;
        }
        if ch == quote {
            return (i + 1, true);
        }
        i += ch.len_utf8();
    }
    (len, false)
}

fn is_python_keyword(word: &str) -> bool {
    matches!(
        word,
        "and"
            | "as"
            | "assert"
            | "async"
            | "await"
            | "break"
            | "class"
            | "continue"
            | "def"
            | "del"
            | "elif"
            | "else"
            | "except"
            | "finally"
            | "for"
            | "from"
            | "global"
            | "if"
            | "import"
            | "in"
            | "is"
            | "lambda"
            | "nonlocal"
            | "not"
            | "or"
            | "pass"
            | "raise"
            | "return"
            | "try"
            | "while"
            | "with"
            | "yield"
            | "match"
            | "case"
            | "type"
    )
}

fn is_python_primitive(word: &str) -> bool {
    matches!(
        word,
        "int"
            | "float"
            | "complex"
            | "bool"
            | "str"
            | "bytes"
            | "bytearray"
            | "list"
            | "dict"
            | "set"
            | "frozenset"
            | "tuple"
            | "range"
            | "object"
            | "memoryview"
    )
}

fn is_python_punctuation(ch: char) -> bool {
    matches!(
        ch,
        '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | ':' | '.'
    )
}

fn is_python_operator(ch: char) -> bool {
    matches!(
        ch,
        '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^' | '~' | '<' | '>' | '=' | '@' | '\\'
    )
}
