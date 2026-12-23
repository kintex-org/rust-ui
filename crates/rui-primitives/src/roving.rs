//! Roving tabindex navigation for composite widgets.
//!
//! Composite widgets (radio groups, tab lists, menus, listboxes) keep exactly
//! one item in the tab order and move focus between the items with the arrow
//! keys. This module provides the reusable machinery: items register themselves
//! in a [`RovingGroup`](crate::roving::RovingGroup), and the group answers arrow keys, Home/End, and
//! single-character jumps ("type-ahead") by focusing the matching item.
//!
//! The group only moves focus and reports the target value; what a move means
//! (select, activate, highlight) is decided by the consuming primitive. Menus
//! and Select build on the same group later.
//!
//! # Example
//!
//! ```rust
//! use rui_core::events::{Key, KeyEvent, KeyState, NamedKey};
//! use rui_core::view::NodeRef;
//! use rui_primitives::roving::{Orientation, RovingGroup, RovingItem};
//!
//! let group = RovingGroup::new(Orientation::Vertical, true);
//! group.register(RovingItem::new("one", "One", NodeRef::new()));
//! group.register(RovingItem::new("two", "Two", NodeRef::new()));
//!
//! let arrow = KeyEvent::new(Key::Named(NamedKey::ArrowDown), KeyState::Pressed);
//! // Unbound node references cannot take focus, but the target value is reported.
//! assert_eq!(group.navigate("one", &arrow), Some(String::from("two")));
//! ```

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::time::{Duration, Instant};

use rui_core::events::{Key, KeyEvent, KeyState, NamedKey};
use rui_core::reactive::{IntoProp, Prop, Signal, signal, use_context};
use rui_core::tree::BoundsVersion;
use rui_core::view::NodeRef;

/// Unique token source for item registrations.
static NEXT_ITEM_TOKEN: AtomicU64 = AtomicU64::new(1);

/// Direction in which arrow keys move focus inside a composite widget.
///
/// # Example
///
/// ```rust
/// use rui_primitives::roving::Orientation;
///
/// assert_ne!(Orientation::Horizontal, Orientation::Vertical);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Orientation {
    /// Left and Right arrow keys navigate.
    #[default]
    Horizontal,
    /// Up and Down arrow keys navigate.
    Vertical,
    /// All four arrow keys navigate (radio groups per WAI-ARIA APG).
    Both,
}

impl Orientation {
    /// Returns the `aria-orientation` attribute value for this orientation.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Horizontal | Self::Both => "horizontal",
            Self::Vertical => "vertical",
        }
    }
}

/// Reading direction that mirrored arrow keys follow.
///
/// The tree has no global direction concept yet, so composite widgets take the
/// direction as a prop and pass it to their [`RovingGroup`]. In `Rtl`, Left and
/// Right arrow keys swap their meaning for horizontal navigation.
///
/// # Example
///
/// ```rust
/// use rui_primitives::roving::Direction;
///
/// assert_ne!(Direction::Ltr, Direction::Rtl);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Left-to-right reading; ArrowRight moves to the next item.
    #[default]
    Ltr,
    /// Right-to-left reading; ArrowRight moves to the previous item.
    Rtl,
}

/// One focusable item registered in a [`RovingGroup`].
///
/// # Example
///
/// ```rust
/// use rui_core::view::NodeRef;
/// use rui_primitives::roving::RovingItem;
///
/// let item = RovingItem::new("save", "Save", NodeRef::new()).disabled(false);
/// assert_eq!(item.value(), "save");
/// ```
#[derive(Clone)]
pub struct RovingItem {
    pub(crate) token: u64,
    pub(crate) value: String,
    pub(crate) label: Prop<String>,
    pub(crate) disabled: Prop<bool>,
    pub(crate) node: NodeRef,
}

impl RovingItem {
    /// Creates an item with its identifying value, type-ahead label, and the
    /// node reference used to move focus to it.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::NodeRef;
    /// use rui_primitives::roving::RovingItem;
    ///
    /// let item = RovingItem::new("cut", "Cut", NodeRef::new());
    /// assert_eq!(item.value(), "cut");
    /// ```
    pub fn new<M>(
        value: impl Into<String>,
        label: impl IntoProp<String, M>,
        node: NodeRef,
    ) -> Self {
        Self {
            token: NEXT_ITEM_TOKEN.fetch_add(1, AtomicOrdering::Relaxed),
            value: value.into(),
            label: label.into_prop(),
            disabled: Prop::Value(false),
            node,
        }
    }

    /// Returns the unique registration token of this item.
    ///
    /// Registrations are matched by token, so a stale cleanup of a replaced
    /// item cannot remove the new registration.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::NodeRef;
    /// use rui_primitives::roving::RovingItem;
    ///
    /// let a = RovingItem::new("a", "A", NodeRef::new());
    /// let b = RovingItem::new("b", "B", NodeRef::new());
    /// assert_ne!(a.token(), b.token());
    /// ```
    pub fn token(&self) -> u64 {
        self.token
    }

    /// Sets whether the item is disabled; disabled items are skipped during
    /// navigation.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::NodeRef;
    /// use rui_primitives::roving::RovingItem;
    ///
    /// let item = RovingItem::new("cut", "Cut", NodeRef::new()).disabled(true);
    /// assert!(item.is_disabled());
    /// ```
    pub fn disabled<M>(mut self, disabled: impl IntoProp<bool, M>) -> Self {
        self.disabled = disabled.into_prop();
        self
    }

    /// Returns the identifying value of the item.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::NodeRef;
    /// use rui_primitives::roving::RovingItem;
    ///
    /// let item = RovingItem::new("copy", "Copy", NodeRef::new());
    /// assert_eq!(item.value(), "copy");
    /// ```
    pub fn value(&self) -> &str {
        &self.value
    }

    /// Returns whether the item is currently disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::NodeRef;
    /// use rui_primitives::roving::RovingItem;
    ///
    /// let item = RovingItem::new("copy", "Copy", NodeRef::new());
    /// assert!(!item.is_disabled());
    /// ```
    pub fn is_disabled(&self) -> bool {
        self.disabled.get()
    }
}

struct RovingGroupInner {
    items: Signal<Vec<RovingItem>>,
    orientation: Orientation,
    direction: Direction,
    loops: bool,
    search: RefCell<SearchState>,
    /// Bumped on every registration change; keys the ordered cache.
    revision: Cell<u64>,
    /// Publish version of the tree, captured from the context at creation.
    /// Without a tree context no version exists and the ordered snapshot is
    /// rebuilt on every call.
    bounds_version: Option<Signal<u64>>,
    /// Document-ordered snapshot, rebuilt when the revision or the publish
    /// version changes.
    cache: RefCell<Option<ItemsCache>>,
}

/// Document-ordered snapshot of the registered items.
struct ItemsCache {
    revision: u64,
    version: u64,
    ordered: Vec<RovingItem>,
}

/// Counters for the cost of group scans, asserted by the performance
/// regression tests instead of wall-clock time.
#[cfg(test)]
pub(crate) mod test_counters {
    use std::cell::Cell;

    thread_local! {
        static CALLS: Cell<usize> = const { Cell::new(0) };
        static ITEM_CLONES: Cell<usize> = const { Cell::new(0) };
        static SORT_RUNS: Cell<usize> = const { Cell::new(0) };
    }

    pub(crate) fn add_call() {
        CALLS.with(|value| value.set(value.get() + 1));
    }

    pub(crate) fn add_item_clones(count: usize) {
        ITEM_CLONES.with(|value| value.set(value.get() + count));
    }

    pub(crate) fn add_sort_run() {
        SORT_RUNS.with(|value| value.set(value.get() + 1));
    }

    pub(crate) fn snapshot() -> (usize, usize, usize) {
        (
            CALLS.with(Cell::get),
            ITEM_CLONES.with(Cell::get),
            SORT_RUNS.with(Cell::get),
        )
    }

    pub(crate) fn reset() {
        CALLS.with(|value| value.set(0));
        ITEM_CLONES.with(|value| value.set(0));
        SORT_RUNS.with(|value| value.set(0));
    }
}

/// Accumulated type-ahead query and the time it was last extended.
struct SearchState {
    query: String,
    at: Option<Instant>,
}

/// Registration and keyboard navigation for a set of composite items.
///
/// The group is cheap to clone; clones share the same item list, so a root
/// part can store it in a context value that item parts read.
///
/// # Example
///
/// ```rust
/// use rui_primitives::roving::{Orientation, RovingGroup};
///
/// let group = RovingGroup::new(Orientation::Horizontal, true);
/// assert_eq!(group.orientation(), Orientation::Horizontal);
/// ```
#[derive(Clone)]
pub struct RovingGroup {
    inner: Rc<RovingGroupInner>,
}

impl RovingGroup {
    /// Creates a group with the given orientation and wrap-around behavior.
    ///
    /// When `loops` is true, moving past the last item continues at the first
    /// (and the other way around); otherwise navigation stops at the edges.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::roving::{Orientation, RovingGroup};
    ///
    /// let group = RovingGroup::new(Orientation::Vertical, false);
    /// assert_eq!(group.orientation(), Orientation::Vertical);
    /// ```
    pub fn new(orientation: Orientation, loops: bool) -> Self {
        Self::with_direction(orientation, loops, Direction::Ltr)
    }

    /// Creates a group with an explicit reading direction.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::roving::{Direction, Orientation, RovingGroup};
    ///
    /// let group = RovingGroup::with_direction(Orientation::Horizontal, true, Direction::Rtl);
    /// assert_eq!(group.direction(), Direction::Rtl);
    /// ```
    pub fn with_direction(orientation: Orientation, loops: bool, direction: Direction) -> Self {
        Self {
            inner: Rc::new(RovingGroupInner {
                items: signal(Vec::new()),
                orientation,
                direction,
                loops,
                search: RefCell::new(SearchState {
                    query: String::new(),
                    at: None,
                }),
                revision: Cell::new(0),
                bounds_version: use_context::<BoundsVersion>().map(|version| version.0),
                cache: RefCell::new(None),
            }),
        }
    }

    /// Returns the reading direction the group navigates with.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::roving::{Direction, Orientation, RovingGroup};
    ///
    /// let group = RovingGroup::new(Orientation::Vertical, true);
    /// assert_eq!(group.direction(), Direction::Ltr);
    /// ```
    pub fn direction(&self) -> Direction {
        self.inner.direction
    }

    /// Returns the orientation the group navigates with.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::roving::{Orientation, RovingGroup};
    ///
    /// let group = RovingGroup::new(Orientation::Both, true);
    /// assert_eq!(group.orientation(), Orientation::Both);
    /// ```
    pub fn orientation(&self) -> Orientation {
        self.inner.orientation
    }

    /// Registers an item.
    ///
    /// An item with the same token or the same value replaces the existing
    /// entry in place, keeping its position. Registration order alone does not
    /// decide navigation order: the item list sorts by document order.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::NodeRef;
    /// use rui_primitives::roving::{Orientation, RovingGroup, RovingItem};
    ///
    /// let group = RovingGroup::new(Orientation::Vertical, true);
    /// group.register(RovingItem::new("a", "A", NodeRef::new()));
    /// assert!(group.contains("a"));
    /// ```
    pub fn register(&self, item: RovingItem) {
        self.inner
            .revision
            .set(self.inner.revision.get().wrapping_add(1));
        self.inner.items.update(|items| {
            match items
                .iter()
                .position(|existing| existing.token == item.token || existing.value == item.value)
            {
                Some(index) => items[index] = item,
                None => items.push(item),
            }
        });
    }

    /// Removes the item with the given registration token, if present.
    ///
    /// Matching by token (not by value) keeps a stale cleanup of a replaced
    /// item from removing the new registration.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::NodeRef;
    /// use rui_primitives::roving::{Orientation, RovingGroup, RovingItem};
    ///
    /// let group = RovingGroup::new(Orientation::Vertical, true);
    /// let item = RovingItem::new("a", "A", NodeRef::new());
    /// group.register(item.clone());
    /// group.unregister(item.token());
    /// assert!(!group.contains("a"));
    /// ```
    pub fn unregister(&self, token: u64) {
        self.inner
            .revision
            .set(self.inner.revision.get().wrapping_add(1));
        self.inner
            .items
            .update(|items| items.retain(|item| item.token != token));
    }

    /// Returns whether an item with the given value is registered.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::roving::{Orientation, RovingGroup};
    ///
    /// let group = RovingGroup::new(Orientation::Vertical, true);
    /// assert!(!group.contains("missing"));
    /// ```
    pub fn contains(&self, value: &str) -> bool {
        self.inner
            .items
            .with(|items| items.iter().any(|item| item.value == value))
    }

    /// Returns a snapshot of the registered items in document order.
    ///
    /// Navigation follows the tree position of the item node references, not
    /// the registration order: keyed lists move nodes without remounting them,
    /// which would leave the registration order stale. Document order is a
    /// total order only once every item has a published position; between
    /// mounting and the next frame some references have none, and sorting
    /// that partial order can panic. Until all positions are known, the
    /// registration order decides.
    ///
    /// The snapshot is served from a cache that is rebuilt only when the
    /// registrations or the published positions change, so calling this per
    /// item stays cheap. See [`RovingGroup::with_items`] for the lending
    /// variant.
    pub(crate) fn items(&self) -> Vec<RovingItem> {
        self.with_items(|items| items.to_vec())
    }

    /// Runs `f` with the registered items in document order, lending the
    /// cached snapshot instead of cloning it.
    ///
    /// The snapshot is rebuilt when the registrations change or the tree
    /// republishes bounds and document order (read through the
    /// [`BoundsVersion`] context, which also keeps reactive readers fresh
    /// when keyed lists move nodes without any signal changing). Until the
    /// first frame has published positions, the registration order is lent
    /// directly. Without a tree context no publish version exists and the
    /// snapshot is rebuilt on every call.
    pub(crate) fn with_items<R>(&self, f: impl FnOnce(&[RovingItem]) -> R) -> R {
        #[cfg(test)]
        test_counters::add_call();
        let Some(version_signal) = self.inner.bounds_version else {
            // No tree context, so no publish version exists: rebuild on every
            // call, exactly like before the cache existed.
            let mut items = self.inner.items.get();
            #[cfg(test)]
            test_counters::add_item_clones(items.len());
            let all_positioned = items
                .iter()
                .all(|item| item.node.document_order(&item.node).is_some());
            if all_positioned {
                #[cfg(test)]
                test_counters::add_sort_run();
                items.sort_by(|a, b| {
                    a.node
                        .document_order(&b.node)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            }
            return f(&items);
        };
        let version = version_signal.get();
        if version == 0 {
            // No frame has published positions yet: the registration order is
            // the document order, so lend the registered items directly.
            return self.inner.items.with(|items| f(items));
        }
        let revision = self.inner.revision.get();
        let valid = self
            .inner
            .cache
            .borrow()
            .as_ref()
            .is_some_and(|cache| cache.revision == revision && cache.version == version);
        if !valid {
            let mut items = self.inner.items.get();
            #[cfg(test)]
            test_counters::add_item_clones(items.len());
            let all_positioned = items
                .iter()
                .all(|item| item.node.document_order(&item.node).is_some());
            if all_positioned {
                #[cfg(test)]
                test_counters::add_sort_run();
                items.sort_by(|a, b| {
                    a.node
                        .document_order(&b.node)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            }
            *self.inner.cache.borrow_mut() = Some(ItemsCache {
                revision,
                version,
                ordered: items,
            });
        }
        let cache = self.inner.cache.borrow();
        f(&cache.as_ref().expect("cache filled above").ordered)
    }

    /// Focuses the item with the given value when it exists and is enabled.
    ///
    /// Returns whether focus was requested.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::roving::{Orientation, RovingGroup};
    ///
    /// let group = RovingGroup::new(Orientation::Vertical, true);
    /// assert!(!group.focus_value("missing"));
    /// ```
    pub fn focus_value(&self, value: &str) -> bool {
        let items = self.items();
        let Some(item) = items
            .iter()
            .find(|item| item.value == value && !item.disabled.get())
        else {
            return false;
        };
        item.node.focus();
        true
    }

    /// Moves focus by one item for an arrow key press.
    ///
    /// The arrow keys are mapped according to the group's [`Orientation`]; in
    /// [`Direction::Rtl`], Left and Right swap their meaning. Disabled items are
    /// skipped. Returns the value of the newly focused item, or `None` when the
    /// key does not navigate or no move is possible (edge without wrap-around,
    /// single item, unregistered current value).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::events::{Key, KeyEvent, KeyState, NamedKey};
    /// use rui_primitives::roving::{Orientation, RovingGroup};
    ///
    /// let group = RovingGroup::new(Orientation::Horizontal, true);
    /// let left = KeyEvent::new(Key::Named(NamedKey::ArrowLeft), KeyState::Pressed);
    /// assert_eq!(group.navigate("anything", &left), None);
    /// ```
    pub fn navigate(&self, current: &str, key: &KeyEvent) -> Option<String> {
        if key.state != KeyState::Pressed {
            return None;
        }
        let rtl = self.inner.direction == Direction::Rtl;
        let delta: i64 = match (&key.key, self.inner.orientation) {
            (Key::Named(NamedKey::ArrowLeft), Orientation::Horizontal | Orientation::Both) => {
                if rtl { 1 } else { -1 }
            }
            (Key::Named(NamedKey::ArrowRight), Orientation::Horizontal | Orientation::Both) => {
                if rtl {
                    -1
                } else {
                    1
                }
            }
            (Key::Named(NamedKey::ArrowUp), Orientation::Vertical | Orientation::Both) => -1,
            (Key::Named(NamedKey::ArrowDown), Orientation::Vertical | Orientation::Both) => 1,
            _ => return None,
        };
        self.step(current, delta)
    }

    /// Moves focus to the first (Home) or last (End) enabled item.
    ///
    /// Returns the value of the newly focused item, or `None` when the key is
    /// not Home/End, the item is already focused, or no item is enabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::events::{Key, KeyEvent, KeyState, NamedKey};
    /// use rui_primitives::roving::{Orientation, RovingGroup};
    ///
    /// let group = RovingGroup::new(Orientation::Vertical, true);
    /// let home = KeyEvent::new(Key::Named(NamedKey::Home), KeyState::Pressed);
    /// assert_eq!(group.navigate_edge("anything", &home), None);
    /// ```
    pub fn navigate_edge(&self, current: &str, key: &KeyEvent) -> Option<String> {
        if key.state != KeyState::Pressed {
            return None;
        }
        let to_end = match &key.key {
            Key::Named(NamedKey::Home) => false,
            Key::Named(NamedKey::End) => true,
            _ => return None,
        };
        let items = self.items();
        let mut enabled = items.iter().filter(|item| !item.disabled.get());
        let target = if to_end {
            enabled.next_back()
        } else {
            enabled.next()
        }?;
        if target.value == current {
            return None;
        }
        target.node.focus();
        Some(target.value.clone())
    }

    /// Jumps focus to an item whose label starts with the typed text.
    ///
    /// Single character keys without Control, Alt, or Meta extend the search
    /// query. Characters typed within 500 ms of the previous one accumulate
    /// into a multi-character prefix; after that window the query resets.
    /// Repeating the same character cycles through the items matching that
    /// character instead of extending the query. Matching ignores case via
    /// Unicode lowercase.
    ///
    /// A single character (fresh or repeated) cycles to the next match. An
    /// accumulated prefix keeps the focus while the current item still
    /// matches it and jumps to the first match once it no longer does.
    /// Returns the value of the newly focused item, or `None` when the focus
    /// stays (the current item still matches the prefix, or nothing matches).
    ///
    /// `now` is the dispatch timestamp
    /// ([`EventCtx::now`](rui_core::events::EventCtx::now]); it keeps the time
    /// window deterministic in tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::events::{Key, KeyEvent, KeyState};
    /// use rui_primitives::roving::{Orientation, RovingGroup};
    /// use std::time::Instant;
    ///
    /// let group = RovingGroup::new(Orientation::Vertical, true);
    /// let key = KeyEvent::new(Key::Character(String::from("b")), KeyState::Pressed);
    /// assert_eq!(group.typeahead("anything", &key, Instant::now()), None);
    /// ```
    pub fn typeahead(&self, current: &str, key: &KeyEvent, now: Instant) -> Option<String> {
        if key.state != KeyState::Pressed {
            return None;
        }
        if key.modifiers.control || key.modifiers.alt || key.modifiers.meta {
            return None;
        }
        let Key::Character(text) = &key.key else {
            return None;
        };
        let mut chars = text.chars();
        let character = chars.next()?;
        if chars.next().is_some() {
            return None;
        }
        const WINDOW: Duration = Duration::from_millis(500);
        let query = {
            let mut search = self.inner.search.borrow_mut();
            let within_window = search
                .at
                .is_some_and(|at| now.saturating_duration_since(at) < WINDOW);
            let repeated = within_window
                && !search.query.is_empty()
                && search.query.chars().all(|typed| typed == character);
            if !within_window || repeated {
                // Fresh window or cycling: the query is the single character.
                search.query = character.to_string();
            } else {
                search.query.push(character);
            }
            search.at = Some(now);
            search.query.clone()
        };
        let accumulated = query.chars().count() > 1;
        let query = query.to_lowercase();
        let items = self.items();
        let matches: Vec<&RovingItem> = items
            .iter()
            .filter(|item| {
                !item.disabled.get() && item.label.get().trim().to_lowercase().starts_with(&query)
            })
            .collect();
        if matches.is_empty() {
            return None;
        }
        if accumulated {
            // An accumulated prefix keeps the focus while the current item
            // still matches it; once it no longer does, focus jumps to the
            // first match.
            if matches.iter().any(|item| item.value == current) {
                return None;
            }
            let next = matches[0];
            next.node.focus();
            return Some(next.value.clone());
        }
        // A single character (fresh or repeated) cycles to the next match.
        let next = match matches.iter().position(|item| item.value == current) {
            Some(index) => matches[(index + 1) % matches.len()],
            None => matches[0],
        };
        if next.value == current {
            return None;
        }
        next.node.focus();
        Some(next.value.clone())
    }

    /// Moves focus by `delta` enabled items from `current`.
    fn step(&self, current: &str, delta: i64) -> Option<String> {
        let items = self.items();
        let enabled: Vec<&RovingItem> = items.iter().filter(|item| !item.disabled.get()).collect();
        if enabled.is_empty() {
            return None;
        }
        let index = enabled.iter().position(|item| item.value == current)?;
        let len = enabled.len() as i64;
        let raw = index as i64 + delta;
        let next = if self.inner.loops {
            raw.rem_euclid(len)
        } else {
            let clamped = raw.clamp(0, len - 1);
            if clamped == index as i64 {
                return None;
            }
            clamped
        };
        let target = enabled[next as usize];
        if target.value == current {
            return None;
        }
        target.node.focus();
        Some(target.value.clone())
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use rui_core::events::{InputEvent, Key, KeyEvent, KeyState, Modifiers, NamedKey, WindowEvent};
    use rui_core::view::{Children, NodeRef, div};
    use rui_test::Harness;

    use super::*;

    #[test]
    fn attribute_reads_share_one_group_scan() {
        // Reading the attributes of every item, like the style and
        // accessibility pipeline does each frame, must not scan the group
        // once per item: the tab stop is computed once per group in a memo
        // and the ordered snapshot is cached.
        const ITEMS: usize = 64;
        let mut harness = Harness::new();
        let mut items = Children::new();
        for index in 0..ITEMS {
            items = items.child(crate::menu::Item(
                crate::menu::ItemProps::builder()
                    .value(format!("item-{index}"))
                    .label(format!("Item {index}"))
                    .test_id(format!("item-{index}"))
                    .build(),
            ));
        }
        harness.mount(crate::menu::Root(
            crate::menu::RootProps::builder()
                .children(Children::new().child(crate::menu::Content(
                    crate::menu::ContentProps::builder().children(items).build(),
                )))
                .build(),
        ));
        test_counters::reset();
        for node in harness.tree().nodes() {
            let _ = node.attributes();
        }
        let (calls, clones, sorts) = test_counters::snapshot();
        assert!(
            calls <= 4,
            "reading every item's attributes scans the group at most a few times, \
             got {calls} calls, {clones} clones, {sorts} sorts"
        );
    }

    fn pressed(key: Key) -> KeyEvent {
        KeyEvent::new(key, KeyState::Pressed)
    }

    fn arrow(key: NamedKey) -> KeyEvent {
        pressed(Key::Named(key))
    }

    /// Mounts three focusable divs and returns their node references.
    fn mounted_items(harness: &mut Harness) -> [NodeRef; 3] {
        let refs = [NodeRef::new(), NodeRef::new(), NodeRef::new()];
        let mut view = div();
        for node in &refs {
            view = view.child(div().node_ref(node.clone()));
        }
        harness.mount(view);
        refs
    }

    /// Drains queued focus requests through a no-op event dispatch.
    fn drain(harness: &mut Harness) {
        harness.handle_event(InputEvent::ModifiersChanged(Modifiers::NONE));
        harness.handle_event(InputEvent::Window(WindowEvent::Focused(true)));
    }

    #[test]
    fn arrows_move_focus_and_skip_disabled_items() {
        let mut harness = Harness::new();
        let refs = mounted_items(&mut harness);
        let group = RovingGroup::new(Orientation::Vertical, true);
        group.register(RovingItem::new("a", "Alpha", refs[0].clone()));
        group.register(RovingItem::new("b", "Beta", refs[1].clone()).disabled(true));
        group.register(RovingItem::new("c", "Charlie", refs[2].clone()));

        let next = group.navigate("a", &arrow(NamedKey::ArrowDown));
        assert_eq!(next.as_deref(), Some("c"), "disabled items are skipped");
        drain(&mut harness);
        assert_eq!(harness.tree().focus().focused(), refs[2].id());

        let next = group.navigate("c", &arrow(NamedKey::ArrowDown));
        assert_eq!(next.as_deref(), Some("a"), "navigation wraps around");
        drain(&mut harness);
        assert_eq!(harness.tree().focus().focused(), refs[0].id());

        let next = group.navigate("a", &arrow(NamedKey::ArrowUp));
        assert_eq!(next.as_deref(), Some("c"), "ArrowUp moves backwards");
    }

    #[test]
    fn navigation_stops_at_the_edges_without_loops() {
        let mut harness = Harness::new();
        let refs = mounted_items(&mut harness);
        let group = RovingGroup::new(Orientation::Horizontal, false);
        group.register(RovingItem::new("a", "Alpha", refs[0].clone()));
        group.register(RovingItem::new("b", "Beta", refs[1].clone()));

        assert_eq!(
            group.navigate("a", &arrow(NamedKey::ArrowLeft)),
            None,
            "no move past the first item"
        );
        assert_eq!(
            group.navigate("b", &arrow(NamedKey::ArrowRight)),
            None,
            "no move past the last item"
        );
        assert_eq!(
            group.navigate("a", &arrow(NamedKey::ArrowRight)).as_deref(),
            Some("b")
        );
    }

    #[test]
    fn home_and_end_jump_to_the_edges() {
        let mut harness = Harness::new();
        let refs = mounted_items(&mut harness);
        let group = RovingGroup::new(Orientation::Vertical, true);
        group.register(RovingItem::new("a", "Alpha", refs[0].clone()));
        group.register(RovingItem::new("b", "Beta", refs[1].clone()));
        group.register(RovingItem::new("c", "Charlie", refs[2].clone()));

        assert_eq!(
            group.navigate_edge("b", &arrow(NamedKey::End)).as_deref(),
            Some("c")
        );
        drain(&mut harness);
        assert_eq!(harness.tree().focus().focused(), refs[2].id());
        assert_eq!(
            group.navigate_edge("b", &arrow(NamedKey::Home)).as_deref(),
            Some("a")
        );
        assert_eq!(
            group.navigate_edge("a", &arrow(NamedKey::Home)),
            None,
            "already at the edge"
        );
    }

    #[test]
    fn typeahead_jumps_to_matching_labels_and_cycles() {
        let mut harness = Harness::new();
        let refs = mounted_items(&mut harness);
        let group = RovingGroup::new(Orientation::Vertical, true);
        group.register(RovingItem::new("a", "Alpha", refs[0].clone()));
        group.register(RovingItem::new("b", "Bravo", refs[1].clone()));
        group.register(RovingItem::new("c", "Charlie", refs[2].clone()));

        let start = Instant::now();
        let key = pressed(Key::Character(String::from("b")));
        assert_eq!(group.typeahead("a", &key, start).as_deref(), Some("b"));
        drain(&mut harness);
        assert_eq!(harness.tree().focus().focused(), refs[1].id());

        let key = pressed(Key::Character(String::from("c")));
        assert_eq!(
            group
                .typeahead("a", &key, start + Duration::from_millis(600))
                .as_deref(),
            Some("c"),
            "after the window a new search starts"
        );
        let key = pressed(Key::Character(String::from("z")));
        assert_eq!(
            group.typeahead("a", &key, start + Duration::from_millis(1200)),
            None,
            "no match"
        );

        let mut modified = pressed(Key::Character(String::from("b")));
        modified.modifiers.control = true;
        assert_eq!(
            group.typeahead("a", &modified, start + Duration::from_millis(1800)),
            None,
            "modified characters do not jump"
        );
    }

    #[test]
    fn typeahead_accumulates_within_the_window_and_resets_after() {
        let mut harness = Harness::new();
        let refs = mounted_items(&mut harness);
        let group = RovingGroup::new(Orientation::Vertical, true);
        group.register(RovingItem::new("a", "Alpha", refs[0].clone()));
        group.register(RovingItem::new("b", "Beta", refs[1].clone()));
        group.register(RovingItem::new("c", "Alpine", refs[2].clone()));

        let start = Instant::now();
        let key_a = pressed(Key::Character(String::from("a")));
        let key_l = pressed(Key::Character(String::from("l")));
        let key_p = pressed(Key::Character(String::from("p")));
        let key_i = pressed(Key::Character(String::from("i")));
        assert_eq!(group.typeahead("b", &key_a, start).as_deref(), Some("a"));
        assert_eq!(
            group.typeahead("a", &key_l, start + Duration::from_millis(100)),
            None,
            "the accumulated prefix al still matches Alpha, so focus stays"
        );
        assert_eq!(
            group.typeahead("a", &key_p, start + Duration::from_millis(200)),
            None,
            "alp still matches Alpha"
        );
        assert_eq!(
            group
                .typeahead("a", &key_i, start + Duration::from_millis(300))
                .as_deref(),
            Some("c"),
            "alpi no longer matches Alpha, so focus jumps to Alpine"
        );
        assert_eq!(
            group
                .typeahead("c", &key_a, start + Duration::from_millis(900))
                .as_deref(),
            Some("a"),
            "after the window a fresh single character cycles from Alpine to Alpha"
        );
        assert_eq!(
            group.typeahead("a", &key_p, start + Duration::from_millis(1500)),
            None,
            "no label starts with p"
        );
    }

    #[test]
    fn typeahead_repeated_character_cycles_instead_of_extending() {
        let mut harness = Harness::new();
        let refs = mounted_items(&mut harness);
        let group = RovingGroup::new(Orientation::Vertical, true);
        group.register(RovingItem::new("a", "Alpha", refs[0].clone()));
        group.register(RovingItem::new("b", "Alpine", refs[1].clone()));
        group.register(RovingItem::new("c", "Beta", refs[2].clone()));

        let start = Instant::now();
        let key = pressed(Key::Character(String::from("a")));
        assert_eq!(group.typeahead("c", &key, start).as_deref(), Some("a"));
        assert_eq!(
            group
                .typeahead("a", &key, start + Duration::from_millis(100))
                .as_deref(),
            Some("b"),
            "repeating a cycles to the next match"
        );
        assert_eq!(
            group
                .typeahead("b", &key, start + Duration::from_millis(200))
                .as_deref(),
            Some("a"),
            "cycling wraps around"
        );
    }

    #[test]
    fn typeahead_matches_unicode_case_insensitively() {
        let mut harness = Harness::new();
        let refs = mounted_items(&mut harness);
        let group = RovingGroup::new(Orientation::Vertical, true);
        group.register(RovingItem::new("a", "ÅBCDE", refs[0].clone()));
        group.register(RovingItem::new("b", "Berlin", refs[1].clone()));

        let key = pressed(Key::Character(String::from("å")));
        assert_eq!(
            group.typeahead("b", &key, Instant::now()).as_deref(),
            Some("a"),
            "å matches the label ÅBCDE"
        );
    }

    #[test]
    fn register_replaces_in_place_and_stale_cleanup_keeps_the_replacement() {
        let mut harness = Harness::new();
        let refs = mounted_items(&mut harness);
        let group = RovingGroup::new(Orientation::Vertical, true);
        let first = RovingItem::new("a", "Alpha", refs[0].clone());
        group.register(first.clone());
        group.register(RovingItem::new("b", "Beta", refs[1].clone()));
        group.register(RovingItem::new("c", "Charlie", refs[2].clone()));

        // A replacement with the same value mounts before the old cleanup runs.
        let replacement = RovingItem::new("a", "Alpha", refs[0].clone());
        group.register(replacement);
        group.unregister(first.token());

        let values: Vec<String> = group
            .items()
            .iter()
            .map(|item| item.value().to_string())
            .collect();
        assert_eq!(
            values,
            ["a", "b", "c"],
            "the replacement keeps its position and survives the stale cleanup"
        );
    }

    #[test]
    fn unregister_removes_items_from_navigation() {
        let mut harness = Harness::new();
        let refs = mounted_items(&mut harness);
        let group = RovingGroup::new(Orientation::Vertical, true);
        group.register(RovingItem::new("a", "Alpha", refs[0].clone()));
        let b = RovingItem::new("b", "Beta", refs[1].clone());
        group.register(b.clone());
        group.unregister(b.token());
        assert!(!group.contains("b"));
        assert_eq!(
            group.navigate("a", &arrow(NamedKey::ArrowDown)),
            None,
            "a single remaining item has nowhere to move"
        );
    }
}
