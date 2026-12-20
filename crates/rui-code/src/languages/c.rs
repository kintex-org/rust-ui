use crate::TokenKind;
use crate::lex::{
    Emitter, LineLexer, State, advance_char, boxed, byte_at, char_at, count_work, is_ident_start,
    is_upper_snake, next_non_space, prev_non_space, scan_ident, scan_number, starts_uppercase,
};

pub(crate) fn lexer(cpp: bool) -> Box<dyn LineLexer> {
    boxed(CState {
        cpp,
        mode: Mode::Normal,
        expect_type: false,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    BlockComment,
    StringContinuation,
}

#[derive(Clone)]
struct CState {
    cpp: bool,
    mode: Mode,
    expect_type: bool,
}

impl CState {
    fn clear_expect(&mut self) {
        self.expect_type = false;
    }
}

impl State for CState {
    fn lex(&mut self, content: &str, out: &mut Emitter<'_>) {
        let len = content.len();
        let mut i = 0;
        let mut at_line_start = true;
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
                Mode::StringContinuation => {
                    let (end, _closed, continued) = scan_c_quote(content, 0, '"');
                    self.clear_expect();
                    out.push(0, end, TokenKind::String);
                    self.mode = if continued {
                        Mode::StringContinuation
                    } else {
                        Mode::Normal
                    };
                    i = end;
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

            if at_line_start && ch == '#' {
                self.clear_expect();
                let start = i;
                let mut j = i + 1;
                while let Some(c) = char_at(content, j) {
                    count_work(1);
                    if c == ' ' || c == '\t' {
                        j += 1;
                    } else {
                        break;
                    }
                }
                let name_start = j;
                while let Some(c) = char_at(content, j) {
                    count_work(1);
                    if c.is_alphanumeric() || c == '_' {
                        j += c.len_utf8();
                    } else {
                        break;
                    }
                }
                let directive = &content[name_start..j];
                out.push(start, j, TokenKind::Attribute);
                if directive == "include" || directive == "import" {
                    let (header_pos, next_ch) = match next_non_space(content, j) {
                        Some(v) => v,
                        None => (len, ' '),
                    };
                    if next_ch == '<' {
                        out.push(j, header_pos, TokenKind::Plain);
                        let mut k = header_pos + 1;
                        while k < len {
                            count_work(1);
                            if byte_at(content, k) == Some(b'>') {
                                k += 1;
                                break;
                            }
                            k = advance_char(content, k);
                        }
                        out.push(header_pos, k, TokenKind::String);
                        i = k;
                        at_line_start = false;
                        continue;
                    }
                }
                i = j;
                at_line_start = false;
                continue;
            }
            at_line_start = false;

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

            if let Some((quote_pos, quote)) = c_string_start(content, i) {
                self.clear_expect();
                let start = i;
                let (end, _closed, continued) = scan_c_quote(content, quote_pos + 1, quote);
                out.push(start, end, TokenKind::String);
                if quote == '"' && continued {
                    self.mode = Mode::StringContinuation;
                }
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
                if matches!(word, "true" | "false" | "nullptr" | "NULL") {
                    out.push(start, end, TokenKind::Constant);
                    self.clear_expect();
                    continue;
                }
                if is_c_keyword(word, self.cpp) {
                    out.push(start, end, TokenKind::Keyword);
                    self.clear_expect();
                    if matches!(word, "struct" | "class" | "union" | "enum") {
                        self.expect_type = true;
                    }
                    continue;
                }
                if self.expect_type {
                    self.expect_type = false;
                    out.push(start, end, TokenKind::Type);
                    continue;
                }
                if is_c_type(word) {
                    out.push(start, end, TokenKind::Type);
                    continue;
                }
                let next = next_non_space(content, end).map(|(_, c)| c);
                let prev = prev_non_space(content, start);
                let after_dot = prev.is_some_and(|(_, c)| c == '.');
                let after_arrow = prev.is_some_and(|(idx, c)| {
                    c == '>' && idx > 0 && byte_at(content, idx - 1) == Some(b'-')
                });
                if next == Some('(') {
                    out.push(start, end, TokenKind::Function);
                } else if after_dot || after_arrow {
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

            self.clear_expect();
            let kind = if matches!(
                ch,
                '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | '.' | ':'
            ) {
                TokenKind::Punctuation
            } else if matches!(
                ch,
                '+' | '-'
                    | '*'
                    | '/'
                    | '%'
                    | '&'
                    | '|'
                    | '^'
                    | '!'
                    | '~'
                    | '='
                    | '<'
                    | '>'
                    | '?'
                    | '#'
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

fn c_string_start(content: &str, i: usize) -> Option<(usize, char)> {
    let bytes = content.as_bytes();
    let len = bytes.len();
    if i >= len {
        return None;
    }
    let b = bytes[i];
    if b == b'"' || b == b'\'' {
        return Some((i, b as char));
    }
    let mut p = i;
    if bytes[p] == b'u' && p + 1 < len && bytes[p + 1] == b'8' {
        p += 2;
    } else if matches!(bytes[p], b'L' | b'u' | b'U') {
        p += 1;
    } else {
        return None;
    }
    if p < len && (bytes[p] == b'"' || bytes[p] == b'\'') {
        Some((p, bytes[p] as char))
    } else {
        None
    }
}

fn scan_c_quote(content: &str, start: usize, quote: char) -> (usize, bool, bool) {
    let len = content.len();
    let mut i = start.min(len);
    while i < len {
        count_work(1);
        let Some(ch) = char_at(content, i) else {
            break;
        };
        if ch == '\\' {
            if i + 1 >= len {
                return (len, false, true);
            }
            i += 1 + char_at(content, i + 1).map_or(1, char::len_utf8);
            continue;
        }
        if ch == quote {
            return (i + 1, true, false);
        }
        i += ch.len_utf8();
    }
    (len, false, false)
}

fn is_c_keyword(word: &str, cpp: bool) -> bool {
    if matches!(
        word,
        "auto"
            | "break"
            | "case"
            | "char"
            | "const"
            | "continue"
            | "default"
            | "do"
            | "double"
            | "else"
            | "enum"
            | "extern"
            | "float"
            | "for"
            | "goto"
            | "if"
            | "inline"
            | "int"
            | "long"
            | "register"
            | "restrict"
            | "return"
            | "short"
            | "signed"
            | "sizeof"
            | "static"
            | "struct"
            | "switch"
            | "typedef"
            | "union"
            | "unsigned"
            | "void"
            | "volatile"
            | "while"
            | "_Bool"
            | "_Complex"
            | "_Atomic"
            | "_Generic"
            | "_Noreturn"
            | "_Static_assert"
            | "_Thread_local"
    ) {
        return true;
    }
    cpp && matches!(
        word,
        "alignas"
            | "alignof"
            | "and"
            | "and_eq"
            | "asm"
            | "bitand"
            | "bitor"
            | "bool"
            | "catch"
            | "class"
            | "compl"
            | "concept"
            | "const_cast"
            | "consteval"
            | "constexpr"
            | "constinit"
            | "co_await"
            | "co_return"
            | "co_yield"
            | "decltype"
            | "delete"
            | "dynamic_cast"
            | "explicit"
            | "export"
            | "friend"
            | "mutable"
            | "namespace"
            | "new"
            | "noexcept"
            | "not"
            | "not_eq"
            | "operator"
            | "or"
            | "or_eq"
            | "private"
            | "protected"
            | "public"
            | "reinterpret_cast"
            | "requires"
            | "static_assert"
            | "static_cast"
            | "template"
            | "this"
            | "thread_local"
            | "throw"
            | "try"
            | "typeid"
            | "typename"
            | "using"
            | "virtual"
            | "wchar_t"
            | "xor"
            | "xor_eq"
    )
}

fn is_c_type(word: &str) -> bool {
    matches!(
        word,
        "size_t"
            | "ssize_t"
            | "ptrdiff_t"
            | "intptr_t"
            | "uintptr_t"
            | "int8_t"
            | "int16_t"
            | "int32_t"
            | "int64_t"
            | "uint8_t"
            | "uint16_t"
            | "uint32_t"
            | "uint64_t"
            | "bool"
            | "wchar_t"
            | "char8_t"
            | "char16_t"
            | "char32_t"
            | "string"
            | "vector"
            | "map"
            | "set"
            | "unordered_map"
            | "unordered_set"
            | "pair"
            | "optional"
            | "variant"
            | "shared_ptr"
            | "unique_ptr"
    )
}
