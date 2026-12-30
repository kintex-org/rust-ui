//! Shaping and paragraph layout.
//!
//! Spans are shaped with parley and broken into visual lines, then exposed
//! through [`rui_core::traits::TextLayout`]. Layouts are cached in an LRU
//! keyed by content, paragraph settings, and width, bounded by 4096 entries
//! and a 64 MiB byte budget; the scale factor does not change the logical
//! layout and is not part of the key.
//!
//! Shaping (style resolution and glyph shaping) is independent of the
//! requested width; only line breaking and alignment depend on it. A second
//! LRU therefore caches the unbroken parley layout keyed by everything
//! shaping depends on, and a request at a new width clones that layout and
//! breaks the clone instead of shaping again. Both caches share the one byte
//! budget above and are cleared when the font registration generation
//! changes.
//!
//! # Example
//!
//! ```rust
//! use rui_core::traits::{ParagraphStyle, TextSpan, TextStyle, TextSystem};
//! use rui_style::Rgba;
//! use rui_text::ParleyTextSystem;
//!
//! let mut text = ParleyTextSystem::without_system_fonts();
//! let spans = [TextSpan::new("Hello world", TextStyle::new(16.0, Rgba::BLACK))];
//! let layout = text
//!     .layout(&spans, &ParagraphStyle::default(), Some(120.0), 1.0)
//!     .unwrap();
//! assert!(!layout.lines().is_empty());
//! ```

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use parley::layout::{
    Affinity as ParleyAffinity, Alignment, AlignmentOptions, BreakReason, Cluster,
    PositionedLayoutItem,
};
use parley::setting::Tag;
use parley::style::{
    FontFamily, FontFeature, FontFeatures, FontStyle as ParleyFontStyle, FontVariations,
    FontWeight, GenericFamily, LineHeight as ParleyLineHeight, OverflowWrap, TextWrapMode,
    WhiteSpaceCollapse,
};
use parley::{
    BoundingBox, InlineBox, Layout, LineBreakContext, LineBreakOverrideFn,
    TextStyle as ParleyTextStyle, VerticalAlign,
};
use rui_core::geom::{Point, Rect, Size};
use rui_core::scene::{GlyphRun, PositionedGlyph};
use rui_core::traits::{
    Affinity, InlineSpanPadding, LineMetrics, ParagraphStyle, TextDecorationLine, TextError,
    TextHit, TextLayout, TextSpan, TextStyle,
};
use rui_style::{FontStyle, LineHeight, Rgba, TextAlign, TextDecoration, TextOverflow, WhiteSpace};

use crate::fonts::FontStore;

/// Maximum number of cached layouts kept before evicting the least recent entry.
const MAX_CACHE_ENTRIES: usize = 4096;

/// Byte budget for the estimated heap size of cached layouts. The least
/// recently used entries are evicted once an insert would exceed it.
const MAX_CACHE_BYTES: usize = 64 * 1024 * 1024;

/// Default root font size in logical pixels for unresolved `rem` line heights.
const DEFAULT_REM_PX: f32 = 16.0;

/// Tolerance for comparing layout width with the requested maximum width.
const WIDTH_EPSILON: f32 = 0.01;

/// Distance of two tab stops in spaces, like `tab-size` of Tailwind's preflight.
const TAB_SIZE: f32 = 4.0;

/// Tabular-number feature for numeric columns.
const TABULAR_FEATURES: [FontFeature; 1] = [FontFeature::new(Tag::new(b"tnum"), 1)];

/// One node of the intrusive LRU list in a [`LayoutCache`].
struct CacheNode {
    /// Key shared with the lookup map and used to remove the entry.
    key: Rc<LayoutKey>,
    /// Cached shaped layout.
    layout: Rc<ShapedLayout>,
    /// Estimated heap bytes of the entry, charged against the byte budget.
    bytes: usize,
    /// More recent neighbour.
    prev: Option<usize>,
    /// Less recent neighbour.
    next: Option<usize>,
}

/// LRU cache of shaped layouts keyed by content and layout parameters.
pub(crate) struct LayoutCache {
    /// Font registration generation the cache belongs to.
    generation: u64,
    /// Map from key to node index.
    index: HashMap<Rc<LayoutKey>, usize>,
    /// Node storage; freed slots are reused through `free`.
    nodes: Vec<Option<CacheNode>>,
    /// Reusable node indexes.
    free: Vec<usize>,
    /// Most recently used node.
    head: Option<usize>,
    /// Least recently used node.
    tail: Option<usize>,
    /// Estimated heap bytes of all cached entries, shared between the broken
    /// layouts and the unbroken shapings.
    bytes: usize,
    /// Byte budget the shared estimated heap size is kept within.
    budget: usize,
    /// Width-independent shapings reused across requested widths.
    shapes: ShapeCache,
}

impl LayoutCache {
    /// Creates an empty cache for the given font generation.
    pub(crate) fn new(generation: u64) -> Self {
        Self::with_budget(generation, MAX_CACHE_BYTES)
    }

    /// Creates an empty cache with a custom byte budget.
    ///
    /// The budget is shared by the broken layouts and the unbroken shapings:
    /// each insert evicts the least recently used entries of its own cache
    /// first and then of the other cache while the shared estimated size
    /// would exceed it. Entry limits stay per cache.
    pub(crate) fn with_budget(generation: u64, budget: usize) -> Self {
        Self {
            generation,
            index: HashMap::new(),
            nodes: Vec::new(),
            free: Vec::new(),
            head: None,
            tail: None,
            bytes: 0,
            budget,
            shapes: ShapeCache::new(),
        }
    }

    /// Drops all cached layouts and shapings.
    pub(crate) fn clear(&mut self) {
        self.index.clear();
        self.nodes.clear();
        self.free.clear();
        self.head = None;
        self.tail = None;
        self.bytes = 0;
        self.shapes.clear();
    }

    /// Returns a cached layout and marks it as most recently used.
    fn get(&mut self, key: &LayoutKey) -> Option<Rc<ShapedLayout>> {
        let index = *self.index.get(key)?;
        self.touch(index);
        self.nodes[index]
            .as_ref()
            .map(|node| Rc::clone(&node.layout))
    }

    /// Inserts a layout, evicting the least recently used entries until the
    /// new one fits the entry limit and the byte budget. An entry larger than
    /// the budget still fits into an emptied cache, so the loop terminates
    /// and the entry stays usable.
    ///
    /// The byte budget is shared with the shaping cache: once the
    /// broken-layout cache is empty but shapings still hold the budget, the
    /// least recently used shapings are evicted as well. An entry larger than
    /// the budget is accepted once both caches are empty.
    fn insert(&mut self, key: Rc<LayoutKey>, layout: Rc<ShapedLayout>) {
        let bytes = entry_bytes(&key, &layout);
        while !self.index.is_empty()
            && (self.index.len() >= MAX_CACHE_ENTRIES || self.bytes + bytes > self.budget)
        {
            self.evict();
        }
        while self.bytes + bytes > self.budget && !self.shapes.index.is_empty() {
            self.bytes -= self.shapes.evict();
        }
        let node = CacheNode {
            key: Rc::clone(&key),
            layout,
            bytes,
            prev: None,
            next: None,
        };
        let index = match self.free.pop() {
            Some(index) => {
                self.nodes[index] = Some(node);
                index
            }
            None => {
                self.nodes.push(Some(node));
                self.nodes.len() - 1
            }
        };
        self.index.insert(key, index);
        self.bytes += bytes;
        self.push_front(index);
    }

    /// Inserts an unbroken shaping, charging it against the shared byte
    /// budget and evicting the least recently used shapings while the insert
    /// would exceed the entry limit or the budget.
    ///
    /// The byte budget is shared with the broken-layout cache: once the
    /// shaping cache is empty but broken layouts still hold the budget, the
    /// least recently used broken layouts are evicted as well. An entry
    /// larger than the budget is accepted once both caches are empty.
    fn insert_shape(&mut self, key: Rc<ShapeKey>, shaped: Rc<UnbrokenText>) {
        let bytes = shape_entry_bytes(&key, &shaped);
        while !self.shapes.index.is_empty()
            && (self.shapes.index.len() >= MAX_CACHE_ENTRIES || self.bytes + bytes > self.budget)
        {
            self.bytes -= self.shapes.evict();
        }
        while self.bytes + bytes > self.budget && !self.index.is_empty() {
            self.evict();
        }
        self.bytes += bytes;
        self.shapes.insert(key, shaped, bytes);
    }

    /// Unlinks a node from the intrusive list.
    fn unlink(&mut self, index: usize) {
        let Some(node) = self.nodes[index].as_ref() else {
            return;
        };
        let prev = node.prev;
        let next = node.next;
        if let Some(prev) = prev {
            if let Some(prev_node) = self.nodes[prev].as_mut() {
                prev_node.next = next;
            }
        } else {
            self.head = next;
        }
        if let Some(next) = next {
            if let Some(next_node) = self.nodes[next].as_mut() {
                next_node.prev = prev;
            }
        } else {
            self.tail = prev;
        }
        if let Some(node) = self.nodes[index].as_mut() {
            node.prev = None;
            node.next = None;
        }
    }

    /// Moves a node to the front of the list.
    fn push_front(&mut self, index: usize) {
        let previous_head = self.head;
        if let Some(node) = self.nodes[index].as_mut() {
            node.prev = None;
            node.next = previous_head;
        }
        if let Some(head) = previous_head {
            if let Some(head_node) = self.nodes[head].as_mut() {
                head_node.prev = Some(index);
            }
        } else {
            self.tail = Some(index);
        }
        self.head = Some(index);
    }

    /// Marks an existing node as most recently used.
    fn touch(&mut self, index: usize) {
        if self.head == Some(index) {
            return;
        }
        self.unlink(index);
        self.push_front(index);
    }

    /// Evicts the least recently used node.
    fn evict(&mut self) {
        let Some(tail) = self.tail else {
            return;
        };
        self.unlink(tail);
        if let Some(node) = self.nodes[tail].take() {
            self.index.remove(&*node.key);
            self.bytes -= node.bytes;
        }
        self.free.push(tail);
    }
}

/// One node of the intrusive LRU list in a [`ShapeCache`].
struct ShapeNode {
    /// Key shared with the lookup map and used to remove the entry.
    key: Rc<ShapeKey>,
    /// Cached unbroken shaping.
    shaped: Rc<UnbrokenText>,
    /// Estimated heap bytes of the entry, charged against the shared
    /// [`LayoutCache`] byte budget.
    bytes: usize,
    /// More recent neighbour.
    prev: Option<usize>,
    /// Less recent neighbour.
    next: Option<usize>,
}

/// LRU cache of unbroken shapings keyed by the width-independent parameters.
///
/// Shaping (style resolution and glyph shaping) does not depend on the
/// requested width; only line breaking and alignment do. One cached shaping
/// therefore serves every width: a hit clones the unbroken parley layout and
/// breaks the clone instead of shaping again.
///
/// The cache owns no byte budget of its own: entries are charged against the
/// shared [`LayoutCache`] byte budget, and [`LayoutCache::insert_shape`]
/// evicts the least recently used shaping while an insert would exceed it.
struct ShapeCache {
    /// Map from key to node index.
    index: HashMap<Rc<ShapeKey>, usize>,
    /// Node storage; freed slots are reused through `free`.
    nodes: Vec<Option<ShapeNode>>,
    /// Reusable node indexes.
    free: Vec<usize>,
    /// Most recently used node.
    head: Option<usize>,
    /// Least recently used node.
    tail: Option<usize>,
}

impl ShapeCache {
    /// Creates an empty cache.
    fn new() -> Self {
        Self {
            index: HashMap::new(),
            nodes: Vec::new(),
            free: Vec::new(),
            head: None,
            tail: None,
        }
    }

    /// Drops all cached shapings.
    fn clear(&mut self) {
        self.index.clear();
        self.nodes.clear();
        self.free.clear();
        self.head = None;
        self.tail = None;
    }

    /// Returns a cached shaping and marks it as most recently used.
    fn get(&mut self, key: &ShapeKey) -> Option<Rc<UnbrokenText>> {
        let index = *self.index.get(key)?;
        self.touch(index);
        self.nodes[index]
            .as_ref()
            .map(|node| Rc::clone(&node.shaped))
    }

    /// Inserts a shaping without evicting; the caller charges `bytes`
    /// against the shared budget and evicts first where needed.
    fn insert(&mut self, key: Rc<ShapeKey>, shaped: Rc<UnbrokenText>, bytes: usize) {
        let node = ShapeNode {
            key: Rc::clone(&key),
            shaped,
            bytes,
            prev: None,
            next: None,
        };
        let index = match self.free.pop() {
            Some(index) => {
                self.nodes[index] = Some(node);
                index
            }
            None => {
                self.nodes.push(Some(node));
                self.nodes.len() - 1
            }
        };
        self.index.insert(key, index);
        self.push_front(index);
    }

    /// Unlinks a node from the intrusive list.
    fn unlink(&mut self, index: usize) {
        let Some(node) = self.nodes[index].as_ref() else {
            return;
        };
        let prev = node.prev;
        let next = node.next;
        if let Some(prev) = prev {
            if let Some(prev_node) = self.nodes[prev].as_mut() {
                prev_node.next = next;
            }
        } else {
            self.head = next;
        }
        if let Some(next) = next {
            if let Some(next_node) = self.nodes[next].as_mut() {
                next_node.prev = prev;
            }
        } else {
            self.tail = prev;
        }
        if let Some(node) = self.nodes[index].as_mut() {
            node.prev = None;
            node.next = None;
        }
    }

    /// Moves a node to the front of the list.
    fn push_front(&mut self, index: usize) {
        let previous_head = self.head;
        if let Some(node) = self.nodes[index].as_mut() {
            node.prev = None;
            node.next = previous_head;
        }
        if let Some(head) = previous_head {
            if let Some(head_node) = self.nodes[head].as_mut() {
                head_node.prev = Some(index);
            }
        } else {
            self.tail = Some(index);
        }
        self.head = Some(index);
    }

    /// Marks an existing node as most recently used.
    fn touch(&mut self, index: usize) {
        if self.head == Some(index) {
            return;
        }
        self.unlink(index);
        self.push_front(index);
    }

    /// Evicts the least recently used node and returns its estimated bytes so
    /// the caller can credit them back to the shared budget. Returns zero
    /// when the cache is empty.
    fn evict(&mut self) -> usize {
        let Some(tail) = self.tail else {
            return 0;
        };
        self.unlink(tail);
        let bytes = self.nodes[tail].take().map_or(0, |node| {
            self.index.remove(&*node.key);
            node.bytes
        });
        self.free.push(tail);
        bytes
    }
}

/// Estimated heap bytes of one parley line and one parley cluster. Parley
/// does not expose the size of its internal buffers, so the estimate charges
/// fixed per-item costs for them on top of the exact sizes of the stored
/// views.
const LINE_BYTES: usize = 128;
const CLUSTER_BYTES: usize = 48;

/// Estimates the heap bytes of one cached entry: the key text, the built
/// text and offset mappings, and the glyphs, clusters and lines of the shaped
/// layout.
fn entry_bytes(key: &LayoutKey, layout: &ShapedLayout) -> usize {
    let key_bytes = std::mem::size_of::<LayoutKey>()
        + key
            .spans
            .iter()
            .map(|span| {
                std::mem::size_of::<SpanKey>()
                    + span.text.len()
                    + span.font_family.as_deref().map_or(0, str::len)
            })
            .sum::<usize>();
    let mut clusters = 0usize;
    for line in layout.layout.lines() {
        for run in line.runs() {
            clusters += run.clusters().count();
        }
    }
    let glyphs: usize = layout.glyph_runs.iter().map(|run| run.glyphs.len()).sum();
    key_bytes
        + layout.text.len()
        + layout.layout.len() * LINE_BYTES
        + clusters * CLUSTER_BYTES
        + glyphs * std::mem::size_of::<PositionedGlyph>()
        + layout.glyph_runs.len() * std::mem::size_of::<GlyphRun>()
        + layout.lines.len() * std::mem::size_of::<LineMetrics>()
        + layout.decorations.len() * std::mem::size_of::<TextDecorationLine>()
        + layout.raw_to_clean.len() * std::mem::size_of::<usize>()
        + layout.span_ranges.len() * std::mem::size_of::<Range<usize>>()
        + layout.padding_clean_positions.len() * std::mem::size_of::<(usize, usize)>()
}

/// Estimates the heap bytes of one cached unbroken shaping: the key text, the
/// raw and whitespace-processed text, the offset mappings, and the resolved
/// styles. Parley does not expose its shaped runs and clusters before line
/// breaking, so they are charged per source character at the per-cluster cost
/// used by [`entry_bytes`].
fn shape_entry_bytes(key: &ShapeKey, shaped: &UnbrokenText) -> usize {
    let key_bytes = std::mem::size_of::<ShapeKey>()
        + key
            .spans
            .iter()
            .map(|span| {
                std::mem::size_of::<ShapeSpanKey>()
                    + span.text.len()
                    + span.font_family.as_deref().map_or(0, str::len)
            })
            .sum::<usize>();
    key_bytes
        + shaped.layout.text_len()
        + shaped.text.len()
        + shaped.text.chars().count() * CLUSTER_BYTES
        + std::mem::size_of_val(shaped.layout.styles())
        + shaped.layout.inline_boxes().len() * std::mem::size_of::<InlineBox>()
        + shaped.raw_to_clean.len() * std::mem::size_of::<usize>()
        + shaped.padding_clean_positions.len() * std::mem::size_of::<(usize, usize)>()
        + shaped.marker_offsets.len() * std::mem::size_of::<usize>()
}

/// Key identifying a cached shaped layout.
#[derive(Clone, PartialEq, Eq, Hash)]
struct LayoutKey {
    spans: Vec<SpanKey>,
    align: u8,
    max_lines: Option<usize>,
    line_height: LineHeightKey,
    white_space: u8,
    text_overflow: u8,
    tabular_numbers: bool,
    max_width: Option<u32>,
}

/// Hashable style and content key of one span.
#[derive(Clone, PartialEq, Eq, Hash)]
struct SpanKey {
    text: String,
    font_family: Option<String>,
    font_size: u32,
    font_weight: u16,
    font_style: u8,
    decoration: u8,
    letter_spacing: u32,
    padding_left: u32,
    padding_right: u32,
}

/// Hashable line-height setting.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum LineHeightKey {
    Normal,
    Multiplier(u32),
    Px(u32),
    Rem(u32),
}

impl LayoutKey {
    /// Builds a cache key from the request.
    fn new(
        spans: &[TextSpan],
        padding: &[InlineSpanPadding],
        paragraph: &ParagraphStyle,
        max_width: Option<f32>,
    ) -> Self {
        let spans = spans
            .iter()
            .enumerate()
            .map(|(index, span)| {
                let padding = padding.get(index).copied().unwrap_or_default();
                SpanKey {
                    text: span.text.clone(),
                    font_family: span.style.font_family.clone(),
                    font_size: span.style.font_size.to_bits(),
                    font_weight: span.style.font_weight,
                    font_style: font_style_code(span.style.font_style),
                    decoration: decoration_code(span.style.decoration),
                    letter_spacing: span.style.letter_spacing.to_bits(),
                    padding_left: padding.left.to_bits(),
                    padding_right: padding.right.to_bits(),
                }
            })
            .collect();
        let line_height = match paragraph.line_height {
            LineHeight::Normal => LineHeightKey::Normal,
            LineHeight::Multiplier(value) => LineHeightKey::Multiplier(value.to_bits()),
            LineHeight::Px(value) => LineHeightKey::Px(value.to_bits()),
            LineHeight::Rem(value) => LineHeightKey::Rem(value.to_bits()),
        };
        Self {
            spans,
            align: align_code(paragraph.align),
            max_lines: paragraph.max_lines,
            line_height,
            white_space: white_space_code(paragraph.white_space),
            text_overflow: overflow_code(paragraph.text_overflow),
            tabular_numbers: paragraph.tabular_numbers,
            max_width: max_width.map(f32::to_bits),
        }
    }
}

/// Key identifying a cached unbroken shaping.
///
/// Contains everything the width-independent shaping depends on: the span
/// content and styles, the paragraph line height, white-space mode and
/// tabular numbers, and whether the request is a min-content measurement
/// (which shapes with `OverflowWrap::Normal`). Width, alignment, line limit
/// and overflow mode only affect line breaking and the public view, so they
/// are deliberately absent and one shaping serves all of their combinations.
#[derive(Clone, PartialEq, Eq, Hash)]
struct ShapeKey {
    spans: Vec<ShapeSpanKey>,
    line_height: LineHeightKey,
    white_space: u8,
    tabular_numbers: bool,
    min_content: bool,
}

/// Hashable style and content key of one span for the shaping cache.
///
/// Unlike [`SpanKey`] this includes the paint color: the color is stored in
/// the shaped styles, so a shaping-cache hit must only happen when fresh
/// shaping would produce the same brushes. The broken-layout cache keeps
/// ignoring the color, so a color-only change at the same width still reuses
/// the cached layout exactly as before.
#[derive(Clone, PartialEq, Eq, Hash)]
struct ShapeSpanKey {
    text: String,
    font_family: Option<String>,
    font_size: u32,
    font_weight: u16,
    font_style: u8,
    color: [u32; 4],
    decoration: u8,
    letter_spacing: u32,
    padding_left: u32,
    padding_right: u32,
}

impl ShapeKey {
    /// Builds a shaping key from the spans ready for shaping.
    fn new(spans: &[LayoutSpan], paragraph: &ParagraphStyle, min_content: bool) -> Self {
        let spans = spans
            .iter()
            .map(|span| ShapeSpanKey {
                text: span.text.clone(),
                font_family: span.style.font_family.clone(),
                font_size: span.style.font_size.to_bits(),
                font_weight: span.style.font_weight,
                font_style: font_style_code(span.style.font_style),
                color: [
                    span.style.color.r.to_bits(),
                    span.style.color.g.to_bits(),
                    span.style.color.b.to_bits(),
                    span.style.color.a.to_bits(),
                ],
                decoration: decoration_code(span.style.decoration),
                letter_spacing: span.style.letter_spacing.to_bits(),
                padding_left: span.padding_left.to_bits(),
                padding_right: span.padding_right.to_bits(),
            })
            .collect();
        let line_height = match paragraph.line_height {
            LineHeight::Normal => LineHeightKey::Normal,
            LineHeight::Multiplier(value) => LineHeightKey::Multiplier(value.to_bits()),
            LineHeight::Px(value) => LineHeightKey::Px(value.to_bits()),
            LineHeight::Rem(value) => LineHeightKey::Rem(value.to_bits()),
        };
        Self {
            spans,
            line_height,
            white_space: white_space_code(paragraph.white_space),
            tabular_numbers: paragraph.tabular_numbers,
            min_content,
        }
    }
}

/// Shaped layout exposed through [`TextLayout`].
pub(crate) struct ShapedLayout {
    layout: Layout<Rgba>,
    size: Size,
    lines: Vec<LineMetrics>,
    glyph_runs: Vec<GlyphRun>,
    decorations: Vec<TextDecorationLine>,
    visible_lines: usize,
    text: String,
    span_ranges: Vec<Range<usize>>,
    raw_to_clean: Vec<usize>,
    padding_clean_positions: Vec<(usize, usize)>,
    identity_indices: bool,
}

/// Raw byte range of one non-empty input span, snapped to clusters.
struct RawSpan {
    start: usize,
    end: usize,
    /// Position of the span in the layout request.
    index: usize,
}

impl RawSpan {
    fn contains(&self, byte: usize) -> bool {
        self.start <= byte && byte < self.end
    }
}

impl ShapedLayout {
    /// Empty layout used for empty text, empty spans, or zero visible lines.
    fn empty() -> Self {
        Self {
            layout: Layout::new(),
            size: Size::ZERO,
            lines: Vec::new(),
            glyph_runs: Vec::new(),
            decorations: Vec::new(),
            visible_lines: 0,
            text: String::new(),
            span_ranges: Vec::new(),
            raw_to_clean: Vec::new(),
            padding_clean_positions: Vec::new(),
            identity_indices: false,
        }
    }

    fn empty_with_span_count(span_count: usize) -> Self {
        let mut empty = Self::empty();
        empty.span_ranges = vec![0..0; span_count];
        empty
    }

    /// Builds the public layout view from shaped output.
    fn new(
        built: BuiltText,
        visible_lines: usize,
        fonts: &mut FontStore,
        span_ranges: Vec<Range<usize>>,
        identity_indices: bool,
    ) -> Self {
        let BuiltText {
            layout,
            text,
            raw_to_clean,
            padding_clean_positions,
            marker_offsets,
        } = built;
        let visible = visible_lines.min(layout.len());
        if visible == 0 {
            let mut empty = Self::empty();
            empty.text = text;
            empty.span_ranges = span_ranges;
            empty.raw_to_clean = raw_to_clean;
            empty.padding_clean_positions = padding_clean_positions;
            empty.identity_indices = identity_indices;
            return empty;
        }
        let mut lines = Vec::with_capacity(visible);
        let mut height = 0.0_f64;
        let mut max_width = 0.0_f32;
        let map = |raw: usize| {
            if identity_indices {
                raw
            } else {
                raw_to_clean.get(raw).copied().unwrap_or(text.len())
            }
        };
        for index in 0..visible {
            let Some(line) = layout.get(index) else {
                break;
            };
            let metrics = line.metrics();
            let raw_range = line.text_range();
            lines.push(LineMetrics {
                range: map(raw_range.start)..map(raw_range.end),
                baseline: metrics.baseline,
                height: metrics.line_height,
            });
            height += f64::from(metrics.line_height);
            let line_width = metrics.inline_min_coord + metrics.advance + metrics.indent.max(0.0)
                - metrics.hanging_advance;
            max_width = max_width.max(line_width);
        }
        let width = if visible == layout.len() {
            layout.width()
        } else {
            max_width.max(0.0)
        };
        let glyph_runs = collect_glyph_runs(
            &layout,
            fonts,
            visible,
            &text,
            &raw_to_clean,
            &marker_offsets,
        );
        let decorations = collect_decorations(&layout, visible);
        Self {
            layout,
            size: Size::new(width, height as f32),
            lines,
            glyph_runs,
            decorations,
            visible_lines: visible,
            text,
            span_ranges,
            raw_to_clean,
            padding_clean_positions,
            identity_indices,
        }
    }

    /// Maps a clean byte offset to the parley byte offset.
    ///
    /// `after_boxes` chooses whether padding boxes at the same clean boundary
    /// count as preceding (`true`) or following (`false`) the offset.
    fn clean_to_raw(&self, clean: usize, after_boxes: bool) -> usize {
        if self.identity_indices {
            return clean;
        }
        let mut skipped = 0usize;
        for &(position, bytes) in &self.padding_clean_positions {
            if position < clean || (after_boxes && position == clean) {
                skipped += bytes;
            }
        }
        clean + skipped
    }

    fn raw_to_clean(&self, raw: usize) -> usize {
        if self.identity_indices {
            return raw;
        }
        self.raw_to_clean
            .get(raw)
            .copied()
            .unwrap_or(self.text.len())
    }

    /// Maps a clean byte range to the raw range to select, or `None` when it
    /// selects nothing.
    fn raw_range(&self, range: Range<usize>) -> Option<Range<usize>> {
        let len = if self.identity_indices {
            self.layout.text_len()
        } else {
            self.text.len()
        };
        let start = range.start.min(len);
        let end = range.end.min(len);
        if start >= end || self.visible_lines == 0 {
            return None;
        }
        let raw_len = self.layout.text_len();
        let raw_start = self.clean_to_raw(start, true).min(raw_len);
        let raw_end = self.clean_to_raw(end, false).min(raw_len);
        (raw_start < raw_end).then_some(raw_start..raw_end)
    }

    /// Returns the start of the cluster at a raw offset, or the text length
    /// behind the last cluster.
    fn cluster_start(&self, raw: usize) -> usize {
        Cluster::from_byte_index(&self.layout, raw).map_or_else(
            || self.layout.text_len(),
            |cluster| cluster.text_range().start,
        )
    }

    /// Converts a selection box unless it lies outside the visible lines.
    fn visible_rect(&self, bbox: BoundingBox, line_index: usize) -> Option<Rect> {
        if line_index >= self.visible_lines
            || !bbox.x0.is_finite()
            || !bbox.y0.is_finite()
            || !bbox.x1.is_finite()
            || !bbox.y1.is_finite()
            || bbox.y0 >= f64::from(self.size.height) - 0.001
        {
            return None;
        }
        let rect = Rect::new(
            bbox.x0 as f32,
            bbox.y0 as f32,
            (bbox.x1 - bbox.x0) as f32,
            (bbox.y1 - bbox.y0) as f32,
        );
        (rect.size.width > 0.0 && rect.size.height > 0.0).then_some(rect)
    }

    /// Adds the rectangles of the `spans` on one line in a single walk over its
    /// clusters. The boxes match those of parley's `Selection::geometry`.
    fn line_span_rects(
        &self,
        line_index: usize,
        line: &parley::Line<'_, Rgba>,
        spans: &[RawSpan],
        rects: &mut [Vec<Rect>],
    ) {
        let metrics = line.metrics();
        let top = f64::from(metrics.block_min_coord.min(metrics.content_block_min_coord));
        let bottom = f64::from(metrics.block_max_coord.max(metrics.content_block_max_coord));
        let left = f64::from(metrics.offset) + f64::from(metrics.inline_min_coord);
        let line_range = line.text_range();
        let hard_break = (line.break_reason() == BreakReason::Explicit)
            .then(|| line_range.end.checked_sub(1))
            .flatten()
            .and_then(|index| Cluster::from_byte_index(&self.layout, index));
        // Width of the small box that shows a selected line break.
        let newline = hard_break.as_ref().map_or(0.0, |cluster| {
            const RATIO: f64 = 0.25;
            let run = cluster.run();
            let metrics = run.font_metrics();
            (f64::from(metrics.ascent) + f64::from(metrics.descent)) * RATIO
        });
        // From right to left the box is detached from a span that ends with the
        // break, so it only shows when the span goes on in the next line.
        let breaks = |span: &RawSpan| {
            hard_break.as_ref().is_some_and(|cluster| {
                span.end > line_range.end || (span.end == line_range.end && !cluster.is_rtl())
            })
        };
        let mut push = |index: usize, start: f64, end: f64| {
            if start != end {
                let bbox = BoundingBox::new(start, top, end, bottom);
                rects[index].extend(self.visible_rect(bbox, line_index));
            }
        };
        // A span that starts before and ends after the line covers all of it.
        if let [span] = spans
            && span.start < line_range.start
            && (span.end > line_range.end || breaks(span))
        {
            push(
                span.index,
                left,
                left + f64::from(metrics.advance) + newline,
            );
            return;
        }
        // Current stretch of clusters of one span.
        let mut current: Option<usize> = None;
        let mut start_x = left;
        let mut x = left;
        for run in line.runs() {
            for cluster in run.visual_clusters() {
                let byte = cluster.text_range().start;
                let owner = match current {
                    Some(index) if spans[index].contains(byte) => current,
                    _ => {
                        let next = spans.partition_point(|span| span.start <= byte);
                        next.checked_sub(1)
                            .filter(|index| spans[*index].contains(byte))
                    }
                };
                if owner != current {
                    if let Some(index) = current {
                        push(spans[index].index, start_x, x);
                    }
                    current = owner;
                    start_x = x;
                }
                x += f64::from(cluster.advance());
            }
        }
        let breaking = spans
            .len()
            .checked_sub(1)
            .filter(|last| breaks(&spans[*last]));
        if let Some(index) = current {
            let end = if breaking == current { x + newline } else { x };
            push(spans[index].index, start_x, end);
        }
        if let Some(index) = breaking
            && breaking != current
        {
            push(spans[index].index, x, x + newline);
        }
    }

    /// Returns the line index containing the given block-axis coordinate.
    fn line_at_y(&self, y: f32) -> usize {
        let mut top = 0.0_f32;
        for index in 0..self.visible_lines {
            let Some(line) = self.layout.get(index) else {
                break;
            };
            let height = line.metrics().line_height;
            if y < top + height {
                return index;
            }
            top += height;
        }
        self.visible_lines.saturating_sub(1)
    }
}

impl TextLayout for ShapedLayout {
    fn size(&self) -> Size {
        self.size
    }

    fn glyph_runs(&self) -> Vec<GlyphRun> {
        self.glyph_runs.clone()
    }

    fn hit_test(&self, point: Point) -> Option<TextHit> {
        if self.visible_lines == 0
            || self.size.height <= 0.0
            || !point.x.is_finite()
            || !point.y.is_finite()
        {
            return None;
        }
        let max_y = (self.size.height - 0.001).max(0.0);
        let y = point.y.clamp(0.0, max_y);
        let line = self.line_at_y(y);
        let cursor = parley::editing::Cursor::from_point(&self.layout, point.x, y);
        Some(TextHit {
            byte_index: self.raw_to_clean(cursor.index()),
            affinity: affinity_from_parley(cursor.affinity()),
            line,
        })
    }

    fn word_range(&self, point: Point) -> Option<Range<usize>> {
        if self.visible_lines == 0 || !point.x.is_finite() || !point.y.is_finite() {
            return None;
        }
        let y = point.y.clamp(0.0, (self.size.height - 0.001).max(0.0));
        let range =
            parley::editing::Selection::word_from_point(&self.layout, point.x, y).text_range();
        Some(self.raw_to_clean(range.start)..self.raw_to_clean(range.end))
    }

    fn caret_rect(&self, byte_index: usize, affinity: Affinity) -> Option<Rect> {
        let text_len = if self.identity_indices {
            self.layout.text_len()
        } else {
            self.text.len()
        };
        if self.visible_lines == 0 || byte_index > text_len {
            return None;
        }
        let raw_index = self.clean_to_raw(byte_index, byte_index < text_len);
        if raw_index > self.layout.text_len() {
            return None;
        }
        let cursor = parley::editing::Cursor::from_byte_index(
            &self.layout,
            raw_index,
            affinity_to_parley(affinity),
        );
        let bbox = cursor.geometry(&self.layout, 1.0);
        if !bbox.x0.is_finite()
            || !bbox.y0.is_finite()
            || !bbox.x1.is_finite()
            || !bbox.y1.is_finite()
        {
            return None;
        }
        if bbox.y0 >= f64::from(self.size.height) - 0.001 {
            return None;
        }
        Some(Rect::new(
            bbox.x0 as f32,
            bbox.y0 as f32,
            (bbox.x1 - bbox.x0) as f32,
            (bbox.y1 - bbox.y0) as f32,
        ))
    }

    fn selection_rects(&self, range: Range<usize>) -> Vec<Rect> {
        let Some(range) = self.raw_range(range) else {
            return Vec::new();
        };
        let anchor = parley::editing::Cursor::from_byte_index(
            &self.layout,
            range.start,
            ParleyAffinity::Downstream,
        );
        let focus = parley::editing::Cursor::from_byte_index(
            &self.layout,
            range.end,
            ParleyAffinity::Upstream,
        );
        parley::editing::Selection::new(anchor, focus)
            .geometry(&self.layout)
            .into_iter()
            .filter_map(|(bbox, line_index)| self.visible_rect(bbox, line_index))
            .collect()
    }

    fn span_rects(&self) -> Vec<Vec<Rect>> {
        let mut rects = vec![Vec::new(); self.span_ranges.len()];
        let mut spans = Vec::with_capacity(self.span_ranges.len());
        for (index, range) in self.span_ranges.iter().enumerate() {
            if range.is_empty() {
                continue;
            }
            let Some(raw) = self.raw_range(range.clone()) else {
                continue;
            };
            let start = self.cluster_start(raw.start);
            let end = self.cluster_start(raw.end);
            if start < end {
                spans.push(RawSpan { start, end, index });
            }
        }
        if spans.windows(2).any(|pair| pair[0].end > pair[1].start) {
            // One pass needs separate spans in text order.
            for (index, range) in self.span_ranges.iter().enumerate() {
                rects[index] = self.selection_rects(range.clone());
            }
            return rects;
        }
        let mut first = 0;
        for line_index in 0..self.visible_lines {
            let Some(line) = self.layout.get(line_index) else {
                break;
            };
            let line_range = line.text_range();
            while spans
                .get(first)
                .is_some_and(|span| span.end <= line_range.start)
            {
                first += 1;
            }
            let count = spans[first.min(spans.len())..]
                .iter()
                .take_while(|span| span.start < line_range.end)
                .count();
            if count > 0 {
                self.line_span_rects(line_index, &line, &spans[first..first + count], &mut rects);
            }
        }
        rects
    }

    fn lines(&self) -> &[LineMetrics] {
        &self.lines
    }

    fn text(&self) -> &str {
        &self.text
    }

    fn span_ranges(&self) -> &[Range<usize>] {
        &self.span_ranges
    }

    fn decorations(&self) -> Vec<TextDecorationLine> {
        self.decorations.clone()
    }
}

/// One span ready for shaping, with its inline padding and source span index.
#[derive(Clone)]
struct LayoutSpan {
    text: String,
    style: TextStyle,
    padding_left: f32,
    padding_right: f32,
    origin: usize,
}

impl LayoutSpan {
    fn from_public(index: usize, span: &TextSpan, padding: InlineSpanPadding) -> Self {
        Self {
            text: span.text.clone(),
            style: span.style.clone(),
            padding_left: padding.left,
            padding_right: padding.right,
            origin: index,
        }
    }
}

/// Shaped text together with the whitespace-processed built text.
struct BuiltText {
    layout: Layout<Rgba>,
    /// Laid-out text after whitespace processing, excluding internal padding
    /// markers.
    text: String,
    /// Maps every raw parley byte offset to the clean text.
    raw_to_clean: Vec<usize>,
    /// Clean byte boundary and byte length of each removed internal marker.
    padding_clean_positions: Vec<(usize, usize)>,
    /// Raw byte offsets of the removed internal marker characters.
    marker_offsets: Vec<usize>,
}

/// Width-independent shaping result: the parley layout before line breaking,
/// together with the whitespace-processed text and the byte-offset mappings.
///
/// Cached in [`ShapeCache`] and cloned per requested width by [`break_text`],
/// which performs the only width-dependent steps (alignment and line
/// breaking) on the clone.
struct UnbrokenText {
    /// Shaped layout with no lines broken yet.
    layout: Layout<Rgba>,
    /// Laid-out text after whitespace processing, excluding internal padding
    /// markers.
    text: String,
    /// Maps every raw parley byte offset to the clean text.
    raw_to_clean: Vec<usize>,
    /// Clean byte boundary and byte length of each removed internal marker.
    padding_clean_positions: Vec<(usize, usize)>,
    /// Raw byte offsets of the removed internal marker characters.
    marker_offsets: Vec<usize>,
}

/// Removes internal padding markers from the raw parley text and builds the
/// byte-offset mapping.
fn clean_text_and_mapping(
    raw: &str,
    marker_offsets: &[usize],
) -> (String, Vec<usize>, Vec<(usize, usize)>) {
    let mut clean = String::with_capacity(raw.len());
    let mut raw_to_clean = vec![0usize; raw.len() + 1];
    let mut padding_clean_positions = Vec::with_capacity(marker_offsets.len());
    let mut next_marker = 0usize;
    let mut clean_len = 0usize;
    for (raw_index, ch) in raw.char_indices() {
        if next_marker < marker_offsets.len() && raw_index == marker_offsets[next_marker] {
            raw_to_clean[raw_index..raw_index + ch.len_utf8()].fill(clean_len);
            padding_clean_positions.push((clean_len, ch.len_utf8()));
            next_marker += 1;
            continue;
        }
        for index in 0..ch.len_utf8() {
            raw_to_clean[raw_index + index] = clean_len + index;
        }
        clean.push(ch);
        clean_len += ch.len_utf8();
    }
    raw_to_clean[raw.len()] = clean_len;
    (clean, raw_to_clean, padding_clean_positions)
}

/// Keeps word joiners next to inline padding boxes unbreakable.
fn inline_padding_break_override(cx: LineBreakContext) -> Option<bool> {
    if cx.before == '\u{2060}' || cx.after == '\u{2060}' {
        Some(false)
    } else {
        None
    }
}

static INLINE_PADDING_BREAK_OVERRIDE: &LineBreakOverrideFn =
    &(inline_padding_break_override as fn(LineBreakContext) -> Option<bool>);

/// Shapes spans without breaking lines and returns the layout, its raw text and
/// the offsets of the internal markers.
///
/// `tabs` holds the extra letter spacing of each tab character in text order.
fn shape_spans(
    fonts: &mut FontStore,
    spans: &[LayoutSpan],
    paragraph: &ParagraphStyle,
    line_height: ParleyLineHeight,
    min_content: bool,
    mut tabs: &[f32],
) -> (Layout<Rgba>, String, Vec<usize>) {
    let root_style = match spans.first() {
        Some(span) => {
            let mut style = parley_style(&span.style, paragraph, line_height);
            if min_content {
                style.overflow_wrap = OverflowWrap::Normal;
            }
            style
        }
        None => default_parley_style(line_height),
    };
    let (font_cx, layout_cx) = fonts.contexts();
    let mut builder = layout_cx.tree_builder(font_cx, 1.0, false, &root_style);
    builder.set_line_break_override(Some(INLINE_PADDING_BREAK_OVERRIDE));
    // Word joiners keep each padding box attached to its text on the inner
    // side while leaving the outer side breakable.
    const WORD_JOINER: &str = "\u{2060}";
    let mut marker_offsets = Vec::new();
    let fffc_len = '\u{FFFC}'.len_utf8();
    let word_joiner_len = WORD_JOINER.len();
    let record_last = |marker_offsets: &mut Vec<usize>, bytes: usize, text_len: usize| {
        if text_len >= bytes {
            marker_offsets.push(text_len - bytes);
        }
    };
    for (index, span) in spans.iter().enumerate() {
        if span.padding_left > 0.0 {
            builder.push_inline_box(InlineBox {
                id: (index as u64) * 2 + 1,
                index: 0,
                width: span.padding_left,
                height: 0.0,
                baseline: Some(0.0),
                vertical_align: VerticalAlign::BASELINE,
            });
            let end = builder.text().len();
            record_last(&mut marker_offsets, fffc_len, end);
            builder.push_text(WORD_JOINER);
            let end = builder.text().len();
            record_last(&mut marker_offsets, word_joiner_len, end);
        }
        if !span.text.is_empty() {
            let mut style = parley_style(&span.style, paragraph, line_height);
            if min_content {
                style.overflow_wrap = OverflowWrap::Normal;
            }
            let mut rest = span.text.as_str();
            while let Some(tab) = rest.find('\t').filter(|_| !tabs.is_empty()) {
                let (spacing, later) = tabs.split_first().unwrap_or((&0.0, &[]));
                let mut tab_style = style.clone();
                tab_style.letter_spacing += spacing;
                if tab > 0 {
                    builder.push_style_span(style.clone());
                    builder.push_text(&rest[..tab]);
                    builder.pop_style_span();
                }
                builder.push_style_span(tab_style);
                builder.push_text("\t");
                builder.pop_style_span();
                rest = &rest[tab + 1..];
                tabs = later;
            }
            if !rest.is_empty() {
                builder.push_style_span(style);
                builder.push_text(rest);
                builder.pop_style_span();
            }
        }
        if span.padding_right > 0.0 {
            builder.push_text(WORD_JOINER);
            let end = builder.text().len();
            record_last(&mut marker_offsets, word_joiner_len, end);
            builder.push_inline_box(InlineBox {
                id: (index as u64) * 2 + 2,
                index: 0,
                width: span.padding_right,
                height: 0.0,
                baseline: Some(0.0),
                vertical_align: VerticalAlign::BASELINE,
            });
            let end = builder.text().len();
            record_last(&mut marker_offsets, fffc_len, end);
        }
    }
    let (layout, raw_text) = builder.build();
    (layout, raw_text, marker_offsets)
}

/// Returns the extra letter spacing that ends every preserved tab at a tab stop.
///
/// Stops count from the last line break in the text, so they are exact unless
/// the line wraps before the tab.
fn tab_spacings(
    fonts: &mut FontStore,
    spans: &[LayoutSpan],
    paragraph: &ParagraphStyle,
    line_height: ParleyLineHeight,
) -> Vec<f32> {
    let preserved = matches!(paragraph.white_space, WhiteSpace::Pre | WhiteSpace::PreWrap);
    let Some(first) = spans.first() else {
        return Vec::new();
    };
    if !preserved || !spans.iter().any(|span| span.text.contains('\t')) {
        return Vec::new();
    }
    let mut space = first.clone();
    space.text = String::from(" ");
    space.padding_left = 0.0;
    space.padding_right = 0.0;
    let (mut layout, _, _) = shape_spans(fonts, &[space], paragraph, line_height, false, &[]);
    layout.break_all_lines(None);
    let space = layout.full_width();
    let interval = space * TAB_SIZE;
    if !interval.is_finite() || interval <= 0.0 {
        return Vec::new();
    }
    let (mut layout, raw_text, _) = shape_spans(fonts, spans, paragraph, line_height, false, &[]);
    layout.break_all_lines(None);
    let mut spacings = Vec::new();
    for line in layout.lines() {
        let mut x = 0.0_f32;
        for run in line.runs() {
            for cluster in run.clusters() {
                let advance = cluster.advance();
                let byte = cluster.text_range().start;
                if raw_text.as_bytes().get(byte) != Some(&b'\t') {
                    x += advance;
                    continue;
                }
                // A tab is at least half a space wide, as in CSS.
                let stop = ((x + space * 0.5) / interval).ceil() * interval;
                spacings.push((byte, stop - x - advance));
                x = stop;
            }
        }
    }
    // Runs come in visual order, the spans in text order.
    spacings.sort_unstable_by_key(|(byte, _)| *byte);
    spacings.into_iter().map(|(_, spacing)| spacing).collect()
}

#[cfg(test)]
thread_local! {
    /// Number of real unbroken shaping operations, independent of cache lookups.
    static SHAPE_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Shapes spans into an unbroken parley layout without applying ellipsis,
/// clipping, alignment, or line breaking.
///
/// Everything here is independent of the requested width: tab stops are
/// computed from hard breaks only, and line breaking happens later in
/// [`break_text`]. The result is cached in [`ShapeCache`] and reused across
/// widths.
fn shape_unbroken(
    fonts: &mut FontStore,
    spans: &[LayoutSpan],
    paragraph: &ParagraphStyle,
    min_content: bool,
) -> Result<UnbrokenText, TextError> {
    #[cfg(test)]
    SHAPE_CALLS.with(|count| count.set(count.get() + 1));
    let line_height = map_line_height(paragraph.line_height)?;
    let tabs = tab_spacings(fonts, spans, paragraph, line_height);
    let (layout, raw_text, marker_offsets) =
        shape_spans(fonts, spans, paragraph, line_height, min_content, &tabs);
    let (text, raw_to_clean, padding_clean_positions) =
        clean_text_and_mapping(&raw_text, &marker_offsets);
    Ok(UnbrokenText {
        layout,
        text,
        raw_to_clean,
        padding_clean_positions,
        marker_offsets,
    })
}

/// Breaks a cached shaping at the requested width.
///
/// Clones the width-independent shaping and applies alignment and line
/// breaking to the clone, so the cached unbroken layout stays reusable for
/// other widths. Breaking a clone of the unbroken layout produces exactly the
/// lines that breaking a freshly shaped layout would.
fn break_text(
    unbroken: &UnbrokenText,
    paragraph: &ParagraphStyle,
    break_width: Option<f32>,
    align_width: Option<f32>,
) -> BuiltText {
    let mut layout = unbroken.layout.clone();
    // When the break width is widened by the wrap tolerance, lines still
    // align within the real box width; `align_when_overflowing` keeps end and
    // centre alignment for lines that fit only through the tolerance.
    let split_widths = matches!((break_width, align_width), (Some(brk), Some(aln)) if brk > aln);
    layout.set_alignment(
        map_alignment(paragraph.align),
        AlignmentOptions {
            align_when_overflowing: split_widths,
            ..AlignmentOptions::default()
        },
    );
    match (break_width, align_width) {
        (Some(brk), Some(aln)) if brk > aln => {
            // Break at the widened width but report the real width per line
            // so alignment uses the exact box (parley's per-line alignment
            // width escape hatch).
            let mut breaker = layout.break_lines();
            {
                let state = breaker.state_mut();
                state.set_layout_max_advance(brk);
                state.set_line_max_advance(brk);
            }
            while breaker.break_next().is_some() {
                breaker.set_prior_line_width(aln);
            }
        }
        _ => layout.break_all_lines(break_width),
    }
    BuiltText {
        layout,
        text: unbroken.text.clone(),
        raw_to_clean: unbroken.raw_to_clean.clone(),
        padding_clean_positions: unbroken.padding_clean_positions.clone(),
        marker_offsets: unbroken.marker_offsets.clone(),
    }
}

/// Shapes spans into a parley layout without applying ellipsis or clipping.
fn shape_raw(
    fonts: &mut FontStore,
    spans: &[LayoutSpan],
    paragraph: &ParagraphStyle,
    break_width: Option<f32>,
    align_width: Option<f32>,
) -> Result<BuiltText, TextError> {
    let min_content = break_width == Some(0.0);
    let unbroken = shape_unbroken(fonts, spans, paragraph, min_content)?;
    Ok(break_text(&unbroken, paragraph, break_width, align_width))
}

/// Builds the public layout view from an editor's shaped parley layout.
///
/// Unlike span layouts, editor layouts keep every line visible and index the
/// raw editor buffer, so all lines are exposed and no ellipsis applies.
pub(crate) fn shaped_from_layout(
    layout: Layout<Rgba>,
    text: String,
    fonts: &mut FontStore,
) -> ShapedLayout {
    let visible = layout.len();
    ShapedLayout::new(
        BuiltText {
            layout,
            text,
            raw_to_clean: Vec::new(),
            padding_clean_positions: Vec::new(),
            marker_offsets: Vec::new(),
        },
        visible,
        fonts,
        Vec::new(),
        true,
    )
}

/// Shapes and lays out rich-text spans, returning a cached layout.
pub(crate) fn layout(
    fonts: &mut FontStore,
    cache: &mut LayoutCache,
    spans: &[TextSpan],
    paragraph: &ParagraphStyle,
    max_width: Option<f32>,
    scale: f32,
) -> Result<Rc<ShapedLayout>, TextError> {
    layout_with_inline_padding(fonts, cache, spans, &[], paragraph, max_width, scale)
}

/// Shapes and lays out spans with per-span horizontal inline padding.
pub(crate) fn layout_with_inline_padding(
    fonts: &mut FontStore,
    cache: &mut LayoutCache,
    spans: &[TextSpan],
    padding: &[InlineSpanPadding],
    paragraph: &ParagraphStyle,
    max_width: Option<f32>,
    scale: f32,
) -> Result<Rc<ShapedLayout>, TextError> {
    validate_request(spans, padding, paragraph, max_width, scale)?;
    // The layout engine snaps box edges to device pixels, so the content width
    // a text node is laid out at can end up a fraction of a device pixel below
    // the measured max-content width. Breaking at that exact width would wrap
    // the last word of a one-line label; break with a tolerance of one device
    // pixel (at least one logical pixel, so the cache stays scale-invariant)
    // instead. The tolerance only widens the line-break decision; alignment
    // and the ellipsis fit use the real width. Min-content (0) and
    // max-content (None) stay unchanged.
    let break_width = max_width.map(|width| {
        if width > 0.0 {
            width + 1.0f32.max(1.0 / scale) + WIDTH_EPSILON
        } else {
            width
        }
    });
    let generation = fonts.generation();
    if cache.generation != generation {
        cache.clear();
        cache.generation = generation;
    }
    let key = LayoutKey::new(spans, padding, paragraph, break_width);
    if let Some(existing) = cache.get(&key) {
        return Ok(existing);
    }
    let layout_spans: Vec<LayoutSpan> = spans
        .iter()
        .enumerate()
        .map(|(index, span)| {
            LayoutSpan::from_public(index, span, padding.get(index).copied().unwrap_or_default())
        })
        .collect();
    let result = Rc::new(compute_layout(
        fonts,
        cache,
        &layout_spans,
        paragraph,
        break_width,
        max_width,
    )?);
    cache.insert(Rc::new(key), Rc::clone(&result));
    Ok(result)
}

/// Computes one layout including whitespace collapse, clipping, and ellipsis.
///
/// The width-independent shaping of the full text goes through the
/// [`ShapeCache`], so laying the same content out at another width only
/// breaks a clone of the cached unbroken layout. The ellipsis search shapes
/// its truncation candidates directly, as before.
fn compute_layout(
    fonts: &mut FontStore,
    cache: &mut LayoutCache,
    spans: &[LayoutSpan],
    paragraph: &ParagraphStyle,
    break_width: Option<f32>,
    align_width: Option<f32>,
) -> Result<ShapedLayout, TextError> {
    if spans.iter().all(|span| span.text.is_empty()) || paragraph.max_lines == Some(0) {
        return Ok(ShapedLayout::empty_with_span_count(spans.len()));
    }
    let min_content = break_width == Some(0.0);
    let full = {
        let key = ShapeKey::new(spans, paragraph, min_content);
        match cache.shapes.get(&key) {
            Some(unbroken) => break_text(&unbroken, paragraph, break_width, align_width),
            None => {
                let unbroken = shape_unbroken(fonts, spans, paragraph, min_content)?;
                let built = break_text(&unbroken, paragraph, break_width, align_width);
                cache.insert_shape(Rc::new(key), Rc::new(unbroken));
                built
            }
        }
    };
    if full.text.is_empty() || full.layout.is_empty() {
        return Ok(ShapedLayout::empty_with_span_count(spans.len()));
    }
    let clip_limit = paragraph.max_lines.unwrap_or(usize::MAX);
    if paragraph.text_overflow == TextOverflow::Ellipsis && break_width != Some(0.0) {
        let overflow_lines = full.layout.len() > clip_limit;
        // The overflow decision keeps the tolerance: a text that fits only
        // through it is not ellipsised.
        let overflow_width =
            break_width.is_some_and(|width| full.layout.width() > width + WIDTH_EPSILON);
        if overflow_lines || overflow_width {
            let (final_built, final_spans) =
                ellipsize(fonts, spans, &full, paragraph, break_width, align_width)?;
            let final_ranges = span_ranges_for(
                &final_spans,
                &final_built.text,
                paragraph.white_space,
                spans.len(),
            );
            let visible = clip_limit.min(final_built.layout.len());
            return Ok(ShapedLayout::new(
                final_built,
                visible,
                fonts,
                final_ranges,
                false,
            ));
        }
    }
    let span_ranges = span_ranges_for(spans, &full.text, paragraph.white_space, spans.len());
    let visible = clip_limit.min(full.layout.len());
    Ok(ShapedLayout::new(full, visible, fonts, span_ranges, false))
}

/// Builds one range per original span from a style map.
fn span_ranges_for(
    spans: &[LayoutSpan],
    built_text: &str,
    white_space: WhiteSpace,
    span_count: usize,
) -> Vec<Range<usize>> {
    let mut ranges = vec![0..0; span_count];
    let map = build_layout_style_map(spans, built_text, white_space);
    for (byte_index, ch) in built_text.char_indices() {
        let Some(span_index) = map.get(byte_index).copied() else {
            continue;
        };
        let Some(span) = spans.get(span_index) else {
            continue;
        };
        let origin = span.origin.min(span_count.saturating_sub(1));
        let entry = &mut ranges[origin];
        if entry.start == entry.end && entry.start == 0 {
            entry.start = byte_index;
        }
        // Use the actual start of this character's contribution.
        if entry.end < byte_index {
            entry.end = byte_index;
        }
        let end = byte_index + ch.len_utf8();
        if end > entry.end {
            entry.end = end;
        }
        if entry.start > byte_index {
            entry.start = byte_index;
        }
    }
    ranges
}

/// Truncates a layout with an ellipsis to fit the line and width limits.
///
/// With preserved whitespace each hard line that overflows the width is
/// truncated on its own and the other lines are kept; otherwise one ellipsis
/// ends the largest fitting prefix of the whole text.
fn ellipsize(
    fonts: &mut FontStore,
    spans: &[LayoutSpan],
    full: &BuiltText,
    paragraph: &ParagraphStyle,
    break_width: Option<f32>,
    align_width: Option<f32>,
) -> Result<(BuiltText, Vec<LayoutSpan>), TextError> {
    if matches!(
        paragraph.white_space,
        WhiteSpace::Pre | WhiteSpace::PreWrap | WhiteSpace::PreLine
    ) && let Some(result) =
        ellipsize_hard_lines(fonts, spans, paragraph, break_width, align_width)?
    {
        return Ok(result);
    }
    ellipsize_whole_text(fonts, spans, full, paragraph, break_width, align_width)
}

/// Truncates each hard line that overflows the width on its own and keeps
/// the other lines, instead of dropping everything after the first
/// overflowing hard line.
///
/// Returns `None` when there are no hard lines or none of them overflows, so
/// the caller keeps the whole-text search, which preserves `max_lines`
/// clamping and the wrapping modes exactly as before.
fn ellipsize_hard_lines(
    fonts: &mut FontStore,
    spans: &[LayoutSpan],
    paragraph: &ParagraphStyle,
    break_width: Option<f32>,
    align_width: Option<f32>,
) -> Result<Option<(BuiltText, Vec<LayoutSpan>)>, TextError> {
    let Some(break_width) = break_width else {
        return Ok(None);
    };
    let lines = split_spans_at_hard_breaks(spans);
    if lines.len() <= 1 {
        return Ok(None);
    }
    let candidate_paragraph = clipped_paragraph(paragraph);
    let mut shaped = Vec::with_capacity(lines.len());
    let mut any_overflow = false;
    for line_spans in &lines {
        let built = shape_raw(
            fonts,
            line_spans,
            &candidate_paragraph,
            Some(break_width),
            align_width,
        )?;
        // The same threshold as the whole-text overflow decision: a hard
        // line that fits only through the wrap tolerance is not truncated.
        any_overflow |= built.layout.width() > break_width + WIDTH_EPSILON;
        shaped.push(built);
    }
    if !any_overflow {
        return Ok(None);
    }
    let mut final_spans = Vec::new();
    for (line_spans, built) in lines.iter().zip(&shaped) {
        if built.layout.width() > break_width + WIDTH_EPSILON {
            let (_, mut truncated) = ellipsize_whole_text(
                fonts,
                line_spans,
                built,
                &candidate_paragraph,
                Some(break_width),
                align_width,
            )?;
            // The cut lies before the hard break that ends the line and the
            // ellipsis takes its place, so put the break back after the
            // ellipsis to keep the next hard line separate.
            if let Some((break_text, style, origin)) = trailing_break(line_spans) {
                truncated.push(LayoutSpan {
                    text: break_text,
                    style,
                    padding_left: 0.0,
                    padding_right: 0.0,
                    origin,
                });
            }
            final_spans.extend(truncated);
        } else {
            final_spans.extend(line_spans.iter().cloned());
        }
    }
    let final_built = shape_raw(
        fonts,
        &final_spans,
        &candidate_paragraph,
        Some(break_width),
        align_width,
    )?;
    let target_lines = paragraph.max_lines.unwrap_or(usize::MAX);
    if final_built.layout.len() > target_lines {
        // Line clamping keeps its whole-text behavior on the truncated text.
        let (built, clamped) = ellipsize_whole_text(
            fonts,
            &final_spans,
            &final_built,
            paragraph,
            Some(break_width),
            align_width,
        )?;
        return Ok(Some((built, clamped)));
    }
    Ok(Some((final_built, final_spans)))
}

/// Splits spans into one span list per hard line, keeping each break with the
/// line it ends. Inline padding stays on the first and last fragment of a
/// span, so a span crossing a break keeps its padding exactly once.
fn split_spans_at_hard_breaks(spans: &[LayoutSpan]) -> Vec<Vec<LayoutSpan>> {
    let mut lines: Vec<Vec<LayoutSpan>> = vec![Vec::new()];
    for span in spans {
        let bytes = span.text.as_bytes();
        let mut fragments: Vec<(Range<usize>, bool)> = Vec::new();
        let mut start = 0usize;
        for (index, &byte) in bytes.iter().enumerate() {
            let break_here =
                byte == b'\n' || (byte == b'\r' && bytes.get(index + 1) != Some(&b'\n'));
            if break_here {
                fragments.push((start..index + 1, true));
                start = index + 1;
            }
        }
        fragments.push((start..bytes.len(), false));
        let first = fragments.iter().position(|(range, _)| !range.is_empty());
        let last = fragments.iter().rposition(|(range, _)| !range.is_empty());
        let (Some(first), Some(last)) = (first, last) else {
            // An empty span keeps its padding boxes on the current line.
            lines.last_mut().expect("one line list").push(span.clone());
            continue;
        };
        for (position, (range, breaks)) in fragments.into_iter().enumerate() {
            if range.is_empty() {
                continue;
            }
            let fragment = LayoutSpan {
                text: span.text[range].to_owned(),
                style: span.style.clone(),
                padding_left: if position == first {
                    span.padding_left
                } else {
                    0.0
                },
                padding_right: if position == last {
                    span.padding_right
                } else {
                    0.0
                },
                origin: span.origin,
            };
            lines.last_mut().expect("one line list").push(fragment);
            if breaks {
                lines.push(Vec::new());
            }
        }
    }
    lines
}

/// Returns the hard break that ends a line's last fragment, with the style
/// and origin of the fragment containing it, or `None` for the last line.
fn trailing_break(line_spans: &[LayoutSpan]) -> Option<(String, TextStyle, usize)> {
    let last = line_spans.last()?;
    let text = last.text.as_str();
    let break_len = if text.ends_with("\r\n") {
        2
    } else if text.ends_with(['\n', '\r']) {
        1
    } else {
        return None;
    };
    Some((
        text[text.len() - break_len..].to_owned(),
        last.style.clone(),
        last.origin,
    ))
}

/// Truncates the whole text with one ellipsis at the largest fitting prefix.
fn ellipsize_whole_text(
    fonts: &mut FontStore,
    spans: &[LayoutSpan],
    full: &BuiltText,
    paragraph: &ParagraphStyle,
    break_width: Option<f32>,
    align_width: Option<f32>,
) -> Result<(BuiltText, Vec<LayoutSpan>), TextError> {
    let built_text = full.text.as_str();
    let style_map = build_layout_style_map(spans, built_text, paragraph.white_space);
    let cluster_ranges = collect_cluster_ranges(&full.layout, &full.raw_to_clean);
    let collapse_spaces = !matches!(paragraph.white_space, WhiteSpace::Pre | WhiteSpace::PreWrap);
    let target_lines = paragraph.max_lines.unwrap_or(usize::MAX);
    let candidates = ellipsis_candidates(built_text, &cluster_ranges, collapse_spaces);
    let candidate_paragraph = clipped_paragraph(paragraph);
    let best = find_ellipsis_cut(&candidates, |cut| {
        let candidate_spans = spans_from_prefix(built_text, &style_map, spans, cut);
        let candidate = shape_raw(
            fonts,
            &candidate_spans,
            &candidate_paragraph,
            break_width,
            align_width,
        )?;
        // The ellipsis fit uses the real width so the truncated line never
        // exceeds the box.
        Ok(candidate_fits(&candidate.layout, target_lines, align_width))
    })?;
    let final_spans = spans_from_prefix(built_text, &style_map, spans, best);
    let final_built = shape_raw(
        fonts,
        &final_spans,
        &clipped_paragraph(paragraph),
        break_width,
        align_width,
    )?;
    Ok((final_built, final_spans))
}

/// Byte offsets whose prefix can carry the ellipsis: character boundaries
/// that split neither a cluster nor a CRLF pair, trimmed of trailing
/// collapsible spaces.
fn ellipsis_candidates(
    built_text: &str,
    cluster_ranges: &[Range<usize>],
    collapse_spaces: bool,
) -> Vec<usize> {
    let mut cuts = Vec::new();
    cuts.push(0);
    for (index, _) in built_text.char_indices().skip(1) {
        cuts.push(index);
    }
    if !built_text.is_empty() {
        cuts.push(built_text.len());
    }
    cuts.retain(|&cut| !splits_crlf(built_text, cut) && is_cluster_boundary(cluster_ranges, cut));
    let mut trimmed: Vec<usize> = cuts
        .into_iter()
        .map(|cut| trim_cut(built_text, cut, collapse_spaces))
        .filter(|&cut| is_cluster_boundary(cluster_ranges, cut))
        .collect();
    trimmed.sort_unstable();
    trimmed.dedup();
    if trimmed.is_empty() || *trimmed.first().unwrap_or(&1) != 0 {
        trimmed.insert(0, 0);
    }
    trimmed
}

/// Binary-searches the largest candidate cut that `fits` accepts. The
/// candidates are sorted and the fit predicate is expected to accept a prefix
/// of them.
fn find_ellipsis_cut(
    candidates: &[usize],
    mut fits: impl FnMut(usize) -> Result<bool, TextError>,
) -> Result<usize, TextError> {
    let mut low = 0usize;
    let mut high = candidates.len();
    let mut best = 0usize;
    while low < high {
        let mid = low + (high - low) / 2;
        let cut = candidates[mid];
        if fits(cut)? {
            best = cut;
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    Ok(best)
}

/// Returns a copy of a paragraph without truncation behavior.
fn clipped_paragraph(paragraph: &ParagraphStyle) -> ParagraphStyle {
    let mut clipped = paragraph.clone();
    clipped.max_lines = None;
    clipped.text_overflow = TextOverflow::Clip;
    clipped
}

/// Checks whether a candidate layout satisfies the line and width limits.
fn candidate_fits(layout: &Layout<Rgba>, target_lines: usize, max_width: Option<f32>) -> bool {
    if layout.len() > target_lines {
        return false;
    }
    if let Some(width) = max_width
        && layout.width() > width + WIDTH_EPSILON
    {
        return false;
    }
    true
}

/// Builds spanning text from the built prefix plus an ellipsis.
fn spans_from_prefix(
    built_text: &str,
    style_map: &[usize],
    spans: &[LayoutSpan],
    cut: usize,
) -> Vec<LayoutSpan> {
    let ellipsis_index = if cut > 0 {
        built_text[..cut]
            .char_indices()
            .next_back()
            .and_then(|(index, _)| style_map.get(index).copied())
    } else {
        built_text
            .char_indices()
            .next()
            .and_then(|(index, _)| style_map.get(index).copied())
    };
    let ellipsis_span_index = ellipsis_index
        .filter(|index| spans.get(*index).is_some())
        .or_else(|| spans.iter().position(|span| !span.text.is_empty()));
    let ellipsis_source = ellipsis_span_index.and_then(|index| spans.get(index));

    let mut result = Vec::new();
    let mut current_span: Option<usize> = None;
    let mut current_text = String::new();
    let mut cut_source_present = false;
    let push_current = |result: &mut Vec<LayoutSpan>,
                        current_text: &mut String,
                        index: usize,
                        cut_source_present: &mut bool| {
        if let Some(source) = spans.get(index) {
            let is_ellipsis_source = ellipsis_span_index == Some(index);
            if is_ellipsis_source {
                *cut_source_present = true;
            }
            result.push(LayoutSpan {
                text: std::mem::take(current_text),
                style: source.style.clone(),
                padding_left: source.padding_left,
                // The ellipsis becomes the new end of the truncated run, so
                // its right padding belongs after the ellipsis, not between
                // the truncated text and the ellipsis.
                padding_right: if is_ellipsis_source {
                    0.0
                } else {
                    source.padding_right
                },
                origin: source.origin,
            });
        }
    };
    for (index, ch) in built_text[..cut].char_indices() {
        let span_index = style_map
            .get(index)
            .copied()
            .unwrap_or(0)
            .min(spans.len().saturating_sub(1));
        if current_span != Some(span_index)
            && let Some(previous) = current_span.replace(span_index)
        {
            push_current(
                &mut result,
                &mut current_text,
                previous,
                &mut cut_source_present,
            );
        }
        current_text.push(ch);
    }
    if let Some(previous) = current_span {
        push_current(
            &mut result,
            &mut current_text,
            previous,
            &mut cut_source_present,
        );
    }
    let ellipsis_style = ellipsis_source
        .map(|span| span.style.clone())
        .unwrap_or_else(default_text_style);
    let ellipsis_origin = ellipsis_source.map_or(0, |span| span.origin);
    let ellipsis_padding_left = if cut_source_present {
        0.0
    } else {
        ellipsis_source.map_or(0.0, |span| span.padding_left)
    };
    let ellipsis_padding_right = ellipsis_source.map_or(0.0, |span| span.padding_right);
    result.push(LayoutSpan {
        text: String::from("…"),
        style: ellipsis_style,
        padding_left: ellipsis_padding_left,
        padding_right: ellipsis_padding_right,
        origin: ellipsis_origin,
    });
    result
}

/// Default span style used when no span style is available.
fn default_text_style() -> TextStyle {
    TextStyle::new(16.0, Rgba::BLACK)
}

/// Maps bytes of the built text to source span indexes.
fn build_layout_style_map(
    spans: &[LayoutSpan],
    built_text: &str,
    white_space: WhiteSpace,
) -> Vec<usize> {
    let mut map = vec![0usize; built_text.len()];
    let mut source: Vec<(char, usize)> = Vec::new();
    for (span_index, span) in spans.iter().enumerate() {
        for ch in span.text.chars() {
            source.push((ch, span_index));
        }
    }
    let preserve_all = matches!(white_space, WhiteSpace::Pre | WhiteSpace::PreWrap);
    let collapse_breaks = matches!(white_space, WhiteSpace::Normal | WhiteSpace::NoWrap);
    let mut source_index = 0usize;
    let mut previous_span = 0usize;
    for (byte_index, built_char) in built_text.char_indices() {
        let mut matched: Option<(usize, usize)> = None;
        if preserve_all {
            if let Some(offset) = source[source_index..]
                .iter()
                .position(|(source_char, _)| *source_char == built_char)
            {
                let index = source_index + offset;
                matched = Some((source[index].1, index + 1));
            }
        } else if built_char == ' '
            && source
                .get(source_index)
                .is_some_and(|(source_char, _)| is_collapsible_space(*source_char, collapse_breaks))
        {
            let start = source_index;
            while source_index < source.len()
                && is_collapsible_space(source[source_index].0, collapse_breaks)
            {
                source_index += 1;
            }
            matched = Some((source[start].1, source_index));
        } else if let Some(offset) = source[source_index..]
            .iter()
            .position(|(source_char, _)| *source_char == built_char)
        {
            let index = source_index + offset;
            matched = Some((source[index].1, index + 1));
        }
        if matched.is_none()
            && let Some(index) = source
                .iter()
                .position(|(source_char, _)| *source_char == built_char)
        {
            matched = Some((source[index].1, index + 1));
        }
        let span_index = match matched {
            Some((span_index, next_index)) => {
                source_index = next_index;
                span_index
            }
            None => previous_span,
        };
        let span_index = span_index.min(spans.len().saturating_sub(1));
        map[byte_index] = span_index;
        previous_span = span_index;
    }
    map
}

/// Maps bytes of the built text to source span indexes for plain test spans.
#[cfg(test)]
fn build_style_map(spans: &[TextSpan], built_text: &str, white_space: WhiteSpace) -> Vec<usize> {
    let layout_spans: Vec<LayoutSpan> = spans
        .iter()
        .enumerate()
        .map(|(index, span)| LayoutSpan::from_public(index, span, InlineSpanPadding::ZERO))
        .collect();
    build_layout_style_map(&layout_spans, built_text, white_space)
}

/// Returns whether a character is collapsible whitespace in the given mode.
fn is_collapsible_space(ch: char, collapse_breaks: bool) -> bool {
    matches!(ch, ' ' | '\t')
        || (collapse_breaks && matches!(ch, '\n' | '\r' | '\u{000B}' | '\u{000C}'))
}

/// Collects cluster byte ranges of a layout for grapheme-safe truncation.
///
/// The ranges are disjoint and sorted by start, so a binary search finds the
/// one range that could contain a cut.
fn collect_cluster_ranges(layout: &Layout<Rgba>, raw_to_clean: &[usize]) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    for line in layout.lines() {
        for run in line.runs() {
            for cluster in run.visual_clusters() {
                let range = cluster.text_range();
                let start = raw_to_clean
                    .get(range.start)
                    .copied()
                    .unwrap_or(range.start);
                let end = raw_to_clean.get(range.end).copied().unwrap_or(range.end);
                if start < end {
                    ranges.push(start..end);
                }
            }
        }
    }
    ranges.sort_unstable_by_key(|range| range.start);
    ranges
}

#[cfg(test)]
thread_local! {
    /// Number of cluster ranges examined by [`is_cluster_boundary`], counted
    /// for the complexity regression test.
    static CLUSTER_RANGE_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Returns whether a byte offset lies on a cluster boundary.
///
/// The ranges are sorted by start and disjoint, so a binary search finds the
/// only range that could contain `cut` instead of scanning all of them.
fn is_cluster_boundary(ranges: &[Range<usize>], cut: usize) -> bool {
    let index = ranges.partition_point(|range| {
        #[cfg(test)]
        CLUSTER_RANGE_CHECKS.with(|checks| checks.set(checks.get() + 1));
        range.start < cut
    });
    #[cfg(test)]
    CLUSTER_RANGE_CHECKS.with(|checks| checks.set(checks.get() + 1));
    !index
        .checked_sub(1)
        .is_some_and(|last| cut < ranges[last].end)
}

/// Returns whether a byte offset splits a CRLF sequence.
fn splits_crlf(text: &str, cut: usize) -> bool {
    cut > 0
        && cut < text.len()
        && text.as_bytes()[cut - 1] == b'\r'
        && text.as_bytes()[cut] == b'\n'
}

/// Trims trailing spaces and tabs before an ellipsis in collapsible modes.
fn trim_cut(text: &str, cut: usize, collapse_spaces: bool) -> usize {
    if !collapse_spaces {
        return cut;
    }
    text[..cut].trim_end_matches([' ', '\t']).len()
}

/// Collects positioned glyph runs of the visible lines.
fn collect_glyph_runs(
    layout: &Layout<Rgba>,
    fonts: &mut FontStore,
    visible_lines: usize,
    text: &str,
    raw_to_clean: &[usize],
    marker_offsets: &[usize],
) -> Vec<GlyphRun> {
    let mut result = Vec::new();
    for line_index in 0..visible_lines {
        let Some(line) = layout.get(line_index) else {
            continue;
        };
        let mut cluster_cursors: HashMap<usize, usize> = HashMap::new();
        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                continue;
            };
            let run = glyph_run.run();
            let synthesis = run.synthesis();
            let coords: Vec<i16> = run
                .normalized_coords()
                .iter()
                .map(|coord| coord.to_bits())
                .collect();
            let font = fonts.intern(run.font(), &coords, synthesis.skew(), synthesis.embolden());
            let font_size = run.font_size();
            let color = glyph_run.style().brush;
            let glyphs: Vec<_> = glyph_run.positioned_glyphs().collect();
            if glyphs.is_empty() {
                continue;
            }
            let is_marker = |raw: usize| marker_offsets.binary_search(&raw).is_ok();
            let cursor = cluster_cursors.entry(run.index()).or_insert(0);
            let mut raw_offsets = Vec::with_capacity(glyphs.len());
            let raw_clusters: Vec<(usize, usize)> = run
                .visual_clusters()
                .filter_map(|cluster| {
                    let count = cluster.glyphs().count();
                    (count > 0).then(|| (cluster.text_range().start, count))
                })
                .collect();
            let mut cluster_index = *cursor;
            while raw_offsets.len() < glyphs.len() {
                let Some(&(start, count)) = raw_clusters.get(cluster_index) else {
                    break;
                };
                for _ in 0..count {
                    if raw_offsets.len() < glyphs.len() {
                        raw_offsets.push(start);
                    }
                }
                cluster_index += 1;
            }
            *cursor = cluster_index;
            let fallback = run.text_range().start;
            let map_cluster = |raw: usize| {
                raw_to_clean
                    .get(raw)
                    .copied()
                    .unwrap_or_else(|| raw_to_clean.last().copied().unwrap_or(raw))
            };
            let positioned: Vec<_> = glyphs
                .into_iter()
                .enumerate()
                .filter_map(|(index, glyph)| {
                    let raw = raw_offsets.get(index).copied().unwrap_or(fallback);
                    let cluster = map_cluster(raw);
                    // Fonts have no glyph for a tab and would draw a box.
                    if is_marker(raw) || text.as_bytes().get(cluster) == Some(&b'\t') {
                        return None;
                    }
                    Some(PositionedGlyph {
                        glyph_id: glyph.id,
                        x: glyph.x,
                        y: glyph.y,
                        advance: glyph.advance,
                        cluster,
                    })
                })
                .collect();
            if positioned.is_empty() {
                continue;
            }
            result.push(GlyphRun {
                font,
                font_size,
                color,
                glyphs: positioned.into(),
            });
        }
    }
    result
}

/// Collects underline and strikethrough strokes of the visible lines.
fn collect_decorations(layout: &Layout<Rgba>, visible_lines: usize) -> Vec<TextDecorationLine> {
    let mut result = Vec::new();
    for line_index in 0..visible_lines {
        let Some(line) = layout.get(line_index) else {
            continue;
        };
        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                continue;
            };
            let style = glyph_run.style();
            let metrics = glyph_run.run().font_metrics();
            let x = glyph_run.offset();
            let width = glyph_run.advance().abs();
            if let Some(decoration) = &style.underline {
                push_decoration(
                    &mut result,
                    x,
                    width,
                    glyph_run.baseline(),
                    decoration.offset.unwrap_or(metrics.underline_offset),
                    decoration.size.unwrap_or(metrics.underline_size),
                    decoration.brush,
                );
            }
            if let Some(decoration) = &style.strikethrough {
                push_decoration(
                    &mut result,
                    x,
                    width,
                    glyph_run.baseline(),
                    decoration.offset.unwrap_or(metrics.strikethrough_offset),
                    decoration.size.unwrap_or(metrics.strikethrough_size),
                    decoration.brush,
                );
            }
        }
    }
    result
}

/// Adds one decoration quad if its geometry is finite and visible.
fn push_decoration(
    result: &mut Vec<TextDecorationLine>,
    x: f32,
    width: f32,
    baseline: f32,
    offset: f32,
    size: f32,
    color: Rgba,
) {
    let height = size.max(1.0);
    let y = baseline - offset;
    if width > 0.0 && x.is_finite() && y.is_finite() && height.is_finite() {
        result.push(TextDecorationLine {
            rect: Rect::new(x, y, width, height),
            color,
        });
    }
}

/// Validates layout arguments before shaping.
fn validate_request(
    spans: &[TextSpan],
    padding: &[InlineSpanPadding],
    paragraph: &ParagraphStyle,
    max_width: Option<f32>,
    scale: f32,
) -> Result<(), TextError> {
    if !padding.is_empty() && padding.len() != spans.len() {
        return Err(TextError::Layout(format!(
            "padding length {} does not match span count {}",
            padding.len(),
            spans.len()
        )));
    }
    for (index, padding) in padding.iter().enumerate() {
        if !padding.left.is_finite()
            || padding.left < 0.0
            || !padding.right.is_finite()
            || padding.right < 0.0
        {
            return Err(TextError::Layout(format!(
                "span {index} inline padding must be finite and non-negative, got ({}, {})",
                padding.left, padding.right
            )));
        }
    }
    if !scale.is_finite() || scale <= 0.0 {
        return Err(TextError::Layout(format!(
            "scale must be finite and greater than zero, got {scale}"
        )));
    }
    if let Some(width) = max_width
        && (!width.is_finite() || width < 0.0)
    {
        return Err(TextError::Layout(format!(
            "max width must be finite and non-negative, got {width}"
        )));
    }
    map_line_height(paragraph.line_height)?;
    for (index, span) in spans.iter().enumerate() {
        if !span.style.font_size.is_finite() || span.style.font_size <= 0.0 {
            return Err(TextError::Layout(format!(
                "span {index} font size must be finite and greater than zero, got {}",
                span.style.font_size
            )));
        }
        if !span.style.letter_spacing.is_finite() {
            return Err(TextError::Layout(format!(
                "span {index} letter spacing must be finite, got {}",
                span.style.letter_spacing
            )));
        }
    }
    Ok(())
}

/// Maps the core line-height setting to parley.
fn map_line_height(line_height: LineHeight) -> Result<ParleyLineHeight, TextError> {
    match line_height {
        LineHeight::Normal => Ok(ParleyLineHeight::MetricsRelative(1.0)),
        LineHeight::Multiplier(value) => {
            if !value.is_finite() || value < 0.0 {
                return Err(TextError::Layout(format!(
                    "line-height multiplier must be finite and non-negative, got {value}"
                )));
            }
            Ok(ParleyLineHeight::FontSizeRelative(value))
        }
        LineHeight::Px(value) => {
            if !value.is_finite() || value < 0.0 {
                return Err(TextError::Layout(format!(
                    "line-height in pixels must be finite and non-negative, got {value}"
                )));
            }
            Ok(ParleyLineHeight::Absolute(value))
        }
        LineHeight::Rem(value) => {
            if !value.is_finite() || value < 0.0 {
                return Err(TextError::Layout(format!(
                    "line-height in rem must be finite and non-negative, got {value}"
                )));
            }
            Ok(ParleyLineHeight::Absolute(value * DEFAULT_REM_PX))
        }
    }
}

/// Maps horizontal alignment to parley.
pub(crate) fn map_alignment(align: TextAlign) -> Alignment {
    match align {
        TextAlign::Left => Alignment::Left,
        TextAlign::Center => Alignment::Center,
        TextAlign::Right => Alignment::Right,
        TextAlign::Justify => Alignment::Justify,
    }
}

/// Builds a parley text style for one core text span.
fn parley_style(
    style: &TextStyle,
    paragraph: &ParagraphStyle,
    line_height: ParleyLineHeight,
) -> ParleyTextStyle<'static, 'static, Rgba> {
    let mut out: ParleyTextStyle<'static, 'static, Rgba> = ParleyTextStyle::default();
    out.font_family = match style.font_family.as_deref() {
        Some(name) if !name.trim().is_empty() => FontFamily::Source(Cow::Owned(name.to_owned())),
        _ => FontFamily::from(GenericFamily::SansSerif),
    };
    out.font_size = style.font_size;
    out.font_weight = FontWeight::new(f32::from(style.font_weight));
    out.font_style = match style.font_style {
        FontStyle::Normal => ParleyFontStyle::Normal,
        FontStyle::Italic => ParleyFontStyle::Italic,
    };
    out.font_variations = FontVariations::empty();
    out.font_features = if paragraph.tabular_numbers {
        FontFeatures::from(&TABULAR_FEATURES[..])
    } else {
        FontFeatures::empty()
    };
    out.brush = style.color;
    out.has_underline = style.decoration == TextDecoration::Underline;
    out.underline_brush = out.has_underline.then_some(style.color);
    out.has_strikethrough = style.decoration == TextDecoration::LineThrough;
    out.strikethrough_brush = out.has_strikethrough.then_some(style.color);
    out.line_height = line_height;
    out.letter_spacing = style.letter_spacing;
    match paragraph.white_space {
        WhiteSpace::Normal => {
            out.white_space_collapse = WhiteSpaceCollapse::Collapse;
            out.text_wrap_mode = TextWrapMode::Wrap;
            out.overflow_wrap = OverflowWrap::BreakWord;
        }
        WhiteSpace::NoWrap => {
            out.white_space_collapse = WhiteSpaceCollapse::Collapse;
            out.text_wrap_mode = TextWrapMode::NoWrap;
            out.overflow_wrap = OverflowWrap::Normal;
        }
        WhiteSpace::Pre => {
            out.white_space_collapse = WhiteSpaceCollapse::Preserve;
            out.text_wrap_mode = TextWrapMode::NoWrap;
            out.overflow_wrap = OverflowWrap::Normal;
        }
        WhiteSpace::PreWrap => {
            out.white_space_collapse = WhiteSpaceCollapse::Preserve;
            out.text_wrap_mode = TextWrapMode::Wrap;
            out.overflow_wrap = OverflowWrap::BreakWord;
        }
        WhiteSpace::PreLine => {
            out.white_space_collapse = WhiteSpaceCollapse::PreserveBreaks;
            out.text_wrap_mode = TextWrapMode::Wrap;
            out.overflow_wrap = OverflowWrap::BreakWord;
        }
    }
    out
}

/// Builds the default root style when no spans are provided.
fn default_parley_style(line_height: ParleyLineHeight) -> ParleyTextStyle<'static, 'static, Rgba> {
    ParleyTextStyle {
        font_family: FontFamily::from(GenericFamily::SansSerif),
        brush: Rgba::BLACK,
        line_height,
        white_space_collapse: WhiteSpaceCollapse::Collapse,
        text_wrap_mode: TextWrapMode::Wrap,
        overflow_wrap: OverflowWrap::BreakWord,
        ..ParleyTextStyle::default()
    }
}

/// Encodes font style as a small integer.
fn font_style_code(style: FontStyle) -> u8 {
    match style {
        FontStyle::Normal => 0,
        FontStyle::Italic => 1,
    }
}

/// Encodes decoration as a small integer.
fn decoration_code(decoration: TextDecoration) -> u8 {
    match decoration {
        TextDecoration::None => 0,
        TextDecoration::Underline => 1,
        TextDecoration::LineThrough => 2,
    }
}

/// Encodes alignment as a small integer.
fn align_code(align: TextAlign) -> u8 {
    match align {
        TextAlign::Left => 0,
        TextAlign::Center => 1,
        TextAlign::Right => 2,
        TextAlign::Justify => 3,
    }
}

/// Encodes white-space mode as a small integer.
fn white_space_code(white_space: WhiteSpace) -> u8 {
    match white_space {
        WhiteSpace::Normal => 0,
        WhiteSpace::NoWrap => 1,
        WhiteSpace::Pre => 2,
        WhiteSpace::PreWrap => 3,
        WhiteSpace::PreLine => 4,
    }
}

/// Encodes overflow mode as a small integer.
fn overflow_code(overflow: TextOverflow) -> u8 {
    match overflow {
        TextOverflow::Clip => 0,
        TextOverflow::Ellipsis => 1,
    }
}

/// Converts a parley affinity to the core affinity.
fn affinity_from_parley(affinity: ParleyAffinity) -> Affinity {
    match affinity {
        ParleyAffinity::Upstream => Affinity::Upstream,
        ParleyAffinity::Downstream => Affinity::Downstream,
    }
}

/// Converts a core affinity to the parley affinity.
fn affinity_to_parley(affinity: Affinity) -> ParleyAffinity {
    match affinity {
        Affinity::Upstream => ParleyAffinity::Upstream,
        Affinity::Downstream => ParleyAffinity::Downstream,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_style(size: f32) -> TextStyle {
        TextStyle::new(size, Rgba::WHITE)
    }

    #[test]
    fn maps_decoration_letter_spacing_and_features() {
        let paragraph = ParagraphStyle {
            tabular_numbers: true,
            white_space: WhiteSpace::NoWrap,
            ..ParagraphStyle::default()
        };
        let mut style = test_style(18.0);
        style.decoration = TextDecoration::Underline;
        style.letter_spacing = 1.25;
        let mapped = parley_style(&style, &paragraph, ParleyLineHeight::NORMAL);
        assert!(mapped.has_underline);
        assert!(!mapped.has_strikethrough);
        assert_eq!(mapped.underline_brush, Some(Rgba::WHITE));
        assert_eq!(mapped.letter_spacing, 1.25);
        assert_eq!(mapped.font_size, 18.0);
        assert_eq!(mapped.text_wrap_mode, TextWrapMode::NoWrap);
        assert_ne!(mapped.font_features, FontFeatures::empty());

        style.decoration = TextDecoration::LineThrough;
        let mapped = parley_style(&style, &ParagraphStyle::default(), ParleyLineHeight::NORMAL);
        assert!(!mapped.has_underline);
        assert!(mapped.has_strikethrough);
        assert_eq!(mapped.strikethrough_brush, Some(Rgba::WHITE));
        assert_eq!(mapped.font_features, FontFeatures::empty());

        style.decoration = TextDecoration::None;
        let mapped = parley_style(&style, &ParagraphStyle::default(), ParleyLineHeight::NORMAL);
        assert!(!mapped.has_underline);
        assert!(!mapped.has_strikethrough);
        assert_eq!(mapped.underline_brush, None);
        assert_eq!(mapped.strikethrough_brush, None);
    }

    #[test]
    fn style_map_tracks_collapsed_and_preserved_spans() {
        let spans = [
            TextSpan::new("a  ", test_style(16.0)),
            TextSpan::new("b", test_style(16.0)),
        ];
        let map = build_style_map(&spans, "a b", WhiteSpace::Normal);
        assert_eq!(map[0], 0);
        assert_eq!(map[1], 0);
        assert_eq!(map[2], 1);

        let spans = [
            TextSpan::new("é", test_style(16.0)),
            TextSpan::new("é!", test_style(16.0)),
        ];
        let built = "éé!";
        let map = build_style_map(&spans, built, WhiteSpace::Pre);
        let starts: Vec<_> = built.char_indices().map(|(index, _)| map[index]).collect();
        assert_eq!(starts, vec![0, 1, 1]);
    }

    #[test]
    fn style_map_handles_repeated_characters_in_collapsible_text() {
        let spans = [
            TextSpan::new("a b", test_style(16.0)),
            TextSpan::new(" b", test_style(16.0)),
        ];
        let map = build_style_map(&spans, "a b b", WhiteSpace::Normal);
        assert_eq!(map[0], 0);
        assert_eq!(map[1], 0);
        assert_eq!(map[2], 0);
        assert_eq!(map[3], 1);
        assert_eq!(map[4], 1);
    }

    #[test]
    fn layout_cache_evicts_least_recently_used_entry() {
        let paragraph = ParagraphStyle::default();
        let make_key = |index: usize| {
            Rc::new(LayoutKey::new(
                &[TextSpan::new(format!("text {index}"), test_style(16.0))],
                &[],
                &paragraph,
                Some(100.0),
            ))
        };
        let mut cache = LayoutCache::new(0);
        let layouts: Vec<_> = (0..MAX_CACHE_ENTRIES)
            .map(|_| Rc::new(ShapedLayout::empty()))
            .collect();
        for (index, layout) in layouts.iter().enumerate() {
            cache.insert(make_key(index), Rc::clone(layout));
        }
        assert_eq!(cache.index.len(), MAX_CACHE_ENTRIES);
        let first = cache.get(&make_key(0)).expect("first entry is cached");
        assert!(Rc::ptr_eq(&first, &layouts[0]));
        let newest = Rc::new(ShapedLayout::empty());
        cache.insert(make_key(MAX_CACHE_ENTRIES), Rc::clone(&newest));
        assert_eq!(cache.index.len(), MAX_CACHE_ENTRIES);
        assert!(
            cache.get(&make_key(1)).is_none(),
            "least recently used entry must be evicted"
        );
        let touched = cache
            .get(&make_key(0))
            .expect("recently used entry must survive");
        assert!(Rc::ptr_eq(&touched, &layouts[0]));
        let inserted = cache
            .get(&make_key(MAX_CACHE_ENTRIES))
            .expect("new entry must be cached");
        assert!(Rc::ptr_eq(&inserted, &newest));
        cache.clear();
        assert!(cache.get(&make_key(0)).is_none());
        assert_eq!(cache.index.len(), 0);
    }

    #[test]
    fn layout_cache_evicts_least_recently_used_entries_within_the_byte_budget() {
        let paragraph = ParagraphStyle::default();
        let make_key = |text: &str| {
            Rc::new(LayoutKey::new(
                &[TextSpan::new(text, test_style(16.0))],
                &[],
                &paragraph,
                Some(100.0),
            ))
        };
        let empty = Rc::new(ShapedLayout::empty());
        let unit = entry_bytes(&make_key(&"x".repeat(1000)), &empty);
        let mut cache = LayoutCache::with_budget(0, 3 * unit);

        // Five entries of one unit each exceed the budget of three units, so
        // the two oldest are evicted first.
        for index in 0..5 {
            cache.insert(
                make_key(&format!("{index}{}", "x".repeat(999))),
                Rc::clone(&empty),
            );
        }
        assert_eq!(cache.index.len(), 3);
        assert!(cache.bytes <= 3 * unit);
        assert!(
            cache
                .get(&make_key(&format!("0{}", "x".repeat(999))))
                .is_none()
        );
        assert!(
            cache
                .get(&make_key(&format!("1{}", "x".repeat(999))))
                .is_none()
        );
        assert!(
            cache
                .get(&make_key(&format!("4{}", "x".repeat(999))))
                .is_some()
        );

        // One entry larger than the budget still works: it evicts the others,
        // stays cached and does not evict in a loop.
        let huge_text = "y".repeat(10 * unit);
        cache.insert(make_key(&huge_text), Rc::clone(&empty));
        assert_eq!(cache.index.len(), 1);
        assert!(cache.bytes > 3 * unit);
        assert!(cache.get(&make_key(&huge_text)).is_some());

        // The next insert evicts the oversized entry as the least recently
        // used one and fits within the budget again.
        cache.insert(
            make_key(&format!("5{}", "x".repeat(999))),
            Rc::clone(&empty),
        );
        assert_eq!(cache.index.len(), 1);
        assert!(cache.bytes <= 3 * unit);
        assert!(cache.get(&make_key(&huge_text)).is_none());
        assert!(
            cache
                .get(&make_key(&format!("5{}", "x".repeat(999))))
                .is_some()
        );
    }

    #[test]
    fn layout_cache_byte_budget_evicts_real_layouts() {
        // The production cache uses the default budget.
        assert_eq!(LayoutCache::new(0).budget, MAX_CACHE_BYTES);

        let mut fonts = FontStore::new(false);
        let mut cache = LayoutCache::with_budget(fonts.generation(), 300 * 1024);
        let paragraph = ParagraphStyle::default();
        let cached_layout =
            |fonts: &mut FontStore, cache: &mut LayoutCache, index: usize, words: usize| {
                let spans = [TextSpan::new(
                    format!("cached line {index} {}", "word ".repeat(words)),
                    test_style(16.0),
                )];
                layout(fonts, cache, &spans, &paragraph, Some(400.0), 1.0).unwrap()
            };

        // Each layout of about a kilobyte estimates at roughly 90 KiB, so
        // three of them fit the 300 KiB budget and older ones are evicted.
        let first = cached_layout(&mut fonts, &mut cache, 0, 200);
        for index in 1..10 {
            cached_layout(&mut fonts, &mut cache, index, 200);
        }
        assert!(cache.bytes <= 300 * 1024);
        let first_again = cached_layout(&mut fonts, &mut cache, 0, 200);
        assert!(
            !Rc::ptr_eq(&first, &first_again),
            "the oldest layout must be evicted by the byte budget"
        );
        let newest = cached_layout(&mut fonts, &mut cache, 9, 200);
        assert!(Rc::ptr_eq(
            &newest,
            &cached_layout(&mut fonts, &mut cache, 9, 200)
        ));

        // One entry larger than the budget still works: it evicts the others,
        // stays cached and does not evict in a loop.
        let huge = cached_layout(&mut fonts, &mut cache, 100, 20_000);
        assert_eq!(cache.index.len(), 1);
        assert!(cache.bytes > 300 * 1024);
        assert!(Rc::ptr_eq(
            &huge,
            &cached_layout(&mut fonts, &mut cache, 100, 20_000)
        ));

        // A later small entry evicts the oversized one as the least recently
        // used entry and fits within the budget again.
        let small = cached_layout(&mut fonts, &mut cache, 101, 200);
        assert_eq!(cache.index.len(), 1);
        assert!(cache.bytes <= 300 * 1024);
        assert!(Rc::ptr_eq(
            &small,
            &cached_layout(&mut fonts, &mut cache, 101, 200)
        ));
        assert!(!Rc::ptr_eq(
            &huge,
            &cached_layout(&mut fonts, &mut cache, 100, 20_000)
        ));
    }

    /// Linear cluster-boundary check as it was before the binary search, kept
    /// as the reference for the comparison test.
    fn reference_is_cluster_boundary(ranges: &[Range<usize>], cut: usize) -> bool {
        !ranges
            .iter()
            .any(|range| range.start < cut && cut < range.end)
    }

    /// Ellipsis truncation as it was before the cut search was bounded and
    /// the boundary checks became a binary search: every character boundary
    /// of the whole text is a candidate and each check scans all cluster
    /// ranges linearly.
    fn reference_ellipsize(
        fonts: &mut FontStore,
        spans: &[LayoutSpan],
        full: &BuiltText,
        paragraph: &ParagraphStyle,
        break_width: Option<f32>,
        align_width: Option<f32>,
    ) -> Result<(BuiltText, Vec<LayoutSpan>), TextError> {
        let built_text = full.text.as_str();
        let style_map = build_layout_style_map(spans, built_text, paragraph.white_space);
        let cluster_ranges = collect_cluster_ranges(&full.layout, &full.raw_to_clean);
        let collapse_spaces =
            !matches!(paragraph.white_space, WhiteSpace::Pre | WhiteSpace::PreWrap);
        let mut cuts = Vec::new();
        cuts.push(0);
        for (index, _) in built_text.char_indices().skip(1) {
            cuts.push(index);
        }
        if !built_text.is_empty() {
            cuts.push(built_text.len());
        }
        cuts.retain(|&cut| {
            !splits_crlf(built_text, cut) && reference_is_cluster_boundary(&cluster_ranges, cut)
        });
        let mut trimmed: Vec<usize> = cuts
            .into_iter()
            .map(|cut| trim_cut(built_text, cut, collapse_spaces))
            .filter(|&cut| reference_is_cluster_boundary(&cluster_ranges, cut))
            .collect();
        trimmed.sort_unstable();
        trimmed.dedup();
        if trimmed.is_empty() || *trimmed.first().unwrap_or(&1) != 0 {
            trimmed.insert(0, 0);
        }
        let target_lines = paragraph.max_lines.unwrap_or(usize::MAX);
        let candidate_paragraph = clipped_paragraph(paragraph);
        let best = find_ellipsis_cut(&trimmed, |cut| {
            let candidate_spans = spans_from_prefix(built_text, &style_map, spans, cut);
            let candidate = shape_raw(
                fonts,
                &candidate_spans,
                &candidate_paragraph,
                break_width,
                align_width,
            )?;
            Ok(candidate_fits(&candidate.layout, target_lines, align_width))
        })?;
        let final_spans = spans_from_prefix(built_text, &style_map, spans, best);
        let final_built = shape_raw(
            fonts,
            &final_spans,
            &clipped_paragraph(paragraph),
            break_width,
            align_width,
        )?;
        Ok((final_built, final_spans))
    }

    #[test]
    fn ellipsis_cut_search_matches_the_linear_reference() {
        let mut fonts = FontStore::new(false);
        // Single-line strings keep the whole-text search in both
        // implementations; flags, combining marks, skin tones, Devanagari and
        // bidi text exercise the cluster boundaries.
        let strings = [
            "plain ascii text with spaces and words",
            "flags 🇩🇪🇫🇷🇯🇵🇧🇷🇺🇸 and more text",
            "combining marks: e\u{301}clair, a\u{30a}ngstro\u{308}m, x\u{301}\u{302}",
            "skin tones 👍🏽👍🏿✋🏼 and families 👨‍👩‍👧‍👦👩‍❤‍💋‍👨",
            "devanagari: हिन्दी क्ष त्र ज्ञ स्वादिष्ठ",
            "bidi: abc שלום 123 (def) עברית end",
            " mixed 🇫🇷 e\u{301} 👍🏽 हिन्दी שלום mixed ",
        ];
        for content in strings {
            for white_space in [
                WhiteSpace::Normal,
                WhiteSpace::NoWrap,
                WhiteSpace::Pre,
                WhiteSpace::PreWrap,
                WhiteSpace::PreLine,
            ] {
                for max_lines in [None, Some(1), Some(3)] {
                    for max_width in [None, Some(40.0), Some(120.0), Some(400.0)] {
                        let paragraph = ParagraphStyle {
                            white_space,
                            max_lines,
                            text_overflow: TextOverflow::Ellipsis,
                            ..ParagraphStyle::default()
                        };
                        let spans = [LayoutSpan::from_public(
                            0,
                            &TextSpan::new(content, TextStyle::new(16.0, Rgba::BLACK)),
                            InlineSpanPadding::ZERO,
                        )];
                        let break_width = max_width.map(|width| {
                            if width > 0.0 {
                                width + 1.0 + WIDTH_EPSILON
                            } else {
                                width
                            }
                        });
                        let Ok(full) =
                            shape_raw(&mut fonts, &spans, &paragraph, break_width, max_width)
                        else {
                            continue;
                        };
                        if full.text.is_empty()
                            || full.layout.is_empty()
                            || break_width == Some(0.0)
                        {
                            continue;
                        }
                        // Only compare when truncation would run at all.
                        let overflow_lines = full.layout.len() > max_lines.unwrap_or(usize::MAX);
                        let overflow_width = break_width
                            .is_some_and(|width| full.layout.width() > width + WIDTH_EPSILON);
                        if !overflow_lines && !overflow_width {
                            continue;
                        }
                        let new = ellipsize(
                            &mut fonts,
                            &spans,
                            &full,
                            &paragraph,
                            break_width,
                            max_width,
                        )
                        .expect("new ellipsize");
                        let reference = reference_ellipsize(
                            &mut fonts,
                            &spans,
                            &full,
                            &paragraph,
                            break_width,
                            max_width,
                        )
                        .expect("reference ellipsize");
                        assert_eq!(
                            new.0.text, reference.0.text,
                            "truncated text differs for {content:?} {white_space:?} {max_lines:?} {max_width:?}"
                        );
                        assert_eq!(
                            new.0.layout.len(),
                            reference.0.layout.len(),
                            "line count differs for {content:?} {white_space:?} {max_lines:?} {max_width:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn ellipsis_boundary_checks_examine_few_ranges_per_cut() {
        let mut fonts = FontStore::new(false);
        // One cluster per character: the linear reference examines about
        // 2 * 32_000^2 ranges, the binary search about 32_000 * log2(32_000).
        let content = "a".repeat(32_000);
        let paragraph = ParagraphStyle {
            white_space: WhiteSpace::NoWrap,
            text_overflow: TextOverflow::Ellipsis,
            ..ParagraphStyle::default()
        };
        let spans = [LayoutSpan::from_public(
            0,
            &TextSpan::new(&content, TextStyle::new(16.0, Rgba::BLACK)),
            InlineSpanPadding::ZERO,
        )];
        let full =
            shape_raw(&mut fonts, &spans, &paragraph, Some(101.0), Some(100.0)).expect("shape");
        CLUSTER_RANGE_CHECKS.with(|checks| checks.set(0));
        ellipsize(
            &mut fonts,
            &spans,
            &full,
            &paragraph,
            Some(101.0),
            Some(100.0),
        )
        .expect("ellipsize");
        let checks = CLUSTER_RANGE_CHECKS.with(|checks| checks.get());
        assert!(
            checks <= 32_000 * 64,
            "cluster boundary checks must stay near O(n log n) for {} chars, got {checks}",
            content.len()
        );
    }

    /// Lays out one span of `content` through the cache.
    fn layout_text(
        fonts: &mut FontStore,
        cache: &mut LayoutCache,
        content: &str,
        paragraph: &ParagraphStyle,
        max_width: Option<f32>,
    ) -> Rc<ShapedLayout> {
        let spans = [TextSpan::new(content, test_style(16.0))];
        layout(fonts, cache, &spans, paragraph, max_width, 1.0).expect("layout")
    }

    /// Asserts that two layouts expose identical public output, including the
    /// geometry derived from the underlying parley layout.
    fn assert_layout_eq(reused: &ShapedLayout, fresh: &ShapedLayout, context: &str) {
        assert_eq!(reused.size(), fresh.size(), "size differs for {context}");
        assert_eq!(reused.lines(), fresh.lines(), "lines differ for {context}");
        assert_eq!(reused.text(), fresh.text(), "text differs for {context}");
        assert_eq!(
            reused.span_ranges(),
            fresh.span_ranges(),
            "span ranges differ for {context}"
        );
        assert_eq!(
            reused.glyph_runs(),
            fresh.glyph_runs(),
            "glyph runs differ for {context}"
        );
        assert_eq!(
            reused.decorations(),
            fresh.decorations(),
            "decorations differ for {context}"
        );
        assert_eq!(
            reused.span_rects(),
            fresh.span_rects(),
            "span rects differ for {context}"
        );
        let len = fresh.text().len();
        assert_eq!(
            reused.selection_rects(0..len),
            fresh.selection_rects(0..len),
            "selection rects differ for {context}"
        );
        for x in [0.0, 10.0, 60.0] {
            for y in [0.0, 5.0, 25.0] {
                let point = Point::new(x, y);
                assert_eq!(
                    reused.hit_test(point),
                    fresh.hit_test(point),
                    "hit test at {point:?} differs for {context}"
                );
            }
        }
        for byte in [0, 1, len / 2, len] {
            for affinity in [Affinity::Downstream, Affinity::Upstream] {
                assert_eq!(
                    reused.caret_rect(byte, affinity),
                    fresh.caret_rect(byte, affinity),
                    "caret at {byte} {affinity:?} differs for {context}"
                );
            }
        }
    }

    #[test]
    fn shaping_is_reused_across_widths() {
        let mut fonts = FontStore::new(false);
        let mut cache = LayoutCache::new(fonts.generation());
        let paragraph = ParagraphStyle::default();
        let content = "one two three four five six seven eight nine ten";
        let widths = [Some(80.0), Some(160.0), None];

        SHAPE_CALLS.with(|count| count.set(0));
        for width in widths {
            let mut fresh = LayoutCache::new(fonts.generation());
            layout_text(&mut fonts, &mut fresh, content, &paragraph, width);
        }
        assert_eq!(
            SHAPE_CALLS.with(|count| count.get()),
            3,
            "independent caches shape once per width"
        );

        SHAPE_CALLS.with(|count| count.set(0));
        let narrow = layout_text(&mut fonts, &mut cache, content, &paragraph, Some(80.0));
        let wide = layout_text(&mut fonts, &mut cache, content, &paragraph, Some(160.0));
        let unbounded = layout_text(&mut fonts, &mut cache, content, &paragraph, None);

        // Three broken layouts share a single width-independent shaping.
        assert_eq!(cache.index.len(), 3);
        assert_eq!(cache.shapes.index.len(), 1);
        assert_eq!(SHAPE_CALLS.with(|count| count.get()), 1);
        assert!(!Rc::ptr_eq(&narrow, &wide));
        assert!(!Rc::ptr_eq(&wide, &unbounded));
        assert!(narrow.lines().len() > wide.lines().len());

        // Identical requests still return the identical Rc and do not shape
        // again.
        let narrow_again = layout_text(&mut fonts, &mut cache, content, &paragraph, Some(80.0));
        assert!(Rc::ptr_eq(&narrow, &narrow_again));
        assert_eq!(cache.index.len(), 3);
        assert_eq!(cache.shapes.index.len(), 1);
        assert_eq!(SHAPE_CALLS.with(|count| count.get()), 1);
    }

    #[test]
    fn reused_shaping_matches_fresh_shaping() {
        let mut fonts = FontStore::new(false);
        let contents = [
            "plain ascii text with spaces and words",
            "tabs\tand\tstops here",
            "hard\nbreaks and 🇩🇪 emoji e\u{301}clair wrapping around",
            "bidi: abc שלום 123 (def) עברית end",
        ];
        // (prime width, prime scale, request width, request scale): the prime
        // populates the shaping cache, the request must match a fresh cache
        // that shapes at the request width directly.
        let pairs = [
            (Some(50.0), 1.0, Some(120.0), 1.0),
            (Some(120.0), 1.0, Some(50.0), 1.0),
            (None, 1.0, Some(0.0), 1.0),
            (Some(0.0), 1.0, None, 1.0),
            (Some(100.0), 1.0, Some(100.0), 0.5),
        ];
        for content in contents {
            for white_space in [
                WhiteSpace::Normal,
                WhiteSpace::NoWrap,
                WhiteSpace::Pre,
                WhiteSpace::PreWrap,
                WhiteSpace::PreLine,
            ] {
                for align in [
                    TextAlign::Left,
                    TextAlign::Center,
                    TextAlign::Right,
                    TextAlign::Justify,
                ] {
                    for max_lines in [None, Some(1)] {
                        for text_overflow in [TextOverflow::Clip, TextOverflow::Ellipsis] {
                            let paragraph = ParagraphStyle {
                                align,
                                max_lines,
                                white_space,
                                text_overflow,
                                ..ParagraphStyle::default()
                            };
                            for (prime_width, prime_scale, width, scale) in pairs {
                                let context = format!(
                                    "{content:?} {paragraph:?} {prime_width:?}@{prime_scale} -> {width:?}@{scale}"
                                );
                                let spans = [TextSpan::new(content, test_style(16.0))];
                                let mut primed = LayoutCache::new(fonts.generation());
                                layout(
                                    &mut fonts,
                                    &mut primed,
                                    &spans,
                                    &paragraph,
                                    prime_width,
                                    prime_scale,
                                )
                                .expect("prime layout");
                                let reused = layout(
                                    &mut fonts,
                                    &mut primed,
                                    &spans,
                                    &paragraph,
                                    width,
                                    scale,
                                )
                                .expect("reused layout");
                                let mut fresh = LayoutCache::new(fonts.generation());
                                let fresh = layout(
                                    &mut fonts, &mut fresh, &spans, &paragraph, width, scale,
                                )
                                .expect("fresh layout");
                                // When prime and request agree on the
                                // min-content flag they share one shaping;
                                // otherwise the request shapes separately.
                                let shared = (prime_width == Some(0.0)) == (width == Some(0.0));
                                assert_eq!(
                                    primed.shapes.index.len(),
                                    if shared { 1 } else { 2 },
                                    "shaping reuse count differs for {context}"
                                );
                                assert_layout_eq(&reused, &fresh, &context);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn min_content_shapes_separately_and_matches_fresh_shaping() {
        let mut fonts = FontStore::new(false);
        let mut cache = LayoutCache::new(fonts.generation());
        let paragraph = ParagraphStyle::default();
        let content = "aa bb cc dd";

        let min = layout_text(&mut fonts, &mut cache, content, &paragraph, Some(0.0));
        let wide = layout_text(&mut fonts, &mut cache, content, &paragraph, Some(500.0));

        // Min-content shapes with OverflowWrap::Normal, so it must not share
        // the shaping of a definite-width request.
        assert_eq!(cache.shapes.index.len(), 2);
        assert!(
            min.size().width < wide.size().width,
            "min-content width {} must be below the max-content width {}",
            min.size().width,
            wide.size().width
        );

        let mut fresh = LayoutCache::new(fonts.generation());
        let fresh_min = layout_text(&mut fonts, &mut fresh, content, &paragraph, Some(0.0));
        assert_layout_eq(&min, &fresh_min, "min-content");
        let fresh_wide = layout_text(&mut fonts, &mut fresh, content, &paragraph, Some(500.0));
        assert_layout_eq(&wide, &fresh_wide, "definite width");
    }

    #[test]
    fn alignment_and_line_limits_share_the_cached_shaping() {
        let mut fonts = FontStore::new(false);
        let mut cache = LayoutCache::new(fonts.generation());
        let content = "aligned text that wraps around the box";
        let spans = [TextSpan::new(content, test_style(16.0))];
        let left = ParagraphStyle {
            align: TextAlign::Left,
            ..ParagraphStyle::default()
        };
        let center = ParagraphStyle {
            align: TextAlign::Center,
            max_lines: Some(1),
            text_overflow: TextOverflow::Ellipsis,
            ..ParagraphStyle::default()
        };

        layout(&mut fonts, &mut cache, &spans, &left, Some(100.0), 1.0).expect("left layout");
        let centered =
            layout(&mut fonts, &mut cache, &spans, &center, Some(140.0), 1.0).expect("center");

        // Alignment, line limit and overflow mode only affect breaking and
        // the public view, not the shaping.
        assert_eq!(cache.shapes.index.len(), 1);
        assert_eq!(cache.index.len(), 2);

        let mut fresh = LayoutCache::new(fonts.generation());
        let fresh_centered =
            layout(&mut fonts, &mut fresh, &spans, &center, Some(140.0), 1.0).expect("fresh");
        assert_layout_eq(&centered, &fresh_centered, "centered ellipsis");
    }

    #[test]
    fn color_change_at_a_new_width_shapes_with_the_new_color() {
        let mut fonts = FontStore::new(false);
        let mut cache = LayoutCache::new(fonts.generation());
        let paragraph = ParagraphStyle::default();
        let mut style = test_style(16.0);
        style.color = Rgba::new(1.0, 0.0, 0.0, 1.0);
        let red = [TextSpan::new("colored", style.clone())];
        let first = layout(&mut fonts, &mut cache, &red, &paragraph, Some(100.0), 1.0).unwrap();

        style.color = Rgba::new(0.0, 0.0, 1.0, 1.0);
        let blue = [TextSpan::new("colored", style.clone())];
        // At the same width the broken-layout cache keeps ignoring the color,
        // exactly as before the shaping cache existed.
        let same_width =
            layout(&mut fonts, &mut cache, &blue, &paragraph, Some(100.0), 1.0).unwrap();
        assert!(Rc::ptr_eq(&first, &same_width));
        assert_eq!(cache.shapes.index.len(), 1);

        // At a new width the request shapes fresh, so the new color must
        // appear; the shaping cache keys on the color to guarantee this.
        let blue_wide =
            layout(&mut fonts, &mut cache, &blue, &paragraph, Some(200.0), 1.0).unwrap();
        assert_eq!(cache.shapes.index.len(), 2);
        assert!(
            blue_wide
                .glyph_runs()
                .iter()
                .all(|run| run.color == Rgba::new(0.0, 0.0, 1.0, 1.0)),
            "a new width must shape with the requested color"
        );
        let mut fresh = LayoutCache::new(fonts.generation());
        let fresh_blue =
            layout(&mut fonts, &mut fresh, &blue, &paragraph, Some(200.0), 1.0).unwrap();
        assert_layout_eq(&blue_wide, &fresh_blue, "blue at a new width");
    }

    #[test]
    fn tabs_share_one_shaping_across_widths() {
        let mut fonts = FontStore::new(false);
        let mut cache = LayoutCache::new(fonts.generation());
        let paragraph = ParagraphStyle {
            white_space: WhiteSpace::PreWrap,
            ..ParagraphStyle::default()
        };
        let content = "alpha\tbeta\tgamma delta epsilon";

        for width in [Some(60.0), Some(120.0), None, Some(200.0)] {
            let reused = layout_text(&mut fonts, &mut cache, content, &paragraph, width);
            let mut fresh = LayoutCache::new(fonts.generation());
            let fresh = layout_text(&mut fonts, &mut fresh, content, &paragraph, width);
            assert_layout_eq(&reused, &fresh, &format!("tabs at {width:?}"));
        }
        // Tab stops are computed from hard breaks only, so every width shares
        // one shaping with the tab letter spacing already applied.
        assert_eq!(cache.shapes.index.len(), 1);
        assert_eq!(cache.index.len(), 4);
    }

    #[test]
    fn inline_padding_mappings_match_fresh_shaping_across_widths() {
        let mut fonts = FontStore::new(false);
        let spans = [
            TextSpan::new("pad ", test_style(16.0)),
            TextSpan::new("ded", test_style(16.0)),
            TextSpan::new(" text around", test_style(16.0)),
        ];
        let padding = [
            InlineSpanPadding::ZERO,
            InlineSpanPadding::new(12.0, 8.0),
            InlineSpanPadding::ZERO,
        ];
        for white_space in [WhiteSpace::Normal, WhiteSpace::PreWrap] {
            let paragraph = ParagraphStyle {
                white_space,
                ..ParagraphStyle::default()
            };
            let mut primed = LayoutCache::new(fonts.generation());
            layout_with_inline_padding(
                &mut fonts,
                &mut primed,
                &spans,
                &padding,
                &paragraph,
                Some(60.0),
                1.0,
            )
            .expect("prime layout");
            let reused = layout_with_inline_padding(
                &mut fonts,
                &mut primed,
                &spans,
                &padding,
                &paragraph,
                Some(140.0),
                1.0,
            )
            .expect("reused layout");
            assert_eq!(primed.shapes.index.len(), 1);

            let mut fresh = LayoutCache::new(fonts.generation());
            let fresh = layout_with_inline_padding(
                &mut fonts,
                &mut fresh,
                &spans,
                &padding,
                &paragraph,
                Some(140.0),
                1.0,
            )
            .expect("fresh layout");
            assert_layout_eq(&reused, &fresh, &format!("inline padding {white_space:?}"));
        }
    }

    /// Builds a shaping key and an empty shaping for cache tests.
    fn shape_key(text: &str) -> Rc<ShapeKey> {
        let spans = [LayoutSpan::from_public(
            0,
            &TextSpan::new(text, test_style(16.0)),
            InlineSpanPadding::ZERO,
        )];
        Rc::new(ShapeKey::new(&spans, &ParagraphStyle::default(), false))
    }

    fn empty_shaping() -> Rc<UnbrokenText> {
        Rc::new(UnbrokenText {
            layout: Layout::new(),
            text: String::new(),
            raw_to_clean: Vec::new(),
            padding_clean_positions: Vec::new(),
            marker_offsets: Vec::new(),
        })
    }

    #[test]
    fn shape_cache_evicts_least_recently_used_shapings_within_the_shared_budget() {
        let empty = empty_shaping();
        let unit = shape_entry_bytes(&shape_key(&"x".repeat(1000)), &empty);
        let mut cache = LayoutCache::with_budget(0, 3 * unit);

        // Five entries of one unit each exceed the budget of three units, so
        // the two oldest are evicted first.
        for index in 0..5 {
            cache.insert_shape(
                shape_key(&format!("{index}{}", "x".repeat(999))),
                Rc::clone(&empty),
            );
        }
        assert_eq!(cache.shapes.index.len(), 3);
        assert!(cache.bytes <= 3 * unit);
        assert!(
            cache
                .shapes
                .get(&shape_key(&format!("0{}", "x".repeat(999))))
                .is_none()
        );
        assert!(
            cache
                .shapes
                .get(&shape_key(&format!("1{}", "x".repeat(999))))
                .is_none()
        );
        assert!(
            cache
                .shapes
                .get(&shape_key(&format!("4{}", "x".repeat(999))))
                .is_some()
        );

        // One entry larger than the budget still works: it evicts the others,
        // stays cached and does not evict in a loop.
        let huge_text = "y".repeat(10 * unit);
        cache.insert_shape(shape_key(&huge_text), Rc::clone(&empty));
        assert_eq!(cache.shapes.index.len(), 1);
        assert!(cache.bytes > 3 * unit);
        assert!(cache.shapes.get(&shape_key(&huge_text)).is_some());

        // The next insert evicts the oversized entry as the least recently
        // used one and fits within the budget again.
        cache.insert_shape(
            shape_key(&format!("5{}", "x".repeat(999))),
            Rc::clone(&empty),
        );
        assert_eq!(cache.shapes.index.len(), 1);
        assert!(cache.bytes <= 3 * unit);
        assert!(cache.shapes.get(&shape_key(&huge_text)).is_none());
        assert!(
            cache
                .shapes
                .get(&shape_key(&format!("5{}", "x".repeat(999))))
                .is_some()
        );
    }

    #[test]
    fn shapings_and_layouts_share_one_byte_budget() {
        let paragraph = ParagraphStyle::default();
        let empty_shape = empty_shaping();
        let shape_key = shape_key("shared");
        let shape_bytes = shape_entry_bytes(&shape_key, &empty_shape);
        let make_layout_key = |text: &str| {
            Rc::new(LayoutKey::new(
                &[TextSpan::new(text, test_style(16.0))],
                &[],
                &paragraph,
                Some(100.0),
            ))
        };
        let empty_layout = Rc::new(ShapedLayout::empty());
        let layout_bytes = entry_bytes(&make_layout_key("x"), &empty_layout);
        // Same-length texts estimate the same bytes.
        assert_eq!(
            layout_bytes,
            entry_bytes(&make_layout_key("y"), &empty_layout)
        );

        let mut cache = LayoutCache::with_budget(0, shape_bytes + layout_bytes);
        cache.insert_shape(Rc::clone(&shape_key), Rc::clone(&empty_shape));
        cache.insert(make_layout_key("x"), Rc::clone(&empty_layout));
        assert_eq!(cache.bytes, shape_bytes + layout_bytes);

        // A second broken layout would exceed the shared budget, so the older
        // broken entry is evicted even though the broken cache alone would
        // fit both; the shaping cache keeps its entry.
        cache.insert(make_layout_key("y"), Rc::clone(&empty_layout));
        assert!(
            cache.get(&make_layout_key("x")).is_none(),
            "the shared budget must evict the older broken entry"
        );
        assert!(cache.get(&make_layout_key("y")).is_some());
        assert!(
            cache.shapes.get(&shape_key).is_some(),
            "the shaping survives while the broken cache frees enough budget on its own"
        );
        assert!(cache.bytes <= shape_bytes + layout_bytes);

        // Clearing drops both caches and the shared byte count.
        cache.clear();
        assert_eq!(cache.bytes, 0);
        assert!(cache.shapes.index.is_empty());
        assert!(cache.index.is_empty());
    }

    #[test]
    fn shared_budget_is_enforced_when_one_cache_is_empty() {
        let paragraph = ParagraphStyle::default();
        let empty_shape = empty_shaping();
        let empty_layout = Rc::new(ShapedLayout::empty());
        let make_layout_key = |text: &str| {
            Rc::new(LayoutKey::new(
                &[TextSpan::new(text, test_style(16.0))],
                &[],
                &paragraph,
                Some(100.0),
            ))
        };
        let layout_key = make_layout_key("x");
        let shape_bytes = shape_entry_bytes(&shape_key("x"), &empty_shape);
        let layout_bytes = entry_bytes(&layout_key, &empty_layout);

        // Shapings hold the whole budget while the broken-layout cache is
        // empty: a broken-layout insert must evict the shaping instead of
        // growing the shared byte count above the budget unchecked.
        let mut cache = LayoutCache::with_budget(0, shape_bytes);
        cache.insert_shape(shape_key("x"), Rc::clone(&empty_shape));
        assert_eq!(cache.bytes, shape_bytes);
        assert!(cache.index.is_empty());
        cache.insert(Rc::clone(&layout_key), Rc::clone(&empty_layout));
        assert!(
            cache.shapes.index.is_empty(),
            "a broken-layout insert must evict shapings holding the shared budget"
        );
        assert!(cache.get(&layout_key).is_some());
        assert_eq!(cache.bytes, layout_bytes);

        // Broken layouts hold the whole budget while the shaping cache is
        // empty: a shaping insert must evict the broken layout.
        let mut cache = LayoutCache::with_budget(0, layout_bytes);
        cache.insert(Rc::clone(&layout_key), Rc::clone(&empty_layout));
        assert_eq!(cache.bytes, layout_bytes);
        assert!(cache.shapes.index.is_empty());
        cache.insert_shape(shape_key("x"), Rc::clone(&empty_shape));
        assert!(
            cache.index.is_empty(),
            "a shaping insert must evict broken layouts holding the shared budget"
        );
        assert!(cache.shapes.get(&shape_key("x")).is_some());
        assert_eq!(cache.bytes, shape_bytes);

        // An entry larger than the budget is still accepted once both caches
        // are empty, and a later oversized insert evicts it across caches.
        let mut cache = LayoutCache::with_budget(0, 1);
        cache.insert_shape(shape_key("x"), Rc::clone(&empty_shape));
        assert!(
            cache.bytes > 1,
            "oversized shaping is accepted into empty caches"
        );
        cache.insert(Rc::clone(&layout_key), Rc::clone(&empty_layout));
        assert!(
            cache.shapes.index.is_empty(),
            "the oversized broken layout evicts the oversized shaping"
        );
        assert!(cache.get(&layout_key).is_some());
        assert!(
            cache.bytes > 1,
            "oversized layout is accepted once both caches are empty"
        );
    }

    #[test]
    fn font_registration_clears_cached_shapings() {
        let mut fonts = FontStore::new(false);
        let mut cache = LayoutCache::new(fonts.generation());
        let paragraph = ParagraphStyle::default();
        let content = "cached text";
        let first = layout_text(&mut fonts, &mut cache, content, &paragraph, Some(100.0));
        assert_eq!(cache.shapes.index.len(), 1);

        // Registering a font bumps the generation; the next request must
        // neither reuse the broken layout nor the unbroken shaping.
        fonts
            .register_font(
                "RuiTestGenerationCopy",
                include_bytes!("../assets/InterVariable.ttf").to_vec(),
            )
            .expect("register font");
        let after = layout_text(&mut fonts, &mut cache, content, &paragraph, Some(100.0));
        assert!(!Rc::ptr_eq(&first, &after));
        assert_eq!(cache.index.len(), 1);
        assert_eq!(cache.shapes.index.len(), 1);

        // The re-shaped layout matches a cache that was empty after the
        // registration.
        let mut fresh = LayoutCache::new(fonts.generation());
        let fresh_after = layout_text(&mut fonts, &mut fresh, content, &paragraph, Some(100.0));
        assert_layout_eq(&after, &fresh_after, "after font registration");
    }
}
