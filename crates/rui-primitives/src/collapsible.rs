//! Collapsible primitive: a section that a button shows and hides.
//!
//! - Parts: [`Root`](crate::collapsible::Root) (state),
//!   [`Trigger`](crate::collapsible::Trigger) (role `button`), and
//!   [`Content`](crate::collapsible::Content)
//! - Keyboard: Enter toggles on key down, Space on key up
//! - State: controlled via `open` or uncontrolled via `default_open`; every
//!   part exposes `data-state` (`open`/`closed`), the trigger `aria-expanded`
//!   and `aria-controls`
//!
//! Closed content is `display: none` or unmounted, so it takes no focus and is
//! absent from the accessibility tree. It appears and disappears at once: the
//! engine animates no sizes.
//!
//! # Example
//!
//! ```rust
//! use rui_core::tree::UiTree;
//! use rui_core::view::{Children, text};
//! use rui_primitives::collapsible::{
//!     Content, ContentProps, Root, RootProps, Trigger, TriggerProps,
//! };
//!
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(Root(
//!     RootProps::builder()
//!         .children(
//!             Children::new()
//!                 .child(Trigger(TriggerProps::builder().label("Details").build()))
//!                 .child(Content(
//!                     ContentProps::builder()
//!                         .children(Children::new().child(text("More")))
//!                         .build(),
//!                 )),
//!         )
//!         .build(),
//! ));
//! assert!(tree.node(root).is_some());
//! ```

use std::rc::Rc;

use rui_core::access::AccessRole;
use rui_core::reactive::{Callback, IntoCallback, IntoProp, Prop, provide_context, use_context};
use rui_core::view::{AnyView, Children, Show, SourceLocation, View, component};
use rui_style::Class;

use crate::shared::{Control, PartRoot, controllable, hidden_class, next_id_prefix, part_button};

/// Context that [`Root`] provides to its parts.
#[derive(Clone)]
struct CollapsibleContext {
    open: Control<bool>,
    disabled: Prop<bool>,
    content_id: String,
}

impl CollapsibleContext {
    fn state(&self) -> &'static str {
        if self.open.read.get() {
            "open"
        } else {
            "closed"
        }
    }
}

/// Props for [`Root`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::collapsible::RootProps;
///
/// let _props = RootProps::builder().build();
/// ```
pub struct RootProps {
    pub(crate) open: Option<Prop<bool>>,
    pub(crate) default_open: bool,
    pub(crate) on_open_change: Callback<bool>,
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
/// use rui_primitives::collapsible::RootProps;
///
/// let _props = RootProps::builder().build();
/// ```
#[derive(Default)]
pub struct RootPropsBuilder {
    open: Option<Prop<bool>>,
    default_open: bool,
    on_open_change: Option<Callback<bool>>,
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
    /// use rui_primitives::collapsible::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn builder() -> RootPropsBuilder {
        RootPropsBuilder::default()
    }
}

impl RootPropsBuilder {
    /// Sets the controlled open state; the trigger calls `on_open_change` and
    /// the owner updates this binding.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::collapsible::RootProps;
    ///
    /// let open = signal(false);
    /// let _props = RootProps::builder().open(open).build();
    /// ```
    pub fn open<M>(mut self, open: impl IntoProp<bool, M>) -> Self {
        self.open = Some(open.into_prop());
        self
    }

    /// Sets the initial state for uncontrolled use (default closed).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::collapsible::RootProps;
    ///
    /// let _props = RootProps::builder().default_open(true).build();
    /// ```
    pub fn default_open(mut self, default_open: bool) -> Self {
        self.default_open = default_open;
        self
    }

    /// Sets the callback invoked with the next state when the trigger toggles.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::collapsible::RootProps;
    ///
    /// let _props = RootProps::builder().on_open_change(|open: bool| {}).build();
    /// ```
    pub fn on_open_change<M>(mut self, on_open_change: impl IntoCallback<bool, M>) -> Self {
        self.on_open_change = Some(on_open_change.into_callback());
        self
    }

    /// Sets whether the trigger is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::collapsible::RootProps;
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
    /// use rui_primitives::collapsible::RootProps;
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
    /// use rui_primitives::collapsible::RootProps;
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
    /// use rui_primitives::collapsible::RootProps;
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
    /// use rui_primitives::collapsible::RootProps;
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
    /// use rui_primitives::collapsible::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn build(self) -> RootProps {
        RootProps {
            open: self.open,
            default_open: self.default_open,
            on_open_change: self.on_open_change.unwrap_or_else(|| Callback::new(|_| {})),
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the container and provides the open state to its parts.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::collapsible::{Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(RootProps::builder().default_open(true).build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Root(props: RootProps) -> impl View {
    component(
        "Collapsible.Root",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = CollapsibleContext {
                open: controllable(props.open, props.default_open, props.on_open_change),
                disabled: props.disabled.clone(),
                content_id: next_id_prefix("collapsible"),
            };
            provide_context(context.clone());
            let disabled = props.disabled;

            PartRoot::new(props.as_child)
                .class(props.class)
                .test_id(props.test_id)
                .attr("data-state", move || context.state())
                .attr("data-disabled", move || disabled.get())
                .finish(props.children)
        },
    )
}

/// Props for [`Trigger`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::collapsible::TriggerProps;
///
/// let _props = TriggerProps::builder().build();
/// ```
pub struct TriggerProps {
    pub(crate) label: Option<Prop<String>>,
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
/// use rui_primitives::collapsible::TriggerProps;
///
/// let _props = TriggerProps::builder().build();
/// ```
#[derive(Default)]
pub struct TriggerPropsBuilder {
    label: Option<Prop<String>>,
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
    /// use rui_primitives::collapsible::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().build();
    /// ```
    pub fn builder() -> TriggerPropsBuilder {
        TriggerPropsBuilder::default()
    }
}

impl TriggerPropsBuilder {
    /// Sets the accessible name; without one the text content names the trigger.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::collapsible::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().label("Name").build();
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
    /// use rui_primitives::collapsible::TriggerProps;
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
    /// use rui_primitives::collapsible::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().test_id("part").build();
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
    /// use rui_primitives::collapsible::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().as_child(true).build();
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
    /// use rui_primitives::collapsible::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().children(Children::new()).build();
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
    /// use rui_primitives::collapsible::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().build();
    /// ```
    pub fn build(self) -> TriggerProps {
        TriggerProps {
            label: self.label,
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the button that toggles the content.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::collapsible::{Root, RootProps, Trigger, TriggerProps};
///
/// let trigger = Trigger(TriggerProps::builder().label("Details").build());
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .children(Children::new().child(trigger))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Trigger(props: TriggerProps) -> impl View {
    component(
        "Collapsible.Trigger",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = use_context::<CollapsibleContext>()
                .expect("Collapsible.Trigger must be placed inside Collapsible.Root");
            let root = PartRoot::new(props.as_child)
                .class(props.class)
                .role(Some(AccessRole::Button))
                .label(props.label)
                .test_id(props.test_id)
                .attr("aria-controls", context.content_id.clone())
                .attr("aria-expanded", {
                    let open = context.open.read.clone();
                    move || if open.get() { "true" } else { "false" }
                })
                .attr("data-state", {
                    let context = context.clone();
                    move || context.state()
                })
                .attr("disabled", {
                    let disabled = context.disabled.clone();
                    move || disabled.get()
                })
                .attr("data-disabled", {
                    let disabled = context.disabled.clone();
                    move || disabled.get()
                });
            part_button(
                root,
                props.children,
                Rc::new(move || {
                    if !context.disabled.get() {
                        (context.open.write)(!context.open.read.get());
                    }
                }),
            )
        },
    )
}

/// Props for [`Content`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::collapsible::ContentProps;
///
/// let _props = ContentProps::builder().build();
/// ```
pub struct ContentProps {
    pub(crate) force_mount: bool,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Option<Children>,
    pub(crate) content: Option<Rc<dyn Fn() -> AnyView>>,
}

/// Builder for [`ContentProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::collapsible::ContentProps;
///
/// let _props = ContentProps::builder().build();
/// ```
#[derive(Default)]
pub struct ContentPropsBuilder {
    force_mount: bool,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
    content: Option<Rc<dyn Fn() -> AnyView>>,
}

impl ContentProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::collapsible::ContentProps;
    ///
    /// let _props = ContentProps::builder().build();
    /// ```
    pub fn builder() -> ContentPropsBuilder {
        ContentPropsBuilder::default()
    }
}

impl ContentPropsBuilder {
    /// Keeps factory content ([`ContentPropsBuilder::content`]) mounted and
    /// hidden while closed instead of unmounting it.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::collapsible::ContentProps;
    ///
    /// let _props = ContentProps::builder().force_mount(true).build();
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
    /// use rui_primitives::collapsible::ContentProps;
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
    /// use rui_primitives::collapsible::ContentProps;
    ///
    /// let _props = ContentProps::builder().test_id("part").build();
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
    /// use rui_primitives::collapsible::ContentProps;
    ///
    /// let _props = ContentProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets static content. It mounts once and is hidden while closed, so its
    /// state survives. Takes precedence over [`ContentPropsBuilder::content`].
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::collapsible::ContentProps;
    ///
    /// let _props = ContentProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Sets the content as a factory that runs on every opening. The content
    /// unmounts on closing unless [`ContentPropsBuilder::force_mount`] is set.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::collapsible::ContentProps;
    ///
    /// let _props = ContentProps::builder().content(|| div()).build();
    /// ```
    pub fn content<V: View>(mut self, content: impl Fn() -> V + 'static) -> Self {
        self.content = Some(Rc::new(move || AnyView::new(content())));
        self
    }

    /// Builds the props with defaults for every unset field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::collapsible::ContentProps;
    ///
    /// let _props = ContentProps::builder().build();
    /// ```
    pub fn build(self) -> ContentProps {
        ContentProps {
            force_mount: self.force_mount,
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children,
            content: self.content,
        }
    }
}

/// Renders the section that the trigger shows and hides.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::{Children, text};
/// use rui_primitives::collapsible::{Content, ContentProps, Root, RootProps};
///
/// let content = Content(ContentProps::builder().content(|| text("More")).build());
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .children(Children::new().child(content))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Content(props: ContentProps) -> impl View {
    component(
        "Collapsible.Content",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let ContentProps {
                force_mount,
                class,
                test_id,
                as_child,
                children,
                content,
            } = props;
            let context = use_context::<CollapsibleContext>()
                .expect("Collapsible.Content must be placed inside Collapsible.Root");
            let open = context.open.read.clone();
            let build = {
                let open = open.clone();
                move |body: AnyView| -> AnyView {
                    let context = context.clone();
                    let open = open.clone();
                    PartRoot::new(as_child)
                        .class(class.clone())
                        .test_id(test_id.clone())
                        .attr("id", context.content_id.clone())
                        .attr("data-state", move || context.state())
                        .class_if(move || !open.get(), hidden_class())
                        .finish(Children::new().child(body))
                }
            };
            match (children, content) {
                (Some(children), _) => build(AnyView::new(children)),
                (None, Some(factory)) if force_mount => build(factory()),
                (None, Some(factory)) => {
                    AnyView::new(Show::new(open, move || build(factory()), || ()))
                }
                (None, None) => build(AnyView::new(())),
            }
        },
    )
}
