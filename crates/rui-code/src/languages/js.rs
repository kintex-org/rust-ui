use crate::TokenKind;
use crate::lex::{
    Emitter, LineLexer, State, advance_char, boxed, byte_at, char_at, count_work,
    is_ident_continue, is_ident_start, is_upper_snake, next_non_space, prev_non_space,
    scan_escaped_string, scan_ident, scan_number, starts_uppercase,
};

pub(crate) const MAX_FRAMES: usize = 256;

pub(crate) fn lexer(typescript: bool) -> Box<dyn LineLexer> {
    boxed(JsState {
        typescript,
        frames: Vec::new(),
        block_comment: false,
        regex_ok: true,
        regex_failed: false,
        ts_angle_failed: false,
        paren_failed: false,
        expect_fn: false,
        expect_type: false,
    })
}

#[derive(Clone)]
enum Frame {
    Template,
    Expr { braces: u32 },
    JsxElement,
    JsxTag { closing: bool, name_done: bool },
    JsxString { quote: char },
}

#[derive(Clone)]
struct JsState {
    typescript: bool,
    frames: Vec<Frame>,
    block_comment: bool,
    regex_ok: bool,
    regex_failed: bool,
    ts_angle_failed: bool,
    paren_failed: bool,
    expect_fn: bool,
    expect_type: bool,
}

impl JsState {
    fn clear_expect(&mut self) {
        self.expect_fn = false;
        self.expect_type = false;
    }

    fn push_frame(&mut self, frame: Frame) -> bool {
        if self.frames.len() >= MAX_FRAMES {
            return false;
        }
        self.frames.push(frame);
        true
    }
}

impl State for JsState {
    fn clone_cost(&self) -> u64 {
        self.frames.len() as u64
    }

    fn lex(&mut self, content: &str, out: &mut Emitter<'_>) {
        let len = content.len();
        self.regex_failed = false;
        self.ts_angle_failed = false;
        self.paren_failed = false;
        let mut i = 0;
        while i < len {
            count_work(1);
            if self.block_comment {
                let start = i;
                if let Some(pos) = find_block_comment_end(content, i) {
                    out.push(start, pos, TokenKind::Comment);
                    self.block_comment = false;
                    i = pos;
                    continue;
                }
                out.push(start, len, TokenKind::Comment);
                break;
            }

            match self.frames.last() {
                Some(Frame::Template) => {
                    i = self.lex_template(content, i, out);
                    continue;
                }
                Some(Frame::JsxElement) => {
                    i = self.lex_jsx_child(content, i, out);
                    continue;
                }
                Some(Frame::JsxTag { .. }) => {
                    i = self.lex_jsx_tag(content, i, out);
                    continue;
                }
                Some(Frame::JsxString { quote }) => {
                    let quote = *quote;
                    i = self.lex_jsx_string(content, i, quote, out);
                    continue;
                }
                Some(Frame::Expr { .. }) | None => {}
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

            if content[i..].starts_with("//") {
                out.push(i, len, TokenKind::Comment);
                break;
            }

            if content[i..].starts_with("/*") {
                let start = i;
                if let Some(pos) = find_block_comment_end(content, i + 2) {
                    out.push(start, pos, TokenKind::Comment);
                    i = pos;
                } else {
                    out.push(start, len, TokenKind::Comment);
                    self.block_comment = true;
                    break;
                }
                continue;
            }

            if ch == '"' || ch == '\'' {
                self.clear_expect();
                let (end, _closed) = scan_escaped_string(content, i, ch);
                out.push(i, end, TokenKind::String);
                i = end;
                self.regex_ok = false;
                continue;
            }

            if ch == '`' {
                self.clear_expect();
                if self.push_frame(Frame::Template) {
                    out.push(i, i + 1, TokenKind::String);
                    self.regex_ok = false;
                    i += 1;
                } else {
                    out.push(i, i + 1, TokenKind::Plain);
                    self.regex_ok = false;
                    i += 1;
                }
                continue;
            }

            if ch == '/' {
                self.clear_expect();
                let next = byte_at(content, i + 1);
                if self.regex_ok && !self.regex_failed && next != Some(b'=') {
                    let (end, closed) = scan_regex(content, i);
                    if closed {
                        out.push(i, end, TokenKind::Regexp);
                        i = end;
                        self.regex_ok = false;
                        continue;
                    }
                    self.regex_failed = true;
                    out.push(i, i + 1, TokenKind::Operator);
                    i += 1;
                    self.regex_ok = true;
                    continue;
                }
                out.push(i, i + 1, TokenKind::Operator);
                i += 1;
                self.regex_ok = true;
                continue;
            }

            if ch == '<' {
                self.clear_expect();
                let next = char_at(content, i + 1);
                if self.typescript && !self.ts_angle_failed {
                    match probe_ts_generic(content, i) {
                        GenericProbe::Generic => {
                            out.push(i, i + 1, TokenKind::Operator);
                            i += 1;
                            self.regex_ok = true;
                            continue;
                        }
                        GenericProbe::NoClose => {
                            self.ts_angle_failed = true;
                        }
                        GenericProbe::NotGeneric => {}
                    }
                }
                let looks_like_jsx =
                    self.regex_ok && next.is_some_and(|c| c == '>' || is_ident_start(c));
                if looks_like_jsx {
                    if self.push_frame(Frame::JsxTag {
                        closing: false,
                        name_done: false,
                    }) {
                        out.push(i, i + 1, TokenKind::Punctuation);
                        self.regex_ok = false;
                        i += 1;
                    } else {
                        out.push(i, i + 1, TokenKind::Plain);
                        self.regex_ok = false;
                        i += 1;
                    }
                    continue;
                }
                out.push(i, i + 1, TokenKind::Operator);
                i += 1;
                self.regex_ok = true;
                continue;
            }

            if ch == '@' {
                self.clear_expect();
                let end = scan_ident(content, i + 1);
                let end = if end > i + 1 { end } else { i + 1 };
                out.push(i, end, TokenKind::Attribute);
                i = end;
                self.regex_ok = false;
                continue;
            }

            if is_ident_start(ch) {
                let start = i;
                let end = scan_ident(content, i);
                let word = &content[start..end];
                i = end;
                let next = next_non_space(content, end).map(|(_, c)| c);
                let next_index = next_non_space(content, end).map(|(index, _)| index);

                if is_property_access(content, start) {
                    self.clear_expect();
                    let kind = if next == Some('(') {
                        TokenKind::Function
                    } else {
                        TokenKind::Property
                    };
                    out.push(start, end, kind);
                    self.regex_ok = false;
                    continue;
                }
                if next == Some(':')
                    && prev_non_space(content, start).is_none_or(|(_, c)| c == '{' || c == ',')
                {
                    self.clear_expect();
                    out.push(start, end, TokenKind::Property);
                    self.regex_ok = false;
                    continue;
                }
                if self.expect_fn {
                    self.clear_expect();
                    out.push(start, end, TokenKind::Function);
                    self.regex_ok = false;
                    continue;
                }
                if self.expect_type {
                    self.clear_expect();
                    out.push(start, end, TokenKind::Type);
                    self.regex_ok = false;
                    continue;
                }
                if matches!(
                    word,
                    "true" | "false" | "null" | "undefined" | "NaN" | "Infinity"
                ) {
                    self.clear_expect();
                    out.push(start, end, TokenKind::Constant);
                    self.regex_ok = false;
                    continue;
                }
                if self.typescript && is_ts_primitive(word) {
                    self.clear_expect();
                    out.push(start, end, TokenKind::Type);
                    self.regex_ok = false;
                    continue;
                }
                let typescript = self.typescript;
                if let Some((kind, set_fn, set_type)) = classify_js_keyword(
                    word,
                    content,
                    start,
                    end,
                    next_index,
                    typescript,
                    &mut self.paren_failed,
                ) {
                    self.clear_expect();
                    if set_fn {
                        self.expect_fn = true;
                    }
                    if set_type {
                        self.expect_type = true;
                    }
                    out.push(start, end, kind);
                    self.regex_ok = !matches!(word, "this" | "super");
                    continue;
                }
                self.clear_expect();
                let kind = if next == Some('(') {
                    TokenKind::Function
                } else if is_upper_snake(word) && word.len() > 1 {
                    TokenKind::Constant
                } else if starts_uppercase(word) {
                    TokenKind::Type
                } else {
                    TokenKind::Plain
                };
                out.push(start, end, kind);
                self.regex_ok = false;
                continue;
            }

            if ch.is_ascii_digit() {
                self.clear_expect();
                let end = scan_number(content, i);
                out.push(i, end, TokenKind::Number);
                i = end;
                self.regex_ok = false;
                continue;
            }

            if ch == '.' && byte_at(content, i + 1).is_some_and(|b| b.is_ascii_digit()) {
                self.clear_expect();
                let end = scan_number(content, i + 1);
                out.push(i, end, TokenKind::Number);
                i = end;
                self.regex_ok = false;
                continue;
            }

            if ch == '{' {
                self.clear_expect();
                if let Some(Frame::Expr { braces }) = self.frames.last_mut() {
                    *braces = braces.saturating_add(1);
                }
                out.push(i, i + 1, TokenKind::Punctuation);
                i += 1;
                self.regex_ok = true;
                continue;
            }

            if ch == '}' {
                self.clear_expect();
                let closes = matches!(self.frames.last(), Some(Frame::Expr { braces: 0 }));
                if let Some(Frame::Expr { braces }) = self.frames.last_mut()
                    && *braces > 0
                {
                    *braces -= 1;
                } else if closes {
                    self.frames.pop();
                }
                out.push(i, i + 1, TokenKind::Punctuation);
                i += 1;
                self.regex_ok = false;
                continue;
            }

            if !(ch == '*' && self.expect_fn) {
                self.clear_expect();
            }
            let kind = if is_js_punctuation(ch) {
                TokenKind::Punctuation
            } else if is_js_operator(ch) {
                TokenKind::Operator
            } else {
                TokenKind::Plain
            };
            if is_js_punctuation(ch) {
                self.regex_ok = matches!(ch, '(' | '[' | ',' | ';' | ':' | '?');
            } else {
                self.regex_ok = is_js_operator(ch);
            }
            let next = advance_char(content, i);
            out.push(i, next, kind);
            i = next;
        }
    }
}

impl JsState {
    fn lex_template(&mut self, content: &str, start: usize, out: &mut Emitter<'_>) -> usize {
        let len = content.len();
        let mut j = start;
        while j < len {
            count_work(1);
            let Some(ch) = char_at(content, j) else {
                break;
            };
            if ch == '\\' {
                if j + 1 >= len {
                    j = len;
                } else {
                    let next = j + 1 + char_at(content, j + 1).map_or(1, char::len_utf8);
                    j = next.min(len);
                }
                continue;
            }
            if ch == '`' {
                break;
            }
            if ch == '$' && byte_at(content, j + 1) == Some(b'{') {
                break;
            }
            j += ch.len_utf8();
        }
        out.push(start, j, TokenKind::String);
        if j >= len {
            return len;
        }
        if byte_at(content, j) == Some(b'`') {
            out.push(j, j + 1, TokenKind::String);
            self.frames.pop();
            self.regex_ok = false;
            return j + 1;
        }
        out.push(j, j + 2, TokenKind::Punctuation);
        if self.push_frame(Frame::Expr { braces: 0 }) {
            self.regex_ok = true;
        }
        j + 2
    }

    fn lex_jsx_child(&mut self, content: &str, start: usize, out: &mut Emitter<'_>) -> usize {
        let len = content.len();
        let ch = char_at(content, start);
        if ch == Some('{') {
            out.push(start, start + 1, TokenKind::Punctuation);
            self.clear_expect();
            if self.push_frame(Frame::Expr { braces: 0 }) {
                self.regex_ok = true;
            }
            return start + 1;
        }
        if ch == Some('<') {
            let next = char_at(content, start + 1);
            if next == Some('/') {
                if self.push_frame(Frame::JsxTag {
                    closing: true,
                    name_done: false,
                }) {
                    out.push(start, start + 2, TokenKind::Punctuation);
                    self.regex_ok = false;
                    return start + 2;
                }
                let mut end = start + 1;
                while let Some(c) = char_at(content, end) {
                    count_work(1);
                    if c == '>' {
                        end += 1;
                        break;
                    }
                    end += c.len_utf8();
                }
                out.push(start, end, TokenKind::Plain);
                return end;
            }
            if next.is_some_and(|c| c == '>' || is_ident_start(c)) {
                if self.push_frame(Frame::JsxTag {
                    closing: false,
                    name_done: false,
                }) {
                    out.push(start, start + 1, TokenKind::Punctuation);
                    self.regex_ok = false;
                    return start + 1;
                }
                let mut end = start + 1;
                while let Some(c) = char_at(content, end) {
                    count_work(1);
                    if c == '>' {
                        end += 1;
                        break;
                    }
                    end += c.len_utf8();
                }
                out.push(start, end, TokenKind::Plain);
                return end;
            }
            let end = advance_char(content, start);
            out.push(start, end, TokenKind::Plain);
            return end;
        }
        let mut j = start;
        while j < len {
            count_work(1);
            let Some(c) = char_at(content, j) else {
                break;
            };
            if c == '{' || c == '<' {
                break;
            }
            j += c.len_utf8();
        }
        out.push(start, j, TokenKind::Plain);
        j
    }

    fn lex_jsx_tag(&mut self, content: &str, start: usize, out: &mut Emitter<'_>) -> usize {
        let len = content.len();
        let Some(ch) = char_at(content, start) else {
            return len;
        };
        if ch.is_whitespace() {
            let mut j = start;
            while let Some(c) = char_at(content, j) {
                count_work(1);
                if !c.is_whitespace() {
                    break;
                }
                j += c.len_utf8();
            }
            out.push(start, j, TokenKind::Plain);
            return j;
        }
        let closing = matches!(
            self.frames.last(),
            Some(Frame::JsxTag { closing: true, .. })
        );
        if ch == '/' && byte_at(content, start + 1) == Some(b'>') {
            out.push(start, start + 2, TokenKind::Punctuation);
            self.frames.pop();
            return start + 2;
        }
        if ch == '>' {
            out.push(start, start + 1, TokenKind::Punctuation);
            self.frames.pop();
            if closing {
                if matches!(self.frames.last(), Some(Frame::JsxElement)) {
                    self.frames.pop();
                }
            } else if !self.push_frame(Frame::JsxElement) {
                // At the frame cap, the element body is lexed as plain text.
            }
            self.regex_ok = false;
            return start + 1;
        }
        if ch == '{' {
            out.push(start, start + 1, TokenKind::Punctuation);
            if self.push_frame(Frame::Expr { braces: 0 }) {
                self.regex_ok = true;
            }
            return start + 1;
        }
        if ch == '"' || ch == '\'' {
            if self.push_frame(Frame::JsxString { quote: ch }) {
                out.push(start, start + 1, TokenKind::String);
                return start + 1;
            }
            let (end, _closed) = scan_jsx_string_no_escape(content, start + 1, ch);
            out.push(start, end, TokenKind::String);
            return end;
        }
        if ch == '=' {
            out.push(start, start + 1, TokenKind::Operator);
            return start + 1;
        }
        if is_ident_start(ch) || ch == '-' {
            let mut j = start;
            while let Some(c) = char_at(content, j) {
                count_work(1);
                if is_ident_continue(c) || matches!(c, '-' | ':' | '.') {
                    j += c.len_utf8();
                } else {
                    break;
                }
            }
            let name_done = matches!(
                self.frames.last(),
                Some(Frame::JsxTag {
                    name_done: true,
                    ..
                })
            );
            if !name_done {
                out.push(start, j, TokenKind::Tag);
                if let Some(Frame::JsxTag { name_done, .. }) = self.frames.last_mut() {
                    *name_done = true;
                }
            } else {
                out.push(start, j, TokenKind::Attribute);
            }
            return j;
        }
        let end = advance_char(content, start);
        let kind = if is_js_operator(ch) || ch == '/' {
            TokenKind::Operator
        } else {
            TokenKind::Punctuation
        };
        out.push(start, end, kind);
        end
    }

    fn lex_jsx_string(
        &mut self,
        content: &str,
        start: usize,
        quote: char,
        out: &mut Emitter<'_>,
    ) -> usize {
        let len = content.len();
        let (end, closed) = scan_jsx_string_no_escape(content, start, quote);
        let _ = len;
        out.push(start, end, TokenKind::String);
        if closed {
            self.frames.pop();
        }
        end
    }
}

fn scan_jsx_string_no_escape(content: &str, start: usize, quote: char) -> (usize, bool) {
    let len = content.len();
    let mut i = start.min(len);
    while i < len {
        count_work(1);
        let Some(ch) = char_at(content, i) else {
            break;
        };
        if ch == quote {
            return (i + 1, true);
        }
        i += ch.len_utf8();
    }
    (len, false)
}

fn is_property_access(content: &str, start: usize) -> bool {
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

fn find_block_comment_end(content: &str, start: usize) -> Option<usize> {
    let bytes = content.as_bytes();
    let mut i = start;
    while i < bytes.len() {
        count_work(1);
        if bytes[i] == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            return Some(i + 2);
        }
        i = advance_char(content, i);
    }
    None
}

fn scan_regex(content: &str, start: usize) -> (usize, bool) {
    let len = content.len();
    let mut i = start + 1;
    let mut in_class = false;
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
        if ch == '[' {
            in_class = true;
        } else if ch == ']' {
            in_class = false;
        } else if ch == '/' && !in_class {
            i += 1;
            while i < len {
                count_work(1);
                let Some(flag) = char_at(content, i) else {
                    break;
                };
                if flag.is_alphabetic() {
                    i += flag.len_utf8();
                } else {
                    break;
                }
            }
            return (i, true);
        }
        i += ch.len_utf8();
    }
    (len, false)
}

enum GenericProbe {
    Generic,
    NotGeneric,
    NoClose,
}

fn probe_ts_generic(content: &str, start: usize) -> GenericProbe {
    let len = content.len();
    let mut i = start + 1;
    let mut depth = 1u32;
    let mut close = None;
    while i < len {
        count_work(1);
        let Some(ch) = char_at(content, i) else {
            break;
        };
        if ch == '<' {
            depth = depth.saturating_add(1);
        } else if ch == '>' {
            if i > start + 1 && byte_at(content, i - 1) == Some(b'=') {
                i += 1;
                continue;
            }
            depth -= 1;
            if depth == 0 {
                close = Some(i + 1);
                break;
            }
        }
        i += ch.len_utf8();
    }
    let Some(close) = close else {
        return GenericProbe::NoClose;
    };
    let Some((open_paren, ch)) = next_non_space(content, close) else {
        return GenericProbe::NotGeneric;
    };
    if ch != '(' {
        return GenericProbe::NotGeneric;
    }
    let Some(close_paren) = matching_paren(content, open_paren) else {
        return GenericProbe::NoClose;
    };
    let Some((after_paren, _)) = next_non_space(content, close_paren) else {
        return GenericProbe::NotGeneric;
    };
    if content[after_paren..].starts_with("=>") {
        GenericProbe::Generic
    } else {
        GenericProbe::NotGeneric
    }
}

fn matching_paren(content: &str, open: usize) -> Option<usize> {
    let len = content.len();
    let mut i = open + 1;
    let mut depth = 1u32;
    while i < len {
        count_work(1);
        let Some(ch) = char_at(content, i) else {
            break;
        };
        if ch == '(' {
            depth = depth.saturating_add(1);
        } else if ch == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
        i += ch.len_utf8();
    }
    None
}

fn prev_word(content: &str, start: usize) -> Option<&str> {
    let (index, ch) = prev_non_space(content, start)?;
    if !is_ident_continue(ch) {
        return None;
    }
    let mut word_start = index;
    while word_start > 0 {
        count_work(1);
        let Some(prev) = char_at(content, word_start - 1) else {
            break;
        };
        if is_ident_continue(prev) {
            word_start -= prev.len_utf8();
        } else {
            break;
        }
    }
    Some(&content[word_start..index + ch.len_utf8()])
}

fn at_statement_start(content: &str, start: usize) -> bool {
    let Some((_, ch)) = prev_non_space(content, start) else {
        return true;
    };
    if matches!(ch, ';' | '{' | '}' | ')') {
        return true;
    }
    matches!(
        prev_word(content, start),
        Some("export" | "declare" | "default" | "import")
    )
}

fn next_ident_after(content: &str, index: usize) -> Option<usize> {
    let ch = char_at(content, index)?;
    if !is_ident_start(ch) {
        return None;
    }
    let end = scan_ident(content, index);
    Some(end)
}

fn modifier_position(content: &str, end: usize) -> bool {
    let Some((index, ch)) = next_non_space(content, end) else {
        return false;
    };
    is_ident_start(ch) || matches!(ch, '[' | '#' | '{') || index == end
}

fn word_at(content: &str, index: usize) -> Option<&str> {
    let ch = char_at(content, index)?;
    if !is_ident_start(ch) {
        return None;
    }
    let end = scan_ident(content, index);
    Some(&content[index..end])
}

fn classify_js_keyword(
    word: &str,
    content: &str,
    start: usize,
    end: usize,
    next_index: Option<usize>,
    typescript: bool,
    paren_failed: &mut bool,
) -> Option<(TokenKind, bool, bool)> {
    if is_js_strict_keyword(word) {
        let set_fn = word == "function";
        let set_type = word == "class";
        return Some((TokenKind::Keyword, set_fn, set_type));
    }
    match word {
        "as" => {
            let (_, ch) = next_non_space(content, end)?;
            if (is_ident_start(ch) || ch == '{') && prev_non_space(content, start).is_some() {
                return Some((TokenKind::Keyword, false, false));
            }
            return None;
        }
        "from" => {
            let (_, ch) = next_non_space(content, end)?;
            if ch == '"' || ch == '\'' {
                return Some((TokenKind::Keyword, false, false));
            }
            return None;
        }
        "of" => {
            let (_, next_ch) = next_non_space(content, end)?;
            let prev = prev_non_space(content, start)?;
            if !matches!(next_ch, '=' | ':' | ';' | ',' | ')' | '(' | ']' | '}' | '.')
                && prev.1 != '?'
                && (is_ident_continue(prev.1) || matches!(prev.1, ')' | ']' | '}'))
            {
                return Some((TokenKind::Keyword, false, false));
            }
            return None;
        }
        "async" => {
            let (index, ch) = next_non_space(content, end)?;
            if word_at(content, index) == Some("function") {
                return Some((TokenKind::Keyword, false, false));
            }
            if ch == '(' {
                if *paren_failed {
                    return None;
                }
                let Some(close) = matching_paren(content, index) else {
                    *paren_failed = true;
                    return None;
                };
                if next_non_space(content, close)
                    .is_some_and(|(i, _)| content[i..].starts_with("=>"))
                {
                    return Some((TokenKind::Keyword, false, false));
                }
            }
            if is_ident_start(ch) {
                let ident_end = scan_ident(content, index);
                if next_non_space(content, ident_end)
                    .is_some_and(|(i, _)| content[i..].starts_with("=>"))
                {
                    return Some((TokenKind::Keyword, false, false));
                }
            }
            return None;
        }
        "static" => {
            let (_, ch) = next_non_space(content, end)?;
            if is_ident_start(ch) || matches!(ch, '{' | '[' | '#') {
                return Some((TokenKind::Keyword, false, false));
            }
            return None;
        }
        "get" | "set" => {
            let (index, ch) = next_non_space(content, end)?;
            if !is_ident_start(ch) {
                return None;
            }
            let name_end = scan_ident(content, index);
            if next_non_space(content, name_end).is_some_and(|(_, c)| c == '(') {
                return Some((TokenKind::Keyword, false, false));
            }
            return None;
        }
        _ => {}
    }
    if !typescript {
        return None;
    }
    match word {
        "enum" | "interface" => {
            let next = next_index?;
            let name_end = next_ident_after(content, next)?;
            let after_name = next_non_space(content, name_end);
            match word {
                "enum" => {
                    if after_name.is_none()
                        || matches!(after_name, Some((_, '{')) | Some((_, '<')) | Some((_, '=')))
                    {
                        return Some((TokenKind::Keyword, false, true));
                    }
                }
                _ => {
                    if after_name.is_none()
                        || matches!(after_name, Some((_, '{')) | Some((_, '<')))
                        || after_name.and_then(|(index, _)| word_at(content, index))
                            == Some("extends")
                    {
                        return Some((TokenKind::Keyword, false, true));
                    }
                }
            }
            None
        }
        "type" => {
            if matches!(prev_word(content, start), Some("import" | "export"))
                || matches!(prev_non_space(content, start), Some((_, '{' | ',' | '*')))
            {
                return Some((TokenKind::Keyword, false, false));
            }
            let next = next_index?;
            let name_end = next_ident_after(content, next)?;
            let after_name = next_non_space(content, name_end);
            if after_name.is_none() || matches!(after_name, Some((_, '=')) | Some((_, '<'))) {
                return Some((TokenKind::Keyword, false, true));
            }
            None
        }
        "namespace" | "module" => {
            if !at_statement_start(content, start) {
                return None;
            }
            let (_, ch) = next_non_space(content, end)?;
            if is_ident_start(ch) || ch == '"' || ch == '\'' {
                return Some((TokenKind::Keyword, false, true));
            }
            None
        }
        "declare" => {
            if !at_statement_start(content, start) {
                return None;
            }
            let (_, ch) = next_non_space(content, end)?;
            if is_ident_start(ch) {
                return Some((TokenKind::Keyword, false, false));
            }
            None
        }
        "implements" | "readonly" | "public" | "private" | "protected" | "abstract"
        | "override" | "accessor" | "keyof" | "infer" => {
            if modifier_position(content, end) {
                return Some((TokenKind::Keyword, false, false));
            }
            None
        }
        "asserts" | "satisfies" | "is" => {
            let next = next_index?;
            let ch = char_at(content, next)?;
            if is_ident_start(ch) && prev_non_space(content, start).is_some() {
                return Some((TokenKind::Keyword, false, false));
            }
            None
        }
        _ => None,
    }
}

fn is_js_strict_keyword(word: &str) -> bool {
    matches!(
        word,
        "await"
            | "break"
            | "case"
            | "catch"
            | "class"
            | "const"
            | "continue"
            | "debugger"
            | "default"
            | "delete"
            | "do"
            | "else"
            | "export"
            | "extends"
            | "finally"
            | "for"
            | "function"
            | "if"
            | "import"
            | "in"
            | "instanceof"
            | "let"
            | "new"
            | "return"
            | "super"
            | "switch"
            | "this"
            | "throw"
            | "try"
            | "typeof"
            | "var"
            | "void"
            | "while"
            | "with"
            | "yield"
    )
}

fn is_ts_primitive(word: &str) -> bool {
    matches!(
        word,
        "string"
            | "number"
            | "boolean"
            | "any"
            | "never"
            | "unknown"
            | "void"
            | "object"
            | "bigint"
            | "symbol"
    )
}

fn is_js_punctuation(ch: char) -> bool {
    matches!(
        ch,
        '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | ':' | '.' | '?'
    )
}

fn is_js_operator(ch: char) -> bool {
    matches!(
        ch,
        '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^' | '!' | '~' | '=' | '<' | '>' | '@' | '#'
    )
}
