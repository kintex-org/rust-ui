//! Select primitive: a value picker with an anchored listbox.
//!
//! - Parts: [`Root`](crate::select::Root) (state), [`Trigger`](crate::select::Trigger)
//!   (role `combobox`), [`Value`](crate::select::Value) (the displayed label),
//!   [`Content`](crate::select::Content) (role `listbox`), and
//!   [`Item`](crate::select::Item) (role `option`)
//! - Keyboard: Down/Up move through the enabled entries, Home/End jump to the
//!   first/last, type-ahead jumps by label through a timer-reset buffer; while
//!   the list is closed the arrows and type-ahead change the value directly,
//!   while it is open they move the highlight and Enter or Space commits it.
//!   A disabled entry is neither highlighted on open nor committed
//! - State: controlled via `value` or uncontrolled via `default_value`; entries
//!   expose `aria-selected`, `data-highlighted`, and `data-state`
//!
//! The list opens on the overlay layer and positions itself so the selected
//! entry is aligned to the trigger ([`ListPosition::ItemAligned`](crate::select::ListPosition::ItemAligned)); without a
//! selected entry or a known item height it falls back to plain anchored
//! placement ([`ListPosition::Popper`](crate::select::ListPosition::Popper)). Keyboard focus stays on the trigger,
//! which points at the highlighted entry through `aria-activedescendant`.
//!
//! # Example
//!
//! ```rust
//! use rui_core::tree::UiTree;
//! use rui_core::view::Children;
//! use rui_primitives::select::{Content, ContentProps, Item, ItemProps, Root, RootProps, Trigger, TriggerProps, Value, ValueProps};
//!
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(Root(
//!     RootProps::builder()
//!         .default_value("medium")
//!         .children(
//!             Children::new()
//!                 .child(Trigger(
//!                     TriggerProps::builder()
//!                         .label("Size")
//!                         .child(Value(ValueProps::builder().placeholder("Pick a size").build()))
//!                         .build(),
//!                 ))
//!                 .child(Content(
//!                     ContentProps::builder()
//!                         .children(Children::new().child(Item(
//!                             ItemProps::builder().value("medium").label("Medium").build(),
//!                         )))
//!                         .build(),
//!                 )),
//!         )
//!         .build(),
//! ));
//! assert!(tree.node(root).is_some());
//! ```

use std::rc::Rc;

use rui_core::access::AccessRole;
use rui_core::events::{Event, EventCtx, InputEvent, Key, KeyState, NamedKey};
use rui_core::reactive::{
    Callback, IntoCallback, IntoProp, Prop, Signal, on_cleanup, provide_context, signal,
    use_context,
};
use rui_core::view::{Children, NodeRef, SourceLocation, View, component, text};
use rui_style::Class;

use crate::field::{connect_control, inherit_disabled, invalid_attributes};
use crate::popper::{Align, DismissReason, Popper, PopperProps, Side, placed_panel};
use crate::roving::{Orientation, RovingGroup, RovingItem};
use crate::shared::{
    PartRoot, Typeahead, controllable, edge_enabled, hidden_class, id_slice, is_primary_pointer,
    next_id_prefix, prefix_enabled, step_enabled, translate_y_class,
};

/// Gap between the trigger and the list in logical pixels.
const ITEM_GAP: f32 = 4.0;

/// How the list aligns to the trigger.
///
/// # Example
///
/// ```rust
/// use rui_primitives::select::ListPosition;
///
/// assert_ne!(ListPosition::ItemAligned, ListPosition::Popper);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ListPosition {
    /// Shift the list so the selected entry covers the trigger.
    #[default]
    ItemAligned,
    /// Place the list next to the trigger, starting at the first entry.
    Popper,
}

impl ListPosition {
    /// Returns the `data-position` value of this mode.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::ListPosition;
    ///
    /// assert_eq!(ListPosition::ItemAligned.as_str(), "item-aligned");
    /// ```
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ItemAligned => "item-aligned",
            Self::Popper => "popper",
        }
    }
}

/// Context that [`Root`](crate::select::Root) provides to its parts.
#[derive(Clone)]
pub(crate) struct SelectContext {
    value: Prop<String>,
    set_value: Rc<dyn Fn(String)>,
    open: Prop<bool>,
    set_open: Rc<dyn Fn(bool)>,
    highlight: Signal<Option<String>>,
    group: RovingGroup,
    trigger: NodeRef,
    id_prefix: String,
    disabled: Prop<bool>,
    placeholder: Prop<String>,
    typeahead: Typeahead,
}

impl SelectContext {
    /// Returns the DOM id of the listbox element.
    fn content_id(&self) -> String {
        format!("{}-listbox", self.id_prefix)
    }

    /// Returns the DOM id of an option element.
    fn item_id(&self, value: &str) -> String {
        format!("{}-option-{}", self.id_prefix, id_slice(value))
    }

    /// Opens the list and highlights the selected entry. A selection whose
    /// entry is disabled or gone is not highlighted; the highlight falls back
    /// to the first enabled entry, as with an empty selection.
    fn open(&self) {
        let items = self.group.items();
        let selected = self.value.get();
        let target = if selected.is_empty() {
            edge_enabled(&items, false)
        } else {
            items
                .iter()
                .find(|item| item.value == selected && !item.disabled.get())
                .map(|item| item.value.clone())
                .or_else(|| edge_enabled(&items, false))
        };
        (self.set_open)(true);
        self.highlight.set(target);
        self.trigger.focus();
    }

    /// Closes the list and keeps the focus on the trigger.
    fn close(&self) {
        (self.set_open)(false);
        self.highlight.set(None);
        self.trigger.focus();
    }

    /// Commits `value` and closes the list. An entry that is disabled or no
    /// longer registered (it became disabled while highlighted) is ignored.
    fn commit(&self, value: String) {
        let committed = self
            .group
            .items()
            .iter()
            .any(|item| item.value == value && !item.disabled.get());
        if !committed {
            return;
        }
        (self.set_value)(value);
        self.close();
    }
}

/// Returns the index of the selected entry and the shift that moves it over the
/// trigger, or `None` when the list uses plain anchored placement.
fn item_alignment(context: &SelectContext, item_height: f32) -> Option<(usize, f32)> {
    // The bounds are not reactive, so the result is recomputed whenever the
    // open state or the selection changes, which is when the list appears.
    let _ = context.open.get();
    if item_height <= 0.0 {
        return None;
    }
    let selected = context.value.get();
    if selected.is_empty() {
        return None;
    }
    let items = context.group.items();
    let index = items.iter().position(|item| item.value == selected)?;
    let trigger = context.trigger.bounds()?;
    Some((
        index,
        -(trigger.size.height + ITEM_GAP + index as f32 * item_height),
    ))
}

/// Class that shifts the list so the selected entry covers the trigger.
fn item_aligned_class(context: &SelectContext, item_height: f32) -> Class {
    match item_alignment(context, item_height) {
        Some((_, shift)) => translate_y_class(shift),
        None => Class::EMPTY,
    }
}

/// Returns whether the list aligns to the selected entry.
fn is_item_aligned(context: &SelectContext, item_height: f32) -> bool {
    item_alignment(context, item_height).is_some()
}

/// Props for [`Root`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::select::RootProps;
///
/// let _props = RootProps::builder().default_value("medium").build();
/// ```
pub struct RootProps {
    pub(crate) value: Option<Prop<String>>,
    pub(crate) default_value: String,
    pub(crate) on_value_change: Callback<String>,
    pub(crate) open: Option<Prop<bool>>,
    pub(crate) default_open: bool,
    pub(crate) on_open_change: Callback<bool>,
    pub(crate) disabled: Prop<bool>,
    pub(crate) placeholder: Prop<String>,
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
/// use rui_primitives::select::RootProps;
///
/// let _builder = RootProps::builder();
/// ```
#[derive(Default)]
pub struct RootPropsBuilder {
    value: Option<Prop<String>>,
    default_value: Option<String>,
    on_value_change: Option<Callback<String>>,
    open: Option<Prop<bool>>,
    default_open: bool,
    on_open_change: Option<Callback<bool>>,
    disabled: Option<Prop<bool>>,
    placeholder: Option<Prop<String>>,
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
    /// use rui_primitives::select::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn builder() -> RootPropsBuilder {
        RootPropsBuilder::default()
    }
}

impl RootPropsBuilder {
    /// Sets the controlled selected value.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::select::RootProps;
    ///
    /// let value = signal(String::from("medium"));
    /// let _props = RootProps::builder().value(value).build();
    /// ```
    pub fn value<M>(mut self, value: impl IntoProp<String, M>) -> Self {
        self.value = Some(value.into_prop());
        self
    }

    /// Sets the initial selected value of an uncontrolled select.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::RootProps;
    ///
    /// let _props = RootProps::builder().default_value("large").build();
    /// ```
    pub fn default_value(mut self, value: impl Into<String>) -> Self {
        self.default_value = Some(value.into());
        self
    }

    /// Sets the callback fired with the newly selected value.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::RootProps;
    ///
    /// let _props = RootProps::builder().on_value_change(|value: String| {
    ///     assert_eq!(value, "medium");
    /// });
    /// ```
    pub fn on_value_change<M>(mut self, callback: impl IntoCallback<String, M>) -> Self {
        self.on_value_change = Some(callback.into_callback());
        self
    }

    /// Sets the controlled open state.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::select::RootProps;
    ///
    /// let open = signal(false);
    /// let _props = RootProps::builder().open(open).build();
    /// ```
    pub fn open<M>(mut self, open: impl IntoProp<bool, M>) -> Self {
        self.open = Some(open.into_prop());
        self
    }

    /// Sets the initial open state of an uncontrolled list.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::RootProps;
    ///
    /// let _props = RootProps::builder().default_open(true).build();
    /// ```
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }

    /// Sets the callback fired with the requested open state.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::RootProps;
    ///
    /// let _props = RootProps::builder().on_open_change(|_open| {}).build();
    /// ```
    pub fn on_open_change<M>(mut self, callback: impl IntoCallback<bool, M>) -> Self {
        self.on_open_change = Some(callback.into_callback());
        self
    }

    /// Sets whether the select is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::RootProps;
    ///
    /// let _props = RootProps::builder().disabled(true).build();
    /// ```
    pub fn disabled<M>(mut self, disabled: impl IntoProp<bool, M>) -> Self {
        self.disabled = Some(disabled.into_prop());
        self
    }

    /// Sets the placeholder shown while no entry is selected.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::RootProps;
    ///
    /// let _props = RootProps::builder().placeholder("Pick a size").build();
    /// ```
    pub fn placeholder<M>(mut self, placeholder: impl IntoProp<String, M>) -> Self {
        self.placeholder = Some(placeholder.into_prop());
        self
    }

    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::RootProps;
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
    /// use rui_primitives::select::RootProps;
    ///
    /// let _props = RootProps::builder().test_id("size").build();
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
    /// use rui_primitives::select::RootProps;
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
    /// use rui_primitives::select::RootProps;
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
    /// use rui_primitives::select::RootProps;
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
    /// use rui_primitives::select::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn build(self) -> RootProps {
        RootProps {
            value: self.value,
            default_value: self.default_value.unwrap_or_default(),
            on_value_change: self
                .on_value_change
                .unwrap_or_else(|| Callback::new(|_| {})),
            open: self.open,
            default_open: self.default_open,
            on_open_change: self.on_open_change.unwrap_or_else(|| Callback::new(|_| {})),
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            placeholder: self.placeholder.unwrap_or(Prop::Value(String::new())),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the select root and provides the context its parts read.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::select::{Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(RootProps::builder().build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Root(props: RootProps) -> impl View {
    component(
        "Select.Root",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let RootProps {
                value,
                default_value,
                on_value_change,
                open,
                default_open,
                on_open_change,
                disabled,
                placeholder,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let value = controllable(value, default_value, on_value_change);
            let open = controllable(open, default_open, on_open_change);
            let trigger = NodeRef::new();
            provide_context(SelectContext {
                value: value.read.clone(),
                set_value: Rc::clone(&value.write),
                open: open.read.clone(),
                set_open: Rc::clone(&open.write),
                highlight: signal(None),
                group: RovingGroup::new(Orientation::Vertical, true),
                trigger,
                id_prefix: next_id_prefix("select"),
                disabled: disabled.clone(),
                placeholder,
                typeahead: Typeahead::new(),
            });
            PartRoot::new(as_child)
                .class(class)
                .test_id(test_id)
                .attr("data-disabled", move || disabled.get())
                .finish(children)
        },
    )
}

/// Props for [`Trigger`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::select::TriggerProps;
///
/// let _props = TriggerProps::builder().label("Size").build();
/// ```
pub struct TriggerProps {
    pub(crate) label: Option<Prop<String>>,
    pub(crate) disabled: Prop<bool>,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`TriggerProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::select::TriggerProps;
///
/// let _builder = TriggerProps::builder();
/// ```
#[derive(Default)]
pub struct TriggerPropsBuilder {
    label: Option<Prop<String>>,
    disabled: Option<Prop<bool>>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl TriggerProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().build();
    /// ```
    pub fn builder() -> TriggerPropsBuilder {
        TriggerPropsBuilder::default()
    }
}

impl TriggerPropsBuilder {
    /// Sets the accessible name of the trigger.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().label("Size").build();
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Sets whether the trigger is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().disabled(true).build();
    /// ```
    pub fn disabled<M>(mut self, disabled: impl IntoProp<bool, M>) -> Self {
        self.disabled = Some(disabled.into_prop());
        self
    }

    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::TriggerProps;
    /// use rui_style::Class;
    ///
    /// let _props = TriggerProps::builder().class(Class::EMPTY).build();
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
    /// use rui_primitives::select::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().test_id("size-trigger").build();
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
    /// use rui_primitives::select::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children of the trigger.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::select::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one child view to the trigger.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::select::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().child(div()).build();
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
    /// use rui_primitives::select::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().build();
    /// ```
    pub fn build(self) -> TriggerProps {
        TriggerProps {
            label: self.label,
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the trigger with role `combobox`.
///
/// The trigger keeps the keyboard focus while the list is open and points at
/// the highlighted entry through `aria-activedescendant`.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::select::{Root, RootProps, Trigger, TriggerProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(Trigger(TriggerProps::builder().label("Size").build()))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Trigger(props: TriggerProps) -> impl View {
    component(
        "Select.Trigger",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let TriggerProps {
                label,
                disabled,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let context = use_context::<SelectContext>()
                .expect("Select.Trigger must be placed inside Select.Root");
            let disabled = inherit_disabled(disabled);
            let field = connect_control(None);
            let node_ref = context.trigger.clone();
            let open = context.open.clone();
            let context_for_press = context.clone();
            let context_for_key = context.clone();
            let disabled_for_press = disabled.clone();
            let disabled_for_key = disabled.clone();

            PartRoot::new(as_child)
                .class(class)
                .role(Some(AccessRole::ComboBox))
                .label(label)
                .test_id(test_id)
                .node_ref(node_ref)
                .attrs(field)
                .attrs(invalid_attributes())
                .attr("tabindex", "0")
                .attr("aria-haspopup", "listbox")
                .attr("aria-expanded", {
                    let open = open.clone();
                    move || if open.get() { "true" } else { "false" }
                })
                .attr("aria-controls", context.content_id())
                .attr("aria-activedescendant", {
                    let context = context.clone();
                    move || -> Option<String> {
                        if !context.open.get() {
                            return None;
                        }
                        context.highlight.get().map(|value| context.item_id(&value))
                    }
                })
                .attr("data-state", {
                    let open = open.clone();
                    move || if open.get() { "open" } else { "closed" }
                })
                .attr("data-placeholder", {
                    let context = context.clone();
                    move || context.value.get().is_empty()
                })
                .attr("disabled", {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    move || disabled.get() || context.disabled.get()
                })
                .attr("data-disabled", {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    move || disabled.get() || context.disabled.get()
                })
                .on(Event::Press, move |cx| {
                    if !is_primary_pointer(cx)
                        || disabled_for_press.get()
                        || context_for_press.disabled.get()
                    {
                        return;
                    }
                    if context_for_press.open.get() {
                        context_for_press.close();
                    } else {
                        context_for_press.open();
                    }
                })
                .on(Event::KeyDown, move |cx| {
                    if disabled_for_key.get() || context_for_key.disabled.get() {
                        return;
                    }
                    select_key_down(cx, &context_for_key);
                })
                .finish(children)
        },
    )
}

/// Handles a key press on the focused trigger.
fn select_key_down(cx: &mut EventCtx<'_>, context: &SelectContext) {
    let InputEvent::Key(key) = cx.input() else {
        return;
    };
    if key.state != KeyState::Pressed || cx.target() != cx.current_target() {
        return;
    }
    let open = context.open.get();
    match &key.key {
        Key::Named(NamedKey::ArrowDown) | Key::Named(NamedKey::ArrowUp) => {
            cx.prevent_default();
            // A held key keeps moving through the open list but does not run
            // through the values of a closed select.
            if key.repeat && !open {
                return;
            }
            let delta = if matches!(&key.key, Key::Named(NamedKey::ArrowDown)) {
                1
            } else {
                -1
            };
            let items = context.group.items();
            let current = if open {
                context.highlight.get()
            } else {
                Some(context.value.get())
            };
            if let Some(next) = step_enabled(&items, current.as_deref(), delta) {
                if open {
                    context.highlight.set(Some(next));
                } else {
                    (context.set_value)(next.clone());
                    context.highlight.set(Some(next));
                }
            }
        }
        Key::Named(NamedKey::Home) | Key::Named(NamedKey::End) => {
            cx.prevent_default();
            if key.repeat {
                return;
            }
            let end = matches!(&key.key, Key::Named(NamedKey::End));
            let items = context.group.items();
            if let Some(next) = edge_enabled(&items, end) {
                if open {
                    context.highlight.set(Some(next));
                } else {
                    (context.set_value)(next.clone());
                    context.highlight.set(Some(next));
                }
            }
        }
        Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Space) => {
            cx.prevent_default();
            if key.repeat {
                return;
            }
            if open {
                if let Some(value) = context.highlight.get() {
                    context.commit(value);
                }
            } else {
                context.open();
            }
        }
        _ => {
            if let Some(query) = context.typeahead.feed(cx, key) {
                let items = context.group.items();
                let current = if open {
                    context.highlight.get()
                } else {
                    Some(context.value.get())
                };
                if let Some(next) = prefix_enabled(&items, &query, current.as_deref()) {
                    cx.prevent_default();
                    if open {
                        context.highlight.set(Some(next));
                    } else {
                        (context.set_value)(next.clone());
                        context.highlight.set(Some(next));
                    }
                }
            }
        }
    }
}

/// Props for [`Value`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::select::ValueProps;
///
/// let _props = ValueProps::builder().build();
/// ```
pub struct ValueProps {
    pub(crate) placeholder: Option<Prop<String>>,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
}

/// Builder for [`ValueProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::select::ValueProps;
///
/// let _builder = ValueProps::builder();
/// ```
#[derive(Default)]
pub struct ValuePropsBuilder {
    placeholder: Option<Prop<String>>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
}

impl ValueProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::ValueProps;
    ///
    /// let _props = ValueProps::builder().build();
    /// ```
    pub fn builder() -> ValuePropsBuilder {
        ValuePropsBuilder::default()
    }
}

impl ValuePropsBuilder {
    /// Sets the placeholder shown while no entry is selected; it overrides the
    /// placeholder of the root.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::ValueProps;
    ///
    /// let _props = ValueProps::builder().placeholder("Pick a size").build();
    /// ```
    pub fn placeholder<M>(mut self, placeholder: impl IntoProp<String, M>) -> Self {
        self.placeholder = Some(placeholder.into_prop());
        self
    }

    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::ValueProps;
    /// use rui_style::Class;
    ///
    /// let _props = ValueProps::builder().class(Class::EMPTY).build();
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
    /// use rui_primitives::select::ValueProps;
    ///
    /// let _props = ValueProps::builder().test_id("size-value").build();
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
    /// use rui_primitives::select::ValueProps;
    ///
    /// let _props = ValueProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Builds the props with defaults for every unset field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::ValueProps;
    ///
    /// let _props = ValueProps::builder().build();
    /// ```
    pub fn build(self) -> ValueProps {
        ValueProps {
            placeholder: self.placeholder,
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
        }
    }
}

/// Renders the selected label, or the placeholder while nothing is selected.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::select::{Root, RootProps, Trigger, TriggerProps, Value, ValueProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(Trigger(
///             TriggerProps::builder()
///                 .label("Size")
///                 .child(Value(ValueProps::builder().placeholder("Pick a size").build()))
///                 .build(),
///         ))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Value(props: ValueProps) -> impl View {
    component(
        "Select.Value",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let ValueProps {
                placeholder,
                class,
                test_id,
                as_child,
            } = props;
            let context = use_context::<SelectContext>()
                .expect("Select.Value must be placed inside Select.Root");
            let placeholder = placeholder.unwrap_or_else(|| context.placeholder.clone());
            let label = {
                let context = context.clone();
                Prop::closure(move || -> String {
                    let value = context.value.get();
                    if value.is_empty() {
                        return placeholder.get();
                    }
                    let items = context.group.items();
                    items
                        .iter()
                        .find(|item| item.value == value)
                        .map(|item| item.label.get())
                        .unwrap_or_else(|| value.clone())
                })
            };
            let empty = move || context.value.get().is_empty();
            PartRoot::new(as_child)
                .class(class)
                .test_id(test_id)
                .attr("data-placeholder", empty)
                .finish(Children::new().child(text(label)))
        },
    )
}

/// Props for [`Content`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::select::ContentProps;
///
/// let _props = ContentProps::builder().item_height(32.0).build();
/// ```
pub struct ContentProps {
    pub(crate) position: ListPosition,
    pub(crate) item_height: f32,
    pub(crate) offset: f32,
    pub(crate) padding: f32,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) children: Children,
}

/// Builder for [`ContentProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::select::ContentProps;
///
/// let _builder = ContentProps::builder();
/// ```
#[derive(Default)]
pub struct ContentPropsBuilder {
    position: Option<ListPosition>,
    item_height: Option<f32>,
    offset: Option<f32>,
    padding: Option<f32>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    children: Option<Children>,
}

impl ContentProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::ContentProps;
    ///
    /// let _props = ContentProps::builder().build();
    /// ```
    pub fn builder() -> ContentPropsBuilder {
        ContentPropsBuilder::default()
    }
}

impl ContentPropsBuilder {
    /// Sets how the list aligns to the trigger.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::{ContentProps, ListPosition};
    ///
    /// let _props = ContentProps::builder().position(ListPosition::Popper).build();
    /// ```
    pub fn position(mut self, position: ListPosition) -> Self {
        self.position = Some(position);
        self
    }

    /// Sets the height of one entry in logical pixels, used by the item-aligned
    /// placement; `0` disables the alignment.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::ContentProps;
    ///
    /// let _props = ContentProps::builder().item_height(32.0).build();
    /// ```
    pub fn item_height(mut self, height: f32) -> Self {
        self.item_height = Some(height);
        self
    }

    /// Sets the gap between trigger and list in logical pixels.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::ContentProps;
    ///
    /// let _props = ContentProps::builder().offset(6.0).build();
    /// ```
    pub fn offset(mut self, offset: f32) -> Self {
        self.offset = Some(offset);
        self
    }

    /// Sets the minimum distance to the viewport edges.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::ContentProps;
    ///
    /// let _props = ContentProps::builder().padding(8.0).build();
    /// ```
    pub fn padding(mut self, padding: f32) -> Self {
        self.padding = Some(padding);
        self
    }

    /// Sets the class binding forwarded to the list element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::ContentProps;
    /// use rui_style::Class;
    ///
    /// let _props = ContentProps::builder().class(Class::EMPTY).build();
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
    /// use rui_primitives::select::ContentProps;
    ///
    /// let _props = ContentProps::builder().test_id("size-list").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Sets the entries rendered inside the list.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::select::ContentProps;
    ///
    /// let _props = ContentProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one entry view to the list.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::select::ContentProps;
    ///
    /// let _props = ContentProps::builder().child(div()).build();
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
    /// use rui_primitives::select::ContentProps;
    ///
    /// let _props = ContentProps::builder().build();
    /// ```
    pub fn build(self) -> ContentProps {
        ContentProps {
            position: self.position.unwrap_or_default(),
            item_height: self.item_height.unwrap_or(0.0),
            offset: self.offset.unwrap_or(ITEM_GAP),
            padding: self.padding.unwrap_or(8.0),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the list with role `listbox` while the select is open.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::select::{Content, ContentProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(Content(ContentProps::builder().build()))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Content(props: ContentProps) -> impl View {
    component(
        "Select.Content",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let ContentProps {
                position,
                item_height,
                offset,
                padding,
                class,
                test_id,
                children,
            } = props;
            let context = use_context::<SelectContext>()
                .expect("Select.Content must be placed inside Select.Root");
            let open = context.open.clone();
            let on_dismiss = {
                let context = context.clone();
                move |reason: DismissReason| {
                    if reason == DismissReason::Escape {
                        context.close();
                    } else {
                        (context.set_open)(false);
                        context.highlight.set(None);
                    }
                }
            };
            let aligned = matches!(position, ListPosition::ItemAligned);
            let panel_open = open.clone();
            let panel_context = context.clone();
            let panel = placed_panel(Side::Bottom, move |side| {
                let open = panel_open;
                let mut panel = PartRoot::own()
                    .role(Some(AccessRole::ListBox))
                    .class(class)
                    .test_id(test_id)
                    .attr("id", panel_context.content_id())
                    .attr("data-side", side)
                    .attr("data-state", {
                        let open = open.clone();
                        move || if open.get() { "open" } else { "closed" }
                    })
                    .attr("data-position", {
                        let context = panel_context.clone();
                        move || {
                            if aligned && is_item_aligned(&context, item_height) {
                                ListPosition::ItemAligned.as_str()
                            } else {
                                ListPosition::Popper.as_str()
                            }
                        }
                    })
                    .class({
                        let context = panel_context.clone();
                        move || {
                            if aligned {
                                item_aligned_class(&context, item_height)
                            } else {
                                Class::EMPTY
                            }
                        }
                    });
                if aligned {
                    let context = panel_context.clone();
                    panel = panel.class(move || item_aligned_class(&context, item_height));
                }
                panel.finish(children)
            });
            Popper(
                PopperProps::builder()
                    .anchor_node(context.trigger.clone())
                    .side(Side::Bottom)
                    .align(Align::Start)
                    .offset(offset)
                    .padding(padding)
                    .match_anchor_width(true)
                    .dismiss_on_escape(true)
                    .dismiss_on_outside_pointer(true)
                    .dismiss_on_focus_outside(true)
                    .trap_focus(false)
                    .restore_focus(false)
                    .auto_focus(false)
                    .outside_ignore(context.trigger.clone())
                    .on_dismiss(on_dismiss)
                    .class({
                        let open = open.clone();
                        move || {
                            if open.get() {
                                Class::EMPTY
                            } else {
                                hidden_class()
                            }
                        }
                    })
                    .child(panel)
                    .build(),
            )
        },
    )
}

/// Props for [`Item`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::select::ItemProps;
///
/// let _props = ItemProps::builder().value("medium").label("Medium").build();
/// ```
pub struct ItemProps {
    pub(crate) value: String,
    pub(crate) label: Option<Prop<String>>,
    pub(crate) disabled: Prop<bool>,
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
/// use rui_primitives::select::ItemProps;
///
/// let _builder = ItemProps::builder().value("medium");
/// ```
#[derive(Default)]
pub struct ItemPropsBuilder {
    value: Option<String>,
    label: Option<Prop<String>>,
    disabled: Option<Prop<bool>>,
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
    /// use rui_primitives::select::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("medium").build();
    /// ```
    pub fn builder() -> ItemPropsBuilder {
        ItemPropsBuilder::default()
    }
}

impl ItemPropsBuilder {
    /// Sets the value this entry selects (required).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("large").build();
    /// ```
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    /// Sets the accessible name, the type-ahead text, and the displayed label.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("large").label("Large").build();
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Sets whether the entry is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("small").disabled(true).build();
    /// ```
    pub fn disabled<M>(mut self, disabled: impl IntoProp<bool, M>) -> Self {
        self.disabled = Some(disabled.into_prop());
        self
    }

    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::select::ItemProps;
    /// use rui_style::Class;
    ///
    /// let _props = ItemProps::builder().value("small").class(Class::EMPTY).build();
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
    /// use rui_primitives::select::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("small").test_id("size-small").build();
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
    /// use rui_primitives::select::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("small").as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children of the entry.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::select::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("small").children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Replaces the default text rendering with custom content.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::select::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("small").child(div()).build();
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
    /// use rui_primitives::select::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("small").build();
    /// ```
    pub fn build(self) -> ItemProps {
        ItemProps {
            value: self.value.unwrap_or_default(),
            label: self.label,
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders one entry with role `option`.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::select::{Content, ContentProps, Item, ItemProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(Content(
///             ContentProps::builder()
///                 .child(Item(ItemProps::builder().value("medium").label("Medium").build()))
///                 .build(),
///         ))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Item(props: ItemProps) -> impl View {
    component(
        "Select.Item",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let ItemProps {
                value,
                label,
                disabled,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let context = use_context::<SelectContext>()
                .expect("Select.Item must be placed inside Select.Root");
            let node_ref = NodeRef::new();
            let item = RovingItem::new(
                value.clone(),
                label.clone().unwrap_or(Prop::Value(value.clone())),
                node_ref.clone(),
            )
            .disabled(disabled.clone());
            let token = item.token();
            context.group.register(item);
            on_cleanup({
                let group = context.group.clone();
                move || group.unregister(token)
            });
            let selected = {
                let context = context.clone();
                let value = value.clone();
                move || context.value.get() == value
            };
            let content = if children.is_empty() {
                Children::new().child(text(label.clone().unwrap_or(Prop::Value(value.clone()))))
            } else {
                children
            };
            PartRoot::new(as_child)
                .class(class)
                .role(Some(AccessRole::Option))
                .label(label)
                .test_id(test_id)
                .node_ref(node_ref)
                .attr("id", context.item_id(&value))
                .attr("aria-selected", {
                    let selected = selected.clone();
                    move || if selected() { "true" } else { "false" }
                })
                .attr("data-state", {
                    let selected = selected.clone();
                    move || if selected() { "checked" } else { "unchecked" }
                })
                .attr("data-highlighted", {
                    let context = context.clone();
                    let value = value.clone();
                    move || context.highlight.get().as_deref() == Some(value.as_str())
                })
                .attr("disabled", {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    move || disabled.get() || context.disabled.get()
                })
                .attr("aria-disabled", {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    move || disabled.get() || context.disabled.get()
                })
                .attr("data-disabled", {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    move || disabled.get() || context.disabled.get()
                })
                // `Move` instead of `PointerEnter`: the latter also fires when
                // the list shifts under a resting pointer (filtering, keyboard
                // scrolling) and would steal the highlight.
                .on(Event::Move, {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    let value = value.clone();
                    move |_cx| {
                        if context.open.get()
                            && !disabled.get()
                            && !context.disabled.get()
                            && context.highlight.get().as_deref() != Some(value.as_str())
                        {
                            context.highlight.set(Some(value.clone()));
                        }
                    }
                })
                .on(Event::Click, {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    let value = value.clone();
                    move |cx| {
                        if cx.is_default_prevented() || disabled.get() || context.disabled.get() {
                            return;
                        }
                        context.commit(value.clone());
                    }
                })
                .finish(content)
        },
    )
}
