//! Dialog primitive.
//!
//! - Parts: [`Root`](crate::dialog::Root) (state),
//!   [`Trigger`](crate::dialog::Trigger),
//!   [`Overlay`](crate::dialog::Overlay) (backdrop),
//!   [`Content`](crate::dialog::Content) (role `dialog`),
//!   [`Title`](crate::dialog::Title),
//!   [`Description`](crate::dialog::Description), and
//!   [`Close`](crate::dialog::Close)
//! - Keyboard: Escape closes, focus stays inside while open and returns to the
//!   trigger on close
//! - Modal with scroll lock behind the dialog; a pointer press outside the
//!   content closes it
//! - State: controlled via `open` or uncontrolled via `default_open`;
//!   `data-state` is `open` or `closed`
//!
//! `Content` mounts its body through a factory so every open cycle builds
//! fresh views (static children cannot be mounted twice). The body mounts
//! inside the overlay layer, not next to the trigger.
//!
//! # Example
//!
//! ```rust
//! use rui_core::reactive::signal;
//! use rui_core::tree::UiTree;
//! use rui_core::view::Children;
//! use rui_primitives::dialog::{
//!     Close, CloseProps, Content, ContentProps, Description, DescriptionProps, Overlay,
//!     OverlayProps, Root, RootProps, Title, TitleProps, Trigger, TriggerProps,
//! };
//!
//! let open = signal(false);
//! let view = Root(
//!     RootProps::builder()
//!         .open(open)
//!         .children(
//!             Children::new()
//!                 .child(Trigger(TriggerProps::builder().label("Open").build()))
//!                 .child(Overlay(OverlayProps::builder().build()))
//!                 .child(Content(
//!                     ContentProps::builder()
//!                         .content(|| {
//!                             Children::new()
//!                                 .child(Title(TitleProps::builder().build()))
//!                                 .child(Description(DescriptionProps::builder().build()))
//!                                 .child(Close(CloseProps::builder().label("Close").build()))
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

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use rui_core::access::AccessRole;
use rui_core::overlay::{OverlayPriority, Portal};
use rui_core::reactive::{
    Callback, IntoCallback, IntoProp, Prop, on_cleanup, provide_context, use_context,
};
use rui_core::view::{AnyView, Children, NodeRef, Presence, SourceLocation, View, component};
use rui_style::Class;

use crate::shared::{PartRoot, controllable, part_button};

/// Which modal primitive a shared part belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// `dialog`: modal, closes on a pointer press outside the content.
    Dialog,
    /// `alertdialog`: modal, requires an explicit action.
    AlertDialog,
}

impl Kind {
    /// Returns the accessibility role of the content.
    pub(crate) const fn role(self) -> AccessRole {
        match self {
            Self::Dialog => AccessRole::Dialog,
            Self::AlertDialog => AccessRole::AlertDialog,
        }
    }

    /// Returns the `aria-haspopup` value of the trigger.
    pub(crate) const fn haspopup(self) -> &'static str {
        match self {
            Self::Dialog => "dialog",
            Self::AlertDialog => "alertdialog",
        }
    }

    /// Returns whether a pointer press outside the content closes the dialog.
    pub(crate) const fn closes_on_outside_pointer(self) -> bool {
        matches!(self, Self::Dialog)
    }

    /// Returns the component name of the root.
    pub(crate) const fn root_name(self) -> &'static str {
        match self {
            Self::Dialog => "Dialog.Root",
            Self::AlertDialog => "AlertDialog.Root",
        }
    }
}

/// State a modal root provides to its parts.
#[derive(Clone)]
pub(crate) struct Context {
    pub(crate) open: Prop<bool>,
    pub(crate) set_open: Rc<dyn Fn(bool)>,
    pub(crate) kind: Kind,
    pub(crate) prefix: String,
    pub(crate) trigger: NodeRef,
    pub(crate) cancel: NodeRef,
    pub(crate) title_id: Rc<RefCell<Option<String>>>,
    pub(crate) description_id: Rc<RefCell<Option<String>>>,
}

impl Context {
    /// Reads the context and panics with the part name when the part is used
    /// outside its root.
    pub(crate) fn require(kind_hint: &'static str) -> Self {
        use_context::<Self>()
            .unwrap_or_else(|| panic!("{kind_hint} must be placed inside its Root"))
    }

    /// Returns the `data-state` value for the current state.
    pub(crate) fn state(&self) -> String {
        state_value(&self.open)
    }

    /// Toggles the open state.
    pub(crate) fn toggle(&self) {
        let next = !self.open.get();
        (self.set_open)(next);
    }

    /// Closes the dialog.
    pub(crate) fn close(&self) {
        (self.set_open)(false);
    }
}

/// Returns the `data-state` value of an open property.
pub(crate) fn state_value(open: &Prop<bool>) -> String {
    if open.get() {
        String::from("open")
    } else {
        String::from("closed")
    }
}

/// Allocates a unique id prefix per root for aria linkage.
fn next_id_prefix(kind: Kind) -> String {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    let name = match kind {
        Kind::Dialog => "dialog",
        Kind::AlertDialog => "alert-dialog",
    };
    format!("{name}-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed))
}

/// A focus return marker: requests focus for `target` when its owner is
/// disposed, which happens when the layer leaves the tree.
fn return_focus(target: NodeRef) -> impl View {
    component(
        "Dialog.ReturnFocus",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            on_cleanup(move || target.focus());
        },
    )
}

/// Requests focus for `target` once, after the content body mounted.
fn initial_focus(target: NodeRef) -> impl View {
    component(
        "AlertDialog.InitialFocus",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            target.focus();
        },
    )
}

/// Shared spec of the modal root.
pub(crate) struct RootSpec {
    pub(crate) open: Option<Prop<bool>>,
    pub(crate) default_open: bool,
    pub(crate) on_open_change: Callback<bool>,
    pub(crate) kind: Kind,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Shared spec of an element part.
pub(crate) struct PartSpec {
    pub(crate) class: Prop<Class>,
    pub(crate) label: Option<Prop<String>>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Shared spec of a layer part without children.
pub(crate) struct LayerSpec {
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
}

/// Shared spec of the content part.
pub(crate) struct ContentSpec {
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) content: Rc<dyn Fn() -> AnyView>,
}

/// Mounts a modal root and provides the context its parts read.
pub(crate) fn root(spec: RootSpec) -> impl View {
    let RootSpec {
        open,
        default_open,
        on_open_change,
        kind,
        class,
        test_id,
        as_child,
        children,
    } = spec;
    component(
        kind.root_name(),
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let control = controllable(open, default_open, on_open_change);
            let context = Context {
                open: control.read.clone(),
                set_open: Rc::clone(&control.write),
                kind,
                prefix: next_id_prefix(kind),
                trigger: NodeRef::new(),
                cancel: NodeRef::new(),
                title_id: Rc::new(RefCell::new(None)),
                description_id: Rc::new(RefCell::new(None)),
            };
            let state = {
                let open = context.open.clone();
                move || state_value(&open)
            };
            provide_context(context.clone());
            PartRoot::new(as_child)
                .class(class)
                .test_id(test_id)
                .attr("data-state", state)
                .finish(children)
        },
    )
}

/// Renders the trigger button, which toggles the dialog and receives focus
/// back when the dialog closes.
pub(crate) fn trigger(name: &'static str, spec: PartSpec) -> impl View {
    let PartSpec {
        class,
        label,
        test_id,
        as_child,
        children,
    } = spec;
    component(
        name,
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = Context::require("Dialog.Trigger");
            let state = {
                let open = context.open.clone();
                move || state_value(&open)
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
                    .attr("aria-haspopup", context.kind.haspopup())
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

/// Renders the backdrop layer of a modal dialog.
pub(crate) fn overlay(name: &'static str, spec: LayerSpec) -> impl View {
    let LayerSpec { class, test_id } = spec;
    component(
        name,
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = Context::require("Dialog.Overlay");
            let open = context.open.clone();
            let state = {
                let open = open.clone();
                move || state_value(&open)
            };
            Presence::new(open, move || {
                let mut portal = Portal::new()
                    .priority(OverlayPriority::Normal)
                    .dismiss_on_escape(false)
                    .dismiss_on_outside_pointer(false)
                    .dismiss_on_focus_outside(false)
                    .class(class.clone())
                    .attr("data-state", state.clone());
                if let Some(test_id) = test_id.clone() {
                    portal = portal.test_id(test_id);
                }
                portal
            })
        },
    )
}

/// Renders the modal content layer with role `dialog` or `alertdialog`.
pub(crate) fn content(name: &'static str, spec: ContentSpec) -> impl View {
    let ContentSpec {
        class,
        test_id,
        content,
    } = spec;
    component(
        name,
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = Context::require("Dialog.Content");
            let open = context.open.clone();
            let set_open = Rc::clone(&context.set_open);
            let trigger = context.trigger.clone();
            let cancel = context.cancel.clone();
            let kind = context.kind;
            let prefix = context.prefix.clone();
            let title_id = Rc::clone(&context.title_id);
            let description_id = Rc::clone(&context.description_id);
            let content = Rc::clone(&content);
            Presence::new(open.clone(), move || {
                let body = content();
                let state = {
                    let open = open.clone();
                    move || state_value(&open)
                };
                let labelled_by = {
                    let title_id = Rc::clone(&title_id);
                    move || title_id.borrow().clone()
                };
                let described_by = {
                    let description_id = Rc::clone(&description_id);
                    move || description_id.borrow().clone()
                };
                let dismiss = {
                    let set_open = Rc::clone(&set_open);
                    move |_reason| set_open(false)
                };
                let mut portal = Portal::new()
                    .priority(OverlayPriority::Normal)
                    .modal(true)
                    .role(kind.role())
                    .class(class.clone())
                    .attr("id", format!("{prefix}-content"))
                    .attr("data-state", state)
                    .attr("aria-modal", "true")
                    .attr("aria-labelledby", labelled_by)
                    .attr("aria-describedby", described_by)
                    .dismiss_on_escape(true)
                    .dismiss_on_outside_pointer(kind.closes_on_outside_pointer())
                    .dismiss_on_focus_outside(false)
                    .trap_focus(true)
                    .restore_focus(false)
                    .auto_focus(true)
                    .on_dismiss(dismiss);
                if let Some(test_id) = test_id.clone() {
                    portal = portal.test_id(test_id);
                }
                let mut children = Children::new()
                    .child(body)
                    .child(return_focus(trigger.clone()));
                if kind == Kind::AlertDialog {
                    children = children.child(initial_focus(cancel.clone()));
                }
                portal.children(children)
            })
        },
    )
}

/// Renders a dialog title and registers it for the content's
/// `aria-labelledby`.
pub(crate) fn title(name: &'static str, spec: PartSpec) -> impl View {
    let PartSpec {
        class,
        label,
        test_id,
        as_child,
        children,
    } = spec;
    component(
        name,
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = Context::require("Dialog.Title");
            let id = format!("{}-title", context.prefix);
            *context.title_id.borrow_mut() = Some(id.clone());
            PartRoot::new(as_child)
                .class(class)
                .role(Some(AccessRole::Heading))
                .label(label)
                .test_id(test_id)
                .attr("id", id)
                .finish(children)
        },
    )
}

/// Renders a dialog description and registers it for the content's
/// `aria-describedby`.
pub(crate) fn description(name: &'static str, spec: PartSpec) -> impl View {
    let PartSpec {
        class,
        label,
        test_id,
        as_child,
        children,
    } = spec;
    component(
        name,
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = Context::require("Dialog.Description");
            let id = format!("{}-description", context.prefix);
            *context.description_id.borrow_mut() = Some(id.clone());
            PartRoot::new(as_child)
                .class(class)
                .label(label)
                .test_id(test_id)
                .attr("id", id)
                .finish(children)
        },
    )
}

/// Renders a button that closes the dialog on click, Enter, or Space.
pub(crate) fn close(name: &'static str, spec: PartSpec) -> impl View {
    let PartSpec {
        class,
        label,
        test_id,
        as_child,
        children,
    } = spec;
    component(
        name,
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = Context::require("Dialog.Close");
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

/// Renders an alert dialog button that closes the dialog.
pub(crate) fn alert_button(
    spec: PartSpec,
    name: &'static str,
    on_action: Callback<()>,
    bind_cancel: bool,
) -> impl View {
    let PartSpec {
        class,
        label,
        test_id,
        as_child,
        children,
    } = spec;
    component(
        name,
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = Context::require("AlertDialog button");
            let on_action = on_action.clone();
            let activate: Rc<dyn Fn()> = {
                let context = context.clone();
                Rc::new(move || {
                    on_action.invoke();
                    context.close();
                })
            };
            let mut root = PartRoot::new(as_child)
                .class(class)
                .role(Some(AccessRole::Button))
                .label(label)
                .test_id(test_id)
                .attr("data-state", context.state());
            if bind_cancel {
                root = root.node_ref(context.cancel.clone());
            }
            part_button(root, children, activate)
        },
    )
}

/// Props for [`Root`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::dialog::RootProps;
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
/// use rui_primitives::dialog::RootProps;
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
    /// use rui_primitives::dialog::RootProps;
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
    /// use rui_primitives::dialog::RootProps;
    ///
    /// let open = signal(false);
    /// let _props = RootProps::builder().open(open).build();
    /// ```
    pub fn open<M>(mut self, open: impl IntoProp<bool, M>) -> Self {
        self.open = Some(open.into_prop());
        self
    }

    /// Sets the initial state of an uncontrolled dialog.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::dialog::RootProps;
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
    /// use rui_primitives::dialog::RootProps;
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
    /// use rui_primitives::dialog::RootProps;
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
    /// use rui_primitives::dialog::RootProps;
    ///
    /// let _props = RootProps::builder().test_id("dialog").build();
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
    /// use rui_primitives::dialog::RootProps;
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
    /// use rui_primitives::dialog::RootProps;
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
    /// use rui_primitives::dialog::RootProps;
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

/// Renders the dialog root and provides the context its parts read.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::dialog::{Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(RootProps::builder().default_open(true).build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Root(props: RootProps) -> impl View {
    root(RootSpec {
        open: props.open,
        default_open: props.default_open,
        on_open_change: props.on_open_change,
        kind: Kind::Dialog,
        class: props.class,
        test_id: props.test_id,
        as_child: props.as_child,
        children: props.children,
    })
}

/// Props for [`Trigger`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::dialog::TriggerProps;
///
/// let _props = TriggerProps::builder().label("Open").build();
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
/// use rui_primitives::dialog::TriggerProps;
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
    /// use rui_primitives::dialog::TriggerProps;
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
    /// use rui_primitives::dialog::TriggerProps;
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
    /// use rui_primitives::dialog::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().label("Open settings").build();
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
    /// use rui_primitives::dialog::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().test_id("open").build();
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
    /// use rui_primitives::dialog::TriggerProps;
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
    /// use rui_primitives::dialog::TriggerProps;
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
    /// use rui_primitives::dialog::TriggerProps;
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

/// Renders the trigger with role `button`, `aria-haspopup`, `aria-expanded`,
/// and `aria-controls`.
///
/// Click, Enter, and Space toggle the dialog.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::dialog::{Root, RootProps, Trigger, TriggerProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .children(Children::new().child(Trigger(
///             TriggerProps::builder().label("Open").build(),
///         )))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Trigger(props: TriggerProps) -> impl View {
    trigger(
        "Dialog.Trigger",
        PartSpec {
            class: props.class,
            label: props.label,
            test_id: props.test_id,
            as_child: props.as_child,
            children: props.children,
        },
    )
}

/// Props for [`Overlay`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::dialog::OverlayProps;
///
/// let _props = OverlayProps::builder().test_id("backdrop").build();
/// ```
pub struct OverlayProps {
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
}

/// Builder for [`OverlayProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::dialog::OverlayProps;
///
/// let _builder = OverlayProps::builder();
/// ```
#[derive(Default)]
pub struct OverlayPropsBuilder {
    class: Option<Prop<Class>>,
    test_id: Option<String>,
}

impl OverlayProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::dialog::OverlayProps;
    ///
    /// let _props = OverlayProps::builder().build();
    /// ```
    pub fn builder() -> OverlayPropsBuilder {
        OverlayPropsBuilder::default()
    }
}

impl OverlayPropsBuilder {
    /// Sets the class binding of the backdrop element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::dialog::OverlayProps;
    /// use rui_style::Class;
    ///
    /// let _props = OverlayProps::builder().class(Class::EMPTY).build();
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
    /// use rui_primitives::dialog::OverlayProps;
    ///
    /// let _props = OverlayProps::builder().test_id("backdrop").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Builds the props.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::dialog::OverlayProps;
    ///
    /// let _props = OverlayProps::builder().build();
    /// ```
    pub fn build(self) -> OverlayProps {
        OverlayProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
        }
    }
}

/// Renders the backdrop on its own overlay layer below the content.
///
/// The layer does not take pointer or keyboard input; the content layer above
/// handles dismissal. Place the overlay before the content in the root.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::dialog::{Overlay, OverlayProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .default_open(true)
///         .children(Children::new().child(Overlay(OverlayProps::builder().build())))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Overlay(props: OverlayProps) -> impl View {
    overlay(
        "Dialog.Overlay",
        LayerSpec {
            class: props.class,
            test_id: props.test_id,
        },
    )
}

/// Props for [`Content`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::dialog::ContentProps;
///
/// let _props = ContentProps::builder().test_id("content").build();
/// ```
pub struct ContentProps {
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) content: Rc<dyn Fn() -> AnyView>,
}

/// Builder for [`ContentProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::dialog::ContentProps;
///
/// let _builder = ContentProps::builder();
/// ```
#[derive(Default)]
pub struct ContentPropsBuilder {
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    content: Option<Rc<dyn Fn() -> AnyView>>,
}

impl ContentProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::dialog::ContentProps;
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
    /// use rui_primitives::dialog::ContentProps;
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
    /// use rui_primitives::dialog::ContentProps;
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
    /// use rui_primitives::dialog::ContentProps;
    ///
    /// let _props = ContentProps::builder()
    ///     .content(|| Children::new().child(div()))
    ///     .build();
    /// ```
    pub fn content<V: View>(mut self, content: impl Fn() -> V + 'static) -> Self {
        self.content = Some(Rc::new(move || AnyView::new(content())));
        self
    }

    /// Builds the props.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::dialog::ContentProps;
    ///
    /// let _props = ContentProps::builder().build();
    /// ```
    pub fn build(self) -> ContentProps {
        ContentProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            content: self.content.unwrap_or_else(|| Rc::new(|| AnyView::new(()))),
        }
    }
}

/// Renders the modal content with role `dialog`.
///
/// The layer locks scrolling, traps focus, sets `aria-modal`, links the
/// [`Title`] and [`Description`] through `aria-labelledby` and
/// `aria-describedby`, and closes on Escape or a pointer press outside.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::{Children, div};
/// use rui_primitives::dialog::{Content, ContentProps, Root, RootProps};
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
    content(
        "Dialog.Content",
        ContentSpec {
            class: props.class,
            test_id: props.test_id,
            content: props.content,
        },
    )
}

/// Props for [`Title`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::dialog::TitleProps;
///
/// let _props = TitleProps::builder().build();
/// ```
pub struct TitleProps {
    pub(crate) class: Prop<Class>,
    pub(crate) label: Option<Prop<String>>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`TitleProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::dialog::TitleProps;
///
/// let _builder = TitleProps::builder();
/// ```
#[derive(Default)]
pub struct TitlePropsBuilder {
    class: Option<Prop<Class>>,
    label: Option<Prop<String>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl TitleProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::dialog::TitleProps;
    ///
    /// let _props = TitleProps::builder().build();
    /// ```
    pub fn builder() -> TitlePropsBuilder {
        TitlePropsBuilder::default()
    }
}

impl TitlePropsBuilder {
    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::dialog::TitleProps;
    /// use rui_style::Class;
    ///
    /// let _props = TitleProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets an explicit accessible name instead of the text contents.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::dialog::TitleProps;
    ///
    /// let _props = TitleProps::builder().label("Delete project").build();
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
    /// use rui_primitives::dialog::TitleProps;
    ///
    /// let _props = TitleProps::builder().test_id("title").build();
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
    /// use rui_primitives::dialog::TitleProps;
    ///
    /// let _props = TitleProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the title.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::dialog::TitleProps;
    ///
    /// let _props = TitleProps::builder().children(Children::new()).build();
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
    /// use rui_primitives::dialog::TitleProps;
    ///
    /// let _props = TitleProps::builder().build();
    /// ```
    pub fn build(self) -> TitleProps {
        TitleProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            label: self.label,
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the dialog title with role `heading` and an `id` the content
/// references from `aria-labelledby`.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::dialog::{Content, ContentProps, Root, RootProps, Title, TitleProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .default_open(true)
///         .children(Children::new().child(Content(
///             ContentProps::builder()
///                 .content(|| Title(TitleProps::builder().label("Title").build()))
///                 .build(),
///         )))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Title(props: TitleProps) -> impl View {
    title(
        "Dialog.Title",
        PartSpec {
            class: props.class,
            label: props.label,
            test_id: props.test_id,
            as_child: props.as_child,
            children: props.children,
        },
    )
}

/// Props for [`Description`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::dialog::DescriptionProps;
///
/// let _props = DescriptionProps::builder().build();
/// ```
pub struct DescriptionProps {
    pub(crate) class: Prop<Class>,
    pub(crate) label: Option<Prop<String>>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`DescriptionProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::dialog::DescriptionProps;
///
/// let _builder = DescriptionProps::builder();
/// ```
#[derive(Default)]
pub struct DescriptionPropsBuilder {
    class: Option<Prop<Class>>,
    label: Option<Prop<String>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl DescriptionProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::dialog::DescriptionProps;
    ///
    /// let _props = DescriptionProps::builder().build();
    /// ```
    pub fn builder() -> DescriptionPropsBuilder {
        DescriptionPropsBuilder::default()
    }
}

impl DescriptionPropsBuilder {
    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::dialog::DescriptionProps;
    /// use rui_style::Class;
    ///
    /// let _props = DescriptionProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets an explicit accessible name instead of the text contents.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::dialog::DescriptionProps;
    ///
    /// let _props = DescriptionProps::builder()
    ///     .label("This cannot be undone.")
    ///     .build();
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
    /// use rui_primitives::dialog::DescriptionProps;
    ///
    /// let _props = DescriptionProps::builder().test_id("description").build();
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
    /// use rui_primitives::dialog::DescriptionProps;
    ///
    /// let _props = DescriptionProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the description.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::dialog::DescriptionProps;
    ///
    /// let _props = DescriptionProps::builder().children(Children::new()).build();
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
    /// use rui_primitives::dialog::DescriptionProps;
    ///
    /// let _props = DescriptionProps::builder().build();
    /// ```
    pub fn build(self) -> DescriptionProps {
        DescriptionProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            label: self.label,
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the dialog description with an `id` the content references from
/// `aria-describedby`.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::dialog::{
///     Content, ContentProps, Description, DescriptionProps, Root, RootProps,
/// };
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .default_open(true)
///         .children(Children::new().child(Content(
///             ContentProps::builder()
///                 .content(|| Description(DescriptionProps::builder().label("Details").build()))
///                 .build(),
///         )))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Description(props: DescriptionProps) -> impl View {
    description(
        "Dialog.Description",
        PartSpec {
            class: props.class,
            label: props.label,
            test_id: props.test_id,
            as_child: props.as_child,
            children: props.children,
        },
    )
}

/// Props for [`Close`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::dialog::CloseProps;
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
/// use rui_primitives::dialog::CloseProps;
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
    /// use rui_primitives::dialog::CloseProps;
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
    /// use rui_primitives::dialog::CloseProps;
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
    /// use rui_primitives::dialog::CloseProps;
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
    /// use rui_primitives::dialog::CloseProps;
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
    /// use rui_primitives::dialog::CloseProps;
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
    /// use rui_primitives::dialog::CloseProps;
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
    /// use rui_primitives::dialog::CloseProps;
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

/// Renders a button that closes the dialog.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::dialog::{Close, CloseProps, Content, ContentProps, Root, RootProps};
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
    close(
        "Dialog.Close",
        PartSpec {
            class: props.class,
            label: props.label,
            test_id: props.test_id,
            as_child: props.as_child,
            children: props.children,
        },
    )
}
