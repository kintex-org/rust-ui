//! Incremental stream over Markdown source.

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use crate::model::{Block, TopBlock};
use crate::parser::{DefValue, ParsedBlock, parse_block_slice, repair_open_source, scan_slice};

/// Stable identity of a top-level block.
///
/// # Example
///
/// ```rust
/// use rui_markdown::MarkdownStream;
///
/// let mut stream = MarkdownStream::new();
/// stream.append("hello");
/// let id = stream.blocks()[0].id;
/// assert_eq!(id, stream.blocks()[0].id);
/// assert!(id.value() >= 1);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId(u64);

impl BlockId {
    /// Returns the numeric value of the identifier.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_markdown::MarkdownStream;
    ///
    /// let mut stream = MarkdownStream::new();
    /// stream.append("hello");
    /// let id = stream.blocks()[0].id;
    /// assert_eq!(id.value(), 1);
    /// ```
    pub const fn value(self) -> u64 {
        self.0
    }
}

/// Blocks changed, added or removed by one append.
///
/// # Example
///
/// ```rust
/// use rui_markdown::MarkdownStream;
///
/// let mut stream = MarkdownStream::new();
/// let delta = stream.append("# Title\n");
/// assert_eq!(delta.added.len(), 1);
/// assert!(delta.changed.is_empty());
/// assert!(delta.removed.is_empty());
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StreamDelta {
    /// Newly visible blocks, in document order.
    pub added: Vec<BlockId>,
    /// Existing blocks whose content changed.
    pub changed: Vec<BlockId>,
    /// Blocks that are no longer part of the document.
    pub removed: Vec<BlockId>,
}

#[derive(Clone, Default)]
struct BlockMeta {
    ref_labels: BTreeSet<String>,
    parse_start: usize,
}

#[derive(Clone, Copy)]
enum FenceLine {
    Leading(u8),
    Marker { count: usize, after: bool },
    Other,
}

#[derive(Clone, Copy)]
struct FastCode {
    block_id: BlockId,
    marker: u8,
    marker_len: usize,
    line_start: usize,
    line: FenceLine,
    displayed_end: usize,
    processed_end: usize,
}

fn feed_line_byte(line: &mut FenceLine, byte: u8, marker: u8) {
    *line = match *line {
        FenceLine::Leading(spaces) => {
            if byte == b' ' {
                if spaces < 3 {
                    FenceLine::Leading(spaces + 1)
                } else {
                    FenceLine::Other
                }
            } else if byte == marker {
                FenceLine::Marker {
                    count: 1,
                    after: false,
                }
            } else {
                FenceLine::Other
            }
        }
        FenceLine::Marker { count, after } => {
            if byte == marker && !after {
                FenceLine::Marker {
                    count: count + 1,
                    after: false,
                }
            } else if matches!(byte, b' ' | b'\t') {
                FenceLine::Marker { count, after: true }
            } else {
                FenceLine::Other
            }
        }
        FenceLine::Other => FenceLine::Other,
    };
}

fn line_is_closing(line: FenceLine, marker_len: usize) -> bool {
    matches!(line, FenceLine::Marker { count, .. } if count >= marker_len)
}

fn line_is_partial_fence(line: FenceLine) -> bool {
    matches!(line, FenceLine::Marker { count, .. } if (1..=2).contains(&count))
}

fn raw_ends_with_closing(raw: &str, marker: u8, marker_len: usize) -> bool {
    let content = raw.trim_end_matches(['\n', '\r']);
    if content.is_empty() {
        return false;
    }
    let line = content.rsplit('\n').next().unwrap_or("");
    let cleaned = line.trim_start_matches(' ');
    if line.len() - cleaned.len() > 3 {
        return false;
    }
    let marker_char = marker as char;
    let count = cleaned.chars().take_while(|c| *c == marker_char).count();
    let rest = &cleaned[count..];
    count >= marker_len && rest.trim().is_empty()
}

struct Prepared {
    scan: crate::parser::ParsedSlice,
    effective: HashMap<String, DefValue>,
    raw_blocks: Vec<ParsedBlock>,
    displayed_last: Option<Option<Block>>,
}

/// Returns the parse slice start for a block beginning at `start`.
///
/// When a reference definition directly precedes the block, the slice starts
/// at the definition so the block keeps the paragraph context of a
/// full-document parse. Parsed from its own slice alone, the same text can
/// change block type: an indented line becomes a code block and a lone list
/// marker a list, while a full parse continues the paragraph the definition
/// started.
fn slice_start(source: &str, defs: &[(String, DefValue, Range<usize>)], start: usize) -> usize {
    let mut result = start;
    for (_, _, span) in defs {
        if span.start < result && span.end <= result && directly_above(source, span.end, result) {
            result = span.start;
        }
    }
    result
}

/// Returns whether only whitespace with at most one newline lies between
/// `def_end` and `block_start`, so no blank line separates them.
fn directly_above(source: &str, def_end: usize, block_start: usize) -> bool {
    let Some(gap) = source.get(def_end..block_start) else {
        return false;
    };
    let mut newlines = 0usize;
    for byte in gap.bytes() {
        match byte {
            b'\n' => {
                newlines += 1;
                if newlines > 1 {
                    return false;
                }
            }
            b'\r' | b' ' | b'\t' => {}
            _ => return false,
        }
    }
    true
}

/// Incremental Markdown parser for streamed answers.
///
/// The stream keeps finished blocks and only reparses the trailing open block
/// and blocks with reference links whose definitions changed. An open
/// top-level fenced code block is updated incrementally from the appended
/// text until a closing fence arrives, so appending costs time linear in the
/// appended bytes. Other open blocks (a long paragraph, list or quote) are
/// reparsed from their start on each append, so appending costs time
/// proportional to that one open block rather than the whole document; once it
/// closes, later appends do not touch it again.
///
/// # Example
///
/// ```rust
/// use rui_markdown::MarkdownStream;
///
/// let mut stream = MarkdownStream::new();
/// let delta = stream.append("# Hello");
/// assert_eq!(delta.added.len(), 1);
/// stream.append("\n\nBody");
/// stream.finish();
/// assert_eq!(stream.source(), "# Hello\n\nBody");
/// assert_eq!(stream.blocks().len(), 2);
/// ```
pub struct MarkdownStream {
    source: String,
    finished: bool,
    blocks: Vec<TopBlock>,
    metas: Vec<BlockMeta>,
    frozen_defs: HashMap<String, DefValue>,
    effective_snapshot: HashMap<String, DefValue>,
    ref_index: HashMap<String, BTreeSet<BlockId>>,
    pending_start: usize,
    open_id: Option<BlockId>,
    fast_code: Option<FastCode>,
    next_id: u64,
    #[cfg(test)]
    parsed_bytes: usize,
}

impl Default for MarkdownStream {
    fn default() -> Self {
        Self::new()
    }
}

impl MarkdownStream {
    /// Creates an empty stream.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_markdown::MarkdownStream;
    ///
    /// let stream = MarkdownStream::new();
    /// assert!(stream.source().is_empty());
    /// assert!(stream.blocks().is_empty());
    /// ```
    pub fn new() -> Self {
        Self {
            source: String::new(),
            finished: false,
            blocks: Vec::new(),
            metas: Vec::new(),
            frozen_defs: HashMap::new(),
            effective_snapshot: HashMap::new(),
            ref_index: HashMap::new(),
            pending_start: 0,
            open_id: None,
            fast_code: None,
            next_id: 1,
            #[cfg(test)]
            parsed_bytes: 0,
        }
    }

    /// Appends text and returns the block changes.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_markdown::MarkdownStream;
    ///
    /// let mut stream = MarkdownStream::new();
    /// let first = stream.append("one\n\n");
    /// let second = stream.append("two");
    /// assert_eq!(first.added.len(), 1);
    /// assert_eq!(second.added.len(), 1);
    /// assert_eq!(stream.blocks().len(), 2);
    /// ```
    pub fn append(&mut self, text: &str) -> StreamDelta {
        if self.finished {
            let old_ids: Vec<BlockId> = self.blocks.iter().map(|block| block.id).collect();
            self.clear_state();
            self.finished = false;
            self.source.push_str(text);
            let mut delta = self.ingest(false);
            delta.removed.extend(old_ids);
            return delta;
        }
        let old_len = self.source.len();
        self.source.push_str(text);
        if !text.contains('\r')
            && let Some(delta) = self.try_fast_code_append(old_len)
        {
            return delta;
        }
        self.fast_code = None;
        self.ingest(false)
    }

    /// Replaces the source and starts a fresh streaming parse.
    ///
    /// Identifiers keep increasing for the lifetime of the stream. The returned
    /// delta lists old blocks as removed and new blocks as added or changed.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_markdown::MarkdownStream;
    ///
    /// let mut stream = MarkdownStream::new();
    /// stream.append("# Old");
    /// let delta = stream.set_source("# New");
    /// assert_eq!(stream.source(), "# New");
    /// assert_eq!(stream.blocks().len(), 1);
    /// assert_eq!(delta.removed.len(), 1);
    /// assert_eq!(delta.added.len(), 1);
    /// ```
    pub fn set_source(&mut self, source: &str) -> StreamDelta {
        let old_ids: Vec<BlockId> = self.blocks.iter().map(|block| block.id).collect();
        self.clear_state();
        self.finished = false;
        self.source.clear();
        self.source.push_str(source);
        let mut delta = self.ingest(false);
        delta.removed.extend(old_ids);
        delta.removed.sort_by_key(|id| id.0);
        delta
    }

    /// Finishes the stream and turns streaming repair off.
    ///
    /// After this call the blocks equal a full parse of the source. The
    /// returned delta covers changes caused by turning repair off.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_markdown::MarkdownStream;
    ///
    /// let mut stream = MarkdownStream::new();
    /// stream.append("**open");
    /// let delta = stream.finish();
    /// assert_eq!(stream.blocks().len(), 1);
    /// assert_eq!(delta.changed.len(), 1);
    /// ```
    pub fn finish(&mut self) -> StreamDelta {
        if self.finished {
            return StreamDelta::default();
        }
        self.finished = true;
        self.fast_code = None;
        self.ingest(true)
    }

    /// Returns the source text received so far.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_markdown::MarkdownStream;
    ///
    /// let mut stream = MarkdownStream::new();
    /// stream.append("a");
    /// stream.append("b");
    /// assert_eq!(stream.source(), "ab");
    /// ```
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Returns the current top-level blocks with identity and revision.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_markdown::MarkdownStream;
    ///
    /// let mut stream = MarkdownStream::new();
    /// stream.append("# A\n\nB");
    /// assert_eq!(stream.blocks().len(), 2);
    /// ```
    pub fn blocks(&self) -> &[TopBlock] {
        &self.blocks
    }

    fn clear_state(&mut self) {
        self.blocks.clear();
        self.metas.clear();
        self.frozen_defs.clear();
        self.effective_snapshot.clear();
        self.ref_index.clear();
        self.pending_start = 0;
        self.open_id = None;
        self.fast_code = None;
    }

    fn init_fast_code(&self, id: BlockId, old_len: usize) -> Option<FastCode> {
        let block = self.blocks.last()?;
        if block.id != id || self.pending_start != block.source_range.start {
            return None;
        }
        if block.source_range.end != old_len {
            return None;
        }
        let Block::CodeBlock { text, .. } = &block.block else {
            return None;
        };
        let slice = self.source.get(block.source_range.start..old_len)?;
        let marker = match *slice.as_bytes().first()? {
            b'`' => b'`',
            b'~' => b'~',
            _ => return None,
        };
        let marker_len = slice.bytes().take_while(|byte| *byte == marker).count();
        if marker_len < 3 {
            return None;
        }
        let newline = slice.find('\n')?;
        let content_start = block.source_range.start + newline + 1;
        if slice.contains('\r') {
            return None;
        }
        let raw_old = self.source.get(content_start..old_len)?;
        if raw_old.contains('\r') || raw_ends_with_closing(raw_old, marker, marker_len) {
            return None;
        }
        if raw_old.get(..text.len())? != text {
            return None;
        }
        let relative_line_start = raw_old.rfind('\n').map_or(0, |p| p + 1);
        let line_start = content_start + relative_line_start;
        let mut line = FenceLine::Leading(0);
        for byte in self.source.get(line_start..old_len)?.bytes() {
            feed_line_byte(&mut line, byte, marker);
        }
        Some(FastCode {
            block_id: id,
            marker,
            marker_len,
            line_start,
            line,
            displayed_end: content_start + text.len(),
            processed_end: old_len,
        })
    }

    fn try_fast_code_append(&mut self, old_len: usize) -> Option<StreamDelta> {
        let id = self.open_id?;
        let mut fast = match self.fast_code {
            Some(fast) if fast.block_id == id && fast.processed_end == old_len => fast,
            Some(_) => {
                self.fast_code = None;
                return None;
            }
            None => self.init_fast_code(id, old_len)?,
        };
        let end = self.source.len();
        let bytes = self.source.as_bytes();
        let mut closing = false;
        for (position, &byte) in bytes.iter().enumerate().take(end).skip(old_len) {
            if byte == b'\n' {
                if line_is_closing(fast.line, fast.marker_len) {
                    closing = true;
                }
                fast.line = FenceLine::Leading(0);
                fast.line_start = position + 1;
            } else {
                feed_line_byte(&mut fast.line, byte, fast.marker);
            }
        }
        if !closing && line_is_closing(fast.line, fast.marker_len) {
            closing = true;
        }
        if closing {
            self.fast_code = None;
            return None;
        }
        let displayed_end = if line_is_partial_fence(fast.line) {
            fast.line_start
        } else {
            end
        };
        if displayed_end < fast.displayed_end {
            self.fast_code = None;
            return None;
        }
        let mut delta = StreamDelta::default();
        let block_index = self.blocks.len().checked_sub(1)?;
        if self.blocks[block_index].id != id {
            self.fast_code = None;
            return None;
        }
        if displayed_end > fast.displayed_end {
            let chunk = self
                .source
                .get(fast.displayed_end..displayed_end)?
                .to_string();
            let Block::CodeBlock { text, .. } = &mut self.blocks[block_index].block else {
                self.fast_code = None;
                return None;
            };
            text.push_str(&chunk);
            self.blocks[block_index].revision += 1;
            delta.changed.push(id);
        }
        self.blocks[block_index].source_range.end = end;
        fast.displayed_end = displayed_end;
        fast.processed_end = end;
        #[cfg(test)]
        {
            self.parsed_bytes += end - old_len;
        }
        self.fast_code = Some(fast);
        Some(delta)
    }

    fn prepare(&self, finished: bool, stats: &mut usize) -> Prepared {
        let src = &self.source[self.pending_start..];
        *stats += src.len();
        let scan = scan_slice(src, self.pending_start);
        let mut effective = self.frozen_defs.clone();
        for (label, value, _) in &scan.defs {
            effective
                .entry(label.clone())
                .or_insert_with(|| value.clone());
        }
        let mut raw_blocks = Vec::new();
        for range in &scan.ranges {
            let start = slice_start(&self.source, &scan.defs, range.start);
            let Some(slice) = self.source.get(start..range.end) else {
                continue;
            };
            *stats += slice.len();
            if let Some(block) = parse_block_slice(slice, start, &effective, Some(range.clone())) {
                raw_blocks.push(block);
            }
        }
        if !finished && raw_blocks.len() >= 2 {
            let previous = &raw_blocks[raw_blocks.len() - 2];
            let last = &raw_blocks[raw_blocks.len() - 1];
            let gap = self.source.get(previous.range.end..last.range.start);
            let table_row = matches!(previous.block, Block::Table(_))
                && !matches!(last.block, Block::Table(_))
                && gap.is_some_and(|gap| !gap.contains('\n'));
            let list_item = matches!(previous.block, Block::List(_))
                && matches!(last.block, Block::Paragraph { .. })
                && gap.is_some_and(|gap| gap.chars().all(char::is_whitespace))
                && self
                    .source
                    .get(last.range.clone())
                    .is_some_and(is_partial_list_marker);
            if table_row || list_item {
                raw_blocks.pop();
            }
        }
        let mut displayed_last = None;
        if !finished {
            while let Some(last) = raw_blocks.last() {
                let display = if let Some(slice) = self.source.get(last.range.clone()) {
                    match repair_open_source(slice, last.range.start, &last.block, &last.leaf) {
                        None => Some(None),
                        Some(repaired) if repaired == slice => Some(Some(last.block.clone())),
                        Some(repaired) if repaired.is_empty() => Some(None),
                        Some(repaired) => {
                            *stats += repaired.len();
                            let start = slice_start(&self.source, &scan.defs, last.range.start);
                            let head = &self.source[start..last.range.start];
                            let extended = format!("{head}{repaired}");
                            let parsed = parse_block_slice(
                                &extended,
                                start,
                                &effective,
                                Some(last.range.clone()),
                            );
                            Some(parsed.map(|block| block.block))
                        }
                    }
                } else {
                    Some(None)
                };
                let hidden = !matches!(display, Some(Some(_)));
                if hidden && raw_blocks.len() >= 2 {
                    raw_blocks.pop();
                    continue;
                }
                displayed_last = display;
                break;
            }
        }
        Prepared {
            scan,
            effective,
            raw_blocks,
            displayed_last,
        }
    }

    fn ingest(&mut self, finished: bool) -> StreamDelta {
        let mut delta = StreamDelta::default();
        let mut stats = 0usize;
        let prepared = self.prepare(finished, &mut stats);

        let previous = std::mem::take(&mut self.effective_snapshot);
        let mut changed_labels = BTreeSet::new();
        for (label, value) in &prepared.effective {
            if previous.get(label) != Some(value) {
                changed_labels.insert(label.clone());
            }
        }
        for label in previous.keys() {
            if !prepared.effective.contains_key(label) {
                changed_labels.insert(label.clone());
            }
        }
        let mut candidates = BTreeSet::new();
        for label in &changed_labels {
            if let Some(ids) = self.ref_index.get(label) {
                candidates.extend(ids.iter().copied());
            }
        }
        for id in candidates {
            let Some(index) = self.blocks.iter().position(|block| block.id == id) else {
                continue;
            };
            let start = self.metas[index].parse_start;
            let range = self.blocks[index].source_range.clone();
            let Some(slice) = self.source.get(start..range.end) else {
                continue;
            };
            stats += slice.len();
            let Some(parsed) = parse_block_slice(slice, start, &prepared.effective, Some(range))
            else {
                continue;
            };
            let old_labels = self.metas[index].ref_labels.clone();
            for label in &old_labels {
                if let Some(ids) = self.ref_index.get_mut(label) {
                    ids.remove(&id);
                }
            }
            for label in &parsed.ref_labels {
                self.ref_index.entry(label.clone()).or_default().insert(id);
            }
            self.metas[index] = BlockMeta {
                ref_labels: parsed.ref_labels,
                parse_start: start,
            };
            if self.blocks[index].block != parsed.block {
                self.blocks[index].block = parsed.block;
                self.blocks[index].revision += 1;
                delta.changed.push(id);
            }
        }
        self.ref_index.retain(|_, ids| !ids.is_empty());

        let mut old_open = None;
        if let Some(id) = self.open_id
            && self.blocks.last().is_some_and(|block| block.id == id)
        {
            old_open = self.blocks.pop();
            self.metas.pop();
        }
        self.open_id = None;

        let raw_len = prepared.raw_blocks.len();
        let last_raw_start = prepared.raw_blocks.last().map(|block| block.range.start);
        let mut reuse = if let Some(old) = old_open {
            if raw_len > 0 && prepared.raw_blocks[0].range.start == old.source_range.start {
                Some(old)
            } else {
                delta.removed.push(old.id);
                None
            }
        } else {
            None
        };

        let mut entries: Vec<(TopBlock, BlockMeta, bool)> = Vec::new();
        let mut display = prepared.displayed_last;
        for (index, parsed) in prepared.raw_blocks.into_iter().enumerate() {
            let is_last = index + 1 == raw_len;
            let is_open = !finished && is_last;
            let block = if is_open {
                match display.take() {
                    Some(Some(block)) => Some(block),
                    Some(None) => None,
                    None => Some(parsed.block),
                }
            } else {
                Some(parsed.block)
            };
            let Some(block) = block else {
                if index == 0
                    && let Some(old) = reuse.take()
                {
                    delta.removed.push(old.id);
                }
                continue;
            };
            let meta = if is_open {
                BlockMeta::default()
            } else {
                let parse_start =
                    slice_start(&self.source, &prepared.scan.defs, parsed.range.start);
                BlockMeta {
                    ref_labels: parsed.ref_labels,
                    parse_start,
                }
            };
            let (top, meta, added) = if index == 0 {
                if let Some(old) = reuse.take() {
                    let mut top = old;
                    if top.block != block {
                        top.block = block;
                        top.revision += 1;
                        delta.changed.push(top.id);
                    }
                    top.source_range = parsed.range;
                    (top, meta, false)
                } else {
                    let id = BlockId(self.next_id);
                    self.next_id += 1;
                    (
                        TopBlock {
                            id,
                            revision: 1,
                            source_range: parsed.range,
                            block,
                        },
                        meta,
                        true,
                    )
                }
            } else {
                let id = BlockId(self.next_id);
                self.next_id += 1;
                (
                    TopBlock {
                        id,
                        revision: 1,
                        source_range: parsed.range,
                        block,
                    },
                    meta,
                    true,
                )
            };
            if is_open {
                self.open_id = Some(top.id);
            }
            if added {
                delta.added.push(top.id);
            }
            if !is_open {
                for label in &meta.ref_labels {
                    self.ref_index
                        .entry(label.clone())
                        .or_default()
                        .insert(top.id);
                }
            }
            entries.push((top, meta, is_open));
        }
        if let Some(old) = reuse.take() {
            delta.removed.push(old.id);
        }

        for (top, meta, _) in entries {
            self.blocks.push(top);
            self.metas.push(meta);
        }

        if finished {
            for (label, value, _) in prepared.scan.defs {
                self.frozen_defs.entry(label).or_insert(value);
            }
            self.pending_start = self.source.len();
            self.open_id = None;
        } else if raw_len > 0 {
            let start = last_raw_start.unwrap_or(self.pending_start);
            self.pending_start = slice_start(&self.source, &prepared.scan.defs, start);
            for (label, value, span) in prepared.scan.defs {
                if span.end <= self.pending_start {
                    self.frozen_defs.entry(label).or_insert(value);
                }
            }
        }
        self.effective_snapshot = prepared.effective;

        delta.changed.sort_by_key(|id| id.0);
        delta.added.sort_by_key(|id| id.0);
        delta.removed.sort_by_key(|id| id.0);

        #[cfg(test)]
        {
            self.parsed_bytes += stats;
        }
        #[cfg(not(test))]
        let _ = stats;

        delta
    }
}

fn is_partial_list_marker(slice: &str) -> bool {
    let content = slice.trim_end_matches(['\n', '\r']);
    if content.contains('\n') {
        return false;
    }
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return false;
    }
    let trimmed = trimmed.trim_end_matches([' ', '\t']);
    if matches!(trimmed, "-" | "+" | "*") {
        return true;
    }
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digits) {
        let rest = &trimmed[digits..];
        return rest.is_empty() || matches!(rest, "." | ")");
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document() -> String {
        let mut text = String::new();
        for index in 0..180 {
            if index % 3 == 0 {
                text.push_str(&format!("## Section {index}\n\n"));
            }
            text.push_str(&format!(
                "Paragraph {index} has a few words that make the section long enough to matter for streaming. "
            ));
            text.push_str("It also contains **bold**, *italic* and `code` spans plus a [link](https://example.com).\n\n");
            if index % 5 == 0 {
                text.push_str("- item one\n- item two\n\n");
            }
        }
        text
    }

    #[test]
    fn open_fenced_code_appends_only_new_text() {
        let mut source = String::from("```rust\n");
        for _ in 0..5_000 {
            source.push_str("x\n");
        }
        source.push_str("```");
        let mut stream = MarkdownStream::new();
        for chunk in source.as_bytes().chunks(8) {
            let chunk = std::str::from_utf8(chunk).expect("ascii chunk");
            stream.append(chunk);
        }
        let parsed = stream.parsed_bytes;
        assert!(
            parsed <= source.len() * 4,
            "parsed {parsed} bytes for a {}-byte code block",
            source.len()
        );
        let block = &stream.blocks()[0].block;
        assert!(matches!(
            block,
            Block::CodeBlock { language, text }
                if language.as_deref() == Some("rust") && text.matches('\n').count() == 5_000
        ));
    }

    #[test]
    fn append_cost_stays_bounded_on_long_document() {
        let document = document();
        assert!(document.split_whitespace().count() > 5_000);
        let mut stream = MarkdownStream::new();
        for chunk in document.as_bytes().chunks(64) {
            let chunk = std::str::from_utf8(chunk).expect("ascii chunk");
            stream.append(chunk);
        }
        let parsed = stream.parsed_bytes;
        assert!(
            parsed <= document.len() * 12,
            "parsed {parsed} bytes for a {}-byte document",
            document.len()
        );
        stream.finish();
        assert_eq!(stream.blocks().len(), 180 + 180 / 3 + 180 / 5);
    }

    #[test]
    fn link_definition_slice_cost_stays_bounded() {
        for source in [
            "[x]: http://e.co\n    indented\n",
            "[x]: /u\n*",
            "[x]: /u\n    see [y]\n\nmid\n\n[y]: /vw",
        ] {
            let mut stream = MarkdownStream::new();
            for index in 0..source.len() {
                stream.append(&source[index..index + 1]);
            }
            stream.finish();
            let parsed = stream.parsed_bytes;
            assert!(
                parsed <= source.len() * 64,
                "parsed {parsed} bytes for a {}-byte source",
                source.len()
            );
        }
    }
}
