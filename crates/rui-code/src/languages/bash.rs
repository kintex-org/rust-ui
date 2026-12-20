use crate::TokenKind;
use crate::lex::{
    Emitter, LineLexer, State, advance_char, boxed, byte_at, char_at, count_work, is_ident_start,
    is_upper_snake, scan_number,
};

pub(crate) const MAX_HEREDOCS: usize = 256;

pub(crate) fn lexer() -> Box<dyn LineLexer> {
    boxed(BashState {
        mode: Mode::Normal,
        heredocs: Vec::new(),
        expect_fn: false,
        cmd_pos: true,
        in_keyword_ok: false,
        assignment_pending: false,
        arith_depth: 0,
        continue_line: false,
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
    cmd_pos: bool,
    in_keyword_ok: bool,
    assignment_pending: bool,
    arith_depth: u32,
    continue_line: bool,
}

impl BashState {
    fn clear_expect(&mut self) {
        self.expect_fn = false;
    }

    fn consume_word(&mut self) {
        if self.assignment_pending {
            self.assignment_pending = false;
        } else if self.cmd_pos {
            self.cmd_pos = false;
        }
    }
}

impl State for BashState {
    fn clone_cost(&self) -> u64 {
        self.heredocs.len() as u64
    }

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
                let (end, closed) = self.lex_double_content(content, 0, out);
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

        if !self.continue_line {
            self.cmd_pos = true;
        }
        self.continue_line = false;
        self.lex_normal(content, 0, out);
    }
}

impl BashState {
    fn lex_normal(&mut self, content: &str, start: usize, out: &mut Emitter<'_>) {
        let len = content.len();
        let mut i = start;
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
            if ch == '#' {
                let at_word_start = i == 0
                    || char_at(content, i - 1).is_some_and(|c| {
                        c.is_whitespace() || matches!(c, ';' | '|' | '&' | '(' | ')' | '<' | '>')
                    });
                if at_word_start {
                    out.push(i, len, TokenKind::Comment);
                    break;
                }
            }
            if ch == '$' && byte_at(content, i + 1) == Some(b'\'') {
                self.clear_expect();
                let (end, _closed) = scan_shell_quote(content, i + 1, '\'', true);
                out.push(i, end, TokenKind::String);
                self.consume_word();
                i = end;
                continue;
            }
            if ch == '\'' {
                self.clear_expect();
                let (end, closed) = scan_shell_quote_body(content, i + 1, '\'', false);
                out.push(i, end, TokenKind::String);
                self.consume_word();
                if closed {
                    i = end;
                    continue;
                }
                self.mode = Mode::Single;
                return;
            }
            if ch == '"' {
                self.clear_expect();
                out.push(i, i + 1, TokenKind::String);
                let (end, closed) = self.lex_double_content(content, i + 1, out);
                self.consume_word();
                if closed {
                    i = end;
                    continue;
                }
                self.mode = Mode::Double;
                return;
            }
            if ch == '`' {
                self.clear_expect();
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
                out.push(i, j, TokenKind::String);
                self.consume_word();
                i = j;
                continue;
            }
            if ch == '$' {
                self.clear_expect();
                let end = scan_shell_variable(content, i);
                out.push(i, end, TokenKind::Variable);
                if !(byte_at(content, i + 1) == Some(b'(') && byte_at(content, i + 2) == Some(b'('))
                {
                    self.consume_word();
                } else {
                    self.assignment_pending = false;
                }
                i = end;
                continue;
            }
            if ch == '<' && byte_at(content, i + 1) == Some(b'<') && self.arith_depth == 0 {
                if byte_at(content, i + 2) == Some(b'<') {
                    self.clear_expect();
                    out.push(i, i + 3, TokenKind::Operator);
                    self.consume_word();
                    i += 3;
                    continue;
                }
                self.clear_expect();
                let mut j = i + 2;
                let strip_tabs = byte_at(content, j) == Some(b'-');
                if strip_tabs {
                    j += 1;
                }
                out.push(i, j, TokenKind::Operator);
                while let Some(c) = char_at(content, j) {
                    count_work(1);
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
                        count_work(1);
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
                if !delimiter.is_empty() && self.heredocs.len() < MAX_HEREDOCS {
                    self.heredocs.push(Heredoc {
                        delimiter,
                        strip_tabs,
                    });
                }
                i = j;
                continue;
            }
            if ch == '\\' {
                self.clear_expect();
                if i + 1 < len {
                    let next = i + 1 + char_at(content, i + 1).map_or(1, char::len_utf8);
                    out.push(i, next.min(len), TokenKind::Plain);
                    self.consume_word();
                    i = next.min(len);
                } else {
                    out.push(i, i + 1, TokenKind::Plain);
                    self.continue_line = true;
                    self.assignment_pending = false;
                    i += 1;
                }
                continue;
            }
            if ch.is_ascii_digit() {
                self.clear_expect();
                let end = scan_number(content, i);
                out.push(i, end, TokenKind::Number);
                self.consume_word();
                i = end;
                continue;
            }
            if is_ident_start(ch) {
                let start = i;
                let mut j = i;
                while let Some(c) = char_at(content, j) {
                    count_work(1);
                    if c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/') {
                        j += c.len_utf8();
                    } else {
                        break;
                    }
                }
                let word = &content[start..j];
                i = j;
                if byte_at(content, j) == Some(b'=') && byte_at(content, j + 1) != Some(b'=') {
                    self.clear_expect();
                    out.push(start, j, TokenKind::Variable);
                    out.push(j, j + 1, TokenKind::Operator);
                    self.assignment_pending = true;
                    i = j + 1;
                    continue;
                }
                if self.assignment_pending {
                    self.clear_expect();
                    self.assignment_pending = false;
                    out.push(start, j, TokenKind::Plain);
                    continue;
                }
                if self.expect_fn {
                    self.clear_expect();
                    out.push(start, j, TokenKind::Function);
                    self.cmd_pos = false;
                    continue;
                }
                let keyword = self.cmd_pos && is_shell_keyword(word);
                if keyword {
                    self.clear_expect();
                    out.push(start, j, TokenKind::Keyword);
                    match word {
                        "function" => {
                            self.expect_fn = true;
                            self.cmd_pos = false;
                        }
                        "if" | "then" | "else" | "elif" | "while" | "until" | "do" | "time"
                        | "coproc" => {
                            self.cmd_pos = true;
                        }
                        "for" | "select" | "case" => {
                            self.cmd_pos = false;
                            self.in_keyword_ok = true;
                        }
                        _ => {
                            self.cmd_pos = false;
                        }
                    }
                    continue;
                }
                self.clear_expect();
                if self.in_keyword_ok && word == "in" {
                    self.in_keyword_ok = false;
                    out.push(start, j, TokenKind::Keyword);
                    self.cmd_pos = false;
                    continue;
                }
                if self.cmd_pos {
                    out.push(start, j, TokenKind::Function);
                    self.cmd_pos = false;
                } else if matches!(word, "true" | "false") {
                    out.push(start, j, TokenKind::Constant);
                } else if is_upper_snake(word) {
                    out.push(start, j, TokenKind::Variable);
                } else {
                    out.push(start, j, TokenKind::Plain);
                }
                continue;
            }

            match ch {
                '(' => {
                    self.clear_expect();
                    self.assignment_pending = false;
                    if self.arith_depth > 0 {
                        self.arith_depth = self.arith_depth.saturating_add(1);
                        out.push(i, i + 1, TokenKind::Punctuation);
                        i += 1;
                    } else if byte_at(content, i + 1) == Some(b'(') {
                        out.push(i, i + 2, TokenKind::Punctuation);
                        self.arith_depth = 2;
                        self.cmd_pos = false;
                        i += 2;
                    } else {
                        out.push(i, i + 1, TokenKind::Punctuation);
                        self.cmd_pos = true;
                        i += 1;
                    }
                }
                ')' => {
                    self.clear_expect();
                    self.assignment_pending = false;
                    if self.arith_depth > 0 {
                        self.arith_depth -= 1;
                        out.push(i, i + 1, TokenKind::Punctuation);
                        if self.arith_depth == 0 {
                            self.cmd_pos = false;
                        }
                        i += 1;
                    } else {
                        out.push(i, i + 1, TokenKind::Punctuation);
                        self.cmd_pos = false;
                        i += 1;
                    }
                }
                ';' => {
                    self.clear_expect();
                    self.assignment_pending = false;
                    self.in_keyword_ok = false;
                    out.push(i, i + 1, TokenKind::Punctuation);
                    if self.arith_depth == 0 {
                        self.cmd_pos = true;
                    }
                    i += 1;
                }
                '|' | '&' => {
                    self.clear_expect();
                    self.assignment_pending = false;
                    self.in_keyword_ok = false;
                    out.push(i, i + 1, TokenKind::Operator);
                    if self.arith_depth == 0 {
                        self.cmd_pos = true;
                    }
                    i += 1;
                }
                '<' | '>' | '=' | '!' | '+' => {
                    self.clear_expect();
                    self.assignment_pending = false;
                    out.push(i, i + 1, TokenKind::Operator);
                    if ch == '!' && self.cmd_pos && self.arith_depth == 0 {
                        self.cmd_pos = true;
                    }
                    i += 1;
                }
                '{' => {
                    self.clear_expect();
                    self.assignment_pending = false;
                    out.push(i, i + 1, TokenKind::Punctuation);
                    if self.arith_depth == 0 {
                        self.cmd_pos = true;
                    }
                    i += 1;
                }
                '}' | '[' | ']' => {
                    self.clear_expect();
                    self.assignment_pending = false;
                    out.push(i, i + 1, TokenKind::Punctuation);
                    if ch == '}' && self.arith_depth == 0 {
                        self.cmd_pos = false;
                    }
                    i += 1;
                }
                _ => {
                    self.clear_expect();
                    self.assignment_pending = false;
                    let next = advance_char(content, i);
                    out.push(i, next, TokenKind::Plain);
                    if self.cmd_pos && self.arith_depth == 0 {
                        // A bare word at command position is still a command.
                        self.cmd_pos = false;
                    }
                    i = next;
                }
            }
        }
    }

    fn lex_double_content(
        &mut self,
        content: &str,
        start: usize,
        out: &mut Emitter<'_>,
    ) -> (usize, bool) {
        let len = content.len();
        let mut i = start;
        let mut chunk = start;
        while i < len {
            count_work(1);
            let Some(ch) = char_at(content, i) else {
                break;
            };
            if ch == '\\' {
                if i + 1 < len {
                    let next = i + 1 + char_at(content, i + 1).map_or(1, char::len_utf8);
                    i = next.min(len);
                } else {
                    i = len;
                }
                continue;
            }
            if ch == '"' {
                out.push(chunk, i + 1, TokenKind::String);
                return (i + 1, true);
            }
            if ch == '$'
                && let Some(end) = scan_dollar_in_double(content, i)
            {
                out.push(chunk, i, TokenKind::String);
                out.push(i, end, TokenKind::Variable);
                i = end;
                chunk = i;
                continue;
            }
            i += ch.len_utf8();
        }
        out.push(chunk, len, TokenKind::String);
        (len, false)
    }
}

fn scan_dollar_in_double(content: &str, start: usize) -> Option<usize> {
    let len = content.len();
    let bytes = content.as_bytes();
    let i = start + 1;
    if i >= len {
        return None;
    }
    if bytes[i] == b'{' {
        let end = scan_shell_variable(content, start);
        return (end > start + 1).then_some(end);
    }
    if bytes[i] == b'(' {
        let mut depth = 1u32;
        let mut j = i + 1;
        while j < len {
            count_work(1);
            let Some(ch) = char_at(content, j) else {
                break;
            };
            if ch == '\\' {
                if j + 1 >= len {
                    break;
                }
                j += 1 + char_at(content, j + 1).map_or(1, char::len_utf8);
                continue;
            }
            if ch == '(' {
                depth = depth.saturating_add(1);
            } else if ch == ')' {
                depth -= 1;
                if depth == 0 {
                    return Some(j + 1);
                }
            }
            j += ch.len_utf8();
        }
        return Some(len);
    }
    if is_ident_start(char_at(content, i)?) {
        let mut j = i;
        while let Some(ch) = char_at(content, j) {
            count_work(1);
            if ch.is_alphanumeric() || ch == '_' {
                j += ch.len_utf8();
            } else {
                break;
            }
        }
        return Some(j);
    }
    let ch = char_at(content, i)?;
    if matches!(ch, '?' | '!' | '#' | '@' | '*' | '$' | '-' | '0'..='9') {
        return Some(i + ch.len_utf8());
    }
    None
}

fn scan_shell_quote(content: &str, start: usize, quote: char, escapes: bool) -> (usize, bool) {
    scan_shell_quote_body(content, start + quote.len_utf8(), quote, escapes)
}

fn scan_shell_quote_body(content: &str, start: usize, quote: char, escapes: bool) -> (usize, bool) {
    let len = content.len();
    let mut i = start.min(len);
    while i < len {
        count_work(1);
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
            count_work(1);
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
            count_work(1);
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
            | "let"
    )
}
