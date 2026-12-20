use crate::TokenKind;
use crate::lex::{
    Emitter, LineLexer, State, advance_char, boxed, byte_at, char_at, count_work, is_ident_start,
    next_non_space, scan_ident, scan_number,
};

pub(crate) fn lexer() -> Box<dyn LineLexer> {
    boxed(JsonState)
}

#[derive(Clone)]
struct JsonState;

impl State for JsonState {
    fn lex(&mut self, content: &str, out: &mut Emitter<'_>) {
        let len = content.len();
        let mut i = 0;
        while i < len {
            count_work(1);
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
            if ch == '"' {
                let (end, _closed) = scan_json_string(content, i);
                let is_key = next_non_space(content, end).is_some_and(|(_, c)| c == ':');
                out.push(
                    i,
                    end,
                    if is_key {
                        TokenKind::Property
                    } else {
                        TokenKind::String
                    },
                );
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
                let end = scan_number(content, i);
                out.push(i, end, TokenKind::Number);
                i = end;
                continue;
            }
            if is_ident_start(ch) {
                let end = scan_ident(content, i);
                let word = &content[i..end];
                let kind = if matches!(word, "true" | "false" | "null") {
                    TokenKind::Constant
                } else {
                    TokenKind::Plain
                };
                out.push(i, end, kind);
                i = end;
                continue;
            }
            if matches!(ch, '{' | '}' | '[' | ']' | ':' | ',') {
                out.push(i, i + 1, TokenKind::Punctuation);
            } else if matches!(ch, '+' | '-' | '*' | '/' | '%' | '=' | '<' | '>' | '!') {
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

fn scan_json_string(content: &str, start: usize) -> (usize, bool) {
    let len = content.len();
    let mut i = start + 1;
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
        if ch == '"' {
            return (i + 1, true);
        }
        i += ch.len_utf8();
    }
    (len, false)
}
