//! Editable text buffer behind [`TextEditor`], built on parley's editing tools.
//!
//! [`ParleyEditor`] wraps parley's `PlainEditor`, which provides grapheme-cluster
//! cursor movement, visual (bidi-aware) word and line navigation, pointer
//! selection, and IME composition with an underlined preedit. On top of that
//! this module adds snapshot-based undo/redo with typing groups and an
//! obscured (password) mode that shapes one replacement character per
//! character while [`TextEditor::text`] keeps returning the real text.
//!
//! # Index domains
//!
//! Selection and layout offsets index the editor buffer, which holds the
//! committed text plus any active IME preedit (parley's raw text domain).
//! [`TextEditor::text`] returns only the committed text. In obscured mode the
//! buffer holds one replacement character per committed character, so
//! selection and layout offsets index the obscured buffer; `text`,
//! `set_text`, and inserted strings keep working with the real text.

use std::borrow::Cow;
use std::cell::RefCell;
use std::num::NonZeroUsize;
use std::ops::Range;
use std::rc::Rc;

use parley::editing::PlainEditor;
use parley::style::{
    FontFamily, FontStyle as ParleyFontStyle, FontWeight, GenericFamily,
    LineHeight as ParleyLineHeight, OverflowWrap, StyleProperty, TextWrapMode, WhiteSpaceCollapse,
};
use rui_core::geom::{Point, Size};
use rui_core::hash::FastMap;
use rui_core::traits::{
    CursorMovement, DeleteGranularity, Preedit, SelectionMode, TextEditor, TextLayout,
    TextSelection, TextStyle,
};
use rui_style::{FontStyle, LineHeight, Rgba, TextAlign, TextDecoration};
use unicode_segmentation::UnicodeSegmentation;

use crate::fonts::FontStore;
use crate::layout::{map_alignment, shaped_from_layout};

/// Character shown per character in obscured (password) mode.
const OBSCURE_CHAR: char = '\u{2022}';

/// Maximum number of undo groups kept before the oldest is dropped.
const MAX_UNDO_GROUPS: usize = 1000;

/// Maximum bytes of old and new text kept in the undo history before the
/// oldest groups are dropped, bounding the memory the history can hold.
const MAX_UNDO_BYTES: usize = 1 << 20;

/// The kind of edit an undo group collects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GroupKind {
    Insert,
    Delete,
}

/// One undoable edit as a diff in real-text coordinates plus the
/// buffer-domain selections around it. Groups store only the replaced range
/// and its old and new text instead of full text copies.
#[derive(Clone, Debug)]
struct EditGroup {
    kind: GroupKind,
    /// Real-text byte range the edit replaced, in the before text.
    range: Range<usize>,
    /// Real text the range held before the edit.
    old: String,
    /// Real text the range holds after the edit.
    new: String,
    /// Buffer-domain selection before the edit.
    sel_before: TextSelection,
    /// Buffer-domain selection after the edit.
    sel_after: TextSelection,
}

impl EditGroup {
    /// Bytes of text this group retains in the history.
    fn bytes(&self) -> usize {
        self.old.len() + self.new.len()
    }
}

/// State captured when a composition starts over a selection: the real-text
/// range it replaces, the replaced text, and the buffer-domain selection.
/// Recorded as an undo group when the composition ends, so the replaced text
/// stays undoable and a commit insert merges into the same group.
struct ComposeStart {
    range: Range<usize>,
    old: String,
    sel_before: TextSelection,
}

/// State captured before a delete operation to mirror it into the real text.
struct DeleteContext {
    selection: TextSelection,
    buffer_len: usize,
    buffer: String,
    compose: Option<Range<usize>>,
}

/// Mutable editor state behind the `RefCell`.
struct EditorInner {
    editor: PlainEditor<Rgba>,
    /// Separate editor shaped only for intrinsic measurement, so measuring at
    /// another width never reshapes the live editor.
    measurement: PlainEditor<Rgba>,
    /// Measured sizes by requested width, valid until the shaped content
    /// changes (see `invalidate_shape`).
    measured: FastMap<Option<u32>, Size>,
    /// Wrap width requested by the caller.
    width: Option<f32>,
    /// Width currently set on the parley editor, see `apply_width`.
    applied_width: Option<f32>,
    align: TextAlign,
    wrap: bool,
    undo: Vec<EditGroup>,
    redo: Vec<EditGroup>,
    /// Index of the undo group open for merging with the next edit.
    open: Option<usize>,
    /// Bytes of old and new text retained in the undo stack.
    undo_bytes: usize,
    /// Converted layout cache. Cleared wherever the shaped content or the
    /// applied width changes; selection changes keep it, because caret and
    /// selection geometry is computed from the layout on demand.
    cached: Option<Rc<dyn TextLayout>>,
    /// State from before a composition that replaced a selection; recorded as
    /// an undo group when the composition ends, so the replaced text stays
    /// undoable and a commit insert merges into the same group.
    compose_start: Option<ComposeStart>,
}

impl EditorInner {
    /// Passes the requested width to parley unless it cannot affect the result.
    ///
    /// Parley shapes the whole text again on every width change. The pipeline
    /// measures a field unconstrained and paints it at its final width, which
    /// made each keystroke in a single-line field shape the text repeatedly.
    /// Left-aligned text that never wraps looks the same at any width.
    fn apply_width(&mut self) {
        let width = effective_width(self.wrap, self.align, self.width);
        if self.applied_width != width {
            self.applied_width = width;
            self.editor.set_width(width);
            self.invalidate_layout();
        }
    }

    /// Drops the converted layout cache; the next `layout` call rebuilds it
    /// from the current parley layout.
    fn invalidate_layout(&mut self) {
        self.cached = None;
    }

    /// Drops the converted layout cache and the intrinsic measurements;
    /// called wherever the shaped content, style, alignment, or wrap mode
    /// changes.
    fn invalidate_shape(&mut self) {
        self.cached = None;
        self.measured.clear();
    }
}

/// Returns the width parley shapes at for a requested width: left-aligned
/// text that never wraps looks the same at any width, so the width is
/// dropped there.
fn effective_width(wrap: bool, align: TextAlign, width: Option<f32>) -> Option<f32> {
    if !wrap && align == TextAlign::Left {
        None
    } else {
        width
    }
}

/// Size a converted layout reports for a shaped parley layout: the layout
/// width and the sum of the line heights.
fn shaped_size(layout: &parley::Layout<Rgba>) -> Size {
    let height = layout
        .lines()
        .map(|line| f64::from(line.metrics().line_height))
        .sum::<f64>() as f32;
    Size::new(layout.width(), height)
}

#[cfg(test)]
thread_local! {
    /// Number of times the live editor's parley layout was refreshed from
    /// the measure and paint paths, counted for the shaping regression
    /// tests. Edits that shape inside parley's driver are not counted here.
    static LIVE_SHAPES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Number of times the separate measurement editor was shaped.
    static MEASUREMENT_SHAPES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A [`TextEditor`] backed by parley's `PlainEditor`.
///
/// The editor shares its font store with the creating
/// [`ParleyTextSystem`](crate::ParleyTextSystem) through an `Rc<RefCell<…>>`,
/// so it shapes with the same fonts as the frame pipeline. Create instances
/// through [`TextSystem::create_editor`](rui_core::traits::TextSystem::create_editor)
/// or an [`EditorFactory`](rui_core::traits::EditorFactory).
///
/// # Example
///
/// ```rust
/// use rui_core::traits::{CursorMovement, TextEditor, TextSystem};
/// use rui_text::ParleyTextSystem;
///
/// let mut text = ParleyTextSystem::without_system_fonts();
/// let mut editor = text.create_editor();
/// editor.insert_text("hello world");
/// editor.move_cursor(CursorMovement::WordLeft, false);
/// editor.insert_text("beautiful ");
/// assert_eq!(editor.text(), "hello beautiful world");
/// editor.undo();
/// assert_eq!(editor.text(), "hello world");
/// ```
pub struct ParleyEditor {
    fonts: Rc<RefCell<FontStore>>,
    inner: RefCell<EditorInner>,
    /// Committed real text, mirrored for `text()` (which returns `&str`).
    committed: String,
    /// Active preedit mirror for `preedit()`.
    preedit: Option<Preedit>,
    /// Base style mirror for `style()`.
    style: TextStyle,
    obscured: bool,
    /// Scroll offset that keeps the caret visible, in layout-local pixels.
    scroll: Point,
    /// Maximum text length in characters; inserts are truncated at grapheme
    /// cluster boundaries.
    max_length: Option<usize>,
}

impl ParleyEditor {
    /// Creates an empty editor sharing the given font store.
    pub(crate) fn new(fonts: Rc<RefCell<FontStore>>) -> Self {
        let mut editor = PlainEditor::new(16.0);
        // Shape like the plain-text path (layout.rs tree_builder with scale
        // 1.0 and quantize false), so editor text, placeholders, and carets
        // agree on glyph positions and baselines at every frame scale.
        editor.set_quantize(false);
        // Parley's PlainEditor defaults to start alignment; the style system's
        // default is physical left alignment, so seed the same mapping.
        editor.set_alignment(map_alignment(TextAlign::Left));
        let styles = editor.edit_styles();
        styles.insert(StyleProperty::FontFamily(FontFamily::from(
            GenericFamily::SansSerif,
        )));
        styles.insert(StyleProperty::Brush(Rgba::BLACK));
        styles.insert(StyleProperty::WhiteSpaceCollapse(
            WhiteSpaceCollapse::Preserve,
        ));
        styles.insert(StyleProperty::TextWrapMode(TextWrapMode::Wrap));
        styles.insert(StyleProperty::OverflowWrap(OverflowWrap::BreakWord));
        // The measurement editor mirrors the live buffer and styles on every
        // use; it only needs the same shaping defaults (scale 1.0, no
        // quantization).
        let mut measurement = PlainEditor::new(16.0);
        measurement.set_quantize(false);
        Self {
            fonts,
            inner: RefCell::new(EditorInner {
                editor,
                measurement,
                measured: FastMap::default(),
                width: None,
                applied_width: None,
                align: TextAlign::Left,
                wrap: true,
                undo: Vec::new(),
                redo: Vec::new(),
                open: None,
                undo_bytes: 0,
                cached: None,
                compose_start: None,
            }),
            committed: String::new(),
            preedit: None,
            style: TextStyle::new(16.0, Rgba::BLACK),
            obscured: false,
            scroll: Point::ZERO,
            max_length: None,
        }
    }

    /// Records an edit diff, merging with the open group when the edit
    /// continues it. No group is recorded while an IME preedit is active.
    ///
    /// `range`, `old`, and `new` are in real-text coordinates; `sel_before`
    /// and `sel_after` are buffer-domain selections around the edit.
    fn record_diff(
        &mut self,
        kind: GroupKind,
        range: Range<usize>,
        old: String,
        new: String,
        sel_before: TextSelection,
        sel_after: TextSelection,
    ) {
        if self.preedit.is_some() {
            self.inner.borrow_mut().open = None;
            return;
        }
        if old == new && sel_before == sel_after {
            return;
        }
        let mut inner = self.inner.borrow_mut();
        inner.redo.clear();
        let merge = match inner.open {
            Some(index) => inner.undo.get(index).is_some_and(|last| {
                last.kind == kind && last.sel_after == sel_before && joins(last, &range, &old)
            }),
            None => false,
        };
        if merge && let Some(index) = inner.open {
            let last = &mut inner.undo[index];
            let grown = merge_group(last, range, old, new, sel_after);
            inner.undo_bytes += grown;
            return;
        }
        let group = EditGroup {
            kind,
            range,
            old,
            new,
            sel_before,
            sel_after,
        };
        inner.undo_bytes += group.bytes();
        inner.undo.push(group);
        while inner.undo.len() > MAX_UNDO_GROUPS || inner.undo_bytes > MAX_UNDO_BYTES {
            let dropped = inner.undo.remove(0);
            inner.undo_bytes -= dropped.bytes();
        }
        inner.open = inner.undo.len().checked_sub(1);
    }

    /// Applies a group diff to the committed text and rebuilds the buffer
    /// with the group's selection, like a full restore but from the diff.
    /// The range is clamped into the current text: unrecorded changes during
    /// a composition can shift the diff chain, and clamping keeps undo total
    /// where the old snapshot restore simply wiped those changes.
    fn apply_group(&mut self, group: &EditGroup, reverse: bool) {
        let (expected, replacement, selection) = if reverse {
            (&group.new, &group.old, group.sel_before)
        } else {
            (&group.old, &group.new, group.sel_after)
        };
        let len = self.committed.len();
        let start = clamp_boundary(&self.committed, group.range.start.min(len));
        let end = clamp_boundary(
            &self.committed,
            (group.range.start + expected.len()).min(len).max(start),
        );
        self.committed.replace_range(start..end, replacement);
        let display = if self.obscured {
            obscure_text(&self.committed)
        } else {
            self.committed.clone()
        };
        {
            let mut inner = self.inner.borrow_mut();
            inner.invalidate_shape();
            inner.editor.set_text(&display);
            let len = display.len();
            let anchor = clamp_boundary(&display, selection.anchor.min(len));
            let focus = clamp_boundary(&display, selection.focus.min(len));
            let mut fonts = self.fonts.borrow_mut();
            let (font_cx, layout_cx) = fonts.contexts();
            inner
                .editor
                .driver(font_cx, layout_cx)
                .select_byte_range(anchor, focus);
        }
        self.preedit = None;
    }

    /// Mirrors a delete operation into the committed text and returns the
    /// removed real-text range with its old text for the undo diff.
    ///
    /// Without obscuring, the committed text is parley's buffer minus the
    /// preedit region. With obscuring, the removed buffer range is derived
    /// from the selection and caret movement across the operation and mapped
    /// back to real text offsets through character indices.
    fn mirror_delete(&mut self, context: &DeleteContext) -> Option<(Range<usize>, String)> {
        let (focus_after, len_after) = {
            let inner = self.inner.borrow();
            (
                inner.editor.raw_selection().focus().index(),
                inner.editor.raw_text().len(),
            )
        };
        let removed = deleted_range(
            context.selection,
            context.buffer_len,
            focus_after,
            len_after,
        );
        if removed.is_empty() {
            return None;
        }
        let real_start = buffer_to_real_offset(
            &context.buffer,
            context.compose.as_ref(),
            &self.committed,
            removed.start,
        );
        let real_end = buffer_to_real_offset(
            &context.buffer,
            context.compose.as_ref(),
            &self.committed,
            removed.end,
        );
        if real_start >= real_end {
            return None;
        }
        let old = self
            .committed
            .get(real_start..real_end)
            .unwrap_or_default()
            .to_string();
        if self.obscured {
            self.committed.replace_range(real_start..real_end, "");
        } else {
            self.committed = self.inner.borrow().editor.text().to_string();
        }
        Some((real_start..real_end, old))
    }

    /// Runs a closure with the parley driver and the inner state. Selection-only
    /// operations keep the cached layout: caret and selection geometry is
    /// computed from the layout on demand.
    fn with_driver<R>(
        &mut self,
        f: impl FnOnce(&mut parley::editing::PlainEditorDriver<'_, Rgba>) -> R,
    ) -> R {
        let mut inner = self.inner.borrow_mut();
        let mut fonts = self.fonts.borrow_mut();
        let (font_cx, layout_cx) = fonts.contexts();
        let mut driver = inner.editor.driver(font_cx, layout_cx);
        f(&mut driver)
    }

    /// Runs a closure with the parley driver after invalidating the cached
    /// layout and measurements: the closure edits text, style, or the IME
    /// preedit, all of which change the shaped output.
    fn with_edit_driver<R>(
        &mut self,
        f: impl FnOnce(&mut parley::editing::PlainEditorDriver<'_, Rgba>) -> R,
    ) -> R {
        self.inner.borrow_mut().invalidate_shape();
        self.with_driver(f)
    }

    /// Captures the state a delete operation needs for mirroring.
    fn delete_context(&self) -> DeleteContext {
        let inner = self.inner.borrow();
        let selection = inner.editor.raw_selection();
        DeleteContext {
            selection: TextSelection::new(selection.anchor().index(), selection.focus().index()),
            buffer_len: inner.editor.raw_text().len(),
            buffer: inner.editor.raw_text().to_string(),
            compose: inner.editor.raw_compose().clone(),
        }
    }
}

impl TextEditor for ParleyEditor {
    fn text(&self) -> &str {
        &self.committed
    }

    fn character_lengths(&self) -> Vec<u8> {
        // The editor selects grapheme clusters, so they are the characters
        // the accessibility tree must count. Clusters beyond u8::MAX bytes
        // are capped because AccessKit transports the lengths as bytes.
        self.committed
            .graphemes(true)
            .map(|cluster| u8::try_from(cluster.len()).unwrap_or(u8::MAX))
            .collect()
    }

    fn set_text(&mut self, text: &str) {
        let display = if self.obscured {
            obscure_text(text)
        } else {
            text.to_string()
        };
        // Keep the selection where it still fits and clamp it into the new
        // text otherwise; parley snaps the offsets to grapheme boundaries.
        let selection = self.selection();
        {
            let mut inner = self.inner.borrow_mut();
            inner.open = None;
            inner.undo.clear();
            inner.redo.clear();
            inner.undo_bytes = 0;
            inner.invalidate_shape();
            inner.compose_start = None;
            inner.editor.set_text(&display);
            let len = display.len();
            let anchor = clamp_boundary(&display, selection.anchor.min(len));
            let focus = clamp_boundary(&display, selection.focus.min(len));
            let mut fonts = self.fonts.borrow_mut();
            let (font_cx, layout_cx) = fonts.contexts();
            inner
                .editor
                .driver(font_cx, layout_cx)
                .select_byte_range(anchor, focus);
        }
        self.committed = text.to_string();
        self.preedit = None;
        self.scroll = Point::ZERO;
    }

    fn selection(&self) -> TextSelection {
        let inner = self.inner.borrow();
        let selection = inner.editor.raw_selection();
        TextSelection::new(selection.anchor().index(), selection.focus().index())
    }

    fn set_selection(&mut self, selection: TextSelection) {
        self.inner.borrow_mut().open = None;
        self.with_driver(|driver| {
            let buffer = driver.editor.raw_text();
            let len = buffer.len();
            let anchor = clamp_boundary(buffer, selection.anchor.min(len));
            let focus = clamp_boundary(buffer, selection.focus.min(len));
            driver.select_byte_range(anchor, focus);
        });
    }

    fn move_cursor(&mut self, movement: CursorMovement, extend_selection: bool) {
        self.inner.borrow_mut().open = None;
        self.with_driver(|driver| match (movement, extend_selection) {
            (CursorMovement::CharacterLeft, false) => driver.move_left(),
            (CursorMovement::CharacterLeft, true) => driver.select_left(),
            (CursorMovement::CharacterRight, false) => driver.move_right(),
            (CursorMovement::CharacterRight, true) => driver.select_right(),
            (CursorMovement::WordLeft, false) => driver.move_word_left(),
            (CursorMovement::WordLeft, true) => driver.select_word_left(),
            (CursorMovement::WordRight, false) => driver.move_word_right(),
            (CursorMovement::WordRight, true) => driver.select_word_right(),
            (CursorMovement::LineStart, false) => driver.move_to_line_start(),
            (CursorMovement::LineStart, true) => driver.select_to_line_start(),
            (CursorMovement::LineEnd, false) => driver.move_to_line_end(),
            (CursorMovement::LineEnd, true) => driver.select_to_line_end(),
            (CursorMovement::Up, false) => driver.move_up(),
            (CursorMovement::Up, true) => driver.select_up(),
            (CursorMovement::Down, false) => driver.move_down(),
            (CursorMovement::Down, true) => driver.select_down(),
            (CursorMovement::DocumentStart, false) => driver.move_to_text_start(),
            (CursorMovement::DocumentStart, true) => driver.select_to_text_start(),
            (CursorMovement::DocumentEnd, false) => driver.move_to_text_end(),
            (CursorMovement::DocumentEnd, true) => driver.select_to_text_end(),
        });
    }

    fn insert_text(&mut self, text: &str) {
        let sel_before = self.selection();
        let (real_start, real_end) = {
            let inner = self.inner.borrow();
            let buffer = inner.editor.raw_text();
            let compose = inner.editor.raw_compose().clone();
            let range = inner.editor.raw_selection().text_range();
            (
                buffer_to_real_offset(buffer, compose.as_ref(), &self.committed, range.start),
                buffer_to_real_offset(buffer, compose.as_ref(), &self.committed, range.end),
            )
        };
        // Enforce max_length: keep only whole grapheme clusters that fit the
        // remaining character budget, so no cluster is ever split.
        let truncated = match self.max_length {
            Some(max) => {
                let selected = self.selected_text().chars().count();
                let current = self.committed.chars().count();
                let budget = max.saturating_sub(current.saturating_sub(selected));
                truncate_to_chars(text, budget)
            }
            None => text,
        };
        if !text.is_empty() && truncated.is_empty() {
            // Nothing fits: skip the insert entirely instead of replacing the
            // selection through an empty insert.
            return;
        }
        let text = truncated;
        // Only the replaced slice is retained for undo, not the whole text.
        let old = self
            .committed
            .get(real_start..real_end)
            .unwrap_or_default()
            .to_string();
        let obscured = self.obscured;
        self.with_edit_driver(|driver| {
            if obscured {
                driver.insert_or_replace_selection(&obscure_text(text));
            } else {
                driver.insert_or_replace_selection(text);
            }
        });
        if self.obscured {
            self.committed.replace_range(real_start..real_end, text);
        } else {
            self.committed = self.inner.borrow().editor.text().to_string();
        }
        let sel_after = self.selection();
        self.record_diff(
            GroupKind::Insert,
            real_start..real_end,
            old,
            text.to_string(),
            sel_before,
            sel_after,
        );
    }

    fn delete_backward(&mut self, granularity: DeleteGranularity) {
        let sel_before = self.selection();
        let context = self.delete_context();
        self.with_edit_driver(|driver| match granularity {
            DeleteGranularity::Character => backdelete_cluster(driver),
            DeleteGranularity::Word => driver.backdelete_word(),
            DeleteGranularity::Line => {
                if driver.editor.raw_selection().is_collapsed() {
                    driver.select_to_line_start();
                }
                driver.delete_selection();
            }
        });
        let removed = self.mirror_delete(&context);
        let sel_after = self.selection();
        if let Some((range, old)) = removed {
            self.record_diff(
                GroupKind::Delete,
                range,
                old,
                String::new(),
                sel_before,
                sel_after,
            );
        } else if self.preedit.is_some() {
            // Nothing was removed while composing: like an unchanged edit,
            // this closes the open group without recording anything.
            self.inner.borrow_mut().open = None;
        }
    }

    fn delete_forward(&mut self, granularity: DeleteGranularity) {
        let sel_before = self.selection();
        let context = self.delete_context();
        self.with_edit_driver(|driver| match granularity {
            DeleteGranularity::Character => delete_cluster(driver),
            DeleteGranularity::Word => driver.delete_word(),
            DeleteGranularity::Line => {
                if driver.editor.raw_selection().is_collapsed() {
                    driver.select_to_line_end();
                }
                driver.delete_selection();
            }
        });
        let removed = self.mirror_delete(&context);
        let sel_after = self.selection();
        if let Some((range, old)) = removed {
            self.record_diff(
                GroupKind::Delete,
                range,
                old,
                String::new(),
                sel_before,
                sel_after,
            );
        } else if self.preedit.is_some() {
            self.inner.borrow_mut().open = None;
        }
    }

    fn set_preedit(&mut self, preedit: Option<Preedit>) {
        let active = preedit.as_ref().filter(|preedit| !preedit.text.is_empty());
        let was_composing = self.preedit.is_some();
        let starting = active.is_some() && !was_composing;
        // A composition that replaces a selection remembers the replaced
        // range and text: ending the composition records them as an undo
        // group (kind Insert, so a directly following commit insert merges
        // into the same group and one undo restores text and selection).
        // Canceling leaves the replaced text removed from the value but
        // undoable, so nothing is lost.
        let compose_start = if starting && !self.selection().is_collapsed() {
            let (start, end, sel_before) = {
                let inner = self.inner.borrow();
                let buffer = inner.editor.raw_text();
                let range = inner.editor.raw_selection().text_range();
                (
                    buffer_to_real_offset(buffer, None, &self.committed, range.start),
                    buffer_to_real_offset(buffer, None, &self.committed, range.end),
                    self.selection(),
                )
            };
            let old = self
                .committed
                .get(start..end)
                .unwrap_or_default()
                .to_string();
            Some(ComposeStart {
                range: start..end,
                old,
                sel_before,
            })
        } else {
            None
        };
        self.inner.borrow_mut().open = None;
        if let Some(start) = compose_start {
            // In obscured mode the buffer loses the selected replacement
            // characters at compose start; mirror that into the real text so
            // display and value stay consistent.
            if self.obscured && start.range.start < start.range.end {
                self.committed.replace_range(start.range.clone(), "");
            }
            self.inner.borrow_mut().compose_start = Some(start);
        }
        let obscured = self.obscured;
        self.with_edit_driver(|driver| match &active {
            Some(preedit) => {
                // Obscured fields shape one replacement character per
                // character, so the preedit must not reveal the real text.
                // The cursor range is converted from real-text bytes to
                // buffer bytes through the shared character indices.
                let (text, cursor) = if obscured {
                    let display = obscure_text(&preedit.text);
                    let cursor = preedit.cursor.clone().map(|range| {
                        let start =
                            clamp_boundary(&preedit.text, range.start.min(preedit.text.len()));
                        let end = clamp_boundary(&preedit.text, range.end.min(preedit.text.len()));
                        (
                            byte_of_char(&display, preedit.text[..start].chars().count()),
                            byte_of_char(&display, preedit.text[..end].chars().count()),
                        )
                    });
                    (display, cursor)
                } else {
                    let cursor = preedit.cursor.clone().map(|range| (range.start, range.end));
                    (preedit.text.clone(), cursor)
                };
                driver.set_compose(&text, cursor);
            }
            None => {
                if driver.editor.is_composing() {
                    driver.clear_compose();
                }
            }
        });
        self.preedit = active.cloned();
        if !self.obscured {
            self.committed = self.inner.borrow().editor.text().to_string();
        }
        if active.is_none() && was_composing {
            let start = self.inner.borrow_mut().compose_start.take();
            if let Some(start) = start {
                let sel_after = self.selection();
                self.record_diff(
                    GroupKind::Insert,
                    start.range,
                    start.old,
                    String::new(),
                    start.sel_before,
                    sel_after,
                );
            }
        }
    }

    fn preedit(&self) -> Option<&Preedit> {
        self.preedit.as_ref()
    }

    fn undo(&mut self) {
        let group = self.inner.borrow().undo.last().cloned();
        let Some(group) = group else { return };
        {
            let mut inner = self.inner.borrow_mut();
            inner.open = None;
            inner.undo.pop();
            inner.undo_bytes -= group.bytes();
        }
        self.apply_group(&group, true);
        self.inner.borrow_mut().redo.push(group);
    }

    fn redo(&mut self) {
        let group = self.inner.borrow().redo.last().cloned();
        let Some(group) = group else { return };
        {
            let mut inner = self.inner.borrow_mut();
            inner.open = None;
            inner.redo.pop();
        }
        self.apply_group(&group, false);
        let mut inner = self.inner.borrow_mut();
        inner.undo_bytes += group.bytes();
        inner.undo.push(group);
    }

    fn select_all(&mut self) {
        self.inner.borrow_mut().open = None;
        self.with_driver(|driver| driver.select_all());
    }

    fn set_style(&mut self, style: TextStyle) {
        // The paint step overrides glyph colors with the node's foreground,
        // so a pure color change must not invalidate the shaped layout.
        let shape_changed = style.font_family != self.style.font_family
            || style.font_size != self.style.font_size
            || style.font_weight != self.style.font_weight
            || style.font_style != self.style.font_style
            || style.decoration != self.style.decoration
            || style.letter_spacing != self.style.letter_spacing
            || style.line_height != self.style.line_height;
        if shape_changed {
            let mut inner = self.inner.borrow_mut();
            inner.invalidate_shape();
            let styles = inner.editor.edit_styles();
            styles.insert(StyleProperty::FontSize(style.font_size));
            styles.insert(StyleProperty::FontFamily(match &style.font_family {
                Some(name) if !name.trim().is_empty() => {
                    FontFamily::Source(Cow::Owned(name.clone()))
                }
                _ => FontFamily::from(GenericFamily::SansSerif),
            }));
            styles.insert(StyleProperty::FontWeight(FontWeight::new(f32::from(
                style.font_weight,
            ))));
            styles.insert(StyleProperty::FontStyle(match style.font_style {
                FontStyle::Normal => ParleyFontStyle::Normal,
                FontStyle::Italic => ParleyFontStyle::Italic,
            }));
            styles.insert(StyleProperty::Brush(style.color));
            styles.insert(StyleProperty::LetterSpacing(style.letter_spacing));
            styles.insert(StyleProperty::LineHeight(map_line_height(
                style.line_height,
            )));
            styles.insert(StyleProperty::Underline(
                style.decoration == TextDecoration::Underline,
            ));
            styles.insert(StyleProperty::Strikethrough(
                style.decoration == TextDecoration::LineThrough,
            ));
        }
        self.style = style;
    }

    fn style(&self) -> &TextStyle {
        &self.style
    }

    fn set_width(&mut self, width: Option<f32>) {
        let mut inner = self.inner.borrow_mut();
        if inner.width == width {
            return;
        }
        inner.width = width;
        inner.apply_width();
    }

    fn width(&self) -> Option<f32> {
        self.inner.borrow().width
    }

    fn set_alignment(&mut self, align: TextAlign) {
        let mut inner = self.inner.borrow_mut();
        if inner.align == align {
            return;
        }
        inner.align = align;
        inner.invalidate_shape();
        inner.editor.set_alignment(map_alignment(align));
        inner.apply_width();
    }

    fn set_wrap(&mut self, wrap: bool) {
        let mut inner = self.inner.borrow_mut();
        if inner.wrap == wrap {
            return;
        }
        inner.wrap = wrap;
        inner.invalidate_shape();
        let styles = inner.editor.edit_styles();
        if wrap {
            styles.insert(StyleProperty::TextWrapMode(TextWrapMode::Wrap));
            styles.insert(StyleProperty::OverflowWrap(OverflowWrap::BreakWord));
        } else {
            styles.insert(StyleProperty::TextWrapMode(TextWrapMode::NoWrap));
            styles.insert(StyleProperty::OverflowWrap(OverflowWrap::Normal));
        }
        inner.apply_width();
    }

    fn layout(&self) -> Option<Rc<dyn TextLayout>> {
        let mut fonts = self.fonts.borrow_mut();
        let mut inner = self.inner.borrow_mut();
        let (font_cx, layout_cx) = fonts.contexts();
        // A dirty parley layout means the shaped content changed, so the
        // converted cache is dropped and rebuilt from the fresh layout.
        // Selection changes never dirty the parley layout, so moving the
        // caret or extending the selection keeps the cached layout; caret
        // and selection geometry is computed from it on demand.
        if inner.editor.try_layout().is_none() {
            inner.invalidate_layout();
            inner.editor.refresh_layout(font_cx, layout_cx);
            #[cfg(test)]
            LIVE_SHAPES.with(|count| count.set(count.get() + 1));
        }
        if let Some(cached) = &inner.cached {
            return Some(Rc::clone(cached));
        }
        let layout = inner.editor.try_layout()?.clone();
        let text = inner.editor.raw_text().to_string();
        let shaped: Rc<dyn TextLayout> = Rc::new(shaped_from_layout(layout, text, &mut fonts));
        inner.cached = Some(Rc::clone(&shaped));
        Some(shaped)
    }

    fn measure(&self, width: Option<f32>) -> Option<Size> {
        let mut fonts = self.fonts.borrow_mut();
        let mut inner = self.inner.borrow_mut();
        let key = width.map(f32::to_bits);
        if let Some(size) = inner.measured.get(&key) {
            return Some(*size);
        }
        let (font_cx, layout_cx) = fonts.contexts();
        let effective = effective_width(inner.wrap, inner.align, width);
        // Live path: the requested effective width equals the width the live
        // editor is already shaped at (applied_width derives from the same
        // wrap mode and alignment). Some(0.0) is excluded: the min-content
        // convention measures the longest unbreakable word with
        // OverflowWrap::Normal, which the live editor does not use. Refreshing
        // the live layout here changes no observable state — painting would
        // shape at this width anyway — and painting reuses the same parley
        // layout, so an edit at a stable width shapes the text once instead
        // of once per measurement plus once for painting.
        if effective != Some(0.0) && effective == inner.applied_width {
            if inner.editor.try_layout().is_none() {
                inner.invalidate_layout();
                inner.editor.refresh_layout(font_cx, layout_cx);
                #[cfg(test)]
                LIVE_SHAPES.with(|count| count.set(count.get() + 1));
            }
            let size = inner.editor.try_layout().map(shaped_size)?;
            inner.measured.insert(key, size);
            return Some(size);
        }
        // Shape a dedicated measurement editor that mirrors the live buffer
        // (including an active preedit and password obscuring) and styles at
        // the requested width. The live editor keeps its own width and
        // layout, so measuring at another width never reshapes it. The
        // preedit underline is not mirrored: it is a decoration and does not
        // affect metrics.
        {
            let EditorInner {
                editor,
                measurement,
                align,
                ..
            } = &mut *inner;
            measurement.set_text(editor.raw_text());
            *measurement.edit_styles() = editor.get_styles().clone();
            measurement.set_alignment(map_alignment(*align));
            if effective == Some(0.0) {
                // Min-content convention: measure the longest unbreakable
                // word instead of breaking words apart at width zero.
                measurement
                    .edit_styles()
                    .insert(StyleProperty::OverflowWrap(OverflowWrap::Normal));
            }
            measurement.set_width(effective);
            measurement.refresh_layout(font_cx, layout_cx);
            #[cfg(test)]
            MEASUREMENT_SHAPES.with(|count| count.set(count.get() + 1));
        }
        let size = inner.measurement.try_layout().map(shaped_size)?;
        inner.measured.insert(key, size);
        Some(size)
    }

    fn selected_text(&self) -> String {
        self.inner
            .borrow()
            .editor
            .selected_text()
            .unwrap_or_default()
            .to_string()
    }

    fn select_at(&mut self, point: Point, mode: SelectionMode) {
        self.inner.borrow_mut().open = None;
        self.with_driver(|driver| match mode {
            SelectionMode::Simple => driver.move_to_point(point.x, point.y),
            SelectionMode::Word => driver.select_word_at_point(point.x, point.y),
            SelectionMode::Line => driver.select_line_at_point(point.x, point.y),
        });
    }

    fn set_obscured(&mut self, obscured: bool) {
        if obscured == self.obscured {
            return;
        }
        self.obscured = obscured;
        let display = if obscured {
            obscure_text(&self.committed)
        } else {
            self.committed.clone()
        };
        {
            let mut inner = self.inner.borrow_mut();
            inner.open = None;
            inner.invalidate_shape();
            inner.editor.set_text(&display);
            let mut fonts = self.fonts.borrow_mut();
            let (font_cx, layout_cx) = fonts.contexts();
            inner.editor.driver(font_cx, layout_cx).collapse_selection();
        }
        self.preedit = None;
    }

    fn is_obscured(&self) -> bool {
        self.obscured
    }

    fn scroll_offset(&self) -> Point {
        self.scroll
    }

    fn set_scroll_offset(&mut self, offset: Point) {
        self.scroll = offset;
    }

    fn close_undo_group(&mut self) {
        self.inner.borrow_mut().open = None;
    }

    fn set_max_length(&mut self, max: Option<usize>) {
        self.max_length = max;
    }

    fn delete_surrounding(&mut self, before: usize, after: usize) {
        let sel_before = self.selection();
        // Compute the byte range in the buffer domain, rounded outward to
        // grapheme cluster boundaries so no cluster is split.
        let range = self.with_driver(|driver| {
            driver.refresh_layout();
            let len = driver.editor.raw_text().len();
            let focus = driver.editor.raw_selection().focus().index();
            let start = focus.saturating_sub(before).min(len);
            let end = focus.saturating_add(after).min(len);
            let layout = driver.editor.try_layout()?;
            let start = parley::editing::Cursor::from_byte_index(
                layout,
                start,
                parley::layout::Affinity::Downstream,
            )
            .index();
            let end = if start >= end {
                start
            } else {
                let cursor = parley::editing::Cursor::from_byte_index(
                    layout,
                    end,
                    parley::layout::Affinity::Downstream,
                );
                if cursor.index() == end {
                    end
                } else {
                    // The end lands mid-cluster: extend to the end of the
                    // containing cluster.
                    cursor
                        .logical_clusters(layout)
                        .into_iter()
                        .flatten()
                        .map(|cluster| cluster.text_range().end)
                        .max()
                        .unwrap_or(end)
                }
            };
            Some((start, end))
        });
        let Some((start, end)) = range else {
            return;
        };
        if start >= end {
            return;
        }
        // Map the buffer range to real text before deleting (obscured mode).
        let (real_start, real_end) = {
            let inner = self.inner.borrow();
            let buffer = inner.editor.raw_text();
            let compose = inner.editor.raw_compose().clone();
            (
                buffer_to_real_offset(buffer, compose.as_ref(), &self.committed, start),
                buffer_to_real_offset(buffer, compose.as_ref(), &self.committed, end),
            )
        };
        let old = self
            .committed
            .get(real_start..real_end)
            .unwrap_or_default()
            .to_string();
        self.with_edit_driver(|driver| {
            driver.select_byte_range(start, end);
            driver.delete_selection();
        });
        if self.obscured {
            if real_start < real_end {
                self.committed.replace_range(real_start..real_end, "");
            }
        } else {
            self.committed = self.inner.borrow().editor.text().to_string();
        }
        let sel_after = self.selection();
        self.record_diff(
            GroupKind::Delete,
            real_start..real_end,
            old,
            String::new(),
            sel_before,
            sel_after,
        );
    }
}

/// Returns the text with one replacement character per character.
fn obscure_text(text: &str) -> String {
    text.chars().map(|_| OBSCURE_CHAR).collect()
}

/// Maps the core line height mode to parley, mirroring the plain-text layout
/// path so editor text and plain text share line boxes. Invalid values fall
/// back to the font metrics; the style parser rejects them earlier.
fn map_line_height(line_height: LineHeight) -> ParleyLineHeight {
    const REM_PX: f32 = 16.0;
    match line_height {
        LineHeight::Normal => ParleyLineHeight::MetricsRelative(1.0),
        LineHeight::Multiplier(value) if value.is_finite() && value >= 0.0 => {
            ParleyLineHeight::FontSizeRelative(value)
        }
        LineHeight::Px(value) if value.is_finite() && value >= 0.0 => {
            ParleyLineHeight::Absolute(value)
        }
        LineHeight::Rem(value) if value.is_finite() && value >= 0.0 => {
            ParleyLineHeight::Absolute(value * REM_PX)
        }
        _ => ParleyLineHeight::MetricsRelative(1.0),
    }
}

/// Returns the longest prefix of `text` whose characters fit `budget`,
/// keeping whole grapheme clusters only, so no cluster is ever split.
fn truncate_to_chars(text: &str, budget: usize) -> &str {
    let mut chars = 0;
    let mut end = 0;
    for cluster in text.graphemes(true) {
        let next = chars + cluster.chars().count();
        if next > budget {
            break;
        }
        chars = next;
        end += cluster.len();
    }
    &text[..end]
}

/// Deletes the grapheme cluster before the caret, or the selection.
///
/// Unlike parley's `backdelete`, which removes a single character for
/// non-emoji clusters, this removes the whole grapheme cluster so combining
/// sequences and emoji stay intact.
fn backdelete_cluster(driver: &mut parley::editing::PlainEditorDriver<'_, Rgba>) {
    driver.refresh_layout();
    if !driver.editor.raw_selection().is_collapsed() {
        driver.delete_selection();
        return;
    }
    let range = cluster_range(driver, 0);
    let caret = driver.editor.raw_selection().focus().index();
    match range {
        Some(range) if range.end == caret && !range.is_empty() => {
            if let Some(len) = NonZeroUsize::new(range.end - range.start) {
                driver.delete_bytes_before_selection(len);
            }
        }
        _ => driver.backdelete(),
    }
}

/// Deletes the grapheme cluster after the caret, or the selection.
fn delete_cluster(driver: &mut parley::editing::PlainEditorDriver<'_, Rgba>) {
    driver.refresh_layout();
    if !driver.editor.raw_selection().is_collapsed() {
        driver.delete_selection();
        return;
    }
    let range = cluster_range(driver, 1);
    let caret = driver.editor.raw_selection().focus().index();
    match range {
        Some(range) if range.start == caret && !range.is_empty() => {
            if let Some(len) = NonZeroUsize::new(range.end - range.start) {
                driver.delete_bytes_after_selection(len);
            }
        }
        _ => driver.delete(),
    }
}

/// Returns the text range of the upstream (0) or downstream (1) cluster
/// bounding the caret.
fn cluster_range(
    driver: &parley::editing::PlainEditorDriver<'_, Rgba>,
    index: usize,
) -> Option<Range<usize>> {
    let layout = driver.editor.try_layout()?;
    let focus = driver.editor.raw_selection().focus();
    focus.logical_clusters(layout)[index]
        .as_ref()
        .map(|cluster| cluster.text_range())
}

/// Clamps a byte offset down to a character boundary.
fn clamp_boundary(text: &str, mut byte: usize) -> usize {
    while !text.is_char_boundary(byte) {
        byte -= 1;
    }
    byte
}

/// Returns the byte offset of the `char_index`-th character in `text`.
fn byte_of_char(text: &str, char_index: usize) -> usize {
    match text.char_indices().nth(char_index) {
        Some((byte, _)) => byte,
        None => text.len(),
    }
}

/// Maps a byte offset in the parley buffer to a byte offset in the committed
/// text. Offsets inside the preedit region clamp to the preedit start; offsets
/// after it skip the preedit characters. Character indices align one-to-one
/// between the buffer and the committed text plus preedit, also in obscured
/// mode where each committed character becomes one replacement character.
fn buffer_to_real_offset(
    buffer: &str,
    compose: Option<&Range<usize>>,
    committed: &str,
    buffer_byte: usize,
) -> usize {
    let buffer_byte = clamp_boundary(buffer, buffer_byte.min(buffer.len()));
    let char_index = buffer[..buffer_byte].chars().count();
    let real_char_index = match compose {
        Some(compose) => {
            let start = clamp_boundary(buffer, compose.start.min(buffer.len()));
            let end = clamp_boundary(buffer, compose.end.min(buffer.len()));
            let start_char = buffer[..start].chars().count();
            let end_char = buffer[..end].chars().count();
            if char_index <= start_char {
                char_index
            } else if char_index >= end_char {
                char_index - (end_char - start_char)
            } else {
                start_char
            }
        }
        None => char_index,
    };
    byte_of_char(committed, real_char_index)
}

/// Returns the buffer range a delete operation removed, derived from the
/// selection and caret movement across the operation.
fn deleted_range(
    before: TextSelection,
    len_before: usize,
    focus_after: usize,
    len_after: usize,
) -> Range<usize> {
    if !before.is_collapsed() {
        return before.normalized();
    }
    if focus_after < before.focus {
        return focus_after..before.focus;
    }
    let removed = len_before.saturating_sub(len_after);
    before.focus..before.focus + removed
}

/// Returns whether an edit diff continues the open group: an insert must be a
/// pure insert where the group's new text ends, a delete must extend the
/// group's range backward (caret moved left) or forward (caret stayed).
fn joins(last: &EditGroup, range: &Range<usize>, old: &str) -> bool {
    match last.kind {
        GroupKind::Insert => {
            old.is_empty() && range.is_empty() && range.start == last.range.start + last.new.len()
        }
        GroupKind::Delete => range.end == last.range.start || range.start == last.range.start,
    }
}

/// Merges a continuing edit into the open group and returns the bytes the
/// group grew by.
fn merge_group(
    last: &mut EditGroup,
    range: Range<usize>,
    old: String,
    new: String,
    sel_after: TextSelection,
) -> usize {
    let before = last.bytes();
    match last.kind {
        GroupKind::Insert => last.new.push_str(&new),
        GroupKind::Delete => {
            if range.end == last.range.start {
                // Backward delete: the edit removed text before the range.
                last.range.start = range.start;
                last.old = old + &last.old;
            } else {
                // Forward delete: the edit removed text after the range.
                last.range.end += range.end - range.start;
                last.old.push_str(&old);
            }
        }
    }
    last.sel_after = sel_after;
    last.bytes() - before
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_editor() -> ParleyEditor {
        ParleyEditor::new(Rc::new(RefCell::new(FontStore::new(false))))
    }

    /// (live shapes, measurement shapes) since the last `reset_shapes`.
    fn shapes() -> (usize, usize) {
        (
            LIVE_SHAPES.with(|count| count.get()),
            MEASUREMENT_SHAPES.with(|count| count.get()),
        )
    }

    fn reset_shapes() {
        LIVE_SHAPES.with(|count| count.set(0));
        MEASUREMENT_SHAPES.with(|count| count.set(0));
    }

    /// One edit in a normal wrapped field at a stable width shapes the text
    /// exactly once across the edit, the measure and the paint: measuring at
    /// the width the live editor is already shaped at reuses its layout
    /// instead of shaping a mirrored copy.
    #[test]
    fn one_edit_shapes_once_including_measure_and_paint() {
        let mut editor = new_editor();
        editor.set_wrap(true);
        editor.set_width(Some(200.0));
        editor.insert_text("hello world, this is a wrapped field");
        editor.layout();
        reset_shapes();
        editor.insert_text("!");
        // Parley's driver shapes during the edit itself; count that shape so
        // the assertion holds whether the edit or the measure path shaped.
        let shaped_in_edit = usize::from(editor.inner.borrow().editor.try_layout().is_some());
        let measured = editor
            .measure(Some(200.0))
            .expect("measure at the live width");
        let painted = editor.layout().expect("paint layout").size();
        let (live, measurement) = shapes();
        assert_eq!(measurement, 0, "the measurement editor stays cold");
        assert_eq!(
            shaped_in_edit + live,
            1,
            "edit, measure and paint shape the text exactly once"
        );
        assert_eq!(measured, painted, "measure and paint report the same size");
        // Repeated measure and paint hit the caches without new shaping.
        editor.measure(Some(200.0));
        editor.layout();
        assert_eq!(shapes(), (live, measurement), "caches avoid reshaping");
    }

    /// Intrinsic widths (min-content, max-content) and any definite width
    /// other than the applied one keep using the measurement editor; the
    /// live editor keeps its layout.
    #[test]
    fn other_widths_shape_only_the_measurement_editor() {
        let mut editor = new_editor();
        editor.set_wrap(true);
        editor.set_width(Some(200.0));
        editor.insert_text("hello world, this is a wrapped field");
        editor.layout();
        reset_shapes();
        editor.measure(Some(0.0));
        editor.measure(None);
        editor.measure(Some(320.0));
        let (live, measurement) = shapes();
        assert_eq!(live, 0, "the live editor is never reshaped");
        assert_eq!(
            measurement, 3,
            "each other width shapes the measurement editor once"
        );
    }

    /// Some(0.0) keeps the min-content convention (the longest unbreakable
    /// word, shaped with OverflowWrap::Normal) even when the live editor
    /// happens to be shaped at width zero: it must not take the live path.
    #[test]
    fn zero_width_never_takes_the_live_path() {
        let mut editor = new_editor();
        editor.set_wrap(true);
        editor.set_width(Some(0.0));
        editor.insert_text("a bb ccc");
        editor.layout();
        reset_shapes();
        let min_content = editor.measure(Some(0.0)).expect("min-content measure");
        let (live, measurement) = shapes();
        assert_eq!(live, 0, "Some(0.0) never refreshes the live editor");
        assert_eq!(measurement, 1, "Some(0.0) shapes the measurement editor");
        // The min-content width is the longest word, not the whole text and
        // not the width-zero live layout (which breaks words apart).
        let mut word = new_editor();
        word.set_wrap(false);
        word.insert_text("ccc");
        let longest_word = word.measure(None).expect("max-content measure");
        assert!(
            (min_content.width - longest_word.width).abs() < 0.01,
            "min-content width {} is the longest word width {}",
            min_content.width,
            longest_word.width
        );
    }

    /// Measures at `width` once through the live path and once through the
    /// measurement path (forced by desynchronizing `applied_width`) and
    /// asserts both report the same size.
    fn assert_paths_agree(setup: impl FnOnce(&mut ParleyEditor), width: Option<f32>) {
        let mut editor = new_editor();
        setup(&mut editor);
        editor.layout();
        let live = editor.measure(width).expect("live path measure");
        {
            let mut inner = editor.inner.borrow_mut();
            inner.applied_width = Some(-1.0);
            inner.invalidate_shape();
        }
        let measured = editor.measure(width).expect("measurement path measure");
        assert_eq!(live, measured, "live and measurement path sizes differ");
    }

    /// Sizes from the live path equal sizes from the measurement path for
    /// wrapped, unwrapped, centered, obscured, and preedit text.
    #[test]
    fn live_path_and_measurement_path_agree() {
        assert_paths_agree(
            |editor| {
                editor.set_wrap(true);
                editor.set_width(Some(200.0));
                editor.insert_text("hello world, this is a wrapped field");
            },
            Some(200.0),
        );
        // Unwrapped and left aligned: the effective width is always None.
        assert_paths_agree(
            |editor| {
                editor.set_wrap(false);
                editor.insert_text("hello world");
            },
            None,
        );
        assert_paths_agree(
            |editor| {
                editor.set_wrap(true);
                editor.set_alignment(TextAlign::Center);
                editor.set_width(Some(200.0));
                editor.insert_text("hello world, this is a wrapped field");
            },
            Some(200.0),
        );
        assert_paths_agree(
            |editor| {
                editor.set_wrap(true);
                editor.set_width(Some(200.0));
                editor.set_obscured(true);
                editor.insert_text("secret password");
            },
            Some(200.0),
        );
        assert_paths_agree(
            |editor| {
                editor.set_wrap(true);
                editor.set_width(Some(200.0));
                editor.insert_text("hello ");
                editor.set_preedit(Some(Preedit {
                    text: "wor".to_string(),
                    cursor: None,
                }));
            },
            Some(200.0),
        );
    }
}
