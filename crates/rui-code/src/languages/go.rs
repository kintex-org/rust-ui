use crate::TokenKind;
use crate::lex::{
    Emitter, LineLexer, State, advance_char, boxed, byte_at, char_at, count_work, is_ident_start,
    is_upper_snake, next_non_space, prev_non_space, scan_ident, scan_number, starts_uppercase,
};

pub(crate) fn lexer() -> Box<dyn LineLexer> {
    boxed(GoState {
        mode: Mode::Normal,
        expect_fn: false,
        expect_type: false,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    BlockComment,
    RawString,
}

#[derive(Clone)]
struct GoState {
    mode: Mode,
    expect_fn: bool,
    expect_type: bool,
}

impl GoState {
    fn clear_expect(&mut self) {
        self.expect_fn = false;
        self.expect_type = false;
    }
}

impl State for GoState {
    fn lex(&mut self, content: &str, out: &mut Emitter<'_>) {
        let len = content.len();
        let mut i = 0;
        while i < len {
            count_work(1);
            match self.mode {
                Mode::BlockComment => {
                    let start = i;
                    if let Some(pos) = content[i..].find("*/") {
                        let end = i + pos + 2;
                        out.push(start, end, TokenKind::Comment);
                        self.mode = Mode::Normal;
                        i = end;
                    } else {
                        out.push(start, len, TokenKind::Comment);
                        break;
                    }
                    continue;
                }
                Mode::RawString => {
                    let start = i;
                    self.clear_expect();
                    if let Some(pos) = content[i..].find('`') {
                        let end = i + pos + 1;
                        out.push(start, end, TokenKind::String);
                        self.mode = Mode::Normal;
                        i = end;
                    } else {
                        out.push(start, len, TokenKind::String);
                        break;
                    }
                    continue;
                }
                Mode::Normal => {}
            }

            let Some(ch) = char_at(content, i) else {
                break;
            };
            if ch.is_whitespace() {
                let mut j = i;
                while let Some(c) = char_at(content, j) {
                    count_work(1);
                    if !c.is_whitespace() {
                        break;
                    }
                    j += c.len_utf8();
                }
                out.push(i, j, TokenKind::Plain);
                i = j;
                continue;
            }
            if content[i..].starts_with("//") {
                out.push(i, len, TokenKind::Comment);
                break;
            }
            if content[i..].starts_with("/*") {
                let start = i;
                if let Some(pos) = content[i + 2..].find("*/") {
                    let end = i + 2 + pos + 2;
                    out.push(start, end, TokenKind::Comment);
                    i = end;
                } else {
                    out.push(start, len, TokenKind::Comment);
                    self.mode = Mode::BlockComment;
                    break;
                }
                continue;
            }
            if ch == '`' {
                self.clear_expect();
                let start = i;
                if let Some(pos) = content[i + 1..].find('`') {
                    let end = i + 1 + pos + 1;
                    out.push(start, end, TokenKind::String);
                    i = end;
                } else {
                    out.push(start, len, TokenKind::String);
                    self.mode = Mode::RawString;
                    break;
                }
                continue;
            }
            if ch == '"' || ch == '\'' {
                self.clear_expect();
                let (end, _closed) = scan_go_quote(content, i, ch);
                out.push(i, end, TokenKind::String);
                i = end;
                continue;
            }
            if ch.is_ascii_digit()
                || (ch == '.' && byte_at(content, i + 1).is_some_and(|b| b.is_ascii_digit()))
            {
                self.clear_expect();
                let start = if ch == '.' { i + 1 } else { i };
                let end = scan_number(content, start);
                out.push(i, end, TokenKind::Number);
                i = end;
                continue;
            }
            if is_ident_start(ch) {
                let start = i;
                let end = scan_ident(content, i);
                let word = &content[start..end];
                i = end;
                if matches!(word, "true" | "false" | "iota" | "nil") {
                    out.push(start, end, TokenKind::Constant);
                    self.clear_expect();
                    continue;
                }
                if is_go_type(word) {
                    out.push(start, end, TokenKind::Type);
                    self.clear_expect();
                    continue;
                }
                if is_go_keyword(word) {
                    out.push(start, end, TokenKind::Keyword);
                    self.clear_expect();
                    if word == "func" {
                        let next = next_non_space(content, end).map(|(_, c)| c);
                        self.expect_fn = next != Some('(');
                    } else if word == "type" {
                        self.expect_type = true;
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
            if !(ch == '(' && self.expect_type) {
                self.clear_expect();
            }
            let kind = if matches!(
                ch,
                '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | '.' | ':'
            ) {
                TokenKind::Punctuation
            } else if matches!(
                ch,
                '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^' | '!' | '=' | '<' | '>' | '~'
            ) {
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

fn scan_go_quote(content: &str, start: usize, quote: char) -> (usize, bool) {
    let len = content.len();
    let mut i = start + quote.len_utf8();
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

fn is_go_keyword(word: &str) -> bool {
    matches!(
        word,
        "break"
            | "default"
            | "func"
            | "interface"
            | "select"
            | "case"
            | "defer"
            | "go"
            | "map"
            | "struct"
            | "chan"
            | "else"
            | "goto"
            | "package"
            | "switch"
            | "const"
            | "fallthrough"
            | "if"
            | "range"
            | "type"
            | "continue"
            | "for"
            | "import"
            | "return"
            | "var"
    )
}

fn is_go_type(word: &str) -> bool {
    matches!(
        word,
        "bool"
            | "byte"
            | "complex64"
            | "complex128"
            | "error"
            | "float32"
            | "float64"
            | "int"
            | "int8"
            | "int16"
            | "int32"
            | "int64"
            | "rune"
            | "string"
            | "uint"
            | "uint8"
            | "uint16"
            | "uint32"
            | "uint64"
            | "uintptr"
            | "any"
            | "comparable"
    )
}
