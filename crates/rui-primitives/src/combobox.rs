//! Combobox primitive: a text field that filters a list of options.
//!
//! - Parts: [`Root`](crate::combobox::Root) (state), [`Input`](crate::combobox::Input)
//!   (role `combobox`), [`Content`](crate::combobox::Content) (role `listbox`),
//!   and [`Item`](crate::combobox::Item) (role `option`)
//! - Keyboard: typing appends to the text and filters the options by label,
//!   Backspace removes the last character, Down/Up move the active option,
//!   Home/End jump to the first/last match, Enter commits the active option,
//!   Escape closes the list (and bubbles while it is closed), and Tab moves
//!   the focus on
//! - State: the text is controlled via `value` or uncontrolled via
//!   `default_value`; the list opens while the user types; options expose
//!   `aria-selected`, `data-highlighted`, and `data-disabled`
//! - Filter: only text typed since the list opened filters the options, so a
//!   list that opens again after a selection shows every option
//!
//! The input keeps the keyboard focus while the list is open and points at the
//! active option through `aria-activedescendant`. Options whose label does not
//! contain the typed text are hidden and skipped by every navigation. Asynchronous
//! result sets are driven from outside: the app swaps the items and marks the
//! wait through the `loading` prop, which the list reflects as `aria-busy`; a
//! list without a matching option reports `data-empty`. When a swap removes
//! the highlighted option, the highlight moves to the first match, so
//! `aria-activedescendant` always names a mounted option, and Enter ignores a
//! value that no registered option names.
//!
//! # Example
//!
//! ```rust
//! use rui_core::tree::UiTree;
//! use rui_core::view::Children;
//! use rui_primitives::combobox::{Content, ContentProps, Input, InputProps, Item, ItemProps, Root, RootProps};
//!
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(Root(
//!     RootProps::builder()
//!         .children(
//!             Children::new()
//!                 .child(Input(InputProps::builder().label("Fruit").build()))
//!                 .child(Content(
//!                     ContentProps::builder()
//!                         .children(Children::new().child(Item(
//!                             ItemProps::builder().value("apple").label("Apple").build(),
//!                         )))
//!                         .build(),
//!                 )),
//!         )
//!         .build(),
//! ));
//! assert!(tree.node(root).is_some());
//! ```

use std::cell::Cell;
use std::rc::Rc;

use rui_core::access::AccessRole;
use rui_core::events::{Event, EventCtx, InputEvent, Key, KeyState, NamedKey};
use rui_core::reactive::{
    Callback, IntoCallback, IntoProp, Prop, Signal, effect, on_cleanup, provide_context, signal,
    untrack, use_context,
};
use rui_core::view::{Children, NodeRef, SourceLocation, View, component, text};
use rui_style::Class;

use crate::field::{connect_control, inherit_disabled, invalid_attributes};
use crate::popper::{Align, DismissReason, Popper, PopperProps, Side, mounted_list, placed_panel};
use crate::roving::{Orientation, RovingGroup, RovingItem};
use crate::shared::{
    PartRoot, controllable, edge_enabled, hidden_class, id_slice, label_contains, next_id_prefix,
    step_enabled,
};
use crate::text_field::{FieldKind, FieldMount, TextField};

/// Gap between the input and the list in logical pixels.
const ITEM_GAP: f32 = 4.0;

/// Context that [`Root`](crate::combobox::Root) provides to its parts.
#[derive(Clone)]
pub(crate) struct ComboboxContext {
    value: Prop<String>,
    set_value: Rc<dyn Fn(String)>,
    open: Prop<bool>,
    set_open: Rc<dyn Fn(bool)>,
    on_select: Callback<String>,
    highlight: Signal<Option<String>>,
    group: RovingGroup,
    input: NodeRef,
    /// Frame around the input when an [`Anchor`] is used.
    anchor: NodeRef,
    anchored: Rc<Cell<bool>>,
    /// Whether the input has the focus.
    focused: Signal<bool>,
    /// Text typed since the list opened; the options are filtered by it.
    query: Signal<String>,
    id_prefix: String,
    disabled: Prop<bool>,
    loading: Prop<bool>,
}

impl ComboboxContext {
    /// Returns the DOM id of the listbox element.
    fn content_id(&self) -> String {
        format!("{}-listbox", self.id_prefix)
    }

    /// Returns the DOM id of an option element.
    fn item_id(&self, value: &str) -> String {
        format!("{}-option-{}", self.id_prefix, id_slice(value))
    }

    /// Returns the registered items that are neither disabled nor filtered out
    /// by the current text.
    fn matching_items(&self) -> Vec<RovingItem> {
        self.group
            .items()
            .into_iter()
            .filter(|item| !item.disabled.get())
            .collect()
    }

    /// Opens the list without moving the highlight.
    fn open_list(&self) {
        if !self.open.get() {
            self.query.set(String::new());
        }
        (self.set_open)(true);
    }

    /// Opens the list and highlights the selected option.
    fn open_at_selection(&self) {
        self.open_list();
        let value = self.value.get();
        let selected = self
            .matching_items()
            .into_iter()
            .find(|item| item.label.get() == value);
        match selected {
            Some(item) => self.highlight.set(Some(item.value)),
            None => self.refresh_highlight(),
        }
    }

    /// Returns whether the text names one of the options.
    fn has_selection(&self) -> bool {
        let value = self.value.get();
        let items = self.matching_items();
        items.iter().any(|item| item.label.get() == value)
    }

    /// Returns whether the typed text leaves an option visible.
    fn has_match(&self) -> bool {
        let items = self.group.items();
        items.iter().any(|item| self.matches(&item.label.get()))
    }

    /// Takes over text typed by the user, opens the list, and filters it.
    fn edit(&self, text: String) {
        self.open_list();
        self.query.set(text.clone());
        (self.set_value)(text);
        self.refresh_highlight();
    }

    /// Returns whether the typed text keeps the option visible.
    fn matches(&self, label: &str) -> bool {
        label_contains(&self.query.get(), label)
    }

    /// Returns the element the list is anchored to.
    fn anchor(&self) -> NodeRef {
        if self.anchored.get() {
            self.anchor.clone()
        } else {
            self.input.clone()
        }
    }

    /// Closes the list and clears the highlight; the focus stays on the input.
    fn close(&self) {
        (self.set_open)(false);
        self.highlight.set(None);
    }

    /// Commits the option `value`: the text becomes its label, `on_select`
    /// fires with the value, and the list closes. A value that no registered
    /// option names (an asynchronous result set replaced it) is ignored.
    fn commit(&self, value: String) {
        let items = self.group.items();
        let Some(item) = items.iter().find(|item| item.value == value) else {
            return;
        };
        let label = item.label.get();
        (self.set_value)(label);
        self.on_select.call(value);
        self.close();
    }

    /// Moves the highlight to the first matching item when the current one is
    /// gone or filtered out; keeps it while it still matches.
    fn refresh_highlight(&self) {
        if !self.open.get() {
            return;
        }
        let items = self.matching_items();
        let current = self.highlight.get();
        let kept = current
            .as_deref()
            .is_some_and(|current| items.iter().any(|item| item.value == current));
        if !kept {
            self.highlight
                .set(items.first().map(|item| item.value.clone()));
        }
    }
}

/// Props for [`Root`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::combobox::RootProps;
///
/// let _props = RootProps::builder().default_value("app").build();
/// ```
pub struct RootProps {
    pub(crate) value: Option<Prop<String>>,
    pub(crate) default_value: String,
    pub(crate) on_value_change: Callback<String>,
    pub(crate) open: Option<Prop<bool>>,
    pub(crate) default_open: bool,
    pub(crate) on_open_change: Callback<bool>,
    pub(crate) on_select: Callback<String>,
    pub(crate) loading: Prop<bool>,
    pub(crate) disabled: Prop<bool>,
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
/// use rui_primitives::combobox::RootProps;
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
    on_select: Option<Callback<String>>,
    loading: Option<Prop<bool>>,
    disabled: Option<Prop<bool>>,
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
    /// use rui_primitives::combobox::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn builder() -> RootPropsBuilder {
        RootPropsBuilder::default()
    }
}

impl RootPropsBuilder {
    /// Sets the controlled text of the input.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::combobox::RootProps;
    ///
    /// let value = signal(String::from("app"));
    /// let _props = RootProps::builder().value(value).build();
    /// ```
    pub fn value<M>(mut self, value: impl IntoProp<String, M>) -> Self {
        self.value = Some(value.into_prop());
        self
    }

    /// Sets the initial text of an uncontrolled input.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::combobox::RootProps;
    ///
    /// let _props = RootProps::builder().default_value("app").build();
    /// ```
    pub fn default_value(mut self, value: impl Into<String>) -> Self {
        self.default_value = Some(value.into());
        self
    }

    /// Sets the callback fired with the changed text.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::combobox::RootProps;
    ///
    /// let _props = RootProps::builder().on_value_change(|value: String| {
    ///     assert!(!value.is_empty());
    /// });
    /// ```
    pub fn on_value_change<M>(mut self, callback: impl IntoCallback<String, M>) -> Self {
        self.on_value_change = Some(callback.into_callback());
        self
    }

    /// Sets the controlled open state of the list.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::combobox::RootProps;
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
    /// use rui_primitives::combobox::RootProps;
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
    /// use rui_primitives::combobox::RootProps;
    ///
    /// let _props = RootProps::builder().on_open_change(|_open| {}).build();
    /// ```
    pub fn on_open_change<M>(mut self, callback: impl IntoCallback<bool, M>) -> Self {
        self.on_open_change = Some(callback.into_callback());
        self
    }

    /// Sets the callback fired with the value of a committed option.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::combobox::RootProps;
    ///
    /// let _props = RootProps::builder().on_select(|value: String| {
    ///     assert_eq!(value, "apple");
    /// });
    /// ```
    pub fn on_select<M>(mut self, callback: impl IntoCallback<String, M>) -> Self {
        self.on_select = Some(callback.into_callback());
        self
    }

    /// Sets whether the app is waiting for asynchronous results; the list
    /// reflects it as `aria-busy`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::combobox::RootProps;
    ///
    /// let loading = signal(true);
    /// let _props = RootProps::builder().loading(loading).build();
    /// ```
    pub fn loading<M>(mut self, loading: impl IntoProp<bool, M>) -> Self {
        self.loading = Some(loading.into_prop());
        self
    }

    /// Sets whether the combobox is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::combobox::RootProps;
    ///
    /// let _props = RootProps::builder().disabled(true).build();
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
    /// use rui_primitives::combobox::RootProps;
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
    /// use rui_primitives::combobox::RootProps;
    ///
    /// let _props = RootProps::builder().test_id("fruit").build();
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
    /// use rui_primitives::combobox::RootProps;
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
    /// use rui_primitives::combobox::RootProps;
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
    /// use rui_primitives::combobox::RootProps;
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
    /// use rui_primitives::combobox::RootProps;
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
            on_select: self.on_select.unwrap_or_else(|| Callback::new(|_| {})),
            loading: self.loading.unwrap_or(Prop::Value(false)),
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the combobox root and provides the context its parts read.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::combobox::{Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(RootProps::builder().build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Root(props: RootProps) -> impl View {
    component(
        "Combobox.Root",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let RootProps {
                value,
                default_value,
                on_value_change,
                open,
                default_open,
                on_open_change,
                on_select,
                loading,
                disabled,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let value = controllable(value, default_value, on_value_change);
            let open = controllable(open, default_open, on_open_change);
            let input = NodeRef::new();
            let context = ComboboxContext {
                value: value.read.clone(),
                set_value: Rc::clone(&value.write),
                open: open.read.clone(),
                set_open: Rc::clone(&open.write),
                on_select,
                highlight: signal(None),
                group: RovingGroup::new(Orientation::Vertical, true),
                input,
                anchor: NodeRef::new(),
                anchored: Rc::new(Cell::new(false)),
                focused: signal(false),
                query: signal(String::new()),
                id_prefix: next_id_prefix("combobox"),
                disabled: disabled.clone(),
                loading,
            };
            provide_context(context.clone());
            // Refresh the highlight when the registered items change: an
            // asynchronous result set can replace the options, and a highlight
            // that no longer names a mounted option moves to the first match,
            // so `aria-activedescendant` always points at a mounted option.
            let reconcile = context.clone();
            effect(move || {
                let _ = reconcile.group.items();
                untrack(|| reconcile.refresh_highlight());
            });
            PartRoot::new(as_child)
                .class(class)
                .test_id(test_id)
                .attr("data-disabled", move || disabled.get())
                .finish(children)
        },
    )
}

/// Props for [`Input`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::combobox::InputProps;
///
/// let _props = InputProps::builder().label("Fruit").build();
/// ```
pub struct InputProps {
    pub(crate) label: Option<Prop<String>>,
    pub(crate) placeholder: Option<Prop<String>>,
    pub(crate) disabled: Prop<bool>,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) editor: bool,
    pub(crate) children: Children,
}

/// Builder for [`InputProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::combobox::InputProps;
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
    as_child: bool,
    editor: bool,
    children: Option<Children>,
}

impl InputProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::combobox::InputProps;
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
    /// use rui_primitives::combobox::InputProps;
    ///
    /// let _props = InputProps::builder().label("Fruit").build();
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Sets the placeholder shown while the text is empty.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::combobox::InputProps;
    ///
    /// let _props = InputProps::builder().placeholder("Type a fruit").build();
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
    /// use rui_primitives::combobox::InputProps;
    ///
    /// let _props = InputProps::builder().disabled(true).build();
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
    /// use rui_primitives::combobox::InputProps;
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
    /// use rui_primitives::combobox::InputProps;
    ///
    /// let _props = InputProps::builder().test_id("fruit-input").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Renders a real text field with caret, selection, and clipboard.
    ///
    /// Typing filters the options, a click opens the list, and `children` are
    /// ignored. Without it the input shows its text or its children and only
    /// appends and removes characters at the end.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::combobox::InputProps;
    ///
    /// let _props = InputProps::builder().editor(true).build();
    /// ```
    pub fn editor(mut self, editor: bool) -> Self {
        self.editor = editor;
        self
    }

    /// Adopts the first child element instead of rendering an own `div`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::combobox::InputProps;
    ///
    /// let _props = InputProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children of the input; without children the input renders the
    /// current text itself.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::combobox::InputProps;
    ///
    /// let _props = InputProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one child view to the input.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::combobox::InputProps;
    ///
    /// let _props = InputProps::builder().child(div()).build();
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
    /// use rui_primitives::combobox::InputProps;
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
            as_child: self.as_child,
            editor: self.editor,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the text field with role `combobox`.
///
/// The input keeps the keyboard focus while the list is open and points at the
/// active option through `aria-activedescendant`. Typed characters append to
/// the text and filter the options; Backspace removes the last character. Full
/// text editing (cursor, selection, IME) belongs to the text field primitives,
/// which can replace the rendered element through `as_child`.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::combobox::{Input, InputProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(Input(InputProps::builder().label("Fruit").build()))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Input(props: InputProps) -> impl View {
    component(
        "Combobox.Input",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let InputProps {
                label,
                placeholder,
                disabled,
                class,
                test_id,
                as_child,
                editor,
                children,
            } = props;
            let context = use_context::<ComboboxContext>()
                .expect("Combobox.Input must be placed inside Combobox.Root");
            let disabled = inherit_disabled(disabled);
            // With an editor, the text field inside connects to the field.
            let (field, invalid) = if editor {
                (Vec::new(), Vec::new())
            } else {
                (connect_control(None), invalid_attributes())
            };
            let node_ref = context.input.clone();
            let open = context.open.clone();
            let context_for_key = context.clone();
            let disabled_for_key = disabled.clone();
            let is_disabled = {
                let context = context.clone();
                let disabled = disabled.clone();
                Prop::closure(move || disabled.get() || context.disabled.get())
            };
            let content = if editor {
                let edited = context.clone();
                let keys = context.clone();
                let field = TextField::new()
                    .value(context.value.clone())
                    .disabled(is_disabled.clone())
                    .on_change(move |text: String| edited.edit(text))
                    .caret_at_end(true)
                    .intercept(Rc::new(move |cx| editor_key_down(cx, &keys)));
                Children::new().child(FieldMount {
                    field,
                    kind: FieldKind::SingleLine,
                })
            } else if children.is_empty() {
                Children::new().child(text({
                    let context = context.clone();
                    move || context.value.get()
                }))
            } else {
                children
            };

            let mut root = PartRoot::new(as_child || editor)
                .class(class)
                .role(Some(AccessRole::ComboBox))
                .label(label)
                .test_id(test_id)
                .node_ref(node_ref)
                .attr("tabindex", "0")
                .attr("aria-haspopup", "listbox")
                .attr("aria-autocomplete", "list")
                .attrs(field)
                .attrs(invalid)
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
                        let value = context.highlight.get()?;
                        // The highlight can outlive its option for one
                        // reactive turn when asynchronous results replace the
                        // items; never point at an option that is not mounted.
                        context
                            .group
                            .contains(&value)
                            .then(|| context.item_id(&value))
                    }
                })
                .attr("placeholder", {
                    let context = context.clone();
                    let placeholder = placeholder.clone();
                    move || -> Option<String> {
                        if context.value.get().is_empty() {
                            placeholder.clone().map(|placeholder| placeholder.get())
                        } else {
                            None
                        }
                    }
                })
                .attr("data-state", {
                    let open = open.clone();
                    move || if open.get() { "open" } else { "closed" }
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
                .on(Event::Focus, {
                    let focused = context.focused;
                    move |_cx| focused.set(true)
                })
                .on(Event::Blur, {
                    let focused = context.focused;
                    move |_cx| focused.set(false)
                });
            if editor {
                root = root.on(Event::Click, move |_cx| {
                    if !is_disabled.get() && !context.open.get() {
                        context.open_at_selection();
                    }
                });
            } else {
                root = root.on(Event::KeyDown, move |cx| {
                    if disabled_for_key.get() || context_for_key.disabled.get() {
                        return;
                    }
                    input_key_down(cx, &context_for_key);
                });
            }
            root.finish(content)
        },
    )
}

/// Handles the keys that belong to the list while a real text field edits the
/// text. Returns whether the key was used.
fn editor_key_down(cx: &mut EventCtx<'_>, context: &ComboboxContext) -> bool {
    let InputEvent::Key(key) = cx.input() else {
        return false;
    };
    let modified =
        key.modifiers.shift || key.modifiers.control || key.modifiers.alt || key.modifiers.meta;
    let list_key = matches!(
        &key.key,
        Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp | NamedKey::Enter)
    );
    if modified || !list_key {
        return false;
    }
    input_key_down(cx, context);
    true
}

/// Handles a key press on the focused input.
fn input_key_down(cx: &mut EventCtx<'_>, context: &ComboboxContext) {
    let InputEvent::Key(key) = cx.input() else {
        return;
    };
    if key.state != KeyState::Pressed || cx.target() != cx.current_target() {
        return;
    }
    match &key.key {
        Key::Named(NamedKey::Backspace) => {
            cx.prevent_default();
            if key.repeat {
                return;
            }
            let mut value = context.value.get();
            value.pop();
            context.edit(value);
        }
        Key::Named(NamedKey::ArrowDown) | Key::Named(NamedKey::ArrowUp) => {
            cx.prevent_default();
            // A held key keeps moving through the open list but does not open it.
            if key.repeat && !context.open.get() {
                return;
            }
            let down = matches!(&key.key, Key::Named(NamedKey::ArrowDown));
            if !context.open.get() {
                context.open_at_selection();
                if !down && !context.has_selection() {
                    let last = context
                        .matching_items()
                        .last()
                        .map(|item| item.value.clone());
                    context.highlight.set(last);
                }
            } else {
                let delta = if down { 1 } else { -1 };
                let current = context.highlight.get();
                if let Some(next) = step_enabled(&context.group.items(), current.as_deref(), delta)
                {
                    context.highlight.set(Some(next));
                }
            }
        }
        Key::Named(NamedKey::Home) | Key::Named(NamedKey::End) => {
            if !context.open.get() {
                return;
            }
            cx.prevent_default();
            if key.repeat {
                return;
            }
            let end = matches!(&key.key, Key::Named(NamedKey::End));
            if let Some(next) = edge_enabled(&context.group.items(), end) {
                context.highlight.set(Some(next));
            }
        }
        Key::Named(NamedKey::Enter) => {
            cx.prevent_default();
            if key.repeat {
                return;
            }
            if context.open.get() {
                if let Some(value) = context.highlight.get() {
                    context.commit(value);
                }
            } else {
                context.open_at_selection();
            }
        }
        Key::Named(NamedKey::Escape) => {
            // Escape closes only the list; with a closed list it bubbles so a
            // surrounding dialog can close.
            if context.open.get() {
                cx.prevent_default();
                if !key.repeat {
                    context.close();
                }
            }
        }
        _ => {
            if key.is_composing || key.modifiers.control || key.modifiers.alt || key.modifiers.meta
            {
                return;
            }
            // Named keys other than Space carry no text to insert. winit
            // reports Tab and Escape with the control characters '\t' and
            // '\x1b' as text; inserting them would corrupt the value, and
            // preventing their default would keep Tab from moving the focus.
            if let Key::Named(named) = &key.key
                && !matches!(named, NamedKey::Space)
            {
                return;
            }
            let typed = key.text.clone().or_else(|| match &key.key {
                Key::Character(text) => Some(text.clone()),
                _ => None,
            });
            let Some(typed) = typed.filter(|typed| {
                !typed.is_empty() && !typed.chars().any(|character| character.is_control())
            }) else {
                return;
            };
            cx.prevent_default();
            let mut value = context.value.get();
            value.push_str(&typed);
            context.edit(value);
        }
    }
}

/// Props for [`Anchor`], [`Trigger`], and [`Empty`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::combobox::PartProps;
///
/// let _props = PartProps::builder().test_id("frame").build();
/// ```
pub struct PartProps {
    pub(crate) class: Prop<Class>,
    pub(crate) label: Option<Prop<String>>,
    pub(crate) test_id: Option<String>,
    pub(crate) children: Children,
}

/// Builder for [`PartProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::combobox::PartProps;
///
/// let _builder = PartProps::builder();
/// ```
#[derive(Default)]
pub struct PartPropsBuilder {
    class: Option<Prop<Class>>,
    label: Option<Prop<String>>,
    test_id: Option<String>,
    children: Option<Children>,
}

impl PartProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::combobox::PartProps;
    ///
    /// let _props = PartProps::builder().build();
    /// ```
    pub fn builder() -> PartPropsBuilder {
        PartPropsBuilder::default()
    }
}

impl PartPropsBuilder {
    /// Sets the class of the part.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::combobox::PartProps;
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
    /// use rui_primitives::combobox::PartProps;
    ///
    /// let _props = PartProps::builder().label("Show options").build();
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Sets the test id.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::combobox::PartProps;
    ///
    /// let _props = PartProps::builder().test_id("frame").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Replaces the children.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::combobox::PartProps;
    ///
    /// let _props = PartProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Builds the props with defaults for every unset field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::combobox::PartProps;
    ///
    /// let _props = PartProps::builder().build();
    /// ```
    pub fn build(self) -> PartProps {
        PartProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            label: self.label,
            test_id: self.test_id,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the frame around the input and a [`Trigger`].
///
/// The list is anchored to the frame and at least as wide. `data-focused`
/// follows the focus of the input, so the frame can draw the focus ring.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::combobox::{Anchor, Input, InputProps, PartProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let input = Input(InputProps::builder().build());
/// let frame = Anchor(PartProps::builder().children(Children::new().child(input)).build());
/// let root = tree.mount_view(Root(RootProps::builder().child(frame).build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Anchor(props: PartProps) -> impl View {
    component(
        "Combobox.Anchor",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = use_context::<ComboboxContext>()
                .expect("Combobox.Anchor must be placed inside Combobox.Root");
            context.anchored.set(true);
            let focused = context.focused;
            let disabled = context.disabled.clone();
            PartRoot::own()
                .class(props.class)
                .label(props.label)
                .test_id(props.test_id)
                .node_ref(context.anchor.clone())
                .attr("data-focused", move || focused.get())
                .attr("data-disabled", move || disabled.get())
                .finish(props.children)
        },
    )
}

/// Renders the button that toggles the list and focuses the input.
///
/// It is no tab stop, because the input opens the list by keyboard.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::combobox::{PartProps, Root, RootProps, Trigger};
///
/// let mut tree = UiTree::new();
/// let trigger = Trigger(PartProps::builder().label("Show options").build());
/// let root = tree.mount_view(Root(RootProps::builder().child(trigger).build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Trigger(props: PartProps) -> impl View {
    component(
        "Combobox.Trigger",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = use_context::<ComboboxContext>()
                .expect("Combobox.Trigger must be placed inside Combobox.Root");
            let open = context.open.clone();
            let expanded = context.open.clone();
            let disabled = context.disabled.clone();
            PartRoot::own()
                .class(props.class)
                .role(Some(AccessRole::Button))
                .label(props.label)
                .test_id(props.test_id)
                .attr("tabindex", "-1")
                .attr("aria-haspopup", "listbox")
                .attr("aria-controls", context.content_id())
                .attr("aria-expanded", move || {
                    if expanded.get() { "true" } else { "false" }
                })
                .attr(
                    "data-state",
                    move || {
                        if open.get() { "open" } else { "closed" }
                    },
                )
                .attr("disabled", move || disabled.get())
                .on(Event::Click, move |_cx| {
                    if context.disabled.get() {
                        return;
                    }
                    context.input.focus();
                    if context.open.get() {
                        context.close();
                    } else {
                        context.open_at_selection();
                    }
                })
                .finish(props.children)
        },
    )
}

/// Renders its children inside the list while no option matches the typed text.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::combobox::{Empty, PartProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let empty = Empty(PartProps::builder().build());
/// let root = tree.mount_view(Root(RootProps::builder().child(empty).build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Empty(props: PartProps) -> impl View {
    component(
        "Combobox.Empty",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = use_context::<ComboboxContext>()
                .expect("Combobox.Empty must be placed inside Combobox.Root");
            PartRoot::own()
                .class(props.class)
                .class(move || {
                    if context.has_match() {
                        hidden_class()
                    } else {
                        Class::EMPTY
                    }
                })
                .label(props.label)
                .test_id(props.test_id)
                .finish(props.children)
        },
    )
}

/// Props for [`Content`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::combobox::ContentProps;
///
/// let _props = ContentProps::builder().build();
/// ```
pub struct ContentProps {
    pub(crate) side: Side,
    pub(crate) align: Align,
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
/// use rui_primitives::combobox::ContentProps;
///
/// let _builder = ContentProps::builder();
/// ```
#[derive(Default)]
pub struct ContentPropsBuilder {
    side: Option<Side>,
    align: Option<Align>,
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
    /// use rui_primitives::combobox::ContentProps;
    ///
    /// let _props = ContentProps::builder().build();
    /// ```
    pub fn builder() -> ContentPropsBuilder {
        ContentPropsBuilder::default()
    }
}

impl ContentPropsBuilder {
    /// Sets the side of the input the list opens on.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::combobox::ContentProps;
    /// use rui_primitives::popper::Side;
    ///
    /// let _props = ContentProps::builder().side(Side::Top).build();
    /// ```
    pub fn side(mut self, side: Side) -> Self {
        self.side = Some(side);
        self
    }

    /// Sets the alignment of the list against the input.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::combobox::ContentProps;
    /// use rui_primitives::popper::Align;
    ///
    /// let _props = ContentProps::builder().align(Align::End).build();
    /// ```
    pub fn align(mut self, align: Align) -> Self {
        self.align = Some(align);
        self
    }

    /// Sets the gap between input and list in logical pixels.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::combobox::ContentProps;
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
    /// use rui_primitives::combobox::ContentProps;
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
    /// use rui_primitives::combobox::ContentProps;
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
    /// use rui_primitives::combobox::ContentProps;
    ///
    /// let _props = ContentProps::builder().test_id("fruit-list").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Sets the options rendered inside the list.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::combobox::ContentProps;
    ///
    /// let _props = ContentProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one option view to the list.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::combobox::ContentProps;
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
    /// use rui_primitives::combobox::ContentProps;
    ///
    /// let _props = ContentProps::builder().build();
    /// ```
    pub fn build(self) -> ContentProps {
        ContentProps {
            side: self.side.unwrap_or(Side::Bottom),
            align: self.align.unwrap_or(Align::Start),
            offset: self.offset.unwrap_or(ITEM_GAP),
            padding: self.padding.unwrap_or(8.0),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the list with role `listbox` while the combobox is open.
///
/// The list reports the asynchronous wait of the app through `aria-busy` (the
/// `loading` prop of [`Root`]) and `data-empty` when no option matches the
/// current text.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::combobox::{Content, ContentProps, Root, RootProps};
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
        "Combobox.Content",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let ContentProps {
                side,
                align,
                offset,
                padding,
                class,
                test_id,
                children,
            } = props;
            let context = use_context::<ComboboxContext>()
                .expect("Combobox.Content must be placed inside Combobox.Root");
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
            let panel_open = open.clone();
            let panel_context = context.clone();
            let panel = placed_panel(side, move |side| {
                let open = panel_open;
                let context = panel_context;
                PartRoot::own()
                    .role(Some(AccessRole::ListBox))
                    .attr("data-side", side)
                    .class(class)
                    .test_id(test_id)
                    .attr("id", context.content_id())
                    .attr("aria-busy", {
                        let context = context.clone();
                        move || {
                            if context.loading.get() {
                                "true"
                            } else {
                                "false"
                            }
                        }
                    })
                    .attr("data-state", {
                        let open = open.clone();
                        move || if open.get() { "open" } else { "closed" }
                    })
                    .attr("data-empty", {
                        let context = context.clone();
                        move || !context.has_match()
                    })
                    .finish(children)
            });
            mounted_list(open, move |hidden| {
                Popper(
                    PopperProps::builder()
                        .anchor_node(context.anchor())
                        .side(side)
                        .align(align)
                        .offset(offset)
                        .padding(padding)
                        .dismiss_on_escape(true)
                        .dismiss_on_outside_pointer(true)
                        .dismiss_on_focus_outside(true)
                        .trap_focus(false)
                        .restore_focus(false)
                        .auto_focus(false)
                        .outside_ignore(context.anchor())
                        .match_anchor_width(true)
                        .on_dismiss(on_dismiss)
                        .class(hidden)
                        .child(panel)
                        .build(),
                )
            })
        },
    )
}

/// Props for [`Item`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::combobox::ItemProps;
///
/// let _props = ItemProps::builder().value("apple").label("Apple").build();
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
/// use rui_primitives::combobox::ItemProps;
///
/// let _builder = ItemProps::builder().value("apple");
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
    /// use rui_primitives::combobox::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("apple").build();
    /// ```
    pub fn builder() -> ItemPropsBuilder {
        ItemPropsBuilder::default()
    }
}

impl ItemPropsBuilder {
    /// Sets the value this option commits (required).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::combobox::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("apple").build();
    /// ```
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    /// Sets the accessible name, the filter text, and the displayed label.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::combobox::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("apple").label("Apple").build();
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Sets whether the option is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::combobox::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("apple").disabled(true).build();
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
    /// use rui_primitives::combobox::ItemProps;
    /// use rui_style::Class;
    ///
    /// let _props = ItemProps::builder().value("apple").class(Class::EMPTY).build();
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
    /// use rui_primitives::combobox::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("apple").test_id("fruit-apple").build();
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
    /// use rui_primitives::combobox::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("apple").as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children of the option; without children the option renders
    /// its label as text.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::combobox::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("apple").children(Children::new()).build();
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
    /// use rui_primitives::combobox::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("apple").child(div()).build();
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
    /// use rui_primitives::combobox::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("apple").build();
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

/// Renders one option with role `option`.
///
/// The option hides itself while its label does not contain the typed text and
/// is skipped by every navigation in that state. `aria-selected` reflects
/// whether the input text equals the option label.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::combobox::{Content, ContentProps, Item, ItemProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(Content(
///             ContentProps::builder()
///                 .child(Item(ItemProps::builder().value("apple").label("Apple").build()))
///                 .build(),
///         ))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Item(props: ItemProps) -> impl View {
    component(
        "Combobox.Item",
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
            let context = use_context::<ComboboxContext>()
                .expect("Combobox.Item must be placed inside Combobox.Root");
            let label = label.unwrap_or(Prop::Value(value.clone()));
            let node_ref = NodeRef::new();
            // The registration skips the option while it is disabled or
            // filtered out, so the shared navigation helpers never land on it.
            let filtered = {
                let query = context.query;
                let label = label.clone();
                let disabled = disabled.clone();
                let root_disabled = context.disabled.clone();
                Prop::closure(move || {
                    disabled.get()
                        || root_disabled.get()
                        || !label_contains(&query.get(), &label.get())
                })
            };
            let item =
                RovingItem::new(value.clone(), label.clone(), node_ref.clone()).disabled(filtered);
            let token = item.token();
            context.group.register(item);
            on_cleanup({
                let group = context.group.clone();
                move || group.unregister(token)
            });
            let selected = {
                let context = context.clone();
                let label = label.clone();
                move || context.value.get() == label.get()
            };
            let content = if children.is_empty() {
                Children::new().child(text(label.clone()))
            } else {
                children
            };
            PartRoot::new(as_child)
                .class(class)
                .class({
                    let context = context.clone();
                    let label = label.clone();
                    move || {
                        if context.matches(&label.get()) {
                            Class::EMPTY
                        } else {
                            hidden_class()
                        }
                    }
                })
                .role(Some(AccessRole::Option))
                .label(Some(label.clone()))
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
                    let label = label.clone();
                    move |_cx| {
                        if context.open.get()
                            && !disabled.get()
                            && !context.disabled.get()
                            && context.highlight.get().as_deref() != Some(value.as_str())
                            && context.matches(&label.get())
                        {
                            context.highlight.set(Some(value.clone()));
                        }
                    }
                })
                .on(Event::Click, {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    let value = value.clone();
                    let label = label.clone();
                    move |cx| {
                        if cx.is_default_prevented()
                            || disabled.get()
                            || context.disabled.get()
                            || !context.matches(&label.get())
                        {
                            return;
                        }
                        context.commit(value.clone());
                    }
                })
                .finish(content)
        },
    )
}
