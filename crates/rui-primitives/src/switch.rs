//! Switch primitive.
//!
//! - Parts: [`Root`](crate::switch::Root) (role `switch`) and
//!   [`Thumb`](crate::switch::Thumb) (presentational state mirror)
//! - Keyboard: Space toggles (key down prevents scrolling, key up toggles)
//! - State: controlled via `checked` or uncontrolled via `default_checked`;
//!   `data-state` is `checked` or `unchecked`, `aria-checked` mirrors it as
//!   `true` or `false`
//!
//! # Example
//!
//! ```rust
//! use rui_core::tree::UiTree;
//! use rui_primitives::switch::{Root, RootProps};
//!
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(Root(RootProps::builder().label("Wi-Fi").build()));
//! assert!(tree.node(root).is_some());
//! ```

use rui_core::access::AccessRole;
use rui_core::events::{Event, InputEvent};
use rui_core::reactive::{Callback, IntoCallback, IntoProp, Prop, provide_context, use_context};
use rui_core::view::{Children, SourceLocation, View, component};
use rui_style::Class;

use crate::field::{connect_control, inherit_disabled, invalid_attributes};
use crate::shared::{Control, PartRoot, SpacePress, controllable};

/// Context that [`Root`] provides to its parts.
#[derive(Clone)]
pub(crate) struct SwitchContext {
    pub(crate) control: Control<bool>,
    pub(crate) disabled: Prop<bool>,
}

/// Props for [`Root`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::switch::RootProps;
///
/// let props = RootProps::builder().default_checked(true).build();
/// ```
pub struct RootProps {
    pub(crate) checked: Option<Prop<bool>>,
    pub(crate) default_checked: bool,
    pub(crate) on_change: Callback<bool>,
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
/// use rui_primitives::switch::RootProps;
///
/// let props = RootProps::builder().build();
/// ```
#[derive(Default)]
pub struct RootPropsBuilder {
    checked: Option<Prop<bool>>,
    default_checked: Option<bool>,
    on_change: Option<Callback<bool>>,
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
    /// use rui_primitives::switch::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn builder() -> RootPropsBuilder {
        RootPropsBuilder::default()
    }
}

impl RootPropsBuilder {
    /// Sets the controlled checked state; user toggles call `on_change` and
    /// the owner updates this binding.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::switch::RootProps;
    ///
    /// let checked = signal(false);
    /// let _props = RootProps::builder().checked(checked).build();
    /// ```
    pub fn checked<M>(mut self, checked: impl IntoProp<bool, M>) -> Self {
        self.checked = Some(checked.into_prop());
        self
    }

    /// Sets the initial state for uncontrolled use.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::switch::RootProps;
    ///
    /// let _props = RootProps::builder().default_checked(true).build();
    /// ```
    pub fn default_checked(mut self, default_checked: bool) -> Self {
        self.default_checked = Some(default_checked);
        self
    }

    /// Sets the callback invoked with the next state on user toggles.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::switch::RootProps;
    ///
    /// let _props = RootProps::builder().on_change(|checked: bool| {}).build();
    /// ```
    pub fn on_change<M>(mut self, on_change: impl IntoCallback<bool, M>) -> Self {
        self.on_change = Some(on_change.into_callback());
        self
    }

    /// Sets whether the switch is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::switch::RootProps;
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
    /// use rui_primitives::switch::RootProps;
    /// use rui_style::Class;
    ///
    /// let _props = RootProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the accessible name of the switch.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::switch::RootProps;
    ///
    /// let _props = RootProps::builder().label("Wi-Fi").build();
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
    /// use rui_primitives::switch::RootProps;
    ///
    /// let _props = RootProps::builder().test_id("wifi").build();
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
    /// use rui_primitives::switch::RootProps;
    ///
    /// let _props = RootProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the switch (or adopted with
    /// `as_child`).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::switch::RootProps;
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
    /// use rui_primitives::switch::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn build(self) -> RootProps {
        RootProps {
            checked: self.checked,
            default_checked: self.default_checked.unwrap_or(false),
            on_change: self.on_change.unwrap_or_else(|| Callback::new(|_| {})),
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            label: self.label,
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the switch itself with role `switch`.
///
/// Click and Space toggle the state; the state is controlled when `checked`
/// is set and internal otherwise.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::switch::{Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(RootProps::builder().label("OK").build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Root(props: RootProps) -> impl View {
    component(
        "Switch.Root",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let RootProps {
                checked,
                default_checked,
                on_change,
                disabled,
                class,
                label,
                test_id,
                as_child,
                children,
            } = props;
            let control = controllable(checked, default_checked, on_change);
            let disabled = inherit_disabled(disabled);
            let field = connect_control(Some({
                let control = control.clone();
                Prop::closure(move || {
                    String::from(if control.read.get() {
                        "checked"
                    } else {
                        "unchecked"
                    })
                })
            }));
            provide_context(SwitchContext {
                control: control.clone(),
                disabled: disabled.clone(),
            });
            let space = SpacePress::new();

            PartRoot::new(as_child)
                .class(class)
                .role(Some(AccessRole::Switch))
                .label(label)
                .test_id(test_id)
                .attrs(field)
                .attrs(invalid_attributes())
                .attr("disabled", {
                    let disabled = disabled.clone();
                    move || disabled.get()
                })
                .attr("data-disabled", {
                    let disabled = disabled.clone();
                    move || disabled.get()
                })
                .attr("aria-checked", {
                    let control = control.clone();
                    move || if control.read.get() { "true" } else { "false" }
                })
                .attr("data-state", {
                    let control = control.clone();
                    move || {
                        if control.read.get() {
                            "checked"
                        } else {
                            "unchecked"
                        }
                    }
                })
                .on(Event::Click, {
                    let control = control.clone();
                    let disabled = disabled.clone();
                    move |cx| {
                        if cx.is_default_prevented() {
                            return;
                        }
                        if !disabled.get() {
                            let next = !control.read.get();
                            (control.write)(next);
                        }
                    }
                })
                .on(Event::KeyDown, {
                    move |cx| {
                        let InputEvent::Key(key) = cx.input() else {
                            return;
                        };
                        if cx.target() != cx.current_target() {
                            return;
                        }
                        space.key_down(cx, key);
                    }
                })
                .on(Event::KeyUp, {
                    let control = control.clone();
                    let disabled = disabled.clone();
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
                        if !disabled.get() {
                            let next = !control.read.get();
                            (control.write)(next);
                        }
                    }
                })
                .on(Event::Blur, move |_cx| space.disarm())
                .finish(children)
        },
    )
}

/// Props for [`Thumb`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::switch::ThumbProps;
///
/// let props = ThumbProps::builder().build();
/// ```
pub struct ThumbProps {
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`ThumbProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::switch::ThumbProps;
///
/// let props = ThumbProps::builder().build();
/// ```
#[derive(Default)]
pub struct ThumbPropsBuilder {
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl ThumbProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::switch::ThumbProps;
    ///
    /// let _props = ThumbProps::builder().build();
    /// ```
    pub fn builder() -> ThumbPropsBuilder {
        ThumbPropsBuilder::default()
    }
}

impl ThumbPropsBuilder {
    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::switch::ThumbProps;
    /// use rui_style::Class;
    ///
    /// let _props = ThumbProps::builder().class(Class::EMPTY).build();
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
    /// use rui_primitives::switch::ThumbProps;
    ///
    /// let _props = ThumbProps::builder().test_id("knob").build();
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
    /// use rui_primitives::switch::ThumbProps;
    ///
    /// let _props = ThumbProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the thumb (or adopted with
    /// `as_child`).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::switch::ThumbProps;
    ///
    /// let _props = ThumbProps::builder()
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
    /// use rui_primitives::switch::ThumbProps;
    ///
    /// let _props = ThumbProps::builder().build();
    /// ```
    pub fn build(self) -> ThumbProps {
        ThumbProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the movable thumb inside [`Root`].
///
/// The thumb is presentational (`aria-hidden`) and mirrors the root state
/// through `data-state` and `data-disabled` for styling.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::switch::{Root, RootProps, Thumb, ThumbProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .children(Children::new().child(Thumb(ThumbProps::builder().build())))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Thumb(props: ThumbProps) -> impl View {
    component(
        "Switch.Thumb",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let ThumbProps {
                class,
                test_id,
                as_child,
                children,
            } = props;
            let context = use_context::<SwitchContext>()
                .expect("Switch.Thumb must be placed inside Switch.Root");

            PartRoot::new(as_child)
                .class(class)
                .test_id(test_id)
                .attr("aria-hidden", "true")
                .attr("data-state", move || {
                    if context.control.read.get() {
                        "checked"
                    } else {
                        "unchecked"
                    }
                })
                .attr("data-disabled", move || context.disabled.get())
                .finish(children)
        },
    )
}
