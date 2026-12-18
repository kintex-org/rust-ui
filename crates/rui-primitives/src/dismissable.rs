//! Dismissable layers: outside click, focus outside, and Escape dismissal.
//!
//! Inside a portal the primitive configures the surrounding overlay layer and
//! renders its children transparently. Without a surrounding portal it creates
//! its own overlay layer.
//!
//! # Example
//!
//! ```rust
//! use rui_core::tree::UiTree;
//! use rui_core::view::div;
//! use rui_primitives::dismissable::{Dismissable, DismissableProps};
//!
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(Dismissable(
//!     DismissableProps::builder().child(div()).build(),
//! ));
//! assert!(tree.node(root).is_some());
//! ```

use rui_core::overlay::{
    AnchorSource, DismissConfig, DismissReason, OverlayId, Portal, PositionOptions,
};
use rui_core::reactive::{Callback, IntoCallback, IntoProp, Prop, untrack, use_context};
use rui_core::tree::{BuildCx, NodeId, NodeKind};
use rui_core::view::{Children, SourceLocation, View, component};
use rui_style::Class;

/// Props for [Dismissable].
///
/// # Example
///
/// ```rust
/// use rui_primitives::dismissable::DismissableProps;
///
/// let _props = DismissableProps::builder().dismiss_on_escape(true).build();
/// ```
pub struct DismissableProps {
    pub(crate) on_dismiss: Option<Callback<DismissReason>>,
    pub(crate) dismiss_on_escape: bool,
    pub(crate) dismiss_on_outside_pointer: bool,
    pub(crate) dismiss_on_focus_outside: bool,
    pub(crate) children: Children,
    pub(crate) anchor: AnchorSource,
    pub(crate) options: PositionOptions,
    pub(crate) modal: bool,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) outside_ignore: Vec<rui_core::view::NodeRef>,
}

/// Builder for [DismissableProps].
///
/// # Example
///
/// ```rust
/// use rui_primitives::dismissable::DismissableProps;
///
/// let _builder = DismissableProps::builder();
/// ```
#[derive(Default)]
pub struct DismissablePropsBuilder {
    on_dismiss: Option<Callback<DismissReason>>,
    dismiss_on_escape: Option<bool>,
    dismiss_on_outside_pointer: Option<bool>,
    dismiss_on_focus_outside: Option<bool>,
    children: Option<Children>,
    anchor: Option<AnchorSource>,
    options: Option<PositionOptions>,
    modal: Option<bool>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    outside_ignore: Vec<rui_core::view::NodeRef>,
}

impl DismissableProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::dismissable::DismissableProps;
    ///
    /// let _props = DismissableProps::builder().build();
    /// ```
    pub fn builder() -> DismissablePropsBuilder {
        DismissablePropsBuilder::default()
    }
}

impl DismissablePropsBuilder {
    /// Sets the callback invoked when the layer is dismissed.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::dismissable::DismissableProps;
    ///
    /// let _props = DismissableProps::builder().on_dismiss(|_reason| {}).build();
    /// ```
    pub fn on_dismiss<M>(mut self, callback: impl IntoCallback<DismissReason, M>) -> Self {
        self.on_dismiss = Some(callback.into_callback());
        self
    }

    /// Sets whether Escape dismisses the layer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::dismissable::DismissableProps;
    ///
    /// let _props = DismissableProps::builder().dismiss_on_escape(false).build();
    /// ```
    pub fn dismiss_on_escape(mut self, enabled: bool) -> Self {
        self.dismiss_on_escape = Some(enabled);
        self
    }

    /// Sets whether a pointer press outside dismisses the layer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::dismissable::DismissableProps;
    ///
    /// let _props = DismissableProps::builder().dismiss_on_outside_pointer(false).build();
    /// ```
    pub fn dismiss_on_outside_pointer(mut self, enabled: bool) -> Self {
        self.dismiss_on_outside_pointer = Some(enabled);
        self
    }

    /// Sets whether focus outside content dismisses the layer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::dismissable::DismissableProps;
    ///
    /// let _props = DismissableProps::builder().dismiss_on_focus_outside(false).build();
    /// ```
    pub fn dismiss_on_focus_outside(mut self, enabled: bool) -> Self {
        self.dismiss_on_focus_outside = Some(enabled);
        self
    }

    /// Excludes a subtree from outside pointer and focus dismissal.
    ///
    /// May be called multiple times, for example for the trigger that toggles
    /// the layer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::NodeRef;
    /// use rui_primitives::dismissable::DismissableProps;
    ///
    /// let _props = DismissableProps::builder().outside_ignore(NodeRef::new()).build();
    /// ```
    pub fn outside_ignore(mut self, target: rui_core::view::NodeRef) -> Self {
        self.outside_ignore.push(target);
        self
    }

    /// Appends one child view.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::dismissable::DismissableProps;
    ///
    /// let _props = DismissableProps::builder().child(div()).build();
    /// ```
    pub fn child(mut self, child: impl View) -> Self {
        let children = self.children.take().unwrap_or_default().child(child);
        self.children = Some(children);
        self
    }

    /// Sets the children of the layer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::dismissable::DismissableProps;
    ///
    /// let _props = DismissableProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Sets the anchor when the primitive creates its own portal.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::geom::Point;
    /// use rui_primitives::dismissable::DismissableProps;
    ///
    /// let _props = DismissableProps::builder().anchor(Point::new(1.0, 2.0)).build();
    /// ```
    pub fn anchor(mut self, anchor: impl Into<AnchorSource>) -> Self {
        self.anchor = Some(anchor.into());
        self
    }

    /// Sets the position options for a standalone layer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::PositionOptions;
    /// use rui_primitives::dismissable::DismissableProps;
    ///
    /// let _props = DismissableProps::builder().position(PositionOptions::default()).build();
    /// ```
    pub fn position(mut self, options: PositionOptions) -> Self {
        self.options = Some(options);
        self
    }

    /// Sets whether a standalone layer is modal.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::dismissable::DismissableProps;
    ///
    /// let _props = DismissableProps::builder().modal(true).build();
    /// ```
    pub fn modal(mut self, modal: bool) -> Self {
        self.modal = Some(modal);
        self
    }

    /// Sets the class of a standalone layer content wrapper.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::dismissable::DismissableProps;
    /// use rui_style::Class;
    ///
    /// let _props = DismissableProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the test identifier of a standalone layer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::dismissable::DismissableProps;
    ///
    /// let _props = DismissableProps::builder().test_id("layer").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Builds the props with all three dismiss triggers enabled by default.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::dismissable::DismissableProps;
    ///
    /// let _props = DismissableProps::builder().build();
    /// ```
    pub fn build(self) -> DismissableProps {
        DismissableProps {
            on_dismiss: self.on_dismiss,
            dismiss_on_escape: self.dismiss_on_escape.unwrap_or(true),
            dismiss_on_outside_pointer: self.dismiss_on_outside_pointer.unwrap_or(true),
            dismiss_on_focus_outside: self.dismiss_on_focus_outside.unwrap_or(true),
            children: self.children.unwrap_or_default(),
            anchor: self.anchor.unwrap_or_default(),
            options: self.options.unwrap_or_default(),
            modal: self.modal.unwrap_or(false),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            outside_ignore: self.outside_ignore,
        }
    }
}

struct ConfigureOverlayDismiss {
    id: OverlayId,
    config: DismissConfig,
    children: Children,
}

impl View for ConfigureOverlayDismiss {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        cx.tree_mut()
            .configure_overlay_dismiss(self.id, self.config);
        let id = cx.create_node(NodeKind::Fragment);
        let child = untrack(|| self.children.mount(cx));
        cx.set_children(id, &[child]);
        id
    }
}

/// Dismissable layer primitive.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::div;
/// use rui_primitives::dismissable::{Dismissable, DismissableProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Dismissable(
///     DismissableProps::builder().child(div().test_id("content")).build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Dismissable(props: DismissableProps) -> impl View {
    component(
        "Dismissable",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let DismissableProps {
                on_dismiss,
                dismiss_on_escape,
                dismiss_on_outside_pointer,
                dismiss_on_focus_outside,
                children,
                anchor,
                options,
                modal,
                class,
                test_id,
                outside_ignore,
            } = props;
            let config = DismissConfig {
                on_escape: dismiss_on_escape,
                on_outside_pointer: dismiss_on_outside_pointer,
                on_focus_outside: dismiss_on_focus_outside,
                on_dismiss,
                outside_ignore: outside_ignore.clone(),
            };
            if let Some(context) = use_context::<rui_core::overlay::OverlayContext>() {
                return AnyDismissView::Configure(ConfigureOverlayDismiss {
                    id: context.id(),
                    config,
                    children,
                });
            }
            let mut portal = Portal::new()
                .modal(modal)
                .anchor(anchor)
                .position(options)
                .class(class)
                .dismiss_on_escape(dismiss_on_escape)
                .dismiss_on_outside_pointer(dismiss_on_outside_pointer)
                .dismiss_on_focus_outside(dismiss_on_focus_outside)
                .children(children);
            if let Some(test_id) = test_id {
                portal = portal.test_id(test_id);
            }
            for target in outside_ignore {
                portal = portal.outside_ignore(target);
            }
            if let Some(callback) = config.on_dismiss {
                portal = portal.on_dismiss(callback);
            }
            AnyDismissView::Portal(portal)
        },
    )
}

enum AnyDismissView {
    Configure(ConfigureOverlayDismiss),
    Portal(Portal),
}

impl View for AnyDismissView {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        match self {
            Self::Configure(view) => view.mount(cx),
            Self::Portal(portal) => portal.mount(cx),
        }
    }
}
