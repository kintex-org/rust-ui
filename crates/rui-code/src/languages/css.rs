use crate::TokenKind;
use crate::lex::{
    Emitter, LineLexer, State, advance_char, boxed, byte_at, char_at, is_ident_start,
    next_non_space, prev_non_space, scan_number, starts_with,
};

pub(crate) fn lexer() -> Box<dyn LineLexer> {
    boxed(CssState {
        brace_depth: 0,
        block_comment: false,
        expect_prop: false,
    })
}

#[derive(Clone)]
struct CssState {
    brace_depth: u32,
    block_comment: bool,
    expect_prop: bool,
}

impl State for CssState {
    fn lex(&mut self, content: &str, out: &mut Emitter<'_>) {
        let len = content.len();
        let mut i = 0;
        while i < len {
            if self.block_comment {
                let start = i;
                if let Some(pos) = content[i..].find("*/") {
                    let end = i + pos + 2;
                    out.push(start, end, TokenKind::Comment);
                    self.block_comment = false;
                    i = end;
                    continue;
                }
                out.push(start, len, TokenKind::Comment);
                break;
            }

            let Some(ch) = char_at(content, i) else {
                break;
            };
            if ch.is_whitespace() {
                let mut j = i;
                while let Some(c) = char_at(content, j) {
                    if !c.is_whitespace() {
                        break;
                    }
                    j += c.len_utf8();
                }
                out.push(i, j, TokenKind::Plain);
                i = j;
                continue;
            }
            if starts_with(content, i, "/*") {
                let start = i;
                if let Some(pos) = content[i + 2..].find("*/") {
                    let end = i + 2 + pos + 2;
                    out.push(start, end, TokenKind::Comment);
                    i = end;
                } else {
                    out.push(start, len, TokenKind::Comment);
                    self.block_comment = true;
                    break;
                }
                continue;
            }
            if ch == '"' || ch == '\'' {
                let (end, _closed) = scan_css_string(content, i, ch);
                out.push(i, end, TokenKind::String);
                i = end;
                continue;
            }
            if ch == '@' {
                let mut j = i + 1;
                while let Some(c) = char_at(content, j) {
                    if c.is_alphanumeric() || matches!(c, '_' | '-') {
                        j += c.len_utf8();
                    } else {
                        break;
                    }
                }
                out.push(i, j, TokenKind::Keyword);
                i = j;
                continue;
            }
            if ch == '#' {
                if self.brace_depth > 0 {
                    let mut j = i + 1;
                    while let Some(c) = char_at(content, j) {
                        if c.is_alphanumeric() || matches!(c, '_' | '-') {
                            j += c.len_utf8();
                        } else {
                            break;
                        }
                    }
                    if j > i + 1 {
                        out.push(i, j, TokenKind::Constant);
                        i = j;
                        continue;
                    }
                }
                out.push(i, i + 1, TokenKind::Punctuation);
                i += 1;
                continue;
            }
            if ch == '!' {
                let mut j = i + 1;
                while let Some(c) = char_at(content, j) {
                    if c.is_alphabetic() {
                        j += c.len_utf8();
                    } else {
                        break;
                    }
                }
                let word = &content[i + 1..j];
                if word.eq_ignore_ascii_case("important") {
                    out.push(i, j, TokenKind::Keyword);
                    i = j;
                } else {
                    out.push(i, i + 1, TokenKind::Operator);
                    i += 1;
                }
                continue;
            }
            if ch == '-' && byte_at(content, i + 1).is_some_and(|b| b.is_ascii_digit()) {
                let end = scan_number(content, i + 1);
                out.push(i, end, TokenKind::Number);
                i = end;
                continue;
            }
            if ch.is_ascii_digit()
                || (ch == '.' && byte_at(content, i + 1).is_some_and(|b| b.is_ascii_digit()))
            {
                let start = if ch == '.' { i + 1 } else { i };
                let mut end = scan_number(content, start);
                if byte_at(content, end) == Some(b'%') {
                    end += 1;
                }
                out.push(i, end, TokenKind::Number);
                i = end;
                continue;
            }
            if is_ident_start(ch) || (ch == '-' && byte_at(content, i + 1).is_some()) {
                let start = i;
                let mut j = i;
                while let Some(c) = char_at(content, j) {
                    if c.is_alphanumeric() || matches!(c, '_' | '-') {
                        j += c.len_utf8();
                    } else {
                        break;
                    }
                }
                if j == start {
                    j = advance_char(content, start);
                }
                let word = &content[start..j];
                let next = next_non_space(content, j).map(|(_, c)| c);
                let prev = prev_non_space(content, start).map(|(_, c)| c);
                let kind = if self.brace_depth == 0 {
                    if prev == Some(':') {
                        TokenKind::Keyword
                    } else {
                        TokenKind::Tag
                    }
                } else if (self.expect_prop && next == Some(':'))
                    || (word.starts_with("--") && next == Some(':'))
                {
                    self.expect_prop = false;
                    TokenKind::Property
                } else if next == Some('(') {
                    TokenKind::Function
                } else if word.starts_with("--") {
                    TokenKind::Variable
                } else if matches!(
                    word.to_ascii_lowercase().as_str(),
                    "inherit"
                        | "initial"
                        | "unset"
                        | "revert"
                        | "none"
                        | "auto"
                        | "transparent"
                        | "currentcolor"
                ) {
                    TokenKind::Constant
                } else {
                    TokenKind::Plain
                };
                out.push(start, j, kind);
                i = j;
                continue;
            }

            match ch {
                '{' => {
                    out.push(i, i + 1, TokenKind::Punctuation);
                    self.brace_depth = self.brace_depth.saturating_add(1);
                    self.expect_prop = true;
                    i += 1;
                }
                '}' => {
                    out.push(i, i + 1, TokenKind::Punctuation);
                    self.brace_depth = self.brace_depth.saturating_sub(1);
                    self.expect_prop = false;
                    i += 1;
                }
                ';' => {
                    out.push(i, i + 1, TokenKind::Punctuation);
                    if self.brace_depth > 0 {
                        self.expect_prop = true;
                    }
                    i += 1;
                }
                ':' => {
                    out.push(i, i + 1, TokenKind::Punctuation);
                    if self.brace_depth > 0 {
                        self.expect_prop = false;
                    }
                    i += 1;
                }
                '(' | ')' | '[' | ']' | ',' => {
                    out.push(i, i + 1, TokenKind::Punctuation);
                    i += 1;
                }
                '>' | '+' | '~' | '*' | '=' | '|' | '^' | '$' | '/' => {
                    out.push(i, i + 1, TokenKind::Operator);
                    i += 1;
                }
                _ => {
                    let next = advance_char(content, i);
                    out.push(i, next, TokenKind::Plain);
                    i = next;
                }
            }
        }
    }
}

fn scan_css_string(content: &str, start: usize, quote: char) -> (usize, bool) {
    let len = content.len();
    let mut i = start + quote.len_utf8();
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
