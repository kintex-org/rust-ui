//! VirtualList primitive: reactive windowed rendering for long lists.
//!
//! - Role: `list` (or `listbox` when set via the `role` builder method)
//! - Keyboard: arrows, page up/down, home/end scroll the container
//! - Windowed rendering: only visible rows plus overscan are mounted
//! - Reactive: the window follows scroll offset, viewport size, and item
//!   changes within a single frame (via the layout loop in `frame_root_inner`)
//!
//! Two sizing modes are supported:
//!
//! - **Fixed row height**: every row has the same height. Windowing is pure
//!   arithmetic; total height is `count * row_height`.
//! - **Measured row height**: rows can differ. Heights are measured after
//!   layout via `size_signal` and cached per key; a Fenwick tree maps offsets
//!   to indices in O(log n) and applies measurements as O(log n) point
//!   updates. Heights of keys that leave the items list are dropped, so a key
//!   that returns starts at the estimate until measured again. All
//!   measurements of one layout pass are applied together.
//!
//! Rows carry `aria-posinset` (1-based) and `aria-setsize` (total count) so
//! assistive technology announces position and total even though only a
//! window of rows is mounted.
//!
//! # Mounted window and focus protection
//!
//! The mounted set is the visible range plus `overscan` rows on each side,
//! plus at most the focused row as one separate entry. Entries stay sorted by
//! item index, so document order (Tab order and screen readers) matches the
//! logical list order. Focus on the row or any nested element protects that
//! row: it keeps its `NodeId` and row state while it lies outside the window
//! and when it scrolls back in. Protection is derived from the tree's focused
//! node and its ancestors (`TreeHandle::focused_node` /
//! `TreeHandle::is_focused_within`), so controls mounted later inside the row
//! are covered too and moving focus between two controls of the same row
//! never unmounts the row.
//!
//! # Item changes, row state, and the `index` argument
//!
//! Rows are reconciled by key. A plain scroll never calls the row builder and
//! never rebuilds row content. [`crate::virtual_list::VirtualList::new`] takes
//! a plain `Fn(&T, usize) -> V` builder and rebuilds mounted row content
//! whenever the items list changes, so row-local state resets and `T` needs no
//! `PartialEq` bound. [`crate::virtual_list::VirtualList::reactive`] takes a
//! builder receiving [`crate::virtual_list::RowState`]
//! with reactive `item` and `index` signals; the builder runs once per
//! mounted key and only bindings reading the changed value update. Row-local
//! state, `TextInput` content and caret, `NodeId`, and focus survive item
//! changes while the key exists. Whenever the items list changes, the list
//! rebuilds an item snapshot (O(n)); newly mounted rows get the current index
//! as well.
//!
//! # Anchoring
//!
//! Both modes use the same keyed anchor: the key of the first visible row and
//! its inner offset below the viewport top are preserved when items change or
//! measured heights change. If that key no longer exists, the nearest
//! surviving row in the old order is used (the following row wins ties with
//! the preceding row). Because the anchor is recomputed from row spans, height
//! changes that cancel out in total height are still detected. At offset zero
//! the top stays pinned unless the list is in follow mode; otherwise the
//! corrected offset is clamped to the new scroll range.
//! [`crate::virtual_list::VirtualList::keep_offset`] turns the anchor off for
//! item changes, for lists that reorder their rows in place.
//!
//! A correction that needs the new content size (for example after rows were
//! prepended near the end) is applied after the layout of the same frame, so
//! it is not clamped to the old scroll range.
//!
//! # Following the end
//!
//! With [`crate::virtual_list::VirtualList::follow_end`] the list stays at the
//! end while content grows. While following, the end of the content replaces
//! the keyed anchor: after every layout pass the offset is set to the end of
//! the scroll range, before the frame is painted.
//!
//! Every scroll that the list did not request itself counts as a user scroll:
//! wheel, trackpad, keyboard, focus moving to another row, and
//! `TreeHandle::scroll_to` from a scrollbar or other code. Moving up by any
//! distance releases the list. Moving down to within
//! [`crate::virtual_list::FOLLOW_END_THRESHOLD`] of the end engages it again.
//! Offsets that only shrink because the scroll range shrank are not user
//! scrolls. A released list whose range shrinks so far that it rests exactly
//! at the end (including content that fits the viewport) follows again,
//! because no scroll gesture could get it there.
//!
//! # Text selection
//!
//! With `select-text` on the list or an ancestor, text can be selected across
//! rows. The selection names its end rows by key, so it stays in place when a
//! row is recycled and mounted again. Copied text includes rows that are not
//! mounted only when [`crate::virtual_list::VirtualList::copy_text`] supplies
//! their text; otherwise they are skipped. In a list nested inside a row of
//! another list, only mounted rows count.
//!
//! # Scroll cost
//!
//! A scroll step with unchanged items is independent of the item count: no
//! full item clone, no scan over all keys, and no height-map clone. Windowing
//! reads the cached snapshot and height index (O(1) arithmetic in fixed mode,
//! O(log n) prefix/offset lookup in measured mode). O(n) work happens only when
//! the items list changes. If the keys and their order are unchanged, for
//! example when the last message of a chat grows, that work is cloning the
//! items and comparing the keys; the key map and height index are kept.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;

use rui_core::access::AccessRole;
use rui_core::geom::Point;
use rui_core::reactive::{IntoProp, Memo, Prop, Signal, effect, memo, on_cleanup, signal};
use rui_core::scroll::ScrollMetrics;
use rui_core::text_selection::TextRows;
use rui_core::tree::{BuildCx, NodeId, TreeHandle};
use rui_core::view::{AnyView, For, NodeRef, SourceLocation, View, component, div};
use rui_style::{Class, InlineStyle, Length, Position, Prop as StyleProp};

/// Sizing mode for virtual list rows.
///
/// # Example
///
/// ```rust
/// use rui_primitives::virtual_list::RowHeightMode;
///
/// let fixed = RowHeightMode::Fixed(32.0);
/// let measured = RowHeightMode::Measured { estimated: 32.0 };
/// assert_ne!(fixed, measured);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RowHeightMode {
    /// All rows have the same height in logical pixels.
    Fixed(f32),
    /// Rows are measured after layout; `estimated` is used before measurement.
    Measured {
        /// Estimated row height used before actual measurement.
        estimated: f32,
    },
}

/// Prefix-sum index over row heights for windowing calculations.
///
/// Maps a scroll offset to a row index and vice versa in O(log n) time.
///
/// # Example
///
/// ```rust
/// use rui_primitives::virtual_list::RowHeightIndex;
///
/// let index = RowHeightIndex::from_heights(&[10.0, 20.0, 30.0]);
/// assert_eq!(index.total_height(), 60.0);
/// assert_eq!(index.offset_of(1), 10.0);
/// assert_eq!(index.index_at_offset(15.0), 1);
/// ```
#[derive(Clone, Debug, Default)]
pub struct RowHeightIndex {
    /// Prefix sums: `offsets[i]` is the y-offset of row `i`.
    offsets: Vec<f32>,
    /// Total content height.
    total: f32,
}

impl RowHeightIndex {
    /// Builds the index from a slice of row heights.
    pub fn from_heights(heights: &[f32]) -> Self {
        let mut offsets = Vec::with_capacity(heights.len() + 1);
        offsets.push(0.0);
        let mut total = 0.0_f32;
        for &h in heights {
            total += h;
            offsets.push(total);
        }
        Self { offsets, total }
    }

    /// Builds a uniform index for fixed-height mode.
    pub fn uniform(count: usize, row_height: f32) -> Self {
        let mut offsets = Vec::with_capacity(count + 1);
        for i in 0..=count {
            offsets.push(i as f32 * row_height);
        }
        Self {
            total: count as f32 * row_height,
            offsets,
        }
    }

    /// Total content height.
    pub fn total_height(&self) -> f32 {
        self.total
    }

    /// Number of rows in the index.
    pub fn len(&self) -> usize {
        self.offsets.len().saturating_sub(1)
    }

    /// Returns whether the index is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Y-offset of the start of row `index`.
    pub fn offset_of(&self, index: usize) -> f32 {
        self.offsets.get(index).copied().unwrap_or(self.total)
    }

    /// Height of row `index`.
    pub fn height_of(&self, index: usize) -> f32 {
        if index >= self.len() {
            return 0.0;
        }
        self.offsets[index + 1] - self.offsets[index]
    }

    /// Finds the row index containing the given y-offset.
    pub fn index_at_offset(&self, offset: f32) -> usize {
        if self.is_empty() || offset <= 0.0 {
            return 0;
        }
        if offset >= self.total {
            return self.len().saturating_sub(1);
        }
        let mut lo = 0_usize;
        let mut hi = self.len();
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if self.offsets[mid] <= offset {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        lo.min(self.len().saturating_sub(1))
    }

    /// Computes the visible row range `[start, end)` for a scroll offset and
    /// viewport height, expanded by `overscan` rows on each side.
    pub fn visible_range(
        &self,
        scroll_offset: f32,
        viewport_height: f32,
        overscan: usize,
    ) -> (usize, usize) {
        if self.is_empty() {
            return (0, 0);
        }
        let first_visible = self.index_at_offset(scroll_offset);
        let last_visible = self.index_at_offset(scroll_offset + viewport_height);
        let start = first_visible.saturating_sub(overscan);
        let end = (last_visible + overscan + 1).min(self.len());
        (start, end)
    }
}

/// Uniform row-height index: O(1) arithmetic without per-row allocation.
#[derive(Clone, Copy, Debug, PartialEq)]
struct UniformIndex {
    count: usize,
    row_height: f64,
}

impl UniformIndex {
    fn new(count: usize, row_height: f64) -> Self {
        Self {
            count,
            row_height: row_height.max(f64::EPSILON),
        }
    }

    fn total_height(&self) -> f64 {
        self.count as f64 * self.row_height
    }

    fn offset_of(&self, index: usize) -> f64 {
        index as f64 * self.row_height
    }

    fn height_of(&self, _index: usize) -> f64 {
        self.row_height
    }

    fn index_at_offset(&self, offset: f64) -> usize {
        if self.count == 0 || offset <= 0.0 {
            return 0;
        }
        let idx = (offset / self.row_height).floor() as usize;
        idx.min(self.count.saturating_sub(1))
    }

    fn visible_range(&self, offset: f64, viewport: f64, overscan: usize) -> (usize, usize) {
        if self.count == 0 {
            return (0, 0);
        }
        let first = self.index_at_offset(offset);
        let last = self.index_at_offset(offset + viewport);
        let start = first.saturating_sub(overscan);
        let end = (last + overscan + 1).min(self.count);
        (start, end)
    }
}

/// Fenwick tree (binary indexed tree) over f64 row heights.
///
/// Supports O(log n) point updates, prefix sums, and offset-to-index lookup.
#[derive(Clone, Debug, Default, PartialEq)]
struct FenwickIndex {
    /// 1-based Fenwick tree storage.
    tree: Vec<f64>,
    /// Per-row heights (0-based).
    heights: Vec<f64>,
}

impl FenwickIndex {
    fn from_heights(heights: &[f64]) -> Self {
        let n = heights.len();
        let mut tree = vec![0.0; n + 1];
        for (i, &h) in heights.iter().enumerate() {
            let idx = i + 1;
            tree[idx] += h;
            let parent = idx + idx.isolate_lowest_one();
            if parent <= n {
                tree[parent] += tree[idx];
            }
        }
        Self {
            tree,
            heights: heights.to_vec(),
        }
    }

    fn len(&self) -> usize {
        self.heights.len()
    }

    fn is_empty(&self) -> bool {
        self.heights.is_empty()
    }

    fn total_height(&self) -> f64 {
        self.prefix_sum(self.heights.len())
    }

    fn prefix_sum(&self, index: usize) -> f64 {
        let mut sum = 0.0;
        let mut i = index;
        while i > 0 {
            sum += self.tree[i];
            i -= i.isolate_lowest_one();
        }
        sum
    }

    fn offset_of(&self, index: usize) -> f64 {
        self.prefix_sum(index)
    }

    fn height_of(&self, index: usize) -> f64 {
        self.heights.get(index).copied().unwrap_or(0.0)
    }

    /// Updates a single row height in O(log n) time.
    fn set_height(&mut self, index: usize, height: f64) {
        let Some(slot) = self.heights.get_mut(index) else {
            return;
        };
        let old = *slot;
        if old == height {
            return;
        }
        *slot = height;
        let delta = height - old;
        let mut tree_index = index + 1;
        while tree_index < self.tree.len() {
            self.tree[tree_index] += delta;
            tree_index += tree_index.isolate_lowest_one();
        }
    }

    fn index_at_offset(&self, offset: f64) -> usize {
        if self.is_empty() || offset <= 0.0 {
            return 0;
        }
        let total = self.total_height();
        if offset >= total {
            return self.len().saturating_sub(1);
        }
        let mut idx = 0_usize;
        let mut sum = 0.0_f64;
        let mut bit = self.tree.len().next_power_of_two() >> 1;
        while bit > 0 {
            let next = idx + bit;
            if next < self.tree.len() && sum + self.tree[next] <= offset {
                sum += self.tree[next];
                idx = next;
            }
            bit >>= 1;
        }
        idx.min(self.len().saturating_sub(1))
    }

    fn visible_range(&self, offset: f64, viewport: f64, overscan: usize) -> (usize, usize) {
        if self.is_empty() {
            return (0, 0);
        }
        let first = self.index_at_offset(offset);
        let last = self.index_at_offset(offset + viewport);
        let start = first.saturating_sub(overscan);
        let end = (last + overscan + 1).min(self.len());
        (start, end)
    }
}

/// Internal height index used by the reactive window computation.
#[derive(Clone, Debug, PartialEq)]
enum HeightIndex {
    Uniform(UniformIndex),
    Measured(FenwickIndex),
}

impl HeightIndex {
    fn total_height(&self) -> f64 {
        match self {
            Self::Uniform(u) => u.total_height(),
            Self::Measured(f) => f.total_height(),
        }
    }

    fn len(&self) -> usize {
        match self {
            Self::Uniform(u) => u.count,
            Self::Measured(f) => f.len(),
        }
    }

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn offset_of(&self, index: usize) -> f64 {
        match self {
            Self::Uniform(u) => u.offset_of(index),
            Self::Measured(f) => f.offset_of(index),
        }
    }

    fn height_of(&self, index: usize) -> f64 {
        match self {
            Self::Uniform(u) => u.height_of(index),
            Self::Measured(f) => f.height_of(index),
        }
    }

    fn index_at_offset(&self, offset: f64) -> usize {
        match self {
            Self::Uniform(u) => u.index_at_offset(offset),
            Self::Measured(f) => f.index_at_offset(offset),
        }
    }

    fn visible_range(&self, offset: f64, viewport: f64, overscan: usize) -> (usize, usize) {
        match self {
            Self::Uniform(u) => u.visible_range(offset, viewport, overscan),
            Self::Measured(f) => f.visible_range(offset, viewport, overscan),
        }
    }
}

/// Placement of a row within the virtual list.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placement {
    index: usize,
    top: f64,
    count: usize,
}

/// Scroll alignment for [`VirtualListHandle::scroll_to_index`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollAlign {
    /// Align the row's top edge with the viewport's top edge.
    Start,
    /// Center the row in the viewport.
    Center,
    /// Align the row's bottom edge with the viewport's bottom edge.
    End,
    /// Scroll the minimum amount to make the row visible.
    Nearest,
}

/// Handle for programmatic control of a [`VirtualList`].
///
/// Obtained via [`VirtualList::handle`]. Allows scrolling to a specific row
/// index with a chosen alignment.
#[derive(Clone)]
pub struct VirtualListHandle {
    container: NodeId,
    tree: TreeHandle,
    metrics: Signal<ScrollMetrics>,
    index: Rc<RefCell<HeightIndex>>,
    viewport_height: Rc<Cell<f64>>,
    follow: FollowState,
}

impl VirtualListHandle {
    /// Metrics of the container, or empty ones after the list was unmounted.
    fn current_metrics(&self) -> ScrollMetrics {
        self.metrics.try_get_untracked().unwrap_or_default()
    }

    /// Returns whether the list currently follows its end.
    ///
    /// Always `false` without [`VirtualList::follow_end`]. The signal turns
    /// `false` when the user scrolls up and `true` when they return to the end
    /// or [`VirtualListHandle::scroll_to_end`] is called.
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::cell::RefCell;
    /// use std::rc::Rc;
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{div, text};
    /// use rui_primitives::virtual_list::VirtualList;
    ///
    /// let slot = Rc::new(RefCell::new(None));
    /// let mut tree = UiTree::new();
    /// tree.mount_view(
    ///     VirtualList::new(vec![1_u32, 2], |item| *item, |item, _| {
    ///         div().child(text(item.to_string()))
    ///     })
    ///     .follow_end(true)
    ///     .handle(Rc::clone(&slot)),
    /// );
    /// let handle = slot.borrow().clone().expect("handle is set on mount");
    /// assert!(handle.following().get());
    /// ```
    pub fn following(&self) -> Signal<bool> {
        self.follow.following
    }

    /// Returns whether the viewport is within [`FOLLOW_END_THRESHOLD`] of the
    /// end of the content.
    ///
    /// Works with and without [`VirtualList::follow_end`]. An empty list and
    /// content shorter than the viewport are at the end. The signal does not
    /// flicker while a following list grows.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::{Show, View, div, text};
    /// use rui_primitives::virtual_list::VirtualListHandle;
    ///
    /// fn jump_to_latest(handle: &VirtualListHandle) -> impl View + use<> {
    ///     let at_end = handle.at_end();
    ///     Show::new(
    ///         move || !at_end.get(),
    ///         || div().child(text("Jump to latest")),
    ///         div,
    ///     )
    /// }
    /// # let _ = jump_to_latest;
    /// ```
    pub fn at_end(&self) -> Signal<bool> {
        self.follow.at_end
    }

    /// Scrolls to the end of the content and follows it again when
    /// [`VirtualList::follow_end`] is on.
    ///
    /// Rows measured on the way are taken into account, so the list ends up at
    /// the real end even when the estimated heights are off. Without
    /// `follow_end` the list scrolls to the end once.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::events::Event;
    /// use rui_core::view::{View, div, text};
    /// use rui_primitives::virtual_list::VirtualListHandle;
    ///
    /// fn jump_button(handle: VirtualListHandle) -> impl View {
    ///     div()
    ///         .child(text("Jump to latest"))
    ///         .on(Event::Click, move |_| handle.scroll_to_end())
    /// }
    /// # let _ = jump_button;
    /// ```
    pub fn scroll_to_end(&self) {
        if self.follow.enabled.get() {
            set_if_changed(self.follow.following, true);
        } else {
            self.follow.end_requested.set(true);
        }
        // The tree clamps the total height to the end of its scroll range.
        let total = self.index.borrow().total_height();
        self.follow.request(&self.tree, self.container, total);
    }

    /// Scrolls so that the row at `index` is visible with the given alignment.
    ///
    /// A target away from the end releases a list that follows its end, see
    /// [`VirtualList::follow_end`].
    pub fn scroll_to_index(&self, index: usize, align: ScrollAlign) {
        let height_index = self.index.borrow();
        if height_index.is_empty() || index >= height_index.len() {
            return;
        }
        let viewport = self.viewport_height.get();
        let row_start = height_index.offset_of(index);
        let row_height = height_index.height_of(index);
        let max_offset = (height_index.total_height() - viewport).max(0.0);
        let target = match align {
            ScrollAlign::Start => row_start,
            ScrollAlign::Center => row_start - (viewport - row_height) / 2.0,
            ScrollAlign::End => row_start + row_height - viewport,
            ScrollAlign::Nearest => {
                let current = f64::from(self.current_metrics().offset.y);
                if row_start < current {
                    row_start
                } else if row_start + row_height > current + viewport {
                    row_start + row_height - viewport
                } else {
                    current
                }
            }
        };
        let clamped = target.clamp(0.0, max_offset);
        drop(height_index);
        self.follow.end_requested.set(false);
        self.follow.jumped.set(true);
        let near_end = max_offset - clamped <= f64::from(FOLLOW_END_THRESHOLD);
        set_if_changed(self.follow.following, self.follow.enabled.get() && near_end);
        self.follow.request(&self.tree, self.container, clamped);
    }
}

/// State of following the end, shared by the list effects and its handle.
#[derive(Clone)]
struct FollowState {
    /// Whether the follow mode is switched on.
    enabled: Rc<Cell<bool>>,
    following: Signal<bool>,
    at_end: Signal<bool>,
    /// One-shot scroll to the end that waits for layout and measurements.
    end_requested: Rc<Cell<bool>>,
    /// Offset the list requested itself, until the tree acknowledges it.
    requested: Rc<Cell<Option<f32>>>,
    /// Whether that request is a jump that gives up the current anchor.
    jumped: Rc<Cell<bool>>,
}

impl FollowState {
    /// Whether the offset sticks to the end instead of the keyed anchor.
    fn pinned(&self) -> bool {
        self.following.get_untracked() || self.end_requested.get()
    }

    /// Scrolls without being mistaken for a user scroll.
    fn request(&self, tree: &TreeHandle, container: NodeId, offset: f64) {
        let offset = offset as f32;
        self.requested.set(Some(offset));
        tree.scroll_to(container, Point::new(0.0, offset));
    }
}

/// Sets a signal only when the value differs, so dependents do not rerun.
/// Does nothing once the list that owns the signal is unmounted.
fn set_if_changed(signal: Signal<bool>, value: bool) {
    if signal
        .try_get_untracked()
        .is_some_and(|current| current != value)
    {
        signal.set(value);
    }
}

/// Simple row builder callback used by [`VirtualList::new`].
type SimpleRowBuilder<T, V> = Rc<dyn Fn(&T, usize) -> V>;

/// Reactive row builder callback used by [`VirtualList::reactive`].
type ReactiveRowBuilder<T, V> = Rc<dyn Fn(RowState<T>) -> V>;

/// How a [`VirtualList`] builds row content.
enum RowKind<T, V> {
    /// Plain builder rebuilt with a fresh item and index when items change.
    Simple(SimpleRowBuilder<T, V>),
    /// Reactive builder run once per mounted key.
    Reactive {
        build: ReactiveRowBuilder<T, V>,
        items_equal: fn(&T, &T) -> bool,
    },
}

impl<T, V> Clone for RowKind<T, V> {
    fn clone(&self) -> Self {
        match self {
            Self::Simple(build) => Self::Simple(Rc::clone(build)),
            Self::Reactive { build, items_equal } => Self::Reactive {
                build: Rc::clone(build),
                items_equal: *items_equal,
            },
        }
    }
}

fn items_equal<T: PartialEq>(a: &T, b: &T) -> bool {
    a == b
}

/// One entry in the visible window, passed through the keyed [`For`].
#[derive(Clone)]
struct WindowEntry<K> {
    key: K,
}

/// Visible window as a contiguous range plus an optional focused row index.
#[derive(Clone, Copy, Debug, PartialEq)]
struct WindowRange {
    start: usize,
    end: usize,
    focused: Option<usize>,
}

/// Item list snapshot rebuilt only when the items property changes.
struct ItemSnapshot<T, K> {
    items: Vec<T>,
    keys: Rc<Vec<K>>,
    index_by_key: Rc<HashMap<K, usize>>,
}

impl<T, K> ItemSnapshot<T, K>
where
    K: Eq + Hash + Clone,
{
    fn new(items: Vec<T>, key_fn: &Rc<dyn Fn(&T) -> K>) -> Self {
        let mut keys = Vec::with_capacity(items.len());
        let mut index_by_key = HashMap::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let key = key_fn(item);
            keys.push(key.clone());
            index_by_key.entry(key).or_insert(index);
        }
        Self {
            items,
            keys: Rc::new(keys),
            index_by_key: Rc::new(index_by_key),
        }
    }

    /// Builds the snapshot that follows `self` and returns whether the keys and
    /// their order are unchanged. Unchanged keys share the key map instead of
    /// hashing every key again.
    fn next(&self, items: Vec<T>, key_fn: &Rc<dyn Fn(&T) -> K>) -> (Self, bool) {
        let same_keys = items.len() == self.keys.len()
            && items
                .iter()
                .zip(self.keys.iter())
                .all(|(item, key)| key_fn(item) == *key);
        if same_keys {
            let next = Self {
                items,
                keys: Rc::clone(&self.keys),
                index_by_key: Rc::clone(&self.index_by_key),
            };
            (next, true)
        } else {
            (Self::new(items, key_fn), false)
        }
    }
}

/// Reactive values for one mounted row, passed to the builder of
/// [`VirtualList::reactive`].
///
/// The builder runs once per mounted key. Read [`RowState::item`] and
/// [`RowState::index`] inside bindings so only bindings that read a changed
/// value update; row-local state, focus, and `TextInput` content survive
/// list changes while the key exists.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::signal;
/// use rui_core::view::{div, text};
/// use rui_primitives::virtual_list::{RowState, VirtualList};
///
/// let items = signal(vec![String::from("alpha"), String::from("beta")]);
/// let list = VirtualList::reactive(
///     items,
///     |item| item.clone(),
///     |row: RowState<String>| {
///         let item = row.item();
///         let index = row.index();
///         div().child(move || text(format!("{}: {}", index.get(), item.get())))
///     },
/// );
/// let _ = list;
/// ```
pub struct RowState<T> {
    item: Signal<T>,
    index: Signal<usize>,
}

impl<T> Clone for RowState<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for RowState<T> {}

impl<T> RowState<T> {
    /// Returns the reactive signal for this row's item.
    ///
    /// The signal changes only when the item behind this row's key changes
    /// according to `T: PartialEq` (or when the list changes under
    /// [`VirtualList::new`], which always rebuilds plain rows).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_core::view::{div, text};
    /// use rui_primitives::virtual_list::{RowState, VirtualList};
    ///
    /// let items = signal(vec![String::from("hello")]);
    /// let list = VirtualList::reactive(
    ///     items,
    ///     |item| item.clone(),
    ///     |row: RowState<String>| {
    ///         let item = row.item();
    ///         div().child(move || text(item.get()))
    ///     },
    /// );
    /// let _ = list;
    /// ```
    pub fn item(&self) -> Signal<T> {
        self.item
    }

    /// Returns the reactive signal for this row's current zero-based index.
    ///
    /// The signal changes only when items are inserted or removed before this
    /// row; plain scrolling and edits to other rows leave it untouched.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_core::view::{div, text};
    /// use rui_primitives::virtual_list::{RowState, VirtualList};
    ///
    /// let items = signal(vec![1_u32, 2, 3]);
    /// let list = VirtualList::reactive(
    ///     items,
    ///     |item| *item,
    ///     |row: RowState<u32>| {
    ///         let index = row.index();
    ///         div().child(move || text(index.get().to_string()))
    ///     },
    /// );
    /// let _ = list;
    /// ```
    pub fn index(&self) -> Signal<usize> {
        self.index
    }
}

/// One live row registered by its component owner.
struct LiveRow<T> {
    generation: u64,
    state: RowState<T>,
}

/// Distance from the end in logical pixels within which a [`VirtualList`]
/// counts as being at the end.
///
/// A user scroll down that stops within this distance engages
/// [`VirtualList::follow_end`] again, and [`VirtualListHandle::at_end`] is
/// `true` within it. Scrolling up releases the list at any distance.
///
/// # Example
///
/// ```rust
/// use rui_primitives::virtual_list::FOLLOW_END_THRESHOLD;
///
/// let (offset, max_offset) = (995.0_f32, 1000.0_f32);
/// assert!(max_offset - offset <= FOLLOW_END_THRESHOLD);
/// ```
pub const FOLLOW_END_THRESHOLD: f32 = 8.0;

/// Smallest measured height change that is applied. Below one device pixel at
/// scale 3, so a row growing by one device pixel still moves the end.
const MEASURE_EPSILON: f64 = 0.3;
const ANCHOR_EPSILON: f64 = 0.25;
/// Total height change that is certain to change the laid out content size.
const LAYOUT_EPSILON: f64 = 1.0;

/// Drops measured heights for keys that are no longer in the list.
fn prune_measured_heights<K: Eq + Hash>(
    heights: &mut HashMap<K, f64>,
    index_by_key: &HashMap<K, usize>,
) {
    heights.retain(|key, _| index_by_key.contains_key(key));
}

/// Finds the key of the row under `offset` and its inner offset.
///
/// The anchor key is the first visible row. If it no longer exists in
/// `new_index_by_key`, the nearest surviving row in the old order is used,
/// preferring the following row over the preceding row at the same distance.
/// Returns the anchor key and `offset - old_row_top`. With `pin_top` there is
/// no anchor at offset zero, so the list stays at its top.
fn find_anchor<K: Eq + Hash + Clone>(
    old_keys: &[K],
    old_index: &HeightIndex,
    offset: f64,
    new_index_by_key: &HashMap<K, usize>,
    pin_top: bool,
) -> Option<(K, f64)> {
    if (pin_top && offset <= 0.0) || old_keys.is_empty() {
        return None;
    }
    let old_len = old_keys.len().min(old_index.len());
    if old_len == 0 {
        return None;
    }
    let base = old_index.index_at_offset(offset).min(old_len - 1);
    let mut chosen = None;
    for distance in 0..old_len {
        let following = base.checked_add(distance).filter(|index| *index < old_len);
        let preceding = base.checked_sub(distance);
        if distance == 0 {
            if following.is_some_and(|index| new_index_by_key.contains_key(&old_keys[index])) {
                chosen = following;
            }
        } else {
            if following.is_some_and(|index| new_index_by_key.contains_key(&old_keys[index])) {
                chosen = following;
                break;
            }
            if preceding.is_some_and(|index| new_index_by_key.contains_key(&old_keys[index])) {
                chosen = preceding;
                break;
            }
        }
        if chosen.is_some() {
            break;
        }
    }
    let index = chosen?;
    let key = old_keys[index].clone();
    let intra = offset - old_index.offset_of(index);
    Some((key, intra))
}

/// Computes the new scroll offset for an anchor, clamping to the scroll range.
fn anchored_offset<K: Eq + Hash>(
    anchor: Option<&(K, f64)>,
    index_by_key: &HashMap<K, usize>,
    index: &HeightIndex,
    offset: f64,
    viewport: f64,
) -> f64 {
    let max_offset = (index.total_height() - viewport).max(0.0);
    let target = anchor.and_then(|(key, intra)| {
        let row = *index_by_key.get(key)?;
        if row >= index.len() {
            return None;
        }
        Some((index.offset_of(row) + intra).clamp(0.0, max_offset))
    });
    match target {
        Some(value) => value,
        None if offset <= 0.0 => 0.0,
        None => offset.clamp(0.0, max_offset),
    }
}

/// Keeps the scroll position when the layout model (items or row heights)
/// changes: at the end while following, at a keyed anchor otherwise.
struct Positioner<T, K> {
    container: NodeId,
    spacer: NodeRef,
    tree: TreeHandle,
    metrics: Signal<ScrollMetrics>,
    snapshot: Signal<Rc<ItemSnapshot<T, K>>>,
    index: Rc<RefCell<HeightIndex>>,
    measured: Rc<RefCell<HashMap<K, f64>>>,
    measured_mode: bool,
    offset_override: Signal<Option<f64>>,
    revision: Signal<u64>,
    follow: FollowState,
    /// Anchor still to be restored once the changed model is laid out.
    pending_anchor: Rc<RefCell<Option<(K, f64)>>>,
}

impl<T, K> Clone for Positioner<T, K> {
    fn clone(&self) -> Self {
        Self {
            container: self.container,
            spacer: self.spacer.clone(),
            tree: self.tree.clone(),
            metrics: self.metrics,
            snapshot: self.snapshot,
            index: Rc::clone(&self.index),
            measured: Rc::clone(&self.measured),
            measured_mode: self.measured_mode,
            offset_override: self.offset_override,
            revision: self.revision,
            follow: self.follow.clone(),
            pending_anchor: Rc::clone(&self.pending_anchor),
        }
    }
}

impl<T: 'static, K: Eq + Hash + Clone + 'static> Positioner<T, K> {
    fn offset(&self) -> f64 {
        self.offset_override
            .get_untracked()
            .unwrap_or_else(|| f64::from(self.metrics.get_untracked().offset.y))
    }

    fn total_height(&self) -> f64 {
        self.index.borrow().total_height()
    }

    /// Anchor to keep across a model change. Call before changing the index.
    fn anchor(&self, next_index_by_key: &HashMap<K, usize>) -> Option<(K, f64)> {
        if self.follow.pinned() {
            return None;
        }
        let pending = self.pending_anchor.borrow().clone();
        if let Some(anchor) = pending.filter(|(key, _)| next_index_by_key.contains_key(key)) {
            return Some(anchor);
        }
        let snapshot = self.snapshot.get_untracked();
        find_anchor(
            &snapshot.keys,
            &self.index.borrow(),
            self.offset(),
            next_index_by_key,
            // A chat loads older rows above its top, so it keeps its place.
            !self.follow.enabled.get(),
        )
    }

    /// Restores the position after the index changed. The snapshot signal must
    /// already hold the new items.
    fn model_changed(&self, anchor: Option<(K, f64)>) {
        let metrics = self.metrics.get_untracked();
        let viewport = f64::from(metrics.viewport.height);
        // Before the layout of a new content size the tree clamps to the old
        // scroll range, so `metrics_changed` corrects the offset after it. The
        // override moves the mounted window right away. Comparing with the
        // layout instead of the previous total matters because measurements
        // arrive row by row and can cancel out.
        let laid_out = self.is_laid_out();
        if self.follow.pinned() {
            let end = (self.total_height() - viewport).max(0.0);
            self.offset_override.set((!laid_out).then_some(end));
        } else {
            let offset = self.offset();
            let target = anchored_offset(
                anchor.as_ref(),
                &self.snapshot.get_untracked().index_by_key,
                &self.index.borrow(),
                offset,
                viewport,
            );
            if (target - offset).abs() > ANCHOR_EPSILON {
                self.offset_override.set(Some(target));
                *self.pending_anchor.borrow_mut() = anchor;
            }
            if laid_out && self.offset_override.with_untracked(Option::is_some) {
                self.follow.request(&self.tree, self.container, target);
            }
        }
        self.revision.update(|value| *value = value.wrapping_add(1));
    }

    /// Whether the last layout already contains the current total height.
    fn is_laid_out(&self) -> bool {
        self.spacer
            .id()
            .and_then(|spacer| self.tree.bounds(spacer))
            .is_some_and(|bounds| {
                (f64::from(bounds.size.height) - self.total_height()).abs() < LAYOUT_EPSILON
            })
    }

    /// Whether no visible row still has an estimated height.
    fn visible_rows_measured(&self, metrics: ScrollMetrics) -> bool {
        if !self.measured_mode {
            return true;
        }
        let (start, end) = self.index.borrow().visible_range(
            f64::from(metrics.offset.y),
            f64::from(metrics.viewport.height),
            0,
        );
        let snapshot = self.snapshot.get_untracked();
        let measured = self.measured.borrow();
        snapshot.keys[start..end]
            .iter()
            .all(|key| measured.contains_key(key))
    }

    /// Handles new metrics: classifies who moved the offset, then moves it to
    /// where it belongs in the current layout.
    fn metrics_changed(&self, previous: ScrollMetrics, metrics: ScrollMetrics) {
        let requested = self.follow.requested.take();
        if self.follow.jumped.take() {
            self.pending_anchor.borrow_mut().take();
        }
        if metrics.viewport.height <= 0.0 {
            // Hidden or not laid out yet: there is no position to keep.
            self.pending_anchor.borrow_mut().take();
            self.offset_override.set(None);
            return;
        }
        let max = metrics.max_offset().y;
        let offset = metrics.offset.y;
        let own = requested.is_some_and(|target| target.clamp(0.0, max) == offset);
        // The tree clamps with the same arithmetic, so any difference left is a
        // scroll from outside the list.
        let moved = if own {
            0.0
        } else {
            offset - previous.offset.y.min(max)
        };
        if moved != 0.0 {
            self.follow.end_requested.set(false);
            let laid_out = self.is_laid_out();
            let mut pending = self.pending_anchor.borrow_mut();
            if laid_out {
                // A scroll between the model change and its layout.
                if let Some((_, intra)) = pending.as_mut() {
                    *intra += f64::from(moved);
                }
            } else {
                *pending = None;
            }
        }
        if moved < 0.0 {
            self.keep_rows_below_unmeasured(previous, metrics);
            set_if_changed(self.follow.following, false);
        } else if moved > 0.0 && self.follow.enabled.get() && max - offset <= FOLLOW_END_THRESHOLD {
            set_if_changed(self.follow.following, true);
        }

        let pending_anchor = self.pending_anchor.borrow().clone();
        if self.follow.pinned() {
            self.pending_anchor.borrow_mut().take();
            set_if_changed(self.follow.at_end, true);
            if offset < max {
                let target = f64::from(max);
                self.offset_override.set(Some(target));
                self.follow.request(&self.tree, self.container, target);
                return;
            }
            if !self.is_laid_out() {
                // This offset is the end of an older layout. Row heights
                // measured since then moved the end, and the window must stay
                // there instead of mounting rows around the outdated offset.
                let end = self.total_height() - f64::from(metrics.viewport.height);
                self.offset_override.set(Some(end.max(0.0)));
                return;
            }
        } else if let Some(anchor) = pending_anchor {
            let target = anchored_offset(
                Some(&anchor),
                &self.snapshot.get_untracked().index_by_key,
                &self.index.borrow(),
                f64::from(offset),
                f64::from(metrics.viewport.height),
            );
            if !self.is_laid_out() {
                self.offset_override.set(Some(target));
                return;
            }
            let reachable = target.min(f64::from(max));
            if (reachable - f64::from(offset)).abs() > ANCHOR_EPSILON {
                self.offset_override.set(Some(reachable));
                self.follow.request(&self.tree, self.container, reachable);
                return;
            }
        }
        if self.offset_override.with_untracked(Option::is_some) {
            self.offset_override.set(None);
        }
        if !self.follow.pinned() {
            set_if_changed(self.follow.at_end, max - offset <= FOLLOW_END_THRESHOLD);
        }
        self.settle();
    }

    /// Anchors the rows that stay visible when a scroll up reveals rows whose
    /// height is still an estimate. Measuring those must not push the rows the
    /// user already sees.
    fn keep_rows_below_unmeasured(&self, previous: ScrollMetrics, metrics: ScrollMetrics) {
        if !self.measured_mode || self.pending_anchor.borrow().is_some() {
            return;
        }
        let index = self.index.borrow();
        if index.is_empty() {
            return;
        }
        let snapshot = self.snapshot.get_untracked();
        let offset = f64::from(metrics.offset.y);
        let first = index.index_at_offset(offset);
        if self.measured.borrow().contains_key(&snapshot.keys[first]) {
            return;
        }
        let seen = index.index_at_offset(f64::from(previous.offset.y));
        let top = index.offset_of(seen);
        if top < offset + f64::from(metrics.viewport.height) {
            *self.pending_anchor.borrow_mut() = Some((snapshot.keys[seen].clone(), offset - top));
        }
    }

    /// Runs when the offset matches the model: drops the reached anchor,
    /// finishes a one-shot scroll to the end, and follows again when the list
    /// rests at the end without a scroll gesture that could do it.
    fn settle(&self) {
        let metrics = self.metrics.get_untracked();
        let end_requested = self.follow.end_requested.get();
        let released = self.follow.enabled.get() && !self.follow.following.get_untracked();
        let anchored = self.pending_anchor.borrow().is_some();
        if !(end_requested || released || anchored)
            || metrics.viewport.height <= 0.0
            || self.follow.requested.get().is_some()
            || !self.is_laid_out()
            || !self.visible_rows_measured(metrics)
        {
            return;
        }
        self.pending_anchor.borrow_mut().take();
        if metrics.offset.y < metrics.max_offset().y {
            return;
        }
        self.follow.end_requested.set(false);
        if released {
            set_if_changed(self.follow.following, true);
        }
    }

    /// Drops a one-shot scroll to the end that already arrived, so it does not
    /// carry over to new items.
    fn expire_end_request(&self) {
        let metrics = self.metrics.get_untracked();
        if self.follow.end_requested.get()
            && metrics.offset.y >= metrics.max_offset().y
            && self.is_laid_out()
        {
            self.follow.end_requested.set(false);
        }
    }

    /// Switches the follow mode. A list away from the end keeps its position
    /// and starts following once the user returns to the end.
    fn set_follow(&self, enabled: bool) {
        self.follow.enabled.set(enabled);
        let metrics = self.metrics.get_untracked();
        let near_end = metrics.max_offset().y - metrics.offset.y <= FOLLOW_END_THRESHOLD;
        set_if_changed(self.follow.following, enabled && near_end);
        if enabled && near_end {
            let total = self.total_height();
            self.follow.request(&self.tree, self.container, total);
        }
    }
}

/// Supplies the text of a row that is not mounted.
type RowText<T> = Rc<dyn Fn(&T) -> String>;

/// Connects the rows of a list to static text selection.
struct SelectableRows<T, K> {
    snapshot: Signal<Rc<ItemSnapshot<T, K>>>,
    mounted: Rc<RefCell<HashMap<NodeId, K>>>,
    copy_text: Option<RowText<T>>,
}

impl<T: 'static, K: Eq + Hash + Clone + 'static> SelectableRows<T, K> {
    fn with_snapshot<R>(&self, read: impl FnOnce(&ItemSnapshot<T, K>) -> R) -> Option<R> {
        let snapshot = self.snapshot.try_get_untracked()?;
        Some(read(&snapshot))
    }
}

impl<T: 'static, K: Eq + Hash + Clone + 'static> TextRows for SelectableRows<T, K> {
    fn row_count(&self) -> usize {
        self.with_snapshot(|snapshot| snapshot.keys.len())
            .unwrap_or(0)
    }

    fn mounted(&self) -> Vec<(usize, NodeId)> {
        let mounted = self.mounted.borrow();
        let mut rows: Vec<(usize, NodeId)> = self
            .with_snapshot(|snapshot| {
                mounted
                    .iter()
                    .filter_map(|(node, key)| Some((*snapshot.index_by_key.get(key)?, *node)))
                    .collect()
            })
            .unwrap_or_default();
        rows.sort_unstable_by_key(|(index, _)| *index);
        rows
    }

    fn key(&self, index: usize) -> Option<Rc<dyn Any>> {
        let key = self.with_snapshot(|snapshot| snapshot.keys.get(index).cloned())??;
        Some(Rc::new(key))
    }

    fn index_of(&self, key: &dyn Any) -> Option<usize> {
        let key = key.downcast_ref::<K>()?;
        self.with_snapshot(|snapshot| snapshot.index_by_key.get(key).copied())?
    }

    fn text(&self, index: usize) -> Option<String> {
        let copy_text = self.copy_text.as_ref()?;
        self.with_snapshot(|snapshot| snapshot.items.get(index).map(|item| copy_text(item)))?
    }
}

/// Mounts a row subtree and tracks whether focus lies within it by reading the
/// tree's focused node. Covers controls mounted later inside the subtree and
/// keeps the row protected while focus moves between two of its controls.
struct FocusTrackedRow<V, K> {
    inner: V,
    key: K,
    focused_key: Signal<Option<K>>,
    handle: TreeHandle,
    mounted: Rc<RefCell<HashMap<NodeId, K>>>,
}

impl<V: View, K: Clone + Eq + 'static> View for FocusTrackedRow<V, K> {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let root = self.inner.mount(cx);
        self.mounted.borrow_mut().insert(root, self.key.clone());
        let mounted = self.mounted;
        on_cleanup(move || {
            mounted.borrow_mut().remove(&root);
        });
        let focused_node = self.handle.focused_node();
        let handle = self.handle;
        let key = self.key;
        let focused_key = self.focused_key;
        effect(move || {
            let _ = focused_node.get();
            let within = handle.is_focused_within(root);
            if within {
                if focused_key.with_untracked(|current| current.as_ref() != Some(&key)) {
                    focused_key.set(Some(key.clone()));
                }
            } else if focused_key.with_untracked(|current| current.as_ref() == Some(&key)) {
                focused_key.set(None);
            }
        });
        root
    }
}

/// Inner view that sets up the reactive graph inside a component owner.
///
/// All effects created here are attached to the component's owner and
/// cleaned up when the component is unmounted.
struct VirtualListInner<T, K, V> {
    items: Prop<Vec<T>>,
    key: Rc<dyn Fn(&T) -> K>,
    row: RowKind<T, V>,
    row_height_mode: RowHeightMode,
    overscan: usize,
    class: Option<Class>,
    row_class: Option<Class>,
    role: Option<AccessRole>,
    label: Option<String>,
    handle_slot: Option<Rc<RefCell<Option<VirtualListHandle>>>>,
    follow_end: Prop<bool>,
    keep_offset: bool,
    copy_text: Option<RowText<T>>,
}

impl<T, K, V> View for VirtualListInner<T, K, V>
where
    T: Clone + 'static,
    K: Eq + Hash + Clone + 'static,
    V: View,
{
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let handle = cx.handle();
        let key_fn = Rc::clone(&self.key);
        let row_kind = self.row;
        let row_class = self.row_class.clone();
        let mode = self.row_height_mode;
        let overscan = self.overscan;
        let items_prop = self.items.clone();

        // Determine roles: default list/listitem, or listbox/option.
        let list_role = self.role.unwrap_or(AccessRole::List);
        let row_role = match list_role {
            AccessRole::ListBox => AccessRole::Option,
            _ => AccessRole::ListItem,
        };

        // --- Reactive state ---

        // Item snapshot: built once at mount and rebuilt only when the items
        // property changes. Scrolling never clones the full item vector.
        let initial_items = items_prop.with(|items| items.clone());
        let initial_snapshot = ItemSnapshot::new(initial_items, &key_fn);
        let initial_count = initial_snapshot.keys.len();
        let items_snapshot: Signal<Rc<ItemSnapshot<T, K>>> = signal(Rc::new(initial_snapshot));

        // Revision bumped whenever the layout model (items or measured
        // heights) changes. Window, placements, and total height depend on it.
        let revision: Signal<u64> = signal(0);

        // Offset chosen by anchor correction before the tree applies the
        // scroll request. Keeps the window on the corrected model immediately,
        // so rows do not unmount and remount between the request and its
        // application.
        let offset_override: Signal<Option<f64>> = signal(None);

        let follow_prop = self.follow_end;
        let keep_offset = self.keep_offset;
        let follow_initially = follow_prop.with_untracked(|follow| *follow);
        let follow = FollowState {
            enabled: Rc::new(Cell::new(follow_initially)),
            following: signal(follow_initially),
            at_end: signal(true),
            end_requested: Rc::new(Cell::new(false)),
            requested: Rc::new(Cell::new(None)),
            jumped: Rc::new(Cell::new(false)),
        };

        // Slot for the container's scroll metrics signal. Filled after the
        // container is mounted; the window memo reads it reactively.
        let metrics_slot: Signal<Option<Signal<ScrollMetrics>>> = signal(None);

        // Measured heights per key for keys that currently exist.
        let measured_heights_cell: Rc<RefCell<HashMap<K, f64>>> =
            Rc::new(RefCell::new(HashMap::new()));

        // Measurements reported by mounted rows, applied together as point
        // updates by the measurement effect.
        let pending_measurements: Rc<RefCell<HashMap<K, f64>>> =
            Rc::new(RefCell::new(HashMap::new()));
        let measure_signal: Signal<u64> = signal(0);

        // Focused row key for focus protection.
        let focused_key: Signal<Option<K>> = signal(None);

        // Live row signals keyed by row key; bounded by the mounted window.
        let live_rows: Rc<RefCell<HashMap<K, LiveRow<T>>>> = Rc::new(RefCell::new(HashMap::new()));
        let next_row_generation = Rc::new(Cell::new(0_u64));

        // Shared height index for the handle, window, placements, and totals.
        let height_index_cell: Rc<RefCell<HeightIndex>> = Rc::new(RefCell::new(match mode {
            RowHeightMode::Fixed(h) => {
                HeightIndex::Uniform(UniformIndex::new(initial_count, h as f64))
            }
            RowHeightMode::Measured { estimated } => {
                let row_heights = vec![estimated as f64; initial_count];
                HeightIndex::Measured(FenwickIndex::from_heights(&row_heights))
            }
        }));

        if follow_initially {
            // Mount the last rows right away; the first layout sets the offset.
            let total = height_index_cell.borrow().total_height();
            offset_override.set(Some(total));
        }

        // Viewport height for the handle.
        let viewport_height: Rc<Cell<f64>> = Rc::new(Cell::new(0.0));

        // --- Window memo ---
        let window: Memo<WindowRange> = {
            let height_index_cell = Rc::clone(&height_index_cell);
            memo(move || {
                let _ = revision.get();
                let index = height_index_cell.borrow();
                let count = index.len();
                if count == 0 {
                    return WindowRange {
                        start: 0,
                        end: 0,
                        focused: None,
                    };
                }
                let (metrics_offset, viewport) = match metrics_slot.get() {
                    Some(metrics) => {
                        let m = metrics.get();
                        (m.offset.y as f64, m.viewport.height as f64)
                    }
                    None => (0.0, 0.0),
                };
                let offset = offset_override.get().unwrap_or(metrics_offset);
                let effective_viewport = if viewport > 0.0 {
                    viewport
                } else {
                    index.height_of(0) * (overscan as f64 + 2.0)
                };
                let (start, end) = index.visible_range(offset, effective_viewport, overscan);
                let focused = focused_key
                    .get()
                    .and_then(|key| {
                        items_snapshot
                            .with_untracked(|snapshot| snapshot.index_by_key.get(&key).copied())
                    })
                    .filter(|&index| index < count);
                WindowRange {
                    start,
                    end,
                    focused,
                }
            })
        };

        // --- Placements memo ---
        // Per-key placement map, covering the visible window plus the focused
        // row when it lies outside the window.
        let placements: Memo<Rc<HashMap<K, Placement>>> = {
            let height_index_cell = Rc::clone(&height_index_cell);
            memo(move || {
                let _ = revision.get();
                let range = window.get();
                let snapshot = items_snapshot.with_untracked(Rc::clone);
                let index = height_index_cell.borrow();
                let count = snapshot.keys.len();
                let start = range.start.min(count);
                let end = range.end.min(count).max(start);
                let extra = range
                    .focused
                    .is_some_and(|focused| focused < start || focused >= end);
                let mut map =
                    HashMap::with_capacity(end.saturating_sub(start) + usize::from(extra));
                let mut insert = |row_index: usize| {
                    if row_index < count {
                        map.insert(
                            snapshot.keys[row_index].clone(),
                            Placement {
                                index: row_index,
                                top: index.offset_of(row_index),
                                count,
                            },
                        );
                    }
                };
                if let Some(focused) = range.focused
                    && focused < start
                {
                    insert(focused);
                }
                for row_index in start..end {
                    insert(row_index);
                }
                if let Some(focused) = range.focused
                    && focused >= end
                {
                    insert(focused);
                }
                Rc::new(map)
            })
        };

        // --- Total height memo ---
        let total_height: Memo<f64> = {
            let height_index_cell = Rc::clone(&height_index_cell);
            memo(move || {
                let _ = revision.get();
                height_index_cell.borrow().total_height()
            })
        };

        // --- Build the view tree ---

        let spacer_ref = NodeRef::new();
        let spacer = div()
            .attr("data-virtual-list-spacer", "")
            .node_ref(spacer_ref.clone())
            .class(move || {
                let total = total_height.get();
                InlineStyle::new()
                    .prop(StyleProp::Height(Length::Px(total as f32)))
                    .into_class()
            });

        // Row wrapper builder: wraps the user's row view with reactive
        // positioning, ARIA attributes, focus tracking, and measurement.
        let row_kind_for_wrapper = row_kind.clone();
        let row_class_for_wrapper = row_class.clone();
        let placements_for_wrapper = placements;
        let focused_key_for_wrapper = focused_key;
        let snapshot_for_wrapper = items_snapshot;
        let live_rows_for_wrapper = Rc::clone(&live_rows);
        let next_generation_for_wrapper = Rc::clone(&next_row_generation);
        let measured_heights_for_wrapper = Rc::clone(&measured_heights_cell);
        let pending_for_wrapper = Rc::clone(&pending_measurements);
        let measure_signal_for_wrapper = measure_signal;
        let handle_for_wrapper = handle.clone();
        let row_role_for_wrapper = row_role;
        let mounted_rows: Rc<RefCell<HashMap<NodeId, K>>> = Rc::new(RefCell::new(HashMap::new()));
        let mounted_for_wrapper = Rc::clone(&mounted_rows);
        let measured_mode = matches!(mode, RowHeightMode::Measured { .. });
        let row_wrapper = move |entry: &WindowEntry<K>| {
            let key_for_component = entry.key.clone();
            let placements_for_row = placements_for_wrapper;
            let focused_for_row = focused_key_for_wrapper;
            let snapshot_for_row = snapshot_for_wrapper;
            let live_rows_for_row = Rc::clone(&live_rows_for_wrapper);
            let next_generation_for_row = Rc::clone(&next_generation_for_wrapper);
            let measured_heights_for_row = Rc::clone(&measured_heights_for_wrapper);
            let pending_for_row = Rc::clone(&pending_for_wrapper);
            let measure_signal_for_row = measure_signal_for_wrapper;
            let handle_for_row = handle_for_wrapper.clone();
            let row_kind_for_row = row_kind_for_wrapper.clone();
            let row_class_for_row = row_class_for_wrapper.clone();
            let mounted_for_row = Rc::clone(&mounted_for_wrapper);
            component(
                "VirtualListRow",
                SourceLocation::new(file!(), line!(), column!()),
                move || {
                    let key = key_for_component;
                    let initial = snapshot_for_row.with_untracked(|snapshot| {
                        snapshot
                            .index_by_key
                            .get(&key)
                            .copied()
                            .map(|index| (snapshot.items[index].clone(), index))
                    });
                    let Some((initial_item, initial_index)) = initial else {
                        return AnyView::new(div());
                    };
                    let item_signal: Signal<T> = signal(initial_item);
                    let index_signal: Signal<usize> = signal(initial_index);
                    let row_state = RowState {
                        item: item_signal,
                        index: index_signal,
                    };
                    let generation = next_generation_for_row.get().wrapping_add(1);
                    next_generation_for_row.set(generation);
                    live_rows_for_row.borrow_mut().insert(
                        key.clone(),
                        LiveRow {
                            generation,
                            state: row_state,
                        },
                    );
                    let live_rows_cleanup = Rc::clone(&live_rows_for_row);
                    let key_cleanup = key.clone();
                    on_cleanup(move || {
                        let mut map = live_rows_cleanup.borrow_mut();
                        if map
                            .get(&key_cleanup)
                            .is_some_and(|row| row.generation == generation)
                        {
                            map.remove(&key_cleanup);
                        }
                    });
                    let key_for_class = key.clone();
                    let key_for_posinset = key.clone();
                    let key_for_setsize = key.clone();
                    let key_for_data_index = key.clone();
                    let key_for_focus = key.clone();
                    let placements_for_class = placements_for_row;
                    let node_ref = NodeRef::new();
                    let node_ref_for_class = node_ref.clone();
                    let key_for_measure = key.clone();
                    let heights_for_class = Rc::clone(&measured_heights_for_row);
                    let pending_for_class = Rc::clone(&pending_for_row);
                    let measure_signal_for_class = measure_signal_for_row;
                    let handle_for_class = handle_for_row.clone();
                    let row_div = div()
                        .role(row_role_for_wrapper)
                        .node_ref(node_ref)
                        .class(move || {
                            if measured_mode && let Some(node_id) = node_ref_for_class.id() {
                                let size = handle_for_class.size_signal(node_id).get();
                                if size.height > 0.0 {
                                    let h = size.height as f64;
                                    let stored =
                                        heights_for_class.borrow().get(&key_for_measure).copied();
                                    if stored.is_none_or(|old| (old - h).abs() > MEASURE_EPSILON) {
                                        let was_empty = {
                                            let mut pending = pending_for_class.borrow_mut();
                                            let was_empty = pending.is_empty();
                                            pending.insert(key_for_measure.clone(), h);
                                            was_empty
                                        };
                                        if was_empty {
                                            measure_signal_for_class.update(|value| {
                                                *value = value.wrapping_add(1);
                                            });
                                        }
                                    }
                                }
                            }
                            let map = placements_for_class.get();
                            let Some(p) = map.get(&key_for_class) else {
                                return Class::EMPTY;
                            };
                            InlineStyle::new()
                                .prop(StyleProp::Position(Position::Absolute))
                                .prop(StyleProp::InsetTop(Length::Px(p.top as f32)))
                                .prop(StyleProp::InsetLeft(Length::Px(0.0)))
                                .prop(StyleProp::InsetRight(Length::Px(0.0)))
                                .into_class()
                        })
                        .attr("aria-posinset", move || {
                            let map = placements_for_row.get();
                            map.get(&key_for_posinset)
                                .map(|p| (p.index + 1).to_string())
                        })
                        .attr("aria-setsize", move || {
                            let map = placements_for_row.get();
                            map.get(&key_for_setsize).map(|p| p.count.to_string())
                        })
                        .attr("data-index", move || {
                            let map = placements_for_row.get();
                            map.get(&key_for_data_index).map(|p| p.index.to_string())
                        })
                        .attr("data-virtual-list-row", "");
                    let row_div = match row_class_for_row {
                        Some(class) => row_div.class(class),
                        None => row_div,
                    };
                    let content: AnyView = match &row_kind_for_row {
                        RowKind::Simple(build) => {
                            let build = Rc::clone(build);
                            AnyView::new(move || {
                                let item = row_state.item().get();
                                let index = row_state.index().get();
                                build(&item, index)
                            })
                        }
                        RowKind::Reactive { build, .. } => AnyView::new(build(row_state)),
                    };
                    let row_div = row_div.child(content);
                    AnyView::new(FocusTrackedRow {
                        inner: row_div,
                        key: key_for_focus,
                        focused_key: focused_for_row,
                        handle: handle_for_row,
                        mounted: mounted_for_row,
                    })
                },
            )
        };

        // The keyed For reconciles rows by key in index order.
        let entries_for_for = {
            let snapshot_signal = items_snapshot;
            move || {
                let snapshot = snapshot_signal.with(Rc::clone);
                let range = window.get();
                let count = snapshot.keys.len();
                let start = range.start.min(count);
                let end = range.end.min(count).max(start);
                let extra = range
                    .focused
                    .is_some_and(|focused| focused < start || focused >= end);
                let mut result = Vec::with_capacity(end.saturating_sub(start) + usize::from(extra));
                if let Some(focused) = range.focused
                    && focused < start
                {
                    result.push(WindowEntry {
                        key: snapshot.keys[focused].clone(),
                    });
                }
                for key in &snapshot.keys[start..end] {
                    result.push(WindowEntry { key: key.clone() });
                }
                if let Some(focused) = range.focused
                    && focused >= end
                {
                    result.push(WindowEntry {
                        key: snapshot.keys[focused].clone(),
                    });
                }
                result
            }
        };

        let rows_for = For::with_exit_filter(
            entries_for_for,
            move |entry: &WindowEntry<K>| entry.key.clone(),
            row_wrapper,
            {
                // Only rows deleted from the data exit: a row that merely
                // left the mounted window is removed immediately.
                let snapshot_signal = items_snapshot;
                move |key: &K| !snapshot_signal.get().keys.contains(key)
            },
        );

        let rows_container = div()
            .attr("data-virtual-list-rows", "")
            .class(|| {
                InlineStyle::new()
                    .prop(StyleProp::Position(Position::Absolute))
                    .prop(StyleProp::InsetTop(Length::Px(0.0)))
                    .prop(StyleProp::InsetLeft(Length::Px(0.0)))
                    .prop(StyleProp::InsetRight(Length::Px(0.0)))
                    .into_class()
            })
            .child(rows_for);

        let mut container = div()
            .attr("data-virtual-list", "")
            .role(list_role)
            .class(|| {
                InlineStyle::new()
                    .prop(StyleProp::OverflowY(rui_style::Overflow::Auto))
                    .prop(StyleProp::Position(Position::Relative))
                    .into_class()
            })
            .child(spacer)
            .child(rows_container);

        if let Some(class) = self.class {
            container = container.class(class);
        }
        if let Some(label) = self.label {
            container = container.label(label);
        }

        let container_id = container.mount(cx);
        cx.tree_mut().set_text_rows(
            container_id,
            Rc::new(SelectableRows {
                snapshot: items_snapshot,
                mounted: mounted_rows,
                copy_text: self.copy_text,
            }),
        );

        // --- Post-mount wiring ---

        let metrics = handle.scroll_metrics(container_id);
        metrics_slot.set(Some(metrics));

        if let Some(slot) = self.handle_slot {
            *slot.borrow_mut() = Some(VirtualListHandle {
                container: container_id,
                tree: handle.clone(),
                metrics,
                index: Rc::clone(&height_index_cell),
                viewport_height: Rc::clone(&viewport_height),
                follow: follow.clone(),
            });
        }

        let positioner = Positioner {
            container: container_id,
            spacer: spacer_ref,
            tree: handle.clone(),
            metrics,
            snapshot: items_snapshot,
            index: Rc::clone(&height_index_cell),
            measured: Rc::clone(&measured_heights_cell),
            measured_mode,
            offset_override,
            revision,
            follow,
            pending_anchor: Rc::new(RefCell::new(None)),
        };

        // --- Metrics effect ---
        // Published metrics are authoritative. They arrive after each layout
        // pass and before painting, so corrections land in the same frame.
        {
            let positioner = positioner.clone();
            let previous = Cell::new(metrics.get_untracked());
            let first = Cell::new(true);
            effect(move || {
                let current = metrics.get();
                viewport_height.set(f64::from(current.viewport.height));
                let previous = previous.replace(current);
                if !first.replace(false) {
                    positioner.metrics_changed(previous, current);
                }
            });
        }

        // --- Follow mode effect ---
        {
            let positioner = positioner.clone();
            effect(move || {
                let enabled = follow_prop.with(|follow| *follow);
                if enabled != positioner.follow.enabled.get() {
                    positioner.set_follow(enabled);
                }
            });
        }

        // --- Items change effect ---
        // O(n) work (snapshot rebuild, height pruning, index rebuild) happens
        // only when the items property changes, never on scroll.
        {
            let items_prop = items_prop.clone();
            let key_fn = Rc::clone(&key_fn);
            let snapshot_signal = items_snapshot;
            let height_index_cell = Rc::clone(&height_index_cell);
            let measured_heights_cell = Rc::clone(&measured_heights_cell);
            let pending_measurements = Rc::clone(&pending_measurements);
            let live_rows = Rc::clone(&live_rows);
            let positioner = positioner.clone();
            let reactive_equal = match &row_kind {
                RowKind::Reactive { items_equal, .. } => Some(*items_equal),
                RowKind::Simple(_) => None,
            };
            let first = Rc::new(Cell::new(true));
            effect(move || {
                if first.replace(false) {
                    items_prop.with(|_| ());
                    return;
                }
                let new_items = items_prop.with(|items| items.clone());
                let old_snapshot = snapshot_signal.with_untracked(Rc::clone);
                positioner.expire_end_request();
                let (new_snapshot, same_keys) = old_snapshot.next(new_items, &key_fn);
                let new_snapshot = Rc::new(new_snapshot);
                if keep_offset {
                    positioner.pending_anchor.borrow_mut().take();
                }
                let anchor = if same_keys || keep_offset {
                    None
                } else {
                    positioner.anchor(&new_snapshot.index_by_key)
                };
                if !same_keys {
                    let mut heights = measured_heights_cell.borrow_mut();
                    prune_measured_heights(&mut heights, &new_snapshot.index_by_key);
                    match mode {
                        RowHeightMode::Fixed(h) => {
                            *height_index_cell.borrow_mut() = HeightIndex::Uniform(
                                UniformIndex::new(new_snapshot.keys.len(), h as f64),
                            );
                        }
                        RowHeightMode::Measured { estimated } => {
                            let row_heights: Vec<f64> = new_snapshot
                                .keys
                                .iter()
                                .map(|key| heights.get(key).copied().unwrap_or(estimated as f64))
                                .collect();
                            *height_index_cell.borrow_mut() =
                                HeightIndex::Measured(FenwickIndex::from_heights(&row_heights));
                        }
                    }
                    pending_measurements
                        .borrow_mut()
                        .retain(|key, _| new_snapshot.index_by_key.contains_key(key));
                }
                let mut item_updates: Vec<(Signal<T>, T)> = Vec::new();
                let mut index_updates: Vec<(Signal<usize>, usize)> = Vec::new();
                {
                    let live = live_rows.borrow();
                    for (key, row) in live.iter() {
                        if let Some(&index) = new_snapshot.index_by_key.get(key) {
                            let state = row.state;
                            let new_item = &new_snapshot.items[index];
                            let item_changed = match reactive_equal {
                                Some(eq) => state.item().with_untracked(|old| !eq(old, new_item)),
                                None => true,
                            };
                            if item_changed {
                                item_updates.push((state.item(), new_item.clone()));
                            }
                            if state.index().with_untracked(|old| *old != index) {
                                index_updates.push((state.index(), index));
                            }
                        }
                    }
                }
                let focused_key_exists = focused_key.with_untracked(|focused| {
                    focused
                        .as_ref()
                        .is_some_and(|key| new_snapshot.index_by_key.contains_key(key))
                });
                if !focused_key_exists && focused_key.with_untracked(|focused| focused.is_some()) {
                    focused_key.set(None);
                }
                snapshot_signal.set(Rc::clone(&new_snapshot));
                for (signal, item) in item_updates {
                    signal.set(item);
                }
                for (signal, index) in index_updates {
                    signal.set(index);
                }
                if !same_keys {
                    positioner.model_changed(anchor);
                }
            });
        }

        // --- Width change: invalidate measured heights and re-anchor ---
        if let RowHeightMode::Measured { estimated } = mode {
            let size_signal = handle.size_signal(container_id);
            let snapshot_signal = items_snapshot;
            let height_index_cell = Rc::clone(&height_index_cell);
            let measured_heights_cell = Rc::clone(&measured_heights_cell);
            let pending_measurements = Rc::clone(&pending_measurements);
            let live_rows = Rc::clone(&live_rows);
            let positioner = positioner.clone();
            let last_width = Cell::new(0.0_f64);
            effect(move || {
                let width = size_signal.get().width as f64;
                if width <= 0.0 {
                    return;
                }
                let previous = last_width.replace(width);
                if previous <= 0.0 || (previous - width).abs() <= MEASURE_EPSILON {
                    return;
                }
                let snapshot = snapshot_signal.with_untracked(Rc::clone);
                let anchor = positioner.anchor(&snapshot.index_by_key);
                // Mounted rows are measured again in this frame. Until then
                // their old height is the better estimate: the rows around the
                // anchor keep their place and the scroll range does not
                // collapse near the end.
                let mut row_heights = vec![estimated as f64; snapshot.keys.len()];
                {
                    let index = height_index_cell.borrow();
                    for key in live_rows.borrow().keys() {
                        if let Some(&row) = snapshot.index_by_key.get(key) {
                            row_heights[row] = index.height_of(row);
                        }
                    }
                }
                measured_heights_cell.borrow_mut().clear();
                pending_measurements.borrow_mut().clear();
                *height_index_cell.borrow_mut() =
                    HeightIndex::Measured(FenwickIndex::from_heights(&row_heights));
                positioner.model_changed(anchor);
            });
        }

        // --- Measured mode: apply measurements and anchor correction ---
        if matches!(mode, RowHeightMode::Measured { .. }) {
            let pending_measurements = Rc::clone(&pending_measurements);
            let snapshot_signal = items_snapshot;
            let height_index_cell = Rc::clone(&height_index_cell);
            let measured_heights_cell = Rc::clone(&measured_heights_cell);
            effect(move || {
                let _ = measure_signal.get();
                let batch: Vec<(K, f64)> = {
                    let mut pending = pending_measurements.borrow_mut();
                    if pending.is_empty() {
                        return;
                    }
                    pending.drain().collect()
                };
                let snapshot = snapshot_signal.with_untracked(Rc::clone);
                let anchor = positioner.anchor(&snapshot.index_by_key);
                let mut changed = false;
                {
                    let mut index = height_index_cell.borrow_mut();
                    let HeightIndex::Measured(fenwick) = &mut *index else {
                        return;
                    };
                    let mut heights = measured_heights_cell.borrow_mut();
                    for (key, height) in batch {
                        let Some(&row_index) = snapshot.index_by_key.get(&key) else {
                            continue;
                        };
                        let old = heights
                            .get(&key)
                            .copied()
                            .unwrap_or_else(|| fenwick.height_of(row_index));
                        if (old - height).abs() <= MEASURE_EPSILON {
                            // The estimate was right; remember it as measured.
                            heights.entry(key).or_insert(old);
                            continue;
                        }
                        fenwick.set_height(row_index, height);
                        heights.insert(key, height);
                        changed = true;
                    }
                }
                if changed {
                    positioner.model_changed(anchor);
                } else {
                    positioner.settle();
                }
            });
        }

        container_id
    }
}

/// A virtualized list that reactively mounts only the visible window of rows.
///
/// The list renders a spacer element sized to the total content height and
/// mounts only the rows intersecting the viewport plus `overscan` extra rows
/// on each side. The window updates reactively when the scroll offset,
/// viewport size, items, or measured row heights change — within a single
/// frame thanks to the layout loop in `frame_root_inner`.
///
/// Rows are reconciled by key through [`For`]: a row that stays in the window
/// keeps its `NodeId` while scrolling. The mounted set is the visible range
/// plus overscan plus at most the single focused row, kept in index order.
/// Focus anywhere in the row subtree — on the wrapper, a nested control, or a
/// control mounted later inside the row — protects it while the key exists,
/// including across list changes and while focus moves between controls of
/// the same row. Protection ends when the focused key is removed. The row
/// keeps its `NodeId` and state when leaving and re-entering the window. The
/// protected row is tracked from the tree's focused node, so no per-element
/// event handlers are installed.
///
/// Use [`VirtualList::new`] for simple rows whose view is a pure function of
/// the item and index. Its builder receives `(&T, usize)` and runs on mount;
/// when the items list changes, every mounted row's content is rebuilt with
/// the new item and current index. The wrapper `NodeId` is kept for surviving
/// keys, but row-local state and focus inside the row reset (focus genuinely
/// on the wrapper itself survives, and so does its protection). No `PartialEq`
/// bound is required on `T`.
///
/// Use [`VirtualList::reactive`] for rows with row-local state, text fields,
/// or focus inside the row. Its builder runs once per mounted key and receives
/// [`RowState`] with reactive item and index signals. Appending, inserting or
/// removing other rows, and editing the row's own item keep the row's
/// `NodeId`, state, text-field content and caret, and focus; only bindings that
/// read a changed signal update. That constructor requires `T: PartialEq` so
/// unchanged rows do not notify their item bindings.
///
/// Plain scrolling never calls a row builder or rebuilds row content in either
/// mode.
///
/// In both fixed and measured mode, item changes and measured height changes
/// keep the first visible row (by key) at the same viewport-relative offset.
/// If that key is gone, the nearest surviving row in the old order is kept in
/// place (the following row wins ties). Height changes that cancel in total
/// height are handled the same way. At scroll offset zero the top stays
/// pinned; elsewhere the corrected offset is clamped to the scroll range.
///
/// Measured heights are stored per key and dropped for keys that leave the
/// items list; a returning key starts from the estimate again. Measurements
/// from one layout pass are applied together as O(log n) point updates.
///
/// # Example
///
/// ```rust
/// use rui_primitives::virtual_list::{RowHeightMode, VirtualList};
/// use rui_core::view::{div, text};
///
/// let items = vec![1_u32, 2, 3];
/// let list = VirtualList::new(
///     items,
///     |item| *item,
///     |item, _index| div().child(text(format!("Row {item}"))),
/// )
/// .row_height_mode(RowHeightMode::Fixed(32.0))
/// .overscan(2);
/// let _ = list;
/// ```
pub struct VirtualList<T, K, V> {
    items: Prop<Vec<T>>,
    key: Rc<dyn Fn(&T) -> K>,
    row: RowKind<T, V>,
    row_height_mode: RowHeightMode,
    overscan: usize,
    class: Option<Class>,
    row_class: Option<Class>,
    role: Option<AccessRole>,
    label: Option<String>,
    handle_slot: Option<Rc<RefCell<Option<VirtualListHandle>>>>,
    follow_end: Prop<bool>,
    keep_offset: bool,
    copy_text: Option<RowText<T>>,
}

impl<T, K, V> VirtualList<T, K, V>
where
    T: Clone + 'static,
    K: Eq + Hash + Clone + 'static,
    V: View,
{
    /// Creates a virtual list for simple rows without row-local state.
    ///
    /// Use this constructor when the row view is a pure function of its item
    /// and index. The builder runs when a row mounts, and the content of every
    /// mounted row is rebuilt whenever the items list changes, so row-local
    /// state and focus inside the row reset; only focus on the row wrapper
    /// itself (and its protection) survives. The wrapper `NodeId` is kept while
    /// the key exists. No `PartialEq` bound is required on `T`.
    ///
    /// For rows with row-local state, text fields, or focus inside the row, use
    /// [`VirtualList::reactive`] instead.
    ///
    /// * `items` — the data source (value, signal, memo, or closure).
    /// * `key` — stable identity per item for reconciliation.
    /// * `row` — builds the view for one item; receives the item and its
    ///   current zero-based index.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::virtual_list::{RowHeightMode, VirtualList};
    /// use rui_core::view::{div, text};
    ///
    /// let items = vec![1_u32, 2, 3];
    /// let list = VirtualList::new(
    ///     items,
    ///     |item| *item,
    ///     |item, index| div().child(text(format!("{index}: Row {item}"))),
    /// )
    /// .row_height_mode(RowHeightMode::Fixed(32.0))
    /// .overscan(2);
    /// let _ = list;
    /// ```
    pub fn new<M>(
        items: impl IntoProp<Vec<T>, M>,
        key: impl Fn(&T) -> K + 'static,
        row: impl Fn(&T, usize) -> V + 'static,
    ) -> Self {
        Self {
            items: items.into_prop(),
            key: Rc::new(key),
            row: RowKind::Simple(Rc::new(row)),
            row_height_mode: RowHeightMode::Fixed(32.0),
            overscan: 3,
            class: None,
            row_class: None,
            role: None,
            label: None,
            handle_slot: None,
            follow_end: Prop::Value(false),
            keep_offset: false,
            copy_text: None,
        }
    }

    /// Creates a virtual list whose rows receive reactive item and index
    /// values and keep their local state across list changes.
    ///
    /// The builder runs once per mounted key and receives [`RowState`] with
    /// `item()` and `index()` signals. Appending, inserting above, removing
    /// other rows, and editing the row's own item keep the row wrapper
    /// `NodeId`, row-local state, text-field content and caret, and focus;
    /// only bindings that read a changed signal update. Focus protection stays
    /// active while the focused node is inside the row and the key exists, and
    /// ends when the key is removed.
    ///
    /// Items are compared with `PartialEq` so unchanged rows do not notify
    /// their item bindings; the index signal changes only when insertion or
    /// removal moves the row.
    ///
    /// * `items` — the data source (value, signal, memo, or closure).
    /// * `key` — stable identity per item for reconciliation.
    /// * `row` — builds the view once for one mounted key from [`RowState`].
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_core::view::{div, text};
    /// use rui_primitives::virtual_list::{RowHeightMode, RowState, VirtualList};
    ///
    /// let items = signal(vec![String::from("hello"), String::from("world")]);
    /// let list = VirtualList::reactive(
    ///     items,
    ///     |item| item.clone(),
    ///     |row: RowState<String>| {
    ///         let item = row.item();
    ///         let index = row.index();
    ///         div().child(move || text(format!("{}: {}", index.get(), item.get())))
    ///     },
    /// )
    /// .row_height_mode(RowHeightMode::Fixed(32.0))
    /// .overscan(2);
    /// let _ = list;
    /// ```
    pub fn reactive<M>(
        items: impl IntoProp<Vec<T>, M>,
        key: impl Fn(&T) -> K + 'static,
        row: impl Fn(RowState<T>) -> V + 'static,
    ) -> Self
    where
        T: PartialEq,
    {
        Self {
            items: items.into_prop(),
            key: Rc::new(key),
            row: RowKind::Reactive {
                build: Rc::new(row),
                items_equal: items_equal::<T>,
            },
            row_height_mode: RowHeightMode::Fixed(32.0),
            overscan: 3,
            class: None,
            row_class: None,
            role: None,
            label: None,
            handle_slot: None,
            follow_end: Prop::Value(false),
            keep_offset: false,
            copy_text: None,
        }
    }

    /// Sets the row height mode.
    pub fn row_height_mode(mut self, mode: RowHeightMode) -> Self {
        self.row_height_mode = mode;
        self
    }

    /// Sets a fixed row height (shorthand for `RowHeightMode::Fixed`).
    pub fn row_height(self, height: f32) -> Self {
        self.row_height_mode(RowHeightMode::Fixed(height))
    }

    /// Sets the overscan count (extra rows mounted above and below the viewport).
    pub fn overscan(mut self, overscan: usize) -> Self {
        self.overscan = overscan;
        self
    }

    /// Sets the class applied to the list container.
    pub fn class(mut self, class: Class) -> Self {
        self.class = Some(class);
        self
    }

    /// Sets the class applied to every row wrapper.
    ///
    /// The wrapper is the absolutely positioned element that the list moves
    /// when rows reorder or the window changes, so layout motion classes such
    /// as `transition-layout` belong here rather than on the row content.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::{div, text};
    /// use rui_primitives::virtual_list::VirtualList;
    /// use rui_style::{Theme, parse_class};
    ///
    /// let row_class = parse_class("transition-layout", &Theme::default()).unwrap();
    /// let list = VirtualList::new(
    ///     vec![1_u32, 2, 3],
    ///     |item| *item,
    ///     |item, _index| div().child(text(format!("Row {item}"))),
    /// )
    /// .row_class(row_class);
    /// let _ = list;
    /// ```
    pub fn row_class(mut self, class: Class) -> Self {
        self.row_class = Some(class);
        self
    }

    /// Sets the accessibility role of the list container.
    ///
    /// The default is [`AccessRole::List`] with [`AccessRole::ListItem`] rows.
    /// Setting [`AccessRole::ListBox`] switches the rows to
    /// [`AccessRole::Option`].
    pub fn role(mut self, role: AccessRole) -> Self {
        self.role = Some(role);
        self
    }

    /// Sets the accessible label of the list container.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Binds the list to a handle slot for programmatic control.
    pub fn handle(mut self, slot: Rc<RefCell<Option<VirtualListHandle>>>) -> Self {
        self.handle_slot = Some(slot);
        self
    }

    /// Keeps the list at its end while content grows, as in a streaming chat.
    /// Off by default.
    ///
    /// The list starts at the end. While following, the end of the content
    /// stays at the bottom of the viewport when rows are appended, rows change
    /// height, or the viewport resizes, within the same frame. Scrolling up by
    /// any distance releases the list: new content no longer moves the visible
    /// rows. Scrolling down to within [`FOLLOW_END_THRESHOLD`] of the end, or
    /// [`VirtualListHandle::scroll_to_end`], follows again. So does a list that
    /// rests exactly at the end because its content shrank.
    ///
    /// Accepts a value, a signal, or a closure. Switching the mode on later
    /// follows right away only when the list is at the end; switching it off
    /// keeps the position. With the mode on, rows prepended while the list
    /// rests at its top keep the visible rows in place instead of showing the
    /// new top, so older messages can be loaded there.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_core::view::{div, text};
    /// use rui_primitives::virtual_list::{RowHeightMode, RowState, VirtualList};
    ///
    /// let messages = signal(vec![(1_u32, String::from("Hello"))]);
    /// let chat = VirtualList::reactive(
    ///     messages,
    ///     |message| message.0,
    ///     |row: RowState<(u32, String)>| {
    ///         let message = row.item();
    ///         div().child(move || text(message.get().1))
    ///     },
    /// )
    /// .row_height_mode(RowHeightMode::Measured { estimated: 48.0 })
    /// .follow_end(true);
    /// let _ = chat;
    /// ```
    pub fn follow_end<M>(mut self, follow: impl IntoProp<bool, M>) -> Self {
        self.follow_end = follow.into_prop();
        self
    }

    /// Keeps the scroll offset when the items change instead of following the
    /// first visible row. Off by default.
    ///
    /// Use it for a list that reorders its rows in place, such as a table
    /// sorted by a live value: following a row would move the viewport with
    /// every update. The offset is still clamped to the new content, and
    /// [`VirtualList::follow_end`] still keeps a following list at its end.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_core::view::text;
    /// use rui_primitives::virtual_list::VirtualList;
    ///
    /// let ranking = signal(vec![("alpha", 3_u32), ("beta", 9)]);
    /// let list = VirtualList::new(
    ///     ranking,
    ///     |entry: &(&str, u32)| entry.0,
    ///     |entry: &(&str, u32), _index| text(format!("{}: {}", entry.0, entry.1)),
    /// )
    /// .keep_offset(true);
    /// let _ = list;
    /// ```
    pub fn keep_offset(mut self, keep: bool) -> Self {
        self.keep_offset = keep;
        self
    }

    /// Supplies the text of selected rows that are not mounted.
    ///
    /// Static text selection works across the rows when the list or an ancestor
    /// carries `select-text`. Rows outside the mounted window have no text
    /// nodes, so copying asks this function for their text. Without it they are
    /// missing from the copied text. Mounted rows always copy what they show.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::text;
    /// use rui_primitives::virtual_list::VirtualList;
    ///
    /// let _ = VirtualList::new(
    ///     vec![String::from("first"), String::from("second")],
    ///     |message: &String| message.clone(),
    ///     |message: &String, _index| text(message.clone()),
    /// )
    /// .copy_text(|message: &String| message.clone());
    /// ```
    pub fn copy_text(mut self, text: impl Fn(&T) -> String + 'static) -> Self {
        self.copy_text = Some(Rc::new(text));
        self
    }

    /// Returns the key function.
    pub fn key_fn(&self) -> &Rc<dyn Fn(&T) -> K> {
        &self.key
    }
}

impl<T, K, V> View for VirtualList<T, K, V>
where
    T: Clone + 'static,
    K: Eq + Hash + Clone + 'static,
    V: View,
{
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        // Wrap in component() so all effects are attached to a dedicated
        // owner and cleaned up on unmount.
        let inner = VirtualListInner {
            items: self.items,
            key: self.key,
            row: self.row,
            row_height_mode: self.row_height_mode,
            overscan: self.overscan,
            class: self.class,
            row_class: self.row_class,
            role: self.role,
            label: self.label,
            handle_slot: self.handle_slot,
            follow_end: self.follow_end,
            keep_offset: self.keep_offset,
            copy_text: self.copy_text,
        };
        component(
            "VirtualList",
            SourceLocation::new(file!(), line!(), column!()),
            move || inner,
        )
        .mount(cx)
    }
}

/// Computes the scroll offset needed to bring row `index` into view.
///
/// Returns the target scroll offset in logical pixels.
pub fn scroll_offset_for_index(index: &RowHeightIndex, target: usize, viewport_height: f32) -> f32 {
    if index.is_empty() || target >= index.len() {
        return 0.0;
    }
    let row_start = index.offset_of(target);
    let _row_end = row_start + index.height_of(target);
    let centered = row_start - (viewport_height - index.height_of(target)) / 2.0;
    let max_offset = (index.total_height() - viewport_height).max(0.0);
    centered.clamp(0.0, max_offset)
}

/// Computes the anchored scroll offset when row heights change from estimated
/// to measured values. The goal is to keep the same content visible.
///
/// Returns the adjusted scroll offset.
pub fn anchor_scroll_offset(
    old_index: &RowHeightIndex,
    new_index: &RowHeightIndex,
    old_scroll_offset: f32,
    viewport_height: f32,
) -> f32 {
    if old_index.is_empty() || new_index.is_empty() {
        return 0.0;
    }
    let anchor_row = old_index.index_at_offset(old_scroll_offset);
    let row_old_start = old_index.offset_of(anchor_row);
    let intra_row_offset = old_scroll_offset - row_old_start;
    let row_new_start = new_index.offset_of(anchor_row);
    let new_offset = row_new_start + intra_row_offset;
    let max_offset = (new_index.total_height() - viewport_height).max(0.0);
    new_offset.clamp(0.0, max_offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    type Item = (u32, &'static str);

    #[test]
    fn snapshot_shares_the_key_map_until_keys_change() {
        let key: Rc<dyn Fn(&Item) -> u32> = Rc::new(|item| item.0);
        let first = ItemSnapshot::new(vec![(1, "a"), (2, "b")], &key);

        let (grown, same_keys) = first.next(vec![(1, "a"), (2, "b, longer")], &key);
        assert!(same_keys);
        assert!(Rc::ptr_eq(&first.index_by_key, &grown.index_by_key));
        assert_eq!(grown.items[1].1, "b, longer");

        for changed in [
            vec![(2, "b"), (1, "a")],
            vec![(1, "a")],
            vec![(1, "a"), (2, "b"), (3, "c")],
            vec![(1, "a"), (3, "c")],
        ] {
            let (next, same_keys) = grown.next(changed.clone(), &key);
            assert!(!same_keys);
            for (index, item) in changed.iter().enumerate() {
                assert_eq!(next.index_by_key.get(&item.0), Some(&index));
            }
        }
    }
}
