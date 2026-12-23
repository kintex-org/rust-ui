//! Selection of static text across elements.
//!
//! Text is selectable where `select-text` (or `select-all`) applies. The
//! topmost element of a contiguous selectable subtree is the selection scope: a
//! selection starts and ends inside one scope and covers its text in document
//! order. `select-none` subtrees and controls that do not opt in themselves are
//! left out of the highlight and of the copied text.
//!
//! The tree holds at most one selection. Both ends are stored as a text node
//! plus a byte offset into its laid-out text, so they survive layout changes
//! and appended text. Lists that mount only a window of their rows implement
//! [`TextRows`] so that an end can also name a row that is not mounted.
//!
//! # Example
//!
//! ```rust
//! use rui_core::tree::UiTree;
//! use rui_core::view::{div, text};
//!
//! let mut tree = UiTree::new();
//! tree.mount_view(div().child(text("Hello")));
//! assert_eq!(tree.selected_text(), None);
//! tree.clear_text_selection();
//! ```

use std::any::Any;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rui_style::{ComputedStyle, Display, Rgba, UserSelect, WhiteSpace};

use crate::access::AccessRole;
use crate::events::{Key, KeyEvent, NamedKey};
use crate::geom::{Point, Rect};
use crate::hash::FastMap;
use crate::pipeline::{
    RootState, is_text_input, node_clip_rect, rect_intersection, transform_rect_affine,
};
use crate::reactive::{Signal, signal, untrack};
use crate::scroll::ScrollAxis;
use crate::traits::{TextLayout, TextSelection};
use crate::tree::{DirtyFlags, Node, NodeId, NodeKind, TreeHandle, UiTree, style_has_clip};

/// Pause between two auto-scroll steps.
const SCROLL_TICK: Duration = Duration::from_millis(16);
/// Longest time one auto-scroll step accounts for, so a stall does not jump.
const MAX_SCROLL_STEP: Duration = Duration::from_millis(100);
/// Auto-scroll speed at the container edge, in logical pixels per second.
const MIN_SCROLL_SPEED: f32 = 120.0;
/// Speed gained per logical pixel of distance from the edge.
const SCROLL_SPEED_PER_PIXEL: f32 = 12.0;
/// Upper limit of the auto-scroll speed.
const MAX_SCROLL_SPEED: f32 = 2400.0;

/// Rows of a list that mounts only some of them.
///
/// A list registers itself with [`UiTree::set_text_rows`] for the element that
/// contains its rows. Selections then keep their ends when a row is recycled,
/// and copying can include rows that are not mounted.
///
/// # Example
///
/// ```rust
/// use std::any::Any;
/// use std::rc::Rc;
///
/// use rui_core::text_selection::TextRows;
/// use rui_core::tree::NodeId;
///
/// struct Lines(Vec<String>);
///
/// impl TextRows for Lines {
///     fn row_count(&self) -> usize {
///         self.0.len()
///     }
///     fn mounted(&self) -> Vec<(usize, NodeId)> {
///         Vec::new()
///     }
///     fn key(&self, index: usize) -> Option<Rc<dyn Any>> {
///         Some(Rc::new(index))
///     }
///     fn index_of(&self, key: &dyn Any) -> Option<usize> {
///         key.downcast_ref::<usize>().copied()
///     }
///     fn text(&self, index: usize) -> Option<String> {
///         self.0.get(index).cloned()
///     }
/// }
///
/// let lines = Lines(vec![String::from("first")]);
/// assert_eq!(lines.text(0).as_deref(), Some("first"));
/// ```
pub trait TextRows {
    /// Returns the number of rows, mounted or not.
    fn row_count(&self) -> usize;
    /// Returns the mounted rows as item index and row element, by index.
    fn mounted(&self) -> Vec<(usize, NodeId)>;
    /// Returns the stable key of the row at `index`.
    fn key(&self, index: usize) -> Option<Rc<dyn Any>>;
    /// Returns the current index of the row with a key from [`key`](Self::key).
    fn index_of(&self, key: &dyn Any) -> Option<usize>;
    /// Returns the text of a row that is not mounted, or `None` when the list
    /// cannot supply it. Such rows are missing from the copied text.
    fn text(&self, index: usize) -> Option<String>;
}

/// Selection state of one tree.
pub(crate) struct TextSelectionState {
    selection: Option<StaticSelection>,
    drag: Option<SelectionDrag>,
    rows: FastMap<NodeId, Rc<dyn TextRows>>,
    /// Whether the published text may be outdated.
    stale: bool,
    /// Whether shortcuts use Command instead of Control.
    command_is_meta: bool,
    /// Whether the platform has a primary selection.
    primary: bool,
}

impl Default for TextSelectionState {
    fn default() -> Self {
        Self {
            selection: None,
            drag: None,
            rows: FastMap::default(),
            stale: false,
            command_is_meta: cfg!(target_os = "macos"),
            primary: !cfg!(any(target_os = "macos", target_os = "windows")),
        }
    }
}

impl TextSelectionState {
    pub(crate) fn remove_rows(&mut self, container: NodeId) {
        if !self.rows.is_empty() {
            self.rows.remove(&container);
        }
    }

    /// Forgets everything that belongs to the mounted tree.
    pub(crate) fn reset(&mut self) {
        self.stale |= self.selection.take().is_some();
        self.drag = None;
        self.rows.clear();
    }

    /// Ends a running drag and keeps what is selected.
    pub(crate) fn cancel_drag(&mut self) {
        self.drag = None;
    }

    /// Returns whether a selection drag is running.
    pub(crate) fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }
}

struct StaticSelection {
    scope: NodeId,
    anchor: TextPosition,
    focus: TextPosition,
    /// Whether both ends coincide, which leaves only a base for Shift+click.
    collapsed: bool,
}

struct SelectionDrag {
    /// Whether the pointer passed the drag threshold.
    active: bool,
    unit: SelectionUnit,
    /// Range picked by the press; the drag extends it in either direction.
    origin: (TextPosition, TextPosition),
    pointer: Point,
    /// Ancestors of the pressed node, nearest first.
    containers: Vec<NodeId>,
    last_tick: Option<Instant>,
    scroll_revision: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SelectionUnit {
    Character,
    Word,
    Paragraph,
}

/// One end of a selection.
#[derive(Clone)]
struct TextPosition {
    leaf: Option<LeafPosition>,
    row: Option<RowPosition>,
}

#[derive(Clone, Copy)]
struct LeafPosition {
    /// Text node and byte offset into its part of the laid-out text.
    node: NodeId,
    offset: usize,
    /// Node that owns the text layout and the offset into the whole layout,
    /// used when an inline run of a paragraph is replaced.
    owner: NodeId,
    owner_offset: usize,
}

#[derive(Clone)]
struct RowPosition {
    list: NodeId,
    key: Rc<dyn Any>,
    /// Index of the text element within the row.
    ordinal: usize,
    offset: usize,
    split: RowSplit,
}

/// Where a selection end divides the text of its row.
#[derive(Clone)]
enum RowSplit {
    Start,
    End,
    /// Rendered text before and after the end, captured while mounted.
    At {
        before: String,
        after: String,
    },
}

/// Document position within the segments of one scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct TextKey {
    segment: usize,
    /// Row index, ordinal and offset order positions inside unmounted rows;
    /// in mounted text only the offset is set.
    row: usize,
    ordinal: usize,
    offset: usize,
}

impl TextKey {
    fn in_leaf(segment: usize, offset: usize) -> Self {
        Self {
            segment,
            row: 0,
            ordinal: 0,
            offset,
        }
    }
}

/// Text of a scope in document order.
enum Segment {
    Leaf(TextLeaf),
    /// Consecutive rows that are not mounted.
    Gap {
        list: NodeId,
        rows: Range<usize>,
    },
}

struct TextLeaf {
    owner: NodeId,
    layout: Rc<dyn TextLayout>,
    /// Source node per span of a rich text paragraph, empty for plain text.
    spans: Vec<NodeId>,
    /// Selectable byte ranges in ascending order.
    allowed: Vec<Range<usize>>,
    /// Whether whitespace is preserved, which makes empty lines significant.
    verbatim: bool,
    /// List, row index and position within the row.
    row: Option<(NodeId, usize, usize)>,
}

impl TextLeaf {
    fn len(&self) -> usize {
        self.layout.text().len()
    }

    /// Moves an offset to a character boundary inside the selectable ranges.
    fn snap(&self, offset: usize) -> usize {
        let text = self.layout.text();
        let offset = text.floor_char_boundary(offset.min(text.len()));
        if self
            .allowed
            .iter()
            .any(|range| range.start <= offset && offset <= range.end)
        {
            return offset;
        }
        self.allowed
            .iter()
            .flat_map(|range| [range.start, range.end])
            .min_by_key(|edge| edge.abs_diff(offset))
            .unwrap_or(offset)
    }

    fn start(&self) -> usize {
        self.allowed.first().map_or(0, |range| range.start)
    }

    fn end(&self) -> usize {
        self.allowed.last().map_or(0, |range| range.end)
    }

    /// Returns the text node at an offset and the range it contributes.
    fn node_at(&self, offset: usize) -> (NodeId, Range<usize>) {
        let ranges = self.layout.span_ranges();
        let index = ranges
            .iter()
            .position(|range| range.start <= offset && offset < range.end)
            .or_else(|| {
                ranges
                    .iter()
                    .rposition(|range| range.end == offset && range.start < range.end)
            });
        match index.and_then(|index| Some((*self.spans.get(index)?, ranges[index].clone()))) {
            Some(found) => found,
            None => (self.owner, 0..self.len()),
        }
    }

    fn offset_of(&self, position: &LeafPosition) -> usize {
        if position.node == self.owner {
            return self.snap(position.offset);
        }
        let range = self
            .spans
            .iter()
            .position(|node| *node == position.node)
            .and_then(|index| self.layout.span_ranges().get(index))
            .filter(|range| range.start < range.end);
        self.snap(match range {
            Some(range) => range.start + position.offset.min(range.len()),
            None => position.owner_offset,
        })
    }

    fn selected(&self, from: usize, to: usize) -> Vec<Range<usize>> {
        self.allowed
            .iter()
            .map(|range| range.start.max(from)..range.end.min(to))
            .filter(|range| range.start < range.end)
            .collect()
    }

    /// Returns the paragraph around an offset, bounded by hard line breaks.
    fn paragraph(&self, offset: usize) -> Range<usize> {
        let text = self.layout.text();
        let start = text[..offset].rfind('\n').map_or(0, |index| index + 1);
        let end = text[offset..]
            .find('\n')
            .map_or(text.len(), |index| offset + index);
        start..end
    }
}

/// Joins the text of separate blocks with line breaks.
#[derive(Default)]
struct CopiedText {
    text: String,
    break_pending: bool,
}

impl CopiedText {
    fn push(&mut self, piece: &str, verbatim: bool) {
        if piece.is_empty() && !verbatim {
            return;
        }
        if self.break_pending {
            self.text.push('\n');
        }
        self.text.push_str(piece);
        // Preserved text that ends with a line break brings its own.
        self.break_pending = !piece.ends_with('\n');
    }
}

/// Returns the part of an unmounted row between two selection ends.
///
/// `text` is what the list supplies. Where the rendered text in front of an end
/// does not match it, for example because the list supplies Markdown, the text
/// captured from the mounted row is used instead.
fn row_part(text: String, from: Option<&RowSplit>, to: Option<&RowSplit>) -> String {
    let (head, whole) = match to {
        None | Some(RowSplit::End) => (text, true),
        Some(RowSplit::Start) => (String::new(), false),
        Some(RowSplit::At { before, after }) => {
            if after.is_empty() && !text.starts_with(before.as_str()) {
                (text, true)
            } else {
                (before.clone(), false)
            }
        }
    };
    match from {
        None | Some(RowSplit::Start) => head,
        Some(RowSplit::End) => String::new(),
        Some(RowSplit::At { before, after }) => match head.strip_prefix(before.as_str()) {
            Some(rest) if after.starts_with('\n') => rest.to_string(),
            Some(rest) => rest.strip_prefix('\n').unwrap_or(rest).to_string(),
            None if whole => after.clone(),
            None => String::new(),
        },
    }
}

/// Returns the highlight color of selected text, shared with text fields.
pub(crate) fn selection_highlight(style: &ComputedStyle) -> Rgba {
    Rgba::new(
        style.foreground.r,
        style.foreground.g,
        style.foreground.b,
        0.30,
    )
}

fn is_control(node: &Node) -> bool {
    node.editor.is_some()
        || matches!(
            node.resolved_role(),
            AccessRole::Button
                | AccessRole::Checkbox
                | AccessRole::Radio
                | AccessRole::Switch
                | AccessRole::Slider
                | AccessRole::TextInput
                | AccessRole::MultilineTextInput
                | AccessRole::ComboBox
                | AccessRole::Menu
                | AccessRole::MenuBar
                | AccessRole::MenuItem
                | AccessRole::MenuItemCheckbox
                | AccessRole::MenuItemRadio
                | AccessRole::Tab
                | AccessRole::Option
                | AccessRole::ScrollBar
        )
}

/// Returns whether selectable text continues through the node.
fn is_selectable(node: &Node) -> bool {
    let style = &node.computed_style;
    matches!(style.user_select, UserSelect::Text | UserSelect::All)
        && (style.has_own_user_select || !is_control(node))
}

fn is_hidden(node: &Node) -> bool {
    node.computed_style.display == Display::None || node.keep_alive_hidden || node.presence_exiting
}

impl UiTree {
    /// Returns the selected static text, or `None` when nothing is selected.
    ///
    /// Blocks are separated by a line break. Soft wraps add nothing, and text
    /// with preserved whitespace is copied verbatim. The text is the laid-out
    /// text of the last frame. Selections inside text fields are not included.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{div, text};
    ///
    /// let mut tree = UiTree::new();
    /// tree.mount_view(div().child(text("Hello")));
    /// assert_eq!(tree.selected_text(), None);
    /// ```
    pub fn selected_text(&self) -> Option<String> {
        let selection = self.visible_selection()?;
        let segments = self.text_segments(selection.scope, None);
        let anchor = self.locate(&segments, &selection.anchor)?;
        let focus = self.locate(&segments, &selection.focus)?;
        let text = if anchor <= focus {
            self.text_between(
                &segments,
                (anchor, &selection.anchor),
                (focus, &selection.focus),
            )
        } else {
            self.text_between(
                &segments,
                (focus, &selection.focus),
                (anchor, &selection.anchor),
            )
        };
        (!text.is_empty()).then_some(text)
    }

    /// Clears the static text selection and ends a running selection drag.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let mut tree = UiTree::new();
    /// tree.clear_text_selection();
    /// assert_eq!(tree.selected_text(), None);
    /// ```
    pub fn clear_text_selection(&mut self) {
        self.text_selection.drag = None;
        if self.text_selection.selection.take().is_some() {
            self.text_selection.stale = true;
            self.request_frame_internal();
        }
    }

    /// Registers the rows of a list whose row elements live below `container`.
    ///
    /// The registration ends when the container is removed.
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::any::Any;
    /// use std::rc::Rc;
    ///
    /// use rui_core::text_selection::TextRows;
    /// use rui_core::tree::{NodeId, UiTree};
    /// use rui_core::view::div;
    ///
    /// struct Empty;
    ///
    /// impl TextRows for Empty {
    ///     fn row_count(&self) -> usize {
    ///         0
    ///     }
    ///     fn mounted(&self) -> Vec<(usize, NodeId)> {
    ///         Vec::new()
    ///     }
    ///     fn key(&self, _index: usize) -> Option<Rc<dyn Any>> {
    ///         None
    ///     }
    ///     fn index_of(&self, _key: &dyn Any) -> Option<usize> {
    ///         None
    ///     }
    ///     fn text(&self, _index: usize) -> Option<String> {
    ///         None
    ///     }
    /// }
    ///
    /// let mut tree = UiTree::new();
    /// let list = tree.mount_view(div());
    /// tree.set_text_rows(list, Rc::new(Empty));
    /// ```
    pub fn set_text_rows(&mut self, container: NodeId, rows: Rc<dyn TextRows>) {
        if self.node(container).is_some() {
            self.text_selection.rows.insert(container, rows);
        }
    }

    fn visible_selection(&self) -> Option<&StaticSelection> {
        self.text_selection
            .selection
            .as_ref()
            .filter(|selection| !selection.collapsed && self.node(selection.scope).is_some())
    }

    /// Returns the selection scope of a node, or `None` if it is not selectable.
    fn selection_scope(&self, id: NodeId) -> Option<NodeId> {
        let mut scope = None;
        let mut current = Some(id);
        while let Some(node) = current.and_then(|id| self.node(id)) {
            if !is_selectable(node) {
                break;
            }
            if node.computed_style.has_own_user_select {
                scope = Some(node.id);
            }
            current = node.parent;
        }
        scope
    }

    /// Returns the topmost `select-all` element around a selectable node.
    fn select_all_root(&self, id: NodeId) -> Option<NodeId> {
        let mut root = None;
        let mut current = Some(id);
        while let Some(node) = current.and_then(|id| self.node(id)) {
            if node.computed_style.user_select != UserSelect::All || !is_selectable(node) {
                break;
            }
            if node.computed_style.has_own_user_select {
                root = Some(node.id);
            }
            current = node.parent;
        }
        root
    }

    /// Returns the node whose layout shapes the text of `id`: the surrounding
    /// rich text paragraph or the text node itself.
    fn text_owner(&self, id: NodeId) -> Option<NodeId> {
        let mut current = Some(id);
        while let Some(node) = current.and_then(|id| self.node(id)) {
            if matches!(node.kind, NodeKind::RichText) {
                return Some(node.id);
            }
            current = node.parent;
        }
        self.node(id)
            .filter(|node| matches!(node.kind, NodeKind::Text { .. }))
            .map(|node| node.id)
    }

    /// Collects the text of a scope in document order.
    ///
    /// During a frame the state of the framed root is taken out of the tree and
    /// passed as `framing`.
    fn text_segments(&self, scope: NodeId, framing: Option<&RootState>) -> Vec<Segment> {
        #[cfg(test)]
        SEGMENT_BUILDS.with(|count| count.set(count.get() + 1));
        let mut segments = Vec::new();
        let state = match framing {
            Some(state) => state,
            None => match self.pipeline.roots.get(&self.root_ancestor(scope)) {
                Some(state) => state,
                None => return segments,
            },
        };
        match self.text_owner(scope) {
            // The scope is an inline run of a paragraph.
            Some(owner) if owner != scope => {
                segments.extend(self.text_leaf(owner, scope, state, None).map(Segment::Leaf));
            }
            _ => self.collect_segments(scope, scope, state, &mut None, &mut segments),
        }
        segments
    }

    fn collect_segments(
        &self,
        id: NodeId,
        scope: NodeId,
        state: &RootState,
        row: &mut Option<(NodeId, usize, usize)>,
        segments: &mut Vec<Segment>,
    ) {
        let Some(node) = self.node(id) else {
            return;
        };
        if is_hidden(node) || !is_selectable(node) {
            return;
        }
        if matches!(node.kind, NodeKind::Text { .. } | NodeKind::RichText) {
            if let Some(leaf) = self.text_leaf(id, scope, state, *row) {
                segments.push(Segment::Leaf(leaf));
                if let Some((_, _, ordinal)) = row {
                    *ordinal += 1;
                }
            }
            return;
        }
        let rows = self.text_selection.rows.get(&id).filter(|_| row.is_none());
        let Some(rows) = rows else {
            for child in &node.children {
                self.collect_segments(*child, scope, state, row, segments);
            }
            return;
        };
        let mut next = 0;
        for (index, element) in rows.mounted() {
            if next < index {
                segments.push(Segment::Gap {
                    list: id,
                    rows: next..index,
                });
            }
            self.collect_segments(element, scope, state, &mut Some((id, index, 0)), segments);
            next = index + 1;
        }
        if next < rows.row_count() {
            segments.push(Segment::Gap {
                list: id,
                rows: next..rows.row_count(),
            });
        }
    }

    fn text_leaf(
        &self,
        owner: NodeId,
        scope: NodeId,
        state: &RootState,
        row: Option<(NodeId, usize, usize)>,
    ) -> Option<TextLeaf> {
        let (layout, spans) = state.text_layout(owner)?;
        let len = layout.text().len();
        let mut allowed: Vec<Range<usize>> = Vec::new();
        if spans.is_empty() {
            allowed.push(0..len);
        }
        for (span, range) in spans.iter().zip(layout.span_ranges()) {
            if range.start >= range.end || self.selection_scope(*span) != Some(scope) {
                continue;
            }
            match allowed.last_mut() {
                Some(last) if last.end == range.start => last.end = range.end,
                _ => allowed.push(range.clone()),
            }
        }
        if allowed.is_empty() {
            return None;
        }
        Some(TextLeaf {
            owner,
            layout: Rc::clone(layout),
            spans: spans.to_vec(),
            allowed,
            verbatim: matches!(
                self.node(owner)?.computed_style.white_space,
                WhiteSpace::Pre | WhiteSpace::PreWrap
            ),
            row,
        })
    }

    /// Finds a selection end among the segments. Returns `None` while its text
    /// is not laid out, hidden, not selectable or gone.
    fn locate(&self, segments: &[Segment], position: &TextPosition) -> Option<TextKey> {
        if let Some(wanted) = &position.leaf {
            for (index, segment) in segments.iter().enumerate() {
                if let Segment::Leaf(leaf) = segment
                    && (leaf.owner == wanted.owner || leaf.spans.contains(&wanted.node))
                {
                    return Some(TextKey::in_leaf(index, leaf.offset_of(wanted)));
                }
            }
        }
        let wanted = position.row.as_ref()?;
        let rows = self.text_selection.rows.get(&wanted.list)?;
        let row = rows.index_of(wanted.key.as_ref())?;
        let mut last = None;
        for (index, segment) in segments.iter().enumerate() {
            match segment {
                Segment::Leaf(leaf) => {
                    let Some((list, leaf_row, ordinal)) = leaf.row else {
                        continue;
                    };
                    if (list, leaf_row) != (wanted.list, row) {
                        continue;
                    }
                    if ordinal == wanted.ordinal {
                        return Some(TextKey::in_leaf(index, leaf.snap(wanted.offset)));
                    }
                    last = Some(TextKey::in_leaf(index, leaf.end()));
                }
                Segment::Gap { list, rows } => {
                    if *list == wanted.list && rows.contains(&row) {
                        return Some(TextKey {
                            segment: index,
                            row,
                            ordinal: wanted.ordinal,
                            offset: wanted.offset,
                        });
                    }
                }
            }
        }
        last
    }

    /// Returns whether a selection end can never be found again.
    fn is_gone(&self, position: &TextPosition) -> bool {
        let leaf_alive = position
            .leaf
            .is_some_and(|leaf| self.node(leaf.node).is_some() || self.node(leaf.owner).is_some());
        let row_alive = position.row.as_ref().is_some_and(|row| {
            self.text_selection
                .rows
                .get(&row.list)
                .is_some_and(|rows| rows.index_of(row.key.as_ref()).is_some())
        });
        !leaf_alive && !row_alive
    }

    /// Builds the stored form of a position in mounted text.
    fn position_at(&self, segments: &[Segment], key: TextKey) -> Option<TextPosition> {
        let Segment::Leaf(leaf) = segments.get(key.segment)? else {
            return None;
        };
        let (node, range) = leaf.node_at(key.offset);
        let row = leaf.row.and_then(|(list, index, ordinal)| {
            let in_row = |segment: &Segment| match segment {
                Segment::Leaf(other) => {
                    other.row.is_some_and(|row| (row.0, row.1) == (list, index))
                }
                Segment::Gap { .. } => false,
            };
            let first = segments.iter().position(in_row)?;
            let last = segments.iter().rposition(in_row)?;
            let Segment::Leaf(last_leaf) = &segments[last] else {
                return None;
            };
            let part = |from, to| self.mounted_text(segments, from, to);
            Some(RowPosition {
                list,
                key: self.text_selection.rows.get(&list)?.key(index)?,
                ordinal,
                offset: key.offset,
                split: RowSplit::At {
                    before: part(TextKey::in_leaf(first, 0), key),
                    after: part(key, TextKey::in_leaf(last, last_leaf.len())),
                },
            })
        });
        Some(TextPosition {
            leaf: Some(LeafPosition {
                node,
                offset: key.offset - range.start,
                owner: leaf.owner,
                owner_offset: key.offset,
            }),
            row,
        })
    }

    /// Updates everything derived from a position without moving it.
    fn refresh_position(&self, segments: &[Segment], key: TextKey, position: &mut TextPosition) {
        let Some(mut next) = self.position_at(segments, key) else {
            return;
        };
        if let (Some(old), Some(new)) = (&position.leaf, &mut next.leaf)
            && self.node(old.node).is_some()
        {
            // The old offset may lie beyond text that is currently shorter.
            new.node = old.node;
            new.offset = old.offset;
        }
        *position = next;
    }

    fn mounted_text(&self, segments: &[Segment], from: TextKey, to: TextKey) -> String {
        let mut copied = CopiedText::default();
        for (index, segment) in segments
            .iter()
            .enumerate()
            .take(to.segment + 1)
            .skip(from.segment)
        {
            if let Segment::Leaf(leaf) = segment {
                push_leaf(&mut copied, leaf, index, from, to);
            }
        }
        copied.text
    }

    fn text_between(
        &self,
        segments: &[Segment],
        (from, from_position): (TextKey, &TextPosition),
        (to, to_position): (TextKey, &TextPosition),
    ) -> String {
        let mut copied = CopiedText::default();
        if from == to {
            return copied.text;
        }
        for (index, segment) in segments
            .iter()
            .enumerate()
            .take(to.segment + 1)
            .skip(from.segment)
        {
            match segment {
                Segment::Leaf(leaf) => push_leaf(&mut copied, leaf, index, from, to),
                Segment::Gap { list, rows } => {
                    let Some(source) = self.text_selection.rows.get(list) else {
                        continue;
                    };
                    let starts = index == from.segment;
                    let ends = index == to.segment;
                    let first = if starts { from.row } else { rows.start };
                    let last = if ends { to.row + 1 } else { rows.end };
                    for row in first..last {
                        let Some(text) = untrack(|| source.text(row)) else {
                            continue;
                        };
                        let split = |active: bool, position: &TextPosition| {
                            position
                                .row
                                .as_ref()
                                .filter(|_| active)
                                .map(|row| row.split.clone())
                        };
                        let part = row_part(
                            text,
                            split(starts && row == from.row, from_position).as_ref(),
                            split(ends && row == to.row, to_position).as_ref(),
                        );
                        copied.push(&part, false);
                    }
                }
            }
        }
        copied.text
    }

    /// Returns the window area that the clips of `id` and its ancestors leave
    /// visible, or `None` without any clip.
    fn window_clip(
        &self,
        id: Option<NodeId>,
        known: &mut FastMap<NodeId, Option<Rect>>,
    ) -> Option<Rect> {
        let node = self.node(id?)?;
        if let Some(clip) = known.get(&node.id) {
            return *clip;
        }
        let outer = self.window_clip(node.parent, known);
        let clip = if !node.is_fragment() && style_has_clip(&node.computed_style) {
            let own = self
                .window_rect(
                    node.id,
                    node_clip_rect(node.bounds.size, node.layout_border),
                )
                .unwrap_or(Rect::ZERO);
            Some(match outer {
                Some(outer) => rect_intersection(outer, own).unwrap_or(Rect::ZERO),
                None => own,
            })
        } else {
            outer
        };
        known.insert(node.id, clip);
        clip
    }

    /// Maps a rectangle in border-box coordinates of a node into the window.
    fn window_rect(&self, id: NodeId, rect: Rect) -> Option<Rect> {
        let map = self.window_to_local_affine(id)?.inverse()?;
        Some(transform_rect_affine(rect, map))
    }

    /// Finds the visible text nearest to a window point. Returns the segment
    /// and the point in the coordinates of its text layout.
    fn text_at(&self, segments: &[Segment], point: Point) -> Option<(usize, Point)> {
        let find = |owner: NodeId| {
            segments
                .iter()
                .position(|segment| matches!(segment, Segment::Leaf(leaf) if leaf.owner == owner))
        };
        let direct = self
            .hit_test(point)
            .and_then(|hit| self.text_owner(hit))
            .and_then(|owner| Some((find(owner)?, point)));
        let (index, point) = direct.or_else(|| {
            let mut clips = FastMap::default();
            let mut best: Option<((f32, f32), usize, Point)> = None;
            for (index, segment) in segments.iter().enumerate() {
                let Segment::Leaf(leaf) = segment else {
                    continue;
                };
                let Some(node) = self.node(leaf.owner) else {
                    continue;
                };
                let bounds = Rect::from_origin_size(Point::ZERO, node.bounds.size);
                let Some(mut rect) = self.window_rect(leaf.owner, bounds) else {
                    continue;
                };
                if let Some(clip) = self.window_clip(node.parent, &mut clips) {
                    match rect_intersection(rect, clip) {
                        Some(visible) => rect = visible,
                        None => continue,
                    }
                }
                if rect.size.height <= 0.0 {
                    continue;
                }
                let inside = Point::new(
                    point.x.clamp(rect.left(), rect.right().max(rect.left())),
                    point.y.clamp(rect.top(), rect.bottom()),
                );
                // Rows first: text beside the pointer beats closer text above.
                let distance = ((point.y - inside.y).abs(), (point.x - inside.x).abs());
                if best
                    .as_ref()
                    .is_none_or(|(nearest, _, _)| distance < *nearest)
                {
                    best = Some((distance, index, inside));
                }
            }
            best.map(|(_, index, inside)| (index, inside))
        })?;
        let Segment::Leaf(leaf) = &segments[index] else {
            return None;
        };
        let node = self.node(leaf.owner)?;
        let local = self.window_to_local(leaf.owner, point)?;
        Some((
            index,
            Point::new(
                local.x - node.layout_border.left - node.layout_padding.left + node.scroll_offset.x,
                local.y - node.layout_border.top - node.layout_padding.top + node.scroll_offset.y,
            ),
        ))
    }

    /// Returns the range a press or drag at a window point covers.
    fn unit_at(
        &self,
        segments: &[Segment],
        point: Point,
        unit: SelectionUnit,
    ) -> Option<(TextKey, TextKey)> {
        let (index, local) = self.text_at(segments, point)?;
        let Segment::Leaf(leaf) = &segments[index] else {
            return None;
        };
        let offset = leaf.snap(
            leaf.layout
                .hit_test(local)
                .map_or(leaf.start(), |hit| hit.byte_index),
        );
        if let Some(root) = self.select_all_root(leaf.node_at(offset).0) {
            return self.element_range(segments, root);
        }
        let range = match unit {
            SelectionUnit::Character => offset..offset,
            SelectionUnit::Word => leaf.layout.word_range(local).unwrap_or(offset..offset),
            SelectionUnit::Paragraph => leaf.paragraph(offset),
        };
        Some((
            TextKey::in_leaf(index, leaf.snap(range.start)),
            TextKey::in_leaf(index, leaf.snap(range.end)),
        ))
    }

    /// Returns the range of all text inside a `select-all` element.
    fn element_range(&self, segments: &[Segment], root: NodeId) -> Option<(TextKey, TextKey)> {
        let mut range: Option<(TextKey, TextKey)> = None;
        let mut include = |index: usize, part: Range<usize>| {
            let start = TextKey::in_leaf(index, part.start);
            let end = TextKey::in_leaf(index, part.end);
            range = Some(match range {
                Some((first, last)) => (first.min(start), last.max(end)),
                None => (start, end),
            });
        };
        for (index, segment) in segments.iter().enumerate() {
            let Segment::Leaf(leaf) = segment else {
                continue;
            };
            if leaf.spans.is_empty() {
                if self.select_all_root(leaf.owner) == Some(root) {
                    include(index, 0..leaf.len());
                }
                continue;
            }
            for (span, part) in leaf.spans.iter().zip(leaf.layout.span_ranges()) {
                if part.start < part.end && self.select_all_root(*span) == Some(root) {
                    include(index, part.clone());
                }
            }
        }
        range
    }

    /// Handles a primary press that no handler claimed.
    pub(crate) fn press_static_text(&mut self, hit: NodeId, point: Point, extend: bool, count: u8) {
        self.text_selection.drag = None;
        let Some(scope) = self.selection_scope(hit) else {
            if !self.keeps_selection(hit) {
                self.clear_text_selection();
            }
            return;
        };
        let segments = self.text_segments(scope, None);
        let unit = match count {
            2 => SelectionUnit::Word,
            3.. => SelectionUnit::Paragraph,
            _ => SelectionUnit::Character,
        };
        let base = self
            .text_selection
            .selection
            .as_ref()
            .filter(|selection| extend && selection.scope == scope)
            .map(|selection| selection.anchor.clone())
            .filter(|anchor| self.locate(&segments, anchor).is_some());
        let extending = base.is_some();
        let origin = match base {
            Some(anchor) => Some((anchor.clone(), anchor)),
            None => self
                .unit_at(&segments, point, unit)
                .and_then(|(start, end)| {
                    Some((
                        self.position_at(&segments, start)?,
                        self.position_at(&segments, end)?,
                    ))
                }),
        };
        let Some(origin) = origin else {
            self.clear_text_selection();
            return;
        };
        let mut containers = Vec::new();
        let mut current = Some(hit);
        while let Some(node) = current.and_then(|id| self.node(id)) {
            containers.push(node.id);
            current = node.parent;
        }
        let (anchor, focus) = origin.clone();
        self.text_selection.drag = Some(SelectionDrag {
            active: false,
            unit: if extending {
                SelectionUnit::Character
            } else {
                unit
            },
            origin,
            pointer: point,
            containers,
            last_tick: None,
            scroll_revision: self.scroll_revision(),
        });
        if extending {
            self.extend_selection(point);
        } else {
            self.store_selection(&segments, scope, anchor, focus);
        }
    }

    /// Returns whether a press on unselectable content leaves the selection
    /// alone: controls such as a copy button, and `select-none` content.
    fn keeps_selection(&self, hit: NodeId) -> bool {
        if self
            .node(hit)
            .is_some_and(|node| node.computed_style.user_select == UserSelect::None)
        {
            return true;
        }
        let mut current = Some(hit);
        while let Some(node) = current.and_then(|id| self.node(id)) {
            if is_control(node) {
                return true;
            }
            current = node.parent;
        }
        false
    }

    fn store_selection(
        &mut self,
        segments: &[Segment],
        scope: NodeId,
        anchor: TextPosition,
        focus: TextPosition,
    ) {
        let collapsed = self.locate(segments, &anchor) == self.locate(segments, &focus);
        let was_visible = self.visible_selection().is_some();
        self.text_selection.selection = Some(StaticSelection {
            scope,
            anchor,
            focus,
            collapsed,
        });
        self.text_selection.stale = true;
        if !collapsed && !was_visible {
            self.collapse_editor_selections();
        }
        self.request_frame_internal();
    }

    /// Collapses the selections of all text fields: a tree shows one selection.
    fn collapse_editor_selections(&mut self) {
        let mut changed = Vec::new();
        for node in self.nodes.iter().flatten() {
            let Some(editor) = &node.editor else {
                continue;
            };
            let mut editor = editor.borrow_mut();
            let selection = editor.selection();
            if editor.preedit().is_none() && !selection.is_collapsed() {
                editor.set_selection(TextSelection::new(selection.focus, selection.focus));
                changed.push(node.id);
            }
        }
        for id in changed {
            self.mark_node_dirty(id, DirtyFlags::PAINT | DirtyFlags::ACCESS);
        }
    }

    /// Clears the static selection once the focused text field has its own.
    pub(crate) fn yield_selection_to_editor(&mut self) {
        if self.visible_selection().is_none() {
            return;
        }
        let editor = self
            .focus
            .focused()
            .and_then(|id| self.node(id))
            .and_then(Node::editor);
        let selects = editor.is_some_and(|editor| {
            let editor = editor.borrow();
            editor.preedit().is_none() && !editor.selection().is_collapsed()
        });
        if selects {
            self.clear_text_selection();
        }
    }

    /// Moves the free end of the selection to the text at a window point.
    fn extend_selection(&mut self, point: Point) {
        let Some((drag, selection)) = self
            .text_selection
            .drag
            .as_ref()
            .zip(self.text_selection.selection.as_ref())
        else {
            return;
        };
        let scope = selection.scope;
        let segments = self.text_segments(scope, None);
        let (Some(first), Some(last), Some((start, end))) = (
            self.locate(&segments, &drag.origin.0),
            self.locate(&segments, &drag.origin.1),
            self.unit_at(&segments, point, drag.unit),
        ) else {
            return;
        };
        let (from, to) = if end > last {
            (
                Some(drag.origin.0.clone()),
                self.position_at(&segments, end),
            )
        } else if start < first {
            (
                Some(drag.origin.1.clone()),
                self.position_at(&segments, start),
            )
        } else {
            (Some(drag.origin.0.clone()), Some(drag.origin.1.clone()))
        };
        if let Some((anchor, focus)) = from.zip(to) {
            self.store_selection(&segments, scope, anchor, focus);
        }
    }

    /// Continues a drag. `passed` tells whether the pointer left the press
    /// point far enough to mean a drag, `claimed` whether a handler drags.
    pub(crate) fn drag_static_text(&mut self, point: Point, passed: bool, claimed: bool) -> bool {
        if claimed || self.pointer_capture().is_some() {
            self.text_selection.drag = None;
            return false;
        }
        let Some(drag) = &mut self.text_selection.drag else {
            return false;
        };
        drag.pointer = point;
        drag.active |= passed;
        if !drag.active {
            return false;
        }
        self.extend_selection(point);
        self.request_frame_internal();
        true
    }

    /// Ends a press. Returns whether it was a drag, which suppresses the click.
    pub(crate) fn release_static_text(&mut self) -> bool {
        let Some(drag) = self.text_selection.drag.take() else {
            return false;
        };
        self.write_primary_selection();
        if drag.active {
            self.request_frame_internal();
        }
        drag.active
    }

    fn write_primary_selection(&self) {
        if self.text_selection.primary
            && let Some(text) = self.selected_text()
        {
            self.clipboard().write_primary(&text);
        }
    }

    /// Handles the selection shortcuts after focused handlers and overlays.
    pub(crate) fn static_text_key(&mut self, key: &KeyEvent) -> bool {
        let modifiers = key.modifiers;
        let command = if self.text_selection.command_is_meta {
            modifiers.meta && !modifiers.control && !modifiers.alt
        } else {
            modifiers.control && !modifiers.alt && !modifiers.meta
        };
        match &key.key {
            Key::Named(NamedKey::Escape) if self.visible_selection().is_some() => {
                self.clear_text_selection();
                true
            }
            Key::Named(NamedKey::Insert) if command && !self.text_selection.command_is_meta => {
                self.copy_static_text()
            }
            Key::Character(character) if command && !modifiers.shift => {
                if character.eq_ignore_ascii_case("c") {
                    self.copy_static_text()
                } else if character.eq_ignore_ascii_case("a") {
                    self.select_scope()
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    fn copy_static_text(&self) -> bool {
        let Some(text) = self.selected_text() else {
            return false;
        };
        self.clipboard().write(&text);
        true
    }

    /// Selects the whole scope around the focus or the current selection.
    fn select_scope(&mut self) -> bool {
        let focused = self.focus.focused();
        if focused
            .and_then(|id| self.node(id))
            .is_some_and(is_text_input)
        {
            return false;
        }
        let mut current = focused;
        let mut scope = None;
        while let Some(id) = current {
            scope = self.selection_scope(id);
            if scope.is_some() {
                break;
            }
            current = self.node(id).and_then(|node| node.parent);
        }
        let Some(scope) = scope.or_else(|| {
            let selection = self.text_selection.selection.as_ref()?;
            self.node(selection.scope).map(|node| node.id)
        }) else {
            return false;
        };
        let segments = self.text_segments(scope, None);
        let end_of = |segment: Option<&Segment>, index: usize, last: bool| match segment? {
            Segment::Leaf(leaf) => {
                let offset = if last { leaf.end() } else { leaf.start() };
                self.position_at(&segments, TextKey::in_leaf(index, offset))
            }
            Segment::Gap { list, rows } => {
                let row = if last { rows.end - 1 } else { rows.start };
                let (edge, split) = if last {
                    (usize::MAX, RowSplit::End)
                } else {
                    (0, RowSplit::Start)
                };
                Some(TextPosition {
                    leaf: None,
                    row: Some(RowPosition {
                        list: *list,
                        key: self.text_selection.rows.get(list)?.key(row)?,
                        ordinal: edge,
                        offset: edge,
                        split,
                    }),
                })
            }
        };
        let last = segments.len().saturating_sub(1);
        let Some((anchor, focus)) =
            end_of(segments.first(), 0, false).zip(end_of(segments.last(), last, true))
        else {
            return false;
        };
        self.text_selection.drag = None;
        self.store_selection(&segments, scope, anchor, focus);
        self.write_primary_selection();
        true
    }

    /// Scrolls while a drag is past the edge of a scroll container. Returns
    /// when the next step is due.
    pub(crate) fn step_selection_scroll(&mut self, now: Instant) -> Option<Instant> {
        let drag = self
            .text_selection
            .drag
            .as_ref()
            .filter(|drag| drag.active && self.pointer_capture().is_none())?;
        let steps: Vec<(NodeId, Point)> = [ScrollAxis::Vertical, ScrollAxis::Horizontal]
            .into_iter()
            .filter_map(|axis| self.edge_scroll(drag, axis))
            .collect();
        let drag = self.text_selection.drag.as_mut()?;
        if steps.is_empty() {
            drag.last_tick = None;
            return None;
        }
        if let Some(last) = drag.last_tick.replace(now) {
            let elapsed = now.saturating_duration_since(last).min(MAX_SCROLL_STEP);
            let seconds = elapsed.as_secs_f32();
            for (container, speed) in steps {
                self.scroll_node_by(container, Point::new(speed.x * seconds, speed.y * seconds));
            }
        }
        Some(now + SCROLL_TICK)
    }

    /// Returns the nearest container that the pointer is past the edge of and
    /// that can still scroll that way, with the speed per second.
    fn edge_scroll(&self, drag: &SelectionDrag, axis: ScrollAxis) -> Option<(NodeId, Point)> {
        let mut clips = FastMap::default();
        for id in drag.containers.iter().copied() {
            if !self.node_can_scroll(id, axis) || !self.scroll_allowed_for(Some(id)) {
                continue;
            }
            let Some(view) = self.window_clip(Some(id), &mut clips) else {
                continue;
            };
            let offset = self.scroll_offset(id);
            let content = self.scroll_content_size(id);
            let viewport = self.scroll_viewport_size(id);
            let (pointer, start, end, offset, max) = match axis {
                ScrollAxis::Vertical => (
                    drag.pointer.y,
                    view.top(),
                    view.bottom(),
                    offset.y,
                    content.height - viewport.height,
                ),
                ScrollAxis::Horizontal => {
                    // Text above or below a wide block must not scroll it.
                    if drag.pointer.y < view.top() || drag.pointer.y > view.bottom() {
                        continue;
                    }
                    (
                        drag.pointer.x,
                        view.left(),
                        view.right(),
                        offset.x,
                        content.width - viewport.width,
                    )
                }
            };
            // At the screen edge the pointer cannot get past the container, so
            // its outermost pixel counts as well.
            let speed = |distance: f32| {
                (MIN_SCROLL_SPEED + distance.max(0.0) * SCROLL_SPEED_PER_PIXEL)
                    .min(MAX_SCROLL_SPEED)
            };
            let speed = if pointer <= start && offset > 0.0 {
                -speed(start - pointer)
            } else if pointer >= end - 1.0 && offset < max {
                speed(pointer - end)
            } else {
                continue;
            };
            return Some((
                id,
                match axis {
                    ScrollAxis::Vertical => Point::new(0.0, speed),
                    ScrollAxis::Horizontal => Point::new(speed, 0.0),
                },
            ));
        }
        None
    }

    /// Follows scrolled text under a resting pointer and publishes the text.
    pub(crate) fn finish_selection_frame(&mut self) {
        let revision = self.scroll_revision();
        if let Some(drag) = &mut self.text_selection.drag
            && drag.active
            && drag.scroll_revision != revision
        {
            drag.scroll_revision = revision;
            let pointer = drag.pointer;
            self.extend_selection(pointer);
        }
        let (published, requested) = {
            let shared = self.shared.borrow();
            (shared.selected_text_signal, shared.selected_text_requested)
        };
        if !self.text_selection.stale && !requested {
            return;
        }
        self.shared.borrow_mut().selected_text_requested = false;
        if let Some(published) = published {
            let text = self.selected_text();
            if published.with_untracked(|old| *old != text) {
                published.set(text);
            }
        }
        self.text_selection.stale = false;
    }

    /// Returns whether the pointer over a node shows the text cursor.
    pub(crate) fn shows_text_cursor(&self, hovered: Option<NodeId>) -> bool {
        if self
            .text_selection
            .drag
            .as_ref()
            .is_some_and(|drag| drag.active)
        {
            return true;
        }
        let Some(node) = hovered.and_then(|id| self.node(id)) else {
            return false;
        };
        if !matches!(
            node.computed_style.user_select,
            UserSelect::Text | UserSelect::All
        ) {
            return false;
        }
        let Some(scope) = self.selection_scope(node.id) else {
            return false;
        };
        let mut current = Some(node.id);
        while let Some(node) = current.and_then(|id| self.node(id)) {
            if node.resolved_role() == AccessRole::Link {
                return false;
            }
            if node.id == scope {
                break;
            }
            current = node.parent;
        }
        self.text_owner(node.id).is_some()
    }
}

fn push_leaf(copied: &mut CopiedText, leaf: &TextLeaf, index: usize, from: TextKey, to: TextKey) {
    let start = if index == from.segment {
        from.offset
    } else {
        0
    };
    let end = if index == to.segment {
        to.offset
    } else {
        leaf.len()
    };
    let text: String = leaf
        .selected(start, end)
        .into_iter()
        .map(|range| &leaf.layout.text()[range])
        .collect();
    copied.push(&text, leaf.verbatim);
}

/// Computes the highlighted ranges of a root after layout and marks the text
/// whose highlight changed for painting.
pub(crate) fn sync_selection(
    tree: &mut UiTree,
    state: &mut RootState,
    root: NodeId,
    layout_changed: bool,
) {
    if tree.text_selection.selection.is_none() && state.highlights.is_empty() {
        return;
    }
    // A collapsed selection publishes no highlights, so rebuilding the
    // scope's segments only pays off after a change. Every store or clear
    // marks the selection stale and a layout run refreshes the stored ends,
    // so while none of that happened the rebuild would reproduce the same
    // state; skip it. Shift+click, drag and keyboard extension locate the
    // stored ends in freshly built segments themselves.
    if let Some(selection) = &tree.text_selection.selection
        && selection.collapsed
        && !tree.text_selection.stale
        && !layout_changed
        && state.highlights.is_empty()
        && tree.node(selection.scope).is_some()
        && !tree.is_gone(&selection.anchor)
        && !tree.is_gone(&selection.focus)
        && tree.root_ancestor(selection.scope) == root
    {
        return;
    }
    let mut highlights = FastMap::default();
    if let Some(mut selection) = tree.text_selection.selection.take() {
        let alive = tree.node(selection.scope).is_some()
            && !tree.is_gone(&selection.anchor)
            && !tree.is_gone(&selection.focus);
        if alive && tree.root_ancestor(selection.scope) == root {
            let segments = tree.text_segments(selection.scope, Some(state));
            if let Some((anchor, focus)) = tree
                .locate(&segments, &selection.anchor)
                .zip(tree.locate(&segments, &selection.focus))
            {
                tree.refresh_position(&segments, anchor, &mut selection.anchor);
                tree.refresh_position(&segments, focus, &mut selection.focus);
                selection.collapsed = anchor == focus;
                let (from, to) = (anchor.min(focus), anchor.max(focus));
                for (index, segment) in segments
                    .iter()
                    .enumerate()
                    .take(to.segment + 1)
                    .skip(from.segment)
                {
                    let Segment::Leaf(leaf) = segment else {
                        continue;
                    };
                    let start = if index == from.segment {
                        from.offset
                    } else {
                        0
                    };
                    let end = if index == to.segment {
                        to.offset
                    } else {
                        leaf.len()
                    };
                    let ranges = leaf.selected(start, end);
                    if !ranges.is_empty() {
                        highlights.insert(leaf.owner, ranges);
                    }
                }
            }
            tree.text_selection.stale |= layout_changed;
        }
        if alive {
            tree.text_selection.selection = Some(selection);
        } else {
            tree.text_selection.drag = None;
            tree.text_selection.stale = true;
        }
    }
    let changed: Vec<NodeId> = highlights
        .iter()
        .filter(|(id, ranges)| state.highlights.get(id) != Some(ranges))
        .map(|(id, _)| *id)
        .chain(
            state
                .highlights
                .keys()
                .filter(|id| !highlights.contains_key(id))
                .copied(),
        )
        .collect();
    for id in changed {
        tree.mark_node_dirty(id, DirtyFlags::PAINT);
    }
    state.highlights = highlights;
}

impl TreeHandle {
    /// Returns a reactive signal of the selected static text, `None` without a
    /// selection.
    ///
    /// The signal updates after the frame that shows the change. It is created
    /// on first use; without it the tree never builds the text in advance. Use
    /// [`UiTree::selected_text`] for a single read with access to the tree.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// assert_eq!(tree.handle().selected_text().get(), None);
    /// ```
    pub fn selected_text(&self) -> Signal<Option<String>> {
        let Some(shared) = self.shared.upgrade() else {
            return signal(None);
        };
        let mut state = shared.borrow_mut();
        if let Some(existing) = state.selected_text_signal {
            return existing;
        }
        let created = match &state.owner {
            Some(owner) => owner.with(|| signal(None)),
            None => signal(None),
        };
        state.selected_text_signal = Some(created);
        state.selected_text_requested = true;
        drop(state);
        self.request_frame();
        created
    }

    /// Clears the static text selection at the next frame or at the end of the
    /// current event.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// tree.handle().clear_text_selection();
    /// ```
    pub fn clear_text_selection(&self) {
        if let Some(shared) = self.shared.upgrade() {
            shared.borrow_mut().clear_text_selection = true;
            self.request_frame();
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Segment list rebuilds in `text_segments`; tests use the counter to
    /// prove a collapsed selection does not rebuild its scope in every
    /// working frame.
    pub(crate) static SEGMENT_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::{InputEvent, KeyState, Modifiers, MouseButton, PointerEvent, PointerPhase};
    use crate::geom::Size;
    use crate::pipeline::FrameServices;
    use crate::scene::GlyphRun;
    use crate::traits::{
        Affinity, FontId, GlyphBitmap, GlyphRasterRequest, LayoutEngine, LayoutId, LayoutOutput,
        LineMetrics, MeasureInput, NodeLayout, ParagraphStyle, TextEditor, TextError, TextHit,
        TextSpan, TextSystem,
    };
    use crate::view::{div, text};
    use rui_style::{Theme, parse_class};

    /// One line of text with 10 px per byte and 20 px of height.
    struct Line(String);

    impl TextLayout for Line {
        fn size(&self) -> Size {
            Size::new(self.0.len() as f32 * 10.0, 20.0)
        }
        fn lines(&self) -> &[LineMetrics] {
            &[]
        }
        fn glyph_runs(&self) -> Vec<GlyphRun> {
            Vec::new()
        }
        fn hit_test(&self, point: Point) -> Option<TextHit> {
            Some(TextHit {
                byte_index: ((point.x / 10.0).round().max(0.0) as usize).min(self.0.len()),
                affinity: Affinity::Downstream,
                line: 0,
            })
        }
        fn caret_rect(&self, _byte_index: usize, _affinity: Affinity) -> Option<Rect> {
            None
        }
        fn selection_rects(&self, range: Range<usize>) -> Vec<Rect> {
            let width = range.len() as f32 * 10.0;
            vec![Rect::new(range.start as f32 * 10.0, 0.0, width, 20.0)]
        }
        fn text(&self) -> &str {
            &self.0
        }
    }

    struct Lines;

    impl TextSystem for Lines {
        fn register_font(&mut self, _name: &str, _data: Vec<u8>) -> Result<FontId, TextError> {
            Ok(FontId(0))
        }
        fn layout(
            &mut self,
            spans: &[TextSpan],
            _paragraph: &ParagraphStyle,
            _max_width: Option<f32>,
            _scale: f32,
        ) -> Result<Rc<dyn TextLayout>, TextError> {
            Ok(Rc::new(Line(
                spans.iter().map(|span| span.text.as_str()).collect(),
            )))
        }
        fn rasterize_glyph(&mut self, _request: &GlyphRasterRequest<'_>) -> Option<GlyphBitmap> {
            None
        }
        fn create_editor(&mut self) -> Box<dyn TextEditor> {
            unimplemented!("the tests use no editor")
        }
    }

    /// Stacks the children of the root in rows of 20 px.
    #[derive(Default)]
    struct Rows {
        next: u64,
        children: FastMap<LayoutId, Vec<LayoutId>>,
    }

    impl LayoutEngine for Rows {
        fn create_node(&mut self, _style: &ComputedStyle) -> LayoutId {
            self.next += 1;
            LayoutId(self.next)
        }
        fn update_node(&mut self, _id: LayoutId, _style: &ComputedStyle) {}
        fn remove_node(&mut self, _id: LayoutId) {}
        fn set_children(&mut self, parent: LayoutId, children: &[LayoutId]) {
            self.children.insert(parent, children.to_vec());
        }
        fn mark_dirty(&mut self, _id: LayoutId) {}
        fn mark_measured(&mut self, _id: LayoutId, _measured: bool) {}
        fn compute(
            &mut self,
            root: LayoutId,
            available: Size,
            _scale: f32,
            _measure: &mut dyn FnMut(MeasureInput) -> Size,
        ) -> LayoutOutput {
            let mut output = LayoutOutput::new(available);
            output.insert(
                root,
                NodeLayout::new(Rect::from_origin_size(Point::ZERO, available)),
            );
            for (row, child) in self.children.get(&root).into_iter().flatten().enumerate() {
                let rect = Rect::new(0.0, row as f32 * 20.0, available.width, 20.0);
                output.insert(*child, NodeLayout::new(rect));
            }
            output
        }
    }

    fn selectable(lines: &[&str]) -> UiTree {
        let class = parse_class("select-text", &Theme::default()).expect("class");
        let mut tree = UiTree::new();
        tree.mount_view(
            div()
                .class(class)
                .children(lines.iter().map(|line| text(line.to_string()))),
        );
        frame(&mut tree);
        tree
    }

    fn frame(tree: &mut UiTree) {
        let mut layout = Rows::default();
        let mut text = Lines;
        tree.frame(
            &mut FrameServices::new(&mut layout, &mut text),
            Size::new(400.0, 400.0),
            1.0,
            Instant::now(),
        );
    }

    fn pointer(tree: &mut UiTree, phase: PointerPhase, x: f32, y: f32) {
        let mut event = PointerEvent::new(phase, Point::new(x, y));
        event.button = Some(MouseButton::Left);
        event.buttons.left = matches!(phase, PointerPhase::Down | PointerPhase::Move);
        tree.handle_event(InputEvent::Pointer(event));
    }

    fn press_key(tree: &mut UiTree, key: Key, modifiers: Modifiers) -> bool {
        tree.handle_event(InputEvent::Key(KeyEvent {
            key: key.clone(),
            physical_key: key,
            key_without_modifiers: Key::Unidentified,
            state: KeyState::Pressed,
            modifiers,
            text: None,
            repeat: false,
            is_composing: false,
        }))
    }

    fn at(before: &str, after: &str) -> RowSplit {
        RowSplit::At {
            before: before.into(),
            after: after.into(),
        }
    }

    #[test]
    fn primary_selection_is_written_on_release_only() {
        let mut tree = selectable(&["Hello world"]);
        tree.text_selection.primary = true;
        pointer(&mut tree, PointerPhase::Down, 0.0, 10.0);
        pointer(&mut tree, PointerPhase::Move, 50.0, 10.0);
        assert_eq!(tree.selected_text().as_deref(), Some("Hello"));
        assert_eq!(tree.clipboard().read_primary(), None);
        pointer(&mut tree, PointerPhase::Up, 50.0, 10.0);
        assert_eq!(tree.clipboard().read_primary().as_deref(), Some("Hello"));
        assert_eq!(tree.clipboard().read(), None);

        tree.text_selection.primary = false;
        pointer(&mut tree, PointerPhase::Down, 0.0, 10.0);
        pointer(&mut tree, PointerPhase::Move, 110.0, 10.0);
        pointer(&mut tree, PointerPhase::Up, 110.0, 10.0);
        assert_eq!(tree.clipboard().read_primary().as_deref(), Some("Hello"));
    }

    #[test]
    fn shortcuts_use_the_platform_modifier() {
        let meta = Modifiers::new(false, false, false, true);
        let control = Modifiers::new(false, true, false, false);
        for (command_is_meta, right, wrong) in [(true, meta, control), (false, control, meta)] {
            let mut tree = selectable(&["One", "Two"]);
            tree.text_selection.command_is_meta = command_is_meta;
            pointer(&mut tree, PointerPhase::Down, 0.0, 10.0);
            pointer(&mut tree, PointerPhase::Up, 0.0, 10.0);
            let key = |name: &str| Key::Character(name.into());
            assert!(!press_key(&mut tree, key("a"), wrong));
            assert!(press_key(&mut tree, key("a"), right));
            assert_eq!(tree.selected_text().as_deref(), Some("One\nTwo"));
            assert!(!press_key(&mut tree, key("c"), wrong));
            assert!(press_key(&mut tree, key("c"), right));
            assert_eq!(tree.clipboard().read().as_deref(), Some("One\nTwo"));
            // Control+Insert copies where Control is the modifier.
            let insert = Key::Named(NamedKey::Insert);
            assert_eq!(press_key(&mut tree, insert, control), !command_is_meta);
        }
    }

    #[test]
    fn losing_the_window_focus_or_the_pointer_ends_the_drag() {
        let mut tree = selectable(&["Hello world"]);
        pointer(&mut tree, PointerPhase::Down, 0.0, 10.0);
        pointer(&mut tree, PointerPhase::Move, 50.0, 10.0);
        tree.handle_event(InputEvent::Window(crate::events::WindowEvent::Focused(
            false,
        )));
        pointer(&mut tree, PointerPhase::Move, 90.0, 10.0);
        assert_eq!(
            tree.selected_text().as_deref(),
            Some("Hello wor"),
            "a real drag continues while the window is unfocused"
        );
        tree.handle_event(InputEvent::Window(crate::events::WindowEvent::Focused(
            true,
        )));
        let mut released = PointerEvent::new(PointerPhase::Move, Point::new(120.0, 10.0));
        released.button = Some(MouseButton::Left);
        tree.handle_event(InputEvent::Pointer(released));
        assert_eq!(
            tree.selected_text().as_deref(),
            Some("Hello wor"),
            "a buttonless mouse move ends the drag before extending it"
        );

        let mut tree = selectable(&["Hello world"]);
        pointer(&mut tree, PointerPhase::Down, 0.0, 10.0);
        pointer(&mut tree, PointerPhase::Move, 50.0, 10.0);
        pointer(&mut tree, PointerPhase::Cancel, 50.0, 10.0);
        pointer(&mut tree, PointerPhase::Move, 90.0, 10.0);
        assert_eq!(tree.selected_text().as_deref(), Some("Hello"));
    }

    #[test]
    fn removing_the_scope_clears_the_selection() {
        let mut tree = selectable(&["Hello"]);
        pointer(&mut tree, PointerPhase::Down, 0.0, 10.0);
        pointer(&mut tree, PointerPhase::Move, 50.0, 10.0);
        let root = tree
            .text_selection
            .selection
            .as_ref()
            .expect("selection")
            .scope;
        tree.remove_subtree(root);
        assert_eq!(tree.selected_text(), None);
        pointer(&mut tree, PointerPhase::Move, 20.0, 10.0);
        pointer(&mut tree, PointerPhase::Up, 20.0, 10.0);
        assert_eq!(tree.selected_text(), None);
        assert!(!press_key(
            &mut tree,
            Key::Named(NamedKey::Escape),
            Modifiers::NONE
        ));
    }

    #[test]
    fn copied_blocks_are_separated_once() {
        let mut copied = CopiedText::default();
        for (piece, verbatim) in [("one", false), ("", false), ("two\n", true), ("", true)] {
            copied.push(piece, verbatim);
        }
        copied.push("three", false);
        assert_eq!(copied.text, "one\ntwo\n\nthree");
    }

    #[test]
    fn row_part_splits_supplied_text() {
        let text = || String::from("first\nsecond");
        assert_eq!(row_part(text(), None, None), "first\nsecond");
        let middle = at("first\nse", "cond");
        assert_eq!(row_part(text(), Some(&middle), None), "cond");
        assert_eq!(row_part(text(), None, Some(&middle)), "first\nse");
        let start = at("fir", "st\nsecond");
        assert_eq!(row_part(text(), Some(&start), Some(&middle)), "st\nse");
        assert_eq!(
            row_part(text(), Some(&RowSplit::Start), Some(&RowSplit::End)),
            text()
        );
        assert_eq!(row_part(text(), Some(&RowSplit::End), None), "");
        assert_eq!(row_part(text(), None, Some(&RowSplit::Start)), "");
    }

    #[test]
    fn row_part_falls_back_to_rendered_text() {
        // The list supplies Markdown while the row rendered plain text.
        let text = || String::from("**bold** text");
        let split = at("bold", " text");
        assert_eq!(row_part(text(), Some(&split), None), " text");
        assert_eq!(row_part(text(), None, Some(&split)), "bold");
        let whole = at("bold text", "");
        assert_eq!(row_part(text(), None, Some(&whole)), "**bold** text");
    }

    #[test]
    fn collapsed_selection_skips_segment_rebuilds_until_something_changes() {
        let class = parse_class("select-text", &Theme::default()).expect("class");
        let content = signal(String::from("Hello world"));
        let mut tree = UiTree::new();
        let root = tree.mount_view(div().class(class).children([
            text(move || content.get()),
            text(String::from("Second line")),
        ]));
        let mut layout = Rows::default();
        let mut text_system = Lines;
        // Frames with persistent services, returning the segment rebuilds of
        // the frame.
        let mut frame = |tree: &mut UiTree| {
            let before = SEGMENT_BUILDS.with(std::cell::Cell::get);
            tree.frame(
                &mut FrameServices::new(&mut layout, &mut text_system),
                Size::new(400.0, 400.0),
                1.0,
                Instant::now(),
            );
            SEGMENT_BUILDS.with(std::cell::Cell::get) - before
        };
        frame(&mut tree);
        // A single click stores a collapsed selection at byte 5.
        pointer(&mut tree, PointerPhase::Down, 50.0, 10.0);
        pointer(&mut tree, PointerPhase::Up, 50.0, 10.0);
        assert!(
            frame(&mut tree) >= 1,
            "the frame after the click syncs the stored ends once"
        );
        // A working frame that changes neither text nor selection must not
        // rebuild the scope's segments for the collapsed selection.
        tree.mark_node_dirty(root, DirtyFlags::PAINT);
        assert_eq!(
            frame(&mut tree),
            0,
            "a collapsed selection skips the segment rebuild in a working frame"
        );
        // A text change refreshes the stored ends in the next frame.
        content.set(String::from("Hello brave world"));
        assert!(
            frame(&mut tree) >= 1,
            "a text change rebuilds the segments once"
        );
        // Shift+click still extends the collapsed selection from its stored
        // end after the text changed.
        let mut event = PointerEvent::new(PointerPhase::Down, Point::new(120.0, 10.0));
        event.button = Some(MouseButton::Left);
        event.buttons.left = true;
        event.modifiers = Modifiers::new(true, false, false, false);
        tree.handle_event(InputEvent::Pointer(event));
        pointer(&mut tree, PointerPhase::Up, 120.0, 10.0);
        assert_eq!(tree.selected_text().as_deref(), Some(" brave "));
    }
}
