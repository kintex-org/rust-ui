use crate::TokenKind;
use crate::lex::{
    Emitter, LineLexer, State, advance_char, boxed, byte_at, char_at, is_ident_start,
    is_upper_snake, next_non_space, prev_non_space, scan_number,
};

pub(crate) fn lexer() -> Box<dyn LineLexer> {
    boxed(BashState {
        mode: Mode::Normal,
        heredocs: Vec::new(),
        expect_fn: false,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    Single,
    Double,
}

#[derive(Clone)]
struct Heredoc {
    delimiter: String,
    strip_tabs: bool,
}

#[derive(Clone)]
struct BashState {
    mode: Mode,
    heredocs: Vec<Heredoc>,
    expect_fn: bool,
}

impl State for BashState {
    fn lex(&mut self, content: &str, out: &mut Emitter<'_>) {
        let len = content.len();
        if let Some(first) = self.heredocs.first() {
            let candidate = if first.strip_tabs {
                content.trim_start_matches('\t')
            } else {
                content
            };
            if candidate == first.delimiter {
                out.push(0, len, TokenKind::String);
                self.heredocs.remove(0);
            } else {
                out.push(0, len, TokenKind::String);
            }
            return;
        }

        match self.mode {
            Mode::Single => {
                let (end, closed) = scan_shell_quote_body(content, 0, '\'', false);
                out.push(0, end, TokenKind::String);
                if closed {
                    self.mode = Mode::Normal;
                    if end < len {
                        self.lex_normal(content, end, out);
                    }
                }
                return;
            }
            Mode::Double => {
                let (end, closed) = scan_shell_quote_body(content, 0, '"', true);
                out.push(0, end, TokenKind::String);
                if closed {
                    self.mode = Mode::Normal;
                    if end < len {
                        self.lex_normal(content, end, out);
                    }
                }
                return;
            }
            Mode::Normal => {}
        }
        self.lex_normal(content, 0, out);
    }
}

impl BashState {
    fn lex_normal(&mut self, content: &str, start: usize, out: &mut Emitter<'_>) {
        let len = content.len();
        let mut i = start;
        while i < len {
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
            if ch == '#' {
                let prev = prev_non_space(content, i).map(|(_, c)| c);
                let at_word_start = i == 0
                    || char_at(content, i - 1).is_some_and(|c| {
                        c.is_whitespace() || matches!(c, ';' | '|' | '&' | '(' | ')' | '<' | '>')
                    })
                    || prev.is_none();
                if at_word_start {
                    out.push(i, len, TokenKind::Comment);
                    break;
                }
            }
            if ch == '$' && byte_at(content, i + 1) == Some(b'\'') {
                let (end, _closed) = scan_shell_quote(content, i + 1, '\'', true);
                out.push(i, end, TokenKind::String);
                i = end;
                continue;
            }
            if ch == '"' || ch == '\'' {
                let (end, closed) = scan_shell_quote(content, i, ch, ch == '"');
                out.push(i, end, TokenKind::String);
                if !closed {
                    self.mode = if ch == '"' {
                        Mode::Double
                    } else {
                        Mode::Single
                    };
                }
                i = end;
                continue;
            }
            if ch == '`' {
                let mut j = i + 1;
                while j < len {
                    let Some(c) = char_at(content, j) else {
                        break;
                    };
                    if c == '`' {
                        j += 1;
                        break;
                    }
                    j += c.len_utf8();
                }
                out.push(i, j, TokenKind::String);
                i = j;
                continue;
            }
            if ch == '$' {
                let end = scan_shell_variable(content, i);
                out.push(i, end, TokenKind::Variable);
                i = end;
                continue;
            }
            if ch == '<' && byte_at(content, i + 1) == Some(b'<') {
                if byte_at(content, i + 2) == Some(b'<') {
                    out.push(i, i + 3, TokenKind::Operator);
                    i += 3;
                    continue;
                }
                let start_here = i;
                let mut j = i + 2;
                let strip_tabs = byte_at(content, j) == Some(b'-');
                if strip_tabs {
                    j += 1;
                }
                out.push(start_here, j, TokenKind::Operator);
                while let Some(c) = char_at(content, j) {
                    if c == ' ' || c == '\t' {
                        out.push(j, j + 1, TokenKind::Plain);
                        j += 1;
                    } else {
                        break;
                    }
                }
                let delim_start = j;
                let mut delimiter = String::new();
                if let Some(q) = char_at(content, j).filter(|c| *c == '\'' || *c == '"') {
                    let (end, _closed) = scan_shell_quote(content, j, q, q == '"');
                    let inner_start = j + 1;
                    let inner_end =
                        if end > inner_start && byte_at(content, end - 1) == Some(q as u8) {
                            end - 1
                        } else {
                            end
                        };
                    delimiter.push_str(&content[inner_start..inner_end.max(inner_start)]);
                    out.push(delim_start, end, TokenKind::String);
                    j = end;
                } else {
                    while let Some(c) = char_at(content, j) {
                        if c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/') {
                            delimiter.push(c);
                            j += c.len_utf8();
                        } else {
                            break;
                        }
                    }
                    if j > delim_start {
                        out.push(delim_start, j, TokenKind::String);
                    }
                }
                if !delimiter.is_empty() {
                    self.heredocs.push(Heredoc {
                        delimiter,
                        strip_tabs,
                    });
                }
                i = j;
                continue;
            }
            if ch == '\\' {
                if i + 1 < len {
                    let next = i + 1 + char_at(content, i + 1).map_or(1, char::len_utf8);
                    out.push(i, next.min(len), TokenKind::Plain);
                    i = next.min(len);
                } else {
                    out.push(i, i + 1, TokenKind::Plain);
                    i += 1;
                }
                continue;
            }
            if ch.is_ascii_digit() {
                let end = scan_number(content, i);
                out.push(i, end, TokenKind::Number);
                i = end;
                continue;
            }
            if is_ident_start(ch) {
                let start = i;
                let mut j = i;
                while let Some(c) = char_at(content, j) {
                    if c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/') {
                        j += c.len_utf8();
                    } else {
                        break;
                    }
                }
                let word = &content[start..j];
                i = j;
                if self.expect_fn {
                    self.expect_fn = false;
                    out.push(start, j, TokenKind::Function);
                    continue;
                }
                if matches!(word, "true" | "false") {
                    out.push(start, j, TokenKind::Constant);
                    continue;
                }
                if is_shell_keyword(word) {
                    out.push(start, j, TokenKind::Keyword);
                    if word == "function" {
                        self.expect_fn = true;
                    }
                    continue;
                }
                let next = next_non_space(content, j).map(|(_, c)| c);
                if next == Some('(') {
                    out.push(start, j, TokenKind::Function);
                } else if byte_at(content, j) == Some(b'=') || is_upper_snake(word) {
                    out.push(start, j, TokenKind::Variable);
                } else {
                    out.push(start, j, TokenKind::Plain);
                }
                continue;
            }

            let next = advance_char(content, i);
            if matches!(ch, '(' | ')' | '{' | '}' | '[' | ']' | ';') {
                out.push(i, next, TokenKind::Punctuation);
            } else if matches!(ch, '|' | '&' | '<' | '>' | '=' | '!' | '+') {
                out.push(i, next, TokenKind::Operator);
            } else {
                out.push(i, next, TokenKind::Plain);
            }
            i = next;
        }
    }
}

fn scan_shell_quote(content: &str, start: usize, quote: char, escapes: bool) -> (usize, bool) {
    scan_shell_quote_body(content, start + quote.len_utf8(), quote, escapes)
}

fn scan_shell_quote_body(content: &str, start: usize, quote: char, escapes: bool) -> (usize, bool) {
    let len = content.len();
    let mut i = start.min(len);
    while i < len {
        let Some(ch) = char_at(content, i) else {
            break;
        };
        if escapes && ch == '\\' {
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

fn scan_shell_variable(content: &str, start: usize) -> usize {
    let len = content.len();
    let bytes = content.as_bytes();
    let mut i = start + 1;
    if i >= len {
        return len;
    }
    if bytes[i] == b'{' {
        let mut depth = 1u32;
        i += 1;
        while i < len {
            let Some(ch) = char_at(content, i) else {
                break;
            };
            if ch == '{' {
                depth = depth.saturating_add(1);
                i += 1;
            } else if ch == '}' {
                depth -= 1;
                i += 1;
                if depth == 0 {
                    return i;
                }
            } else {
                i += ch.len_utf8();
            }
        }
        return i;
    }
    if is_ident_start(char_at(content, i).unwrap_or('_')) {
        while let Some(ch) = char_at(content, i) {
            if ch.is_alphanumeric() || ch == '_' {
                i += ch.len_utf8();
            } else {
                break;
            }
        }
        return i;
    }
    if let Some(ch) = char_at(content, i)
        && matches!(ch, '?' | '!' | '#' | '@' | '*' | '$' | '-' | '0'..='9')
    {
        return i + ch.len_utf8();
    }
    start + 1
}

fn is_shell_keyword(word: &str) -> bool {
    matches!(
        word,
        "if" | "then"
            | "else"
            | "elif"
            | "fi"
            | "for"
            | "in"
            | "do"
            | "done"
            | "while"
            | "until"
            | "case"
            | "esac"
            | "function"
            | "select"
            | "time"
            | "coproc"
            | "return"
            | "exit"
            | "break"
            | "continue"
            | "local"
            | "export"
            | "readonly"
            | "declare"
            | "typeset"
            | "unset"
            | "shift"
            | "source"
            | "alias"
            | "unalias"
            | "set"
            | "trap"
            | "eval"
            | "exec"
            | "command"
            | "builtin"
    )
}
