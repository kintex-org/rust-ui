use crate::TokenKind;
use crate::lex::{
    Emitter, LineLexer, State, advance_char, boxed, byte_at, char_at, count_work, is_ident_start,
    scan_ident, scan_number,
};

pub(crate) fn lexer() -> Box<dyn LineLexer> {
    boxed(YamlState { mode: Mode::Normal })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    BlockScalar { parent_indent: usize },
    DoubleQuoted,
    SingleQuoted,
}

#[derive(Clone)]
struct YamlState {
    mode: Mode,
}

impl State for YamlState {
    fn lex(&mut self, content: &str, out: &mut Emitter<'_>) {
        let len = content.len();
        match self.mode {
            Mode::BlockScalar { parent_indent } => {
                let blank = content.chars().all(|c| c == ' ' || c == '\t');
                if blank {
                    out.push(0, len, TokenKind::String);
                    return;
                }
                if leading_spaces(content) > parent_indent {
                    out.push(0, len, TokenKind::String);
                    return;
                }
                self.mode = Mode::Normal;
            }
            Mode::DoubleQuoted => {
                let (end, closed) = scan_yaml_quote_body(content, 0, '"');
                out.push(0, end, TokenKind::String);
                if closed {
                    self.mode = Mode::Normal;
                    if end < len {
                        self.lex_normal(content, end, out);
                    }
                }
                return;
            }
            Mode::SingleQuoted => {
                let (end, closed) = scan_yaml_quote_body(content, 0, '\'');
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

impl YamlState {
    fn lex_normal(&mut self, content: &str, start: usize, out: &mut Emitter<'_>) {
        let len = content.len();
        let mut i = start;
        let mut leading = start == 0;
        let mut expect_key = start == 0;
        let mut at_value_start = false;
        let mut in_plain = false;
        let mut key_column: Option<usize> = None;
        let mut flow_depth: u32 = 0;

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

            let prev_ws =
                i == 0 || char_at(content, i.saturating_sub(1)).is_some_and(|c| c.is_whitespace());
            if ch == '#' && prev_ws {
                out.push(i, len, TokenKind::Comment);
                break;
            }

            if in_plain {
                let start_plain = i;
                let mut j = i;
                while j < len {
                    count_work(1);
                    let Some(c) = char_at(content, j) else {
                        break;
                    };
                    if c == '#'
                        && (j == 0 || char_at(content, j - 1).is_some_and(|p| p.is_whitespace()))
                    {
                        break;
                    }
                    if flow_depth > 0 && matches!(c, ',' | '}' | ']') {
                        break;
                    }
                    j += c.len_utf8();
                }
                if j > start_plain {
                    out.push(start_plain, j, TokenKind::Plain);
                }
                i = j;
                if i == start_plain
                    || (i < len
                        && flow_depth > 0
                        && matches!(char_at(content, i), Some(',' | '}' | ']')))
                {
                    in_plain = false;
                }
                continue;
            }

            if leading
                && ch == '-'
                && matches!(char_at(content, i + 1), Some(' ') | Some('\t') | None)
            {
                out.push(i, i + 1, TokenKind::Punctuation);
                i += 1;
                expect_key = true;
                continue;
            }

            if leading
                && (content[i..].starts_with("---") || content[i..].starts_with("..."))
                && content
                    .get(i + 3..)
                    .is_none_or(|rest| rest.chars().all(|c| c.is_whitespace()))
            {
                out.push(i, i + 3, TokenKind::Punctuation);
                i += 3;
                expect_key = false;
                continue;
            }

            if expect_key && leading && (ch == '&' || ch == '!') {
                let end = if ch == '&' {
                    scan_yaml_anchor(content, i)
                } else {
                    scan_yaml_tag(content, i)
                };
                let mut after = end;
                while let Some(c) = char_at(content, after) {
                    if c == ' ' || c == '\t' {
                        after += c.len_utf8();
                    } else {
                        break;
                    }
                }
                if find_key_colon(content, after).is_some() {
                    out.push(i, end, TokenKind::Attribute);
                    i = end;
                    continue;
                }
            }

            if expect_key && leading {
                if let Some(colon) = find_key_colon(content, i) {
                    key_column = Some(i);
                    let mut key_end = colon;
                    while key_end > i
                        && matches!(char_at(content, key_end - 1), Some(' ') | Some('\t'))
                    {
                        key_end -= 1;
                    }
                    out.push(i, key_end, TokenKind::Property);
                    out.push(key_end, colon, TokenKind::Plain);
                    out.push(colon, colon + 1, TokenKind::Punctuation);
                    i = colon + 1;
                    expect_key = false;
                    leading = false;
                    at_value_start = true;
                    continue;
                }
                expect_key = false;
                at_value_start = true;
            }
            leading = false;

            if at_value_start {
                if ch == '"' || ch == '\'' {
                    let (end, closed) = scan_yaml_quote_body(content, i + 1, ch);
                    out.push(i, end, TokenKind::String);
                    if !closed {
                        self.mode = if ch == '"' {
                            Mode::DoubleQuoted
                        } else {
                            Mode::SingleQuoted
                        };
                    }
                    i = end;
                    at_value_start = false;
                    in_plain = false;
                    continue;
                }
                if ch == '|' || ch == '>' {
                    let mut end = i;
                    while let Some(c) = char_at(content, end) {
                        count_work(1);
                        if matches!(c, '|' | '>' | '+' | '-') || c.is_ascii_digit() {
                            end += c.len_utf8();
                        } else {
                            break;
                        }
                    }
                    out.push(i, end, TokenKind::Operator);
                    self.mode = Mode::BlockScalar {
                        parent_indent: key_column.unwrap_or_else(|| leading_spaces(content)),
                    };
                    i = end;
                    if i < len {
                        let rest = &content[i..];
                        if rest.trim_start().starts_with('#') {
                            out.push(i, len, TokenKind::Comment);
                        } else {
                            out.push(i, len, TokenKind::Plain);
                        }
                    }
                    break;
                }
                if ch == '&' {
                    let end = scan_yaml_anchor(content, i);
                    out.push(i, end, TokenKind::Attribute);
                    i = end;
                    at_value_start = true;
                    in_plain = false;
                    continue;
                }
                if ch == '!' {
                    let end = scan_yaml_tag(content, i);
                    out.push(i, end, TokenKind::Attribute);
                    i = end;
                    at_value_start = true;
                    in_plain = false;
                    continue;
                }
                if ch == '*' {
                    let end = scan_ident(content, i + 1);
                    let end = if end > i + 1 { end } else { i + 1 };
                    out.push(i, end, TokenKind::Constant);
                    i = end;
                    at_value_start = false;
                    in_plain = true;
                    continue;
                }
                if ch == '~' {
                    out.push(i, i + 1, TokenKind::Constant);
                    i += 1;
                    at_value_start = false;
                    in_plain = true;
                    continue;
                }
                if ch == '-' && byte_at(content, i + 1).is_some_and(|b| b.is_ascii_digit()) {
                    let end = scan_number(content, i + 1);
                    out.push(i, end, TokenKind::Number);
                    i = end;
                    at_value_start = false;
                    in_plain = true;
                    continue;
                }
                if ch.is_ascii_digit() {
                    let end = scan_number(content, i);
                    out.push(i, end, TokenKind::Number);
                    i = end;
                    at_value_start = false;
                    in_plain = true;
                    continue;
                }
                if is_ident_start(ch) {
                    let end = scan_ident(content, i);
                    let word = &content[i..end];
                    let lower = word.to_ascii_lowercase();
                    if content[end..].trim_start().starts_with(':') {
                        out.push(i, end, TokenKind::Plain);
                        i = end;
                        at_value_start = false;
                        continue;
                    }
                    if matches!(
                        lower.as_str(),
                        "true" | "false" | "null" | "yes" | "no" | "on" | "off"
                    ) {
                        out.push(i, end, TokenKind::Constant);
                    } else {
                        out.push(i, end, TokenKind::Plain);
                    }
                    i = end;
                    at_value_start = false;
                    in_plain = true;
                    continue;
                }
                if matches!(ch, '{' | '[' | ']' | '}' | ',') {
                    out.push(i, i + 1, TokenKind::Punctuation);
                    match ch {
                        '{' | '[' => flow_depth = flow_depth.saturating_add(1),
                        '}' | ']' => flow_depth = flow_depth.saturating_sub(1),
                        _ => {}
                    }
                    at_value_start = matches!(ch, '[' | ',');
                    i += 1;
                    continue;
                }
                at_value_start = false;
                in_plain = true;
                continue;
            }

            if ch == '"' || ch == '\'' {
                out.push(i, i + ch.len_utf8(), TokenKind::Plain);
                i += ch.len_utf8();
                continue;
            }

            if ch == '&' {
                let mut end = scan_ident(content, i + 1);
                if end == i + 1 {
                    end = i + 1;
                }
                out.push(i, end, TokenKind::Attribute);
                i = end;
                continue;
            }
            if ch == '!' {
                let mut end = i + 1;
                while let Some(c) = char_at(content, end) {
                    count_work(1);
                    if c.is_alphanumeric() || matches!(c, '!' | ':' | '.' | '-') {
                        end += c.len_utf8();
                    } else {
                        break;
                    }
                }
                out.push(i, end, TokenKind::Attribute);
                i = end;
                continue;
            }
            if ch == '*' {
                let end = scan_ident(content, i + 1);
                let end = if end > i + 1 { end } else { i + 1 };
                out.push(i, end, TokenKind::Constant);
                i = end;
                continue;
            }

            if ch == '~' {
                out.push(i, i + 1, TokenKind::Constant);
                i += 1;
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
                let mut j = i;
                while let Some(c) = char_at(content, j) {
                    count_work(1);
                    if c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/') {
                        j += c.len_utf8();
                    } else {
                        break;
                    }
                }
                let word = &content[i..j];
                let lower = word.to_ascii_lowercase();
                let kind = if matches!(
                    lower.as_str(),
                    "true" | "false" | "null" | "yes" | "no" | "on" | "off"
                ) {
                    TokenKind::Constant
                } else {
                    TokenKind::Plain
                };
                out.push(i, j, kind);
                i = j;
                continue;
            }

            if matches!(ch, '{' | '}' | '[' | ']' | ',' | ':' | '?') {
                out.push(i, i + 1, TokenKind::Punctuation);
                match ch {
                    '{' | '[' => flow_depth = flow_depth.saturating_add(1),
                    '}' | ']' => flow_depth = flow_depth.saturating_sub(1),
                    _ => {}
                }
                if matches!(ch, '{' | '[' | ',' | ':') {
                    at_value_start = true;
                }
            } else if matches!(ch, '=' | '+' | '%' | '@') {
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

fn scan_yaml_anchor(content: &str, i: usize) -> usize {
    let end = scan_ident(content, i + 1);
    if end > i + 1 { end } else { i + 1 }
}

fn scan_yaml_tag(content: &str, i: usize) -> usize {
    let mut end = i + 1;
    while let Some(c) = char_at(content, end) {
        count_work(1);
        if c.is_alphanumeric() || matches!(c, '!' | ':' | '.' | '-') {
            end += c.len_utf8();
        } else {
            break;
        }
    }
    end
}

fn leading_spaces(content: &str) -> usize {
    content
        .bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count()
}

fn scan_yaml_quote_body(content: &str, start: usize, quote: char) -> (usize, bool) {
    let len = content.len();
    let mut i = start.min(len);
    while i < len {
        count_work(1);
        let Some(ch) = char_at(content, i) else {
            break;
        };
        if quote == '"' && ch == '\\' {
            if i + 1 >= len {
                return (len, false);
            }
            i += 1 + char_at(content, i + 1).map_or(1, char::len_utf8);
            continue;
        }
        if quote == '\'' && ch == '\'' {
            if byte_at(content, i + 1) == Some(b'\'') {
                i += 2;
                continue;
            }
            return (i + 1, true);
        }
        if ch == quote {
            return (i + 1, true);
        }
        i += ch.len_utf8();
    }
    (len, false)
}

fn find_key_colon(content: &str, start: usize) -> Option<usize> {
    let len = content.len();
    let mut i = start;
    let mut quote: Option<char> = None;
    while i < len {
        count_work(1);
        let ch = char_at(content, i)?;
        if let Some(q) = quote {
            if q == '"' && ch == '\\' {
                i += 1 + char_at(content, i + 1).map_or(1, char::len_utf8);
                continue;
            }
            if ch == q {
                if q == '\'' && byte_at(content, i + 1) == Some(b'\'') {
                    i += 2;
                    continue;
                }
                quote = None;
            }
            i += ch.len_utf8();
            continue;
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch);
            i += ch.len_utf8();
            continue;
        }
        if ch == ':' && matches!(char_at(content, i + 1), Some(' ') | Some('\t') | None) {
            return Some(i);
        }
        if ch == '#' && i > start {
            return None;
        }
        if matches!(
            ch,
            '{' | '}' | '[' | ']' | ',' | '&' | '!' | '|' | '>' | '%'
        ) {
            return None;
        }
        i += ch.len_utf8();
    }
    None
}
