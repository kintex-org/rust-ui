use crate::TokenKind;
use crate::lex::{
    Emitter, LineLexer, State, advance_char, boxed, byte_at, char_at, count_work, is_ident_start,
    next_non_space, prev_non_space, scan_number, starts_with,
};

const MAX_CSS_BLOCKS: usize = 256;

pub(crate) fn lexer() -> Box<dyn LineLexer> {
    boxed(CssState {
        stack: Vec::new(),
        overflow: 0,
        block_comment: false,
        at_stmt_start: false,
        selector_prelude: false,
        at_rule: None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BlockKind {
    Rules,
    Declarations,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AtRuleKind {
    Grouping,
    Keyframes,
    Declarations,
}

#[derive(Clone)]
struct CssState {
    stack: Vec<BlockKind>,
    overflow: u32,
    block_comment: bool,
    at_stmt_start: bool,
    selector_prelude: bool,
    at_rule: Option<AtRuleKind>,
}

impl CssState {
    fn in_declarations(&self) -> bool {
        matches!(self.stack.last(), Some(BlockKind::Declarations))
    }

    fn push_block(&mut self, kind: BlockKind) {
        if self.stack.len() < MAX_CSS_BLOCKS {
            self.stack.push(kind);
            self.at_stmt_start = matches!(kind, BlockKind::Declarations);
        } else {
            self.overflow = self.overflow.saturating_add(1);
            self.at_stmt_start = self.in_declarations();
        }
        self.selector_prelude = false;
        self.at_rule = None;
    }

    fn pop_block(&mut self) {
        if self.overflow > 0 {
            self.overflow -= 1;
        } else {
            self.stack.pop();
        }
        self.at_stmt_start = self.in_declarations();
        self.selector_prelude = false;
        self.at_rule = None;
    }
}

impl State for CssState {
    fn clone_cost(&self) -> u64 {
        self.stack.len() as u64
    }

    fn lex(&mut self, content: &str, out: &mut Emitter<'_>) {
        let len = content.len();
        let mut i = 0;
        while i < len {
            count_work(1);
            if self.block_comment {
                let start = i;
                if let Some(pos) = content[i..].find("*/") {
                    let end = i + pos + 2;
                    out.push(start, end, TokenKind::Comment);
                    self.block_comment = false;
                    i = end;
                    continue;
                }
                out.push(start, len, TokenKind::Comment);
                break;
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
            if starts_with(content, i, "/*") {
                let start = i;
                if let Some(pos) = content[i + 2..].find("*/") {
                    let end = i + 2 + pos + 2;
                    out.push(start, end, TokenKind::Comment);
                    i = end;
                } else {
                    out.push(start, len, TokenKind::Comment);
                    self.block_comment = true;
                    break;
                }
                continue;
            }
            if ch == '"' || ch == '\'' {
                let (end, _closed) = scan_css_string(content, i, ch);
                out.push(i, end, TokenKind::String);
                i = end;
                continue;
            }
            if ch == '@' {
                let mut j = i + 1;
                while let Some(c) = char_at(content, j) {
                    count_work(1);
                    if c.is_alphanumeric() || matches!(c, '_' | '-') {
                        j += c.len_utf8();
                    } else {
                        break;
                    }
                }
                let name = content[i + 1..j].to_ascii_lowercase();
                let kind = match name.as_str() {
                    "media" | "supports" | "layer" | "container" | "scope" | "document"
                    | "starting-style" => AtRuleKind::Grouping,
                    "keyframes" | "-webkit-keyframes" => AtRuleKind::Keyframes,
                    "font-face" | "page" | "property" | "counter-style" | "font-palette-values" => {
                        AtRuleKind::Declarations
                    }
                    _ => AtRuleKind::Grouping,
                };
                self.at_rule = Some(kind);
                self.at_stmt_start = false;
                out.push(i, j, TokenKind::Keyword);
                i = j;
                continue;
            }

            if self.in_declarations()
                && self.at_stmt_start
                && self.at_rule.is_none()
                && !self.selector_prelude
            {
                if matches!(ch, '&' | '.' | '#' | ':' | '[' | '>' | '+' | '~' | '*') {
                    self.selector_prelude = true;
                    self.at_stmt_start = false;
                } else if is_ident_start(ch) || ch == '-' {
                    if statement_has_brace_before_semicolon(content, i) {
                        self.selector_prelude = true;
                        self.at_stmt_start = false;
                    }
                } else {
                    self.at_stmt_start = false;
                }
            }

            if ch == '#' {
                if self.in_declarations()
                    && !self.selector_prelude
                    && self.at_rule.is_none()
                    && !self.at_stmt_start
                {
                    let mut j = i + 1;
                    while let Some(c) = char_at(content, j) {
                        count_work(1);
                        if c.is_alphanumeric() || matches!(c, '_' | '-') {
                            j += c.len_utf8();
                        } else {
                            break;
                        }
                    }
                    if j > i + 1 {
                        out.push(i, j, TokenKind::Constant);
                        i = j;
                        continue;
                    }
                }
                out.push(i, i + 1, TokenKind::Punctuation);
                i += 1;
                continue;
            }
            if ch == '!' {
                let mut j = i + 1;
                while let Some(c) = char_at(content, j) {
                    count_work(1);
                    if c.is_alphabetic() {
                        j += c.len_utf8();
                    } else {
                        break;
                    }
                }
                let word = &content[i + 1..j];
                if word.eq_ignore_ascii_case("important") {
                    out.push(i, j, TokenKind::Keyword);
                    i = j;
                } else {
                    out.push(i, i + 1, TokenKind::Operator);
                    i += 1;
                }
                continue;
            }
            if ch == '-' && byte_at(content, i + 1).is_some_and(|b| b.is_ascii_digit()) {
                let end = scan_number(content, i + 1);
                out.push(i, end, TokenKind::Number);
                i = end;
                continue;
            }
            if ch.is_ascii_digit()
                || (ch == '.' && byte_at(content, i + 1).is_some_and(|b| b.is_ascii_digit()))
            {
                let start = if ch == '.' { i + 1 } else { i };
                let mut end = scan_number(content, start);
                if byte_at(content, end) == Some(b'%') {
                    end += 1;
                }
                out.push(i, end, TokenKind::Number);
                i = end;
                continue;
            }
            if is_ident_start(ch) || (ch == '-' && byte_at(content, i + 1).is_some()) {
                let start = i;
                let mut j = i;
                while let Some(c) = char_at(content, j) {
                    count_work(1);
                    if c.is_alphanumeric() || matches!(c, '_' | '-') {
                        j += c.len_utf8();
                    } else {
                        break;
                    }
                }
                if j == start {
                    j = advance_char(content, start);
                }
                let word = &content[start..j];
                let next = next_non_space(content, j).map(|(_, c)| c);
                let prev = prev_non_space(content, start).map(|(_, c)| c);
                let kind =
                    if self.in_declarations() && !self.selector_prelude && self.at_rule.is_none() {
                        if self.at_stmt_start && next == Some(':') {
                            self.at_stmt_start = false;
                            TokenKind::Property
                        } else if self.at_stmt_start {
                            self.at_stmt_start = false;
                            TokenKind::Plain
                        } else if next == Some('(') {
                            TokenKind::Function
                        } else if word.starts_with("--") {
                            TokenKind::Variable
                        } else if matches!(
                            word.to_ascii_lowercase().as_str(),
                            "inherit"
                                | "initial"
                                | "unset"
                                | "revert"
                                | "none"
                                | "auto"
                                | "transparent"
                                | "currentcolor"
                        ) {
                            TokenKind::Constant
                        } else {
                            TokenKind::Plain
                        }
                    } else if self.in_declarations() && self.selector_prelude {
                        if prev == Some(':') {
                            TokenKind::Keyword
                        } else {
                            TokenKind::Tag
                        }
                    } else if prev == Some(':') {
                        TokenKind::Keyword
                    } else {
                        TokenKind::Tag
                    };
                out.push(start, j, kind);
                i = j;
                continue;
            }

            match ch {
                '{' => {
                    out.push(i, i + 1, TokenKind::Punctuation);
                    let kind = match self.at_rule {
                        Some(AtRuleKind::Declarations) => BlockKind::Declarations,
                        Some(AtRuleKind::Keyframes) => BlockKind::Rules,
                        Some(AtRuleKind::Grouping) => {
                            if self.in_declarations() {
                                BlockKind::Declarations
                            } else {
                                BlockKind::Rules
                            }
                        }
                        None => BlockKind::Declarations,
                    };
                    self.push_block(kind);
                    i += 1;
                }
                '}' => {
                    out.push(i, i + 1, TokenKind::Punctuation);
                    self.pop_block();
                    i += 1;
                }
                ';' => {
                    out.push(i, i + 1, TokenKind::Punctuation);
                    self.at_rule = None;
                    self.selector_prelude = false;
                    self.at_stmt_start = self.in_declarations();
                    i += 1;
                }
                ':' => {
                    out.push(i, i + 1, TokenKind::Punctuation);
                    i += 1;
                }
                '.' => {
                    out.push(i, i + 1, TokenKind::Punctuation);
                    i += 1;
                }
                '(' | ')' | '[' | ']' | ',' | '&' => {
                    out.push(i, i + 1, TokenKind::Punctuation);
                    i += 1;
                }
                '>' | '+' | '~' | '*' | '=' | '|' | '^' | '$' | '/' => {
                    out.push(i, i + 1, TokenKind::Operator);
                    i += 1;
                }
                _ => {
                    let next = advance_char(content, i);
                    out.push(i, next, TokenKind::Plain);
                    i = next;
                }
            }
        }
    }
}

fn statement_has_brace_before_semicolon(content: &str, start: usize) -> bool {
    let len = content.len();
    let mut i = start;
    while i < len {
        count_work(1);
        let Some(ch) = char_at(content, i) else {
            break;
        };
        if ch == '{' {
            return true;
        }
        if ch == ';' || ch == '}' {
            return false;
        }
        if ch == '"' || ch == '\'' {
            let (end, _closed) = scan_css_string(content, i, ch);
            i = end;
            continue;
        }
        i += ch.len_utf8();
    }
    false
}

fn scan_css_string(content: &str, start: usize, quote: char) -> (usize, bool) {
    let len = content.len();
    let mut i = start + quote.len_utf8();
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
        if ch == quote {
            return (i + 1, true);
        }
        i += ch.len_utf8();
    }
    (len, false)
}
