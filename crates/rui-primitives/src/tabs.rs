//! Tabs primitive with automatic or manual activation.
//!
//! - Parts: [`Root`](crate::tabs::Root) (state), [`List`](crate::tabs::List)
//!   (role `tablist`), [`Tab`](crate::tabs::Tab) (role `tab`), and
//!   [`Panel`](crate::tabs::Panel) (role `tabpanel`)
//! - Keyboard: arrow keys move focus per orientation (wrapping), Home/End jump
//!   to the first/last tab; with [`ActivationMode::Automatic`](crate::tabs::ActivationMode::Automatic)
//!   moving focus also activates, with
//!   [`ActivationMode::Manual`](crate::tabs::ActivationMode::Manual) Enter or Space
//!   activates
//!   the focused tab
//! - State: controlled via `value` or uncontrolled via `default_value`; tabs
//!   expose `aria-selected`, `data-state` (`active`/`inactive`), and a roving
//!   `tabindex`; static panel content stays mounted (hidden while inactive),
//!   factory content unmounts while inactive, and tab and panel are linked
//!   through `aria-controls`/`aria-labelledby`
//!
//! Navigation reuses [`crate::roving`]; disabled tabs are skipped and
//! [`Direction`](crate::roving::Direction) mirrors Left/Right for right-to-left
//! reading.
//!
//! # Example
//!
//! ```rust
//! use rui_core::tree::UiTree;
//! use rui_core::view::Children;
//! use rui_primitives::tabs::{List, ListProps, Panel, PanelProps, Root, RootProps, Tab, TabProps};
//!
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(Root(
//!     RootProps::builder()
//!         .default_value("one")
//!         .children(
//!             Children::new()
//!                 .child(List(
//!                     ListProps::builder()
//!                         .children(
//!                             Children::new()
//!                                 .child(Tab(TabProps::builder().value("one").label("One").build()))
//!                                 .child(Tab(TabProps::builder().value("two").label("Two").build())),
//!                         )
//!                         .build(),
//!                 ))
//!                 .child(Panel(PanelProps::builder().value("one").build()))
//!                 .child(Panel(PanelProps::builder().value("two").build())),
//!         )
//!         .build(),
//! ));
//! assert!(tree.node(root).is_some());
//! ```

use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use rui_core::access::AccessRole;
use rui_core::events::{Event, InputEvent, Key, KeyState, NamedKey};
use rui_core::reactive::{
    Callback, IntoCallback, IntoProp, Memo, Prop, memo, on_cleanup, provide_context, use_context,
};
use rui_core::view::{AnyView, Children, NodeRef, Show, SourceLocation, View, component};
use rui_style::{Class, Condition, Display, Prop as StyleProp, StyleDecl};

use crate::roving::{Direction, Orientation, RovingGroup, RovingItem};
use crate::shared::{PartRoot, SpacePress, controllable};

/// Class that hides inactive tab panels (`display: none`).
const HIDDEN_CLASS: Class = Class::from_static(
    "hidden",
    &[StyleDecl::new(
        Condition::Always,
        StyleProp::Display(Display::None),
    )],
);

/// How tabs activate when focus moves with the arrow keys.
///
/// # Example
///
/// ```rust
/// use rui_primitives::tabs::ActivationMode;
///
/// assert_ne!(ActivationMode::Automatic, ActivationMode::Manual);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ActivationMode {
    /// Moving focus with arrow keys activates the focused tab immediately.
    #[default]
    Automatic,
    /// Arrow keys only move focus; Enter or Space activates the focused tab.
    Manual,
}

/// Context that [`Root`](crate::tabs::Root) provides to its parts.
#[derive(Clone)]
pub(crate) struct TabsContext {
    pub(crate) value: Prop<String>,
    pub(crate) activate: Rc<dyn Fn(String)>,
    pub(crate) orientation: Orientation,
    pub(crate) activation: ActivationMode,
    pub(crate) disabled: Prop<bool>,
    pub(crate) group: RovingGroup,
    /// The one tab stop of the list, computed once per change in a memo so
    /// every tab binding only compares its value with it.
    pub(crate) tab_stop: Memo<Option<String>>,
    pub(crate) id_prefix: String,
}

/// Unique prefix per tabs root for the tab/panel aria linkage.
fn next_id_prefix() -> String {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    format!("tabs-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed))
}

/// Encodes a tab value for use inside an element id.
///
/// ASCII alphanumerics pass through; every other UTF-8 byte becomes `%XX`.
/// The encoding is injective, so distinct values ("a b", "a-b", "π", "ñ")
/// never produce the same id and tab/panel linkage cannot collide.
fn id_slice(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// DOM element id shared by a tab and its panel for aria linkage.
fn tab_dom_id(context: &TabsContext, value: &str) -> String {
    format!("{}-{}", context.id_prefix, id_slice(value))
}

/// Props for [`Root`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::tabs::RootProps;
///
/// let props = RootProps::builder().default_value("one").build();
/// ```
pub struct RootProps {
    pub(crate) value: Option<Prop<String>>,
    pub(crate) default_value: String,
    pub(crate) on_change: Callback<String>,
    pub(crate) orientation: Orientation,
    pub(crate) direction: Direction,
    pub(crate) activation: ActivationMode,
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
/// use rui_primitives::tabs::RootProps;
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
    activation: Option<ActivationMode>,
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
    /// use rui_primitives::tabs::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn builder() -> RootPropsBuilder {
        RootPropsBuilder::default()
    }
}

impl RootPropsBuilder {
    /// Sets the controlled value; user activation calls `on_change` and the
    /// owner updates this binding.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::tabs::RootProps;
    ///
    /// let value = signal(String::from("one"));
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
    /// use rui_primitives::tabs::RootProps;
    ///
    /// let _props = RootProps::builder().default_value("one").build();
    /// ```
    pub fn default_value(mut self, default_value: impl Into<String>) -> Self {
        self.default_value = Some(default_value.into());
        self
    }

    /// Sets the callback invoked with the next value on user activation.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::tabs::RootProps;
    ///
    /// let _props = RootProps::builder()
    ///     .on_change(|value: String| {})
    ///     .build();
    /// ```
    pub fn on_change<M>(mut self, on_change: impl IntoCallback<String, M>) -> Self {
        self.on_change = Some(on_change.into_callback());
        self
    }

    /// Sets the orientation (default horizontal); it maps the arrow keys and
    /// is exposed as `data-orientation` and `aria-orientation`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::roving::Orientation;
    /// use rui_primitives::tabs::RootProps;
    ///
    /// let _props = RootProps::builder()
    ///     .orientation(Orientation::Vertical)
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
    /// use rui_primitives::roving::Direction;
    /// use rui_primitives::tabs::RootProps;
    ///
    /// let _props = RootProps::builder().direction(Direction::Rtl).build();
    /// ```
    pub fn direction(mut self, direction: Direction) -> Self {
        self.direction = Some(direction);
        self
    }

    /// Sets the activation mode (default automatic).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::tabs::{ActivationMode, RootProps};
    ///
    /// let _props = RootProps::builder()
    ///     .activation(ActivationMode::Manual)
    ///     .build();
    /// ```
    pub fn activation(mut self, activation: ActivationMode) -> Self {
        self.activation = Some(activation);
        self
    }

    /// Sets whether the whole tabs widget is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::tabs::RootProps;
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
    /// use rui_primitives::tabs::RootProps;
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
    /// use rui_primitives::tabs::RootProps;
    ///
    /// let _props = RootProps::builder().test_id("tabs").build();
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
    /// use rui_primitives::tabs::RootProps;
    ///
    /// let _props = RootProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the root (or adopted with
    /// `as_child`).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::tabs::RootProps;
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
    /// use rui_primitives::tabs::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn build(self) -> RootProps {
        RootProps {
            value: self.value,
            default_value: self.default_value.unwrap_or_default(),
            on_change: self.on_change.unwrap_or_else(|| Callback::new(|_| {})),
            orientation: self.orientation.unwrap_or_default(),
            direction: self.direction.unwrap_or_default(),
            activation: self.activation.unwrap_or_default(),
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the tabs root and provides the context its parts read.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::tabs::{Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(RootProps::builder().build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Root(props: RootProps) -> impl View {
    component(
        "Tabs.Root",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let RootProps {
                value,
                default_value,
                on_change,
                orientation,
                direction,
                activation,
                disabled,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let control = controllable(value, default_value, on_change);
            let group = RovingGroup::with_direction(orientation, true, direction);
            // The tab stop is computed once per change for the whole list:
            // the active enabled tab, or the first enabled tab when the
            // activation is missing. Every tab binding only compares its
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
            let context = TabsContext {
                value: control.read.clone(),
                activate: control.write.clone(),
                orientation,
                activation,
                disabled: disabled.clone(),
                group,
                tab_stop,
                id_prefix: next_id_prefix(),
            };
            provide_context(context);

            PartRoot::new(as_child)
                .class(class)
                .test_id(test_id)
                .attr("data-disabled", move || disabled.get())
                .attr("data-orientation", orientation.as_str())
                .finish(children)
        },
    )
}

/// Props for [`List`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::tabs::ListProps;
///
/// let props = ListProps::builder().label("Views").build();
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
/// use rui_primitives::tabs::ListProps;
///
/// let props = ListProps::builder().build();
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
    /// use rui_primitives::tabs::ListProps;
    ///
    /// let _props = ListProps::builder().build();
    /// ```
    pub fn builder() -> ListPropsBuilder {
        ListPropsBuilder::default()
    }
}

impl ListPropsBuilder {
    /// Sets the accessible name of the tab list.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::tabs::ListProps;
    ///
    /// let _props = ListProps::builder().label("Views").build();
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
    /// use rui_primitives::tabs::ListProps;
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
    /// use rui_primitives::tabs::ListProps;
    ///
    /// let _props = ListProps::builder().test_id("list").build();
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
    /// use rui_primitives::tabs::ListProps;
    ///
    /// let _props = ListProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the list (or adopted with
    /// `as_child`).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::tabs::ListProps;
    ///
    /// let _props = ListProps::builder()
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
    /// use rui_primitives::tabs::ListProps;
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

/// Renders the tab list with role `tablist`.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::tabs::{List, ListProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .children(Children::new().child(List(ListProps::builder().build())))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn List(props: ListProps) -> impl View {
    component(
        "Tabs.List",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let ListProps {
                label,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let context =
                use_context::<TabsContext>().expect("Tabs.List must be placed inside Tabs.Root");

            PartRoot::new(as_child)
                .class(class)
                .role(Some(AccessRole::TabList))
                .label(label)
                .test_id(test_id)
                .attr("aria-orientation", context.orientation.as_str())
                .attr("data-orientation", context.orientation.as_str())
                .finish(children)
        },
    )
}

/// Props for [`Tab`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::tabs::TabProps;
///
/// let props = TabProps::builder().value("one").label("One").build();
/// ```
pub struct TabProps {
    pub(crate) value: String,
    pub(crate) disabled: Prop<bool>,
    pub(crate) label: Option<Prop<String>>,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`TabProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::tabs::TabProps;
///
/// let props = TabProps::builder().value("one").build();
/// ```
#[derive(Default)]
pub struct TabPropsBuilder {
    value: Option<String>,
    disabled: Option<Prop<bool>>,
    label: Option<Prop<String>>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl TabProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::tabs::TabProps;
    ///
    /// let _props = TabProps::builder().value("one").build();
    /// ```
    pub fn builder() -> TabPropsBuilder {
        TabPropsBuilder::default()
    }
}

impl TabPropsBuilder {
    /// Sets the identifying value of the tab (required); the matching
    /// [`Panel`] uses the same value.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::tabs::TabProps;
    ///
    /// let _props = TabProps::builder().value("one").build();
    /// ```
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    /// Sets whether the tab is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::tabs::TabProps;
    ///
    /// let _props = TabProps::builder().value("one").disabled(true).build();
    /// ```
    pub fn disabled<M>(mut self, disabled: impl IntoProp<bool, M>) -> Self {
        self.disabled = Some(disabled.into_prop());
        self
    }

    /// Sets the accessible name of the tab.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::tabs::TabProps;
    ///
    /// let _props = TabProps::builder().value("one").label("One").build();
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
    /// use rui_primitives::tabs::TabProps;
    /// use rui_style::Class;
    ///
    /// let _props = TabProps::builder()
    ///     .value("one")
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
    /// use rui_primitives::tabs::TabProps;
    ///
    /// let _props = TabProps::builder()
    ///     .value("one")
    ///     .test_id("tab-one")
    ///     .build();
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
    /// use rui_primitives::tabs::TabProps;
    ///
    /// let _props = TabProps::builder().value("one").as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the tab (or adopted with
    /// `as_child`).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::tabs::TabProps;
    ///
    /// let _props = TabProps::builder()
    ///     .value("one")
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
    /// use rui_primitives::tabs::TabProps;
    ///
    /// let _props = TabProps::builder().value("one").build();
    /// ```
    pub fn build(self) -> TabProps {
        TabProps {
            value: self.value.expect("Tabs.Tab requires a value"),
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            label: self.label,
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders one tab with role `tab`.
///
/// Click activates the tab. Arrow keys and Home/End move focus through the
/// registered tabs; automatic activation also selects the focused tab, manual
/// activation waits for Enter or Space. The tab registers itself in the group
/// for roving tabindex navigation.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::tabs::{List, ListProps, Root, RootProps, Tab, TabProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .children(Children::new().child(List(
///             ListProps::builder()
///                 .children(Children::new().child(Tab(
///                     TabProps::builder().value("one").label("One").build(),
///                 )))
///                 .build(),
///         )))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Tab(props: TabProps) -> impl View {
    component(
        "Tabs.Tab",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let TabProps {
                value,
                disabled,
                label,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let context =
                use_context::<TabsContext>().expect("Tabs.Tab must be placed inside Tabs.Root");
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
                .role(Some(AccessRole::Tab))
                .label(label)
                .test_id(test_id)
                .node_ref(node_ref)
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
                .attr("aria-selected", {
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
                            "active"
                        } else {
                            "inactive"
                        }
                    }
                })
                .attr("tabindex", {
                    let context = context.clone();
                    let value = value.clone();
                    move || -> String {
                        // The active tab is the tab stop; when it is missing
                        // (no selection or removed from the tree), the first
                        // enabled tab keeps the group reachable. The tab stop
                        // is computed once per group in a memo.
                        if context.tab_stop.get().as_deref() == Some(value.as_str()) {
                            String::from("0")
                        } else {
                            String::from("-1")
                        }
                    }
                })
                .attr("id", format!("{}-tab", tab_dom_id(&context, &value)))
                .attr(
                    "aria-controls",
                    format!("{}-panel", tab_dom_id(&context, &value)),
                )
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
                            (context.activate)(value.clone());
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
                        match &key.key {
                            Key::Named(NamedKey::Space) => {
                                space.key_down(cx, key);
                                return;
                            }
                            Key::Named(NamedKey::Enter) => {
                                cx.prevent_default();
                                if key.repeat {
                                    return;
                                }
                                if !disabled.get()
                                    && !context.disabled.get()
                                    && context.value.get() != value
                                {
                                    (context.activate)(value.clone());
                                }
                                return;
                            }
                            _ => {}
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
                            if context.activation == ActivationMode::Automatic
                                && context.value.get() != next
                            {
                                (context.activate)(next);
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
                            (context.activate)(value.clone());
                        }
                    }
                })
                .on(Event::Blur, move |_cx| space.disarm())
                .finish(children)
        },
    )
}

/// Props for [`Panel`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::tabs::PanelProps;
///
/// let props = PanelProps::builder().value("one").build();
/// ```
pub struct PanelProps {
    pub(crate) value: String,
    pub(crate) force_mount: bool,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Option<Children>,
    pub(crate) content: Option<Rc<dyn Fn() -> AnyView>>,
}

/// Builder for [`PanelProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::tabs::PanelProps;
///
/// let props = PanelProps::builder().value("one").build();
/// ```
#[derive(Default)]
pub struct PanelPropsBuilder {
    value: Option<String>,
    force_mount: bool,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
    content: Option<Rc<dyn Fn() -> AnyView>>,
}

impl PanelProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::tabs::PanelProps;
    ///
    /// let _props = PanelProps::builder().value("one").build();
    /// ```
    pub fn builder() -> PanelPropsBuilder {
        PanelPropsBuilder::default()
    }
}

impl PanelPropsBuilder {
    /// Sets the value of the tab this panel belongs to (required).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::tabs::PanelProps;
    ///
    /// let _props = PanelProps::builder().value("one").build();
    /// ```
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    /// Keeps a factory panel ([`PanelPropsBuilder::content`]) mounted while
    /// inactive (hidden via `display: none`) instead of unmounting it. Static
    /// [`PanelPropsBuilder::children`] panels always stay mounted, so this only
    /// affects factory panels. Default false.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::tabs::PanelProps;
    ///
    /// let _props = PanelProps::builder()
    ///     .value("one")
    ///     .force_mount(true)
    ///     .build();
    /// ```
    pub fn force_mount(mut self, force_mount: bool) -> Self {
        self.force_mount = force_mount;
        self
    }

    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::tabs::PanelProps;
    /// use rui_style::Class;
    ///
    /// let _props = PanelProps::builder()
    ///     .value("one")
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
    /// use rui_primitives::tabs::PanelProps;
    ///
    /// let _props = PanelProps::builder()
    ///     .value("one")
    ///     .test_id("panel-one")
    ///     .build();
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
    /// use rui_primitives::tabs::PanelProps;
    ///
    /// let _props = PanelProps::builder().value("one").as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the static panel content. The panel mounts once and stays mounted;
    /// while inactive it is hidden (`display: none`) and excluded from the
    /// accessibility tree. This is the form `view!` element bodies expand to.
    /// Takes precedence over [`PanelPropsBuilder::content`].
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::tabs::PanelProps;
    ///
    /// let _props = PanelProps::builder()
    ///     .value("one")
    ///     .children(Children::new())
    ///     .build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Sets the panel content as a factory. The panel unmounts while inactive
    /// and remounts with fresh views on activation. With
    /// [`PanelPropsBuilder::force_mount`] the factory runs once and the panel
    /// stays mounted, hidden while inactive.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::tabs::PanelProps;
    ///
    /// let _props = PanelProps::builder()
    ///     .value("one")
    ///     .content(|| div())
    ///     .build();
    /// ```
    pub fn content<V: View>(mut self, content: impl Fn() -> V + 'static) -> Self {
        self.content = Some(Rc::new(move || AnyView::new(content())));
        self
    }

    /// Builds the props; panics when the required `value` is missing.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::tabs::PanelProps;
    ///
    /// let _props = PanelProps::builder().value("one").build();
    /// ```
    pub fn build(self) -> PanelProps {
        PanelProps {
            value: self.value.expect("Tabs.Panel requires a value"),
            force_mount: self.force_mount,
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children,
            content: self.content,
        }
    }
}

/// Renders the panel of one tab with role `tabpanel`.
///
/// Static [`PanelPropsBuilder::children`] mount once and stay mounted, hidden
/// (`display: none`) while inactive. Factory [`PanelPropsBuilder::content`]
/// unmount while inactive and remount on activation, unless `force_mount` is
/// set. `data-state` mirrors the state for styling. The panel is linked to its
/// tab for accessibility: the tab points to the panel with `aria-controls`,
/// the panel back with `aria-labelledby`.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::tabs::{Panel, PanelProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .default_value("one")
///         .children(Children::new().child(Panel(
///             PanelProps::builder().value("one").build(),
///         )))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Panel(props: PanelProps) -> impl View {
    component(
        "Tabs.Panel",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let PanelProps {
                value,
                force_mount,
                class,
                test_id,
                as_child,
                children,
                content,
            } = props;
            let context =
                use_context::<TabsContext>().expect("Tabs.Panel must be placed inside Tabs.Root");
            let is_active: Rc<dyn Fn() -> bool> = Rc::new({
                let context = context.clone();
                let value = value.clone();
                move || context.value.get() == value
            });
            let build_panel = {
                let context = context.clone();
                let value = value.clone();
                let is_active = is_active.clone();
                move |body: AnyView| -> AnyView {
                    let dom_id = tab_dom_id(&context, &value);
                    PartRoot::new(as_child)
                        .class(class.clone())
                        .role(Some(AccessRole::TabPanel))
                        .test_id(test_id.clone())
                        .attr("id", format!("{dom_id}-panel"))
                        .attr("aria-labelledby", format!("{dom_id}-tab"))
                        .attr("data-state", {
                            let is_active = is_active.clone();
                            move || {
                                if is_active() { "active" } else { "inactive" }
                            }
                        })
                        .class_if(
                            {
                                let is_active = is_active.clone();
                                move || !is_active()
                            },
                            HIDDEN_CLASS,
                        )
                        .finish(Children::new().child(body))
                }
            };

            match (children, content) {
                // Static content mounts once and stays mounted, hidden while
                // inactive; `view!` element bodies expand to this form.
                (Some(children), _) => build_panel(AnyView::new(children)),
                (None, Some(factory)) if force_mount => build_panel(factory()),
                (None, Some(factory)) => AnyView::new(Show::new(
                    {
                        let is_active = is_active.clone();
                        move || is_active()
                    },
                    move || build_panel(factory()),
                    || (),
                )),
                (None, None) => build_panel(AnyView::new(())),
            }
        },
    )
}
