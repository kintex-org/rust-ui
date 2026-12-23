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

/// The last leaf of a block that streaming repair can target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RepairLeaf {
    Inline(Range<usize>),
    Code,
    Html,
    None,
}

/// A parsed block with its global range and the reference labels it used.
#[derive(Clone, Debug)]
pub(crate) struct ParsedBlock {
    pub block: Block,
    pub range: Range<usize>,
    pub ref_labels: BTreeSet<String>,
    pub leaf: RepairLeaf,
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

#[derive(Clone, Copy)]
enum LeafFrame {
    Wrapper { start: Option<usize>, end: usize },
    Other,
    Ignore,
}

fn extend_range(start: &mut Option<usize>, end: &mut usize, range: &Range<usize>) {
    if start.is_none_or(|value| range.start < value) {
        *start = Some(range.start);
    }
    if range.end > *end {
        *end = range.end;
    }
}

fn find_last_leaf(events: &[Ev], ranges: &[Range<usize>]) -> RepairLeaf {
    let mut stack: Vec<LeafFrame> = Vec::new();
    let mut inline_depth = 0usize;
    let mut implicit: Option<(usize, usize)> = None;
    let mut last = RepairLeaf::None;
    let mut index = 0usize;
    while index < events.len() {
        let range = &ranges[index];
        match &events[index] {
            Ev::Start(kind) if is_block_start(kind) => {
                if let Some((start, end)) = implicit.take() {
                    last = RepairLeaf::Inline(start..end);
                }
                match kind {
                    TagKind::Paragraph | TagKind::Heading(_) | TagKind::TableCell => {
                        stack.push(LeafFrame::Wrapper {
                            start: None,
                            end: 0,
                        });
                    }
                    TagKind::CodeBlock(_) => {
                        last = RepairLeaf::Code;
                        stack.push(LeafFrame::Ignore);
                    }
                    TagKind::HtmlBlock => {
                        last = RepairLeaf::Html;
                        stack.push(LeafFrame::Ignore);
                    }
                    _ => stack.push(LeafFrame::Other),
                }
            }
            Ev::Rule => {
                implicit = None;
                last = RepairLeaf::None;
            }
            Ev::End => {
                if inline_depth > 0 {
                    inline_depth -= 1;
                    match stack.last_mut() {
                        Some(LeafFrame::Wrapper { start, end }) => {
                            extend_range(start, end, range);
                        }
                        Some(LeafFrame::Ignore) => {}
                        _ => match &mut implicit {
                            Some((start, end)) => {
                                if range.start < *start {
                                    *start = range.start;
                                }
                                if range.end > *end {
                                    *end = range.end;
                                }
                            }
                            None => implicit = Some((range.start, range.end)),
                        },
                    }
                } else {
                    if let Some((start, end)) = implicit.take() {
                        last = RepairLeaf::Inline(start..end);
                    }
                    if let Some(LeafFrame::Wrapper { start, end }) = stack.pop()
                        && let Some(start) = start
                        && end > start
                    {
                        last = RepairLeaf::Inline(start..end);
                    }
                }
            }
            Ev::TaskListMarker(..) => {
                if let Some((start, end)) = implicit.take() {
                    last = RepairLeaf::Inline(start..end);
                }
            }
            Ev::Start(_) => {
                if matches!(stack.last(), Some(LeafFrame::Ignore)) {
                    index += 1;
                    continue;
                }
                inline_depth += 1;
                match stack.last_mut() {
                    Some(LeafFrame::Wrapper { start, end }) => extend_range(start, end, range),
                    Some(LeafFrame::Ignore) => {}
                    _ => match &mut implicit {
                        Some((start, end)) => {
                            if range.start < *start {
                                *start = range.start;
                            }
                            if range.end > *end {
                                *end = range.end;
                            }
                        }
                        None => implicit = Some((range.start, range.end)),
                    },
                }
            }
            Ev::Text(_) | Ev::Code(_) | Ev::RawHtml(_) | Ev::SoftBreak | Ev::HardBreak => {
                if matches!(stack.last(), Some(LeafFrame::Ignore)) {
                    index += 1;
                    continue;
                }
                match stack.last_mut() {
                    Some(LeafFrame::Wrapper { start, end }) => extend_range(start, end, range),
                    Some(LeafFrame::Ignore) => {}
                    _ => match &mut implicit {
                        Some((start, end)) => {
                            if range.start < *start {
                                *start = range.start;
                            }
                            if range.end > *end {
                                *end = range.end;
                            }
                        }
                        None => implicit = Some((range.start, range.end)),
                    },
                }
            }
        }
        index += 1;
    }
    if let Some((start, end)) = implicit
        && end > start
    {
        last = RepairLeaf::Inline(start..end);
    }
    if let RepairLeaf::Inline(range) = &last
        && range.start >= range.end
    {
        return RepairLeaf::None;
    }
    last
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
    let mut ranges = Vec::new();
    let mut first_range: Option<Range<usize>> = None;
    for (event, range) in parser.into_offset_iter() {
        if first_range.is_none() {
            first_range = Some(base + range.start..base + range.end);
        }
        ranges.push(base + range.start..base + range.end);
        events.push(convert_event(event, range, base));
    }
    if events.is_empty() {
        return None;
    }
    let leaf = find_last_leaf(&events, &ranges);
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
        leaf,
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

fn flush_text(pending: &mut String, in_link: bool, out: &mut Vec<Inline>) {
    if !pending.is_empty() {
        let text = std::mem::take(pending);
        push_text(&text, !in_link, out);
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
    let mut pending = String::new();
    while *index < events.len() {
        if let Ev::Text(text) = &events[*index] {
            pending.push_str(text);
            *index += 1;
            continue;
        }
        flush_text(&mut pending, in_link, &mut out);
        match &events[*index] {
            Ev::End => break,
            Ev::Start(kind) if stop_at_block && is_block_start(kind) => break,
            Ev::Text(_) => unreachable!(),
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
    flush_text(&mut pending, in_link, &mut out);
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

struct Bracket {
    open: usize,
    image_start: Option<usize>,
    close: Option<usize>,
}

struct IncompleteLink {
    bracket: Bracket,
    close: usize,
}

struct OpenDelimiter {
    ch: char,
    remaining: usize,
    start: usize,
    content_start: usize,
}

fn is_space(value: Option<char>) -> bool {
    value.is_none_or(char::is_whitespace)
}

fn is_punct(value: Option<char>) -> bool {
    value.is_some_and(|c| c.is_ascii_punctuation())
}

fn find_closing_backticks(
    core: &str,
    start: usize,
    run: usize,
    scanned: &mut usize,
) -> Option<usize> {
    let bytes = core.as_bytes();
    let mut index = start;
    while index < bytes.len() {
        *scanned += 1;
        if bytes[index] == b'`' {
            let count = bytes[index..].iter().take_while(|b| **b == b'`').count();
            *scanned += count;
            if count == run {
                return Some(index + count);
            }
            index += count;
        } else {
            let len = core[index..].chars().next().map_or(1, char::len_utf8);
            index += len;
            *scanned += len.saturating_sub(1);
        }
    }
    None
}

fn scan_link_target(core: &str, open: usize, scanned: &mut usize) -> Option<usize> {
    let bytes = core.as_bytes();
    let mut depth = 0usize;
    let mut index = open;
    while index < bytes.len() {
        *scanned += 1;
        match bytes[index] {
            b'\\' => {
                index += 1;
                if index < bytes.len() {
                    let len = core[index..].chars().next().map_or(1, char::len_utf8);
                    index += len;
                }
            }
            b'(' => {
                depth += 1;
                index += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                index += 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {
                let len = core[index..].chars().next().map_or(1, char::len_utf8);
                index += len;
                *scanned += len.saturating_sub(1);
            }
        }
    }
    None
}

fn repair_inline(core: &str) -> String {
    let mut scanned = 0usize;
    repair_inline_impl(core, &mut scanned)
}

#[cfg(test)]
pub(crate) fn repair_inline_measured(core: &str) -> (String, usize) {
    let mut scanned = 0usize;
    let repaired = repair_inline_impl(core, &mut scanned);
    (repaired, scanned)
}

fn map_without_deletions(merged: &[Range<usize>], prefix: &[usize], pos: usize) -> (bool, usize) {
    let index = merged.partition_point(|range| range.end <= pos);
    let mut removed = prefix[index];
    let mut deleted = false;
    if let Some(range) = merged.get(index)
        && range.start <= pos
        && pos < range.end
    {
        deleted = true;
        removed += pos - range.start;
    }
    (deleted, pos - removed)
}

fn repair_inline_impl(core: &str, scanned: &mut usize) -> String {
    let bytes = core.as_bytes();
    let mut brackets: Vec<Bracket> = Vec::new();
    let mut delimiters: Vec<OpenDelimiter> = Vec::new();
    let mut edits: Vec<Range<usize>> = Vec::new();
    let mut incomplete: Option<IncompleteLink> = None;
    let mut trailing_closed: Option<Bracket> = None;
    let mut trailing_bang: Option<usize> = None;
    let mut last_escaped: Option<usize> = None;
    let mut index = 0usize;
    while index < core.len() {
        *scanned += 1;
        let Some(ch) = core[index..].chars().next() else {
            break;
        };
        if ch == '\\' {
            index += 1;
            if index < core.len() {
                let escaped = index;
                let len = core[index..].chars().next().map_or(1, char::len_utf8);
                index += len;
                last_escaped = Some(escaped);
            }
            continue;
        }
        if ch == '`' {
            let run = bytes[index..].iter().take_while(|b| **b == b'`').count();
            *scanned += run;
            let after = index + run;
            if let Some(end) = find_closing_backticks(core, after, run, scanned) {
                index = end;
                continue;
            }
            delimiters.push(OpenDelimiter {
                ch: '`',
                remaining: run,
                start: index,
                content_start: after,
            });
            break;
        }
        if ch == '[' {
            let image_start =
                if index > 0 && bytes[index - 1] == b'!' && last_escaped != Some(index - 1) {
                    Some(index - 1)
                } else {
                    None
                };
            brackets.push(Bracket {
                open: index,
                image_start,
                close: None,
            });
            index += 1;
            continue;
        }
        if ch == ']' {
            if let Some(mut bracket) = brackets.pop() {
                bracket.close = Some(index);
                let next = index + 1;
                if bytes.get(next) == Some(&b'(') {
                    if let Some(end) = scan_link_target(core, next, scanned) {
                        index = end;
                        continue;
                    }
                    incomplete = Some(IncompleteLink {
                        bracket,
                        close: index,
                    });
                    break;
                }
                if next == core.len() {
                    trailing_closed = Some(bracket);
                }
            }
            index += 1;
            continue;
        }
        if ch == '!' {
            if index + 1 == core.len() && last_escaped != Some(index) {
                trailing_bang = Some(index);
            }
            index += 1;
            continue;
        }
        if ch == '*' || ch == '_' || ch == '~' {
            let run = bytes[index..]
                .iter()
                .take_while(|b| **b == ch as u8)
                .count();
            *scanned += run;
            let prev = core[..index].chars().next_back();
            let next = core[index + run..].chars().next();
            let left = !is_space(next) && (!is_punct(next) || is_space(prev) || is_punct(prev));
            let right = !is_space(prev) && (!is_punct(prev) || is_space(next) || is_punct(next));
            let (can_open, can_close) = if ch == '_' {
                (
                    left && (!right || is_punct(prev)),
                    right && (!left || is_punct(next)),
                )
            } else {
                (left, right)
            };
            let mut remaining = if can_close { run } else { 0 };
            while remaining > 0 {
                let Some(position) = delimiters
                    .iter()
                    .rposition(|open| open.ch == ch && open.remaining > 0)
                else {
                    break;
                };
                if remaining >= delimiters[position].remaining {
                    remaining -= delimiters[position].remaining;
                    delimiters[position].remaining = 0;
                } else {
                    delimiters[position].remaining -= remaining;
                    remaining = 0;
                }
            }
            let open_len = if can_close { remaining } else { run };
            if (index + run == core.len() || can_open) && open_len > 0 {
                delimiters.push(OpenDelimiter {
                    ch,
                    remaining: open_len,
                    start: index,
                    content_start: index + run,
                });
            }
            index += run;
            continue;
        }
        index += ch.len_utf8();
    }

    let add_open = |bracket: &Bracket, edits: &mut Vec<Range<usize>>| -> bool {
        if let Some(start) = bracket.image_start {
            edits.push(start..core.len());
            true
        } else {
            edits.push(bracket.open..bracket.open + 1);
            false
        }
    };
    let mut covered = false;
    if incomplete.is_some() || trailing_closed.is_some() {
        for outer in &brackets {
            if add_open(outer, &mut edits) {
                covered = true;
                break;
            }
        }
    }
    if !covered {
        if let Some(incomplete) = incomplete {
            let bracket = incomplete.bracket;
            if let Some(start) = bracket.image_start {
                edits.push(start..core.len());
            } else {
                edits.push(bracket.open..bracket.open + 1);
                edits.push(incomplete.close..core.len());
            }
        } else if let Some(bracket) = trailing_closed {
            if let Some(start) = bracket.image_start {
                edits.push(start..core.len());
            } else {
                edits.push(bracket.open..bracket.open + 1);
                if let Some(close) = bracket.close {
                    edits.push(close..close + 1);
                }
            }
        } else {
            for bracket in &brackets {
                if add_open(bracket, &mut edits) {
                    break;
                }
            }
        }
    }
    if let Some(index) = trailing_bang {
        edits.push(index..index + 1);
    }

    edits.retain(|range| range.start < range.end && range.start < core.len());
    for range in &mut edits {
        range.end = range.end.min(core.len());
    }
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(edits.len());
    for range in edits {
        if let Some(last) = merged.last_mut()
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    let mut prefix = Vec::with_capacity(merged.len() + 1);
    prefix.push(0usize);
    for range in &merged {
        prefix.push(prefix.last().copied().unwrap_or(0) + (range.end - range.start));
    }
    let mut edited = String::with_capacity(core.len());
    let mut cursor = 0usize;
    for range in &merged {
        if range.start > cursor {
            edited.push_str(&core[cursor..range.start]);
        }
        cursor = range.end;
    }
    if cursor < core.len() {
        edited.push_str(&core[cursor..]);
    }
    *scanned += core.len();

    delimiters.retain(|open| open.remaining > 0);
    let mut mapped: Vec<OpenDelimiter> = Vec::with_capacity(delimiters.len());
    for open in delimiters {
        let (deleted, start) = map_without_deletions(&merged, &prefix, open.start);
        if deleted {
            continue;
        }
        let (_, content_start) = map_without_deletions(&merged, &prefix, open.content_start);
        let content_start = content_start.clamp(start, edited.len());
        if start <= edited.len()
            && edited.is_char_boundary(start)
            && edited.is_char_boundary(content_start)
        {
            mapped.push(OpenDelimiter {
                ch: open.ch,
                remaining: open.remaining,
                start,
                content_start,
            });
        }
    }
    *scanned += mapped.len();

    let mut len = edited.len();
    while let Some(top) = mapped.last() {
        if top.content_start >= len {
            len = top.start;
            edited.truncate(top.start);
            mapped.pop();
        } else {
            break;
        }
    }
    for open in mapped.iter().rev() {
        for _ in 0..open.remaining {
            edited.push(open.ch);
        }
    }
    edited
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

fn strip_trailing_partial_fence_line(source: &str) -> Option<&str> {
    let content = source.trim_end_matches(['\n', '\r']);
    if content.is_empty() {
        return None;
    }
    let line_start = content.rfind('\n').map_or(0, |p| p + 1);
    let line = &content[line_start..];
    let cleaned = line.trim_start_matches([' ', '\t', '>']);
    let marker = cleaned.chars().next();
    if matches!(marker, Some('`') | Some('~')) {
        let marker_char = marker.unwrap_or('`');
        let count = cleaned.chars().take_while(|c| *c == marker_char).count();
        let rest = &cleaned[count..];
        if (1..=2).contains(&count) && rest.trim().is_empty() {
            return Some(&source[..line_start]);
        }
    }
    None
}

fn strip_partial_delimiter_line(source: &str) -> Option<&str> {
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

fn trailing_line_start(source: &str) -> Option<usize> {
    let content = source.trim_end_matches(['\n', '\r']);
    if content.is_empty() {
        return None;
    }
    Some(content.rfind('\n').map_or(0, |p| p + 1))
}

fn is_incomplete_task_marker(text: &str) -> bool {
    matches!(text.trim(), "[" | "[x" | "[X" | "[ ]" | "[x]" | "[X]")
}

fn is_partial_block_marker(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return false;
    }
    let trimmed = trimmed.trim_end_matches([' ', '\t']);
    if trimmed.chars().all(|c| c == '#') {
        return true;
    }
    if trimmed.chars().all(|c| c == '-') || trimmed.chars().all(|c| c == '=') {
        return true;
    }
    if matches!(trimmed, "+" | "*") {
        return true;
    }
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digits) {
        let rest = &trimmed[digits..];
        return rest.is_empty() || matches!(rest, "." | ")");
    }
    false
}

fn looks_like_delimiter_prefix(line: &str) -> bool {
    !line.trim().is_empty()
        && line
            .chars()
            .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
}

fn pipe_lines_decided_not_table(source: &str) -> bool {
    let lines: Vec<&str> = source.split('\n').collect();
    for pair in lines.windows(2) {
        let line = pair[0];
        let next = pair[1];
        let rest = line.trim_start_matches(' ');
        let leading = line.len() - rest.len();
        if leading <= 3 && rest.starts_with('|') {
            if next.trim().is_empty() {
                continue;
            }
            if !looks_like_delimiter_prefix(next) {
                return true;
            }
        }
    }
    false
}

fn tail_is_closing(tail: &str) -> bool {
    let mut pipes = 0usize;
    for ch in tail.chars() {
        if ch.is_whitespace() {
            continue;
        }
        if ch == '|' {
            pipes += 1;
            if pipes > 1 {
                return false;
            }
        } else {
            return false;
        }
    }
    true
}

fn strip_unfinished_block_lines(mut source: &str, allow_pipes: bool, allow_partial: bool) -> &str {
    if allow_pipes && !pipe_lines_decided_not_table(source) {
        while let Some(line_start) = trailing_line_start(source) {
            let content = source.trim_end_matches(['\n', '\r']);
            let line = &content[line_start..];
            let rest = line.trim_start_matches(' ');
            let leading = line.len() - rest.len();
            if leading <= 3 && rest.starts_with('|') {
                source = &source[..line_start];
            } else {
                break;
            }
        }
    }
    if allow_partial {
        if let Some(stem) = strip_partial_fence_line(source) {
            source = stem;
        }
        if !matches!(source.as_bytes().last(), Some(b'|'))
            && let Some(stem) = strip_partial_delimiter_line(source)
        {
            source = stem;
        }
        let ends_newline = source.ends_with(['\n', '\r']);
        if !ends_newline && let Some(line_start) = trailing_line_start(source) {
            let content = source.trim_end_matches(['\n', '\r']);
            let line = &content[line_start..];
            if is_partial_block_marker(line) {
                source = &source[..line_start];
            }
        }
    }
    source
}

fn is_fenced_code(slice: &str) -> bool {
    let first = slice.lines().next().unwrap_or("");
    let trimmed = first.trim_start_matches(' ');
    let leading = first.len() - trimmed.len();
    leading <= 3 && (trimmed.starts_with("```") || trimmed.starts_with("~~~"))
}

/// Applies streaming repair to the last open block source.
pub(crate) fn repair_open_source(
    slice: &str,
    base: usize,
    raw: &Block,
    leaf: &RepairLeaf,
) -> Option<String> {
    if matches!(raw, Block::CodeBlock { .. }) {
        if is_fenced_code(slice)
            && let Some(stem) = strip_trailing_partial_fence_line(slice)
        {
            return Some(stem.to_string());
        }
        return Some(slice.to_string());
    }
    if matches!(leaf, RepairLeaf::Code) {
        if let Some(stem) = strip_trailing_partial_fence_line(slice) {
            return Some(stem.to_string());
        }
        return Some(slice.to_string());
    }
    if matches!(leaf, RepairLeaf::Html) {
        return Some(slice.to_string());
    }
    let allow_structural = !matches!(raw, Block::Table(_));
    let working = strip_unfinished_block_lines(slice, allow_structural, allow_structural);
    if working.trim().is_empty() {
        return None;
    }
    let RepairLeaf::Inline(leaf_range) = leaf else {
        return Some(working.to_string());
    };
    let original_start = leaf_range.start.saturating_sub(base);
    let original_end = leaf_range.end.saturating_sub(base).min(slice.len());
    if original_start < original_end
        && original_start <= slice.len()
        && slice.is_char_boundary(original_start)
        && slice.is_char_boundary(original_end)
        && !tail_is_closing(&slice[original_end..])
    {
        return Some(working.to_string());
    }
    let start = leaf_range.start.saturating_sub(base);
    let end = leaf_range.end.saturating_sub(base).min(working.len());
    if start >= end || start > working.len() {
        return Some(working.to_string());
    }
    let end = end.max(start);
    if !working.is_char_boundary(start) || !working.is_char_boundary(end) {
        return Some(working.to_string());
    }
    let (head, rest) = working.split_at(start);
    let (leaf_slice, tail) = rest.split_at(end - start);
    if !tail_is_closing(tail) {
        return Some(working.to_string());
    }
    let leaf_working = if allow_structural {
        strip_unfinished_block_lines(leaf_slice, true, true)
    } else {
        leaf_slice
    };
    let leaf_end = leaf_working.trim_end().len();
    let (leaf_core, leaf_tail) = leaf_working.split_at(leaf_end);
    let mut repaired_leaf = if is_incomplete_task_marker(leaf_core) {
        String::new()
    } else {
        repair_inline(leaf_core)
    };
    repaired_leaf.push_str(leaf_tail);
    let mut result = String::with_capacity(head.len() + repaired_leaf.len() + tail.len());
    result.push_str(head);
    result.push_str(&repaired_leaf);
    result.push_str(tail);
    if result.trim().is_empty() {
        None
    } else {
        Some(result)
    }
}

/// Parses a complete document in one pass for the test oracle.
#[cfg(test)]
pub(crate) fn parse_document(src: &str) -> Vec<(Block, Range<usize>)> {
    let parser = Parser::new_ext(src, options());
    let mut events = Vec::new();
    let mut ranges = Vec::new();
    for (event, range) in parser.into_offset_iter() {
        ranges.push(range.clone());
        events.push(convert_event(event, range, 0));
    }
    let mut out = Vec::new();
    let mut index = 0usize;
    while index < events.len() {
        if let Ev::Start(kind) = &events[index]
            && is_block_start(kind)
        {
            let start = line_start_of(src, ranges[index].start);
            let end = ranges[index].end;
            let mut task = None;
            let block = parse_block_element(&events, &mut index, 0, &mut task);
            out.push((block, start..end));
            continue;
        }
        if matches!(events[index], Ev::Rule) {
            let range = &ranges[index];
            out.push((
                Block::ThematicBreak,
                line_start_of(src, range.start)..range.end,
            ));
        }
        index += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::MarkdownStream;

    fn streamed(source: &str) -> Vec<(Block, Range<usize>)> {
        let mut stream = MarkdownStream::new();
        stream.append(source);
        stream.finish();
        stream
            .blocks()
            .iter()
            .map(|block| (block.block.clone(), block.source_range.clone()))
            .collect()
    }

    fn streamed_chunks(source: &str, size: usize) -> Vec<(Block, Range<usize>)> {
        let mut stream = MarkdownStream::new();
        let mut start = 0usize;
        while start < source.len() {
            let mut end = (start + size).min(source.len());
            while end > start && !source.is_char_boundary(end) {
                end -= 1;
            }
            if end == start {
                end = start + source[start..].chars().next().unwrap().len_utf8();
            }
            stream.append(&source[start..end]);
            start = end;
        }
        stream.finish();
        stream
            .blocks()
            .iter()
            .map(|block| (block.block.clone(), block.source_range.clone()))
            .collect()
    }

    const DOCS: &[&str] = &[
        "# Heading\n\nParagraph with **strong**, *em*, ~~strike~~, `code` and [link](https://example.com \"title\").\n\n![alt](image.png) and https://bare.example/path.\n",
        "- one\n- two\n\n- loose one\n\n- loose two\n\n3. three\n4. four\n",
        "1. Run this:\n\n   ```rust\n   let x = *p + a[0;\n   ```\n\n   | a | b |\n   | --- | --- |\n   | 1 | 2 |\n\n> quote with [ref][late]\n>\n> [late]: https://inside.test\n\n2. last\n",
        "| a | b | c |\n| :- | :-: | -: |\n| 1 | **2** | 3 |\n| 4 | 5 | `6` |\n",
        "<div>raw block</div>\n\ninline <b>html</b> and <http://auto.test>\n\nGrüße **Welt** — 🚀\n",
        "[one][a] and [b] and ![pic][img]\n\nmiddle paragraph\n\n[a]: https://a.test \"A\"\n[b]: https://b.test\n\nlast [a]\n\n[img]: img.png\n",
        "a\r\nb\r\n\r\n- x\r\n- y\r\n\r\n> q\r\n\r\n    indented\r\n",
        "Here are the steps:\n- first\n  - nested\n\n1. one\n\n   ```\n   code\n   ```\n\n2. two\n",
        "text with a \\* literal and `a * b` code\n\n> lazy\nquote\n\n<!-- comment -->\n",
        "[x]: http://e.co\n    indented\n",
        "[x]: /u\n*",
    ];

    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            self.0 >> 33
        }
    }

    #[test]
    fn oracle_equivalence_on_documents_and_generated_answers() {
        for (index, source) in DOCS.iter().enumerate() {
            let expected = parse_document(source);
            assert_eq!(streamed(source), expected, "doc {index}");
            assert_eq!(streamed_chunks(source, 7), expected, "chunked doc {index}");
        }
        let fragments = [
            "# Heading\n\n",
            "Here are the steps:\n- one\n- two\n\n",
            "1. Run:\n\n   ```rust\n   let x = 1;\n   ```\n\n",
            "> quote with [ref][late]\n>\n> second line\n\n",
            "| a | b |\n| --- | --- |\n| 1 | 2 |\n\n",
            "See https://example.com/path and **bold** text.\n\n",
            "- [ ] open\n- [x] done\n\n",
            "[late]: https://example.com/late\n",
            "<div>html</div>\n\n",
            "Setext\n------\n\n",
        ];
        let mut rng = Lcg(42);
        for case in 0..60 {
            let mut source = String::new();
            let parts = 1 + (rng.next() % 6) as usize;
            for _ in 0..parts {
                let index = (rng.next() as usize) % fragments.len();
                source.push_str(fragments[index]);
            }
            let expected = parse_document(&source);
            assert_eq!(
                streamed(&source),
                expected,
                "generated case {case}: {source:?}"
            );
            assert_eq!(
                streamed_chunks(&source, 5),
                expected,
                "chunked generated case {case}: {source:?}"
            );
        }
    }
    #[test]
    fn repair_inline_scan_cost_is_linear() {
        let mut growing = String::new();
        for len in 1..=199 {
            growing.push_str(&"`".repeat(len));
            growing.push('x');
        }
        let cases = [
            ("brackets", "[".repeat(20_000)),
            ("stars", "*".repeat(20_000)),
            ("underscores", "_".repeat(20_000)),
            ("backticks", growing),
            ("images", "![".repeat(10_000)),
        ];
        for (name, input) in cases {
            let (_, scanned) = repair_inline_measured(&input);
            assert!(
                scanned <= input.len() * 12,
                "{name}: scanned {scanned} bytes for {} input bytes",
                input.len()
            );
        }
    }

    #[test]
    fn link_definition_directly_before_block_matches_oracle() {
        let cases = [
            "[x]: http://e.co\n    indented\n",
            "[x]: /u\n*",
            "[x]: /u\n*\n",
            "[x]: /u\n\n*",
            "[a]: /1\n[b]: /2\n    indented\n",
            "[x]: /u\n    see [y]\n\nmid\n\n[y]: /vw",
        ];
        for source in cases {
            let expected = parse_document(source);
            assert_eq!(streamed(source), expected, "source {source:?}");
            for split in 1..source.len() {
                let mut stream = MarkdownStream::new();
                stream.append(&source[..split]);
                stream.append(&source[split..]);
                stream.finish();
                let actual: Vec<(Block, Range<usize>)> = stream
                    .blocks()
                    .iter()
                    .map(|block| (block.block.clone(), block.source_range.clone()))
                    .collect();
                assert_eq!(actual, expected, "source {source:?} split at byte {split}");
            }
            let mut stream = MarkdownStream::new();
            for index in 0..source.len() {
                stream.append(&source[index..index + 1]);
            }
            stream.finish();
            let actual: Vec<(Block, Range<usize>)> = stream
                .blocks()
                .iter()
                .map(|block| (block.block.clone(), block.source_range.clone()))
                .collect();
            assert_eq!(actual, expected, "source {source:?} bytewise");
        }
    }
}
