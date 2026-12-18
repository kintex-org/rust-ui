//! Shaping and paragraph layout.
//!
//! Spans are shaped with parley and broken into visual lines, then exposed
//! through [`rui_core::traits::TextLayout`]. Layouts are cached in an LRU
//! keyed by content, paragraph settings, and width; the scale factor does not
//! change the logical layout and is not part of the key.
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
    Affinity as ParleyAffinity, Alignment, AlignmentOptions, PositionedLayoutItem,
};
use parley::setting::Tag;
use parley::style::{
    FontFamily, FontFeature, FontFeatures, FontStyle as ParleyFontStyle, FontVariations,
    FontWeight, GenericFamily, LineHeight as ParleyLineHeight, OverflowWrap, TextWrapMode,
    WhiteSpaceCollapse,
};
use parley::{Layout, TextStyle as ParleyTextStyle};
use rui_core::geom::{Point, Rect, Size};
use rui_core::scene::{GlyphRun, PositionedGlyph};
use rui_core::traits::{
    Affinity, LineMetrics, ParagraphStyle, TextDecorationLine, TextError, TextHit, TextLayout,
    TextSpan, TextStyle,
};
use rui_style::{FontStyle, LineHeight, Rgba, TextAlign, TextDecoration, TextOverflow, WhiteSpace};

use crate::fonts::FontStore;

/// Maximum number of cached layouts kept before evicting the least recent entry.
const MAX_CACHE_ENTRIES: usize = 4096;

/// Default root font size in logical pixels for unresolved `rem` line heights.
const DEFAULT_REM_PX: f32 = 16.0;

/// Tolerance for comparing layout width with the requested maximum width.
const WIDTH_EPSILON: f32 = 0.01;

/// Tabular-number feature for numeric columns.
const TABULAR_FEATURES: [FontFeature; 1] = [FontFeature::new(Tag::new(b"tnum"), 1)];

/// One node of the intrusive LRU list in a [`LayoutCache`].
struct CacheNode {
    /// Key shared with the lookup map and used to remove the entry.
    key: Rc<LayoutKey>,
    /// Cached shaped layout.
    layout: Rc<ShapedLayout>,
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
}

impl LayoutCache {
    /// Creates an empty cache for the given font generation.
    pub(crate) fn new(generation: u64) -> Self {
        Self {
            generation,
            index: HashMap::new(),
            nodes: Vec::new(),
            free: Vec::new(),
            head: None,
            tail: None,
        }
    }

    /// Drops all cached layouts.
    pub(crate) fn clear(&mut self) {
        self.index.clear();
        self.nodes.clear();
        self.free.clear();
        self.head = None;
        self.tail = None;
    }

    /// Returns a cached layout and marks it as most recently used.
    fn get(&mut self, key: &LayoutKey) -> Option<Rc<ShapedLayout>> {
        let index = *self.index.get(key)?;
        self.touch(index);
        self.nodes[index]
            .as_ref()
            .map(|node| Rc::clone(&node.layout))
    }

    /// Inserts a layout, evicting the least recently used entry when full.
    fn insert(&mut self, key: Rc<LayoutKey>, layout: Rc<ShapedLayout>) {
        if self.index.len() >= MAX_CACHE_ENTRIES {
            self.evict();
        }
        let node = CacheNode {
            key: Rc::clone(&key),
            layout,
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

    /// Evicts the least recently used node.
    fn evict(&mut self) {
        let Some(tail) = self.tail else {
            return;
        };
        self.unlink(tail);
        if let Some(node) = self.nodes[tail].take() {
            self.index.remove(&*node.key);
        }
        self.free.push(tail);
    }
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
    color: [u32; 4],
    decoration: u8,
    letter_spacing: u32,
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
    fn new(spans: &[TextSpan], paragraph: &ParagraphStyle, max_width: Option<f32>) -> Self {
        let spans = spans
            .iter()
            .map(|span| SpanKey {
                text: span.text.clone(),
                font_family: span.style.font_family.clone(),
                font_size: span.style.font_size.to_bits(),
                font_weight: span.style.font_weight,
                font_style: font_style_code(span.style.font_style),
                color: color_bits(span.style.color),
                decoration: decoration_code(span.style.decoration),
                letter_spacing: span.style.letter_spacing.to_bits(),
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

/// Shaped layout exposed through [`TextLayout`].
pub(crate) struct ShapedLayout {
    layout: Layout<Rgba>,
    size: Size,
    lines: Vec<LineMetrics>,
    glyph_runs: Vec<GlyphRun>,
    decorations: Vec<TextDecorationLine>,
    visible_lines: usize,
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
        }
    }

    /// Builds the public layout view from shaped output.
    fn new(built: BuiltText, visible_lines: usize, fonts: &mut FontStore) -> Self {
        let BuiltText { layout, .. } = built;
        let visible = visible_lines.min(layout.len());
        if visible == 0 {
            return Self::empty();
        }
        let mut lines = Vec::with_capacity(visible);
        let mut height = 0.0_f64;
        let mut max_width = 0.0_f32;
        for index in 0..visible {
            let Some(line) = layout.get(index) else {
                break;
            };
            let metrics = line.metrics();
            lines.push(LineMetrics {
                range: line.text_range(),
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
        let glyph_runs = collect_glyph_runs(&layout, fonts, visible);
        let decorations = collect_decorations(&layout, visible);
        Self {
            layout,
            size: Size::new(width, height as f32),
            lines,
            glyph_runs,
            decorations,
            visible_lines: visible,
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
            byte_index: cursor.index(),
            affinity: affinity_from_parley(cursor.affinity()),
            line,
        })
    }

    fn caret_rect(&self, byte_index: usize, affinity: Affinity) -> Option<Rect> {
        if self.visible_lines == 0 || byte_index > self.layout.text_len() {
            return None;
        }
        let cursor = parley::editing::Cursor::from_byte_index(
            &self.layout,
            byte_index,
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
        let len = self.layout.text_len();
        let start = range.start.min(len);
        let end = range.end.min(len);
        if start >= end || self.visible_lines == 0 {
            return Vec::new();
        }
        let anchor = parley::editing::Cursor::from_byte_index(
            &self.layout,
            start,
            ParleyAffinity::Downstream,
        );
        let focus =
            parley::editing::Cursor::from_byte_index(&self.layout, end, ParleyAffinity::Upstream);
        let selection = parley::editing::Selection::new(anchor, focus);
        let mut rects = Vec::new();
        for (bbox, line_index) in selection.geometry(&self.layout) {
            if line_index >= self.visible_lines {
                continue;
            }
            if !bbox.x0.is_finite()
                || !bbox.y0.is_finite()
                || !bbox.x1.is_finite()
                || !bbox.y1.is_finite()
            {
                continue;
            }
            if bbox.y0 >= f64::from(self.size.height) - 0.001 {
                continue;
            }
            let rect = Rect::new(
                bbox.x0 as f32,
                bbox.y0 as f32,
                (bbox.x1 - bbox.x0) as f32,
                (bbox.y1 - bbox.y0) as f32,
            );
            if rect.size.width > 0.0 && rect.size.height > 0.0 {
                rects.push(rect);
            }
        }
        rects
    }

    fn lines(&self) -> &[LineMetrics] {
        &self.lines
    }

    fn decorations(&self) -> Vec<TextDecorationLine> {
        self.decorations.clone()
    }
}

/// Shaped text together with the whitespace-processed built text.
struct BuiltText {
    layout: Layout<Rgba>,
    text: String,
}

/// Shapes spans into a parley layout without applying ellipsis or clipping.
fn shape_raw(
    fonts: &mut FontStore,
    spans: &[TextSpan],
    paragraph: &ParagraphStyle,
    break_width: Option<f32>,
    align_width: Option<f32>,
) -> Result<BuiltText, TextError> {
    let line_height = map_line_height(paragraph.line_height)?;
    let min_content = break_width == Some(0.0);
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
    for span in spans {
        if span.text.is_empty() {
            continue;
        }
        let mut style = parley_style(&span.style, paragraph, line_height);
        if min_content {
            style.overflow_wrap = OverflowWrap::Normal;
        }
        builder.push_style_span(style);
        builder.push_text(&span.text);
        builder.pop_style_span();
    }
    let (mut layout, text) = builder.build();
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
    Ok(BuiltText { layout, text })
}

/// Builds the public layout view from an editor's shaped parley layout.
///
/// Unlike span layouts, editor layouts keep every line visible and index the
/// raw editor buffer, so all lines are exposed and no ellipsis applies.
pub(crate) fn shaped_from_layout(layout: Layout<Rgba>, fonts: &mut FontStore) -> ShapedLayout {
    let visible = layout.len();
    ShapedLayout::new(
        BuiltText {
            layout,
            text: String::new(),
        },
        visible,
        fonts,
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
    validate_request(spans, paragraph, max_width, scale)?;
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
    let key = LayoutKey::new(spans, paragraph, break_width);
    if let Some(existing) = cache.get(&key) {
        return Ok(existing);
    }
    let result = Rc::new(compute_layout(
        fonts,
        spans,
        paragraph,
        break_width,
        max_width,
    )?);
    cache.insert(Rc::new(key), Rc::clone(&result));
    Ok(result)
}

/// Computes one layout including whitespace collapse, clipping, and ellipsis.
fn compute_layout(
    fonts: &mut FontStore,
    spans: &[TextSpan],
    paragraph: &ParagraphStyle,
    break_width: Option<f32>,
    align_width: Option<f32>,
) -> Result<ShapedLayout, TextError> {
    if spans.iter().all(|span| span.text.is_empty()) || paragraph.max_lines == Some(0) {
        return Ok(ShapedLayout::empty());
    }
    let full = shape_raw(fonts, spans, paragraph, break_width, align_width)?;
    if full.text.is_empty() || full.layout.is_empty() {
        return Ok(ShapedLayout::empty());
    }
    let clip_limit = paragraph.max_lines.unwrap_or(usize::MAX);
    if paragraph.text_overflow == TextOverflow::Ellipsis && break_width != Some(0.0) {
        let overflow_lines = full.layout.len() > clip_limit;
        // The overflow decision keeps the tolerance: a text that fits only
        // through it is not ellipsised.
        let overflow_width =
            break_width.is_some_and(|width| full.layout.width() > width + WIDTH_EPSILON);
        if overflow_lines || overflow_width {
            let final_built = ellipsize(fonts, spans, &full, paragraph, break_width, align_width)?;
            let visible = clip_limit.min(final_built.layout.len());
            return Ok(ShapedLayout::new(final_built, visible, fonts));
        }
    }
    let visible = clip_limit.min(full.layout.len());
    Ok(ShapedLayout::new(full, visible, fonts))
}

/// Truncates a layout with an ellipsis to fit the line and width limits.
fn ellipsize(
    fonts: &mut FontStore,
    spans: &[TextSpan],
    full: &BuiltText,
    paragraph: &ParagraphStyle,
    break_width: Option<f32>,
    align_width: Option<f32>,
) -> Result<BuiltText, TextError> {
    let built_text = full.text.as_str();
    let style_map = build_style_map(spans, built_text, paragraph.white_space);
    let cluster_ranges = collect_cluster_ranges(&full.layout);
    let collapse_spaces = !matches!(paragraph.white_space, WhiteSpace::Pre | WhiteSpace::PreWrap);
    let mut cuts = Vec::new();
    cuts.push(0);
    for (index, _) in built_text.char_indices().skip(1) {
        cuts.push(index);
    }
    if !built_text.is_empty() {
        cuts.push(built_text.len());
    }
    cuts.retain(|&cut| !splits_crlf(built_text, cut) && is_cluster_boundary(&cluster_ranges, cut));
    let mut trimmed: Vec<usize> = cuts
        .into_iter()
        .map(|cut| trim_cut(built_text, cut, collapse_spaces))
        .filter(|&cut| is_cluster_boundary(&cluster_ranges, cut))
        .collect();
    trimmed.sort_unstable();
    trimmed.dedup();
    if trimmed.is_empty() || *trimmed.first().unwrap_or(&1) != 0 {
        trimmed.insert(0, 0);
    }
    let candidate_paragraph = clipped_paragraph(paragraph);
    let target_lines = paragraph.max_lines.unwrap_or(usize::MAX);
    let mut low = 0usize;
    let mut high = trimmed.len();
    let mut best = 0usize;
    while low < high {
        let mid = low + (high - low) / 2;
        let cut = trimmed[mid];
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
        if candidate_fits(&candidate.layout, target_lines, align_width) {
            best = cut;
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    let final_spans = spans_from_prefix(built_text, &style_map, spans, best);
    shape_raw(
        fonts,
        &final_spans,
        &candidate_paragraph,
        break_width,
        align_width,
    )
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
    spans: &[TextSpan],
    cut: usize,
) -> Vec<TextSpan> {
    let mut result = Vec::new();
    let mut current_span: Option<usize> = None;
    let mut current_text = String::new();
    for (index, ch) in built_text[..cut].char_indices() {
        let span_index = style_map
            .get(index)
            .copied()
            .unwrap_or(0)
            .min(spans.len().saturating_sub(1));
        if current_span != Some(span_index)
            && let Some(previous) = current_span.replace(span_index)
        {
            result.push(TextSpan::new(
                std::mem::take(&mut current_text),
                style_with_fallback(spans, previous),
            ));
        }
        current_text.push(ch);
    }
    if let Some(previous) = current_span {
        result.push(TextSpan::new(
            current_text,
            style_with_fallback(spans, previous),
        ));
    }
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
    let ellipsis_style = ellipsis_index
        .and_then(|index| spans.get(index))
        .map(|span| span.style.clone())
        .or_else(|| {
            spans
                .iter()
                .find(|span| !span.text.is_empty())
                .map(|span| span.style.clone())
        })
        .unwrap_or_else(default_text_style);
    result.push(TextSpan::new("…", ellipsis_style));
    result
}

/// Returns the style of a span by index or a default style.
fn style_with_fallback(spans: &[TextSpan], index: usize) -> TextStyle {
    spans
        .get(index)
        .map(|span| span.style.clone())
        .unwrap_or_else(default_text_style)
}

/// Default span style used when no span style is available.
fn default_text_style() -> TextStyle {
    TextStyle::new(16.0, Rgba::BLACK)
}

/// Maps bytes of the built text to source span indexes.
fn build_style_map(spans: &[TextSpan], built_text: &str, white_space: WhiteSpace) -> Vec<usize> {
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

/// Returns whether a character is collapsible whitespace in the given mode.
fn is_collapsible_space(ch: char, collapse_breaks: bool) -> bool {
    matches!(ch, ' ' | '\t')
        || (collapse_breaks && matches!(ch, '\n' | '\r' | '\u{000B}' | '\u{000C}'))
}

/// Collects cluster byte ranges of a layout for grapheme-safe truncation.
fn collect_cluster_ranges(layout: &Layout<Rgba>) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    for line in layout.lines() {
        for run in line.runs() {
            for cluster in run.visual_clusters() {
                let range = cluster.text_range();
                if range.start < range.end {
                    ranges.push(range);
                }
            }
        }
    }
    ranges
}

/// Returns whether a byte offset lies on a cluster boundary.
fn is_cluster_boundary(ranges: &[Range<usize>], cut: usize) -> bool {
    !ranges
        .iter()
        .any(|range| range.start < cut && cut < range.end)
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
            let clusters: Vec<(usize, usize)> = run
                .visual_clusters()
                .filter_map(|cluster| {
                    let count = cluster.glyphs().count();
                    (count > 0).then(|| (cluster.text_range().start, count))
                })
                .collect();
            let cursor = cluster_cursors.entry(run.index()).or_insert(0);
            let mut offsets = Vec::with_capacity(glyphs.len());
            let mut cluster_index = *cursor;
            while offsets.len() < glyphs.len() {
                let Some(&(start, count)) = clusters.get(cluster_index) else {
                    break;
                };
                for _ in 0..count {
                    if offsets.len() < glyphs.len() {
                        offsets.push(start);
                    }
                }
                cluster_index += 1;
            }
            *cursor = cluster_index;
            let fallback = run.text_range().start;
            let positioned = glyphs
                .into_iter()
                .enumerate()
                .map(|(index, glyph)| PositionedGlyph {
                    glyph_id: glyph.id,
                    x: glyph.x,
                    y: glyph.y,
                    advance: glyph.advance,
                    cluster: offsets.get(index).copied().unwrap_or(fallback),
                })
                .collect();
            result.push(GlyphRun {
                font,
                font_size,
                color,
                glyphs: positioned,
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
    paragraph: &ParagraphStyle,
    max_width: Option<f32>,
    scale: f32,
) -> Result<(), TextError> {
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

/// Encodes color channels into hashable bits.
fn color_bits(color: Rgba) -> [u32; 4] {
    [
        color.r.to_bits(),
        color.g.to_bits(),
        color.b.to_bits(),
        color.a.to_bits(),
    ]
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
}
