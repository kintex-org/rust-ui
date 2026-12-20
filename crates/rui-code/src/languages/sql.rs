use crate::TokenKind;
use crate::lex::{
    Emitter, LineLexer, State, advance_char, boxed, byte_at, char_at, count_work, is_ident_start,
    next_non_space, prev_non_space, scan_ident, scan_number,
};

pub(crate) fn lexer() -> Box<dyn LineLexer> {
    boxed(SqlState { mode: Mode::Normal })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    BlockComment(u32),
    Single,
    Double,
}

#[derive(Clone)]
struct SqlState {
    mode: Mode,
}

impl State for SqlState {
    fn lex(&mut self, content: &str, out: &mut Emitter<'_>) {
        let len = content.len();
        let mut i = 0;
        while i < len {
            count_work(1);
            match self.mode {
                Mode::BlockComment(mut depth) => {
                    let start = i;
                    let end = scan_sql_block(content, i, &mut depth);
                    out.push(start, end, TokenKind::Comment);
                    self.mode = if depth == 0 {
                        Mode::Normal
                    } else {
                        Mode::BlockComment(depth)
                    };
                    i = end;
                    continue;
                }
                Mode::Single => {
                    let (end, closed) = scan_sql_quote(content, 0, '\'');
                    out.push(0, end, TokenKind::String);
                    if closed {
                        self.mode = Mode::Normal;
                        i = end;
                        continue;
                    }
                    return;
                }
                Mode::Double => {
                    let (end, closed) = scan_sql_quote(content, 0, '"');
                    out.push(0, end, TokenKind::Property);
                    if closed {
                        self.mode = Mode::Normal;
                        i = end;
                        continue;
                    }
                    return;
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
            if content[i..].starts_with("--") {
                out.push(i, len, TokenKind::Comment);
                break;
            }
            if content[i..].starts_with("/*") {
                let start = i;
                let mut depth = 1u32;
                let end = scan_sql_block(content, i + 2, &mut depth);
                out.push(start, end, TokenKind::Comment);
                self.mode = if depth == 0 {
                    Mode::Normal
                } else {
                    Mode::BlockComment(depth)
                };
                i = end;
                continue;
            }
            if ch == '\'' {
                let (end, closed) = scan_sql_quote(content, i + 1, '\'');
                out.push(i, end, TokenKind::String);
                if !closed {
                    self.mode = Mode::Single;
                }
                i = end;
                continue;
            }
            if ch == '"' {
                let (end, closed) = scan_sql_quote(content, i + 1, '"');
                out.push(i, end, TokenKind::Property);
                if !closed {
                    self.mode = Mode::Double;
                }
                i = end;
                continue;
            }
            if ch == '`' {
                let start = i;
                let mut j = i + 1;
                while j < len {
                    count_work(1);
                    let Some(c) = char_at(content, j) else {
                        break;
                    };
                    if c == '`' {
                        j += 1;
                        break;
                    }
                    j += c.len_utf8();
                }
                out.push(start, j, TokenKind::Property);
                i = j;
                continue;
            }
            if ch.is_ascii_digit()
                || (ch == '.' && byte_at(content, i + 1).is_some_and(|b| b.is_ascii_digit()))
            {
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
                let lower = word.to_ascii_lowercase();
                i = end;
                let kind = if matches!(lower.as_str(), "null" | "true" | "false") {
                    TokenKind::Constant
                } else if is_sql_type(&lower) {
                    TokenKind::Type
                } else if is_sql_keyword(&lower) {
                    TokenKind::Keyword
                } else {
                    let next = next_non_space(content, end).map(|(_, c)| c);
                    let prev = prev_non_space(content, start).map(|(_, c)| c);
                    if next == Some('(') {
                        TokenKind::Function
                    } else if prev == Some('.') {
                        TokenKind::Property
                    } else {
                        TokenKind::Plain
                    }
                };
                out.push(start, end, kind);
                continue;
            }
            let kind = if matches!(ch, '(' | ')' | '[' | ']' | ',' | ';' | '.' | ':') {
                TokenKind::Punctuation
            } else if matches!(
                ch,
                '+' | '-' | '*' | '/' | '%' | '=' | '<' | '>' | '!' | '|' | '&' | '^' | '~'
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

fn scan_sql_block(content: &str, mut i: usize, depth: &mut u32) -> usize {
    let bytes = content.as_bytes();
    let len = bytes.len();
    while i < len && *depth > 0 {
        count_work(1);
        if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            *depth = depth.saturating_add(1);
            i += 2;
        } else if bytes[i] == b'*' && i + 1 < len && bytes[i + 1] == b'/' {
            *depth = depth.saturating_sub(1);
            i += 2;
        } else {
            i = advance_char(content, i);
        }
    }
    i
}

fn scan_sql_quote(content: &str, start: usize, quote: char) -> (usize, bool) {
    let len = content.len();
    let mut i = start.min(len);
    let q = quote as u8;
    while i < len {
        count_work(1);
        let Some(ch) = char_at(content, i) else {
            break;
        };
        if ch == quote {
            if byte_at(content, i + 1) == Some(q) {
                i += 2;
                continue;
            }
            return (i + 1, true);
        }
        i += ch.len_utf8();
    }
    (len, false)
}

fn is_sql_type(word: &str) -> bool {
    matches!(
        word,
        "int"
            | "integer"
            | "bigint"
            | "smallint"
            | "tinyint"
            | "varchar"
            | "nvarchar"
            | "char"
            | "nchar"
            | "text"
            | "boolean"
            | "bool"
            | "date"
            | "time"
            | "datetime"
            | "timestamp"
            | "decimal"
            | "numeric"
            | "real"
            | "double"
            | "float"
            | "serial"
            | "bigserial"
            | "json"
            | "jsonb"
            | "uuid"
            | "blob"
            | "bytea"
    )
}

fn is_sql_keyword(word: &str) -> bool {
    matches!(
        word,
        "select"
            | "from"
            | "where"
            | "join"
            | "inner"
            | "left"
            | "right"
            | "full"
            | "outer"
            | "cross"
            | "on"
            | "as"
            | "and"
            | "or"
            | "not"
            | "in"
            | "like"
            | "ilike"
            | "between"
            | "order"
            | "by"
            | "group"
            | "having"
            | "limit"
            | "offset"
            | "insert"
            | "into"
            | "values"
            | "update"
            | "set"
            | "delete"
            | "create"
            | "table"
            | "alter"
            | "drop"
            | "index"
            | "view"
            | "primary"
            | "key"
            | "foreign"
            | "references"
            | "unique"
            | "default"
            | "constraint"
            | "distinct"
            | "union"
            | "all"
            | "any"
            | "some"
            | "exists"
            | "case"
            | "when"
            | "then"
            | "else"
            | "end"
            | "asc"
            | "desc"
            | "with"
            | "returning"
            | "begin"
            | "commit"
            | "rollback"
            | "transaction"
            | "grant"
            | "revoke"
            | "if"
            | "over"
            | "partition"
            | "window"
            | "using"
            | "natural"
            | "lateral"
            | "recursive"
            | "materialized"
            | "temporary"
            | "check"
            | "cascade"
            | "restrict"
            | "replace"
            | "truncate"
            | "explain"
            | "analyze"
    )
}
