//! Toggle primitive: a button that stays pressed.
//!
//! - Part: [`Toggle`](crate::toggle::Toggle) (role `button`)
//! - Keyboard: Enter toggles on key down, Space on key up
//! - State: controlled via `pressed` or uncontrolled via `default_pressed`;
//!   `data-state` is `on` or `off`, `aria-pressed` mirrors it as `true` or
//!   `false`
//!
//! # Example
//!
//! ```rust
//! use rui_core::tree::UiTree;
//! use rui_primitives::toggle::{Toggle, ToggleProps};
//!
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(Toggle(ToggleProps::builder().label("Bold").build()));
//! assert!(tree.node(root).is_some());
//! ```

use std::rc::Rc;

use rui_core::access::AccessRole;
use rui_core::reactive::{Callback, IntoCallback, IntoProp, Prop};
use rui_core::view::{Children, SourceLocation, View, component};
use rui_style::Class;

use crate::shared::{PartRoot, controllable, part_button};

/// Props for [`Toggle`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::toggle::ToggleProps;
///
/// let _props = ToggleProps::builder().build();
/// ```
pub struct ToggleProps {
    pub(crate) pressed: Option<Prop<bool>>,
    pub(crate) default_pressed: bool,
    pub(crate) on_change: Callback<bool>,
    pub(crate) disabled: Prop<bool>,
    pub(crate) label: Option<Prop<String>>,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`ToggleProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::toggle::ToggleProps;
///
/// let _props = ToggleProps::builder().build();
/// ```
#[derive(Default)]
pub struct TogglePropsBuilder {
    pressed: Option<Prop<bool>>,
    default_pressed: bool,
    on_change: Option<Callback<bool>>,
    disabled: Option<Prop<bool>>,
    label: Option<Prop<String>>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl ToggleProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toggle::ToggleProps;
    ///
    /// let _props = ToggleProps::builder().build();
    /// ```
    pub fn builder() -> TogglePropsBuilder {
        TogglePropsBuilder::default()
    }
}

impl TogglePropsBuilder {
    /// Sets the controlled pressed state; user toggles call `on_change` and
    /// the owner updates this binding.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::toggle::ToggleProps;
    ///
    /// let pressed = signal(false);
    /// let _props = ToggleProps::builder().pressed(pressed).build();
    /// ```
    pub fn pressed<M>(mut self, pressed: impl IntoProp<bool, M>) -> Self {
        self.pressed = Some(pressed.into_prop());
        self
    }

    /// Sets the initial state for uncontrolled use (default not pressed).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toggle::ToggleProps;
    ///
    /// let _props = ToggleProps::builder().default_pressed(true).build();
    /// ```
    pub fn default_pressed(mut self, default_pressed: bool) -> Self {
        self.default_pressed = default_pressed;
        self
    }

    /// Sets the callback invoked with the next state on user toggles.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toggle::ToggleProps;
    ///
    /// let _props = ToggleProps::builder().on_change(|pressed: bool| {}).build();
    /// ```
    pub fn on_change<M>(mut self, on_change: impl IntoCallback<bool, M>) -> Self {
        self.on_change = Some(on_change.into_callback());
        self
    }

    /// Sets whether the toggle is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toggle::ToggleProps;
    ///
    /// let _props = ToggleProps::builder().disabled(true).build();
    /// ```
    pub fn disabled<M>(mut self, disabled: impl IntoProp<bool, M>) -> Self {
        self.disabled = Some(disabled.into_prop());
        self
    }

    /// Sets the accessible name; without one the text content names the toggle.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toggle::ToggleProps;
    ///
    /// let _props = ToggleProps::builder().label("Name").build();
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
    /// use rui_primitives::toggle::ToggleProps;
    /// use rui_style::Class;
    ///
    /// let _props = ToggleProps::builder().class(Class::EMPTY).build();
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
    /// use rui_primitives::toggle::ToggleProps;
    ///
    /// let _props = ToggleProps::builder().test_id("part").build();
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
    /// use rui_primitives::toggle::ToggleProps;
    ///
    /// let _props = ToggleProps::builder().as_child(true).build();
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
    /// use rui_primitives::toggle::ToggleProps;
    ///
    /// let _props = ToggleProps::builder().children(Children::new()).build();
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
    /// use rui_primitives::toggle::ToggleProps;
    ///
    /// let _props = ToggleProps::builder().build();
    /// ```
    pub fn build(self) -> ToggleProps {
        ToggleProps {
            pressed: self.pressed,
            default_pressed: self.default_pressed,
            on_change: self.on_change.unwrap_or_else(|| Callback::new(|_| {})),
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            label: self.label,
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders a button with a pressed state.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::toggle::{Toggle, ToggleProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Toggle(
///     ToggleProps::builder().label("Bold").default_pressed(true).build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Toggle(props: ToggleProps) -> impl View {
    component(
        "Toggle",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let control = controllable(props.pressed, props.default_pressed, props.on_change);
            let disabled = props.disabled;
            let root = PartRoot::new(props.as_child)
                .class(props.class)
                .role(Some(AccessRole::Button))
                .label(props.label)
                .test_id(props.test_id)
                .attr("aria-pressed", {
                    let pressed = control.read.clone();
                    move || if pressed.get() { "true" } else { "false" }
                })
                .attr("data-state", {
                    let pressed = control.read.clone();
                    move || if pressed.get() { "on" } else { "off" }
                })
                .attr("disabled", {
                    let disabled = disabled.clone();
                    move || disabled.get()
                })
                .attr("data-disabled", {
                    let disabled = disabled.clone();
                    move || disabled.get()
                });
            part_button(
                root,
                props.children,
                Rc::new(move || {
                    if !disabled.get() {
                        (control.write)(!control.read.get());
                    }
                }),
            )
        },
    )
}
