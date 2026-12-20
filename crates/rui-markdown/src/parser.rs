//! Parsing a slice with pulldown-cmark and building the owned model.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::rc::Rc;

use pulldown_cmark::{
    Alignment as CmAlignment, BrokenLink, BrokenLinkCallback, CodeBlockKind, CowStr, Event,
    HeadingLevel, Options, Parser, Tag,
};

use crate::model::{Alignment, Block, Inline, List, ListItem, Table, TaskItem};

const MAX_BLOCK_DEPTH: usize = 32;
const MAX_INLINE_DEPTH: usize = 32;

/// A reference definition value resolved for links.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DefValue {
    pub dest: String,
    pub title: Option<String>,
}

/// A parsed block with its global range and the reference labels it used.
#[derive(Clone, Debug)]
pub(crate) struct ParsedBlock {
    pub block: Block,
    pub range: Range<usize>,
    pub ref_labels: BTreeSet<String>,
}

/// A parsed slice: blocks and the reference definitions found in it.
pub(crate) struct ParsedSlice {
    pub ranges: Vec<Range<usize>>,
    pub defs: Vec<(String, DefValue, Range<usize>)>,
}

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH
}

/// Normalizes a link reference label for lookup.
pub(crate) fn normalize_label(label: &str) -> String {
    label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn line_start_of(src: &str, index: usize) -> usize {
    let bytes = src.as_bytes();
    let mut start = index.min(bytes.len());
    while start > 0 && matches!(bytes[start - 1], b' ' | b'\t') {
        start -= 1;
    }
    start
}

/// Scans a slice for top-level block ranges and reference definitions.
pub(crate) fn scan_slice(src: &str, base: usize) -> ParsedSlice {
    let parser = Parser::new_ext(src, options());
    let defs: Vec<(String, DefValue, Range<usize>)> = parser
        .reference_definitions()
        .iter()
        .map(|(label, def)| {
            (
                normalize_label(label),
                DefValue {
                    dest: def.dest.to_string(),
                    title: def.title.as_ref().map(|s| s.to_string()),
                },
                base + def.span.start..base + def.span.end,
            )
        })
        .collect();
    let mut ranges = Vec::new();
    let mut iter = parser.into_offset_iter();
    while let Some((event, range)) = iter.next() {
        match event {
            Event::Start(_) => {
                let start = line_start_of(src, range.start);
                ranges.push(base + start..base + range.end);
                let mut depth = 1usize;
                for (event, _) in iter.by_ref() {
                    match event {
                        Event::Start(_) => depth += 1,
                        Event::End(_) => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }
            Event::Rule => {
                let start = line_start_of(src, range.start);
                ranges.push(base + start..base + range.end);
            }
            _ => {}
        }
    }
    ParsedSlice { ranges, defs }
}

struct Resolver<'a> {
    known: &'a HashMap<String, DefValue>,
    seen: Rc<RefCell<BTreeSet<String>>>,
}

impl<'input> BrokenLinkCallback<'input> for Resolver<'_> {
    fn handle_broken_link(
        &mut self,
        link: BrokenLink<'input>,
    ) -> Option<(CowStr<'input>, CowStr<'input>)> {
        let key = normalize_label(&link.reference);
        self.seen.borrow_mut().insert(key.clone());
        self.known.get(&key).map(|def| {
            (
                CowStr::from(def.dest.clone()),
                CowStr::from(def.title.clone().unwrap_or_default()),
            )
        })
    }
}

#[derive(Clone, Debug)]
enum TagKind {
    Paragraph,
    Heading(u8),
    BlockQuote,
    CodeBlock(Option<String>),
    HtmlBlock,
    List(Option<u64>),
    Item,
    Table(Vec<Alignment>),
    TableHead,
    TableRow,
    TableCell,
    Emphasis,
    Strong,
    Strikethrough,
    Link {
        target: String,
        title: Option<String>,
    },
    Image {
        target: String,
        title: Option<String>,
    },
    Other,
}

#[derive(Clone, Debug)]
enum Ev {
    Start(TagKind),
    End,
    Text(String),
    Code(String),
    RawHtml(String),
    SoftBreak,
    HardBreak,
    Rule,
    TaskListMarker(bool, Range<usize>),
}

fn to_owned_title(title: &str) -> Option<String> {
    if title.is_empty() {
        None
    } else {
        Some(title.to_string())
    }
}

fn tag_kind(tag: Tag<'_>) -> TagKind {
    match tag {
        Tag::Paragraph => TagKind::Paragraph,
        Tag::Heading { level, .. } => TagKind::Heading(match level {
            HeadingLevel::H1 => 1,
            HeadingLevel::H2 => 2,
            HeadingLevel::H3 => 3,
            HeadingLevel::H4 => 4,
            HeadingLevel::H5 => 5,
            HeadingLevel::H6 => 6,
        }),
        Tag::BlockQuote(_) => TagKind::BlockQuote,
        Tag::CodeBlock(kind) => TagKind::CodeBlock(match kind {
            CodeBlockKind::Indented => None,
            CodeBlockKind::Fenced(info) => {
                info.split_whitespace().next().map(|word| word.to_string())
            }
        }),
        Tag::HtmlBlock => TagKind::HtmlBlock,
        Tag::List(start) => TagKind::List(start),
        Tag::Item => TagKind::Item,
        Tag::Table(alignments) => TagKind::Table(
            alignments
                .into_iter()
                .map(|alignment| match alignment {
                    CmAlignment::None => Alignment::None,
                    CmAlignment::Left => Alignment::Left,
                    CmAlignment::Center => Alignment::Center,
                    CmAlignment::Right => Alignment::Right,
                })
                .collect(),
        ),
        Tag::TableHead => TagKind::TableHead,
        Tag::TableRow => TagKind::TableRow,
        Tag::TableCell => TagKind::TableCell,
        Tag::Emphasis => TagKind::Emphasis,
        Tag::Strong => TagKind::Strong,
        Tag::Strikethrough => TagKind::Strikethrough,
        Tag::Link {
            dest_url, title, ..
        } => TagKind::Link {
            target: dest_url.to_string(),
            title: to_owned_title(&title),
        },
        Tag::Image {
            dest_url, title, ..
        } => TagKind::Image {
            target: dest_url.to_string(),
            title: to_owned_title(&title),
        },
        _ => TagKind::Other,
    }
}

fn convert_event(event: Event<'_>, range: Range<usize>, base: usize) -> Ev {
    match event {
        Event::Start(tag) => Ev::Start(tag_kind(tag)),
        Event::End(_) => Ev::End,
        Event::Text(text) => Ev::Text(text.to_string()),
        Event::Code(code) => Ev::Code(code.to_string()),
        Event::Html(html) | Event::InlineHtml(html) => Ev::RawHtml(html.to_string()),
        Event::SoftBreak => Ev::SoftBreak,
        Event::HardBreak => Ev::HardBreak,
        Event::Rule => Ev::Rule,
        Event::TaskListMarker(checked) => {
            Ev::TaskListMarker(checked, base + range.start..base + range.end)
        }
        _ => Ev::Text(String::new()),
    }
}

/// Parses one top-level block source slice.
pub(crate) fn parse_block_slice(
    src: &str,
    base: usize,
    known: &HashMap<String, DefValue>,
    range_override: Option<Range<usize>>,
) -> Option<ParsedBlock> {
    let seen = Rc::new(RefCell::new(BTreeSet::new()));
    let resolver = Resolver {
        known,
        seen: seen.clone(),
    };
    let parser = Parser::new_with_broken_link_callback(src, options(), Some(resolver));
    let mut events = Vec::new();
    let mut first_range: Option<Range<usize>> = None;
    for (event, range) in parser.into_offset_iter() {
        if first_range.is_none() {
            first_range = Some(base + range.start..base + range.end);
        }
        events.push(convert_event(event, range, base));
    }
    if events.is_empty() {
        return None;
    }
    let mut index = 0;
    let mut task = None;
    let block = if matches!(events.first(), Some(Ev::Rule)) {
        Block::ThematicBreak
    } else {
        parse_block_element(&events, &mut index, 0, &mut task)
    };
    let ref_labels = seen.borrow().clone();
    let range = range_override
        .or(first_range)
        .unwrap_or(base..base + src.len());
    Some(ParsedBlock {
        block,
        range,
        ref_labels,
    })
}

fn is_block_start(kind: &TagKind) -> bool {
    matches!(
        kind,
        TagKind::Paragraph
            | TagKind::Heading(_)
            | TagKind::BlockQuote
            | TagKind::CodeBlock(_)
            | TagKind::HtmlBlock
            | TagKind::List(_)
            | TagKind::Item
            | TagKind::Table(_)
            | TagKind::TableHead
            | TagKind::TableRow
            | TagKind::TableCell
            | TagKind::Other
    )
}

fn parse_block_sequence(
    events: &[Ev],
    index: &mut usize,
    depth: usize,
    task: &mut Option<TaskItem>,
    stop_at_end: bool,
) -> Vec<Block> {
    let mut blocks = Vec::new();
    while *index < events.len() {
        match &events[*index] {
            Ev::End => {
                if stop_at_end {
                    *index += 1;
                }
                break;
            }
            Ev::Start(kind) if is_block_start(kind) => {
                blocks.push(parse_block_element(events, index, depth, task));
            }
            Ev::Rule => {
                blocks.push(Block::ThematicBreak);
                *index += 1;
            }
            Ev::TaskListMarker(checked, range) => {
                if task.is_none() {
                    *task = Some(TaskItem {
                        checked: *checked,
                        marker: range.clone(),
                    });
                }
                *index += 1;
            }
            Ev::Start(_)
            | Ev::Text(_)
            | Ev::Code(_)
            | Ev::RawHtml(_)
            | Ev::SoftBreak
            | Ev::HardBreak => {
                let inlines = parse_inline_container(events, index, depth, task, false, true);
                if !inlines.is_empty() {
                    blocks.push(Block::Paragraph { inlines });
                }
            }
        }
    }
    blocks
}

fn parse_block_element(
    events: &[Ev],
    index: &mut usize,
    depth: usize,
    task: &mut Option<TaskItem>,
) -> Block {
    let kind = match &events[*index] {
        Ev::Start(kind) => kind.clone(),
        _ => {
            *index += 1;
            return Block::Paragraph {
                inlines: Vec::new(),
            };
        }
    };
    *index += 1;
    match kind {
        TagKind::Paragraph => {
            let inlines = parse_inline_container(events, index, depth, task, false, false);
            consume_end(events, index);
            Block::Paragraph { inlines }
        }
        TagKind::Heading(level) => {
            let inlines = parse_inline_container(events, index, depth, task, false, false);
            consume_end(events, index);
            Block::Heading { level, inlines }
        }
        TagKind::CodeBlock(language) => {
            let mut text = String::new();
            while *index < events.len() {
                match &events[*index] {
                    Ev::End => {
                        *index += 1;
                        break;
                    }
                    Ev::Text(chunk) | Ev::RawHtml(chunk) => text.push_str(chunk),
                    _ => {}
                }
                *index += 1;
            }
            Block::CodeBlock { language, text }
        }
        TagKind::BlockQuote => {
            if depth < MAX_BLOCK_DEPTH {
                let blocks = parse_block_sequence(events, index, depth + 1, task, true);
                Block::Quote { blocks }
            } else {
                let text = flatten_block_container(events, index);
                Block::Paragraph {
                    inlines: plain_paragraph(text),
                }
            }
        }
        TagKind::List(start) => {
            if depth >= MAX_BLOCK_DEPTH {
                let text = flatten_block_container(events, index);
                return Block::Paragraph {
                    inlines: plain_paragraph(text),
                };
            }
            let ordered = start.is_some();
            let mut items = Vec::new();
            let mut loose = false;
            while *index < events.len() {
                match &events[*index] {
                    Ev::Start(TagKind::Item) => {
                        *index += 1;
                        if item_has_direct_paragraph(events, *index) {
                            loose = true;
                        }
                        let mut item_task = None;
                        let blocks =
                            parse_block_sequence(events, index, depth + 1, &mut item_task, true);
                        items.push(ListItem {
                            task: item_task,
                            blocks,
                        });
                    }
                    Ev::End => {
                        *index += 1;
                        break;
                    }
                    _ => *index += 1,
                }
            }
            Block::List(List {
                ordered,
                start: start.unwrap_or(1),
                tight: !loose,
                items,
            })
        }
        TagKind::Table(alignments) => {
            let mut head = Vec::new();
            let mut rows = Vec::new();
            while *index < events.len() {
                match &events[*index] {
                    Ev::Start(TagKind::TableHead) => {
                        *index += 1;
                        head = parse_table_row(events, index, depth, task);
                    }
                    Ev::Start(TagKind::TableRow) => {
                        *index += 1;
                        rows.push(parse_table_row(events, index, depth, task));
                    }
                    Ev::End => {
                        *index += 1;
                        break;
                    }
                    _ => *index += 1,
                }
            }
            Block::Table(Table {
                alignments,
                head,
                rows,
            })
        }
        TagKind::HtmlBlock => {
            let mut text = String::new();
            while *index < events.len() {
                match &events[*index] {
                    Ev::End => {
                        *index += 1;
                        break;
                    }
                    Ev::RawHtml(chunk) | Ev::Text(chunk) => text.push_str(chunk),
                    _ => {}
                }
                *index += 1;
            }
            let text = text.trim_end_matches(['\n', '\r']).to_string();
            Block::Paragraph {
                inlines: vec![Inline::Text(text)],
            }
        }
        TagKind::Other => {
            let _ = flatten_block_container(events, index);
            Block::Paragraph {
                inlines: Vec::new(),
            }
        }
        TagKind::Item | TagKind::TableHead | TagKind::TableRow | TagKind::TableCell => {
            let _ = flatten_block_container(events, index);
            Block::Paragraph {
                inlines: Vec::new(),
            }
        }
        TagKind::Emphasis
        | TagKind::Strong
        | TagKind::Strikethrough
        | TagKind::Link { .. }
        | TagKind::Image { .. } => {
            let _ = flatten_block_container(events, index);
            Block::Paragraph {
                inlines: Vec::new(),
            }
        }
    }
}

fn plain_paragraph(text: String) -> Vec<Inline> {
    if text.is_empty() {
        Vec::new()
    } else {
        vec![Inline::Text(text)]
    }
}

fn item_has_direct_paragraph(events: &[Ev], start: usize) -> bool {
    let mut index = start;
    let mut depth = 0usize;
    while index < events.len() {
        match &events[index] {
            Ev::Start(kind) => {
                if depth == 0 && matches!(kind, TagKind::Paragraph) {
                    return true;
                }
                depth += 1;
            }
            Ev::End => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
            _ => {}
        }
        index += 1;
    }
    false
}

fn parse_table_row(
    events: &[Ev],
    index: &mut usize,
    depth: usize,
    task: &mut Option<TaskItem>,
) -> Vec<Vec<Inline>> {
    let mut cells = Vec::new();
    while *index < events.len() {
        match &events[*index] {
            Ev::Start(TagKind::TableCell) => {
                *index += 1;
                cells.push(parse_inline_container(
                    events,
                    index,
                    depth + 1,
                    task,
                    false,
                    false,
                ));
                consume_end(events, index);
            }
            Ev::End => {
                *index += 1;
                break;
            }
            _ => *index += 1,
        }
    }
    cells
}

fn flatten_block_container(events: &[Ev], index: &mut usize) -> String {
    let mut text = String::new();
    let mut balance = 1usize;
    while *index < events.len() {
        match &events[*index] {
            Ev::Start(_) => balance += 1,
            Ev::End => {
                balance -= 1;
                *index += 1;
                if balance == 0 {
                    break;
                }
                continue;
            }
            Ev::Text(chunk) | Ev::Code(chunk) | Ev::RawHtml(chunk) => text.push_str(chunk),
            Ev::SoftBreak | Ev::HardBreak => text.push(' '),
            _ => {}
        }
        *index += 1;
    }
    text.trim_end().to_string()
}

fn consume_end(events: &[Ev], index: &mut usize) {
    if *index < events.len() && matches!(events[*index], Ev::End) {
        *index += 1;
    }
}

fn parse_inline_container(
    events: &[Ev],
    index: &mut usize,
    depth: usize,
    task: &mut Option<TaskItem>,
    in_link: bool,
    stop_at_block: bool,
) -> Vec<Inline> {
    let mut out = Vec::new();
    while *index < events.len() {
        match &events[*index] {
            Ev::End => break,
            Ev::Start(kind) if stop_at_block && is_block_start(kind) => break,
            Ev::Text(text) => {
                push_text(text, !in_link, &mut out);
                *index += 1;
            }
            Ev::Code(code) => {
                out.push(Inline::Code(code.clone()));
                *index += 1;
            }
            Ev::RawHtml(html) => {
                push_literal_text(html, &mut out);
                *index += 1;
            }
            Ev::SoftBreak => {
                out.push(Inline::SoftBreak);
                *index += 1;
            }
            Ev::HardBreak => {
                out.push(Inline::HardBreak);
                *index += 1;
            }
            Ev::TaskListMarker(checked, range) => {
                if task.is_none() {
                    *task = Some(TaskItem {
                        checked: *checked,
                        marker: range.clone(),
                    });
                }
                *index += 1;
            }
            Ev::Rule => *index += 1,
            Ev::Start(kind) => {
                let kind = kind.clone();
                *index += 1;
                match kind {
                    TagKind::Emphasis
                    | TagKind::Strong
                    | TagKind::Strikethrough
                    | TagKind::Link { .. }
                    | TagKind::Image { .. }
                        if depth < MAX_INLINE_DEPTH =>
                    {
                        match kind {
                            TagKind::Emphasis => {
                                let inner = parse_inline_container(
                                    events,
                                    index,
                                    depth + 1,
                                    task,
                                    in_link,
                                    false,
                                );
                                consume_end(events, index);
                                out.push(Inline::Emphasis(inner));
                            }
                            TagKind::Strong => {
                                let inner = parse_inline_container(
                                    events,
                                    index,
                                    depth + 1,
                                    task,
                                    in_link,
                                    false,
                                );
                                consume_end(events, index);
                                out.push(Inline::Strong(inner));
                            }
                            TagKind::Strikethrough => {
                                let inner = parse_inline_container(
                                    events,
                                    index,
                                    depth + 1,
                                    task,
                                    in_link,
                                    false,
                                );
                                consume_end(events, index);
                                out.push(Inline::Strikethrough(inner));
                            }
                            TagKind::Link { target, title } => {
                                let text = parse_inline_container(
                                    events,
                                    index,
                                    depth + 1,
                                    task,
                                    true,
                                    false,
                                );
                                consume_end(events, index);
                                out.push(Inline::Link {
                                    text,
                                    target,
                                    title,
                                });
                            }
                            TagKind::Image { target, title } => {
                                let alt = collect_flattened_text(events, index, task);
                                out.push(Inline::Image { alt, target, title });
                            }
                            _ => unreachable!(),
                        }
                    }
                    _ => {
                        let text = collect_flattened_text(events, index, task);
                        if !text.is_empty() {
                            push_literal_text(&text, &mut out);
                        }
                    }
                }
            }
        }
    }
    out
}

fn collect_flattened_text(events: &[Ev], index: &mut usize, task: &mut Option<TaskItem>) -> String {
    let mut text = String::new();
    let mut balance = 1usize;
    while *index < events.len() {
        match &events[*index] {
            Ev::Start(_) => balance += 1,
            Ev::End => {
                balance -= 1;
                *index += 1;
                if balance == 0 {
                    break;
                }
                continue;
            }
            Ev::Text(chunk) | Ev::Code(chunk) | Ev::RawHtml(chunk) => text.push_str(chunk),
            Ev::SoftBreak | Ev::HardBreak => text.push(' '),
            Ev::TaskListMarker(checked, range) if task.is_none() => {
                *task = Some(TaskItem {
                    checked: *checked,
                    marker: range.clone(),
                });
            }
            _ => {}
        }
        *index += 1;
    }
    text
}

fn push_literal_text(text: &str, out: &mut Vec<Inline>) {
    if text.is_empty() {
        return;
    }
    if let Some(Inline::Text(previous)) = out.last_mut() {
        previous.push_str(text);
    } else {
        out.push(Inline::Text(text.to_string()));
    }
}

fn push_text(text: &str, autolink: bool, out: &mut Vec<Inline>) {
    if !autolink {
        push_literal_text(text, out);
        return;
    }
    let mut cursor = 0usize;
    while cursor < text.len() {
        let rest = &text[cursor..];
        let http = rest.find("http://").map(|p| (p, "http://"));
        let https = rest.find("https://").map(|p| (p, "https://"));
        let next = match (http, https) {
            (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        let Some((relative, scheme)) = next else {
            push_literal_text(&text[cursor..], out);
            break;
        };
        let start = cursor + relative;
        let boundary = start == 0
            || text[..start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_whitespace() || "([{<*_~\"'".contains(c));
        if !boundary {
            push_literal_text(&text[cursor..start + scheme.len()], out);
            cursor = start + scheme.len();
            continue;
        }
        let after_scheme = start + scheme.len();
        let end = text[after_scheme..]
            .char_indices()
            .find(|(_, c)| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\''))
            .map(|(offset, _)| after_scheme + offset)
            .unwrap_or(text.len());
        let mut trimmed = text[start..end].trim_end_matches(['.', ',', ';', ':', '!', '?']);
        if trimmed.ends_with(')') {
            let opens = trimmed.matches('(').count();
            let closes = trimmed.matches(')').count();
            if closes > opens {
                trimmed = &trimmed[..trimmed.len() - 1];
                trimmed = trimmed.trim_end_matches(['.', ',', ';', ':', '!', '?']);
            }
        }
        if trimmed.len() <= scheme.len() {
            push_literal_text(&text[cursor..end], out);
            cursor = end.max(cursor + 1);
            continue;
        }
        let url_end = start + trimmed.len();
        if start > cursor {
            push_literal_text(&text[cursor..start], out);
        }
        out.push(Inline::Link {
            text: vec![Inline::Text(trimmed.to_string())],
            target: trimmed.to_string(),
            title: None,
        });
        cursor = url_end;
    }
}

fn repair_trailing_link(core: &str) -> String {
    let bytes = core.as_bytes();
    let mut open = None;
    for index in (0..bytes.len()).rev() {
        if bytes[index] == b'[' {
            let mut backslashes = 0usize;
            let mut before = index;
            while before > 0 && bytes[before - 1] == b'\\' {
                backslashes += 1;
                before -= 1;
            }
            if backslashes.is_multiple_of(2) {
                open = Some(index);
                break;
            }
        }
    }
    let Some(open) = open else {
        return core.to_string();
    };
    let after_open = &core[open + 1..];
    let Some(close_rel) = after_open.find(']') else {
        let mut out = String::with_capacity(core.len() - 1);
        out.push_str(&core[..open]);
        out.push_str(after_open);
        return out;
    };
    let close = open + 1 + close_rel;
    let after_close = &core[close + 1..];
    if after_close.is_empty() {
        let mut out = String::with_capacity(core.len() - 2);
        out.push_str(&core[..open]);
        out.push_str(&core[open + 1..close]);
        return out;
    }
    if let Some(rest) = after_close.strip_prefix('(')
        && !rest.contains(')')
    {
        let mut out = String::with_capacity(close);
        out.push_str(&core[..open]);
        out.push_str(&core[open + 1..close]);
        return out;
    }
    core.to_string()
}

struct OpenDelimiter {
    marker: String,
    start: usize,
    content_start: usize,
}

fn repair_inline(core: &str) -> String {
    let mut core = repair_trailing_link(core);
    let mut stack: Vec<OpenDelimiter> = Vec::new();
    let mut index = 0usize;
    while index < core.len() {
        let Some(ch) = core[index..].chars().next() else {
            break;
        };
        if ch == '\\' {
            index += 1;
            if index < core.len() {
                index += core[index..].chars().next().map_or(1, char::len_utf8);
            }
            continue;
        }
        if ch == '`' {
            let run = core[index..].bytes().take_while(|b| *b == b'`').count();
            let mut search = index + run;
            let mut found = None;
            while search < core.len() {
                if core.as_bytes()[search] == b'`' {
                    let count = core.as_bytes()[search..]
                        .iter()
                        .take_while(|b| **b == b'`')
                        .count();
                    if count == run {
                        found = Some(search + count);
                        break;
                    }
                    search += count;
                } else {
                    search += core[search..].chars().next().map_or(1, char::len_utf8);
                }
            }
            if let Some(end) = found {
                index = end;
                continue;
            }
            stack.push(OpenDelimiter {
                marker: "`".repeat(run),
                start: index,
                content_start: index + run,
            });
            break;
        }
        if ch == '*' || ch == '~' {
            let double = core.as_bytes().get(index + 1) == Some(&(ch as u8));
            let marker = if double {
                if ch == '*' { "**" } else { "~~" }.to_string()
            } else {
                ch.to_string()
            };
            let length = marker.len();
            let prev = core[..index].chars().next_back();
            let next = core[index + length..].chars().next();
            let prev_nonspace = prev.is_some_and(|c| !c.is_whitespace());
            let next_nonspace = next.is_some_and(|c| !c.is_whitespace());
            let closes = stack
                .last()
                .is_some_and(|open| open.marker == marker && prev_nonspace);
            if closes {
                stack.pop();
            } else if index + length == core.len() {
                stack.push(OpenDelimiter {
                    marker,
                    start: index,
                    content_start: index + length,
                });
                index += length;
                continue;
            } else if next_nonspace {
                stack.push(OpenDelimiter {
                    marker,
                    start: index,
                    content_start: index + length,
                });
            }
            index += length;
            continue;
        }
        index += ch.len_utf8();
    }
    let mut len = core.len();
    while let Some(top) = stack.last() {
        if top.content_start >= len {
            len = top.start;
            core.truncate(top.start);
            stack.pop();
        } else {
            break;
        }
    }
    for open in stack.iter().rev() {
        core.push_str(&open.marker);
    }
    core
}

fn strip_partial_fence_line(source: &str) -> Option<&str> {
    let content = source.trim_end_matches(['\n', '\r']);
    if content.is_empty() {
        return None;
    }
    let line_start = content.rfind('\n').map_or(0, |p| p + 1);
    let line = &content[line_start..];
    let fence_rest = line.trim_start_matches(' ');
    let leading = line.len() - fence_rest.len();
    if leading <= 3 {
        let marker = fence_rest.chars().next();
        if matches!(marker, Some('`') | Some('~')) {
            let marker_char = marker.unwrap_or('`');
            let count = fence_rest.chars().take_while(|c| *c == marker_char).count();
            let rest = &fence_rest[count..];
            if (1..=2).contains(&count) && rest.trim().is_empty() {
                return Some(&source[..line_start]);
            }
        }
    }
    None
}

fn strip_partial_block_line(source: &str) -> Option<&str> {
    if let Some(stem) = strip_partial_fence_line(source) {
        return Some(stem);
    }
    let content = source.trim_end_matches(['\n', '\r']);
    if content.is_empty() {
        return None;
    }
    let line_start = content.rfind('\n').map_or(0, |p| p + 1);
    let line = &content[line_start..];
    let previous = if line_start > 0 {
        let before = &content[..line_start - 1];
        before.rsplit('\n').next().unwrap_or("")
    } else {
        ""
    };
    let delimiter_chars = line
        .chars()
        .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'));
    let has_delimiter = line.contains('-') || line.contains(':');
    if delimiter_chars
        && !line.trim().is_empty()
        && (line.contains('|') || previous.contains('|'))
        && (has_delimiter || line.contains('|'))
    {
        return Some(&source[..line_start]);
    }
    None
}

fn is_fenced_code(slice: &str) -> bool {
    let first = slice.lines().next().unwrap_or("");
    let trimmed = first.trim_start_matches(' ');
    let leading = first.len() - trimmed.len();
    leading <= 3 && (trimmed.starts_with("```") || trimmed.starts_with("~~~"))
}

/// Applies streaming repair to the last open block source.
pub(crate) fn repair_open_source(slice: &str, raw: &Block) -> Option<String> {
    if matches!(raw, Block::CodeBlock { .. }) {
        if is_fenced_code(slice)
            && let Some(stem) = strip_partial_fence_line(slice)
        {
            return Some(stem.to_string());
        }
        return Some(slice.to_string());
    }
    let mut working = slice;
    if !matches!(raw, Block::Table(_))
        && let Some(stem) = strip_partial_block_line(working)
    {
        working = stem;
    }
    if working.trim().is_empty() {
        return None;
    }
    let end = working.trim_end().len();
    let (core, tail) = working.split_at(end);
    let mut repaired = repair_inline(core);
    repaired.push_str(tail);
    Some(repaired)
}
