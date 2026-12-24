//! Pressable primitive: the base for everything clickable.
//!
//! - Role: `button`
//! - Keyboard: Enter activates on key down, Space activates on key up
//! - Pointer: mouse, touch, and pen activate on click; dragging away from the
//!   element cancels the press
//! - State: `data-pressed` while held down, `data-disabled` and `disabled`
//!   when disabled
//!
//! The tree dispatches `Click` only when press and release share an ancestor,
//! so releasing outside the element never activates it. `PointerLeave` clears
//! the pressed state while the pointer is outside, and `PointerEnter` with the
//! primary button held restores it (drag back in). A pointer cancel dispatches
//! `Release`, which ends the pressed state without activating. When an ancestor
//! captures the pointer on press, a press and release without drag still clicks
//! the element, but the child never sees `Release`; `Click` clears the pressed
//! state in that case.
//!
//! Keyboard activation fires exactly once per press: auto-repeat key events are
//! ignored, and Space only activates when the key up arrives while the button
//! still has focus (a focus change in between disarms the press). Accessibility
//! click actions reach the same `Click` handler as pointer clicks.
//!
//! # Example
//!
//! ```rust
//! use rui_core::tree::UiTree;
//! use rui_primitives::pressable::{Pressable, PressableProps};
//!
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(Pressable(
//!     PressableProps::builder().label("Save").build(),
//! ));
//! assert!(tree.node(root).is_some());
//! ```

use rui_core::access::AccessRole;
use rui_core::events::{Event, InputEvent, Key, KeyState, NamedKey};
use rui_core::reactive::{Callback, IntoCallback, IntoProp, Prop, signal};
use rui_core::view::{Children, SourceLocation, View, component};
use rui_style::Class;

use crate::shared::{PartRoot, SpacePress, is_primary_pointer};

/// Props for [`Pressable`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::pressable::PressableProps;
///
/// let props = PressableProps::builder()
///     .label("Delete")
///     .disabled(true)
///     .build();
/// ```
pub struct PressableProps {
    pub(crate) class: Prop<Class>,
    pub(crate) label: Option<Prop<String>>,
    pub(crate) test_id: Option<String>,
    pub(crate) disabled: Prop<bool>,
    pub(crate) on_press: Callback<()>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`PressableProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::pressable::PressableProps;
///
/// let props = PressableProps::builder().build();
/// ```
#[derive(Default)]
pub struct PressablePropsBuilder {
    class: Option<Prop<Class>>,
    label: Option<Prop<String>>,
    test_id: Option<String>,
    disabled: Option<Prop<bool>>,
    on_press: Option<Callback<()>>,
    as_child: bool,
    children: Option<Children>,
}

impl PressableProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::pressable::PressableProps;
    ///
    /// let builder = PressableProps::builder();
    /// let _props = builder.build();
    /// ```
    pub fn builder() -> PressablePropsBuilder {
        PressablePropsBuilder::default()
    }
}

impl PressablePropsBuilder {
    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::pressable::PressableProps;
    /// use rui_style::Class;
    ///
    /// let _props = PressableProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the accessible name of the button.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::pressable::PressableProps;
    ///
    /// let _props = PressableProps::builder().label("Save").build();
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
    /// use rui_primitives::pressable::PressableProps;
    ///
    /// let _props = PressableProps::builder().test_id("save").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Sets whether the button is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::pressable::PressableProps;
    ///
    /// let _props = PressableProps::builder().disabled(true).build();
    /// ```
    pub fn disabled<M>(mut self, disabled: impl IntoProp<bool, M>) -> Self {
        self.disabled = Some(disabled.into_prop());
        self
    }

    /// Sets the callback invoked when the button activates.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::pressable::PressableProps;
    ///
    /// let _props = PressableProps::builder().on_press(|| {}).build();
    /// ```
    pub fn on_press<M>(mut self, on_press: impl IntoCallback<(), M>) -> Self {
        self.on_press = Some(on_press.into_callback());
        self
    }

    /// Adopts the first child element instead of rendering an own `div`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::pressable::PressableProps;
    ///
    /// let _props = PressableProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the button (or adopted with
    /// `as_child`).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::pressable::PressableProps;
    ///
    /// let _props = PressableProps::builder()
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
    /// use rui_primitives::pressable::PressableProps;
    ///
    /// let _props = PressableProps::builder().build();
    /// ```
    pub fn build(self) -> PressableProps {
        PressableProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            label: self.label,
            test_id: self.test_id,
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            on_press: self.on_press.unwrap_or_else(|| Callback::from_fn(|| {})),
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders a pressable button with role `button`.
///
/// Enter activates on key down, Space on key up; pointer activation runs
/// through the tree's click dispatch, which already cancels presses that are
/// released outside the element.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::pressable::{Pressable, PressableProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Pressable(
///     PressableProps::builder().label("OK").build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Pressable(props: PressableProps) -> impl View {
    component(
        "Pressable",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let PressableProps {
                class,
                label,
                test_id,
                disabled,
                on_press,
                as_child,
                children,
            } = props;
            let pressed = signal(false);
            // Space activates on key up; the tracker disarms on blur so a focus
            // change in between cancels the activation.
            let space = SpacePress::new();

            PartRoot::new(as_child)
                .class(class)
                .role(Some(AccessRole::Button))
                .label(label)
                .test_id(test_id)
                .attr("disabled", {
                    let disabled = disabled.clone();
                    move || disabled.get()
                })
                .attr("data-disabled", {
                    let disabled = disabled.clone();
                    move || disabled.get()
                })
                .attr("data-pressed", move || pressed.get())
                .on(Event::Press, {
                    let disabled = disabled.clone();
                    move |cx| {
                        if !is_primary_pointer(cx) {
                            return;
                        }
                        if !disabled.get() {
                            pressed.set(true);
                        }
                    }
                })
                .on(Event::Release, move |_cx| {
                    pressed.set(false);
                })
                .on(Event::PointerLeave, move |_cx| {
                    pressed.set(false);
                })
                .on(Event::PointerEnter, {
                    let disabled = disabled.clone();
                    move |cx| {
                        let held = match cx.input() {
                            InputEvent::Pointer(pointer) => pointer.buttons.left,
                            _ => false,
                        };
                        if held && !disabled.get() {
                            pressed.set(true);
                        }
                    }
                })
                .on(Event::Blur, move |_cx| {
                    pressed.set(false);
                    space.disarm();
                })
                .on(Event::Click, {
                    let disabled = disabled.clone();
                    let on_press = on_press.clone();
                    move |cx| {
                        // An ancestor may hold the pointer capture, in which
                        // case the child never sees Release; the click ends
                        // the press either way.
                        pressed.set(false);
                        if cx.is_default_prevented() {
                            return;
                        }
                        if !disabled.get() {
                            on_press.invoke();
                        }
                    }
                })
                .on(Event::KeyDown, {
                    let disabled = disabled.clone();
                    let on_press = on_press.clone();
                    move |cx| {
                        let InputEvent::Key(key) = cx.input() else {
                            return;
                        };
                        if key.state != KeyState::Pressed
                            || disabled.get()
                            || cx.target() != cx.current_target()
                        {
                            return;
                        }
                        match &key.key {
                            Key::Named(NamedKey::Enter) => {
                                cx.prevent_default();
                                if key.repeat {
                                    return;
                                }
                                pressed.set(true);
                                on_press.invoke();
                            }
                            Key::Named(NamedKey::Space) => {
                                if key.repeat {
                                    cx.prevent_default();
                                    return;
                                }
                                space.key_down(cx, key);
                                pressed.set(true);
                            }
                            _ => {}
                        }
                    }
                })
                .on(Event::KeyUp, move |cx| {
                    let InputEvent::Key(key) = cx.input() else {
                        return;
                    };
                    if key.state != KeyState::Released || cx.target() != cx.current_target() {
                        return;
                    }
                    match &key.key {
                        Key::Named(NamedKey::Enter) => {
                            pressed.set(false);
                        }
                        Key::Named(NamedKey::Space) => {
                            pressed.set(false);
                            if space.key_up(cx, key) && !disabled.get() {
                                on_press.invoke();
                            }
                        }
                        _ => {}
                    }
                })
                .finish(children)
        },
    )
}
