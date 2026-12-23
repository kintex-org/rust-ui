//! `[[wikilinks]]`: finding them outside of code and turning them into Markdown
//! links the preview understands.

use std::ops::Range;

/// Link scheme of a wikilink whose note exists.
const EXISTING: &str = "wiki:";
/// Link scheme of a wikilink whose note does not exist yet.
const MISSING: &str = "wiki-new:";

/// One `[[target]]` or `[[target|label]]` outside of code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WikiLink {
    /// Byte range of the whole link including the brackets.
    pub range: Range<usize>,
    /// The note it names, possibly with a folder and a `#heading`.
    pub target: String,
    /// Text shown for it.
    pub label: String,
}

/// An opening code fence.
#[derive(Clone, Copy)]
struct Fence {
    marker: char,
    length: usize,
}

/// Removes block quote markers and indentation below four spaces.
fn strip_quotes(line: &str) -> &str {
    let mut rest = line;
    loop {
        let trimmed = rest.trim_start_matches(' ');
        if rest.len() - trimmed.len() > 3 {
            return rest;
        }
        match trimmed.strip_prefix('>') {
            Some(inner) => rest = inner.strip_prefix(' ').unwrap_or(inner),
            None => return trimmed,
        }
    }
}

/// The part of a line after a list marker, when it starts a list item.
fn list_item(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let rest = line.strip_prefix(['-', '*', '+']).or_else(|| {
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        (1..=9)
            .contains(&digits)
            .then(|| line[digits..].strip_prefix(['.', ')']))
            .flatten()
    })?;
    (rest.is_empty() || rest.starts_with([' ', '\t'])).then(|| rest.trim_start())
}

fn opening_fence(line: &str) -> Option<Fence> {
    let marker = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let length = line.chars().take_while(|c| *c == marker).count();
    let info = &line[length..];
    (length >= 3 && !(marker == '`' && info.contains('`'))).then_some(Fence { marker, length })
}

fn closes(line: &str, fence: Fence) -> bool {
    let line = line.trim_start();
    let length = line.chars().take_while(|c| *c == fence.marker).count();
    length >= fence.length && line[length..].trim().is_empty()
}

/// The stretches of `text` that hold inline Markdown: everything but code
/// blocks, split where a new block begins so that a stray backtick does not
/// reach into the next one.
fn inline_stretches(text: &str) -> Vec<Range<usize>> {
    let mut stretches: Vec<Range<usize>> = Vec::new();
    let mut current: Option<Range<usize>> = None;
    let mut fence: Option<Fence> = None;
    let mut in_list = false;
    let mut after_blank = true;
    let mut in_indented = false;
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let range = start..start + line.len();
        start = range.end;
        let line = line.trim_end_matches(['\n', '\r']);
        let body = strip_quotes(line);
        if let Some(open) = fence {
            if closes(body, open) {
                fence = None;
            }
            continue;
        }
        let blank = body.trim().is_empty();
        let indented = line.starts_with("    ") || line.starts_with('\t');
        let item = list_item(body);
        // Indented text after a blank line is code, unless a list continues.
        if !blank && indented && !in_list && (after_blank || in_indented) {
            in_indented = true;
            stretches.extend(current.take());
            after_blank = false;
            continue;
        }
        in_indented = false;
        if item.is_some() {
            in_list = true;
        } else if !blank && !line.starts_with([' ', '\t']) && after_blank {
            in_list = false;
        }
        after_blank = blank;
        let content = item.unwrap_or(body).trim_start();
        if let Some(open) = opening_fence(content) {
            fence = Some(open);
            stretches.extend(current.take());
            continue;
        }
        let starts_block = item.is_some() || body.starts_with('#') || body.starts_with('|');
        if blank || starts_block {
            stretches.extend(current.take());
        }
        if blank {
            continue;
        }
        match &mut current {
            Some(stretch) => stretch.end = range.end,
            None => current = Some(range),
        }
    }
    stretches.extend(current);
    stretches
}

/// Length of the run of backticks at the start of `text`.
fn backticks(text: &[u8]) -> usize {
    text.iter().take_while(|byte| **byte == b'`').count()
}

fn scan_stretch(text: &str, stretch: Range<usize>, links: &mut Vec<WikiLink>) {
    let bytes = text.as_bytes();
    let mut at = stretch.start;
    while at < stretch.end {
        match bytes[at] {
            b'\\' => at += 2,
            b'`' => {
                let open = backticks(&bytes[at..stretch.end]);
                let mut search = at + open;
                let mut closed = None;
                while search < stretch.end {
                    if bytes[search] == b'`' {
                        let run = backticks(&bytes[search..stretch.end]);
                        if run == open {
                            closed = Some(search + run);
                            break;
                        }
                        search += run;
                    } else {
                        search += 1;
                    }
                }
                // Without a closing run the backticks are just text.
                at = closed.unwrap_or(at + open);
            }
            b'[' if bytes.get(at + 1) == Some(&b'[') => match parse_link(&text[at..stretch.end]) {
                Some((length, target, label)) => {
                    links.push(WikiLink {
                        range: at..at + length,
                        target,
                        label,
                    });
                    at += length;
                }
                None => at += 1,
            },
            _ => at += 1,
        }
    }
}

/// Parses `[[…]]` at the start of `text`.
fn parse_link(text: &str) -> Option<(usize, String, String)> {
    let inner_end = text.get(2..)?.find("]]")? + 2;
    let inner = &text[2..inner_end];
    if inner.contains(['\n', '[']) {
        return None;
    }
    // `\|` keeps a table cell together.
    let (target, label) = match inner.split_once('|') {
        Some((target, label)) => (target.trim_end_matches('\\'), Some(label)),
        None => (inner, None),
    };
    let target = target.trim();
    if target.is_empty() {
        return None;
    }
    let label = label
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .unwrap_or(target);
    Some((inner_end + 2, target.to_string(), label.to_string()))
}

/// Every wikilink outside of code blocks and code spans.
pub(crate) fn wikilinks(text: &str) -> Vec<WikiLink> {
    let mut links = Vec::new();
    if text.contains("[[") {
        for stretch in inline_stretches(text) {
            scan_stretch(text, stretch, &mut links);
        }
    }
    links
}

fn escape_label(label: &str, out: &mut String) {
    for character in label.chars() {
        if matches!(
            character,
            '\\' | '[' | ']' | '*' | '_' | '`' | '~' | '<' | '|'
        ) {
            out.push('\\');
        }
        out.push(character);
    }
}

fn encode_target(target: &str, out: &mut String) {
    for character in target.chars() {
        if character.is_control()
            || matches!(
                character,
                ' ' | '(' | ')' | '<' | '>' | '%' | '\\' | '"' | '|'
            )
        {
            let mut buffer = [0; 4];
            for byte in character.encode_utf8(&mut buffer).bytes() {
                out.push_str(&format!("%{byte:02X}"));
            }
        } else {
            out.push(character);
        }
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = (bytes[at] == b'%')
            .then(|| bytes.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match code {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Rewrites wikilinks to Markdown links for the preview. `exists` tells whether
/// a target names a note. Code stays untouched.
pub(crate) fn to_markdown(text: &str, exists: impl Fn(&str) -> bool) -> String {
    let links = wikilinks(text);
    if links.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len() + links.len() * 16);
    let mut copied = 0;
    for link in links {
        out.push_str(&text[copied..link.range.start]);
        out.push('[');
        escape_label(&link.label, &mut out);
        out.push_str("](");
        out.push_str(if exists(&link.target) {
            EXISTING
        } else {
            MISSING
        });
        encode_target(&link.target, &mut out);
        out.push(')');
        copied = link.range.end;
    }
    out.push_str(&text[copied..]);
    out
}

/// The note a preview link names, when it is a wikilink.
pub(crate) fn wiki_target(url: &str) -> Option<String> {
    url.strip_prefix(EXISTING)
        .or_else(|| url.strip_prefix(MISSING))
        .map(percent_decode)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn targets(text: &str) -> Vec<String> {
        wikilinks(text)
            .into_iter()
            .map(|link| link.target)
            .collect()
    }

    #[test]
    fn finds_links_with_labels_and_headings() {
        let links = wikilinks("See [[Plan]], [[work/Ideas|ideas]] and [[Über uns#Team]].");
        assert_eq!(links.len(), 3);
        assert_eq!(links[0].label, "Plan");
        assert_eq!(links[1].label, "ideas");
        assert_eq!(links[2].target, "Über uns#Team");
        assert_eq!(targets("| [[a\\|b]] |"), ["a"]);
    }

    #[test]
    fn links_in_code_are_left_alone() {
        let text = "`[[span]]` and ``a ` [[double]]``\n\n```\n[[fence]]\n```\n\n~~~md\n[[tilde]]\n~~~\n\n    [[indented]]\n\n> ```\n> [[quoted]]\n> ```\n\n- item\n\n      ```\n      [[in list]]\n      ```\n\n\\[[escaped]] [[real]]";
        assert_eq!(targets(text), ["real"]);
    }

    #[test]
    fn list_continuations_and_stray_backticks_keep_links() {
        assert_eq!(targets("- item\n\n    continued [[a]]"), ["a"]);
        assert_eq!(targets("a ` stray\n\n[[b]] ` tick"), ["b"]);
        assert_eq!(targets("- ` one\n- [[c]] `"), ["c"]);
        assert_eq!(targets("[[]] [[ ]] [[a\nb]]"), Vec::<String>::new());
    }

    #[test]
    fn rewrites_to_links_that_decode_back() {
        let out = to_markdown("Go to [[My Note (draft)|the *draft*]] now.", |_| false);
        assert_eq!(
            out,
            "Go to [the \\*draft\\*](wiki-new:My%20Note%20%28draft%29) now."
        );
        assert_eq!(
            wiki_target("wiki-new:My%20Note%20%28draft%29").as_deref(),
            Some("My Note (draft)")
        );
        assert_eq!(wiki_target("https://example.test"), None);
        assert_eq!(to_markdown("`[[x]]`", |_| true), "`[[x]]`");
    }
}
