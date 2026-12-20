use crate::TokenKind;
use crate::lex::{
    Emitter, LineLexer, State, advance_char, boxed, byte_at, char_at, count_work, is_ident_start,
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

impl PythonState {
    fn clear_expect(&mut self) {
        self.expect_fn = false;
        self.expect_type = false;
    }
}

impl State for PythonState {
    fn lex(&mut self, content: &str, out: &mut Emitter<'_>) {
        let len = content.len();
        let mut i = 0;
        while i < len {
            count_work(1);
            match self.mode {
                Mode::Triple(quote) => {
                    let start = i;
                    let (end, closed) = scan_triple(content, start, quote);
                    out.push(start, end, TokenKind::String);
                    self.clear_expect();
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
                    count_work(1);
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
                self.clear_expect();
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
                self.clear_expect();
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
                let next = next_non_space(content, end).map(|(_, c)| c);
                let prev = prev_non_space(content, start).map(|(_, c)| c);
                if prev == Some('.') {
                    self.clear_expect();
                    let kind = if next == Some('(') {
                        TokenKind::Function
                    } else {
                        TokenKind::Property
                    };
                    out.push(start, end, kind);
                    continue;
                }
                if self.expect_fn {
                    self.clear_expect();
                    out.push(start, end, TokenKind::Function);
                    continue;
                }
                if self.expect_type {
                    self.clear_expect();
                    out.push(start, end, TokenKind::Type);
                    continue;
                }
                if matches!(word, "True" | "False" | "None") {
                    self.clear_expect();
                    out.push(start, end, TokenKind::Constant);
                    continue;
                }
                if is_python_soft_keyword(word, content, start, end) {
                    self.clear_expect();
                    out.push(start, end, TokenKind::Keyword);
                    if word == "type" {
                        self.expect_type = true;
                    }
                    continue;
                }
                if is_python_primitive(word) {
                    self.clear_expect();
                    out.push(start, end, TokenKind::Type);
                    continue;
                }
                if is_python_keyword(word) {
                    self.clear_expect();
                    out.push(start, end, TokenKind::Keyword);
                    if word == "def" {
                        self.expect_fn = true;
                    } else if word == "class" {
                        self.expect_type = true;
                    }
                    continue;
                }
                self.clear_expect();
                if next == Some('(') {
                    out.push(start, end, TokenKind::Function);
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
                self.clear_expect();
                let end = scan_number(content, i);
                out.push(i, end, TokenKind::Number);
                i = end;
                continue;
            }
            if ch == '.' && byte_at(content, i + 1).is_some_and(|b| b.is_ascii_digit()) {
                self.clear_expect();
                let end = scan_number(content, i + 1);
                out.push(i, end, TokenKind::Number);
                i = end;
                continue;
            }
            self.clear_expect();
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
        count_work(1);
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
        count_work(1);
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
        count_work(1);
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

fn is_python_soft_keyword(word: &str, content: &str, start: usize, end: usize) -> bool {
    if !content[..start].chars().all(|c| c == ' ' || c == '\t') {
        return false;
    }
    match word {
        "match" | "case" => {
            let rest = content[end..].trim_start();
            !rest.is_empty()
                && !rest.starts_with('=')
                && !rest.starts_with('(')
                && content.trim_end().ends_with(':')
        }
        "type" => {
            let rest = content[end..].trim_start();
            rest.chars().next().is_some_and(is_ident_start)
                && rest.contains('=')
                && !rest.starts_with('(')
        }
        _ => false,
    }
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
