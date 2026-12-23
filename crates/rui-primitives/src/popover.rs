//! Popover primitive: non-modal floating content at an anchor.
//!
//! - Parts: [`Root`](crate::popover::Root) (state),
//!   [`Trigger`](crate::popover::Trigger),
//!   [`Content`](crate::popover::Content) (role `dialog`, non-modal), and
//!   [`Close`](crate::popover::Close)
//! - Keyboard: Escape closes; focus moves into the content on open and
//!   returns to the trigger on close, unless it moved on to an element
//!   outside (a clicked field, a Tab target)
//! - Placement: anchored at the trigger through [`Popper`](crate::popper::Popper),
//!   with side, align, offset, flip, and shift; `data-side` and `data-align`
//!   mirror the resolved placement
//! - Dismissal: Escape, a pointer press beside the content, or focus moving
//!   outside
//! - State: controlled via `open` or uncontrolled via `default_open`;
//!   `data-state` is `open` or `closed`
//!
//! Content mounts through a factory so every open cycle builds fresh views.
//!
//! # Example
//!
//! ```rust
//! use rui_core::reactive::signal;
//! use rui_core::tree::UiTree;
//! use rui_core::view::{Children, div, text};
//! use rui_primitives::popover::{
//!     Close, CloseProps, Content, ContentProps, Root, RootProps, Trigger, TriggerProps,
//! };
//!
//! let open = signal(false);
//! let view = Root(
//!     RootProps::builder()
//!         .open(open)
//!         .children(
//!             Children::new()
//!                 .child(Trigger(
//!                     TriggerProps::builder()
//!                         .label("Details")
//!                         .children(Children::new().child(text("Details")))
//!                         .build(),
//!                 ))
//!                 .child(Content(
//!                     ContentProps::builder()
//!                         .content(|| {
//!                             Children::new().child(Close(
//!                                 CloseProps::builder().label("Close").build(),
//!                             ))
//!                         })
//!                         .build(),
//!                 )),
//!         )
//!         .build(),
//! );
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(view);
//! assert!(tree.node(root).is_some());
//! ```

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use rui_core::access::AccessRole;
use rui_core::geom::Size;
use rui_core::overlay::DismissReason;
use rui_core::reactive::{Callback, IntoCallback, IntoProp, Prop, provide_context, use_context};
use rui_core::view::{AnyView, Children, NodeRef, Presence, SourceLocation, View, component};
use rui_style::Class;

use crate::popper::{Popper, PopperProps};
use crate::shared::{PartRoot, controllable, focus_on_cleanup, part_button};

pub use rui_core::overlay::{Align, Side};

/// State a popover root provides to its parts.
#[derive(Clone)]
struct Context {
    open: Prop<bool>,
    set_open: Rc<dyn Fn(bool)>,
    trigger: NodeRef,
    prefix: String,
}

impl Context {
    /// Reads the context and panics with the part name when the part is used
    /// outside its root.
    fn require(part: &'static str) -> Self {
        use_context::<Self>().unwrap_or_else(|| panic!("{part} must be placed inside Popover.Root"))
    }

    /// Returns the `data-state` value for the current state.
    fn state(&self) -> String {
        if self.open.get() {
            String::from("open")
        } else {
            String::from("closed")
        }
    }

    /// Toggles the open state.
    fn toggle(&self) {
        let next = !self.open.get();
        (self.set_open)(next);
    }

    /// Closes the popover.
    fn close(&self) {
        (self.set_open)(false);
    }
}

/// Allocates a unique id prefix per root for aria linkage.
fn next_id_prefix() -> String {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    format!("popover-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed))
}

/// Props for [`Root`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::popover::RootProps;
///
/// let _props = RootProps::builder().default_open(true).build();
/// ```
pub struct RootProps {
    pub(crate) open: Option<Prop<bool>>,
    pub(crate) default_open: bool,
    pub(crate) on_open_change: Callback<bool>,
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
/// use rui_primitives::popover::RootProps;
///
/// let _builder = RootProps::builder();
/// ```
#[derive(Default)]
pub struct RootPropsBuilder {
    open: Option<Prop<bool>>,
    default_open: bool,
    on_open_change: Option<Callback<bool>>,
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
    /// use rui_primitives::popover::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn builder() -> RootPropsBuilder {
        RootPropsBuilder::default()
    }
}

impl RootPropsBuilder {
    /// Controls the open state from outside; takes precedence over
    /// `default_open`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::popover::RootProps;
    ///
    /// let open = signal(false);
    /// let _props = RootProps::builder().open(open).build();
    /// ```
    pub fn open<M>(mut self, open: impl IntoProp<bool, M>) -> Self {
        self.open = Some(open.into_prop());
        self
    }

    /// Sets the initial state of an uncontrolled popover.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popover::RootProps;
    ///
    /// let _props = RootProps::builder().default_open(true).build();
    /// ```
    pub fn default_open(mut self, default_open: bool) -> Self {
        self.default_open = default_open;
        self
    }

    /// Sets the callback invoked whenever the requested state changes.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popover::RootProps;
    ///
    /// let _props = RootProps::builder().on_open_change(|_open| {}).build();
    /// ```
    pub fn on_open_change<M>(mut self, on_open_change: impl IntoCallback<bool, M>) -> Self {
        self.on_open_change = Some(on_open_change.into_callback());
        self
    }

    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popover::RootProps;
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
    /// use rui_primitives::popover::RootProps;
    ///
    /// let _props = RootProps::builder().test_id("popover").build();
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
    /// use rui_primitives::popover::RootProps;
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
    /// use rui_primitives::popover::RootProps;
    ///
    /// let _props = RootProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Builds the props.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popover::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn build(self) -> RootProps {
        RootProps {
            open: self.open,
            default_open: self.default_open,
            on_open_change: self.on_open_change.unwrap_or_else(|| Callback::new(|_| {})),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the popover root and provides the context its parts read.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::popover::{Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(RootProps::builder().default_open(true).build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Root(props: RootProps) -> impl View {
    component(
        "Popover.Root",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let RootProps {
                open,
                default_open,
                on_open_change,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let control = controllable(open, default_open, on_open_change);
            let context = Context {
                open: control.read.clone(),
                set_open: Rc::clone(&control.write),
                trigger: NodeRef::new(),
                prefix: next_id_prefix(),
            };
            let state = {
                let open = context.open.clone();
                move || {
                    if open.get() {
                        String::from("open")
                    } else {
                        String::from("closed")
                    }
                }
            };
            provide_context(context);
            PartRoot::new(as_child)
                .class(class)
                .test_id(test_id)
                .attr("data-state", state)
                .finish(children)
        },
    )
}

/// Props for [`Trigger`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::popover::TriggerProps;
///
/// let _props = TriggerProps::builder().label("Details").build();
/// ```
pub struct TriggerProps {
    pub(crate) class: Prop<Class>,
    pub(crate) label: Option<Prop<String>>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`TriggerProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::popover::TriggerProps;
///
/// let _builder = TriggerProps::builder();
/// ```
#[derive(Default)]
pub struct TriggerPropsBuilder {
    class: Option<Prop<Class>>,
    label: Option<Prop<String>>,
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
    /// use rui_primitives::popover::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().build();
    /// ```
    pub fn builder() -> TriggerPropsBuilder {
        TriggerPropsBuilder::default()
    }
}

impl TriggerPropsBuilder {
    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popover::TriggerProps;
    /// use rui_style::Class;
    ///
    /// let _props = TriggerProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the accessible name of the trigger.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popover::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().label("Details").build();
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
    /// use rui_primitives::popover::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().test_id("details").build();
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
    /// use rui_primitives::popover::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the trigger.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::popover::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Builds the props.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popover::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().build();
    /// ```
    pub fn build(self) -> TriggerProps {
        TriggerProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            label: self.label,
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the trigger with `aria-haspopup="dialog"`, `aria-expanded`, and
/// `aria-controls`.
///
/// Click, Enter, and Space toggle the popover.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::popover::{Root, RootProps, Trigger, TriggerProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .children(Children::new().child(Trigger(
///             TriggerProps::builder().label("Details").build(),
///         )))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Trigger(props: TriggerProps) -> impl View {
    let TriggerProps {
        class,
        label,
        test_id,
        as_child,
        children,
    } = props;
    component(
        "Popover.Trigger",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = Context::require("Popover.Trigger");
            let state = {
                let open = context.open.clone();
                move || {
                    if open.get() {
                        String::from("open")
                    } else {
                        String::from("closed")
                    }
                }
            };
            let expanded = {
                let open = context.open.clone();
                move || if open.get() { "true" } else { "false" }
            };
            let controls = format!("{}-content", context.prefix);
            let node_ref = context.trigger.clone();
            let toggle: Rc<dyn Fn()> = {
                let context = context.clone();
                Rc::new(move || context.toggle())
            };
            part_button(
                PartRoot::new(as_child)
                    .class(class)
                    .role(Some(AccessRole::Button))
                    .label(label)
                    .test_id(test_id)
                    .attr("aria-haspopup", "dialog")
                    .attr("aria-expanded", expanded)
                    .attr("aria-controls", controls)
                    .attr("data-state", state)
                    .node_ref(node_ref),
                children,
                toggle,
            )
        },
    )
}

/// Props for [`Content`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::popover::{ContentProps, Side};
///
/// let _props = ContentProps::builder().side(Side::Top).offset(8.0).build();
/// ```
pub struct ContentProps {
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) content: Rc<dyn Fn() -> AnyView>,
    pub(crate) side: Side,
    pub(crate) align: Align,
    pub(crate) offset: f32,
    pub(crate) flip: bool,
    pub(crate) shift: bool,
    pub(crate) arrow: Option<Size>,
}

/// Builder for [`ContentProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::popover::ContentProps;
///
/// let _builder = ContentProps::builder();
/// ```
#[derive(Default)]
pub struct ContentPropsBuilder {
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    content: Option<Rc<dyn Fn() -> AnyView>>,
    side: Option<Side>,
    align: Option<Align>,
    offset: Option<f32>,
    flip: Option<bool>,
    shift: Option<bool>,
    arrow: Option<Size>,
}

impl ContentProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popover::ContentProps;
    ///
    /// let _props = ContentProps::builder().build();
    /// ```
    pub fn builder() -> ContentPropsBuilder {
        ContentPropsBuilder::default()
    }
}

impl ContentPropsBuilder {
    /// Sets the class binding of the content element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popover::ContentProps;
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
    /// use rui_primitives::popover::ContentProps;
    ///
    /// let _props = ContentProps::builder().test_id("content").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Sets the content factory. It runs on every open, because the content
    /// unmounts with its layer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::{Children, div};
    /// use rui_primitives::popover::ContentProps;
    ///
    /// let _props = ContentProps::builder()
    ///     .content(|| Children::new().child(div()))
    ///     .build();
    /// ```
    pub fn content<V: View>(mut self, content: impl Fn() -> V + 'static) -> Self {
        self.content = Some(Rc::new(move || AnyView::new(content())));
        self
    }

    /// Sets the preferred side of the anchor (default bottom).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popover::{ContentProps, Side};
    ///
    /// let _props = ContentProps::builder().side(Side::Top).build();
    /// ```
    pub fn side(mut self, side: Side) -> Self {
        self.side = Some(side);
        self
    }

    /// Sets the alignment along the anchor edge (default start).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popover::{Align, ContentProps};
    ///
    /// let _props = ContentProps::builder().align(Align::Center).build();
    /// ```
    pub fn align(mut self, align: Align) -> Self {
        self.align = Some(align);
        self
    }

    /// Sets the gap between anchor and content in logical pixels.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popover::ContentProps;
    ///
    /// let _props = ContentProps::builder().offset(8.0).build();
    /// ```
    pub fn offset(mut self, offset: f32) -> Self {
        self.offset = Some(offset);
        self
    }

    /// Sets whether the content flips to the opposite side when it does not
    /// fit (default true).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popover::ContentProps;
    ///
    /// let _props = ContentProps::builder().flip(false).build();
    /// ```
    pub fn flip(mut self, flip: bool) -> Self {
        self.flip = Some(flip);
        self
    }

    /// Sets whether the content shifts along the cross axis to stay inside the
    /// viewport (default true).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popover::ContentProps;
    ///
    /// let _props = ContentProps::builder().shift(false).build();
    /// ```
    pub fn shift(mut self, shift: bool) -> Self {
        self.shift = Some(shift);
        self
    }

    /// Enables a positioned arrow of the given size.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::geom::Size;
    /// use rui_primitives::popover::ContentProps;
    ///
    /// let _props = ContentProps::builder().arrow(Size::new(10.0, 6.0)).build();
    /// ```
    pub fn arrow(mut self, arrow: Size) -> Self {
        self.arrow = Some(arrow);
        self
    }

    /// Builds the props.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popover::ContentProps;
    ///
    /// let _props = ContentProps::builder().build();
    /// ```
    pub fn build(self) -> ContentProps {
        ContentProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            content: self.content.unwrap_or_else(|| Rc::new(|| AnyView::new(()))),
            side: self.side.unwrap_or_default(),
            align: self.align.unwrap_or_default(),
            offset: self.offset.unwrap_or(0.0),
            flip: self.flip.unwrap_or(true),
            shift: self.shift.unwrap_or(true),
            arrow: self.arrow,
        }
    }
}

/// Renders the non-modal content with role `dialog`, anchored at the trigger.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::{Children, div};
/// use rui_primitives::popover::{Content, ContentProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .default_open(true)
///         .children(Children::new().child(Content(
///             ContentProps::builder().content(|| div()).build(),
///         )))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Content(props: ContentProps) -> impl View {
    let ContentProps {
        class,
        test_id,
        content,
        side,
        align,
        offset,
        flip,
        shift,
        arrow,
    } = props;
    component(
        "Popover.Content",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = Context::require("Popover.Content");
            let open = context.open.clone();
            let set_open = Rc::clone(&context.set_open);
            let trigger = context.trigger.clone();
            let content_id = format!("{}-content", context.prefix);
            let content = Rc::clone(&content);
            Presence::new(open.clone(), move || {
                let body = content();
                let state = {
                    let open = open.clone();
                    move || {
                        if open.get() {
                            String::from("open")
                        } else {
                            String::from("closed")
                        }
                    }
                };
                // Focus returns to the trigger only when it did not move on:
                // an outside pointer press or focus leaving the content already
                // put it where the user wants it.
                let skip_restore = Rc::new(Cell::new(false));
                let dismiss = {
                    let set_open = Rc::clone(&set_open);
                    let skip_restore = Rc::clone(&skip_restore);
                    move |reason: DismissReason| {
                        skip_restore.set(matches!(
                            reason,
                            DismissReason::OutsidePointer | DismissReason::FocusOutside
                        ));
                        set_open(false);
                    }
                };
                let mut props = PopperProps::builder()
                    .anchor(trigger.clone())
                    .side(side)
                    .align(align)
                    .offset(offset)
                    .flip(flip)
                    .shift(shift)
                    .modal(false)
                    .trap_focus(false)
                    .restore_focus(false)
                    .auto_focus(true)
                    .dismiss_on_escape(true)
                    .dismiss_on_outside_pointer(true)
                    .dismiss_on_focus_outside(true)
                    .outside_ignore(trigger.clone())
                    .role(AccessRole::Dialog)
                    .class(class.clone())
                    .attr("id", content_id.clone())
                    .attr("data-state", state)
                    .on_dismiss(dismiss);
                if let Some(size) = arrow {
                    props = props.arrow(size);
                }
                if let Some(test_id) = test_id.clone() {
                    props = props.test_id(test_id);
                }
                Popper(
                    props
                        .children(
                            Children::new()
                                .child(body)
                                .child(focus_on_cleanup(trigger.clone(), skip_restore)),
                        )
                        .build(),
                )
            })
        },
    )
}

/// Props for [`Close`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::popover::CloseProps;
///
/// let _props = CloseProps::builder().label("Close").build();
/// ```
pub struct CloseProps {
    pub(crate) class: Prop<Class>,
    pub(crate) label: Option<Prop<String>>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`CloseProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::popover::CloseProps;
///
/// let _builder = CloseProps::builder();
/// ```
#[derive(Default)]
pub struct ClosePropsBuilder {
    class: Option<Prop<Class>>,
    label: Option<Prop<String>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl CloseProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popover::CloseProps;
    ///
    /// let _props = CloseProps::builder().build();
    /// ```
    pub fn builder() -> ClosePropsBuilder {
        ClosePropsBuilder::default()
    }
}

impl ClosePropsBuilder {
    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popover::CloseProps;
    /// use rui_style::Class;
    ///
    /// let _props = CloseProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the accessible name of the close button.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popover::CloseProps;
    ///
    /// let _props = CloseProps::builder().label("Close").build();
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
    /// use rui_primitives::popover::CloseProps;
    ///
    /// let _props = CloseProps::builder().test_id("close").build();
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
    /// use rui_primitives::popover::CloseProps;
    ///
    /// let _props = CloseProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the close button.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::popover::CloseProps;
    ///
    /// let _props = CloseProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Builds the props.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popover::CloseProps;
    ///
    /// let _props = CloseProps::builder().build();
    /// ```
    pub fn build(self) -> CloseProps {
        CloseProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            label: self.label,
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders a button that closes the popover.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::popover::{Close, CloseProps, Content, ContentProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .default_open(true)
///         .children(Children::new().child(Content(
///             ContentProps::builder()
///                 .content(|| Close(CloseProps::builder().label("Close").build()))
///                 .build(),
///         )))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Close(props: CloseProps) -> impl View {
    let CloseProps {
        class,
        label,
        test_id,
        as_child,
        children,
    } = props;
    component(
        "Popover.Close",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = Context::require("Popover.Close");
            let close: Rc<dyn Fn()> = {
                let context = context.clone();
                Rc::new(move || context.close())
            };
            part_button(
                PartRoot::new(as_child)
                    .class(class)
                    .role(Some(AccessRole::Button))
                    .label(label)
                    .test_id(test_id)
                    .attr("data-state", context.state()),
                children,
                close,
            )
        },
    )
}
