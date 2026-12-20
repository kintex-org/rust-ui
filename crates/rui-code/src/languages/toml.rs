use crate::TokenKind;
use crate::lex::{
    Emitter, LineLexer, State, advance_char, boxed, byte_at, char_at, count_work, is_ident_start,
    next_non_space, scan_number,
};

pub(crate) fn lexer() -> Box<dyn LineLexer> {
    boxed(TomlState { mode: Mode::Normal })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    TripleBasic,
    TripleLiteral,
}

#[derive(Clone)]
struct TomlState {
    mode: Mode,
}

impl State for TomlState {
    fn lex(&mut self, content: &str, out: &mut Emitter<'_>) {
        let len = content.len();
        let mut i = 0;
        let mut seen_equal = false;
        let mut in_header = false;
        let mut leading = true;
        while i < len {
            count_work(1);
            match self.mode {
                Mode::TripleBasic => {
                    let (end, closed) = scan_triple(content, i, '"', true);
                    out.push(i, end, TokenKind::String);
                    if closed {
                        self.mode = Mode::Normal;
                    }
                    i = end;
                    continue;
                }
                Mode::TripleLiteral => {
                    let (end, closed) = scan_triple(content, i, '\'', false);
                    out.push(i, end, TokenKind::String);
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
            if leading && ch == '[' {
                in_header = true;
            }
            leading = false;

            if ch == '"' || ch == '\'' {
                let start = i;
                let quote = ch;
                let basic = ch == '"';
                if i + 2 < len
                    && byte_at(content, i + 1) == Some(quote as u8)
                    && byte_at(content, i + 2) == Some(quote as u8)
                {
                    let (end, closed) = scan_triple(content, i + 3, quote, basic);
                    out.push(start, end, TokenKind::String);
                    self.mode = if closed {
                        Mode::Normal
                    } else if basic {
                        Mode::TripleBasic
                    } else {
                        Mode::TripleLiteral
                    };
                    i = end;
                    continue;
                }
                let end = scan_single(content, i + 1, quote, basic);
                let is_key = !seen_equal
                    && next_non_space(content, end).is_some_and(|(_, c)| c == '=' || c == '.');
                let kind = if is_key {
                    TokenKind::Property
                } else {
                    TokenKind::String
                };
                out.push(start, end, kind);
                i = end;
                continue;
            }

            if ch == '-' && byte_at(content, i + 1).is_some_and(|b| b.is_ascii_digit()) {
                let end = scan_number(content, i + 1);
                out.push(i, end, TokenKind::Number);
                i = end;
                continue;
            }
            if ch.is_ascii_digit() {
                if let Some(end) = scan_toml_date(content, i) {
                    out.push(i, end, TokenKind::Constant);
                    i = end;
                } else {
                    let end = scan_number(content, i);
                    out.push(i, end, TokenKind::Number);
                    i = end;
                }
                continue;
            }

            if is_ident_start(ch) || ch == '-' {
                let start = i;
                let mut j = i;
                while let Some(c) = char_at(content, j) {
                    count_work(1);
                    if c.is_alphanumeric() || c == '_' || c == '-' {
                        j += c.len_utf8();
                    } else {
                        break;
                    }
                }
                let word = &content[start..j];
                let next = next_non_space(content, j).map(|(_, c)| c);
                let is_key = !seen_equal && (in_header || next == Some('=') || next == Some('.'));
                let kind = if is_key {
                    TokenKind::Property
                } else if matches!(word, "true" | "false" | "inf" | "nan") {
                    TokenKind::Constant
                } else {
                    TokenKind::Plain
                };
                out.push(start, j, kind);
                i = j;
                continue;
            }

            if ch == '=' {
                seen_equal = true;
                out.push(i, i + 1, TokenKind::Operator);
            } else if matches!(ch, '[' | ']' | '{' | '}' | ',' | '.' | ':') {
                out.push(i, i + 1, TokenKind::Punctuation);
            } else if matches!(ch, '+' | '-' | '*' | '/') {
                out.push(i, i + 1, TokenKind::Operator);
            } else {
                let next = advance_char(content, i);
                out.push(i, next, TokenKind::Plain);
                i = next;
                continue;
            }
            i += 1;
        }
    }
}

fn scan_single(content: &str, start: usize, quote: char, basic: bool) -> usize {
    let len = content.len();
    let mut i = start.min(len);
    while i < len {
        count_work(1);
        let Some(ch) = char_at(content, i) else {
            break;
        };
        if basic && ch == '\\' {
            if i + 1 >= len {
                return len;
            }
            i += 1 + char_at(content, i + 1).map_or(1, char::len_utf8);
            continue;
        }
        if ch == quote {
            return i + ch.len_utf8();
        }
        i += ch.len_utf8();
    }
    len
}

fn scan_triple(content: &str, start: usize, quote: char, basic: bool) -> (usize, bool) {
    let bytes = content.as_bytes();
    let len = bytes.len();
    let q = quote as u8;
    let mut i = start.min(len);
    while i < len {
        count_work(1);
        let Some(ch) = char_at(content, i) else {
            break;
        };
        if basic && ch == '\\' {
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

fn scan_toml_date(content: &str, start: usize) -> Option<usize> {
    let bytes = content.as_bytes();
    let len = bytes.len();
    let mut i = start;
    while i < len && bytes[i].is_ascii_digit() {
        count_work(1);
        i += 1;
    }
    let digits = i - start;
    if digits == 0 || i >= len {
        return None;
    }
    if bytes[i] != b'-' && bytes[i] != b':' {
        return None;
    }
    let mut j = i;
    while j < len {
        count_work(1);
        let b = bytes[j];
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b':' | b'.' | b'+') {
            j += 1;
        } else {
            break;
        }
    }
    Some(j)
}
