use crate::TokenKind;
use crate::lex::{Emitter, LineLexer, State, advance_char, boxed, byte_at, char_at, count_work};

pub(crate) fn lexer() -> Box<dyn LineLexer> {
    boxed(MarkdownState { fence: None })
}

#[derive(Clone)]
struct MarkdownState {
    fence: Option<(char, usize)>,
}

impl State for MarkdownState {
    fn lex(&mut self, content: &str, out: &mut Emitter<'_>) {
        let len = content.len();
        if let Some((fch, flen)) = self.fence {
            if is_fence_close(content, fch, flen) {
                out.push(0, len, TokenKind::Keyword);
                self.fence = None;
            } else {
                out.push(0, len, TokenKind::String);
            }
            return;
        }

        let ls = leading_spaces(content);
        if ls <= 3 {
            if let Some((fch, flen, fence_end)) = opening_fence(content, ls) {
                out.push(0, ls, TokenKind::Plain);
                out.push(ls, fence_end, TokenKind::Keyword);
                let mut j = fence_end;
                while j < len && matches!(byte_at(content, j), Some(b' ') | Some(b'\t')) {
                    count_work(1);
                    j += 1;
                }
                out.push(fence_end, j, TokenKind::Plain);
                out.push(j, len, TokenKind::Attribute);
                self.fence = Some((fch, flen));
                return;
            }
            if let Some(hash_end) = atx_heading(content, ls) {
                out.push(0, ls, TokenKind::Plain);
                let _ = hash_end;
                out.push(ls, len, TokenKind::Heading);
                return;
            }
            if is_horizontal_rule(content, ls) {
                out.push(0, ls, TokenKind::Plain);
                out.push(ls, len, TokenKind::Punctuation);
                return;
            }
        }

        let mut i = 0;
        let mut at_start = true;
        let mut code_failed = false;
        let mut links_failed = false;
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
            if at_start {
                if ch == '>' {
                    out.push(i, i + 1, TokenKind::Punctuation);
                    i += 1;
                    at_start = false;
                    continue;
                }
                if matches!(ch, '-' | '+' | '*')
                    && matches!(char_at(content, i + 1), Some(' ') | Some('\t'))
                {
                    out.push(i, i + 1, TokenKind::Punctuation);
                    i += 1;
                    at_start = false;
                    continue;
                }
                if ch.is_ascii_digit() {
                    let mut j = i;
                    while let Some(c) = char_at(content, j) {
                        count_work(1);
                        if c.is_ascii_digit() {
                            j += 1;
                        } else {
                            break;
                        }
                    }
                    if matches!(char_at(content, j), Some('.') | Some(')'))
                        && matches!(char_at(content, j + 1), Some(' ') | Some('\t') | None)
                    {
                        out.push(i, j, TokenKind::Number);
                        out.push(j, j + 1, TokenKind::Punctuation);
                        i = j + 1;
                        at_start = false;
                        continue;
                    }
                }
                at_start = false;
            }

            if ch == '\\' && i + 1 < len {
                let next = i + 1 + char_at(content, i + 1).map_or(1, char::len_utf8);
                out.push(i, next.min(len), TokenKind::Plain);
                i = next.min(len);
                continue;
            }

            if ch == '`' && !code_failed {
                let run_start = i;
                let mut run_end = i;
                while byte_at(content, run_end) == Some(b'`') {
                    count_work(1);
                    run_end += 1;
                }
                let run = run_end - run_start;
                if let Some(close) = find_backtick_run(content, run_end, run) {
                    out.push(run_start, close + run, TokenKind::String);
                    i = close + run;
                } else {
                    out.push(run_start, run_end, TokenKind::Plain);
                    i = run_end;
                    code_failed = true;
                }
                continue;
            }

            if matches!(ch, '*' | '_') {
                let mut run_end = i;
                while char_at(content, run_end) == Some(ch) {
                    count_work(1);
                    run_end += ch.len_utf8();
                }
                if ch == '_' && is_intraword_underscore(content, i, run_end) {
                    out.push(i, run_end, TokenKind::Plain);
                    i = run_end;
                    continue;
                }
                let run_len = run_end - i;
                let delim_len = if run_len >= 2 { 2 } else { 1 };
                let delim_end = i + delim_len;
                let delimiter: String = std::iter::repeat_n(ch, delim_len).collect();
                if let Some(close) = find_emphasis_close(content, delim_end, ch, &delimiter) {
                    let end = close + delim_len;
                    out.push(i, end, TokenKind::Emphasis);
                    i = end;
                } else {
                    out.push(i, run_end, TokenKind::Plain);
                    i = run_end;
                }
                continue;
            }

            if (ch == '[' || (ch == '!' && byte_at(content, i + 1) == Some(b'['))) && !links_failed
            {
                let open_len = if ch == '!' { 2 } else { 1 };
                let search = &content[i + open_len..];
                if let Some(close_rel) = search.find("](") {
                    let close_start = i + open_len + close_rel;
                    let url_start = close_start + 2;
                    if let Some(paren_rel) = content[url_start..].find(')') {
                        let url_end = url_start + paren_rel;
                        out.push(i, close_start, TokenKind::Plain);
                        out.push(close_start, url_start, TokenKind::Punctuation);
                        out.push(url_start, url_end, TokenKind::Link);
                        out.push(url_end, url_end + 1, TokenKind::Punctuation);
                        i = url_end + 1;
                        continue;
                    }
                }
                out.push(i, i + open_len, TokenKind::Plain);
                i += open_len;
                links_failed = true;
                continue;
            }

            if ch == '[' && links_failed {
                out.push(i, i + 1, TokenKind::Plain);
                i += 1;
                continue;
            }

            let start = i;
            let mut j = i;
            while let Some(c) = char_at(content, j) {
                count_work(1);
                if c.is_whitespace() || matches!(c, '`' | '*' | '_' | '[' | '!' | '\\' | '<') {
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

fn is_intraword_underscore(content: &str, start: usize, end: usize) -> bool {
    let prev = content[..start]
        .chars()
        .next_back()
        .is_some_and(|c| c.is_alphanumeric());
    let next = char_at(content, end).is_some_and(|c| c.is_alphanumeric());
    prev && next
}

fn find_emphasis_close(content: &str, start: usize, ch: char, delimiter: &str) -> Option<usize> {
    let mut search_from = start;
    while let Some(rel) = content[search_from..].find(delimiter) {
        count_work(1);
        let pos = search_from + rel;
        let after = pos + delimiter.len();
        if ch != '_'
            || !(content[..pos]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric())
                && char_at(content, after).is_some_and(|c| c.is_alphanumeric()))
        {
            return Some(pos);
        }
        search_from = after;
    }
    None
}

fn leading_spaces(content: &str) -> usize {
    content.bytes().take_while(|b| *b == b' ').count()
}

fn opening_fence(content: &str, start: usize) -> Option<(char, usize, usize)> {
    let ch = char_at(content, start)?;
    if ch != '`' && ch != '~' {
        return None;
    }
    let mut end = start;
    while char_at(content, end) == Some(ch) {
        count_work(1);
        end += 1;
    }
    let run = end - start;
    if run < 3 {
        return None;
    }
    if ch == '`' && content[end..].contains('`') {
        return None;
    }
    Some((ch, run, end))
}

fn is_fence_close(content: &str, fch: char, flen: usize) -> bool {
    let ls = leading_spaces(content);
    if ls > 3 {
        return false;
    }
    let mut i = ls;
    while char_at(content, i) == Some(fch) {
        count_work(1);
        i += 1;
    }
    if i - ls < flen {
        return false;
    }
    content[i..].chars().all(|c| c == ' ' || c == '\t')
}

fn atx_heading(content: &str, start: usize) -> Option<usize> {
    let mut end = start;
    while byte_at(content, end) == Some(b'#') {
        count_work(1);
        end += 1;
    }
    let count = end - start;
    if !(1..=6).contains(&count) {
        return None;
    }
    if matches!(char_at(content, end), Some(' ') | Some('\t') | None) {
        Some(end)
    } else {
        None
    }
}

fn is_horizontal_rule(content: &str, start: usize) -> bool {
    let mut marker: Option<char> = None;
    let mut count = 0;
    for ch in content[start..].chars() {
        if ch == ' ' || ch == '\t' {
            continue;
        }
        if !matches!(ch, '-' | '*' | '_') {
            return false;
        }
        if let Some(m) = marker {
            if m != ch {
                return false;
            }
        } else {
            marker = Some(ch);
        }
        count += 1;
    }
    count >= 3
}

fn find_backtick_run(content: &str, start: usize, len: usize) -> Option<usize> {
    let bytes = content.as_bytes();
    let mut i = start;
    while i < bytes.len() {
        count_work(1);
        if bytes[i] == b'`' {
            let run_start = i;
            while i < bytes.len() && bytes[i] == b'`' {
                count_work(1);
                i += 1;
            }
            if i - run_start == len {
                return Some(run_start);
            }
        } else {
            i += 1;
        }
    }
    None
}
