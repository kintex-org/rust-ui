use crate::TokenKind;
use crate::lex::{
    Emitter, LineLexer, State, advance_char, boxed, byte_at, char_at, count_work,
    is_ident_continue, is_ident_start,
};

pub(crate) fn lexer() -> Box<dyn LineLexer> {
    boxed(HtmlState { mode: Mode::Normal })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RawKind {
    Script,
    Style,
}

enum Mode {
    Normal,
    Comment,
    Tag {
        closing: bool,
        name_done: bool,
        raw: Option<RawKind>,
    },
    TagString {
        quote: char,
        closing: bool,
        raw: Option<RawKind>,
    },
    Raw {
        kind: RawKind,
        nested: Box<dyn LineLexer>,
    },
}

struct HtmlState {
    mode: Mode,
}

impl Clone for HtmlState {
    fn clone(&self) -> Self {
        let mode = match &self.mode {
            Mode::Normal => Mode::Normal,
            Mode::Comment => Mode::Comment,
            Mode::Tag {
                closing,
                name_done,
                raw,
            } => Mode::Tag {
                closing: *closing,
                name_done: *name_done,
                raw: *raw,
            },
            Mode::TagString {
                quote,
                closing,
                raw,
            } => Mode::TagString {
                quote: *quote,
                closing: *closing,
                raw: *raw,
            },
            Mode::Raw { kind, nested } => Mode::Raw {
                kind: *kind,
                nested: nested.box_clone(),
            },
        };
        Self { mode }
    }
}

fn raw_script_lexer() -> Box<dyn LineLexer> {
    #[cfg(any(feature = "javascript", feature = "typescript"))]
    {
        crate::languages::js::lexer(false)
    }
    #[cfg(not(any(feature = "javascript", feature = "typescript")))]
    {
        boxed(crate::languages::PlainState)
    }
}

fn raw_style_lexer() -> Box<dyn LineLexer> {
    #[cfg(feature = "css")]
    {
        crate::languages::css::lexer()
    }
    #[cfg(not(feature = "css"))]
    {
        boxed(crate::languages::PlainState)
    }
}

fn raw_nested(kind: RawKind) -> Box<dyn LineLexer> {
    match kind {
        RawKind::Script => raw_script_lexer(),
        RawKind::Style => raw_style_lexer(),
    }
}

impl State for HtmlState {
    fn lex(&mut self, content: &str, out: &mut Emitter<'_>) {
        let len = content.len();
        let mut i = 0;
        while i < len {
            count_work(1);
            match &mut self.mode {
                Mode::Comment => {
                    let start = i;
                    if let Some(pos) = content[i..].find("-->") {
                        let end = i + pos + 3;
                        out.push(start, end, TokenKind::Comment);
                        self.mode = Mode::Normal;
                        i = end;
                    } else {
                        out.push(start, len, TokenKind::Comment);
                        break;
                    }
                    continue;
                }
                Mode::Tag { .. } => {
                    i = self.lex_tag(content, i, out);
                    continue;
                }
                Mode::TagString { quote, .. } => {
                    let quote = *quote;
                    let start = i;
                    let (end, closed) = scan_tag_string(content, start, quote);
                    out.push(start, end, TokenKind::String);
                    if closed {
                        let (closing, raw) = match &self.mode {
                            Mode::TagString { closing, raw, .. } => (*closing, *raw),
                            _ => (false, None),
                        };
                        self.mode = Mode::Tag {
                            closing,
                            name_done: true,
                            raw,
                        };
                        i = end;
                    } else {
                        break;
                    }
                    continue;
                }
                Mode::Raw { kind, nested } => {
                    let kind = *kind;
                    if let Some(pos) = find_raw_close(content, i, kind) {
                        if i < pos {
                            lex_nested(nested, content, i, pos, out);
                        }
                        self.mode = Mode::Normal;
                        i = pos;
                        continue;
                    }
                    lex_nested(nested, content, i, len, out);
                    break;
                }
                Mode::Normal => {}
            }

            let Some(ch) = char_at(content, i) else {
                break;
            };
            if ch == '<' {
                if content[i..].starts_with("<!--") {
                    let start = i;
                    if let Some(pos) = content[i + 4..].find("-->") {
                        let end = i + 4 + pos + 3;
                        out.push(start, end, TokenKind::Comment);
                        i = end;
                    } else {
                        out.push(start, len, TokenKind::Comment);
                        self.mode = Mode::Comment;
                        break;
                    }
                    continue;
                }
                if content[i..].starts_with("<!") || content[i..].starts_with("<?") {
                    let start = i;
                    let mut j = i + 2;
                    while j < len {
                        count_work(1);
                        if byte_at(content, j) == Some(b'>') {
                            j += 1;
                            break;
                        }
                        j = advance_char(content, j);
                    }
                    out.push(start, j, TokenKind::Keyword);
                    i = j;
                    continue;
                }
                let next = char_at(content, i + 1);
                if next == Some('/') || next.is_some_and(is_ident_start) {
                    out.push(i, i + 1, TokenKind::Punctuation);
                    self.mode = Mode::Tag {
                        closing: next == Some('/'),
                        name_done: false,
                        raw: None,
                    };
                    i += 1;
                    continue;
                }
                out.push(i, i + 1, TokenKind::Plain);
                i += 1;
                continue;
            }
            if ch == '&' {
                let mut j = i + 1;
                let mut found = false;
                while j < len {
                    count_work(1);
                    let Some(c) = char_at(content, j) else {
                        break;
                    };
                    if c == ';' {
                        j += 1;
                        found = true;
                        break;
                    }
                    if c.is_alphanumeric() || c == '#' || c == ':' || c == '-' {
                        j += c.len_utf8();
                    } else {
                        break;
                    }
                }
                if found {
                    out.push(i, j, TokenKind::Constant);
                    i = j;
                } else {
                    out.push(i, i + 1, TokenKind::Plain);
                    i += 1;
                }
                continue;
            }
            let start = i;
            let mut j = i;
            while let Some(c) = char_at(content, j) {
                count_work(1);
                if c == '<' || c == '&' {
                    break;
                }
                j += c.len_utf8();
            }
            if j == start {
                j = advance_char(content, start);
            }
            out.push(start, j, TokenKind::Plain);
            i = j;
        }
    }
}

impl HtmlState {
    fn lex_tag(&mut self, content: &str, start: usize, out: &mut Emitter<'_>) -> usize {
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
        let (closing, name_done, raw) = match &self.mode {
            Mode::Tag {
                closing,
                name_done,
                raw,
                ..
            } => (*closing, *name_done, *raw),
            _ => (false, false, None),
        };
        if ch == '/' && byte_at(content, start + 1) == Some(b'>') {
            out.push(start, start + 2, TokenKind::Punctuation);
            self.mode = Mode::Normal;
            return start + 2;
        }
        if ch == '>' {
            out.push(start, start + 1, TokenKind::Punctuation);
            if closing {
                self.mode = Mode::Normal;
            } else if let Some(raw_kind) = raw {
                self.mode = Mode::Raw {
                    kind: raw_kind,
                    nested: raw_nested(raw_kind),
                };
            } else {
                self.mode = Mode::Normal;
            }
            return start + 1;
        }
        if ch == '=' {
            out.push(start, start + 1, TokenKind::Operator);
            return start + 1;
        }
        if ch == '"' || ch == '\'' {
            let (end, closed) = scan_tag_string(content, start + 1, ch);
            out.push(start, end, TokenKind::String);
            if !closed {
                self.mode = Mode::TagString {
                    quote: ch,
                    closing,
                    raw,
                };
            }
            return end;
        }
        if is_ident_start(ch) || ch == '-' || ch == ':' || ch == '@' {
            let mut j = start;
            while let Some(c) = char_at(content, j) {
                count_work(1);
                if is_ident_continue(c) || matches!(c, '-' | ':' | '.' | '@') {
                    j += c.len_utf8();
                } else {
                    break;
                }
            }
            if !name_done {
                out.push(start, j, TokenKind::Tag);
                let raw = if closing {
                    None
                } else if content[start..j].eq_ignore_ascii_case("script") {
                    Some(RawKind::Script)
                } else if content[start..j].eq_ignore_ascii_case("style") {
                    Some(RawKind::Style)
                } else {
                    None
                };
                self.mode = Mode::Tag {
                    closing,
                    name_done: true,
                    raw,
                };
            } else {
                out.push(start, j, TokenKind::Attribute);
            }
            return j;
        }
        let end = advance_char(content, start);
        out.push(start, end, TokenKind::Punctuation);
        end
    }
}

fn scan_tag_string(content: &str, start: usize, quote: char) -> (usize, bool) {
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

fn lex_nested(
    nested: &mut Box<dyn LineLexer>,
    content: &str,
    start: usize,
    end: usize,
    out: &mut Emitter<'_>,
) {
    if start >= end {
        return;
    }
    let mut tokens = Vec::new();
    nested.lex_line(&content[start..end], out.base() + start, &mut tokens);
    out.extend_tokens(&tokens);
}

fn find_raw_close(content: &str, start: usize, kind: RawKind) -> Option<usize> {
    let name: &[u8] = match kind {
        RawKind::Script => b"script",
        RawKind::Style => b"style",
    };
    let bytes = content.as_bytes();
    let len = bytes.len();
    let mut i = start;
    while i + 2 + name.len() <= len {
        count_work(1);
        if bytes[i] == b'<' && bytes[i + 1] == b'/' {
            let candidate = &bytes[i + 2..i + 2 + name.len()];
            if candidate.eq_ignore_ascii_case(name) {
                let after = i + 2 + name.len();
                if after >= len
                    || matches!(bytes[after], b'>' | b'/' | b' ' | b'\t' | b'\r' | b'\n')
                {
                    return Some(i);
                }
            }
        }
        i += 1;
    }
    None
}
