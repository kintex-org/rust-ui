//! Toggle group primitive: toggles that share one selection.
//!
//! - Parts: [`Root`](crate::toggle_group::Root) (role `group`) and
//!   [`Item`](crate::toggle_group::Item) (role `button` with `aria-pressed`
//!   when several items can be pressed, otherwise role `radio` with
//!   `aria-checked`)
//! - Keyboard: the arrow keys of the orientation move the focus without
//!   pressing, Home/End jump to the first/last item, Enter and Space toggle
//!   the focused item
//! - State: controlled via `value` or uncontrolled via `default_value`, always
//!   as the list of pressed values; without `multiple` it holds at most one,
//!   and pressing that item again empties it. Items expose `data-state`
//!   (`on`/`off`), and the items at the ends `data-first` and `data-last`
//!
//! The group is one tab stop: the focused item, else the first pressed one,
//! else the first enabled one.
//!
//! # Example
//!
//! ```rust
//! use rui_core::tree::UiTree;
//! use rui_core::view::Children;
//! use rui_primitives::toggle_group::{Item, ItemProps, Root, RootProps};
//!
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(Root(
//!     RootProps::builder()
//!         .default_value(["left"])
//!         .children(
//!             Children::new()
//!                 .child(Item(ItemProps::builder().value("left").label("Left").build()))
//!                 .child(Item(ItemProps::builder().value("right").label("Right").build())),
//!         )
//!         .build(),
//! ));
//! assert!(tree.node(root).is_some());
//! ```

use std::rc::Rc;

use rui_core::access::AccessRole;
use rui_core::events::{Event, InputEvent};
use rui_core::reactive::{
    Callback, IntoCallback, IntoProp, Memo, Prop, Signal, memo, on_cleanup, provide_context,
    signal, use_context,
};
use rui_core::view::{Children, NodeRef, SourceLocation, View, component};
use rui_style::Class;

use crate::roving::{Direction, Orientation, RovingGroup, RovingItem};
use crate::shared::{Control, PartRoot, controllable, part_button};

/// Context that [`Root`] provides to its items.
#[derive(Clone)]
struct ToggleGroupContext {
    value: Control<Vec<String>>,
    multiple: bool,
    disabled: Prop<bool>,
    group: RovingGroup,
    /// The item that has the keyboard focus.
    focused: Signal<Option<String>>,
    /// The one tab stop of the group, computed once per change in a memo so
    /// every item binding only compares its value with it.
    tab_stop: Memo<Option<String>>,
}

impl ToggleGroupContext {
    fn is_pressed(&self, value: &str) -> bool {
        self.value.read.get().iter().any(|pressed| pressed == value)
    }

    fn toggle(&self, value: &str) {
        let mut next = self.value.read.get();
        if self.is_pressed(value) {
            next.retain(|pressed| pressed != value);
        } else {
            if !self.multiple {
                next.clear();
            }
            next.push(String::from(value));
        }
        (self.value.write)(next);
    }
}

/// Props for [`Root`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::toggle_group::RootProps;
///
/// let _props = RootProps::builder().build();
/// ```
pub struct RootProps {
    pub(crate) value: Option<Prop<Vec<String>>>,
    pub(crate) default_value: Vec<String>,
    pub(crate) on_change: Callback<Vec<String>>,
    pub(crate) multiple: bool,
    pub(crate) orientation: Orientation,
    pub(crate) direction: Direction,
    pub(crate) loops: bool,
    pub(crate) disabled: Prop<bool>,
    pub(crate) label: Option<Prop<String>>,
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
/// use rui_primitives::toggle_group::RootProps;
///
/// let _props = RootProps::builder().build();
/// ```
#[derive(Default)]
pub struct RootPropsBuilder {
    value: Option<Prop<Vec<String>>>,
    default_value: Vec<String>,
    on_change: Option<Callback<Vec<String>>>,
    multiple: bool,
    orientation: Option<Orientation>,
    direction: Option<Direction>,
    loops: Option<bool>,
    disabled: Option<Prop<bool>>,
    label: Option<Prop<String>>,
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
    /// use rui_primitives::toggle_group::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn builder() -> RootPropsBuilder {
        RootPropsBuilder::default()
    }
}

impl RootPropsBuilder {
    /// Sets the controlled list of pressed values; user toggles call
    /// `on_change` and the owner updates this binding.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::toggle_group::RootProps;
    ///
    /// let value = signal(vec![String::from("bold")]);
    /// let _props = RootProps::builder().value(value).build();
    /// ```
    pub fn value<M>(mut self, value: impl IntoProp<Vec<String>, M>) -> Self {
        self.value = Some(value.into_prop());
        self
    }

    /// Sets the initially pressed values for uncontrolled use.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toggle_group::RootProps;
    ///
    /// let _props = RootProps::builder().default_value(["bold"]).build();
    /// ```
    pub fn default_value<S: Into<String>>(
        mut self,
        default_value: impl IntoIterator<Item = S>,
    ) -> Self {
        self.default_value = default_value.into_iter().map(Into::into).collect();
        self
    }

    /// Sets the callback invoked with the pressed values on user toggles.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toggle_group::RootProps;
    ///
    /// let _props = RootProps::builder().on_change(|value: Vec<String>| {}).build();
    /// ```
    pub fn on_change<M>(mut self, on_change: impl IntoCallback<Vec<String>, M>) -> Self {
        self.on_change = Some(on_change.into_callback());
        self
    }

    /// Sets whether several items can be pressed at once (default false).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toggle_group::RootProps;
    ///
    /// let _props = RootProps::builder().multiple(true).build();
    /// ```
    pub fn multiple(mut self, multiple: bool) -> Self {
        self.multiple = multiple;
        self
    }

    /// Sets which arrow keys move the focus (default horizontal); exposed as
    /// `data-orientation`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::roving::Orientation;
    /// use rui_primitives::toggle_group::RootProps;
    ///
    /// let _props = RootProps::builder().orientation(Orientation::Vertical).build();
    /// ```
    pub fn orientation(mut self, orientation: Orientation) -> Self {
        self.orientation = Some(orientation);
        self
    }

    /// Sets the reading direction; in `Rtl`, Left and Right swap (default Ltr).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::roving::Direction;
    /// use rui_primitives::toggle_group::RootProps;
    ///
    /// let _props = RootProps::builder().direction(Direction::Rtl).build();
    /// ```
    pub fn direction(mut self, direction: Direction) -> Self {
        self.direction = Some(direction);
        self
    }

    /// Sets whether arrow navigation wraps around at the edges (default true).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toggle_group::RootProps;
    ///
    /// let _props = RootProps::builder().loops(false).build();
    /// ```
    pub fn loops(mut self, loops: bool) -> Self {
        self.loops = Some(loops);
        self
    }

    /// Sets whether the whole group is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toggle_group::RootProps;
    ///
    /// let _props = RootProps::builder().disabled(true).build();
    /// ```
    pub fn disabled<M>(mut self, disabled: impl IntoProp<bool, M>) -> Self {
        self.disabled = Some(disabled.into_prop());
        self
    }

    /// Sets the accessible name of the group.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toggle_group::RootProps;
    ///
    /// let _props = RootProps::builder().label("Name").build();
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toggle_group::RootProps;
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
    /// use rui_primitives::toggle_group::RootProps;
    ///
    /// let _props = RootProps::builder().test_id("part").build();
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
    /// use rui_primitives::toggle_group::RootProps;
    ///
    /// let _props = RootProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the part (or adopted with
    /// `as_child`).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::toggle_group::RootProps;
    ///
    /// let _props = RootProps::builder().children(Children::new()).build();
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
    /// use rui_primitives::toggle_group::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn build(self) -> RootProps {
        RootProps {
            value: self.value,
            default_value: self.default_value,
            on_change: self.on_change.unwrap_or_else(|| Callback::new(|_| {})),
            multiple: self.multiple,
            orientation: self.orientation.unwrap_or_default(),
            direction: self.direction.unwrap_or_default(),
            loops: self.loops.unwrap_or(true),
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            label: self.label,
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the group with role `group` and provides the context its items
/// register in.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::toggle_group::{Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(RootProps::builder().label("Alignment").build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Root(props: RootProps) -> impl View {
    component(
        "ToggleGroup.Root",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let disabled = props.disabled;
            let value = controllable(props.value, props.default_value, props.on_change);
            let group =
                RovingGroup::with_direction(props.orientation, props.loops, props.direction);
            let focused = signal(None);
            // The tab stop is computed once per change for the whole group:
            // the focused enabled item, then a pressed enabled item, then the
            // first enabled item. Every item binding only compares its value
            // with it, instead of cloning and scanning the group.
            let tab_stop = {
                let group = group.clone();
                let read = value.read.clone();
                memo(move || {
                    let focused = focused.get();
                    let pressed = read.get();
                    group.with_items(|items| {
                        let enabled = |item: &&RovingItem| !item.disabled.get();
                        items
                            .iter()
                            .find(|item| enabled(item) && focused.as_ref() == Some(&item.value))
                            .or_else(|| {
                                items
                                    .iter()
                                    .find(|item| enabled(item) && pressed.contains(&item.value))
                            })
                            .or_else(|| items.iter().find(|item| enabled(item)))
                            .map(|item| item.value.clone())
                    })
                })
            };
            provide_context(ToggleGroupContext {
                value,
                multiple: props.multiple,
                disabled: disabled.clone(),
                group,
                focused,
                tab_stop,
            });

            PartRoot::new(props.as_child)
                .class(props.class)
                .role(Some(AccessRole::Group))
                .label(props.label)
                .test_id(props.test_id)
                .attr("data-orientation", props.orientation.as_str())
                .attr("data-disabled", move || disabled.get())
                .finish(props.children)
        },
    )
}

/// Props for [`Item`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::toggle_group::ItemProps;
///
/// let _props = ItemProps::builder().value("bold").build();
/// ```
pub struct ItemProps {
    pub(crate) value: String,
    pub(crate) disabled: Prop<bool>,
    pub(crate) label: Option<Prop<String>>,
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
/// use rui_primitives::toggle_group::ItemProps;
///
/// let _props = ItemProps::builder().value("bold").build();
/// ```
#[derive(Default)]
pub struct ItemPropsBuilder {
    value: Option<String>,
    disabled: Option<Prop<bool>>,
    label: Option<Prop<String>>,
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
    /// use rui_primitives::toggle_group::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("bold").build();
    /// ```
    pub fn builder() -> ItemPropsBuilder {
        ItemPropsBuilder::default()
    }
}

impl ItemPropsBuilder {
    /// Sets the identifying value of the item (required).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toggle_group::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("bold").build();
    /// ```
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    /// Sets whether the item is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toggle_group::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("bold").disabled(true).build();
    /// ```
    pub fn disabled<M>(mut self, disabled: impl IntoProp<bool, M>) -> Self {
        self.disabled = Some(disabled.into_prop());
        self
    }

    /// Sets the accessible name; without one the text content names the item.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toggle_group::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("bold").label("Name").build();
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toggle_group::ItemProps;
    /// use rui_style::Class;
    ///
    /// let _props = ItemProps::builder().value("bold").class(Class::EMPTY).build();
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
    /// use rui_primitives::toggle_group::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("bold").test_id("part").build();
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
    /// use rui_primitives::toggle_group::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("bold").as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the part (or adopted with
    /// `as_child`).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::toggle_group::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("bold").children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Builds the props with defaults for every unset field.
    ///
    /// Panics without a `value`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toggle_group::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("bold").build();
    /// ```
    pub fn build(self) -> ItemProps {
        ItemProps {
            value: self.value.expect("ToggleGroup.Item requires a value"),
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            label: self.label,
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders one toggle of the group.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::toggle_group::{Item, ItemProps, Root, RootProps};
///
/// let item = Item(ItemProps::builder().value("bold").label("Bold").build());
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .multiple(true)
///         .children(Children::new().child(item))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Item(props: ItemProps) -> impl View {
    component(
        "ToggleGroup.Item",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let ItemProps {
                value,
                disabled,
                label,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let context = use_context::<ToggleGroupContext>()
                .expect("ToggleGroup.Item must be placed inside ToggleGroup.Root");
            let disabled = {
                let group = context.disabled.clone();
                Prop::closure(move || disabled.get() || group.get())
            };
            let node_ref = NodeRef::new();
            let item = RovingItem::new(
                value.clone(),
                label.clone().unwrap_or(Prop::Value(String::new())),
                node_ref.clone(),
            )
            .disabled(disabled.clone());
            let token = item.token();
            context.group.register(item);
            on_cleanup({
                let context = context.clone();
                move || context.group.unregister(token)
            });

            let (role, state) = if context.multiple {
                (AccessRole::Button, "aria-pressed")
            } else {
                (AccessRole::Radio, "aria-checked")
            };
            let pressed = {
                let context = context.clone();
                let value = value.clone();
                Prop::closure(move || context.is_pressed(&value))
            };
            let root = PartRoot::new(as_child)
                .class(class)
                .role(Some(role))
                .label(label)
                .test_id(test_id)
                .node_ref(node_ref)
                .attr(state, {
                    let pressed = pressed.clone();
                    move || if pressed.get() { "true" } else { "false" }
                })
                .attr(
                    "data-state",
                    move || if pressed.get() { "on" } else { "off" },
                )
                .attr("disabled", {
                    let disabled = disabled.clone();
                    move || disabled.get()
                })
                .attr("data-disabled", {
                    let disabled = disabled.clone();
                    move || disabled.get()
                })
                .attr("data-first", {
                    let group = context.group.clone();
                    move || {
                        group
                            .items()
                            .first()
                            .is_some_and(|item| item.token() == token)
                    }
                })
                .attr("data-last", {
                    let group = context.group.clone();
                    move || {
                        group
                            .items()
                            .last()
                            .is_some_and(|item| item.token() == token)
                    }
                })
                .attr("tabindex", {
                    let context = context.clone();
                    let value = value.clone();
                    move || {
                        // The focused item is the tab stop, then a pressed
                        // item, then the first enabled one; the tab stop is
                        // computed once per group in a memo.
                        if context.tab_stop.get().as_deref() == Some(value.as_str()) {
                            "0"
                        } else {
                            "-1"
                        }
                    }
                })
                .on(Event::Focus, {
                    let focused = context.focused;
                    let value = value.clone();
                    move |_cx| focused.set(Some(value.clone()))
                })
                .on(Event::Blur, {
                    let focused = context.focused;
                    move |_cx| focused.set(None)
                })
                .on(Event::KeyDown, {
                    let group = context.group.clone();
                    let value = value.clone();
                    move |cx| {
                        let InputEvent::Key(key) = cx.input() else {
                            return;
                        };
                        if cx.target() != cx.current_target() {
                            return;
                        }
                        let moved = group
                            .navigate(&value, key)
                            .or_else(|| group.navigate_edge(&value, key));
                        if moved.is_some() {
                            cx.prevent_default();
                        }
                    }
                });
            part_button(
                root,
                children,
                Rc::new(move || {
                    if !disabled.get() {
                        context.toggle(&value);
                    }
                }),
            )
        },
    )
}
