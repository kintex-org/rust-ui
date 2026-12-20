//! Command primitive: a searchable, keyboard-driven list of actions.
//!
//! - Parts: [`Root`](crate::command::Root) (state),
//!   [`Input`](crate::command::Input) (role `combobox`),
//!   [`List`](crate::command::List) (role `listbox`),
//!   [`Group`](crate::command::Group) (role `group`, named by its heading),
//!   [`Item`](crate::command::Item) (role `option`),
//!   [`Empty`](crate::command::Empty) and [`Loading`](crate::command::Loading)
//!   (role `status`), [`Separator`](crate::command::Separator)
//! - Filtering: [`Root`](crate::command::Root) filters items by value and
//!   optional keywords with the ranked [`default_filter`](crate::command::default_filter),
//!   a custom filter function, or no filtering at all; items and groups with
//!   `force_mount` stay visible
//! - Keyboard: focus stays in the input. Arrow up/down, Home, and End move the
//!   highlight, Enter selects, and optional looping wraps at the ends.
//!   Disabled and hidden items are skipped; Enter during an IME composition
//!   does not select
//! - State: the search text and the highlighted value can be controlled or
//!   uncontrolled
//! - Accessibility: the input points at the highlighted option through
//!   `aria-activedescendant`, the highlighted item is `aria-selected`, and
//!   empty and loading messages are polite live regions
//!
//! Visible items and groups are ranked by score for navigation and for the
//! default highlight: items by score within a group, groups by their best
//! item. Their DOM order remains the document order of the composed children,
//! because the parts mount as statically composed children; changing the DOM
//! order in this engine requires a keyed reactive list around the item views.
//! Filtering only updates reactive visibility on the mounted items, so item
//! views are never rebuilt.
//!
//! # Example
//!
//! ```rust
//! use rui_core::tree::UiTree;
//! use rui_core::view::Children;
//! use rui_primitives::command::{
//!     Group, GroupProps, Input, InputProps, Item, ItemProps, List, ListProps, Root, RootProps,
//! };
//!
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(Root(
//!     RootProps::builder()
//!         .children(
//!             Children::new()
//!                 .child(Input(InputProps::builder().label("Search").build()))
//!                 .child(List(
//!                     ListProps::builder()
//!                         .children(Children::new().child(Group(
//!                             GroupProps::builder()
//!                                 .heading("Actions")
//!                                 .children(Children::new().child(Item(
//!                                     ItemProps::builder().value("copy").build(),
//!                                 )))
//!                                 .build(),
//!                         )))
//!                         .build(),
//!                 )),
//!         )
//!         .build(),
//! ));
//! assert!(tree.node(root).is_some());
//! ```

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use rui_core::NodeId;
use rui_core::access::AccessRole;
use rui_core::events::{Event, EventCtx, InputEvent, Key, KeyState, NamedKey};
use rui_core::reactive::{
    Callback, IntoCallback, IntoProp, Prop, Signal, effect, on_cleanup, provide_context, signal,
    untrack, use_context,
};
use rui_core::tree::BuildCx;
use rui_core::view::{AnyView, Children, NodeRef, SourceLocation, View, component, div, text};
use rui_style::Class;

use crate::shared::{PartRoot, controllable, hidden_class, next_id_prefix};
use crate::text_field::{FieldKind, FieldMount, TextField};

/// Filter function that scores an item against the search text.
///
/// The first argument is the item value, the second is the current search
/// text, and the third holds the item's keywords. Return a positive finite
/// score for a match (larger scores rank higher) and `0.0` or a non-positive
/// value for no match. [`default_filter`] implements this contract.
///
/// # Example
///
/// ```rust
/// use std::rc::Rc;
/// use rui_primitives::command::FilterFn;
///
/// let filter: FilterFn = Rc::new(|value, search, _keywords| {
///     if value.starts_with(search) { 1.0 } else { 0.0 }
/// });
/// assert_eq!(filter("apple", "ap", &[]), 1.0);
/// ```
pub type FilterFn = Rc<dyn Fn(&str, &str, &[String]) -> f64>;

/// Ranks an item value or one of its keywords against the search text.
///
/// Matching ignores case and works on Unicode scalar values, never on byte
/// offsets. Matches rank in this order:
///
/// 1. exact match
/// 2. prefix
/// 3. start of a word
/// 4. contiguous substring
/// 5. scattered letters (subsequence)
///
/// A higher score means a better match; `0.0` means no match. An empty or
/// whitespace-only search matches everything with a neutral score.
///
/// # Example
///
/// ```rust
/// use rui_primitives::command::default_filter;
///
/// let exact = default_filter("apple", "apple", &[]);
/// let prefix = default_filter("apple", "app", &[]);
/// let word = default_filter("red apple", "apple", &[]);
/// let contiguous = default_filter("pineapple", "apple", &[]);
/// let scattered = default_filter("a_p_p_l_e", "apple", &[]);
/// assert!(exact > prefix && prefix > word && word > contiguous && contiguous > scattered);
/// assert!(scattered > 0.0);
/// assert_eq!(default_filter("banana", "zzz", &[]), 0.0);
/// ```
pub fn default_filter(value: &str, search: &str, keywords: &[String]) -> f64 {
    let query: Vec<char> = search.trim().to_lowercase().chars().collect();
    if query.is_empty() {
        return 1.0;
    }
    let mut best = score_candidate(value, &query);
    for keyword in keywords {
        best = best.max(score_candidate(keyword, &query));
    }
    best
}

fn score_candidate(candidate: &str, query: &[char]) -> f64 {
    if candidate.is_empty() {
        return 0.0;
    }
    let chars: Vec<char> = candidate.to_lowercase().chars().collect();
    let length = chars.len();
    let needle = query.len();
    if chars == query {
        return 1000.0;
    }
    if needle > length {
        // A contiguous match is impossible, but scattered letters still work.
        return match subsequence(&chars, query) {
            Some((start, span)) => 300.0 + position_bonus(start) + density_bonus(needle, span),
            None => 0.0,
        };
    }
    if chars[..needle] == query[..] {
        return 900.0 + length_bonus(length);
    }
    let mut first_contiguous = None;
    let mut first_word = None;
    for start in 0..=(length - needle) {
        if chars[start..start + needle] == query[..] {
            if first_contiguous.is_none() {
                first_contiguous = Some(start);
            }
            if is_word_start(&chars, start) {
                first_word = Some(start);
                break;
            }
        }
    }
    if let Some(start) = first_word {
        return 700.0 + position_bonus(start) + length_bonus(length);
    }
    if let Some(start) = first_contiguous {
        return 500.0 + position_bonus(start) + length_bonus(length);
    }
    match subsequence(&chars, query) {
        Some((start, span)) => 300.0 + position_bonus(start) + density_bonus(needle, span),
        None => 0.0,
    }
}

fn is_word_start(chars: &[char], index: usize) -> bool {
    index == 0 || !chars[index - 1].is_alphanumeric()
}

fn position_bonus(position: usize) -> f64 {
    1.0 / (1.0 + position as f64)
}

fn length_bonus(length: usize) -> f64 {
    0.5 / (1.0 + length as f64)
}

fn density_bonus(needle: usize, span: usize) -> f64 {
    0.5 * (needle as f64 / span.max(1) as f64)
}

/// Finds the query letters in order and returns their start and span.
fn subsequence(chars: &[char], query: &[char]) -> Option<(usize, usize)> {
    let mut search_from = 0;
    let mut first = None;
    let mut last = 0;
    for &needed in query {
        let offset = chars[search_from..].iter().position(|&c| c == needed)?;
        let index = search_from + offset;
        if first.is_none() {
            first = Some(index);
        }
        last = index;
        search_from = index + 1;
    }
    first.map(|start| (start, last - start + 1))
}

/// A registered item as the command context sees it.
#[derive(Clone)]
struct ItemEntry {
    id: String,
    value: String,
    keywords: Vec<String>,
    disabled: Prop<bool>,
    force_mount: Prop<bool>,
    on_select: Callback<String>,
    group: Option<String>,
    node: NodeRef,
}

/// Context that [`Root`] provides to its parts.
#[derive(Clone)]
struct CommandContext {
    value: Prop<String>,
    set_value: Rc<dyn Fn(String)>,
    highlight: Prop<Option<String>>,
    set_highlight_control: Rc<dyn Fn(Option<String>)>,
    filter: FilterFn,
    filtering: Prop<bool>,
    loops: bool,
    input: NodeRef,
    list_id: String,
    items: Signal<Vec<ItemEntry>>,
}

impl CommandContext {
    /// Scores an item under the current search and filter mode.
    fn item_score(&self, item: &ItemEntry) -> f64 {
        if !self.filtering.get() {
            return 1.0;
        }
        let query = self.value.get();
        let score = (self.filter)(&item.value, &query, &item.keywords);
        if score.is_finite() && score > 0.0 {
            score
        } else {
            0.0
        }
    }

    /// Returns whether the item matches or is kept mounted by `force_mount`.
    fn item_visible(&self, item: &ItemEntry) -> bool {
        item.force_mount.get() || self.item_score(item) > 0.0
    }

    /// Returns whether at least one item is currently visible.
    fn has_visible_item(&self) -> bool {
        self.items.get().iter().any(|item| self.item_visible(item))
    }

    /// Returns the visible items in ranked navigation order.
    fn ordered_visible(&self) -> Vec<ItemEntry> {
        struct Bucket {
            best: f64,
            first: usize,
            items: Vec<(f64, usize, ItemEntry)>,
        }
        let mut buckets: Vec<Bucket> = Vec::new();
        let mut bucket_of: HashMap<Option<String>, usize> = HashMap::new();
        for (index, item) in self.items.get().into_iter().enumerate() {
            let score = self.item_score(&item);
            if !item.force_mount.get() && score <= 0.0 {
                continue;
            }
            let key = item.group.clone();
            let bucket_index = match bucket_of.get(&key) {
                Some(&bucket_index) => bucket_index,
                None => {
                    let bucket_index = buckets.len();
                    bucket_of.insert(key, bucket_index);
                    buckets.push(Bucket {
                        best: score,
                        first: index,
                        items: Vec::new(),
                    });
                    bucket_index
                }
            };
            let bucket = &mut buckets[bucket_index];
            if score > bucket.best {
                bucket.best = score;
            }
            bucket.items.push((score, index, item));
        }
        buckets.sort_by(|a, b| b.best.total_cmp(&a.best).then(a.first.cmp(&b.first)));
        let mut ordered = Vec::new();
        for mut bucket in buckets {
            bucket
                .items
                .sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            ordered.extend(bucket.items.into_iter().map(|(_, _, item)| item));
        }
        ordered
    }

    /// Returns the values of visible, enabled items in ranked order.
    fn ordered_enabled_values(&self) -> Vec<String> {
        self.ordered_visible()
            .into_iter()
            .filter(|item| !item.disabled.get())
            .map(|item| item.value)
            .collect()
    }

    /// Sets the highlighted value when it differs from the current one.
    fn set_highlight(&self, value: Option<String>) {
        if untrack(|| self.highlight.get()) == value {
            return;
        }
        (self.set_highlight_control)(value);
    }

    /// Moves the highlight by `delta` enabled items in ranked order.
    fn step(&self, delta: isize, current: Option<&str>) -> Option<String> {
        let enabled = self.ordered_enabled_values();
        if enabled.is_empty() {
            return None;
        }
        let next = match current.and_then(|current| enabled.iter().position(|v| v == current)) {
            Some(index) => {
                let raw = index as isize + delta;
                if self.loops {
                    raw.rem_euclid(enabled.len() as isize) as usize
                } else {
                    raw.clamp(0, enabled.len() as isize - 1) as usize
                }
            }
            None if delta >= 0 => 0,
            None => enabled.len() - 1,
        };
        Some(enabled[next].clone())
    }

    /// Returns the first or last enabled item in ranked order.
    fn edge(&self, end: bool) -> Option<String> {
        let enabled = self.ordered_enabled_values();
        if end {
            enabled.last().cloned()
        } else {
            enabled.first().cloned()
        }
    }

    /// Selects a visible, enabled item by value.
    fn select(&self, value: &str) -> bool {
        let Some(item) =
            self.items.get().into_iter().find(|item| {
                item.value == value && !item.disabled.get() && self.item_visible(item)
            })
        else {
            return false;
        };
        item.on_select.call(item.value);
        true
    }

    /// Selects the currently highlighted item, if it is still actionable.
    fn select_highlighted(&self) {
        if let Some(value) = self.highlight.get() {
            self.select(&value);
        }
    }

    /// Moves keyboard focus back to the input.
    fn focus_input(&self) {
        self.input.focus();
    }

    /// Returns the DOM id of the highlighted option, when it is actionable.
    fn highlighted_item_id(&self) -> Option<String> {
        let value = self.highlight.get()?;
        self.items
            .get()
            .into_iter()
            .find(|item| item.value == value && !item.disabled.get() && self.item_visible(item))
            .map(|item| item.id)
    }
}

/// Context provided by [`Group`] to the items inside it.
#[derive(Clone)]
struct GroupScope(Option<String>);

/// Props for [`Root`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::command::RootProps;
///
/// let _props = RootProps::builder().default_value("app").build();
/// ```
pub struct RootProps {
    pub(crate) value: Option<Prop<String>>,
    pub(crate) default_value: String,
    pub(crate) on_value_change: Callback<String>,
    pub(crate) highlighted_value: Option<Prop<Option<String>>>,
    pub(crate) default_highlighted_value: Option<String>,
    pub(crate) on_highlighted_value_change: Callback<Option<String>>,
    pub(crate) filter: Option<FilterFn>,
    pub(crate) filtering: Prop<bool>,
    pub(crate) loops: bool,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`RootProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::command::RootProps;
///
/// let _builder = RootProps::builder();
/// ```
#[derive(Default)]
pub struct RootPropsBuilder {
    value: Option<Prop<String>>,
    default_value: Option<String>,
    on_value_change: Option<Callback<String>>,
    highlighted_value: Option<Prop<Option<String>>>,
    default_highlighted_value: Option<String>,
    on_highlighted_value_change: Option<Callback<Option<String>>>,
    filter: Option<FilterFn>,
    filtering: Option<Prop<bool>>,
    loops: bool,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl RootProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn builder() -> RootPropsBuilder {
        RootPropsBuilder::default()
    }
}

impl RootPropsBuilder {
    /// Sets the controlled search text.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::command::RootProps;
    ///
    /// let search = signal(String::from("app"));
    /// let _props = RootProps::builder().value(search).build();
    /// ```
    pub fn value<M>(mut self, value: impl IntoProp<String, M>) -> Self {
        self.value = Some(value.into_prop());
        self
    }

    /// Sets the initial search text of an uncontrolled command.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::RootProps;
    ///
    /// let _props = RootProps::builder().default_value("app").build();
    /// ```
    pub fn default_value(mut self, value: impl Into<String>) -> Self {
        self.default_value = Some(value.into());
        self
    }

    /// Sets the callback fired with the changed search text.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::RootProps;
    ///
    /// let _props = RootProps::builder().on_value_change(|value: String| {
    ///     assert!(!value.is_empty());
    /// });
    /// ```
    pub fn on_value_change<M>(mut self, callback: impl IntoCallback<String, M>) -> Self {
        self.on_value_change = Some(callback.into_callback());
        self
    }

    /// Sets the controlled highlighted item value; `None` means no highlight.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::command::RootProps;
    ///
    /// let highlighted = signal(Some(String::from("apple")));
    /// let _props = RootProps::builder().highlighted_value(highlighted).build();
    /// ```
    pub fn highlighted_value<M>(mut self, value: impl IntoProp<Option<String>, M>) -> Self {
        self.highlighted_value = Some(value.into_prop());
        self
    }

    /// Sets the initially highlighted item value of an uncontrolled command.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::RootProps;
    ///
    /// let _props = RootProps::builder().default_highlighted_value("apple").build();
    /// ```
    pub fn default_highlighted_value(mut self, value: impl Into<String>) -> Self {
        self.default_highlighted_value = Some(value.into());
        self
    }

    /// Sets the callback fired with the requested highlighted value.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::RootProps;
    ///
    /// let _props = RootProps::builder().on_highlighted_value_change(
    ///     |value: Option<String>| {
    ///         let _ = value;
    ///     },
    /// );
    /// ```
    pub fn on_highlighted_value_change<M>(
        mut self,
        callback: impl IntoCallback<Option<String>, M>,
    ) -> Self {
        self.on_highlighted_value_change = Some(callback.into_callback());
        self
    }

    /// Sets a custom filter function replacing [`default_filter`].
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::RootProps;
    ///
    /// let _props = RootProps::builder()
    ///     .filter(|value: &str, search: &str, _keywords: &[String]| {
    ///         if value.starts_with(search) { 1.0 } else { 0.0 }
    ///     })
    ///     .build();
    /// ```
    pub fn filter(mut self, filter: impl Fn(&str, &str, &[String]) -> f64 + 'static) -> Self {
        self.filter = Some(Rc::new(filter));
        self
    }

    /// Sets whether items are filtered by the search text; disable it when
    /// results arrive asynchronously from the app.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::command::RootProps;
    ///
    /// let filtering = signal(false);
    /// let _props = RootProps::builder().filtering(filtering).build();
    /// ```
    pub fn filtering<M>(mut self, filtering: impl IntoProp<bool, M>) -> Self {
        self.filtering = Some(filtering.into_prop());
        self
    }

    /// Sets whether arrow navigation wraps past the first and last item.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::RootProps;
    ///
    /// let _props = RootProps::builder().loops(true).build();
    /// ```
    pub fn loops(mut self, loops: bool) -> Self {
        self.loops = loops;
        self
    }

    /// Sets the class binding forwarded to the root element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::RootProps;
    /// use rui_style::Class;
    ///
    /// let _props = RootProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the test identifier used by inspection and tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::RootProps;
    ///
    /// let _props = RootProps::builder().test_id("command").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Adopts the first child element instead of rendering an own `div`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::RootProps;
    ///
    /// let _props = RootProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children of the root.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::command::RootProps;
    ///
    /// let _props = RootProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one child view to the root.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::command::RootProps;
    ///
    /// let _props = RootProps::builder().child(div()).build();
    /// ```
    pub fn child(mut self, child: impl View) -> Self {
        let children = self.children.take().unwrap_or_default().child(child);
        self.children = Some(children);
        self
    }

    /// Builds the props with defaults for every unset field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn build(self) -> RootProps {
        RootProps {
            value: self.value,
            default_value: self.default_value.unwrap_or_default(),
            on_value_change: self
                .on_value_change
                .unwrap_or_else(|| Callback::new(|_: String| {})),
            highlighted_value: self.highlighted_value,
            default_highlighted_value: self.default_highlighted_value,
            on_highlighted_value_change: self
                .on_highlighted_value_change
                .unwrap_or_else(|| Callback::new(|_: Option<String>| {})),
            filter: self.filter,
            filtering: self.filtering.unwrap_or(Prop::Value(true)),
            loops: self.loops,
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the command root, provides its context, and filters the items.
///
/// Visible items and groups are ranked by score for navigation and for the
/// default highlight; their DOM order stays the document order of the composed
/// children.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::command::{Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(RootProps::builder().build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Root(props: RootProps) -> impl View {
    component(
        "Command.Root",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let RootProps {
                value,
                default_value,
                on_value_change,
                highlighted_value,
                default_highlighted_value,
                on_highlighted_value_change,
                filter,
                filtering,
                loops,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let value = controllable(value, default_value, on_value_change);
            let highlight = controllable(
                highlighted_value,
                default_highlighted_value,
                on_highlighted_value_change,
            );
            let id_prefix = next_id_prefix("command");
            let context = CommandContext {
                value: value.read.clone(),
                set_value: Rc::clone(&value.write),
                highlight: highlight.read.clone(),
                set_highlight_control: Rc::clone(&highlight.write),
                filter: filter.unwrap_or_else(|| Rc::new(default_filter)),
                filtering,
                loops,
                input: NodeRef::new(),
                list_id: format!("{id_prefix}-list"),
                items: signal(Vec::new()),
            };
            provide_context(context.clone());
            // Static children mount after the root body; waiting for the
            // mounted marker keeps the initial highlight from being cleared
            // before the first items register.
            let ready = signal(false);

            // Reconcile the highlight after search or item changes: a new
            // search starts at the first match; asynchronous items keep a
            // highlight that still exists and fall back to the first item.
            let last_query = Rc::new(RefCell::new(context.value.get()));
            let reconcile = context.clone();
            effect(move || {
                if !ready.get() {
                    return;
                }
                let query = reconcile.value.get();
                let _ = reconcile.filtering.get();
                let items = reconcile.items.get();
                for item in &items {
                    let _ = item.disabled.get();
                    let _ = item.force_mount.get();
                }
                let search_changed = {
                    let mut last = last_query.borrow_mut();
                    let changed = *last != query;
                    *last = query;
                    changed
                };
                let enabled = reconcile.ordered_enabled_values();
                let current = untrack(|| reconcile.highlight.get());
                let kept = current
                    .as_deref()
                    .is_some_and(|value| enabled.iter().any(|item| item == value));
                let next = if search_changed || !kept {
                    enabled.first().cloned()
                } else {
                    current
                };
                reconcile.set_highlight(next);
            });

            let scroll = context.clone();
            effect(move || {
                if !ready.get() {
                    return;
                }
                let highlight = scroll.highlight.get();
                let items = scroll.items.get();
                let Some(value) = highlight else {
                    return;
                };
                if let Some(item) = items.into_iter().find(|item| item.value == value)
                    && scroll.item_visible(&item)
                {
                    item.node.scroll_into_view();
                }
            });

            let mounted = ready;
            AnyView::new(AfterMount {
                child: PartRoot::new(as_child)
                    .class(class)
                    .test_id(test_id)
                    .finish(children),
                after: Rc::new(move || mounted.set(true)),
            })
        },
    )
}

/// Runs `after` once its child has mounted, so the root sees every static
/// child before it reconciles the highlight.
struct AfterMount {
    child: AnyView,
    after: Rc<dyn Fn()>,
}

impl View for AfterMount {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let id = self.child.mount(cx);
        (self.after)();
        id
    }
}

/// Props for [`Input`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::command::InputProps;
///
/// let _props = InputProps::builder().label("Search").build();
/// ```
pub struct InputProps {
    pub(crate) label: Option<Prop<String>>,
    pub(crate) placeholder: Option<Prop<String>>,
    pub(crate) disabled: Prop<bool>,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
}

/// Builder for [`InputProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::command::InputProps;
///
/// let _builder = InputProps::builder();
/// ```
#[derive(Default)]
pub struct InputPropsBuilder {
    label: Option<Prop<String>>,
    placeholder: Option<Prop<String>>,
    disabled: Option<Prop<bool>>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
}

impl InputProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::InputProps;
    ///
    /// let _props = InputProps::builder().build();
    /// ```
    pub fn builder() -> InputPropsBuilder {
        InputPropsBuilder::default()
    }
}

impl InputPropsBuilder {
    /// Sets the accessible name of the input.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::InputProps;
    ///
    /// let _props = InputProps::builder().label("Search").build();
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Sets the placeholder shown while the search text is empty.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::InputProps;
    ///
    /// let _props = InputProps::builder()
    ///     .placeholder("Type a command")
    ///     .build();
    /// ```
    pub fn placeholder<M>(mut self, placeholder: impl IntoProp<String, M>) -> Self {
        self.placeholder = Some(placeholder.into_prop());
        self
    }

    /// Sets whether the input is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::InputProps;
    ///
    /// let _props = InputProps::builder().disabled(true).build();
    /// ```
    pub fn disabled<M>(mut self, disabled: impl IntoProp<bool, M>) -> Self {
        self.disabled = Some(disabled.into_prop());
        self
    }

    /// Sets the class binding forwarded to the input element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::InputProps;
    /// use rui_style::Class;
    ///
    /// let _props = InputProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the test identifier used by inspection and tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::InputProps;
    ///
    /// let _props = InputProps::builder().test_id("command-input").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Builds the props with defaults for every unset field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::InputProps;
    ///
    /// let _props = InputProps::builder().build();
    /// ```
    pub fn build(self) -> InputProps {
        InputProps {
            label: self.label,
            placeholder: self.placeholder,
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
        }
    }
}

/// Renders the search field with role `combobox`.
///
/// The field is a real text editor with cursor, selection, clipboard, and IME
/// support. It keeps the keyboard focus while the commands are used and points
/// at the highlighted option through `aria-activedescendant`.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::command::{Input, InputProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(Input(InputProps::builder().label("Search").build()))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Input(props: InputProps) -> impl View {
    component(
        "Command.Input",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let InputProps {
                label,
                placeholder,
                disabled,
                class,
                test_id,
            } = props;
            let context = use_context::<CommandContext>()
                .expect("Command.Input must be placed inside Command.Root");
            let set_value = Rc::clone(&context.set_value);
            let keys = context.clone();
            let mut field = TextField::new()
                .value(context.value.clone())
                .disabled(disabled)
                .on_change(move |text: String| set_value(text))
                .caret_at_end(true)
                .intercept(Rc::new(move |cx| input_key_down(cx, &keys)))
                .class(class)
                .node_ref(context.input.clone());
            if let Some(label) = label {
                field = field.label(label);
            }
            if let Some(placeholder) = placeholder {
                field = field.placeholder(placeholder);
            }
            if let Some(test_id) = test_id {
                field = field.test_id(test_id);
            }
            let input = context.clone();
            PartRoot::patch()
                .role(Some(AccessRole::ComboBox))
                .attr("tabindex", "0")
                .attr("aria-haspopup", "listbox")
                .attr("aria-autocomplete", "list")
                .attr("aria-controls", context.list_id.clone())
                .attr("aria-activedescendant", move || input.highlighted_item_id())
                .finish(Children::new().child(FieldMount {
                    field,
                    kind: FieldKind::SingleLine,
                }))
        },
    )
}

/// Handles navigation and selection keys before the text editor sees them.
fn input_key_down(cx: &mut EventCtx<'_>, context: &CommandContext) -> bool {
    let InputEvent::Key(key) = cx.input() else {
        return false;
    };
    if key.state != KeyState::Pressed || key.is_composing {
        return false;
    }
    if cx.target() != cx.current_target() {
        return false;
    }
    if key.modifiers.shift || key.modifiers.control || key.modifiers.alt || key.modifiers.meta {
        return false;
    }
    match &key.key {
        Key::Named(NamedKey::ArrowDown) | Key::Named(NamedKey::ArrowUp) => {
            cx.prevent_default();
            let delta = if matches!(&key.key, Key::Named(NamedKey::ArrowDown)) {
                1
            } else {
                -1
            };
            let current = context.highlight.get();
            if let Some(next) = context.step(delta, current.as_deref()) {
                context.set_highlight(Some(next));
            }
            true
        }
        Key::Named(NamedKey::Home) | Key::Named(NamedKey::End) => {
            cx.prevent_default();
            if key.repeat {
                return true;
            }
            let end = matches!(&key.key, Key::Named(NamedKey::End));
            if let Some(next) = context.edge(end) {
                context.set_highlight(Some(next));
            }
            true
        }
        Key::Named(NamedKey::Enter) => {
            cx.prevent_default();
            if !key.repeat {
                context.select_highlighted();
            }
            true
        }
        _ => false,
    }
}

/// Props for [`List`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::command::ListProps;
///
/// let _props = ListProps::builder().label("Commands").build();
/// ```
pub struct ListProps {
    pub(crate) label: Option<Prop<String>>,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`ListProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::command::ListProps;
///
/// let _builder = ListProps::builder();
/// ```
#[derive(Default)]
pub struct ListPropsBuilder {
    label: Option<Prop<String>>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl ListProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::ListProps;
    ///
    /// let _props = ListProps::builder().build();
    /// ```
    pub fn builder() -> ListPropsBuilder {
        ListPropsBuilder::default()
    }
}

impl ListPropsBuilder {
    /// Sets the accessible name of the list.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::ListProps;
    ///
    /// let _props = ListProps::builder().label("Commands").build();
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Sets the class binding forwarded to the list element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::ListProps;
    /// use rui_style::Class;
    ///
    /// let _props = ListProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the test identifier used by inspection and tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::ListProps;
    ///
    /// let _props = ListProps::builder().test_id("command-list").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Adopts the first child element instead of rendering an own `div`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::ListProps;
    ///
    /// let _props = ListProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the list.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::command::ListProps;
    ///
    /// let _props = ListProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one child view to the list.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::command::ListProps;
    ///
    /// let _props = ListProps::builder().child(div()).build();
    /// ```
    pub fn child(mut self, child: impl View) -> Self {
        let children = self.children.take().unwrap_or_default().child(child);
        self.children = Some(children);
        self
    }

    /// Builds the props with defaults for every unset field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::ListProps;
    ///
    /// let _props = ListProps::builder().build();
    /// ```
    pub fn build(self) -> ListProps {
        ListProps {
            label: self.label,
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the list with role `listbox`.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::command::{List, ListProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(List(ListProps::builder().label("Commands").build()))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn List(props: ListProps) -> impl View {
    component(
        "Command.List",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let ListProps {
                label,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let context = use_context::<CommandContext>()
                .expect("Command.List must be placed inside Command.Root");
            PartRoot::new(as_child)
                .class(class)
                .role(Some(AccessRole::ListBox))
                .label(label)
                .test_id(test_id)
                .attr("id", context.list_id)
                .finish(children)
        },
    )
}

/// Props for [`Group`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::command::GroupProps;
///
/// let _props = GroupProps::builder().heading("Actions").build();
/// ```
pub struct GroupProps {
    pub(crate) heading: Option<Prop<String>>,
    pub(crate) force_mount: Prop<bool>,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`GroupProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::command::GroupProps;
///
/// let _builder = GroupProps::builder();
/// ```
#[derive(Default)]
pub struct GroupPropsBuilder {
    heading: Option<Prop<String>>,
    force_mount: Option<Prop<bool>>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl GroupProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::GroupProps;
    ///
    /// let _props = GroupProps::builder().build();
    /// ```
    pub fn builder() -> GroupPropsBuilder {
        GroupPropsBuilder::default()
    }
}

impl GroupPropsBuilder {
    /// Sets the heading that names the group.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::GroupProps;
    ///
    /// let _props = GroupProps::builder().heading("Actions").build();
    /// ```
    pub fn heading<M>(mut self, heading: impl IntoProp<String, M>) -> Self {
        self.heading = Some(heading.into_prop());
        self
    }

    /// Keeps the group visible even when none of its items match.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::GroupProps;
    ///
    /// let _props = GroupProps::builder().force_mount(true).build();
    /// ```
    pub fn force_mount<M>(mut self, force_mount: impl IntoProp<bool, M>) -> Self {
        self.force_mount = Some(force_mount.into_prop());
        self
    }

    /// Sets the class binding forwarded to the group element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::GroupProps;
    /// use rui_style::Class;
    ///
    /// let _props = GroupProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the test identifier used by inspection and tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::GroupProps;
    ///
    /// let _props = GroupProps::builder().test_id("actions").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Adopts the first child element instead of rendering an own `div`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::GroupProps;
    ///
    /// let _props = GroupProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the group.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::command::GroupProps;
    ///
    /// let _props = GroupProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one child view to the group.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::command::GroupProps;
    ///
    /// let _props = GroupProps::builder().child(div()).build();
    /// ```
    pub fn child(mut self, child: impl View) -> Self {
        let children = self.children.take().unwrap_or_default().child(child);
        self.children = Some(children);
        self
    }

    /// Builds the props with defaults for every unset field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::GroupProps;
    ///
    /// let _props = GroupProps::builder().build();
    /// ```
    pub fn build(self) -> GroupProps {
        GroupProps {
            heading: self.heading,
            force_mount: self.force_mount.unwrap_or(Prop::Value(false)),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders a group with role `group`, named by its optional heading.
///
/// A group without a visible item hides itself together with its heading,
/// unless `force_mount` is true. With `as_child`, the heading renders as a
/// sibling before the adopted element, because a child patch cannot inject a
/// heading into an adopted element.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::command::{Group, GroupProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(Group(GroupProps::builder().heading("Actions").build()))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Group(props: GroupProps) -> impl View {
    component(
        "Command.Group",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let GroupProps {
                heading,
                force_mount,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let context = use_context::<CommandContext>()
                .expect("Command.Group must be placed inside Command.Root");
            let token = next_id_prefix("command-group");
            let heading_id = format!("{token}-heading");
            let has_heading = heading.is_some();
            provide_context(GroupScope(Some(token.clone())));
            let visible: Rc<dyn Fn() -> bool> = {
                let context = context.clone();
                let token = token.clone();
                let force_mount = force_mount.clone();
                Rc::new(move || {
                    if force_mount.get() {
                        return true;
                    }
                    context.items.get().iter().any(|item| {
                        item.group.as_deref() == Some(token.as_str()) && context.item_visible(item)
                    })
                })
            };
            let visible_group = Rc::clone(&visible);
            let mut root = PartRoot::new(as_child)
                .class(class)
                .role(Some(AccessRole::Group))
                .test_id(test_id)
                .class(move || {
                    if visible_group() {
                        Class::EMPTY
                    } else {
                        hidden_class()
                    }
                });
            if has_heading {
                root = root.attr("aria-labelledby", heading_id.clone());
            }
            if as_child {
                let patched = root.finish(children);
                match heading {
                    Some(heading) => AnyView::new(
                        Children::new()
                            .child(
                                div()
                                    .class(move || {
                                        if visible() {
                                            Class::EMPTY
                                        } else {
                                            hidden_class()
                                        }
                                    })
                                    .role(AccessRole::Heading)
                                    .attr("id", heading_id)
                                    .child(text(heading)),
                            )
                            .child(patched),
                    ),
                    None => patched,
                }
            } else {
                let content = match heading {
                    Some(heading) => Children::new()
                        .child(
                            div()
                                .role(AccessRole::Heading)
                                .attr("id", heading_id)
                                .child(text(heading)),
                        )
                        .child(children),
                    None => children,
                };
                root.finish(content)
            }
        },
    )
}

/// Props for [`Item`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::command::ItemProps;
///
/// let _props = ItemProps::builder().value("copy").build();
/// ```
pub struct ItemProps {
    pub(crate) value: String,
    pub(crate) keywords: Vec<String>,
    pub(crate) disabled: Prop<bool>,
    pub(crate) on_select: Callback<String>,
    pub(crate) force_mount: Prop<bool>,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`ItemProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::command::ItemProps;
///
/// let _builder = ItemProps::builder().value("copy");
/// ```
#[derive(Default)]
pub struct ItemPropsBuilder {
    value: Option<String>,
    keywords: Vec<String>,
    disabled: Option<Prop<bool>>,
    on_select: Option<Callback<String>>,
    force_mount: Option<Prop<bool>>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl ItemProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("copy").build();
    /// ```
    pub fn builder() -> ItemPropsBuilder {
        ItemPropsBuilder::default()
    }
}

impl ItemPropsBuilder {
    /// Sets the value that identifies the item and is filtered by default.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("copy").build();
    /// ```
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    /// Replaces the optional keywords the filter also matches.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::ItemProps;
    ///
    /// let _props = ItemProps::builder()
    ///     .value("copy")
    ///     .keywords(["clipboard", "duplicate"])
    ///     .build();
    /// ```
    pub fn keywords<I, S>(mut self, keywords: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.keywords = keywords.into_iter().map(Into::into).collect();
        self
    }

    /// Appends one keyword the filter also matches.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("copy").keyword("clipboard").build();
    /// ```
    pub fn keyword(mut self, keyword: impl Into<String>) -> Self {
        self.keywords.push(keyword.into());
        self
    }

    /// Sets whether the item is disabled and skipped by navigation.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("paste").disabled(true).build();
    /// ```
    pub fn disabled<M>(mut self, disabled: impl IntoProp<bool, M>) -> Self {
        self.disabled = Some(disabled.into_prop());
        self
    }

    /// Sets the callback fired with the item value when the item is selected.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::ItemProps;
    ///
    /// let _props = ItemProps::builder()
    ///     .value("copy")
    ///     .on_select(|value: String| {
    ///         assert_eq!(value, "copy");
    ///     })
    ///     .build();
    /// ```
    pub fn on_select<M>(mut self, callback: impl IntoCallback<String, M>) -> Self {
        self.on_select = Some(callback.into_callback());
        self
    }

    /// Keeps the item visible even when it does not match the search.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("copy").force_mount(true).build();
    /// ```
    pub fn force_mount<M>(mut self, force_mount: impl IntoProp<bool, M>) -> Self {
        self.force_mount = Some(force_mount.into_prop());
        self
    }

    /// Sets the class binding forwarded to the item element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::ItemProps;
    /// use rui_style::Class;
    ///
    /// let _props = ItemProps::builder().value("copy").class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the test identifier used by inspection and tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("copy").test_id("copy").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Adopts the first child element instead of rendering an own `div`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("copy").as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the item; without children the item
    /// renders its value as text.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::command::ItemProps;
    ///
    /// let _props = ItemProps::builder()
    ///     .value("copy")
    ///     .children(Children::new())
    ///     .build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one child view to the item.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::command::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("copy").child(div()).build();
    /// ```
    pub fn child(mut self, child: impl View) -> Self {
        let children = self.children.take().unwrap_or_default().child(child);
        self.children = Some(children);
        self
    }

    /// Builds the props with defaults for every unset field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("copy").build();
    /// ```
    pub fn build(self) -> ItemProps {
        ItemProps {
            value: self.value.unwrap_or_default(),
            keywords: self.keywords,
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            on_select: self
                .on_select
                .unwrap_or_else(|| Callback::new(|_: String| {})),
            force_mount: self.force_mount.unwrap_or(Prop::Value(false)),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders one option with role `option`, outside the tab order.
///
/// Hovering moves the highlight, and clicking selects the item while keeping
/// focus on the input. `aria-selected` and `data-selected` mark the highlighted
/// option; `data-disabled` and `aria-disabled` expose the disabled state.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::command::{Item, ItemProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(Item(ItemProps::builder().value("copy").build()))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Item(props: ItemProps) -> impl View {
    component(
        "Command.Item",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let ItemProps {
                value,
                keywords,
                disabled,
                on_select,
                force_mount,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let context = use_context::<CommandContext>()
                .expect("Command.Item must be placed inside Command.Root");
            let group = use_context::<GroupScope>().and_then(|scope| scope.0);
            let id = next_id_prefix("command-option");
            let node = NodeRef::new();
            let entry = ItemEntry {
                id: id.clone(),
                value: value.clone(),
                keywords,
                disabled: disabled.clone(),
                force_mount,
                on_select,
                group,
                node: node.clone(),
            };
            context.items.update(|items| items.push(entry.clone()));
            on_cleanup({
                let context = context.clone();
                let id = id.clone();
                move || {
                    context
                        .items
                        .update(|items| items.retain(|item| item.id != id));
                }
            });
            let content = if children.is_empty() {
                Children::new().child(text(value.clone()))
            } else {
                children
            };
            let selected = {
                let context = context.clone();
                let value = value.clone();
                move || context.highlight.get().as_deref() == Some(value.as_str())
            };
            PartRoot::new(as_child)
                .class(class)
                .class({
                    let context = context.clone();
                    let entry = entry.clone();
                    move || {
                        if context.item_visible(&entry) {
                            Class::EMPTY
                        } else {
                            hidden_class()
                        }
                    }
                })
                .role(Some(AccessRole::Option))
                .test_id(test_id)
                .node_ref(node)
                .attr("id", id)
                .attr("tabindex", "-1")
                .attr("aria-selected", {
                    let selected = selected.clone();
                    move || if selected() { "true" } else { "false" }
                })
                .attr("data-selected", {
                    let selected = selected.clone();
                    move || selected()
                })
                .attr("data-highlighted", {
                    let selected = selected.clone();
                    move || selected()
                })
                .attr("disabled", {
                    let disabled = disabled.clone();
                    move || disabled.get()
                })
                .attr("aria-disabled", {
                    let disabled = disabled.clone();
                    move || disabled.get()
                })
                .attr("data-disabled", {
                    let disabled = disabled.clone();
                    move || disabled.get()
                })
                // `Move` rather than `PointerEnter`: a list that shifts under a
                // resting pointer would otherwise steal the highlight.
                .on(Event::Move, {
                    let context = context.clone();
                    let entry = entry.clone();
                    move |_cx| {
                        if entry.disabled.get()
                            || !context.item_visible(&entry)
                            || context.highlight.get().as_deref() == Some(entry.value.as_str())
                        {
                            return;
                        }
                        context.set_highlight(Some(entry.value.clone()));
                    }
                })
                .on(Event::Press, {
                    let context = context.clone();
                    move |_cx| context.focus_input()
                })
                .on(Event::Click, {
                    let context = context.clone();
                    let entry = entry.clone();
                    move |cx| {
                        if cx.is_default_prevented()
                            || entry.disabled.get()
                            || !context.item_visible(&entry)
                        {
                            return;
                        }
                        context.set_highlight(Some(entry.value.clone()));
                        entry.on_select.call(entry.value.clone());
                        context.focus_input();
                    }
                })
                .finish(content)
        },
    )
}

/// Props shared by [`Empty`], [`Loading`], and [`Separator`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::command::PartProps;
///
/// let _props = PartProps::builder().test_id("empty").build();
/// ```
pub struct PartProps {
    pub(crate) class: Prop<Class>,
    pub(crate) label: Option<Prop<String>>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`PartProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::command::PartProps;
///
/// let _builder = PartProps::builder();
/// ```
#[derive(Default)]
pub struct PartPropsBuilder {
    class: Option<Prop<Class>>,
    label: Option<Prop<String>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl PartProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::PartProps;
    ///
    /// let _props = PartProps::builder().build();
    /// ```
    pub fn builder() -> PartPropsBuilder {
        PartPropsBuilder::default()
    }
}

impl PartPropsBuilder {
    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::PartProps;
    /// use rui_style::Class;
    ///
    /// let _props = PartProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the accessible name.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::PartProps;
    ///
    /// let _props = PartProps::builder().label("No results").build();
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Sets the test identifier used by inspection and tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::PartProps;
    ///
    /// let _props = PartProps::builder().test_id("empty").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Adopts the first child element instead of rendering an own `div`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::PartProps;
    ///
    /// let _props = PartProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the part.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::command::PartProps;
    ///
    /// let _props = PartProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one child view to the part.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::command::PartProps;
    ///
    /// let _props = PartProps::builder().child(div()).build();
    /// ```
    pub fn child(mut self, child: impl View) -> Self {
        let children = self.children.take().unwrap_or_default().child(child);
        self.children = Some(children);
        self
    }

    /// Builds the props with defaults for every unset field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::command::PartProps;
    ///
    /// let _props = PartProps::builder().build();
    /// ```
    pub fn build(self) -> PartProps {
        PartProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            label: self.label,
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Props for [`Empty`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::command::EmptyProps;
///
/// let _props = EmptyProps::builder().test_id("empty").build();
/// ```
pub type EmptyProps = PartProps;

/// Builder for [`EmptyProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::command::EmptyPropsBuilder;
///
/// let _builder = EmptyPropsBuilder::default();
/// ```
pub type EmptyPropsBuilder = PartPropsBuilder;

/// Renders its children while no item is visible.
///
/// The part has role `status` and `aria-live="polite"`, so assistive
/// technology announces it when it appears.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::command::{Empty, PartProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(Empty(PartProps::builder().build()))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Empty(props: PartProps) -> impl View {
    component(
        "Command.Empty",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = use_context::<CommandContext>()
                .expect("Command.Empty must be placed inside Command.Root");
            PartRoot::new(props.as_child)
                .class(props.class)
                .class(move || {
                    if context.has_visible_item() {
                        hidden_class()
                    } else {
                        Class::EMPTY
                    }
                })
                .role(Some(AccessRole::Status))
                .label(props.label)
                .test_id(props.test_id)
                .attr("aria-live", "polite")
                .finish(props.children)
        },
    )
}

/// Props for [`Loading`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::command::LoadingProps;
///
/// let _props = LoadingProps::builder().test_id("loading").build();
/// ```
pub type LoadingProps = PartProps;

/// Builder for [`LoadingProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::command::LoadingPropsBuilder;
///
/// let _builder = LoadingPropsBuilder::default();
/// ```
pub type LoadingPropsBuilder = PartPropsBuilder;

/// Renders a loading message that the app mounts while results are pending.
///
/// The part has role `status` and `aria-live="polite"`, so assistive
/// technology announces it when it appears.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::command::{Loading, PartProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(Loading(PartProps::builder().build()))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Loading(props: PartProps) -> impl View {
    component(
        "Command.Loading",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            use_context::<CommandContext>()
                .expect("Command.Loading must be placed inside Command.Root");
            PartRoot::new(props.as_child)
                .class(props.class)
                .role(Some(AccessRole::Status))
                .label(props.label)
                .test_id(props.test_id)
                .attr("aria-live", "polite")
                .finish(props.children)
        },
    )
}

/// Props for [`Separator`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::command::SeparatorProps;
///
/// let _props = SeparatorProps::builder().test_id("separator").build();
/// ```
pub type SeparatorProps = PartProps;

/// Builder for [`SeparatorProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::command::SeparatorPropsBuilder;
///
/// let _builder = SeparatorPropsBuilder::default();
/// ```
pub type SeparatorPropsBuilder = PartPropsBuilder;

/// Renders a separator with role `separator` that hides during a search.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::command::{PartProps, Root, RootProps, Separator};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(Separator(PartProps::builder().build()))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Separator(props: PartProps) -> impl View {
    component(
        "Command.Separator",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = use_context::<CommandContext>()
                .expect("Command.Separator must be placed inside Command.Root");
            PartRoot::new(props.as_child)
                .class(props.class)
                .class(move || {
                    if context.value.get().trim().is_empty() {
                        Class::EMPTY
                    } else {
                        hidden_class()
                    }
                })
                .role(Some(AccessRole::Separator))
                .label(props.label)
                .test_id(props.test_id)
                .finish(props.children)
        },
    )
}
