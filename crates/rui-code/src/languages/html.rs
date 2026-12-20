use crate::TokenKind;
use crate::lex::{
    Emitter, LineLexer, State, advance_char, boxed, byte_at, char_at, is_ident_continue,
    is_ident_start,
};

pub(crate) fn lexer() -> Box<dyn LineLexer> {
    boxed(HtmlState { mode: Mode::Normal })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    Comment,
    Tag { name_done: bool },
}

#[derive(Clone)]
struct HtmlState {
    mode: Mode,
}

impl State for HtmlState {
    fn lex(&mut self, content: &str, out: &mut Emitter<'_>) {
        let len = content.len();
        let mut i = 0;
        while i < len {
            match self.mode {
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
                    self.mode = Mode::Tag { name_done: false };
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
                if !c.is_whitespace() {
                    break;
                }
                j += c.len_utf8();
            }
            out.push(start, j, TokenKind::Plain);
            return j;
        }
        if ch == '/' && byte_at(content, start + 1) == Some(b'>') {
            out.push(start, start + 2, TokenKind::Punctuation);
            self.mode = Mode::Normal;
            return start + 2;
        }
        if ch == '>' {
            out.push(start, start + 1, TokenKind::Punctuation);
            self.mode = Mode::Normal;
            return start + 1;
        }
        if ch == '=' {
            out.push(start, start + 1, TokenKind::Operator);
            return start + 1;
        }
        if ch == '"' || ch == '\'' {
            let mut j = start + 1;
            while j < len {
                let Some(c) = char_at(content, j) else {
                    break;
                };
                if c == ch {
                    j += 1;
                    break;
                }
                j += c.len_utf8();
            }
            out.push(start, j, TokenKind::String);
            return j;
        }
        if is_ident_start(ch) || ch == '-' || ch == ':' || ch == '@' {
            let mut j = start;
            while let Some(c) = char_at(content, j) {
                if is_ident_continue(c) || matches!(c, '-' | ':' | '.' | '@') {
                    j += c.len_utf8();
                } else {
                    break;
                }
            }
            let name_done = matches!(self.mode, Mode::Tag { name_done: true });
            if !name_done {
                out.push(start, j, TokenKind::Tag);
                if let Mode::Tag { name_done } = &mut self.mode {
                    *name_done = true;
                }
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
