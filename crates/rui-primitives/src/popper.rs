//! Popper: anchored positioning for floating content.
//!
//! Popper mounts its content on the overlay layer through [`Portal`](rui_core::overlay::Portal), computes
//! placement relative to a node, rectangle, or point, follows scroll and resize
//! changes, and exposes data-side and data-align attributes for styling.
//!
//! # Example
//!
//! ```rust
//! use rui_core::geom::Point;
//! use rui_core::tree::UiTree;
//! use rui_core::view::div;
//! use rui_primitives::popper::{Popper, PopperProps};
//!
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(div().child(Popper(
//!     PopperProps::builder()
//!         .anchor(Point::new(100.0, 100.0))
//!         .child(div().test_id("panel"))
//!         .build(),
//! )));
//! assert!(tree.node(root).is_some());
//! ```

use std::borrow::Cow;

use rui_core::access::AccessRole;
use rui_core::geom::Size;
use rui_core::overlay::{OverlayContext, Portal};
use rui_core::reactive::{Callback, IntoCallback, IntoProp, Prop, signal, use_context};
use rui_core::view::{Children, ExitVisibility, SourceLocation, View, component, div};
use rui_style::{
    Class, Condition, Display, FlexDirection, Length, Position as CssPosition, Prop as StyleProp,
    StyleDecl,
};

use crate::shared::hidden_class;

pub use rui_core::overlay::{
    Align, Anchor, AnchorSource, ArrowPlacement, DismissReason, Placement, PositionOptions,
    PositionResult, Side, compute_position,
};

/// Props for [Popper].
///
/// # Example
///
/// ```rust
/// use rui_primitives::popper::PopperProps;
///
/// let _props = PopperProps::builder().side(rui_core::overlay::Side::Top).build();
/// ```
pub struct PopperProps {
    pub(crate) anchor: AnchorSource,
    pub(crate) options: PositionOptions,
    pub(crate) modal: bool,
    pub(crate) trap_focus: Option<bool>,
    pub(crate) restore_focus: Option<bool>,
    pub(crate) auto_focus: Option<bool>,
    pub(crate) dismiss_on_escape: bool,
    pub(crate) dismiss_on_outside_pointer: bool,
    pub(crate) dismiss_on_focus_outside: bool,
    pub(crate) on_dismiss: Option<Callback<DismissReason>>,
    pub(crate) class: Prop<Class>,
    pub(crate) attrs: Vec<rui_core::tree::AttributeBinding>,
    pub(crate) test_id: Option<String>,
    pub(crate) role: Option<AccessRole>,
    pub(crate) arrow: Option<Size>,
    pub(crate) children: Children,
    pub(crate) outside_ignore: Vec<rui_core::view::NodeRef>,
}

/// Builder for [PopperProps].
///
/// # Example
///
/// ```rust
/// use rui_primitives::popper::PopperProps;
///
/// let _builder = PopperProps::builder();
/// ```
#[derive(Default)]
pub struct PopperPropsBuilder {
    anchor: Option<AnchorSource>,
    options: Option<PositionOptions>,
    modal: Option<bool>,
    trap_focus: Option<bool>,
    restore_focus: Option<bool>,
    auto_focus: Option<bool>,
    dismiss_on_escape: Option<bool>,
    dismiss_on_outside_pointer: Option<bool>,
    dismiss_on_focus_outside: Option<bool>,
    on_dismiss: Option<Callback<DismissReason>>,
    class: Option<Prop<Class>>,
    attrs: Vec<rui_core::tree::AttributeBinding>,
    test_id: Option<String>,
    role: Option<AccessRole>,
    arrow: Option<Size>,
    children: Option<Children>,
    outside_ignore: Vec<rui_core::view::NodeRef>,
}

impl PopperProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().build();
    /// ```
    pub fn builder() -> PopperPropsBuilder {
        PopperPropsBuilder::default()
    }
}

impl PopperPropsBuilder {
    /// Sets the anchor source (node, node reference, rectangle, or point).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::geom::Point;
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().anchor(Point::new(10.0, 20.0)).build();
    /// ```
    pub fn anchor(mut self, anchor: impl Into<AnchorSource>) -> Self {
        self.anchor = Some(anchor.into());
        self
    }

    /// Sets a node reference as anchor.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::NodeRef;
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().anchor_node(NodeRef::new()).build();
    /// ```
    pub fn anchor_node(mut self, anchor: impl Into<AnchorSource>) -> Self {
        self.anchor = Some(anchor.into());
        self
    }

    /// Sets a rectangle as anchor.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::geom::Rect;
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().anchor_rect(Rect::new(0.0, 0.0, 10.0, 10.0)).build();
    /// ```
    pub fn anchor_rect(mut self, anchor: impl Into<AnchorSource>) -> Self {
        self.anchor = Some(anchor.into());
        self
    }

    /// Sets a point as anchor.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::geom::Point;
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().anchor_point(Point::new(4.0, 4.0)).build();
    /// ```
    pub fn anchor_point(mut self, anchor: impl Into<AnchorSource>) -> Self {
        self.anchor = Some(anchor.into());
        self
    }

    /// Sets the complete placement.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::Placement;
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().placement(Placement::default()).build();
    /// ```
    pub fn placement(mut self, placement: Placement) -> Self {
        let mut options = self.options.unwrap_or_default();
        options.placement = placement;
        self.options = Some(options);
        self
    }

    /// Sets the preferred side.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::Side;
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().side(Side::Top).build();
    /// ```
    pub fn side(mut self, side: Side) -> Self {
        let mut options = self.options.unwrap_or_default();
        options.placement.side = side;
        self.options = Some(options);
        self
    }

    /// Sets the alignment along the anchor edge.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::Align;
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().align(Align::Center).build();
    /// ```
    pub fn align(mut self, align: Align) -> Self {
        let mut options = self.options.unwrap_or_default();
        options.placement.align = align;
        self.options = Some(options);
        self
    }

    /// Sets the gap between anchor and content.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().offset(8.0).build();
    /// ```
    pub fn offset(mut self, offset: f32) -> Self {
        let mut options = self.options.unwrap_or_default();
        options.placement.offset = offset;
        self.options = Some(options);
        self
    }

    /// Sets whether the content flips to the opposite side on overflow.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().flip(false).build();
    /// ```
    pub fn flip(mut self, flip: bool) -> Self {
        let mut options = self.options.unwrap_or_default();
        options.flip = flip;
        self.options = Some(options);
        self
    }

    /// Sets whether content shifts along the cross axis to stay in the viewport.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().shift(false).build();
    /// ```
    pub fn shift(mut self, shift: bool) -> Self {
        let mut options = self.options.unwrap_or_default();
        options.shift = shift;
        self.options = Some(options);
        self
    }

    /// Makes the content at least as wide as the anchor.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().match_anchor_width(true).build();
    /// ```
    pub fn match_anchor_width(mut self, matched: bool) -> Self {
        let options = self.options.unwrap_or_default();
        self.options = Some(options.with_match_anchor_width(matched));
        self
    }

    /// Sets the viewport padding.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().padding(12.0).build();
    /// ```
    pub fn padding(mut self, padding: f32) -> Self {
        let mut options = self.options.unwrap_or_default();
        options.padding = padding;
        self.options = Some(options);
        self
    }

    /// Enables an arrow of the given size and renders it inside the content.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::geom::Size;
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().arrow(Size::new(10.0, 6.0)).build();
    /// ```
    pub fn arrow(mut self, size: Size) -> Self {
        let mut options = self.options.unwrap_or_default();
        options.arrow = Some(size);
        self.options = Some(options);
        self.arrow = Some(size);
        self
    }

    /// Replaces all position options.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::PositionOptions;
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().position(PositionOptions::default()).build();
    /// ```
    pub fn position(mut self, options: PositionOptions) -> Self {
        self.options = Some(options);
        self
    }

    /// Sets whether the layer is modal.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().modal(true).build();
    /// ```
    pub fn modal(mut self, modal: bool) -> Self {
        self.modal = Some(modal);
        self
    }

    /// Sets whether focus is trapped.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().trap_focus(true).build();
    /// ```
    pub fn trap_focus(mut self, trapped: bool) -> Self {
        self.trap_focus = Some(trapped);
        self
    }

    /// Sets whether focus is restored when the layer closes.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().restore_focus(true).build();
    /// ```
    pub fn restore_focus(mut self, restore: bool) -> Self {
        self.restore_focus = Some(restore);
        self
    }

    /// Sets whether the first focusable child is focused on mount.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().auto_focus(true).build();
    /// ```
    pub fn auto_focus(mut self, auto: bool) -> Self {
        self.auto_focus = Some(auto);
        self
    }

    /// Sets whether Escape dismisses the layer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().dismiss_on_escape(false).build();
    /// ```
    pub fn dismiss_on_escape(mut self, enabled: bool) -> Self {
        self.dismiss_on_escape = Some(enabled);
        self
    }

    /// Sets whether outside pointer presses dismiss the layer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().dismiss_on_outside_pointer(false).build();
    /// ```
    pub fn dismiss_on_outside_pointer(mut self, enabled: bool) -> Self {
        self.dismiss_on_outside_pointer = Some(enabled);
        self
    }

    /// Sets whether focus outside dismisses the layer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().dismiss_on_focus_outside(false).build();
    /// ```
    pub fn dismiss_on_focus_outside(mut self, enabled: bool) -> Self {
        self.dismiss_on_focus_outside = Some(enabled);
        self
    }

    /// Sets the dismiss callback.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().on_dismiss(|_reason| {}).build();
    /// ```
    pub fn on_dismiss<M>(mut self, callback: impl IntoCallback<DismissReason, M>) -> Self {
        self.on_dismiss = Some(callback.into_callback());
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
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().outside_ignore(NodeRef::new()).build();
    /// ```
    pub fn outside_ignore(mut self, target: rui_core::view::NodeRef) -> Self {
        self.outside_ignore.push(target);
        self
    }

    /// Sets the class of the content wrapper.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::PopperProps;
    /// use rui_style::Class;
    ///
    /// let _props = PopperProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Adds or replaces a reactive attribute on the content wrapper.
    ///
    /// Accepts the same values as [`rui_core::view::Element::attr`]: strings,
    /// booleans with `false` removing the attribute, signals, and closures.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().attr("data-state", "open").build();
    /// ```
    pub fn attr<M>(
        mut self,
        name: impl Into<std::borrow::Cow<'static, str>>,
        value: impl IntoProp<Option<String>, M>,
    ) -> Self {
        let name = name.into();
        self.attrs.retain(|binding| binding.name != name);
        self.attrs.push(rui_core::tree::AttributeBinding::new(
            name,
            value.into_prop(),
        ));
        self
    }

    /// Sets the test identifier of the content wrapper.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().test_id("popper").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Sets the accessibility role of the content wrapper.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::access::AccessRole;
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().role(AccessRole::Dialog).build();
    /// ```
    pub fn role(mut self, role: AccessRole) -> Self {
        self.role = Some(role);
        self
    }

    /// Sets the children of the content wrapper.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one child view.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().child(div()).build();
    /// ```
    pub fn child(mut self, child: impl View) -> Self {
        let children = self.children.take().unwrap_or_default().child(child);
        self.children = Some(children);
        self
    }

    /// Builds the props.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::PopperProps;
    ///
    /// let _props = PopperProps::builder().build();
    /// ```
    pub fn build(self) -> PopperProps {
        PopperProps {
            anchor: self.anchor.unwrap_or_default(),
            options: self.options.unwrap_or_default(),
            modal: self.modal.unwrap_or(false),
            trap_focus: self.trap_focus,
            restore_focus: self.restore_focus,
            auto_focus: self.auto_focus,
            dismiss_on_escape: self.dismiss_on_escape.unwrap_or(true),
            dismiss_on_outside_pointer: self.dismiss_on_outside_pointer.unwrap_or(true),
            dismiss_on_focus_outside: self.dismiss_on_focus_outside.unwrap_or(true),
            on_dismiss: self.on_dismiss,
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            attrs: self.attrs,
            test_id: self.test_id,
            role: self.role,
            arrow: self.arrow,
            children: self.children.unwrap_or_default(),
            outside_ignore: self.outside_ignore,
        }
    }
}

/// Props for [Arrow].
///
/// # Example
///
/// ```rust
/// use rui_core::geom::Size;
/// use rui_primitives::popper::ArrowProps;
///
/// let _props = ArrowProps::builder().size(Size::new(10.0, 6.0)).build();
/// ```
#[derive(Clone)]
pub struct ArrowProps {
    pub(crate) size: Size,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
}

/// Builder for [ArrowProps].
///
/// # Example
///
/// ```rust
/// use rui_core::geom::Size;
/// use rui_primitives::popper::ArrowProps;
///
/// let _props = ArrowProps::builder().size(Size::new(10.0, 6.0)).build();
/// ```
#[derive(Default)]
pub struct ArrowPropsBuilder {
    size: Option<Size>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
}

impl ArrowProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::ArrowProps;
    ///
    /// let _props = ArrowProps::builder().build();
    /// ```
    pub fn builder() -> ArrowPropsBuilder {
        ArrowPropsBuilder::default()
    }
}

impl ArrowPropsBuilder {
    /// Sets the arrow box size.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::geom::Size;
    /// use rui_primitives::popper::ArrowProps;
    ///
    /// let _props = ArrowProps::builder().size(Size::new(10.0, 6.0)).build();
    /// ```
    pub fn size(mut self, size: Size) -> Self {
        self.size = Some(size);
        self
    }

    /// Sets the class of the arrow element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::ArrowProps;
    /// use rui_style::Class;
    ///
    /// let _props = ArrowProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the test identifier of the arrow element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::ArrowProps;
    ///
    /// let _props = ArrowProps::builder().test_id("arrow").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Builds the props with an empty class and default arrow size.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::ArrowProps;
    ///
    /// let _props = ArrowProps::builder().build();
    /// ```
    pub fn build(self) -> ArrowProps {
        ArrowProps {
            size: self.size.unwrap_or(Size::new(10.0, 6.0)),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
        }
    }
}

fn arrow_style_class(arrow: Option<ArrowPlacement>, size: Size) -> Class {
    let Some(arrow) = arrow else {
        return Class::EMPTY;
    };
    let decls = vec![
        StyleDecl::new(Condition::Always, StyleProp::Position(CssPosition::Fixed)),
        StyleDecl::new(
            Condition::Always,
            StyleProp::InsetLeft(Length::Px(arrow.rect.origin.x)),
        ),
        StyleDecl::new(
            Condition::Always,
            StyleProp::InsetTop(Length::Px(arrow.rect.origin.y)),
        ),
        StyleDecl::new(Condition::Always, StyleProp::Width(Length::Px(size.width))),
        StyleDecl::new(
            Condition::Always,
            StyleProp::Height(Length::Px(size.height)),
        ),
    ];
    Class {
        decls: Cow::Owned(decls),
        source: Cow::Borrowed("popper-arrow"),
        group: false,
    }
}

/// Arrow element positioned from the surrounding overlay context.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::div;
/// use rui_primitives::popper::{Arrow, ArrowProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(div().child(Arrow(ArrowProps::builder().build())));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Arrow(props: ArrowProps) -> impl View {
    component(
        "PopperArrow",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let size = props.size;
            let class = props.class;
            let test_id = props.test_id;
            let context = use_context::<OverlayContext>();
            let position = context.map(|context| context.position_signal());
            let mut element = div()
                .class(class)
                .class(move || {
                    let arrow =
                        position.and_then(|signal| signal.get().and_then(|result| result.arrow));
                    arrow_style_class(arrow, size)
                })
                .attr("data-popper-arrow", "true")
                .attr("data-side", move || {
                    position
                        .and_then(|signal| signal.get().and_then(|result| result.arrow))
                        .map(|arrow| arrow.side.as_str().to_string())
                });
            if let Some(test_id) = test_id {
                element = element.test_id(test_id);
            }
            element
        },
    )
}

/// Popper primitive that places floating content next to an anchor.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::Point;
/// use rui_core::tree::UiTree;
/// use rui_core::view::div;
/// use rui_primitives::popper::{Popper, PopperProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(div().child(Popper(
///     PopperProps::builder()
///         .anchor(Point::new(20.0, 30.0))
///         .child(div().test_id("content"))
///         .build(),
/// )));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Popper(props: PopperProps) -> impl View {
    component(
        "Popper",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let PopperProps {
                anchor,
                options,
                modal,
                trap_focus,
                restore_focus,
                auto_focus,
                dismiss_on_escape,
                dismiss_on_outside_pointer,
                dismiss_on_focus_outside,
                on_dismiss,
                class,
                attrs,
                test_id,
                role,
                arrow,
                children,
                outside_ignore,
            } = props;
            let mut portal = Portal::new()
                .modal(modal)
                .anchor(anchor)
                .position(options)
                .class(Prop::closure(move || POPPER_CLASS.merge(class.get())))
                .dismiss_on_escape(dismiss_on_escape)
                .dismiss_on_outside_pointer(dismiss_on_outside_pointer)
                .dismiss_on_focus_outside(dismiss_on_focus_outside);
            if let Some(trap_focus) = trap_focus {
                portal = portal.trap_focus(trap_focus);
            }
            if let Some(restore_focus) = restore_focus {
                portal = portal.restore_focus(restore_focus);
            }
            if let Some(auto_focus) = auto_focus {
                portal = portal.auto_focus(auto_focus);
            }
            if let Some(on_dismiss) = on_dismiss {
                portal = portal.on_dismiss(on_dismiss);
            }
            for binding in attrs {
                portal = portal.attr(binding.name, binding.value);
            }
            if let Some(test_id) = test_id {
                portal = portal.test_id(test_id);
            }
            if let Some(role) = role {
                portal = portal.role(role);
            }
            for target in outside_ignore {
                portal = portal.outside_ignore(target);
            }
            let mut content = children;
            if let Some(size) = arrow {
                content = content.child(Arrow(ArrowProps::builder().size(size).build()));
            }
            portal.children(content)
        },
    )
}

/// The overlay limits the popper to the space beside the anchor. As a flex
/// column the popper passes that limit on to a panel that clips or scrolls.
const POPPER_CLASS: Class = Class::from_static(
    "flex flex-col",
    &[
        StyleDecl::new(Condition::Always, StyleProp::Display(Display::Flex)),
        StyleDecl::new(
            Condition::Always,
            StyleProp::FlexDirection(FlexDirection::Column),
        ),
    ],
);

/// Shows a list that stays mounted while it is closed.
///
/// `build` receives the class that hides the closed list; it goes on the
/// popper. The list stays visible until the `animate-out` animation of its
/// panel ended.
pub(crate) fn mounted_list<V: View>(
    open: Prop<bool>,
    build: impl FnOnce(Prop<Class>) -> V,
) -> impl View {
    let visible = signal(open.with_untracked(|open| *open));
    let class = {
        let open = open.clone();
        Prop::closure(move || {
            if open.get() || visible.get() {
                Class::EMPTY
            } else {
                hidden_class()
            }
        })
    };
    ExitVisibility::new(open, visible, build(class))
}

/// Binds the panel of a list to the position of the popper around it.
///
/// `build` receives the value for `data-side`. Before the first layout it is
/// `requested`.
pub(crate) fn placed_panel<V: View>(
    requested: Side,
    build: impl FnOnce(Prop<Option<String>>) -> V + 'static,
) -> impl View {
    component(
        "Popper.Panel",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let position = use_context::<OverlayContext>().map(|context| context.position_signal());
            build(Prop::closure(move || {
                let side = position
                    .and_then(|position| position.get())
                    .map_or(requested, |result| result.side);
                Some(side.as_str().to_string())
            }))
        },
    )
}
