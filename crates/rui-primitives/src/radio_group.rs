//! Radio group primitive.
//!
//! - Parts: [`Root`](crate::radio_group::Root) (role `radiogroup`) and
//!   [`Item`](crate::radio_group::Item) (role `radio`)
//! - Keyboard: all four arrow keys move focus and select (WAI-ARIA APG radio
//!   group), Home/End jump to the first/last item, Space selects the focused
//!   item
//! - State: controlled via `value` or uncontrolled via `default_value`;
//!   items expose `data-state` (`checked`/`unchecked`), `aria-checked`, and a
//!   roving `tabindex` (the selected item, or the first enabled item when
//!   nothing is selected or the selected item was removed, is tabbable)
//!
//! Navigation reuses [`crate::roving`]; disabled items are skipped, navigation
//! wraps around, and [`Direction`](crate::roving::Direction) mirrors Left/Right
//! for right-to-left reading.
//!
//! # Example
//!
//! ```rust
//! use rui_core::tree::UiTree;
//! use rui_core::view::Children;
//! use rui_primitives::radio_group::{Item, ItemProps, Root, RootProps};
//!
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(Root(
//!     RootProps::builder()
//!         .default_value("a")
//!         .children(
//!             Children::new()
//!                 .child(Item(ItemProps::builder().value("a").label("A").build()))
//!                 .child(Item(ItemProps::builder().value("b").label("B").build())),
//!         )
//!         .build(),
//! ));
//! assert!(tree.node(root).is_some());
//! ```

use std::rc::Rc;

use rui_core::access::AccessRole;
use rui_core::events::{Event, InputEvent, KeyState};
use rui_core::reactive::{
    Callback, IntoCallback, IntoProp, Memo, Prop, memo, on_cleanup, provide_context, use_context,
};
use rui_core::view::{Children, NodeRef, SourceLocation, View, component};
use rui_style::Class;

use crate::field::{connect_control, inherit_disabled, invalid_attributes, isolate_field};
use crate::roving::{Direction, Orientation, RovingGroup, RovingItem};
use crate::shared::{PartRoot, SpacePress, controllable};

/// Context that [`Root`] provides to its items.
#[derive(Clone)]
pub(crate) struct RadioGroupContext {
    pub(crate) value: Prop<String>,
    pub(crate) select: Rc<dyn Fn(String)>,
    pub(crate) disabled: Prop<bool>,
    pub(crate) group: RovingGroup,
    /// The one tab stop of the group, computed once per change in a memo so
    /// every item binding only compares its value with it.
    pub(crate) tab_stop: Memo<Option<String>>,
}

/// Props for [`Root`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::radio_group::RootProps;
///
/// let props = RootProps::builder().default_value("a").build();
/// ```
pub struct RootProps {
    pub(crate) value: Option<Prop<String>>,
    pub(crate) default_value: String,
    pub(crate) on_change: Callback<String>,
    pub(crate) orientation: Orientation,
    pub(crate) direction: Direction,
    pub(crate) loops: bool,
    pub(crate) disabled: Prop<bool>,
    pub(crate) class: Prop<Class>,
    pub(crate) label: Option<Prop<String>>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`RootProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::radio_group::RootProps;
///
/// let props = RootProps::builder().build();
/// ```
#[derive(Default)]
pub struct RootPropsBuilder {
    value: Option<Prop<String>>,
    default_value: Option<String>,
    on_change: Option<Callback<String>>,
    orientation: Option<Orientation>,
    direction: Option<Direction>,
    loops: Option<bool>,
    disabled: Option<Prop<bool>>,
    class: Option<Prop<Class>>,
    label: Option<Prop<String>>,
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
    /// use rui_primitives::radio_group::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn builder() -> RootPropsBuilder {
        RootPropsBuilder::default()
    }
}

impl RootPropsBuilder {
    /// Sets the controlled value; user selection calls `on_change` and the
    /// owner updates this binding.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::radio_group::RootProps;
    ///
    /// let value = signal(String::from("a"));
    /// let _props = RootProps::builder().value(value).build();
    /// ```
    pub fn value<M>(mut self, value: impl IntoProp<String, M>) -> Self {
        self.value = Some(value.into_prop());
        self
    }

    /// Sets the initial value for uncontrolled use.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::radio_group::RootProps;
    ///
    /// let _props = RootProps::builder().default_value("a").build();
    /// ```
    pub fn default_value(mut self, default_value: impl Into<String>) -> Self {
        self.default_value = Some(default_value.into());
        self
    }

    /// Sets the callback invoked with the next value on user selection.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::radio_group::RootProps;
    ///
    /// let _props = RootProps::builder()
    ///     .on_change(|value: String| {})
    ///     .build();
    /// ```
    pub fn on_change<M>(mut self, on_change: impl IntoCallback<String, M>) -> Self {
        self.on_change = Some(on_change.into_callback());
        self
    }

    /// Sets the orientation exposed as `data-orientation` for styling.
    ///
    /// Navigation always accepts all four arrow keys per the WAI-ARIA APG
    /// radio group pattern, independent of this prop.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::radio_group::RootProps;
    /// use rui_primitives::roving::Orientation;
    ///
    /// let _props = RootProps::builder()
    ///     .orientation(Orientation::Horizontal)
    ///     .build();
    /// ```
    pub fn orientation(mut self, orientation: Orientation) -> Self {
        self.orientation = Some(orientation);
        self
    }

    /// Sets the reading direction for arrow-key navigation (default Ltr).
    ///
    /// In `Rtl`, Left and Right arrow keys swap their meaning.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::radio_group::RootProps;
    /// use rui_primitives::roving::Direction;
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
    /// use rui_primitives::radio_group::RootProps;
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
    /// use rui_primitives::radio_group::RootProps;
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
    /// use rui_primitives::radio_group::RootProps;
    /// use rui_style::Class;
    ///
    /// let _props = RootProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the accessible name of the group.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::radio_group::RootProps;
    ///
    /// let _props = RootProps::builder().label("Size").build();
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
    /// use rui_primitives::radio_group::RootProps;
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
    /// use rui_primitives::radio_group::RootProps;
    ///
    /// let _props = RootProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the group (or adopted with
    /// `as_child`).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::radio_group::RootProps;
    ///
    /// let _props = RootProps::builder()
    ///     .children(Children::new())
    ///     .build();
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
    /// use rui_primitives::radio_group::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn build(self) -> RootProps {
        RootProps {
            value: self.value,
            default_value: self.default_value.unwrap_or_default(),
            on_change: self.on_change.unwrap_or_else(|| Callback::new(|_| {})),
            orientation: self.orientation.unwrap_or(Orientation::Vertical),
            direction: self.direction.unwrap_or_default(),
            loops: self.loops.unwrap_or(true),
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            label: self.label,
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the radio group with role `radiogroup` and provides the context
/// its items register in.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::radio_group::{Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(RootProps::builder().label("Size").build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Root(props: RootProps) -> impl View {
    component(
        "RadioGroup.Root",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let RootProps {
                value,
                default_value,
                on_change,
                orientation,
                direction,
                loops,
                disabled,
                class,
                label,
                test_id,
                as_child,
                children,
            } = props;
            let control = controllable(value, default_value, on_change);
            let disabled = inherit_disabled(disabled);
            let field = connect_control(None);
            let invalid = invalid_attributes();
            // The group is the control of the field, not its first item.
            isolate_field();
            // Radio groups navigate with all four arrow keys per APG.
            let group = RovingGroup::with_direction(Orientation::Both, loops, direction);
            // The tab stop is computed once per change for the whole group:
            // the selected enabled item, or the first enabled item when the
            // selection is missing. Every item binding only compares its
            // value with it, instead of cloning and scanning the group.
            let tab_stop = {
                let group = group.clone();
                let value = control.read.clone();
                memo(move || {
                    let current = value.get();
                    group.with_items(|items| {
                        let selected_present = items
                            .iter()
                            .any(|item| !item.disabled.get() && item.value == current);
                        if selected_present {
                            Some(current.clone())
                        } else {
                            items
                                .iter()
                                .find(|item| !item.disabled.get())
                                .map(|item| item.value.clone())
                        }
                    })
                })
            };
            let context = RadioGroupContext {
                value: control.read.clone(),
                select: control.write.clone(),
                disabled: disabled.clone(),
                group,
                tab_stop,
            };
            provide_context(context);

            PartRoot::new(as_child)
                .class(class)
                .role(Some(AccessRole::RadioGroup))
                .label(label)
                .test_id(test_id)
                .attrs(field)
                .attrs(invalid)
                .attr("data-disabled", move || disabled.get())
                .attr("data-orientation", orientation.as_str())
                .finish(children)
        },
    )
}

/// Props for [`Item`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::radio_group::ItemProps;
///
/// let props = ItemProps::builder().value("a").label("A").build();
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
/// use rui_primitives::radio_group::ItemProps;
///
/// let props = ItemProps::builder().value("a").build();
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
    /// use rui_primitives::radio_group::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("a").build();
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
    /// use rui_primitives::radio_group::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("a").build();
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
    /// use rui_primitives::radio_group::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("a").disabled(true).build();
    /// ```
    pub fn disabled<M>(mut self, disabled: impl IntoProp<bool, M>) -> Self {
        self.disabled = Some(disabled.into_prop());
        self
    }

    /// Sets the accessible name of the item.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::radio_group::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("a").label("A").build();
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
    /// use rui_primitives::radio_group::ItemProps;
    /// use rui_style::Class;
    ///
    /// let _props = ItemProps::builder()
    ///     .value("a")
    ///     .class(Class::EMPTY)
    ///     .build();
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
    /// use rui_primitives::radio_group::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("a").test_id("a").build();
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
    /// use rui_primitives::radio_group::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("a").as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the item (or adopted with
    /// `as_child`).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::radio_group::ItemProps;
    ///
    /// let _props = ItemProps::builder()
    ///     .value("a")
    ///     .children(Children::new())
    ///     .build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Builds the props; panics when the required `value` is missing.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::radio_group::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("a").build();
    /// ```
    pub fn build(self) -> ItemProps {
        ItemProps {
            value: self.value.expect("RadioGroup.Item requires a value"),
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            label: self.label,
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders one radio button with role `radio`.
///
/// Click and Space select the item; arrow keys and Home/End move focus and
/// selection to the next enabled item. The item registers itself in the group
/// for roving tabindex navigation and unregisters when its subtree is removed.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::radio_group::{Item, ItemProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .children(Children::new().child(Item(
///             ItemProps::builder().value("a").label("A").build(),
///         )))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Item(props: ItemProps) -> impl View {
    component(
        "RadioGroup.Item",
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
            let context = use_context::<RadioGroupContext>()
                .expect("RadioGroup.Item must be placed inside RadioGroup.Root");
            let disabled = inherit_disabled(disabled);
            let field = connect_control(Some({
                let context = context.clone();
                let value = value.clone();
                Prop::closure(move || {
                    String::from(if context.value.get() == value {
                        "checked"
                    } else {
                        "unchecked"
                    })
                })
            }));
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
                let group = context.group.clone();
                move || group.unregister(token)
            });
            let space = SpacePress::new();

            PartRoot::new(as_child)
                .class(class)
                .role(Some(AccessRole::Radio))
                .label(label)
                .test_id(test_id)
                .node_ref(node_ref)
                .attrs(field)
                .attrs(invalid_attributes())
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
                .attr("aria-checked", {
                    let context = context.clone();
                    let value = value.clone();
                    move || {
                        if context.value.get() == value {
                            "true"
                        } else {
                            "false"
                        }
                    }
                })
                .attr("data-state", {
                    let context = context.clone();
                    let value = value.clone();
                    move || {
                        if context.value.get() == value {
                            "checked"
                        } else {
                            "unchecked"
                        }
                    }
                })
                .attr("tabindex", {
                    let context = context.clone();
                    let value = value.clone();
                    move || -> String {
                        // The selected item is the tab stop; when it is missing
                        // (no selection or removed from the tree), the first
                        // enabled item keeps the group reachable. The tab stop
                        // is computed once per group in a memo.
                        if context.tab_stop.get().as_deref() == Some(value.as_str()) {
                            String::from("0")
                        } else {
                            String::from("-1")
                        }
                    }
                })
                .on(Event::Click, {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    let value = value.clone();
                    move |cx| {
                        if cx.is_default_prevented() {
                            return;
                        }
                        if !disabled.get()
                            && !context.disabled.get()
                            && context.value.get() != value
                        {
                            (context.select)(value.clone());
                        }
                    }
                })
                .on(Event::KeyDown, {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    let value = value.clone();
                    move |cx| {
                        let InputEvent::Key(key) = cx.input() else {
                            return;
                        };
                        if key.state != KeyState::Pressed || cx.target() != cx.current_target() {
                            return;
                        }
                        if space.key_down(cx, key) {
                            return;
                        }
                        if disabled.get() || context.disabled.get() {
                            return;
                        }
                        let next = context
                            .group
                            .navigate(&value, key)
                            .or_else(|| context.group.navigate_edge(&value, key));
                        if let Some(next) = next {
                            cx.prevent_default();
                            if context.value.get() != next {
                                (context.select)(next);
                            }
                        }
                    }
                })
                .on(Event::KeyUp, {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    let value = value.clone();
                    move |cx| {
                        let InputEvent::Key(key) = cx.input() else {
                            return;
                        };
                        if cx.target() != cx.current_target() {
                            return;
                        }
                        if !space.key_up(cx, key) {
                            return;
                        }
                        if !disabled.get()
                            && !context.disabled.get()
                            && context.value.get() != value
                        {
                            (context.select)(value.clone());
                        }
                    }
                })
                .on(Event::Blur, move |_cx| space.disarm())
                .finish(children)
        },
    )
}
