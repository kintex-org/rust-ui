use crate::TokenKind;
use crate::lex::{
    Emitter, LineLexer, State, advance_char, boxed, byte_at, char_at, is_ident_continue,
    is_ident_start, is_upper_snake, next_non_space, prev_non_space, scan_escaped_string,
    scan_ident, scan_number, starts_uppercase,
};

pub(crate) fn lexer(typescript: bool) -> Box<dyn LineLexer> {
    boxed(JsState {
        typescript,
        frames: Vec::new(),
        block_comment: false,
        regex_ok: true,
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
}

#[derive(Clone)]
struct JsState {
    typescript: bool,
    frames: Vec<Frame>,
    block_comment: bool,
    regex_ok: bool,
    expect_fn: bool,
    expect_type: bool,
}

impl State for JsState {
    fn lex(&mut self, content: &str, out: &mut Emitter<'_>) {
        let len = content.len();
        let mut i = 0;
        while i < len {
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
                Some(Frame::Expr { .. }) | None => {}
            }

            let Some(ch) = char_at(content, i) else {
                break;
            };

            if ch.is_whitespace() {
                let start = i;
                let mut j = i;
                while let Some(c) = char_at(content, j) {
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
                let (end, _closed) = scan_escaped_string(content, i, ch);
                out.push(i, end, TokenKind::String);
                i = end;
                self.regex_ok = false;
                continue;
            }

            if ch == '`' {
                out.push(i, i + 1, TokenKind::String);
                self.frames.push(Frame::Template);
                self.regex_ok = false;
                i += 1;
                continue;
            }

            if ch == '/' {
                let next = byte_at(content, i + 1);
                if self.regex_ok && next != Some(b'=') {
                    let (end, closed) = scan_regex(content, i);
                    if closed {
                        out.push(i, end, TokenKind::Regexp);
                        i = end;
                        self.regex_ok = false;
                        continue;
                    }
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
                let next = char_at(content, i + 1);
                let looks_like_jsx =
                    self.regex_ok && next.is_some_and(|c| c == '>' || is_ident_start(c));
                if looks_like_jsx {
                    out.push(i, i + 1, TokenKind::Punctuation);
                    self.frames.push(Frame::JsxTag {
                        closing: false,
                        name_done: false,
                    });
                    self.regex_ok = false;
                    i += 1;
                    continue;
                }
                out.push(i, i + 1, TokenKind::Operator);
                i += 1;
                self.regex_ok = true;
                continue;
            }

            if ch == '@' {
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

                if matches!(word, "true" | "false" | "null" | "undefined") {
                    out.push(start, end, TokenKind::Constant);
                    self.regex_ok = false;
                    self.expect_fn = false;
                    self.expect_type = false;
                    continue;
                }
                if is_js_primitive(word) {
                    out.push(start, end, TokenKind::Type);
                    self.regex_ok = false;
                    self.expect_fn = false;
                    self.expect_type = false;
                    continue;
                }
                if is_js_keyword(word, self.typescript) {
                    out.push(start, end, TokenKind::Keyword);
                    if word == "function" || word == "get" || word == "set" {
                        self.expect_fn = true;
                        self.expect_type = false;
                    } else if matches!(
                        word,
                        "class" | "interface" | "enum" | "namespace" | "module" | "type"
                    ) {
                        self.expect_type = true;
                        self.expect_fn = false;
                    }
                    self.regex_ok = !matches!(word, "this" | "super");
                    continue;
                }

                if self.expect_fn {
                    self.expect_fn = false;
                    self.expect_type = false;
                    out.push(start, end, TokenKind::Function);
                    self.regex_ok = false;
                    continue;
                }
                if self.expect_type {
                    self.expect_type = false;
                    self.expect_fn = false;
                    out.push(start, end, TokenKind::Type);
                    self.regex_ok = false;
                    continue;
                }

                let next = next_non_space(content, end).map(|(_, c)| c);
                let prev = prev_non_space(content, start).map(|(_, c)| c);
                if next == Some('(') {
                    out.push(start, end, TokenKind::Function);
                } else if prev == Some('.')
                    || (next == Some(':') && prev.is_none_or(|c| c == '{' || c == ','))
                {
                    out.push(start, end, TokenKind::Property);
                } else if is_upper_snake(word) {
                    out.push(start, end, TokenKind::Constant);
                } else if starts_uppercase(word) {
                    out.push(start, end, TokenKind::Type);
                } else {
                    out.push(start, end, TokenKind::Plain);
                }
                self.regex_ok = false;
                continue;
            }

            if ch.is_ascii_digit() {
                let end = scan_number(content, i);
                out.push(i, end, TokenKind::Number);
                i = end;
                self.regex_ok = false;
                continue;
            }

            if ch == '.' && byte_at(content, i + 1).is_some_and(|b| b.is_ascii_digit()) {
                let end = scan_number(content, i + 1);
                out.push(i, end, TokenKind::Number);
                i = end;
                self.regex_ok = false;
                continue;
            }

            if ch == '{' {
                if let Some(Frame::Expr { braces, .. }) = self.frames.last_mut() {
                    *braces = braces.saturating_add(1);
                }
                out.push(i, i + 1, TokenKind::Punctuation);
                i += 1;
                self.regex_ok = true;
                continue;
            }

            if ch == '}' {
                let closes = matches!(self.frames.last(), Some(Frame::Expr { braces: 0, .. }));
                if let Some(Frame::Expr { braces, .. }) = self.frames.last_mut()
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
        self.frames.push(Frame::Expr { braces: 0 });
        self.regex_ok = true;
        j + 2
    }

    fn lex_jsx_child(&mut self, content: &str, start: usize, out: &mut Emitter<'_>) -> usize {
        let len = content.len();
        let ch = char_at(content, start);
        if ch == Some('{') {
            out.push(start, start + 1, TokenKind::Punctuation);
            self.frames.push(Frame::Expr { braces: 0 });
            self.regex_ok = true;
            return start + 1;
        }
        if ch == Some('<') {
            let next = char_at(content, start + 1);
            if next == Some('/') {
                out.push(start, start + 2, TokenKind::Punctuation);
                self.frames.push(Frame::JsxTag {
                    closing: true,
                    name_done: false,
                });
                self.regex_ok = false;
                return start + 2;
            }
            if next.is_some_and(|c| c == '>' || is_ident_start(c)) {
                out.push(start, start + 1, TokenKind::Punctuation);
                self.frames.push(Frame::JsxTag {
                    closing: false,
                    name_done: false,
                });
                self.regex_ok = false;
                return start + 1;
            }
            let end = advance_char(content, start);
            out.push(start, end, TokenKind::Plain);
            return end;
        }
        let mut j = start;
        while j < len {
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
            } else {
                self.frames.push(Frame::JsxElement);
            }
            self.regex_ok = false;
            return start + 1;
        }
        if ch == '{' {
            out.push(start, start + 1, TokenKind::Punctuation);
            self.frames.push(Frame::Expr { braces: 0 });
            self.regex_ok = true;
            return start + 1;
        }
        if ch == '"' || ch == '\'' {
            let (end, _closed) = scan_escaped_string(content, start, ch);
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
                if is_ident_continue(c) || c == '-' || c == ':' || c == '.' {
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
}

fn find_block_comment_end(content: &str, start: usize) -> Option<usize> {
    let bytes = content.as_bytes();
    let mut i = start;
    while i < bytes.len() {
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
        } else if ch == '/' && in_class {
            // A slash inside a character class does not end the regex.
        }
        i += ch.len_utf8();
    }
    (len, false)
}

fn is_js_primitive(word: &str) -> bool {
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

fn is_js_keyword(word: &str, typescript: bool) -> bool {
    if matches!(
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
            | "of"
            | "return"
            | "super"
            | "switch"
            | "this"
            | "throw"
            | "try"
            | "typeof"
            | "var"
            | "while"
            | "with"
            | "yield"
            | "async"
            | "from"
            | "as"
            | "get"
            | "set"
            | "static"
    ) {
        return true;
    }
    typescript
        && matches!(
            word,
            "interface"
                | "type"
                | "enum"
                | "namespace"
                | "module"
                | "declare"
                | "abstract"
                | "implements"
                | "private"
                | "protected"
                | "public"
                | "readonly"
                | "override"
                | "satisfies"
                | "keyof"
                | "infer"
                | "is"
                | "asserts"
                | "accessor"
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
