//! Checkbox primitive with tri-state support.
//!
//! - Parts: [`Root`](crate::checkbox::Root) (role `checkbox`) and
//!   [`Indicator`](crate::checkbox::Indicator) (presentational state mirror)
//! - Keyboard: Space toggles (key down prevents scrolling, key up toggles)
//! - State: controlled via `checked` or uncontrolled via `default_checked`;
//!   `data-state` is `checked`, `unchecked`, or `indeterminate`, `aria-checked`
//!   is `true`, `false`, or `mixed`
//!
//! Activating an indeterminate checkbox moves it to `checked`, matching the
//! WAI-ARIA APG and Radix behavior.
//!
//! # Example
//!
//! ```rust
//! use rui_core::tree::UiTree;
//! use rui_primitives::checkbox::{Root, RootProps};
//!
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(Root(
//!     RootProps::builder().label("Accept terms").build(),
//! ));
//! assert!(tree.node(root).is_some());
//! ```

use rui_core::access::AccessRole;
use rui_core::events::{Event, InputEvent};
use rui_core::reactive::{Callback, IntoCallback, IntoProp, Prop, provide_context, use_context};
use rui_core::view::{Children, SourceLocation, View, component};
use rui_style::Class;

use crate::field::{connect_control, inherit_disabled, invalid_attributes};
use crate::shared::{Control, PartRoot, SpacePress, controllable};

/// Checked state of a [`Root`] checkbox.
///
/// # Example
///
/// ```rust
/// use rui_primitives::checkbox::CheckState;
///
/// assert_eq!(CheckState::Indeterminate.toggled(), CheckState::Checked);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CheckState {
    /// Not checked.
    #[default]
    Unchecked,
    /// Checked.
    Checked,
    /// Partially checked (mixed).
    Indeterminate,
}

impl CheckState {
    /// Returns the `data-state` attribute value for this state.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::checkbox::CheckState;
    ///
    /// assert_eq!(CheckState::Indeterminate.as_str(), "indeterminate");
    /// ```
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unchecked => "unchecked",
            Self::Checked => "checked",
            Self::Indeterminate => "indeterminate",
        }
    }

    /// Returns the `aria-checked` attribute value for this state.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::checkbox::CheckState;
    ///
    /// assert_eq!(CheckState::Indeterminate.aria_value(), "mixed");
    /// ```
    pub fn aria_value(self) -> &'static str {
        match self {
            Self::Unchecked => "false",
            Self::Checked => "true",
            Self::Indeterminate => "mixed",
        }
    }

    /// Returns the state after a user toggle: indeterminate becomes checked,
    /// checked becomes unchecked, and unchecked becomes checked.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::checkbox::CheckState;
    ///
    /// assert_eq!(CheckState::Checked.toggled(), CheckState::Unchecked);
    /// assert_eq!(CheckState::Unchecked.toggled(), CheckState::Checked);
    /// ```
    pub fn toggled(self) -> Self {
        match self {
            Self::Unchecked | Self::Indeterminate => Self::Checked,
            Self::Checked => Self::Unchecked,
        }
    }
}

/// Context that [`Root`] provides to its parts.
#[derive(Clone)]
pub(crate) struct CheckboxContext {
    pub(crate) control: Control<CheckState>,
    pub(crate) disabled: Prop<bool>,
}

/// Props for [`Root`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::checkbox::{CheckState, RootProps};
///
/// let props = RootProps::builder()
///     .default_checked(CheckState::Indeterminate)
///     .build();
/// ```
pub struct RootProps {
    pub(crate) checked: Option<Prop<CheckState>>,
    pub(crate) default_checked: CheckState,
    pub(crate) on_change: Callback<CheckState>,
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
/// use rui_primitives::checkbox::RootProps;
///
/// let props = RootProps::builder().build();
/// ```
#[derive(Default)]
pub struct RootPropsBuilder {
    checked: Option<Prop<CheckState>>,
    default_checked: Option<CheckState>,
    on_change: Option<Callback<CheckState>>,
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
    /// use rui_primitives::checkbox::RootProps;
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
    /// use rui_primitives::checkbox::{CheckState, RootProps};
    ///
    /// let checked = signal(CheckState::Unchecked);
    /// let _props = RootProps::builder().checked(checked).build();
    /// ```
    pub fn checked<M>(mut self, checked: impl IntoProp<CheckState, M>) -> Self {
        self.checked = Some(checked.into_prop());
        self
    }

    /// Sets the initial state for uncontrolled use.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::checkbox::{CheckState, RootProps};
    ///
    /// let _props = RootProps::builder()
    ///     .default_checked(CheckState::Checked)
    ///     .build();
    /// ```
    pub fn default_checked(mut self, default_checked: CheckState) -> Self {
        self.default_checked = Some(default_checked);
        self
    }

    /// Sets the callback invoked with the next state on user toggles.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::checkbox::{CheckState, RootProps};
    ///
    /// let _props = RootProps::builder()
    ///     .on_change(|state: CheckState| {})
    ///     .build();
    /// ```
    pub fn on_change<M>(mut self, on_change: impl IntoCallback<CheckState, M>) -> Self {
        self.on_change = Some(on_change.into_callback());
        self
    }

    /// Sets whether the checkbox is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::checkbox::RootProps;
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
    /// use rui_primitives::checkbox::RootProps;
    /// use rui_style::Class;
    ///
    /// let _props = RootProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the accessible name of the checkbox.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::checkbox::RootProps;
    ///
    /// let _props = RootProps::builder().label("Accept terms").build();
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
    /// use rui_primitives::checkbox::RootProps;
    ///
    /// let _props = RootProps::builder().test_id("terms").build();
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
    /// use rui_primitives::checkbox::RootProps;
    ///
    /// let _props = RootProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the checkbox (or adopted with
    /// `as_child`).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::checkbox::RootProps;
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
    /// use rui_primitives::checkbox::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn build(self) -> RootProps {
        RootProps {
            checked: self.checked,
            default_checked: self.default_checked.unwrap_or_default(),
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

/// Renders the checkbox itself with role `checkbox`.
///
/// Click and Space toggle the state; the state is controlled when `checked`
/// is set and internal otherwise.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::checkbox::{Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(RootProps::builder().label("OK").build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Root(props: RootProps) -> impl View {
    component(
        "Checkbox.Root",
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
                Prop::closure(move || control.read.get().as_str().to_string())
            }));
            provide_context(CheckboxContext {
                control: control.clone(),
                disabled: disabled.clone(),
            });
            let space = SpacePress::new();

            PartRoot::new(as_child)
                .class(class)
                .role(Some(AccessRole::Checkbox))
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
                    move || control.read.get().aria_value()
                })
                .attr("data-state", {
                    let control = control.clone();
                    move || control.read.get().as_str()
                })
                .on(Event::Click, {
                    let control = control.clone();
                    let disabled = disabled.clone();
                    move |cx| {
                        if cx.is_default_prevented() {
                            return;
                        }
                        if !disabled.get() {
                            let next = control.read.get().toggled();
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
                            let next = control.read.get().toggled();
                            (control.write)(next);
                        }
                    }
                })
                .on(Event::Blur, move |_cx| space.disarm())
                .finish(children)
        },
    )
}

/// Props for [`Indicator`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::checkbox::IndicatorProps;
///
/// let props = IndicatorProps::builder().build();
/// ```
pub struct IndicatorProps {
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`IndicatorProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::checkbox::IndicatorProps;
///
/// let props = IndicatorProps::builder().build();
/// ```
#[derive(Default)]
pub struct IndicatorPropsBuilder {
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl IndicatorProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::checkbox::IndicatorProps;
    ///
    /// let _props = IndicatorProps::builder().build();
    /// ```
    pub fn builder() -> IndicatorPropsBuilder {
        IndicatorPropsBuilder::default()
    }
}

impl IndicatorPropsBuilder {
    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::checkbox::IndicatorProps;
    /// use rui_style::Class;
    ///
    /// let _props = IndicatorProps::builder().class(Class::EMPTY).build();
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
    /// use rui_primitives::checkbox::IndicatorProps;
    ///
    /// let _props = IndicatorProps::builder().test_id("tick").build();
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
    /// use rui_primitives::checkbox::IndicatorProps;
    ///
    /// let _props = IndicatorProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the indicator (or adopted with
    /// `as_child`).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::checkbox::IndicatorProps;
    ///
    /// let _props = IndicatorProps::builder()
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
    /// use rui_primitives::checkbox::IndicatorProps;
    ///
    /// let _props = IndicatorProps::builder().build();
    /// ```
    pub fn build(self) -> IndicatorProps {
        IndicatorProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the visual indicator inside [`Root`].
///
/// The indicator is presentational (`aria-hidden`) and mirrors the root state
/// through `data-state` and `data-disabled` for styling.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::checkbox::{Indicator, IndicatorProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .children(Children::new().child(Indicator(IndicatorProps::builder().build())))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Indicator(props: IndicatorProps) -> impl View {
    component(
        "Checkbox.Indicator",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let IndicatorProps {
                class,
                test_id,
                as_child,
                children,
            } = props;
            let context = use_context::<CheckboxContext>()
                .expect("Checkbox.Indicator must be placed inside Checkbox.Root");

            PartRoot::new(as_child)
                .class(class)
                .test_id(test_id)
                .attr("aria-hidden", "true")
                .attr("data-state", move || context.control.read.get().as_str())
                .attr("data-disabled", move || context.disabled.get())
                .finish(children)
        },
    )
}
