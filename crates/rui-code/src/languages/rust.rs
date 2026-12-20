use crate::TokenKind;
use crate::lex::{
    Emitter, LineLexer, State, advance_char, boxed, byte_at, char_at, count_work, is_ident_start,
    is_upper_snake, next_non_space, prev_non_space, scan_ident, scan_number, starts_uppercase,
    starts_with,
};

pub(crate) fn lexer() -> Box<dyn LineLexer> {
    boxed(RustState {
        mode: Mode::Normal,
        expect_fn: false,
        expect_type: false,
        attr_depth: 0,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    BlockComment(u32),
    RawString(u32),
    String,
}

#[derive(Clone)]
struct RustState {
    mode: Mode,
    expect_fn: bool,
    expect_type: bool,
    attr_depth: u32,
}

impl RustState {
    fn clear_expect(&mut self) {
        self.expect_fn = false;
        self.expect_type = false;
    }
}

impl State for RustState {
    fn lex(&mut self, content: &str, out: &mut Emitter<'_>) {
        let len = content.len();
        let mut i = 0;
        while i < len {
            count_work(1);
            match self.mode {
                Mode::BlockComment(mut depth) => {
                    let end = scan_block_comment(content, i, &mut depth);
                    out.push(i, end, TokenKind::Comment);
                    self.mode = if depth == 0 {
                        Mode::Normal
                    } else {
                        Mode::BlockComment(depth)
                    };
                    i = end;
                    continue;
                }
                Mode::RawString(hashes) => {
                    let start = i;
                    let (end, closed) = scan_raw_body(content, start, hashes);
                    out.push(start, end, TokenKind::String);
                    self.clear_expect();
                    if closed {
                        self.mode = Mode::Normal;
                    }
                    i = end;
                    continue;
                }
                Mode::String => {
                    let (end, closed) = scan_rust_string(content, i);
                    out.push(i, end, TokenKind::String);
                    self.clear_expect();
                    self.mode = if closed { Mode::Normal } else { Mode::String };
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

            if starts_with(content, i, "//") {
                out.push(i, len, TokenKind::Comment);
                break;
            }

            if starts_with(content, i, "/*") {
                let start = i;
                let mut depth = 1u32;
                let mut j = i + 2;
                j = scan_block_comment(content, j, &mut depth);
                out.push(start, j, TokenKind::Comment);
                self.mode = if depth == 0 {
                    Mode::Normal
                } else {
                    Mode::BlockComment(depth)
                };
                i = j;
                continue;
            }

            if let Some((body_start, hashes)) = raw_string_start(content, i) {
                let start = i;
                let (end, closed) = scan_raw_body(content, body_start, hashes);
                out.push(start, end, TokenKind::String);
                self.clear_expect();
                if !closed {
                    self.mode = Mode::RawString(hashes);
                }
                i = end;
                continue;
            }

            let quote_start = if ch == '"' {
                Some(i)
            } else if (ch == 'b' || ch == 'c') && byte_at(content, i + 1) == Some(b'"') {
                Some(i + 1)
            } else {
                None
            };
            if let Some(opening) = quote_start {
                let start = i;
                let (end, closed) = scan_rust_string(content, opening + 1);
                out.push(start, end, TokenKind::String);
                self.clear_expect();
                if !closed {
                    self.mode = Mode::String;
                }
                i = end;
                continue;
            }

            if ch == '\'' || ((ch == 'b' || ch == 'c') && byte_at(content, i + 1) == Some(b'\'')) {
                self.clear_expect();
                let prefix = if ch == '\'' { 0 } else { 1 };
                let quote_pos = i + prefix;
                if let Some(end) = scan_char_literal(content, quote_pos) {
                    out.push(i, end, TokenKind::String);
                    i = end;
                    continue;
                }
                if prefix == 0 {
                    let end = scan_ident(content, i + 1);
                    if end > i + 1 {
                        out.push(i, end, TokenKind::Lifetime);
                        i = end;
                        continue;
                    }
                }
                out.push(i, i + ch.len_utf8(), TokenKind::Punctuation);
                i += ch.len_utf8();
                continue;
            }

            if ch == '#' {
                self.clear_expect();
                let mut j = i + 1;
                if byte_at(content, j) == Some(b'!') {
                    j += 1;
                }
                if byte_at(content, j) == Some(b'[') {
                    out.push(i, i + 1, TokenKind::Punctuation);
                    if j > i + 1 {
                        out.push(i + 1, j, TokenKind::Operator);
                    }
                    out.push(j, j + 1, TokenKind::Punctuation);
                    self.attr_depth = self.attr_depth.saturating_add(1);
                    i = j + 1;
                    continue;
                }
                out.push(i, i + 1, TokenKind::Punctuation);
                i += 1;
                continue;
            }

            if raw_ident_start(content, i).is_some() && is_ident_start(ch) {
                let start = i;
                let word_start = i + 2;
                let end = scan_ident(content, word_start);
                let word = &content[word_start..end];
                i = end;
                if self.attr_depth > 0 {
                    out.push(start, end, TokenKind::Attribute);
                    continue;
                }
                let next = next_non_space(content, end).map(|(_, c)| c);
                let prev = prev_dot_context(content, start);
                if prev {
                    if next == Some('(') {
                        out.push(start, end, TokenKind::Function);
                    } else {
                        out.push(start, end, TokenKind::Property);
                    }
                    self.clear_expect();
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
                let _ = word;
                if byte_at(content, end) == Some(b'!') || next == Some('(') {
                    out.push(start, end, TokenKind::Function);
                } else {
                    out.push(start, end, TokenKind::Plain);
                }
                continue;
            }

            if is_ident_start(ch) {
                let start = i;
                let end = scan_ident(content, i);
                let word = &content[start..end];
                i = end;

                if self.attr_depth > 0 {
                    out.push(start, end, TokenKind::Attribute);
                    continue;
                }

                let next = next_non_space(content, end).map(|(_, c)| c);
                if prev_dot_context(content, start) {
                    self.clear_expect();
                    if word == "await" {
                        out.push(start, end, TokenKind::Keyword);
                    } else if next == Some('(') {
                        out.push(start, end, TokenKind::Function);
                    } else {
                        out.push(start, end, TokenKind::Property);
                    }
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

                if matches!(word, "true" | "false") {
                    self.clear_expect();
                    out.push(start, end, TokenKind::Constant);
                    continue;
                }
                if word == "Self" || is_rust_primitive(word) {
                    self.clear_expect();
                    out.push(start, end, TokenKind::Type);
                    continue;
                }
                if is_rust_strict_keyword(word) {
                    self.clear_expect();
                    out.push(start, end, TokenKind::Keyword);
                    if word == "fn" {
                        self.expect_fn = true;
                    } else if matches!(word, "struct" | "enum" | "trait" | "type") {
                        self.expect_type = true;
                    }
                    continue;
                }
                if is_rust_weak_word(word) {
                    if rust_weak_keyword_here(word, content, start, end) {
                        self.clear_expect();
                        out.push(start, end, TokenKind::Keyword);
                        if word == "union" || word == "macro" {
                            self.expect_type = word == "union";
                        }
                        continue;
                    }
                    out.push(start, end, classify_rust_name(word, content, end));
                    continue;
                }

                out.push(start, end, classify_rust_name(word, content, end));
                continue;
            }

            if ch.is_ascii_digit() {
                self.clear_expect();
                let end = scan_number(content, i);
                out.push(i, end, TokenKind::Number);
                i = end;
                continue;
            }

            if self.attr_depth > 0 {
                if ch == '[' {
                    self.attr_depth = self.attr_depth.saturating_add(1);
                    out.push(i, i + 1, TokenKind::Punctuation);
                    i += 1;
                    continue;
                }
                if ch == ']' {
                    self.attr_depth -= 1;
                    out.push(i, i + 1, TokenKind::Punctuation);
                    i += 1;
                    continue;
                }
            }

            self.clear_expect();
            let kind = if is_punctuation(ch) {
                TokenKind::Punctuation
            } else if is_operator(ch) {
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

fn classify_rust_name(word: &str, content: &str, end: usize) -> TokenKind {
    let next = next_non_space(content, end).map(|(_, c)| c);
    if byte_at(content, end) == Some(b'!') || next == Some('(') {
        TokenKind::Function
    } else if is_upper_snake(word) {
        TokenKind::Constant
    } else if starts_uppercase(word) {
        TokenKind::Type
    } else {
        TokenKind::Plain
    }
}

fn prev_dot_context(content: &str, start: usize) -> bool {
    let Some((index, ch)) = prev_non_space(content, start) else {
        return false;
    };
    if ch != '.' {
        return false;
    }
    if let Some((before_index, before)) = prev_non_space(content, index)
        && before == '.'
        && before_index + 1 == index
    {
        return false;
    }
    true
}

fn raw_ident_start(content: &str, i: usize) -> Option<usize> {
    let bytes = content.as_bytes();
    if i + 2 >= bytes.len() || bytes[i] != b'r' || bytes[i + 1] != b'#' {
        return None;
    }
    let ch = char_at(content, i + 2)?;
    is_ident_start(ch).then_some(i + 2)
}

fn item_context(content: &str, start: usize) -> bool {
    let Some((index, ch)) = prev_non_space(content, start) else {
        return true;
    };
    if matches!(ch, ';' | '{' | '}') {
        return true;
    }
    if ch == ')' {
        return true;
    }
    if is_ident_start(ch) {
        let mut word_start = index;
        while word_start > 0 {
            count_work(1);
            let Some(prev) = char_at(content, word_start - 1) else {
                break;
            };
            if prev.is_alphanumeric() || prev == '_' {
                word_start -= prev.len_utf8();
            } else {
                break;
            }
        }
        let prev_word = &content[word_start..index + ch.len_utf8()];
        return matches!(prev_word, "pub" | "unsafe" | "async" | "default" | "const");
    }
    false
}

fn rust_weak_keyword_here(word: &str, content: &str, start: usize, end: usize) -> bool {
    let next = next_non_space(content, end).map(|(_, c)| c);
    let next_word = next_non_space(content, end).and_then(|(index, _)| {
        if char_at(content, index).is_some_and(is_ident_start) {
            let word_end = scan_ident(content, index);
            Some(&content[index..word_end])
        } else {
            None
        }
    });
    match word {
        "union" | "macro" => item_context(content, start) && next.is_some_and(is_ident_start),
        "gen" => {
            next.is_some_and(|c| c == '{')
                || matches!(next_word, Some("fn" | "move" | "async" | "unsafe"))
        }
        "try" | "do" => next == Some('{'),
        "yield" => next.is_some_and(|c| !matches!(c, '=' | ':' | ',' | ')' | ';' | '}')),
        "box" => next.is_some_and(|c| !matches!(c, '=' | ':' | ',' | ')' | ';' | '}')),
        "final" | "override" | "priv" | "abstract" | "become" | "typeof" | "unsized"
        | "virtual" => item_context(content, start) && next.is_some_and(is_ident_start),
        _ => false,
    }
}

fn raw_string_start(content: &str, i: usize) -> Option<(usize, u32)> {
    let bytes = content.as_bytes();
    let len = bytes.len();
    let mut p = i;
    if p < len && (bytes[p] == b'b' || bytes[p] == b'c') {
        p += 1;
    }
    if p >= len || bytes[p] != b'r' {
        return None;
    }
    p += 1;
    let mut hashes = 0u32;
    while p < len && bytes[p] == b'#' {
        count_work(1);
        hashes = hashes.saturating_add(1);
        p += 1;
    }
    if p < len && bytes[p] == b'"' {
        Some((p + 1, hashes))
    } else {
        None
    }
}

fn scan_raw_body(content: &str, start: usize, hashes: u32) -> (usize, bool) {
    let bytes = content.as_bytes();
    let len = bytes.len();
    let mut i = start;
    while i < len {
        count_work(1);
        if bytes[i] == b'"' {
            let mut j = i + 1;
            let mut matched = 0u32;
            while matched < hashes && j < len && bytes[j] == b'#' {
                count_work(1);
                matched += 1;
                j += 1;
            }
            if matched == hashes {
                return (j, true);
            }
        }
        i = advance_char(content, i);
    }
    (len, false)
}

fn scan_block_comment(content: &str, mut i: usize, depth: &mut u32) -> usize {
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

fn scan_rust_string(content: &str, opening_after: usize) -> (usize, bool) {
    let len = content.len();
    let mut i = opening_after.min(len);
    while i < len {
        count_work(1);
        let Some(ch) = char_at(content, i) else {
            break;
        };
        if ch == '"' {
            return (i + 1, true);
        }
        if ch == '\\' {
            if i + 1 >= len {
                return (len, false);
            }
            let next = i + 1 + char_at(content, i + 1).map_or(1, char::len_utf8);
            i = next.min(len);
            continue;
        }
        i += ch.len_utf8();
    }
    (len, false)
}

fn scan_char_literal(content: &str, quote: usize) -> Option<usize> {
    let bytes = content.as_bytes();
    let len = bytes.len();
    if quote >= len || bytes[quote] != b'\'' {
        return None;
    }
    let p = quote + 1;
    let ch = char_at(content, p)?;
    if ch == '\\' {
        let e = p + 1;
        let esc = char_at(content, e)?;
        let after = if esc == 'u' && byte_at(content, e + 1) == Some(b'{') {
            let mut j = e + 2;
            while j < len {
                count_work(1);
                if bytes[j] == b'}' {
                    j += 1;
                    break;
                }
                j = advance_char(content, j);
            }
            j
        } else if esc == 'x' {
            let mut j = e + 1;
            let mut count = 0;
            while j < len && count < 2 && bytes[j].is_ascii_hexdigit() {
                count_work(1);
                j += 1;
                count += 1;
            }
            j
        } else {
            e + esc.len_utf8()
        };
        if after < len && bytes[after] == b'\'' {
            Some(after + 1)
        } else {
            None
        }
    } else {
        let after = p + ch.len_utf8();
        if after < len && bytes[after] == b'\'' {
            Some(after + 1)
        } else {
            None
        }
    }
}

fn is_rust_strict_keyword(word: &str) -> bool {
    matches!(
        word,
        "as" | "async"
            | "await"
            | "break"
            | "const"
            | "continue"
            | "crate"
            | "dyn"
            | "else"
            | "enum"
            | "extern"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
    )
}

fn is_rust_weak_word(word: &str) -> bool {
    matches!(
        word,
        "union"
            | "macro"
            | "gen"
            | "box"
            | "final"
            | "do"
            | "try"
            | "override"
            | "priv"
            | "abstract"
            | "become"
            | "typeof"
            | "unsized"
            | "virtual"
            | "yield"
    )
}

fn is_rust_primitive(word: &str) -> bool {
    matches!(
        word,
        "bool"
            | "char"
            | "str"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "isize"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "usize"
            | "f16"
            | "f32"
            | "f64"
            | "f128"
    )
}

fn is_punctuation(ch: char) -> bool {
    matches!(
        ch,
        '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | ':' | '.' | '#'
    )
}

fn is_operator(ch: char) -> bool {
    matches!(
        ch,
        '+' | '-'
            | '*'
            | '/'
            | '%'
            | '&'
            | '|'
            | '^'
            | '!'
            | '='
            | '<'
            | '>'
            | '?'
            | '@'
            | '~'
            | '$'
            | '\\'
    )
}
