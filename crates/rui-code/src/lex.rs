#![allow(dead_code)]

use crate::{Token, TokenKind};

pub(crate) trait State: Clone + Send + 'static {
    fn lex(&mut self, content: &str, out: &mut Emitter<'_>);

    fn clone_cost(&self) -> u64 {
        1
    }
}

pub(crate) trait LineLexer: Send {
    fn box_clone(&self) -> Box<dyn LineLexer>;
    fn lex_line(&mut self, line: &str, base: usize, out: &mut Vec<Token>);
}

struct Wrapper<S: State>(S);

impl<S: State> LineLexer for Wrapper<S> {
    fn box_clone(&self) -> Box<dyn LineLexer> {
        count_work(self.0.clone_cost());
        Box::new(Wrapper(self.0.clone()))
    }

    fn lex_line(&mut self, line: &str, base: usize, out: &mut Vec<Token>) {
        let content_len = content_len(line);
        let content = &line[..content_len];
        let mut emitter = Emitter::new(out, base);
        self.0.lex(content, &mut emitter);
        emitter.finish_eol(content_len, line.len());
    }
}

pub(crate) fn boxed<S: State>(state: S) -> Box<dyn LineLexer> {
    Box::new(Wrapper(state))
}

pub(crate) struct Emitter<'a> {
    out: &'a mut Vec<Token>,
    base: usize,
}

impl<'a> Emitter<'a> {
    fn new(out: &'a mut Vec<Token>, base: usize) -> Self {
        Self { out, base }
    }

    pub(crate) fn push(&mut self, start: usize, end: usize, kind: TokenKind) {
        if start >= end {
            return;
        }
        let start = self.base + start;
        let end = self.base + end;
        if let Some(last) = self.out.last_mut()
            && last.kind == kind
            && last.range.end == start
        {
            last.range.end = end;
            return;
        }
        self.out.push(Token {
            range: start..end,
            kind,
        });
    }

    pub(crate) fn base(&self) -> usize {
        self.base
    }

    pub(crate) fn extend_tokens(&mut self, tokens: &[Token]) {
        for token in tokens {
            let start = token.range.start.saturating_sub(self.base);
            let end = token.range.end.saturating_sub(self.base);
            self.push(start, end, token.kind);
        }
    }

    fn finish_eol(&mut self, content_len: usize, line_len: usize) {
        self.push(content_len, line_len, TokenKind::Plain);
    }
}

fn content_len(line: &str) -> usize {
    let bytes = line.as_bytes();
    let len = bytes.len();
    if len == 0 || bytes[len - 1] != b'\n' {
        return len;
    }
    if len >= 2 && bytes[len - 2] == b'\r' {
        len - 2
    } else {
        len - 1
    }
}

pub(crate) fn char_at(s: &str, i: usize) -> Option<char> {
    count_work(1);
    s.get(i..).and_then(|tail| tail.chars().next())
}

pub(crate) fn advance_char(s: &str, i: usize) -> usize {
    char_at(s, i).map_or(1, char::len_utf8).saturating_add(i)
}

pub(crate) fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}

pub(crate) fn is_ident_continue(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

pub(crate) fn scan_ident(s: &str, i: usize) -> usize {
    let mut j = i;
    for ch in s[i..].chars() {
        count_work(1);
        if (j == i && is_ident_start(ch)) || (j > i && is_ident_continue(ch)) {
            j += ch.len_utf8();
        } else {
            break;
        }
    }
    j
}

pub(crate) fn starts_with(s: &str, i: usize, pat: &str) -> bool {
    s.get(i..).is_some_and(|tail| tail.starts_with(pat))
}

pub(crate) fn byte_at(s: &str, i: usize) -> Option<u8> {
    count_work(1);
    s.as_bytes().get(i).copied()
}

pub(crate) fn next_non_space(s: &str, mut i: usize) -> Option<(usize, char)> {
    while let Some(ch) = char_at(s, i) {
        if ch != ' ' && ch != '\t' && ch != '\r' {
            return Some((i, ch));
        }
        i += ch.len_utf8();
    }
    None
}

pub(crate) fn prev_non_space(s: &str, i: usize) -> Option<(usize, char)> {
    let mut j = i;
    while j > 0 {
        let ch = s[..j].chars().next_back()?;
        j -= ch.len_utf8();
        if ch != ' ' && ch != '\t' && ch != '\r' {
            return Some((j, ch));
        }
    }
    None
}

/// Scans a number in the common C-like forms, including prefixes, exponents
/// and suffixes such as `u32` or `px`.
pub(crate) fn scan_number(s: &str, start: usize) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = start;
    let begin = start;
    if i >= len || !bytes[i].is_ascii_digit() {
        return start;
    }
    if bytes[i] == b'0'
        && i + 1 < len
        && matches!(bytes[i + 1], b'x' | b'X' | b'b' | b'B' | b'o' | b'O')
    {
        i += 2;
        while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
            count_work(1);
            i += 1;
        }
        // C++ digit separators (`1'000`) and .0 binary literals are rare;
        // stop at punctuation so `.` in `0x1f.foo` stays an operator.
        count_work((i - begin) as u64);
        return i;
    }
    while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
        i += 1;
    }
    if i < len && bytes[i] == b'.' && i + 1 < len && bytes[i + 1].is_ascii_digit() {
        i += 1;
        while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
            i += 1;
        }
    }
    if i < len && matches!(bytes[i], b'e' | b'E' | b'p' | b'P') {
        let mut j = i + 1;
        if j < len && matches!(bytes[j], b'+' | b'-') {
            j += 1;
        }
        if j < len && bytes[j].is_ascii_digit() {
            j += 1;
            while j < len && (bytes[j].is_ascii_digit() || bytes[j] == b'_') {
                j += 1;
            }
            i = j;
        }
    }
    while i < len && (bytes[i].is_ascii_alphabetic() || bytes[i] == b'_') {
        count_work(1);
        i += 1;
    }
    count_work((i - begin) as u64);
    i
}

pub(crate) fn is_upper_snake(word: &str) -> bool {
    let mut has_upper = false;
    for ch in word.chars() {
        if ch.is_ascii_uppercase() {
            has_upper = true;
        } else if !ch.is_ascii_digit() && ch != '_' {
            return false;
        }
    }
    has_upper
}

pub(crate) fn starts_uppercase(word: &str) -> bool {
    word.chars().next().is_some_and(|ch| ch.is_uppercase())
}

pub(crate) fn scan_escaped_string(s: &str, start: usize, quote: char) -> (usize, bool) {
    let len = s.len();
    let mut i = start + quote.len_utf8();
    let mut escaped = false;
    while i < len {
        let Some(ch) = char_at(s, i) else {
            break;
        };
        i += ch.len_utf8();
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
        } else if ch == quote {
            return (i, true);
        }
    }
    (i, false)
}

#[cfg(test)]
pub(crate) fn count_work(n: u64) {
    work::add(n);
}

#[cfg(not(test))]
#[inline(always)]
pub(crate) fn count_work(_n: u64) {}

#[cfg(test)]
pub(crate) fn reset_work() {
    work::reset();
}

#[cfg(test)]
pub(crate) fn work_done() -> u64 {
    work::get()
}

#[cfg(test)]
pub(crate) fn set_work_limit(limit: u64) {
    work::set_limit(limit);
}

#[cfg(test)]
pub(crate) fn clear_work_limit() {
    work::clear_limit();
}

#[cfg(test)]
mod work {
    use std::cell::Cell;

    thread_local! {
        static STEPS: Cell<u64> = const { Cell::new(0) };
        static LIMIT: Cell<u64> = const { Cell::new(u64::MAX) };
    }

    pub(crate) fn add(n: u64) {
        STEPS.with(|steps| {
            let next = steps.get().saturating_add(n);
            LIMIT.with(|limit| {
                if next > limit.get() {
                    panic!("work limit exceeded: {next} steps");
                }
            });
            steps.set(next);
        });
    }

    pub(crate) fn reset() {
        STEPS.with(|steps| steps.set(0));
    }

    pub(crate) fn get() -> u64 {
        STEPS.with(|steps| steps.get())
    }

    pub(crate) fn set_limit(limit: u64) {
        LIMIT.with(|cell| cell.set(limit));
    }

    pub(crate) fn clear_limit() {
        LIMIT.with(|cell| cell.set(u64::MAX));
    }
}
