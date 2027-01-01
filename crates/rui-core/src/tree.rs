//! Retained element tree and incremental mount context.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::fmt;
use std::ops::BitOr;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use rui_style::{
    Class, ComputedStyle, Condition, Display, InlineStyle, Length, Overflow, Overscroll,
    PointerEvents, Position, Transform,
};

use crate::access::{AccessAction, AccessRole, AccessTextPosition, AccessTextSelection};
use crate::anim::{AnimProperty, AnimValue, NodeAnimations};
use crate::canvas::{CanvasDraw, CanvasState};
use crate::events::{
    AccessEvent, Event, EventActions, EventCtx, EventHandler, EventPhase, FileDropEvent, ImeEvent,
    InputEvent, Key, KeyEvent, KeyState, Modifiers, MouseButton, MouseButtons, NamedKey,
    PointerEvent, PointerKind, PointerPhase, ResizeEvent, ScrollEvent, TimerAction, TimerId,
    WindowEvent,
};
use crate::focus::{FocusManager, FocusRestore, FocusScope};
use crate::geom::{Affine, Corners, Insets, Point, Rect, Size};
use crate::hash::{FastMap, FastSet};
use crate::hot_patch::{ClassTextWrap, HotOverrides};
use crate::overlay::{
    Anchor, AnchorSource, DismissConfig, DismissReason, OverlayContext, OverlayId, OverlayPriority,
    PositionOptions, PositionResult, compute_position, layer_inline_style, portal_position_class,
};
use crate::pipeline::{FrameOutput, FrameServices, PipelineState};
use crate::reactive::{Effect, Owner, Prop, Signal, batch, effect, flush_effects, untrack};
use crate::scene::{ImageSource, ImageSrc, SurfaceId};
use crate::scroll::{ScrollAxis, apply_scroll_delta, scroll_into_view_delta};
use crate::text_selection::TextSelectionState;
use crate::traits::{
    Clipboard, EditorFactory, EditorHandle, MemoryClipboard, UrlError, WindowCommand,
    validate_open_url,
};
use crate::view::{AnyView, ElementPatch, NodeRef, SourceLocation, View};

/// Identifier of a node in a [`UiTree`].
///
/// Identifiers pack a slot index and a generation, so a stale identifier from a
/// removed node resolves to `None` instead of a later node that reuses its slot.
/// The first node mounted into an empty tree has identifier `NodeId(1)`.
///
/// ```rust
/// use rui_core::tree::NodeId;
///
/// let id = NodeId(3);
/// assert_eq!(id.0, 3);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u64);

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "node#{}", self.0)
    }
}

/// Payload carried by a tree node.
///
/// Fragments and dynamic content use [`NodeKind::Fragment`], which passes layout and
/// paint through to its children without drawing a box of its own.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::Prop;
/// use rui_core::tree::NodeKind;
///
/// let text = NodeKind::Text { content: Prop::value(String::from("hi")) };
/// assert!(matches!(text, NodeKind::Text { .. }));
/// ```
#[derive(Clone, Debug)]
pub enum NodeKind {
    /// Generic element such as `div`.
    Element {
        /// Element tag or component name.
        tag: Cow<'static, str>,
    },
    /// Text content.
    Text {
        /// Text value, possibly reactive.
        content: Prop<String>,
    },
    /// Rich text paragraph whose inline children are measured and painted as
    /// one block.
    ///
    /// The children are ordinary nodes (text runs and inline elements) that
    /// keep their computed style, events, focus and accessibility, but they
    /// do not get layout boxes of their own.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::NodeKind;
    /// use rui_core::view::rich_text;
    ///
    /// let kind = NodeKind::RichText;
    /// assert!(matches!(kind, NodeKind::RichText));
    /// let _view = rich_text();
    /// ```
    RichText,
    /// Image element.
    Image {
        /// Image source: a path or inline SVG string, decoded RGBA, or encoded bytes.
        src: Prop<ImageSrc>,
        /// Alternative text.
        alt: Prop<String>,
    },
    /// SVG element rendered from markup.
    Svg {
        /// SVG document source.
        markup: Prop<String>,
    },
    /// Canvas element drawing via a retained draw closure.
    ///
    /// The frame pipeline invokes the closure after layout with the content
    /// size and turns the recorded commands into path and glyph run scene
    /// items. Signals read inside the closure are tracked and trigger a
    /// redraw (not a layout) when they change.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::canvas::{CanvasContext, CanvasDraw};
    /// use rui_core::tree::NodeKind;
    ///
    /// let canvas = NodeKind::Canvas(CanvasDraw::new(|ctx: &mut CanvasContext, size| {
    ///     let _ = (ctx, size);
    /// }));
    /// assert!(matches!(canvas, NodeKind::Canvas(_)));
    /// ```
    Canvas(CanvasDraw),
    /// External GPU surface displayed in the element's content box.
    ///
    /// The frame pipeline emits a [`SceneItem::Surface`](crate::scene::SceneItem::Surface)
    /// for the content box; the renderer draws the texture registered under
    /// the id (see `rui_render::WgpuRenderer::register_surface`) or painted by
    /// a registered surface paint function.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::Prop;
    /// use rui_core::scene::SurfaceId;
    /// use rui_core::tree::NodeKind;
    ///
    /// let surface = NodeKind::Surface(Prop::value(SurfaceId(1)));
    /// assert!(matches!(surface, NodeKind::Surface(_)));
    /// ```
    Surface(Prop<SurfaceId>),
    /// Transparent fragment used for lists and dynamic content.
    Fragment,
}

/// Reactive class binding stored on a node.
///
/// A binding combines a `Prop<Class>` with an optional `Prop<bool>` condition so
/// `class_if(condition, class)` keeps re-evaluating when either input changes.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::Prop;
/// use rui_core::tree::ClassBinding;
/// use rui_style::Class;
///
/// let binding = ClassBinding::always(Prop::Value(Class::EMPTY));
/// assert!(binding.is_active());
/// assert_eq!(binding.resolved(), Some(Class::EMPTY));
/// ```
#[derive(Clone, Debug)]
pub struct ClassBinding {
    /// Class value evaluated when the binding is read.
    pub class: Prop<Class>,
    /// Optional condition; the class is active only while it is true.
    pub condition: Option<Prop<bool>>,
}

impl ClassBinding {
    /// Creates an unconditional class binding.
    ///
    /// ```rust
    /// use rui_core::reactive::Prop;
    /// use rui_core::tree::ClassBinding;
    /// use rui_style::Class;
    ///
    /// let binding = ClassBinding::always(Prop::Value(Class::EMPTY));
    /// assert_eq!(binding.resolved(), Some(Class::EMPTY));
    /// ```
    pub fn always(class: Prop<Class>) -> Self {
        Self {
            class,
            condition: None,
        }
    }

    /// Returns whether the binding condition is currently true.
    ///
    /// ```rust
    /// use rui_core::reactive::Prop;
    /// use rui_core::tree::ClassBinding;
    /// use rui_style::Class;
    ///
    /// let binding = ClassBinding {
    ///     class: Prop::Value(Class::EMPTY),
    ///     condition: Some(Prop::Value(false)),
    /// };
    /// assert!(!binding.is_active());
    /// ```
    pub fn is_active(&self) -> bool {
        match &self.condition {
            Some(condition) => condition.get(),
            None => true,
        }
    }

    /// Evaluates the binding, returning the class only when active.
    ///
    /// ```rust
    /// use rui_core::reactive::Prop;
    /// use rui_core::tree::ClassBinding;
    /// use rui_style::Class;
    ///
    /// let binding = ClassBinding {
    ///     class: Prop::Value(Class::EMPTY),
    ///     condition: Some(Prop::Value(false)),
    /// };
    /// assert_eq!(binding.resolved(), None);
    /// ```
    pub fn resolved(&self) -> Option<Class> {
        if self.is_active() {
            Some(self.class.get())
        } else {
            None
        }
    }
}

/// Reactive attribute binding stored on a node.
///
/// A value of `None` removes the attribute from the resolved attribute list.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::Prop;
/// use rui_core::tree::AttributeBinding;
///
/// let binding = AttributeBinding::new("data-state", Prop::Value(Some(String::from("open"))));
/// assert_eq!(
///     binding.resolved().map(|(name, value)| (name.into_owned(), value.into_owned())),
///     Some((String::from("data-state"), String::from("open")))
/// );
/// ```
#[derive(Clone, Debug)]
pub struct AttributeBinding {
    /// Attribute name.
    pub name: Cow<'static, str>,
    /// Attribute value; `None` removes the attribute.
    pub value: Prop<Option<String>>,
}

impl AttributeBinding {
    /// Creates a binding for an attribute name and value property.
    ///
    /// ```rust
    /// use rui_core::reactive::Prop;
    /// use rui_core::tree::AttributeBinding;
    ///
    /// let binding = AttributeBinding::new("hidden", Prop::Value(None));
    /// assert_eq!(binding.resolved(), None);
    /// ```
    pub fn new(name: impl Into<Cow<'static, str>>, value: Prop<Option<String>>) -> Self {
        Self {
            name: name.into(),
            value,
        }
    }

    /// Resolves the attribute, returning `None` when it is removed.
    ///
    /// ```rust
    /// use rui_core::reactive::Prop;
    /// use rui_core::tree::AttributeBinding;
    ///
    /// let binding = AttributeBinding::new("hidden", Prop::Value(None));
    /// assert!(binding.resolved().is_none());
    /// ```
    pub fn resolved(&self) -> Option<(Cow<'static, str>, Cow<'static, str>)> {
        self.value
            .get()
            .map(|value| (self.name.clone(), Cow::Owned(value)))
    }
}
/// One node in the retained tree.
///
/// Nodes are created by [`BuildCx`] while mounting views and inspected through
/// [`UiTree::node`].
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::div;
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(div());
/// assert_eq!(tree.node(root).map(|node| node.id()), Some(root));
/// ```
pub struct Node {
    pub(crate) id: NodeId,
    pub(crate) parent: Option<NodeId>,
    pub(crate) children: Vec<NodeId>,
    /// Children playing an exit animation after their `For`, `Show`, or
    /// `Switch` item was removed. They are painted and style-resolved like
    /// normal children but excluded from `effective_children`, so layout, hit
    /// testing, Tab order, and accessibility skip them and siblings close the
    /// gap while they fade.
    pub(crate) exiting_children: Vec<NodeId>,
    pub(crate) kind: NodeKind,
    pub(crate) classes: Vec<ClassBinding>,
    pub(crate) inline_style: InlineStyle,
    pub(crate) attributes: Vec<AttributeBinding>,
    pub(crate) handlers: Vec<(Event, EventHandler)>,
    pub(crate) capture_handlers: Vec<(Event, EventHandler)>,
    pub(crate) role: Option<AccessRole>,
    /// Implicit role used when neither an explicit role nor a `role`
    /// attribute resolves; `view!` sets the tag role here when the element
    /// carries a `role` attribute.
    pub(crate) role_fallback: Option<AccessRole>,
    pub(crate) label: Option<Prop<String>>,
    pub(crate) test_id: Option<String>,
    /// Shared-element identifier for layout motion flights.
    pub(crate) layout_id: Option<String>,
    pub(crate) source_location: Option<SourceLocation>,
    pub(crate) component_name: Option<&'static str>,
    pub(crate) node_ref: Option<NodeRef>,
    /// Shared so that the pipeline can hold on to a node's style while it
    /// mutates the tree, and can detect an unchanged style by pointer.
    pub(crate) computed_style: Rc<ComputedStyle>,
    pub(crate) owner: Option<Owner>,
    pub(crate) dirty: DirtyFlags,
    pub(crate) effects: Vec<Effect>,
    pub(crate) reactive_effect: Option<Effect>,
    pub(crate) bounds: Rect,
    /// Line fragment rectangles of an inline child of a rich text node,
    /// relative to the node's bounds origin.
    pub(crate) inline_fragments: Vec<Rect>,
    pub(crate) layout_content_size: Size,
    pub(crate) layout_padding: Insets,
    pub(crate) layout_border: Insets,
    pub(crate) editor: Option<EditorHandle>,
    pub(crate) paint_subtree_dirty: bool,
    /// Whether the previous painted frame repainted this node or a descendant.
    pub(crate) repainted_last_frame: bool,
    pub(crate) layout_style_dirty: bool,
    pub(crate) scroll_offset: Point,
    /// Incremental visual shift applied by sticky positioning, relative to the
    /// parent's visual position. Zero for every non-sticky node.
    pub(crate) sticky_offset: Point,
    pub(crate) scroll_content_size: Size,
    /// Set by `Presence` while the subtree is playing its exit animation.
    /// Exiting nodes are skipped by hit testing, focus, and accessibility.
    pub(crate) presence_exiting: bool,
    /// Set by `Switch` keep-alive branches while the branch is inactive.
    /// Hidden nodes resolve to `display: none` and are skipped by layout,
    /// paint, hit testing, focus, and accessibility, while their owners,
    /// effects, editors, and scroll offsets stay alive.
    pub(crate) keep_alive_hidden: bool,
    /// Logical parent of a node mounted in a portal layer.
    pub(crate) logical_parent: Option<NodeId>,
    /// Portal identifier when this node is a portal placeholder.
    pub(crate) overlay: Option<OverlayId>,
}

impl Node {
    /// Returns the node identifier.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert_eq!(tree.node(root).unwrap().id(), root);
    /// ```
    pub fn id(&self) -> NodeId {
        self.id
    }

    /// Returns the parent node, or `None` for the root.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert_eq!(tree.node(root).unwrap().parent(), None);
    /// ```
    pub fn parent(&self) -> Option<NodeId> {
        self.parent
    }

    /// Returns the logical parent, falling back to the physical parent.
    ///
    /// Portal content keeps its placeholder as logical parent for events,
    /// focus, and context while its physical parent is the overlay layer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert_eq!(tree.node(root).unwrap().logical_parent(), None);
    /// ```
    pub fn logical_parent(&self) -> Option<NodeId> {
        self.logical_parent.or(self.parent)
    }

    /// Returns the overlay identifier when this node is a portal placeholder.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert!(tree.node(root).unwrap().overlay_id().is_none());
    /// ```
    pub fn overlay_id(&self) -> Option<OverlayId> {
        self.overlay
    }

    /// Returns child node identifiers in document order.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert!(tree.node(root).unwrap().children().is_empty());
    /// ```
    pub fn children(&self) -> &[NodeId] {
        &self.children
    }

    /// Returns the node payload.
    ///
    /// ```rust
    /// use rui_core::tree::{NodeKind, UiTree};
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert!(matches!(tree.node(root).unwrap().kind(), NodeKind::Element { .. }));
    /// ```
    pub fn kind(&self) -> &NodeKind {
        &self.kind
    }

    /// Returns the classes applied to this node.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert!(tree.node(root).unwrap().classes().is_empty());
    /// ```
    pub fn classes(&self) -> Vec<Class> {
        self.classes
            .iter()
            .filter_map(ClassBinding::resolved)
            .collect()
    }

    /// Returns the inline style attached to this node.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert!(tree.node(root).unwrap().inline_style().decls().is_empty());
    /// ```
    pub fn inline_style(&self) -> &InlineStyle {
        &self.inline_style
    }

    /// Returns the attributes set on this node.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div().attr("data-state", "open"));
    /// assert_eq!(tree.node(root).unwrap().attributes().len(), 1);
    /// ```
    pub fn attributes(&self) -> Vec<(Cow<'static, str>, Cow<'static, str>)> {
        self.attributes
            .iter()
            .filter_map(AttributeBinding::resolved)
            .collect()
    }

    /// Returns the explicit accessibility role, if set.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert!(tree.node(root).unwrap().role().is_none());
    /// ```
    pub fn role(&self) -> Option<AccessRole> {
        self.role
    }

    /// Returns the accessible label, if set.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div().label("Panel"));
    /// assert_eq!(tree.node(root).unwrap().label().as_deref(), Some("Panel"));
    /// ```
    pub fn label(&self) -> Option<String> {
        self.label.as_ref().map(Prop::get)
    }

    /// Returns the test identifier, if set.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div().test_id("root"));
    /// assert_eq!(tree.node(root).unwrap().test_id(), Some("root"));
    /// ```
    pub fn test_id(&self) -> Option<&str> {
        self.test_id.as_deref()
    }

    /// Returns the shared-element identifier set with `layout_id`.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div().layout_id("cover"));
    /// assert_eq!(tree.node(root).unwrap().layout_id(), Some("cover"));
    /// ```
    pub fn layout_id(&self) -> Option<&str> {
        self.layout_id.as_deref()
    }

    /// Returns the source location attached by `view!`.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert!(tree.node(root).unwrap().source_location().is_none());
    /// ```
    pub fn source_location(&self) -> Option<SourceLocation> {
        self.source_location
    }

    /// Returns the component name when this node is a component scope.
    ///
    /// Component scopes are the fragment nodes mounted by [`crate::view::component`]
    /// and carry the name and source location inspection shows.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert_eq!(tree.node(root).unwrap().component_name(), None);
    /// ```
    pub fn component_name(&self) -> Option<&'static str> {
        self.component_name
    }

    /// Returns the last computed style, or the default before the first frame.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert_eq!(tree.node(root).unwrap().computed_style(), &rui_style::ComputedStyle::default());
    /// ```
    pub fn computed_style(&self) -> &ComputedStyle {
        &self.computed_style
    }

    /// Returns the text editor attached to this node, if any.
    ///
    /// Editors are attached with [`UiTree::set_editor`] by primitives such as
    /// text inputs; the frame pipeline paints and measures editor nodes from
    /// the shared handle.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert!(tree.node(root).unwrap().editor().is_none());
    /// ```
    pub fn editor(&self) -> Option<EditorHandle> {
        self.editor.clone()
    }

    /// Returns whether this node is an element-like node that can receive an
    /// `as_child` patch or interactive attributes (elements, images, and SVGs).
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{div, text};
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert!(tree.node(root).unwrap().is_element());
    /// let text_root = tree.mount_view(text("hi"));
    /// assert!(!tree.node(text_root).unwrap().is_element());
    /// ```
    pub fn is_element(&self) -> bool {
        matches!(
            self.kind,
            NodeKind::Element { .. }
                | NodeKind::RichText
                | NodeKind::Image { .. }
                | NodeKind::Svg { .. }
                | NodeKind::Canvas(_)
                | NodeKind::Surface(_)
        )
    }

    /// Returns whether this node is a fragment.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::Children;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(Children::new());
    /// assert!(tree.node(root).unwrap().is_fragment());
    /// ```
    pub fn is_fragment(&self) -> bool {
        matches!(self.kind, NodeKind::Fragment)
    }

    /// Returns the dirty flags currently set on this node.
    ///
    /// Flags are accumulated by reactive bindings, tree updates, and the frame
    /// pipeline, and are cleared stage by stage during [`UiTree::frame`].
    ///
    /// ```rust
    /// use rui_core::tree::{DirtyFlags, UiTree};
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert!(tree.node(root).unwrap().dirty_flags().contains(DirtyFlags::STYLE));
    /// ```
    pub fn dirty_flags(&self) -> DirtyFlags {
        self.dirty
    }

    /// Returns the node bounds in window logical pixels from the last frame.
    ///
    /// Before the first frame the bounds are zero.
    ///
    /// ```rust
    /// use rui_core::geom::Rect;
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert_eq!(tree.node(root).unwrap().bounds(), Rect::ZERO);
    /// ```
    pub fn bounds(&self) -> Rect {
        self.bounds
    }

    /// Returns the current scroll offset of this node in logical pixels.
    ///
    /// ```rust
    /// use rui_core::geom::Point;
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert_eq!(tree.node(root).unwrap().scroll_offset(), Point::ZERO);
    /// ```
    pub fn scroll_offset(&self) -> Point {
        self.scroll_offset
    }

    pub(crate) fn attribute(&self, name: &str) -> Option<Cow<'static, str>> {
        self.attributes
            .iter()
            .rev()
            .find(|binding| binding.name.as_ref() == name)
            .and_then(|binding| binding.resolved().map(|(_, value)| value))
    }

    pub(crate) fn is_disabled(&self) -> bool {
        self.attribute("disabled").is_some_and(|v| v != "false")
            || self.attribute("aria-disabled").is_some_and(|v| v == "true")
    }

    pub(crate) fn resolved_role(&self) -> AccessRole {
        self.role
            .or_else(|| self.attribute("role").and_then(|v| role_from_name(&v)))
            .or(self.role_fallback)
            .unwrap_or(match &self.kind {
                NodeKind::Text { .. } => AccessRole::StaticText,
                NodeKind::RichText => AccessRole::Paragraph,
                NodeKind::Image { .. } => AccessRole::Image,
                _ => AccessRole::Generic,
            })
    }

    pub(crate) fn is_focusable(&self) -> bool {
        if self.is_fragment() || self.is_disabled() || self.computed_style.display == Display::None
        {
            return false;
        }
        if self.attribute("tabindex").is_some() || self.attribute("contenteditable").is_some() {
            return true;
        }
        if matches!(
            self.resolved_role(),
            AccessRole::Button
                | AccessRole::Checkbox
                | AccessRole::Radio
                | AccessRole::Switch
                | AccessRole::Slider
                | AccessRole::TextInput
                | AccessRole::MultilineTextInput
                | AccessRole::Link
                | AccessRole::MenuItem
                | AccessRole::MenuItemCheckbox
                | AccessRole::MenuItemRadio
                | AccessRole::Tab
                | AccessRole::ComboBox
                | AccessRole::Option
                | AccessRole::Splitter
                | AccessRole::TreeItem
        ) {
            return true;
        }
        // Capture handlers watch the events of descendants. They do not make
        // the element a control, so they add no tab stop.
        self.handlers.iter().any(|(event, _)| {
            matches!(
                event,
                Event::Press | Event::Click | Event::KeyDown | Event::TextInput
            )
        })
    }

    pub(crate) fn tab_index(&self) -> Option<i32> {
        if let Some(value) = self.attribute("tabindex") {
            return value.parse::<i32>().ok();
        }
        if self.is_focusable() { Some(0) } else { None }
    }
}

/// Accumulated visual offsets of a node's ancestors.
///
/// Layout bounds are stored without scroll or sticky shifts. Descending the
/// tree carries the scroll offsets and incremental sticky offsets of the
/// ancestors, so every place that maps layout bounds to visual positions uses
/// the same formula.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct VisualAccum {
    /// Sum of the scroll offsets of all ancestors.
    pub(crate) scroll: Point,
    /// Sum of the sticky offsets of all ancestors.
    pub(crate) sticky: Point,
    /// Sum of the layout motion deltas of all ancestors. Walks that have tree
    /// access add each ancestor's delta after descending past it; walks in
    /// layout space (scroll requests, published bounds) leave it zero.
    pub(crate) motion: Point,
}

impl VisualAccum {
    /// Visual origin of `node` given its ancestors' offsets. Includes the
    /// node's own sticky shift, but not its own layout motion delta, which
    /// the walk applies separately.
    pub(crate) fn origin(&self, node: &Node) -> Point {
        Point::new(
            node.bounds.origin.x - self.scroll.x
                + self.sticky.x
                + self.motion.x
                + node.sticky_offset.x,
            node.bounds.origin.y - self.scroll.y
                + self.sticky.y
                + self.motion.y
                + node.sticky_offset.y,
        )
    }

    /// Visual border box of `node` given its ancestors' offsets.
    pub(crate) fn rect(&self, node: &Node) -> Rect {
        Rect::from_origin_size(self.origin(node), node.bounds.size)
    }

    /// Offsets carried by the children of `node`. The node's own layout
    /// motion delta is added by the walk, which has tree access.
    pub(crate) fn descend(&self, node: &Node) -> Self {
        Self {
            scroll: Point::new(
                self.scroll.x + node.scroll_offset.x,
                self.scroll.y + node.scroll_offset.y,
            ),
            sticky: Point::new(
                self.sticky.x + node.sticky_offset.x,
                self.sticky.y + node.sticky_offset.y,
            ),
            motion: self.motion,
        }
    }
}

/// Geometry carried down the single sticky-positioning pass.
#[derive(Clone, Copy, Default)]
struct StickyContext {
    /// Scroll and sticky offsets accumulated from ancestors.
    accum: VisualAccum,
    /// Visual padding box of the nearest horizontal scroll container.
    container_x: Option<Rect>,
    /// Visual padding box of the nearest vertical scroll container.
    container_y: Option<Rect>,
    /// Visual content box of the structural parent, used as containing block.
    containing_block: Option<Rect>,
}

/// Clamps a sticky shift so the node's margin box stays inside the containing
/// block without ever moving the node against its sticky direction: a positive
/// shift stays positive and a negative shift stays negative.
/// Returns whether a condition tree contains the `exit:` variant, including
/// stacked prefixes such as `dark:exit:`.
fn condition_has_exiting(condition: &Condition) -> bool {
    match condition {
        Condition::Exiting => true,
        Condition::All(conditions) => conditions.iter().any(condition_has_exiting),
        _ => false,
    }
}

fn clamp_sticky_shift(shift: f32, origin: f32, min: f32, max: f32) -> f32 {
    if shift > 0.0 {
        shift.min((max - origin).max(0.0))
    } else if shift < 0.0 {
        shift.max((min - origin).min(0.0))
    } else {
        0.0
    }
}

/// Visual origin of a node relative to `parent_origin`, where `parent_origin`
/// is the parent's layout origin plus its scroll offset (plus the root offset
/// for top-level nodes). Includes the node's own sticky shift.
pub(crate) fn visual_offset_from_parent_origin(node: &Node, parent_origin: Point) -> Point {
    Point::new(
        node.bounds.origin.x + node.sticky_offset.x - parent_origin.x,
        node.bounds.origin.y + node.sticky_offset.y - parent_origin.y,
    )
}

/// Box outside of which a hit test of a node cannot find anything, as
/// `[left, top, right, bottom]` in the space the node is tested in.
type HitExtent = [f32; 4];

/// Extent of a node that cannot be hit at all.
const EMPTY_HIT_EXTENT: HitExtent = [
    f32::INFINITY,
    f32::INFINITY,
    f32::NEG_INFINITY,
    f32::NEG_INFINITY,
];

/// Extent of a node whose reach is not worked out, such as a transformed one.
const UNBOUNDED_HIT_EXTENT: HitExtent = [
    f32::NEG_INFINITY,
    f32::NEG_INFINITY,
    f32::INFINITY,
    f32::INFINITY,
];

/// Slack around every extent, which absorbs the rounding between an extent
/// and the walk it prunes.
const HIT_EXTENT_SLACK: f32 = 1.0;

fn union_hit_extent(a: HitExtent, b: HitExtent) -> HitExtent {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// What hit tests found out while nothing they read changed.
#[derive(Debug, Default)]
struct HitCache {
    /// `hit_revision` and `structure_revision` the entries belong to.
    state: (u64, u64),
    /// The last tested point and its target. A scroll at the resting pointer
    /// and the hover refresh after a frame ask for the same point again.
    last: Option<(Point, Option<NodeId>)>,
    /// Walks made in this state.
    walks: u32,
    /// Extents of all nodes, built before the third walk of a state: a
    /// pointer moving over a resting tree then skips every subtree it cannot
    /// reach. A tree that changes with every frame is tested twice per state
    /// at most, after the frame and for the next event, and never pays for
    /// extents it would use once.
    extents: Option<FastMap<NodeId, HitExtent>>,
}

/// Returns whether two styles differ in a field that hit testing reads.
pub(crate) fn hit_test_style_changed(old: &ComputedStyle, new: &ComputedStyle) -> bool {
    old.display != new.display
        || old.pointer_events != new.pointer_events
        || old.z_index != new.z_index
        || old.position != new.position
        || old.overflow_x != new.overflow_x
        || old.overflow_y != new.overflow_y
        || old.transform != new.transform
        || old.border_top_left_radius != new.border_top_left_radius
        || old.border_top_right_radius != new.border_top_right_radius
        || old.border_bottom_right_radius != new.border_bottom_right_radius
        || old.border_bottom_left_radius != new.border_bottom_left_radius
}

/// Visual origin of a child relative to its containing node's local space.
pub(crate) fn child_visual_offset(parent: &Node, child: &Node) -> Point {
    visual_offset_from_parent_origin(
        child,
        Point::new(
            parent.bounds.origin.x + parent.scroll_offset.x,
            parent.bounds.origin.y + parent.scroll_offset.y,
        ),
    )
}

/// Visual origin of a root node (no ancestors, but it may itself be sticky).
pub(crate) fn root_visual_offset(node: &Node) -> Point {
    visual_offset_from_parent_origin(node, Point::ZERO)
}

/// Returns whether any child of the sibling list is sticky; sticky lists
/// move positioned children after static siblings at the same z-index.
fn has_sticky_child(tree: &UiTree, children: &[NodeId]) -> bool {
    children.iter().any(|child| {
        tree.node(*child)
            .is_some_and(|node| node.computed_style.position == Position::Sticky)
    })
}

/// Sort key of a child in paint and hit-test order.
fn paint_order_key(tree: &UiTree, child: NodeId, has_sticky: bool) -> (i32, u8) {
    tree.node(child).map_or((0, 0), |node| {
        let rank = u8::from(has_sticky && node.computed_style.position != Position::Static);
        (node.computed_style.z_index, rank)
    })
}

/// Returns whether sorting `children` with [`sort_paint_order`] would change
/// their order. Sibling lists where no child has a z-order effect over the
/// others keep their document order and can skip the sort.
fn paint_order_changes(tree: &UiTree, children: &[NodeId]) -> bool {
    let has_sticky = has_sticky_child(tree, children);
    let mut keys = children
        .iter()
        .map(|child| paint_order_key(tree, *child, has_sticky));
    let Some(first) = keys.next() else {
        return false;
    };
    keys.any(|key| key != first)
}

/// Sorts a sibling list into paint and hit-test order.
///
/// `z-index` remains the primary key and the sort is stable, so document order
/// breaks ties. When the list contains a sticky child, positioned children
/// (`relative`, `absolute`, `fixed`, `sticky`) move after static siblings at
/// the same z-index while keeping their relative document order. Sibling lists
/// without a sticky child keep the existing z-index-only order unchanged.
pub(crate) fn sort_paint_order(tree: &UiTree, children: &mut [NodeId]) {
    let has_sticky = has_sticky_child(tree, children);
    children.sort_by_key(|child| paint_order_key(tree, *child, has_sticky));
}

/// Dirty categories reported to a tree when a node changes.
///
/// Flags combine with `BitOr` or [`DirtyFlags::union`] and are tested with
/// [`DirtyFlags::contains`].
///
/// # Example
///
/// ```rust
/// use rui_core::tree::DirtyFlags;
///
/// let flags = DirtyFlags::STYLE | DirtyFlags::LAYOUT;
/// assert!(flags.contains(DirtyFlags::STYLE));
/// assert!(!flags.contains(DirtyFlags::PAINT));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DirtyFlags(u8);

impl DirtyFlags {
    /// No dirty category.
    ///
    /// ```rust
    /// use rui_core::tree::DirtyFlags;
    ///
    /// assert!(DirtyFlags::NONE.is_empty());
    /// ```
    pub const NONE: Self = Self(0);

    /// Computed style must be recomputed.
    ///
    /// ```rust
    /// use rui_core::tree::DirtyFlags;
    ///
    /// assert!(DirtyFlags::STYLE.contains(DirtyFlags::STYLE));
    /// ```
    pub const STYLE: Self = Self(1 << 0);

    /// Layout must be recomputed.
    ///
    /// ```rust
    /// use rui_core::tree::DirtyFlags;
    ///
    /// assert!(DirtyFlags::LAYOUT.contains(DirtyFlags::LAYOUT));
    /// ```
    pub const LAYOUT: Self = Self(1 << 1);

    /// Paint output must be regenerated.
    ///
    /// ```rust
    /// use rui_core::tree::DirtyFlags;
    ///
    /// assert!(DirtyFlags::PAINT.contains(DirtyFlags::PAINT));
    /// ```
    pub const PAINT: Self = Self(1 << 2);

    /// Accessibility tree must be updated.
    ///
    /// ```rust
    /// use rui_core::tree::DirtyFlags;
    ///
    /// assert!(DirtyFlags::ACCESS.contains(DirtyFlags::ACCESS));
    /// ```
    pub const ACCESS: Self = Self(1 << 3);

    /// The child list changed.
    ///
    /// ```rust
    /// use rui_core::tree::DirtyFlags;
    ///
    /// assert!(DirtyFlags::CHILDREN.contains(DirtyFlags::CHILDREN));
    /// ```
    pub const CHILDREN: Self = Self(1 << 4);

    /// Returns the union of two flag sets.
    ///
    /// ```rust
    /// use rui_core::tree::DirtyFlags;
    ///
    /// let flags = DirtyFlags::STYLE.union(DirtyFlags::PAINT);
    /// assert!(flags.contains(DirtyFlags::PAINT));
    /// ```
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns whether all flags in `other` are set.
    ///
    /// ```rust
    /// use rui_core::tree::DirtyFlags;
    ///
    /// assert!((DirtyFlags::STYLE | DirtyFlags::LAYOUT).contains(DirtyFlags::STYLE));
    /// ```
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Returns whether no flag is set.
    ///
    /// ```rust
    /// use rui_core::tree::DirtyFlags;
    ///
    /// assert!(DirtyFlags::NONE.is_empty());
    /// ```
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub(crate) const fn difference(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub(crate) const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}

impl BitOr for DirtyFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

/// Reactive version of the published bounds snapshot.
///
/// Every tree provides this as a context (read it with
/// [`use_context`](crate::reactive::use_context)). The version increments
/// whenever the frame pipeline republishes bounds and document order, which
/// happens on layout, scroll, and structure changes. Composite widgets read
/// it to recompute document-order dependent state, such as the tab stop of a
/// roving group, when positions move without any other signal changing.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
///
/// let tree = UiTree::new();
/// let version = tree.handle().bounds_version();
/// assert_eq!(version.get(), 0);
/// ```
#[derive(Clone, Copy)]
pub struct BoundsVersion(
    /// The version signal, incremented on every bounds republish.
    pub crate::reactive::Signal<u64>,
);

/// Cloneable handle for changing the tree from effects, callbacks, or node refs.
///
/// The handle holds a weak reference to the tree's shared request queue so it can
/// be stored in closures without keeping the tree alive. Requests are applied at
/// the beginning of the next [`UiTree::frame`].
///
/// # Example
///
/// ```rust
/// use rui_core::tree::{DirtyFlags, UiTree};
/// use rui_core::view::div;
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(div());
/// let handle = tree.handle();
/// handle.invalidate(root, DirtyFlags::LAYOUT);
/// handle.request_focus(root, true);
/// handle.request_frame();
/// ```
#[derive(Clone, Debug, Default)]
pub struct TreeHandle {
    pub(crate) shared: Weak<RefCell<TreeShared>>,
}

impl TreeHandle {
    /// Marks a node as dirty for the given categories.
    ///
    /// ```rust
    /// use rui_core::tree::{DirtyFlags, UiTree};
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// tree.handle().invalidate(root, DirtyFlags::PAINT);
    /// ```
    pub fn invalidate(&self, node: NodeId, flags: DirtyFlags) {
        if let Some(shared) = self.shared.upgrade() {
            notify_request(&shared, |state| state.invalidations.push((node, flags)));
        }
    }

    /// Requests focus for a node; `visible` controls the keyboard focus ring hint.
    ///
    /// The request is applied at the next frame or at the end of
    /// [`UiTree::handle_event`] and dispatches `Focus`/`Blur` handlers like any
    /// other focus change.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// tree.handle().request_focus(root, true);
    /// ```
    pub fn request_focus(&self, node: NodeId, visible: bool) {
        if let Some(shared) = self.shared.upgrade() {
            notify_request(&shared, |state| {
                state
                    .focus_requests
                    .push(FocusRequest::Focus(node, Some(visible)));
            });
        }
    }

    /// Requests focus for a node and derives the focus ring from the last
    /// input, as browsers do for `element.focus()`.
    ///
    /// Unlike [`TreeHandle::request_focus`], the caller does not choose
    /// whether the focus ring is visible: the ring follows the modality of
    /// the last input (keyboard shows it, pointer hides it). The request is
    /// applied at the next frame or at the end of [`UiTree::handle_event`]
    /// and dispatches `Focus`/`Blur` handlers like any other focus change.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// tree.handle().request_programmatic_focus(root);
    /// ```
    pub fn request_programmatic_focus(&self, node: NodeId) {
        if let Some(shared) = self.shared.upgrade() {
            notify_request(&shared, |state| {
                state.focus_requests.push(FocusRequest::Focus(node, None));
            });
        }
    }

    /// Requests that keyboard focus is cleared on the next frame.
    ///
    /// The request dispatches `Blur` through the regular focus change path.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// tree.handle().blur();
    /// ```
    pub fn blur(&self) {
        if let Some(shared) = self.shared.upgrade() {
            notify_request(&shared, |state| {
                state.focus_requests.push(FocusRequest::Blur);
            });
        }
    }

    /// Schedules a one-shot callback on the tree clock at an absolute deadline.
    ///
    /// The callback runs at the start of the first frame whose timestamp is at
    /// or after `deadline`. Pending timers are reported through
    /// [`FrameOutput::next_wakeup`](crate::FrameOutput::next_wakeup) and do not
    /// mark the tree as needing a frame before they are due.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::events::TimerId;
    /// use rui_core::tree::UiTree;
    /// use std::time::{Duration, Instant};
    ///
    /// let tree = UiTree::new();
    /// let id: TimerId = tree.handle().schedule_at(Instant::now() + Duration::from_millis(10), || {});
    /// tree.handle().cancel_timer(id);
    /// ```
    pub fn schedule_at(&self, deadline: Instant, callback: impl FnOnce() + 'static) -> TimerId {
        let id = TimerId::next();
        if let Some(shared) = self.shared.upgrade() {
            shared.borrow_mut().timers.push(ScheduledTimer {
                id,
                deadline,
                callback: Some(Box::new(callback)),
            });
        }
        id
    }

    /// Cancels a pending timer scheduled with [`TreeHandle::schedule_at`].
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use std::time::{Duration, Instant};
    ///
    /// let tree = UiTree::new();
    /// let id = tree.handle().schedule_at(Instant::now() + Duration::from_millis(10), || {});
    /// tree.handle().cancel_timer(id);
    /// ```
    pub fn cancel_timer(&self, id: TimerId) {
        if let Some(shared) = self.shared.upgrade() {
            shared.borrow_mut().timers.retain(|timer| timer.id != id);
        }
    }

    /// Returns the most recent timestamp seen by the tree clock, from a frame
    /// or a dispatched event, falling back to [`Instant::now`] before the first
    /// frame or event.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// let _now = tree.handle().now();
    /// ```
    pub fn now(&self) -> Instant {
        self.shared
            .upgrade()
            .and_then(|shared| shared.borrow().clock)
            .unwrap_or_else(Instant::now)
    }

    /// Requests that the node is scrolled into view.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// tree.handle().scroll_into_view(root);
    /// ```
    pub fn scroll_into_view(&self, node: NodeId) {
        if let Some(shared) = self.shared.upgrade() {
            notify_request(&shared, |state| state.scroll_requests.push(node));
        }
    }

    /// Returns a reactive signal tracking the scroll metrics of a node.
    /// The signal is created lazily in the tree owner (so it outlives
    /// individual consumers) and updated after each layout pass when the
    /// metrics actually change. It is released after the node is removed and
    /// no effect or memo observes it any more; read a handle that may outlive
    /// the node with [`Signal::try_get`](crate::reactive::Signal::try_get).
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// let metrics = tree.handle().scroll_metrics(root);
    /// let _ = metrics.get();
    /// ```
    pub fn scroll_metrics(
        &self,
        node: NodeId,
    ) -> crate::reactive::Signal<crate::scroll::ScrollMetrics> {
        let Some(shared) = self.shared.upgrade() else {
            return crate::reactive::signal(crate::scroll::ScrollMetrics::default());
        };
        let mut state = shared.borrow_mut();
        if let Some(sig) = state.scroll_metrics_signals.get(&node) {
            return *sig;
        }
        // Initialize with zero metrics; the next frame publishes real values.
        let initial = crate::scroll::ScrollMetrics::default();
        let sig = match &state.owner {
            Some(owner) => owner.with(|| crate::reactive::signal(initial)),
            None => crate::reactive::signal(initial),
        };
        state.scroll_metrics_signals.insert(node, sig);
        sig
    }

    /// Returns a reactive signal tracking the border-box size of a node,
    /// updated after each layout pass. Equivalent to a ResizeObserver.
    /// It lives as long as the signal of [`TreeHandle::scroll_metrics`].
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// let size = tree.handle().size_signal(root);
    /// let _ = size.get();
    /// ```
    pub fn size_signal(&self, node: NodeId) -> crate::reactive::Signal<Size> {
        let Some(shared) = self.shared.upgrade() else {
            return crate::reactive::signal(Size::ZERO);
        };
        let mut state = shared.borrow_mut();
        if let Some(sig) = state.size_signals.get(&node) {
            return *sig;
        }
        // Initialize with the current published bounds size, if available.
        let initial = state
            .boxes
            .get(&node)
            .map(|boxes| boxes.bounds.size)
            .unwrap_or(Size::ZERO);
        let sig = match &state.owner {
            Some(owner) => owner.with(|| crate::reactive::signal(initial)),
            None => crate::reactive::signal(initial),
        };
        state.size_signals.insert(node, sig);
        sig
    }

    /// Returns a reactive signal with the currently focused node, updated when
    /// focus moves to a different node or clears. The signal is created lazily
    /// in the tree owner and outlives individual consumers.
    ///
    /// Use this together with [`TreeHandle::is_focused_within`] to protect a
    /// subtree that may gain focusable descendants later.
    ///
    /// ```rust
    /// use rui_core::events::{InputEvent, Modifiers};
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// let focused = tree.handle().focused_node();
    /// assert_eq!(focused.get(), None);
    /// tree.handle().request_focus(root, false);
    /// tree.handle_event(InputEvent::ModifiersChanged(Modifiers::NONE));
    /// assert_eq!(focused.get(), Some(root));
    /// ```
    pub fn focused_node(&self) -> crate::reactive::Signal<Option<NodeId>> {
        let Some(shared) = self.shared.upgrade() else {
            return crate::reactive::signal(None);
        };
        let mut state = shared.borrow_mut();
        if let Some(sig) = state.focused_node_signal {
            return sig;
        }
        let initial = state.focused_ancestors.first().copied();
        let sig = match &state.owner {
            Some(owner) => owner.with(|| crate::reactive::signal(initial)),
            None => crate::reactive::signal(initial),
        };
        state.focused_node_signal = Some(sig);
        sig
    }

    /// Returns a reactive signal tracking the effective color scheme, created
    /// lazily in the tree owner. The signal updates when the scheme changes
    /// through a platform report or an override via
    /// [`TreeHandle::set_color_scheme`].
    ///
    /// ```rust
    /// use rui_core::tree::{ColorScheme, UiTree};
    ///
    /// let tree = UiTree::new();
    /// let scheme = tree.handle().color_scheme();
    /// assert_eq!(scheme.get(), ColorScheme::Light);
    /// ```
    pub fn color_scheme(&self) -> crate::reactive::Signal<ColorScheme> {
        match self.shared.upgrade() {
            Some(shared) => color_scheme_signal(&shared),
            None => crate::reactive::signal(ColorScheme::Light),
        }
    }

    /// Queues a color scheme override, applied at the next frame or at the
    /// end of [`UiTree::handle_event`]. `None` follows the platform report
    /// again. When the effective scheme changes, all styles are marked dirty
    /// so `dark:` variants re-resolve.
    ///
    /// ```rust
    /// use rui_core::tree::{ColorScheme, UiTree};
    ///
    /// let tree = UiTree::new();
    /// let handle = tree.handle();
    /// handle.set_color_scheme(Some(ColorScheme::Dark));
    /// ```
    pub fn set_color_scheme(&self, scheme: Option<ColorScheme>) {
        if let Some(shared) = self.shared.upgrade() {
            notify_request(&shared, |state| {
                state.color_scheme_requests.push(scheme);
            });
        }
    }

    /// Returns a reactive signal tracking whether the window is maximized.
    ///
    /// The signal is created lazily in the tree owner and updated by the app
    /// runner from the platform's window state or by
    /// [`UiTree::set_window_maximized`].
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// assert!(!tree.handle().window_maximized().get());
    /// ```
    pub fn window_maximized(&self) -> crate::reactive::Signal<bool> {
        match self.shared.upgrade() {
            Some(shared) => window_maximized_signal(&shared),
            None => crate::reactive::signal(false),
        }
    }

    /// Returns a reactive signal tracking whether the window has the keyboard
    /// focus.
    ///
    /// The signal follows [`WindowEvent::Focused`] events and starts as
    /// `true`. Apps use it to reload data that may have changed while the user
    /// was elsewhere, or to save before they leave.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// assert!(tree.handle().window_focused().get());
    /// ```
    pub fn window_focused(&self) -> crate::reactive::Signal<bool> {
        match self.shared.upgrade() {
            Some(shared) => window_focused_signal(&shared),
            None => crate::reactive::signal(true),
        }
    }

    /// Validates a URL and queues [`WindowCommand::OpenUrl`] for the app runner.
    ///
    /// The URL is validated immediately with [`validate_open_url`]; an invalid
    /// URL returns the error and queues nothing. The queued command wakes the
    /// app runner so it is flushed to [`Platform::open_url`](crate::traits::Platform::open_url)
    /// even without an event.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::traits::{UrlError, WindowCommand};
    ///
    /// let mut tree = UiTree::new();
    /// let handle = tree.handle();
    /// assert_eq!(
    ///     handle.open_url("file:///etc/passwd"),
    ///     Err(UrlError::UnsupportedScheme(String::from("file")))
    /// );
    /// handle.open_url("https://example.com").unwrap();
    /// assert_eq!(
    ///     tree.take_window_commands(),
    ///     vec![WindowCommand::OpenUrl(String::from("https://example.com"))]
    /// );
    /// ```
    pub fn open_url(&self, url: &str) -> Result<(), UrlError> {
        validate_open_url(url)?;
        if let Some(shared) = self.shared.upgrade() {
            let url = url.to_owned();
            notify_request(&shared, |state| {
                state
                    .window_command_requests
                    .push(WindowCommand::OpenUrl(url));
            });
        }
        Ok(())
    }

    /// Returns whether the currently focused node is `root` or one of its
    /// descendants.
    ///
    /// Together with [`TreeHandle::focused_node`] this tracks focus anywhere in
    /// a subtree, including controls mounted after the subtree first appeared.
    /// The ancestor walk follows logical parents (`logical_parent`, then the
    /// physical parent), consistent with hit testing and event bubbling: focus
    /// in content mounted by a `Portal` counts as focused within its logical
    /// trigger environment in the main tree, not within the physical overlay
    /// layer or overlay root.
    ///
    /// ```rust
    /// use rui_core::events::{InputEvent, Modifiers};
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert!(!tree.handle().is_focused_within(root));
    /// tree.handle().request_focus(root, false);
    /// tree.handle_event(InputEvent::ModifiersChanged(Modifiers::NONE));
    /// assert!(tree.handle().is_focused_within(root));
    /// ```
    pub fn is_focused_within(&self, root: NodeId) -> bool {
        self.shared
            .upgrade()
            .is_some_and(|shared| shared.borrow().focused_ancestors.contains(&root))
    }

    /// Returns whether the current focus shows a focus ring, like the
    /// `focus-visible:` variant.
    ///
    /// Keyboard focus is visible and pointer focus is not. Focus restored after
    /// an overlay closes or the window regains focus keeps the visibility it
    /// had before. Returns `false` when nothing is focused.
    ///
    /// ```rust
    /// use rui_core::events::{InputEvent, Modifiers};
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert!(!tree.handle().is_focus_visible());
    /// tree.handle().request_focus(root, true);
    /// tree.handle_event(InputEvent::ModifiersChanged(Modifiers::NONE));
    /// assert!(tree.handle().is_focus_visible());
    /// ```
    pub fn is_focus_visible(&self) -> bool {
        self.shared
            .upgrade()
            .is_some_and(|shared| shared.borrow().focus_visible)
    }

    /// Requests that a node's scroll offset be set to `offset`, clamped to
    /// the scrollable range when applied. The request is processed at the
    /// next frame or at the end of `handle_event`.
    ///
    /// ```rust
    /// use rui_core::geom::Point;
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// tree.handle().scroll_to(root, Point::new(0.0, 100.0));
    /// ```
    pub fn scroll_to(&self, node: NodeId, offset: Point) {
        if let Some(shared) = self.shared.upgrade() {
            notify_request(&shared, |state| {
                state.scroll_to_requests.push((node, offset));
            });
        }
    }

    /// Returns whether scrolling is currently locked tree-wide.
    ///
    /// While locked, wheel, keyboard, and drag-induced scrolling are
    /// suppressed. Programmatic [`TreeHandle::scroll_to`] requests are still
    /// applied; callers such as scrollbar thumbs must check this themselves.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let mut tree = UiTree::new();
    /// assert!(!tree.handle().is_scroll_locked());
    /// tree.lock_scroll();
    /// assert!(tree.handle().is_scroll_locked());
    /// tree.unlock_scroll();
    /// assert!(!tree.handle().is_scroll_locked());
    /// ```
    pub fn is_scroll_locked(&self) -> bool {
        self.shared
            .upgrade()
            .map(|shared| shared.borrow().scroll_lock_count > 0)
            .unwrap_or(false)
    }

    /// Returns how many times the frame pipeline has published the bounds
    /// snapshot. Pure paint changes such as a colour change do not republish.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// assert_eq!(tree.handle().bounds_publish_count(), 0);
    /// ```
    pub fn bounds_publish_count(&self) -> u64 {
        self.shared
            .upgrade()
            .map(|shared| shared.borrow().bounds_publish_count)
            .unwrap_or(0)
    }

    /// Returns the reactive version of the published bounds snapshot.
    ///
    /// The signal increments whenever the frame pipeline republishes bounds
    /// and document order (layout, scroll, or structure changes). It is the
    /// same signal the tree provides as the [`BoundsVersion`] context.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// let version = tree.handle().bounds_version();
    /// assert_eq!(version.get(), 0);
    /// ```
    pub fn bounds_version(&self) -> crate::reactive::Signal<u64> {
        self.shared
            .upgrade()
            .and_then(|shared| shared.borrow().bounds_version_signal)
            .unwrap_or_else(|| crate::reactive::signal(0))
    }

    /// Returns how many nodes the paint phase has rebuilt without a paint
    /// cache hit, accumulated over all frames.
    ///
    /// Nodes served from the paint cache and nodes culled outside a clip do
    /// not count. Tests use the per-frame delta as a diagnostic for repaint
    /// scope.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// assert_eq!(tree.handle().painted_node_count(), 0);
    /// ```
    pub fn painted_node_count(&self) -> u64 {
        self.shared
            .upgrade()
            .map(|shared| shared.borrow().painted_node_count)
            .unwrap_or(0)
    }

    /// Returns how many local paint-bounds evaluations the paint phase has
    /// performed, accumulated over all frames.
    ///
    /// A frame computes the bounds of each visited node at most once, so the
    /// per-frame delta on an unchanged tree is bounded by its node count.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// assert_eq!(tree.handle().paint_bounds_count(), 0);
    /// ```
    pub fn paint_bounds_count(&self) -> u64 {
        self.shared
            .upgrade()
            .map(|shared| shared.borrow().paint_bounds_count)
            .unwrap_or(0)
    }

    /// Returns the content box of a node in window coordinates from the last
    /// frame: its visual bounds inset by border and padding. Returns `None`
    /// before the first frame has laid out the node.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert_eq!(tree.handle().content_box(root), None);
    /// ```
    pub fn content_box(&self, node: NodeId) -> Option<Rect> {
        let shared = self.shared.upgrade()?;
        shared.borrow().boxes.get(&node).map(|boxes| boxes.content)
    }

    /// Returns the padding box of a node in window coordinates from the last
    /// frame: its visual bounds inset by border only. This is the containing
    /// block for absolutely positioned children. Returns `None` before the
    /// first frame has laid out the node.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert_eq!(tree.handle().padding_box(root), None);
    /// ```
    pub fn padding_box(&self, node: NodeId) -> Option<Rect> {
        let shared = self.shared.upgrade()?;
        shared.borrow().boxes.get(&node).map(|boxes| boxes.padding)
    }

    /// Returns the node that currently holds pointer capture, if any.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// assert_eq!(tree.handle().pointer_capture(), None);
    /// ```
    pub fn pointer_capture(&self) -> Option<NodeId> {
        self.shared
            .upgrade()
            .and_then(|shared| shared.borrow().pointer_capture)
    }

    /// Returns the bounds of a node in window coordinates from the last frame.
    ///
    /// The bounds are layout-based plus scroll and sticky offsets and exclude
    /// transforms; primitives such as the slider do their pointer math on
    /// them. See [`UiTree::visual_bounds`] for the painted box including
    /// transforms.
    ///
    /// Returns `None` before the first frame has laid out the node.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert_eq!(tree.handle().bounds(root), None);
    /// ```
    pub fn bounds(&self, node: NodeId) -> Option<Rect> {
        let shared = self.shared.upgrade()?;
        shared.borrow().boxes.get(&node).map(|boxes| boxes.bounds)
    }

    /// Returns the window position of an editor node's layout origin.
    ///
    /// Editor layout coordinates (caret rects, selection rects, hit tests) map
    /// into the window through this origin: the node's content origin minus the
    /// editor's current scroll offset, composed with the ancestor transforms.
    /// Returns `None` before the first frame that painted the node.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert_eq!(tree.handle().editor_layout_origin(root), None);
    /// ```
    pub fn editor_layout_origin(&self, node: NodeId) -> Option<Point> {
        Some(
            self.editor_layout_map(node)?
                .inverse()?
                .transform_point(Point::ZERO),
        )
    }

    /// Returns the affine map from window points to the editor layout
    /// coordinates of `node`, including the ancestor transforms and the
    /// editor's scroll offset. Pointer handlers map positions through this map
    /// so clicks and drags land on the right text even inside transformed
    /// ancestors. Returns `None` before the first frame that painted the node.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert_eq!(tree.handle().editor_layout_map(root), None);
    /// ```
    pub fn editor_layout_map(&self, node: NodeId) -> Option<Affine> {
        let shared = self.shared.upgrade()?;
        shared.borrow().layout_origins.get(&node).copied()
    }

    /// Compares the document order of two nodes within the same root.
    ///
    /// Returns `None` when either node is unknown or no frame has published
    /// the order yet, the same condition as [`TreeHandle::bounds`]. Indices
    /// restart per root, so only compare nodes of the same document root.
    pub(crate) fn document_order(&self, a: NodeId, b: NodeId) -> Option<std::cmp::Ordering> {
        let shared = self.shared.upgrade()?;
        let shared = shared.borrow();
        let a = shared.boxes.get(&a)?.order;
        let b = shared.boxes.get(&b)?.order;
        Some(a.cmp(&b))
    }

    /// Requests another frame from the event loop.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// tree.handle().request_frame();
    /// ```
    pub fn request_frame(&self) {
        if let Some(shared) = self.shared.upgrade() {
            notify_frame_request(&shared);
        }
    }

    pub(crate) fn queue_child_update(&self, node: NodeId, update: ChildUpdate) {
        if let Some(shared) = self.shared.upgrade() {
            notify_request(&shared, |state| state.child_updates.push((node, update)));
        }
    }
}

pub(crate) enum FocusRequest {
    /// Focus a node; `None` derives `focus-visible` from the last input.
    Focus(NodeId, Option<bool>),
    Blur,
}

pub(crate) type ChildUpdate = Box<dyn for<'a, 'b> FnOnce(&'a mut BuildCx<'b>)>;

/// One pending timer scheduled on the tree clock.
pub(crate) struct ScheduledTimer {
    pub(crate) id: TimerId,
    pub(crate) deadline: Instant,
    pub(crate) callback: Option<Box<dyn FnOnce()>>,
}

#[derive(Default)]
pub(crate) struct TreeShared {
    pub(crate) invalidations: Vec<(NodeId, DirtyFlags)>,
    pub(crate) timers: Vec<ScheduledTimer>,
    /// Most recent tree clock timestamp seen from a frame or event.
    pub(crate) clock: Option<Instant>,
    pub(crate) focus_requests: Vec<FocusRequest>,
    pub(crate) scroll_requests: Vec<NodeId>,
    pub(crate) scroll_to_requests: Vec<(NodeId, Point)>,
    pub(crate) child_updates: Vec<(NodeId, ChildUpdate)>,
    pub(crate) frame_requested: bool,
    /// Whether the pending frame request includes actual tree work rather
    /// than only a request to present the current state again.
    pub(crate) change_requested: bool,
    pub(crate) frame_notified: bool,
    /// Incremented by requests that change tree state, as opposed to bare
    /// frame requests. Timer callbacks compare it to detect real work.
    pub(crate) change_generation: u64,
    /// Incremented by every frame request; roots record the generation they
    /// were last framed at so a request stays pending until every root framed.
    pub(crate) frame_generation: u64,
    /// Generation recorded by `begin_frame`; requests made during the frame
    /// advance `frame_generation` past it and stay pending.
    pub(crate) frame_begin_generation: u64,
    pub(crate) frame_callback: Option<Rc<dyn Fn()>>,
    /// Boxes and document order per node, published by `publish_bounds`.
    pub(crate) boxes: FastMap<NodeId, PublishedBoxes>,
    /// Count of `publish_bounds` runs, exposed for diagnostics and tests.
    pub(crate) bounds_publish_count: u64,
    /// Reactive mirror of `bounds_publish_count`, provided as the
    /// [`BoundsVersion`] context and set outside the shared borrow like the
    /// other publish signals.
    pub(crate) bounds_version_signal: Option<crate::reactive::Signal<u64>>,
    /// Count of nodes painted without a cache hit, exposed for diagnostics
    /// and tests.
    pub(crate) painted_node_count: u64,
    /// Count of local paint-bounds evaluations, exposed for diagnostics and
    /// tests.
    pub(crate) paint_bounds_count: u64,
    /// Reactive signals for scroll metrics, keyed by node. Created lazily in
    /// the tree owner so they outlive individual consumers (C17).
    pub(crate) scroll_metrics_signals:
        FastMap<NodeId, crate::reactive::Signal<crate::scroll::ScrollMetrics>>,
    /// Reactive signals for border-box sizes (ResizeObserver equivalent).
    pub(crate) size_signals: FastMap<NodeId, crate::reactive::Signal<Size>>,
    /// Signal of the currently focused node, created lazily.
    pub(crate) focused_node_signal: Option<crate::reactive::Signal<Option<NodeId>>>,
    /// Mirror of the effective color scheme, used to initialize the lazy
    /// signal with the current value.
    pub(crate) color_scheme: ColorScheme,
    /// Reactive signal of the effective color scheme, created lazily in the
    /// tree owner like `focused_node_signal`.
    pub(crate) color_scheme_signal: Option<crate::reactive::Signal<ColorScheme>>,
    /// Queued color scheme overrides from `TreeHandle::set_color_scheme`,
    /// applied by `apply_requests`.
    pub(crate) color_scheme_requests: Vec<Option<ColorScheme>>,
    /// Mirror of the window's maximized state for `TreeHandle` readers.
    pub(crate) window_maximized: bool,
    /// Reactive signal of the window's maximized state, created lazily.
    pub(crate) window_maximized_signal: Option<crate::reactive::Signal<bool>>,
    /// Whether the window lost the keyboard focus. Stored inverted so that a
    /// new tree counts as focused.
    pub(crate) window_blurred: bool,
    /// Reactive signal of the window's focus state, created lazily.
    pub(crate) window_focused_signal: Option<crate::reactive::Signal<bool>>,
    /// Branch roots that should receive focus once their subtree has been
    /// style-resolved, with an optional preferred target (the element that
    /// was focused when the branch was last active). Queued by `Switch` and
    /// processed by the frame pipeline after style resolution.
    pub(crate) branch_focus_requests: Vec<(NodeId, Option<NodeId>)>,
    /// The focused node followed by its ancestors, updated on focus changes.
    pub(crate) focused_ancestors: Vec<NodeId>,
    /// Whether the current focus is visible, updated on focus changes.
    pub(crate) focus_visible: bool,
    /// The tree owner, used to create long-lived signals.
    pub(crate) owner: Option<crate::reactive::Owner>,
    /// Mirror of `UiTree::scroll_lock_count` so `TreeHandle` can read it.
    pub(crate) scroll_lock_count: usize,
    /// Mirror of `UiTree::pointer_capture` so `TreeHandle` can read it.
    pub(crate) pointer_capture: Option<NodeId>,
    /// Map from window points to editor layout coordinates for each editor
    /// node (inverse ancestor transform chain plus content origin minus scroll
    /// offset), published by the frame pipeline.
    pub(crate) layout_origins: FastMap<NodeId, Affine>,
    /// Signal of the selected static text, created lazily.
    pub(crate) selected_text_signal: Option<crate::reactive::Signal<Option<String>>>,
    /// Set when the signal was just created and has no current value yet.
    pub(crate) selected_text_requested: bool,
    /// Set by `TreeHandle::clear_text_selection`, applied by `apply_requests`.
    pub(crate) clear_text_selection: bool,
    /// Window commands queued through `TreeHandle` outside event dispatch.
    pub(crate) window_command_requests: Vec<WindowCommand>,
}

/// Geometry of one node published to `TreeHandle` readers after layout.
///
/// Reads before the first frame return nothing.
#[derive(Clone, Copy)]
pub(crate) struct PublishedBoxes {
    /// Border box in window coordinates, including scroll offsets.
    pub(crate) bounds: Rect,
    /// `bounds` inset by the border, the containing block for absolutely
    /// positioned children.
    pub(crate) padding: Rect,
    /// `bounds` inset by border and padding.
    pub(crate) content: Rect,
    /// Document order index within the node's root.
    pub(crate) order: u32,
}

/// Lifecycle state of a `Presence` controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PresenceLifecycle {
    /// No child is mounted.
    Closed,
    /// The child is mounted and visible.
    Open,
    /// The child stays mounted while its exit animation plays.
    Exiting,
}

/// A pending `Presence` exit tracked by the frame pipeline.
///
/// Registered when an exit begins and checked once per frame after the
/// animation step: when the exiting subtree has no finite animation running at
/// the current time, the pipeline removes the subtree and disposes its owner.
/// The bound is time-based (the end of the running finite animations), not a
/// frame count, so long exit animations are never cut off and a pure delay
/// phase does not poll every frame.
pub(crate) struct PresenceExit {
    /// The `Presence` fragment node.
    pub(crate) fragment: NodeId,
    /// Shared slot with the currently mounted child.
    pub(crate) current: Rc<RefCell<Option<NodeId>>>,
    /// Shared slot with the mounted child's owner.
    pub(crate) mounted_owner: Rc<RefCell<Option<Owner>>>,
    /// Shared lifecycle state, set back to `Closed` on removal.
    pub(crate) state: Rc<Cell<PresenceLifecycle>>,
    /// Shared desired state; a pending re-entry skips removal.
    pub(crate) desired: Rc<Cell<bool>>,
    /// Skips the first check so a re-entry in the directly following frame
    /// still cancels the exit and reuses the subtree; removal happens at the
    /// earliest one frame after the exit began.
    pub(crate) warmup: bool,
    /// Set for a child that stays mounted: the end of the exit clears this
    /// signal instead of removing the subtree.
    pub(crate) visible: Option<Signal<bool>>,
}

/// A `For`, `Show`, or `Switch` item playing its exit animation, tracked by
/// the frame pipeline like a [`PresenceExit`]: when the exiting subtree has no
/// finite animation running, the pipeline removes the node and disposes the
/// item's owner exactly once.
pub(crate) struct ExitWatch {
    /// The exiting subtree root, parked in its parent's `exiting_children`.
    pub(crate) node: NodeId,
    /// The removed item's owner, disposed when the exit ends. Owner disposal
    /// is idempotent, so an external removal disposing it first is safe.
    pub(crate) owner: Owner,
    /// Skips the first check so the exit styles resolve and their
    /// transitions start before the idle check can remove the node.
    pub(crate) warmup: bool,
}

/// Mount configuration passed from a portal view into the tree.
pub(crate) struct OverlayMountConfig {
    pub(crate) placeholder: NodeId,
    pub(crate) modal: bool,
    pub(crate) priority: OverlayPriority,
    pub(crate) anchor: AnchorSource,
    pub(crate) options: PositionOptions,
    pub(crate) dismiss: DismissConfig,
    pub(crate) class: Prop<Class>,
    pub(crate) attrs: Vec<AttributeBinding>,
    pub(crate) test_id: Option<String>,
    pub(crate) role: Option<AccessRole>,
    pub(crate) trap_focus: bool,
    pub(crate) restore_focus: bool,
    pub(crate) auto_focus: bool,
}

/// Handles returned from mounting a portal.
pub(crate) struct OverlayMount {
    pub(crate) id: OverlayId,
    pub(crate) content: NodeId,
    pub(crate) context: OverlayContext,
}

/// One open overlay layer tracked by the tree.
pub(crate) struct OverlayEntry {
    pub(crate) id: OverlayId,
    pub(crate) placeholder: NodeId,
    pub(crate) layer: NodeId,
    pub(crate) content: NodeId,
    pub(crate) modal: bool,
    pub(crate) priority: OverlayPriority,
    pub(crate) anchor: AnchorSource,
    pub(crate) options: PositionOptions,
    pub(crate) position: Option<PositionResult>,
    pub(crate) position_signal: Signal<Option<PositionResult>>,
    pub(crate) dismiss: DismissConfig,
    pub(crate) trap_focus: bool,
    pub(crate) restore_focus: bool,
    pub(crate) auto_focus: bool,
    pub(crate) scope_active: bool,
    pub(crate) scroll_locked: bool,
    pub(crate) last_anchor: Option<Rect>,
    pub(crate) last_viewport: Option<Size>,
    /// Set when the content changed while a size limit was active and the
    /// position was dropped so the next layout measures the natural size.
    pub(crate) awaiting_natural_measure: bool,
    /// Set when the position changed since the last constraint scan, so the
    /// scan can ignore the layout dirt the position update itself caused.
    pub(crate) position_changed_since_scan: bool,
    /// Set from the re-measure trigger until the constrained layout for the
    /// new position has run. While set, the natural measuring pass must not
    /// write layout results back, clamp scroll offsets, publish bounds or
    /// metrics, or scroll the caret inside the content subtree.
    pub(crate) measuring: bool,
    /// Natural content size captured while `measuring` and the position is
    /// dropped, so resolve_overlay_positions can place from it while the
    /// node bounds still hold the last constrained layout.
    pub(crate) natural_size: Option<Size>,
}

fn notify_request(shared: &Rc<RefCell<TreeShared>>, mutate: impl FnOnce(&mut TreeShared)) {
    notify_request_inner(shared, mutate, true);
}

fn notify_frame_request(shared: &Rc<RefCell<TreeShared>>) {
    notify_request_inner(shared, |_| {}, false);
}

fn notify_request_inner(
    shared: &Rc<RefCell<TreeShared>>,
    mutate: impl FnOnce(&mut TreeShared),
    changed: bool,
) {
    let callback = {
        let mut state = shared.borrow_mut();
        mutate(&mut state);
        state.frame_requested = true;
        if changed {
            state.change_requested = true;
            state.change_generation = state.change_generation.wrapping_add(1);
        }
        state.frame_generation = state.frame_generation.wrapping_add(1);
        if state.frame_notified {
            None
        } else {
            state.frame_notified = true;
            state.frame_callback.clone()
        }
    };
    if let Some(callback) = callback {
        callback();
    }
}

/// Returns the lazy reactive signal of the effective color scheme, creating
/// it in the tree owner on first use so it outlives individual consumers.
fn color_scheme_signal(shared: &Rc<RefCell<TreeShared>>) -> crate::reactive::Signal<ColorScheme> {
    let mut state = shared.borrow_mut();
    if let Some(sig) = state.color_scheme_signal {
        return sig;
    }
    let initial = state.color_scheme;
    let sig = match &state.owner {
        Some(owner) => owner.with(|| crate::reactive::signal(initial)),
        None => crate::reactive::signal(initial),
    };
    state.color_scheme_signal = Some(sig);
    sig
}

/// Returns the lazy reactive signal of the maximized state, creating it in the
/// tree owner on first use so it outlives individual consumers.
fn window_maximized_signal(shared: &Rc<RefCell<TreeShared>>) -> crate::reactive::Signal<bool> {
    let mut state = shared.borrow_mut();
    if let Some(sig) = state.window_maximized_signal {
        return sig;
    }
    let initial = state.window_maximized;
    let sig = match &state.owner {
        Some(owner) => owner.with(|| crate::reactive::signal(initial)),
        None => crate::reactive::signal(initial),
    };
    state.window_maximized_signal = Some(sig);
    sig
}

/// Returns the lazy reactive signal of the window focus, creating it in the
/// tree owner on first use so it outlives individual consumers.
fn window_focused_signal(shared: &Rc<RefCell<TreeShared>>) -> crate::reactive::Signal<bool> {
    let mut state = shared.borrow_mut();
    if let Some(sig) = state.window_focused_signal {
        return sig;
    }
    let initial = !state.window_blurred;
    let sig = match &state.owner {
        Some(owner) => owner.with(|| crate::reactive::signal(initial)),
        None => crate::reactive::signal(initial),
    };
    state.window_focused_signal = Some(sig);
    sig
}

struct PointerDown {
    chain: Vec<NodeId>,
    start: Point,
    /// Greatest distance from `start` observed so far. An ancestor that
    /// captured the pointer still allows the click while the pointer never
    /// left the drag slop; dragging away and back does not.
    max_travel: f32,
    /// Whether a Press handler default-prevented the press. A prevented press
    /// claims the touch and never turns into a touch scroll.
    prevented: bool,
}

struct DragState {
    chain: Vec<NodeId>,
    active: bool,
    started: bool,
}

struct ClickState {
    target: NodeId,
    position: Point,
    count: u8,
    time: Instant,
}

struct FileDragState {
    target: Option<NodeId>,
    active: bool,
}

#[derive(Default)]
struct DispatchResult {
    handled: bool,
    default_prevented: bool,
}

/// Service that answers the intrinsic size of an image source.
///
/// Installed with [`UiTree::set_image_sizer`]. The layout measure pass asks it
/// for replaced elements ([`NodeKind::Image`] and [`NodeKind::Svg`]) so they
/// can size themselves without explicit width and height classes. Returns
/// `None` when the source has no readable size.
pub type ImageSizer = Rc<dyn Fn(&ImageSource) -> Option<Size>>;

/// The effective color scheme of a window.
///
/// The scheme starts from the platform report (`WindowEvent::ThemeChanged`
/// and `WindowEvent::SettingsChanged`) and can be overridden per tree with
/// [`UiTree::set_color_scheme`]. Style resolution reads the effective scheme
/// for `dark:` variants and dark theme colors; app code follows it
/// reactively through [`UiTree::color_scheme`] or [`TreeHandle::color_scheme`].
///
/// # Example
///
/// ```rust
/// use rui_core::tree::ColorScheme;
///
/// assert!(ColorScheme::Dark.is_dark());
/// assert!(!ColorScheme::Light.is_dark());
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorScheme {
    /// The light color scheme.
    #[default]
    Light,
    /// The dark color scheme.
    Dark,
}

impl ColorScheme {
    /// Returns whether this is the dark color scheme.
    ///
    /// ```rust
    /// use rui_core::tree::ColorScheme;
    ///
    /// assert!(ColorScheme::Dark.is_dark());
    /// assert!(!ColorScheme::Light.is_dark());
    /// ```
    pub fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    /// Returns the scheme for a dark flag, as reported by the platform.
    pub(crate) fn from_dark(dark: bool) -> Self {
        if dark { Self::Dark } else { Self::Light }
    }
}

/// The retained UI tree: node arena, root, focus state, and owner scope.
///
/// The tree is independent of windows and GPUs; tests can mount views, feed input
/// events, and call [`UiTree::frame`] with mock services. Use one `UiTree` per
/// window because hit testing, focus, hover, and forced frames are shared by all
/// roots in the tree; multiple roots are document roots inside the same window.
///
/// # Example
/// Window rect and velocity of a removed node carrying a `layout_id`,
/// recorded so an arriving node with the same identifier can fly from these
/// bounds to its own.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SharedElementRecord {
    /// Painted window rect at removal.
    pub(crate) window_rect: Rect,
    /// Velocity per component (x, y, width, height) in window space, sampled
    /// at the last frame before removal.
    pub(crate) velocity: [f32; 4],
}

///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::{div, text};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(div().child(text("Hello")));
/// assert_eq!(tree.root(), Some(root));
/// ```
pub struct UiTree {
    pub(crate) nodes: Vec<Option<Node>>,
    node_generations: Vec<u32>,
    free_node_slots: Vec<usize>,
    pub(crate) roots: Vec<NodeId>,
    pub(crate) focus: FocusManager,
    pub(crate) owner: Owner,
    pub(crate) modifiers: Modifiers,
    pub(crate) last_pointer: Option<Point>,
    pub(crate) shared: Rc<RefCell<TreeShared>>,
    pub(crate) shortcut_registry: Rc<RefCell<crate::shortcut::ShortcutRegistry>>,
    pub(crate) clipboard: Rc<dyn Clipboard>,
    pub(crate) editor_factory: Option<Rc<dyn EditorFactory>>,
    pub(crate) image_sizer: Option<ImageSizer>,
    pub(crate) window_commands: Vec<WindowCommand>,
    pub(crate) pointer_capture: Option<NodeId>,
    pub(crate) hovered: Option<NodeId>,
    pub(crate) pressed: Option<NodeId>,
    pointer_down: Option<PointerDown>,
    /// Region that received a primary press, consumed on the matching up.
    drag_region_press: Option<NodeId>,
    drag: Option<DragState>,
    click: Option<ClickState>,
    file_drag: Option<FileDragState>,
    suspended_focus: Option<(NodeId, bool)>,
    /// Whether the last press or key input came from the pointer. Programmatic
    /// focus shows `focus-visible` only while this is false.
    pointer_modality: bool,
    pub(crate) ime_composition: Option<NodeId>,
    pub(crate) dark_mode: bool,
    /// Latest platform-reported dark flag, before the app override.
    pub(crate) system_dark_mode: bool,
    /// App override for the color scheme; `None` follows the platform report.
    pub(crate) color_scheme_override: Option<ColorScheme>,
    pub(crate) reduced_motion: bool,
    pub(crate) font_scale: f32,
    pub(crate) force_frame: bool,
    /// Whether the forced frame includes real tree work instead of only a
    /// bare request to present the current state again.
    pub(crate) force_frame_changed: bool,
    /// Shared-element records of removed nodes, keyed by `layout_id`. An
    /// arriving node with the same identifier claims its entry in the same
    /// frame; unclaimed entries are dropped at the end of the frame.
    pub(crate) shared_elements: FastMap<String, SharedElementRecord>,
    focus_dispatch_depth: usize,
    pub(crate) pipeline: PipelineState,
    /// Signals of removed nodes and overlays, released at the end of a frame.
    retired_signals: Vec<crate::reactive::EntityId>,
    pub(crate) scroll_lock_count: usize,
    /// Monotonic counter bumped whenever a node's scroll offset changes.
    scroll_revision: u64,
    /// Counts changes to what a hit test reads, apart from the structure.
    pub(crate) hit_revision: u64,
    /// The last hover refresh: where it tested, in which state, and what it
    /// hit. A frame that changed none of these skips its hit test.
    hit_cache: RefCell<HitCache>,
    /// Monotonic counter bumped whenever the tree structure changes: a
    /// children list, the root list, the overlay root, or the node storage.
    /// The frame pipeline caches each root's node list and rebuilds it only
    /// when this revision changes.
    pub(crate) structure_revision: u64,
    /// Node visits while collecting subtree lists; a counter for tests that
    /// measure the collection cost, not part of the behavior.
    pub(crate) structure_scan_visits: Cell<u64>,
    /// Node visits in style resolution, accumulated over all frames.
    pub(crate) style_resolve_visits: Cell<u64>,
    /// Node visits in layout synchronization, accumulated over all frames.
    pub(crate) layout_sync_visits: Cell<u64>,
    /// Nodes that currently carry dirty state: a non-empty `dirty` flag set,
    /// `paint_subtree_dirty`, or `layout_style_dirty`. Every write to those
    /// fields maintains this list, so the frame pipeline can iterate it
    /// instead of scanning whole subtrees.
    pub(crate) dirty_nodes: FastSet<NodeId>,
    /// Nodes with a canvas draw closure, so the frame pipeline refreshes
    /// canvases without scanning whole subtrees for the node kind.
    pub(crate) canvas_nodes: FastSet<NodeId>,
    /// Nodes with a non-zero scroll offset, used to avoid an arena scan when
    /// clamping after layout.
    pub(crate) scrolled_nodes: FastSet<NodeId>,
    /// Nodes that have ever declared motion or a shared-element identifier.
    /// Membership is conservative; removed nodes are dropped on disposal.
    pub(crate) motion_nodes: FastSet<NodeId>,
    /// Forces the original full frame passes in debug builds for equivalence
    /// checks and dual-tree tests.
    #[cfg(debug_assertions)]
    pub(crate) force_full_pipeline: bool,
    /// Number of nodes whose computed position is `sticky`. Zero lets the
    /// frame pipeline skip the sticky positioning pass entirely.
    sticky_node_count: usize,
    /// Node visits during hit testing; a counter for tests that measure the
    /// hit-test cost, not part of the behavior.
    hit_test_visits: Cell<u64>,
    /// Child lists that took the allocating hit-test path (fragment children
    /// or a z-order effect among the siblings); plainer lists iterate the
    /// stored children directly.
    hit_test_slow_paths: Cell<u64>,
    /// Child entries scanned while detaching removed subtrees from their
    /// parents; a counter for tests that measure the removal cost, not part
    /// of the behavior.
    detach_child_scans: Cell<u64>,
    /// Whether the current touch gesture scrolls: an unclaimed touch drag
    /// beyond the touch slop scrolls the press target's scroll chain and must
    /// not end in a click.
    touch_scroll: bool,
    /// Timestamp of the input event currently being dispatched; handed to
    /// every `EventCtx` built while dispatching it.
    pub(crate) event_now: Instant,
    /// Latent root of all portal layers, framed after the document roots.
    pub(crate) overlay_root: Option<NodeId>,
    /// Open overlay layers in stacking order from bottom to top.
    pub(crate) overlay_entries: Vec<OverlayEntry>,
    overlay_next_id: u64,
    /// Explicit scroll locks from `lock_scroll`, distinct from modal locks.
    explicit_scroll_locks: usize,
    /// Overlays already dismissed while processing the current event.
    event_dismissed: Vec<OverlayId>,
    event_active: bool,
    /// Hot-reload overrides applied to this tree (see [`crate::hot_patch`]).
    pub(crate) hot_overrides: HotOverrides,
    /// Class-text wrappers installed by hot reload, keyed by node and binding
    /// index, so repeated patches update one wrapper instead of chaining them.
    pub(crate) hot_class_text_wraps: FastMap<(NodeId, usize), ClassTextWrap>,
    pub(crate) text_selection: TextSelectionState,
}

#[cfg(test)]
thread_local! {
    /// Calls of [`UiTree::node`]. Walking parent chains goes through it, so
    /// tests can prove that the work of a frame grows with the node count.
    pub(crate) static NODE_LOOKUPS: Cell<u64> = const { Cell::new(0) };
}

impl Default for UiTree {
    fn default() -> Self {
        Self::new()
    }
}

impl UiTree {
    /// Returns how many nodes style resolution has visited, accumulated over
    /// all frames. The per-frame delta measures how much of the tree a frame
    /// restyled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// assert_eq!(tree.style_resolve_visits(), 0);
    /// ```
    pub fn style_resolve_visits(&self) -> u64 {
        self.style_resolve_visits.get()
    }

    /// Returns how many nodes hit testing has visited, accumulated over all
    /// hit tests. The per-frame delta shows whether a frame tested the node
    /// under a resting pointer again.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// assert_eq!(tree.hit_test_visits(), 0);
    /// ```
    pub fn hit_test_visits(&self) -> u64 {
        self.hit_test_visits.get()
    }

    /// Returns how many nodes layout synchronization has visited,
    /// accumulated over all frames. The per-frame delta measures how much of
    /// the tree a frame synchronized with the layout engine.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// assert_eq!(tree.layout_sync_visits(), 0);
    /// ```
    pub fn layout_sync_visits(&self) -> u64 {
        self.layout_sync_visits.get()
    }

    /// Creates an empty UI tree.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// assert!(UiTree::new().root().is_none());
    /// ```
    pub fn new() -> Self {
        let owner = Owner::new();
        let shared = Rc::new(RefCell::new(TreeShared::default()));
        shared.borrow_mut().owner = Some(owner.clone());
        let shortcut_registry = Rc::new(RefCell::new(crate::shortcut::ShortcutRegistry::default()));
        let bounds_version = owner.with(|| crate::reactive::signal(0u64));
        shared.borrow_mut().bounds_version_signal = Some(bounds_version);
        owner.with(|| {
            crate::reactive::provide_context(crate::shortcut::ShortcutHost::new(Rc::clone(
                &shortcut_registry,
            )));
            crate::reactive::provide_context(BoundsVersion(bounds_version));
        });
        Self {
            nodes: Vec::new(),
            node_generations: Vec::new(),
            free_node_slots: Vec::new(),
            roots: Vec::new(),
            focus: FocusManager::new(),
            owner,
            modifiers: Modifiers::NONE,
            last_pointer: None,
            shared,
            shortcut_registry,
            clipboard: Rc::new(MemoryClipboard::new()),
            editor_factory: None,
            image_sizer: None,
            window_commands: Vec::new(),
            pointer_capture: None,
            hovered: None,
            pressed: None,
            pointer_down: None,
            drag_region_press: None,
            drag: None,
            click: None,
            file_drag: None,
            suspended_focus: None,
            pointer_modality: false,
            ime_composition: None,
            dark_mode: false,
            system_dark_mode: false,
            color_scheme_override: None,
            reduced_motion: false,
            font_scale: 1.0,
            force_frame: false,
            force_frame_changed: false,
            shared_elements: FastMap::default(),
            focus_dispatch_depth: 0,
            pipeline: PipelineState::default(),
            retired_signals: Vec::new(),
            scroll_lock_count: 0,
            scroll_revision: 0,
            hit_revision: 0,
            hit_cache: RefCell::new(HitCache::default()),
            structure_revision: 0,
            structure_scan_visits: Cell::new(0),
            style_resolve_visits: Cell::new(0),
            layout_sync_visits: Cell::new(0),
            dirty_nodes: FastSet::default(),
            canvas_nodes: FastSet::default(),
            scrolled_nodes: FastSet::default(),
            motion_nodes: FastSet::default(),
            #[cfg(debug_assertions)]
            force_full_pipeline: false,
            sticky_node_count: 0,
            hit_test_visits: Cell::new(0),
            hit_test_slow_paths: Cell::new(0),
            detach_child_scans: Cell::new(0),
            touch_scroll: false,
            event_now: Instant::now(),
            overlay_root: None,
            overlay_entries: Vec::new(),
            overlay_next_id: 0,
            explicit_scroll_locks: 0,
            event_dismissed: Vec::new(),
            event_active: false,
            hot_overrides: HotOverrides::new(),
            hot_class_text_wraps: FastMap::default(),
            text_selection: TextSelectionState::default(),
        }
    }

    /// Returns a cloneable handle for changing the tree from effects and callbacks.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// let handle = tree.handle();
    /// handle.request_focus(root, true);
    /// ```
    pub fn handle(&self) -> TreeHandle {
        TreeHandle {
            shared: Rc::downgrade(&self.shared),
        }
    }

    /// Returns whether the tree has pending work that requires another frame.
    ///
    /// Returns `true` for queued handle requests, child updates, dirty nodes, or a
    /// forced frame, and `false` right after a frame that had nothing left to do.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// assert!(!tree.needs_frame());
    /// tree.mount_view(div());
    /// assert!(tree.needs_frame());
    /// ```
    pub fn needs_frame(&self) -> bool {
        // Active animations (past their delay, not yet finished) keep frames
        // coming. Animations still waiting out their delay do not set this
        // flag; they wake the platform through `FrameOutput::next_wakeup`.
        self.pipeline
            .roots
            .values()
            .any(|state| state.animations_active)
            || self.needs_work_frame(false)
    }

    /// Returns whether the tree has pending work besides running animations.
    ///
    /// Infinite animations are no reason for a frame in a hidden window.
    /// Active finite transitions still count so a real change can finish
    /// instead of leaving a half-painted image; their delay phase waits for
    /// `FrameOutput::next_wakeup`. Timers, requests, and state changes also
    /// count. The next frame samples every animation at its own time, so an
    /// animation that was not framed for a while goes on at the right phase.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// assert!(!tree.needs_hidden_frame());
    /// tree.mount_view(div());
    /// assert!(tree.needs_hidden_frame());
    /// ```
    pub fn needs_hidden_frame(&self) -> bool {
        self.needs_work_frame(true)
    }

    fn needs_work_frame(&self, hidden: bool) -> bool {
        if self.force_frame {
            return true;
        }
        if self.dirty_nodes.iter().any(|id| {
            self.node(*id)
                .is_some_and(|node| !node.dirty.is_empty() || node.paint_subtree_dirty)
                && self.is_framed(*id)
        }) {
            return true;
        }
        if hidden
            && self.shared.borrow().clock.is_some_and(|now| {
                self.pipeline.roots.values().any(|state| {
                    state
                        .animations
                        .values()
                        .any(|animations| animations.has_finite_active_at(now))
                })
            })
        {
            return true;
        }
        let animations_pending = self.has_pending_animations();
        if self.pipeline.roots.values().any(|state| {
            state.pending_frame
                || state.has_cleanup_work()
                || state
                    .presence_exits
                    .iter()
                    .any(|exit| exit.warmup || (!exit.desired.get() && !animations_pending))
        }) {
            return true;
        }
        let shared = self.shared.borrow();
        if shared.frame_requested
            || !shared.invalidations.is_empty()
            || !shared.focus_requests.is_empty()
            || !shared.scroll_requests.is_empty()
            || !shared.child_updates.is_empty()
            || !shared.window_command_requests.is_empty()
        {
            return true;
        }
        // A frame request stays pending until every root has been framed at
        // the generation it was made in; framing one root must not swallow a
        // request meant for another root.
        let overlay_root = self.overlay_root.filter(|_| self.overlay_has_work());
        self.roots.iter().copied().chain(overlay_root).any(|root| {
            self.pipeline
                .roots
                .get(&root)
                .map(|state| state.framed_generation)
                .unwrap_or(0)
                != shared.frame_generation
        })
    }

    /// Returns whether `id` hangs below a root that frames visit.
    ///
    /// A mounted subtree that was never attached keeps its initial dirty
    /// flags, because no frame reaches it. Counting those flags as pending
    /// work would redraw the window forever. Attaching the subtree marks its
    /// new parent dirty, which requests the frame.
    fn is_framed(&self, id: NodeId) -> bool {
        let mut current = id;
        while let Some(parent) = self.node(current).and_then(|node| node.parent) {
            current = parent;
        }
        self.overlay_root == Some(current) || self.roots.contains(&current)
    }

    /// Returns whether any root has animation entries, including animations
    /// still waiting out their delay.
    ///
    /// The platform's `wakeup` handler uses this to decide whether a scheduled
    /// wakeup (from [`FrameOutput::next_wakeup`]) should trigger a redraw even
    /// when [`UiTree::needs_frame`] is false because the animation has not
    /// started yet.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// assert!(!tree.has_pending_animations());
    /// ```
    pub fn has_pending_animations(&self) -> bool {
        self.pipeline
            .roots
            .values()
            .any(|state| state.animations.values().any(|a| !a.is_empty()))
    }

    /// Sets or clears the `presence_exiting` flag on every node in the subtree
    /// rooted at `id`.
    ///
    /// `Presence` calls this when an exit starts (flag set) and when the exit
    /// is cancelled by re-entry (flag cleared). Exiting nodes are skipped by
    /// hit testing, focus, and the accessibility tree.
    pub fn set_subtree_exiting(&mut self, id: NodeId, exiting: bool) {
        let mut stack = vec![id];
        let mut visited = FastSet::default();
        while let Some(current) = stack.pop() {
            if !visited.insert(current) {
                continue;
            }
            self.bump_hit_revision();
            let (children, overlay) = {
                let Some(node) = self.node_mut(current) else {
                    continue;
                };
                node.presence_exiting = exiting;
                (node.children.clone(), node.overlay)
            };
            // STYLE re-resolves so `exit:` classes apply while exiting and
            // drop away when the exit ends or is revived.
            self.mark_node_dirty(
                current,
                DirtyFlags::STYLE | DirtyFlags::PAINT | DirtyFlags::ACCESS,
            );
            stack.extend(children);
            if let Some(overlay_id) = overlay
                && let Some(entry) = self
                    .overlay_entries
                    .iter()
                    .find(|entry| entry.id == overlay_id)
            {
                stack.push(entry.content);
                stack.push(entry.layer);
            }
        }
        let affected: Vec<usize> = self
            .overlay_entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                visited.contains(&entry.placeholder)
                    || visited.contains(&entry.content)
                    || visited.contains(&entry.layer)
            })
            .map(|(index, _)| index)
            .collect();
        if exiting {
            if !affected.is_empty() {
                let (_, restore) = self.focus.remove_scopes_where(|_scope, root| {
                    root.is_some_and(|root| visited.contains(&root))
                });
                self.apply_focus_restore(restore, &visited);
                for index in &affected {
                    self.overlay_entries[*index].scope_active = false;
                    self.unlock_overlay_scroll(*index);
                }
            }
            if self.focus.focused().is_some_and(|focused| {
                let mut current = Some(focused);
                let mut guard = 0_usize;
                while let Some(check) = current {
                    if visited.contains(&check)
                        || self.node(check).is_some_and(|node| node.presence_exiting)
                    {
                        return true;
                    }
                    guard += 1;
                    if guard > self.nodes.len() + 1 {
                        break;
                    }
                    current = self.node(check).and_then(|node| node.parent);
                }
                false
            }) {
                let input = synthetic_input();
                self.set_focus_inner(None, false, &input, true);
            }
            if !affected.is_empty() {
                self.mark_all_access_dirty();
            }
        } else {
            for index in affected {
                self.push_overlay_scope(index);
                self.lock_overlay_scroll(index);
                self.auto_focus_overlay(index);
            }
        }
        self.request_frame_internal();
    }

    /// Sets or clears the `keep_alive_hidden` flag on every node in the
    /// subtree rooted at `id`, including nodes mounted in portal layers that
    /// belong to the subtree.
    ///
    /// `Switch` calls this when a keep-alive branch becomes inactive (flag
    /// set) or active again (flag cleared). Hidden nodes
    /// resolve to `display: none` in the next frame, which removes them from
    /// layout, paint, hit testing, focus traversal, and the accessibility
    /// tree while their owners, effects, editors, and scroll offsets stay
    /// alive. All nodes are marked dirty so the next frame re-resolves the
    /// subtree with the new flag state.
    pub fn set_subtree_keep_alive_hidden(&mut self, id: NodeId, hidden: bool) {
        let mut stack = vec![id];
        let mut visited = FastSet::default();
        while let Some(current) = stack.pop() {
            if !visited.insert(current) {
                continue;
            }
            let (children, overlay, changed) = {
                let Some(node) = self.node_mut(current) else {
                    continue;
                };
                let changed = node.keep_alive_hidden != hidden;
                if changed {
                    node.keep_alive_hidden = hidden;
                }
                (node.children.clone(), node.overlay, changed)
            };
            if changed {
                self.mark_node_dirty(
                    current,
                    DirtyFlags::STYLE | DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::ACCESS,
                );
            }
            stack.extend(children);
            if let Some(overlay_id) = overlay
                && let Some(entry) = self
                    .overlay_entries
                    .iter()
                    .find(|entry| entry.id == overlay_id)
            {
                stack.push(entry.content);
                stack.push(entry.layer);
            }
        }
        self.request_frame_internal();
    }

    /// Returns the focused node when it lies within the subtree rooted at
    /// `root` (following logical parents, like focus restoration does).
    pub(crate) fn focused_within(&self, root: NodeId) -> Option<NodeId> {
        let focused = self.focus.focused()?;
        let mut current = Some(focused);
        let mut guard = 0_usize;
        while let Some(id) = current {
            if id == root {
                return Some(focused);
            }
            guard += 1;
            if guard > self.nodes.len() + 1 {
                break;
            }
            current = self
                .node(id)
                .and_then(|node| node.logical_parent.or(node.parent));
        }
        None
    }

    /// Returns the first focusable node in the subtree rooted at `root` in
    /// document order. Nodes with an `autofocus` attribute win over document
    /// order. Hidden (`display: none`) subtrees are skipped, so callers should
    /// run this after style resolution has caught up with flag changes.
    pub(crate) fn first_focusable_in(&self, root: NodeId) -> Option<NodeId> {
        fn walk(tree: &UiTree, id: NodeId, plain: &mut Vec<NodeId>, auto: &mut Vec<NodeId>) {
            let Some(node) = tree.node(id) else {
                return;
            };
            if !node.is_fragment() {
                if node.computed_style.display == Display::None {
                    return;
                }
                if node.is_focusable() {
                    if node.attribute("autofocus").is_some() {
                        auto.push(id);
                    } else {
                        plain.push(id);
                    }
                }
            }
            for child in node.children.iter().copied() {
                walk(tree, child, plain, auto);
            }
            if let Some(overlay_id) = node.overlay
                && let Some(entry) = tree
                    .overlay_entries
                    .iter()
                    .find(|entry| entry.id == overlay_id)
            {
                walk(tree, entry.content, plain, auto);
            }
        }
        let mut plain = Vec::new();
        let mut auto = Vec::new();
        walk(self, root, &mut plain, &mut auto);
        auto.first().or_else(|| plain.first()).copied()
    }

    /// Queues a focus move into the branch rooted at `root`, applied by the
    /// frame pipeline once the subtree has been style-resolved. `preferred`
    /// is used when it still exists and is focusable (focus restoration for
    /// keep-alive branches); otherwise the first focusable node inside the
    /// branch receives focus.
    pub(crate) fn request_branch_focus(&mut self, root: NodeId, preferred: Option<NodeId>) {
        self.shared
            .borrow_mut()
            .branch_focus_requests
            .push((root, preferred));
        self.request_frame_internal();
    }

    /// Adds a polite `aria-live` attribute to the first element node of the
    /// branch rooted at `root`, unless that node already carries an
    /// `aria-live` attribute (a user-provided live region wins). `Switch`
    /// calls this when a branch becomes active so assistive technology
    /// announces the new screen. Returns the annotated node, or `None` when
    /// the branch has no element node or already has a live region.
    pub(crate) fn set_branch_live_announcement(&mut self, root: NodeId) -> Option<NodeId> {
        let mut current = root;
        let target = loop {
            let node = self.node(current)?;
            if !node.is_fragment() {
                break current;
            }
            current = *node.children.first()?;
        };
        let node = self.node_mut(target)?;
        if node
            .attributes
            .iter()
            .any(|binding| binding.name.as_ref() == "aria-live")
        {
            return None;
        }
        node.attributes.push(AttributeBinding::new(
            "aria-live",
            Prop::Value(Some(String::from("polite"))),
        ));
        self.mark_node_dirty(target, DirtyFlags::STYLE | DirtyFlags::ACCESS);
        Some(target)
    }

    /// Applies queued branch focus requests whose branch lies inside the
    /// framed subtree and whose styles have caught up (no `STYLE`-dirty nodes
    /// left). Runs in the frame pipeline after style resolution, so focus
    /// targets are chosen against current styles.
    pub(crate) fn process_branch_focus_requests(&mut self, framed: &FastSet<NodeId>) {
        let pending = {
            let mut shared = self.shared.borrow_mut();
            std::mem::take(&mut shared.branch_focus_requests)
        };
        let mut deferred = Vec::new();
        for (root, preferred) in pending {
            if self.node(root).is_none() {
                // The branch was removed in the meantime; drop the request.
                continue;
            }
            if !framed.contains(&root) {
                deferred.push((root, preferred));
                continue;
            }
            let mut stack = vec![root];
            let mut style_dirty = false;
            while let Some(id) = stack.pop() {
                let Some(node) = self.node(id) else {
                    continue;
                };
                if node.dirty.contains(DirtyFlags::STYLE) {
                    style_dirty = true;
                    break;
                }
                stack.extend(node.children.iter().copied());
            }
            if style_dirty {
                deferred.push((root, preferred));
                continue;
            }
            let target = preferred
                .filter(|id| self.node(*id).is_some_and(|node| node.is_focusable()))
                .or_else(|| self.first_focusable_in(root));
            if let Some(target) = target {
                let input = synthetic_input();
                self.set_focus_inner(Some(target), false, &input, false);
            }
        }
        if !deferred.is_empty() {
            self.shared
                .borrow_mut()
                .branch_focus_requests
                .extend(deferred);
        }
    }

    /// Registers a pending `Presence` exit with the root that contains the
    /// fragment.
    pub(crate) fn add_presence_exit(&mut self, exit: PresenceExit) {
        let root = self.root_ancestor(exit.fragment);
        self.pipeline
            .roots
            .entry(root)
            .or_default()
            .presence_exits
            .push(exit);
    }

    /// Removes the pending `Presence` exit for `fragment`, if any.
    pub(crate) fn remove_presence_exit(&mut self, fragment: NodeId) {
        self.pipeline.presence_removals.push(fragment);
        for state in self.pipeline.roots.values_mut() {
            state
                .presence_exits
                .retain(|exit| exit.fragment != fragment);
        }
    }

    /// Registers an item exit watch with the root that owns the node.
    pub(crate) fn add_exit_watch(&mut self, watch: ExitWatch) {
        let root = self.root_ancestor(watch.node);
        self.pipeline
            .roots
            .entry(root)
            .or_default()
            .exit_watches
            .push(watch);
    }

    /// Cancels the exit watch for `node`, if any (a revived item).
    pub(crate) fn remove_exit_watch(&mut self, node: NodeId) {
        self.pipeline.exit_removals.push(node);
        for state in self.pipeline.roots.values_mut() {
            state.exit_watches.retain(|watch| watch.node != node);
        }
    }

    /// Returns whether the removed item's top element declares an `exit:`
    /// variant, so its removal plays an exit animation instead of disappearing
    /// immediately. A fragment root (a component scope) delegates to its first
    /// element descendant, matching [`BuildCx::find_first_element`].
    pub(crate) fn declares_exit(&self, id: NodeId) -> bool {
        fn first_element(tree: &UiTree, id: NodeId, depth: usize) -> Option<NodeId> {
            if depth > 1024 {
                return None;
            }
            let node = tree.node(id)?;
            if node.is_element() {
                return Some(id);
            }
            for child in &node.children {
                if let Some(found) = first_element(tree, *child, depth + 1) {
                    return Some(found);
                }
            }
            None
        }
        let Some(element) = first_element(self, id, 0) else {
            return false;
        };
        let Some(node) = self.node(element) else {
            return false;
        };
        node.classes
            .iter()
            .filter_map(ClassBinding::resolved)
            .any(|class| {
                class
                    .decls
                    .iter()
                    .any(|decl| condition_has_exiting(&decl.condition))
            })
    }

    /// Moves `id` into its parent's `exiting_children`, marks the subtree
    /// exiting, and registers an exit watch that removes the node and
    /// disposes `owner` once its exit animations finish. The node leaves the
    /// layout immediately, so siblings close the gap while it fades.
    pub(crate) fn begin_exit(&mut self, id: NodeId, owner: Owner) {
        // Shared elements hand off their bounds at the exit start.
        if !self.reduced_motion {
            let mut subtree = Vec::new();
            self.collect_subtree(id, &mut subtree);
            self.record_shared_elements(&subtree);
        }
        if let Some(parent) = self.node(id).and_then(|node| node.parent) {
            if let Some(parent_node) = self.node_mut(parent) {
                parent_node.children.retain(|child| *child != id);
                if !parent_node.exiting_children.contains(&id) {
                    parent_node.exiting_children.push(id);
                }
            }
            self.mark_node_dirty(
                parent,
                DirtyFlags::CHILDREN | DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::ACCESS,
            );
        }
        self.set_subtree_exiting(id, true);
        // The node moved between the parent's child lists, so the cached
        // subtree lists rebuild.
        self.bump_structure_revision();
        self.add_exit_watch(ExitWatch {
            node: id,
            owner,
            warmup: true,
        });
    }

    /// Revives an exiting node: moves it back into its parent's children,
    /// clears the exiting flag, and cancels the exit watch. The node keeps
    /// its id, and running transitions retarget from the displayed values.
    pub(crate) fn revive_exit(&mut self, id: NodeId) {
        if let Some(parent) = self.node(id).and_then(|node| node.parent) {
            if let Some(parent_node) = self.node_mut(parent) {
                parent_node.exiting_children.retain(|child| *child != id);
                if !parent_node.children.contains(&id) {
                    parent_node.children.push(id);
                }
            }
            self.mark_node_dirty(
                parent,
                DirtyFlags::CHILDREN | DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::ACCESS,
            );
        }
        self.set_subtree_exiting(id, false);
        self.remove_exit_watch(id);
        // The node moved back between the parent's child lists.
        self.bump_structure_revision();
    }

    /// Installs a callback that is invoked once when a frame request turns the tree
    /// from idle to requested.
    ///
    /// Requests from `TreeHandle` (timers, `spawn_local`, effects) can wake the event
    /// loop through this hook. The callback runs after the shared request queue is
    /// released, so it may call back into the tree handle.
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::cell::Cell;
    /// use std::rc::Rc;
    /// use rui_core::tree::UiTree;
    ///
    /// let mut tree = UiTree::new();
    /// let count = Rc::new(Cell::new(0_u32));
    /// let flag = count.clone();
    /// tree.set_frame_request_callback(Rc::new(move || flag.set(flag.get() + 1)));
    /// tree.handle().request_frame();
    /// assert_eq!(count.get(), 1);
    /// ```
    pub fn set_frame_request_callback(&mut self, callback: Rc<dyn Fn()>) {
        self.shared.borrow_mut().frame_callback = Some(callback);
    }

    /// Returns whether reduced motion is active.
    ///
    /// When set, transitions and keyframe animations are skipped and styles jump
    /// directly to their target values. The `motion-reduce:` style variant also
    /// matches while this is active.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let mut tree = UiTree::new();
    /// assert!(!tree.reduced_motion());
    /// tree.set_reduced_motion(true);
    /// assert!(tree.reduced_motion());
    /// ```
    pub fn reduced_motion(&self) -> bool {
        self.reduced_motion
    }

    /// Sets the reduced-motion preference and marks all styles dirty so the
    /// `motion-reduce:` variant re-resolves.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let mut tree = UiTree::new();
    /// tree.set_reduced_motion(true);
    /// assert!(tree.reduced_motion());
    /// ```
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        if self.reduced_motion != reduced {
            self.reduced_motion = reduced;
            self.mark_all_style_dirty();
            self.request_frame_internal();
        }
    }

    /// Returns a reactive signal tracking the effective color scheme.
    ///
    /// The signal is created lazily in the tree owner and updated whenever
    /// the effective scheme changes, whether through a platform report
    /// (`WindowEvent::ThemeChanged`/`SettingsChanged`) or an app override via
    /// [`UiTree::set_color_scheme`]. Reading it inside an effect re-runs the
    /// effect on every scheme change.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::{ColorScheme, UiTree};
    ///
    /// let mut tree = UiTree::new();
    /// let scheme = tree.color_scheme();
    /// assert_eq!(scheme.get(), ColorScheme::Light);
    /// tree.set_color_scheme(Some(ColorScheme::Dark));
    /// assert_eq!(scheme.get(), ColorScheme::Dark);
    /// ```
    pub fn color_scheme(&self) -> crate::reactive::Signal<ColorScheme> {
        color_scheme_signal(&self.shared)
    }

    /// Overrides the effective color scheme. `None` follows the platform
    /// report again.
    ///
    /// When the effective scheme changes, all styles are marked dirty so
    /// `dark:` variants and dark theme colors re-resolve in the next frame,
    /// and the signal from [`UiTree::color_scheme`] is updated.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::{ColorScheme, UiTree};
    ///
    /// let mut tree = UiTree::new();
    /// tree.set_color_scheme(Some(ColorScheme::Dark));
    /// assert_eq!(tree.color_scheme().get(), ColorScheme::Dark);
    /// tree.set_color_scheme(None);
    /// assert_eq!(tree.color_scheme().get(), ColorScheme::Light);
    /// ```
    pub fn set_color_scheme(&mut self, scheme: Option<ColorScheme>) {
        if self.color_scheme_override == scheme {
            return;
        }
        self.color_scheme_override = scheme;
        self.window_commands
            .push(WindowCommand::SetColorScheme(scheme));
        self.apply_color_scheme();
    }

    /// Recomputes the effective color scheme from the platform report and the
    /// app override, and applies it when it changed.
    fn apply_color_scheme(&mut self) {
        let dark = match self.color_scheme_override {
            Some(scheme) => scheme.is_dark(),
            None => self.system_dark_mode,
        };
        if self.dark_mode == dark {
            return;
        }
        self.dark_mode = dark;
        self.mark_all_style_dirty();
        self.request_frame_internal();
        let scheme = ColorScheme::from_dark(dark);
        let signal = {
            let mut shared = self.shared.borrow_mut();
            shared.color_scheme = scheme;
            shared.color_scheme_signal
        };
        if let Some(signal) = signal
            && signal.get_untracked() != scheme
        {
            signal.set(scheme);
        }
    }

    /// Returns a reactive signal tracking whether the window is maximized.
    ///
    /// The signal is updated by [`UiTree::set_window_maximized`] and read by
    /// window-control components to choose between maximize and restore icons.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let mut tree = UiTree::new();
    /// let maximized = tree.window_maximized();
    /// assert!(!maximized.get());
    /// tree.set_window_maximized(true);
    /// assert!(maximized.get());
    /// ```
    pub fn window_maximized(&self) -> crate::reactive::Signal<bool> {
        window_maximized_signal(&self.shared)
    }

    /// Returns a reactive signal tracking whether the window has the keyboard
    /// focus, updated by [`WindowEvent::Focused`] events.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::events::{InputEvent, WindowEvent};
    /// use rui_core::tree::UiTree;
    ///
    /// let mut tree = UiTree::new();
    /// let focused = tree.window_focused();
    /// tree.handle_event(InputEvent::Window(WindowEvent::Focused(false)));
    /// assert!(!focused.get());
    /// ```
    pub fn window_focused(&self) -> crate::reactive::Signal<bool> {
        window_focused_signal(&self.shared)
    }

    fn set_window_focused(&mut self, focused: bool) {
        let signal = {
            let mut shared = self.shared.borrow_mut();
            shared.window_blurred = !focused;
            shared.window_focused_signal
        };
        if let Some(signal) = signal
            && signal.get_untracked() != focused
        {
            signal.set(focused);
        }
    }

    /// Updates the window's maximized state and notifies readers of
    /// [`UiTree::window_maximized`].
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let mut tree = UiTree::new();
    /// tree.set_window_maximized(true);
    /// assert!(tree.window_maximized().get());
    /// ```
    pub fn set_window_maximized(&mut self, maximized: bool) {
        let signal = {
            let mut shared = self.shared.borrow_mut();
            if shared.window_maximized == maximized {
                return;
            }
            shared.window_maximized = maximized;
            shared.window_maximized_signal
        };
        self.request_frame_internal();
        if let Some(signal) = signal
            && signal.get_untracked() != maximized
        {
            signal.set(maximized);
        }
    }

    /// Returns whether any root has running animations.
    ///
    /// Used by the test harness to query "animation done" and by `Presence` to
    /// decide when an exiting subtree can be removed.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// assert!(tree.animations_idle());
    /// ```
    pub fn animations_idle(&self) -> bool {
        self.pipeline
            .roots
            .values()
            .all(|state| state.animations.values().all(|a| a.is_empty()))
    }

    /// Returns whether no finite animation is running in the subtree rooted at
    /// `id`.
    ///
    /// Unlike [`UiTree::animations_idle`], this only inspects the given
    /// subtree, so an unrelated spinner elsewhere does not delay a closing
    /// dialog. Infinite keyframe animations are ignored: they never
    /// finish and must not block removal.
    pub fn subtree_animations_idle(&self, id: NodeId) -> bool {
        let mut stack = vec![id];
        let mut visited = FastSet::default();
        while let Some(current) = stack.pop() {
            if !visited.insert(current) {
                continue;
            }
            for state in self.pipeline.roots.values() {
                if let Some(anims) = state.animations.get(&current) {
                    // Finite transitions block; infinite keyframes do not.
                    if anims.has_finite_running() {
                        return false;
                    }
                }
            }
            if let Some(node) = self.node(current) {
                stack.extend(node.children().iter().copied());
                if let Some(overlay_id) = node.overlay
                    && let Some(content) = self.overlay_content_for(overlay_id)
                {
                    stack.push(content);
                }
            }
        }
        true
    }

    /// Returns whether no finite animation in the subtree rooted at `id` is
    /// still running at `now`.
    ///
    /// Animations whose end time has already passed count as finished even
    /// before the next frame samples them. Infinite keyframe animations are
    /// ignored: they never finish and must not block removal.
    pub fn subtree_animations_idle_at(&self, id: NodeId, now: Instant) -> bool {
        let mut stack = vec![id];
        let mut visited = FastSet::default();
        while let Some(current) = stack.pop() {
            if !visited.insert(current) {
                continue;
            }
            for state in self.pipeline.roots.values() {
                if let Some(anims) = state.animations.get(&current)
                    && anims.has_finite_running_at(now)
                {
                    return false;
                }
            }
            if let Some(node) = self.node(current) {
                stack.extend(node.children().iter().copied());
                if let Some(overlay_id) = node.overlay
                    && let Some(content) = self.overlay_content_for(overlay_id)
                {
                    stack.push(content);
                }
            }
        }
        true
    }

    /// Returns the clipboard object shared with event handlers.
    ///
    /// ```rust
    /// use rui_core::traits::Clipboard;
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// assert_eq!(tree.clipboard().read(), None);
    /// ```
    pub fn clipboard(&self) -> Rc<dyn Clipboard> {
        Rc::clone(&self.clipboard)
    }

    /// Replaces the clipboard implementation used by event handlers.
    ///
    /// ```rust
    /// use std::rc::Rc;
    /// use rui_core::traits::{Clipboard, MemoryClipboard};
    /// use rui_core::tree::UiTree;
    ///
    /// let mut tree = UiTree::new();
    /// let clipboard = Rc::new(MemoryClipboard::new());
    /// clipboard.write("saved");
    /// tree.set_clipboard(clipboard);
    /// assert_eq!(tree.clipboard().read().as_deref(), Some("saved"));
    /// ```
    pub fn set_clipboard(&mut self, clipboard: Rc<dyn Clipboard>) {
        self.clipboard = clipboard;
    }

    /// Installs the image sizer service used to measure replaced elements.
    ///
    /// The layout measure pass asks the sizer for the intrinsic size of
    /// [`NodeKind::Image`] and [`NodeKind::Svg`] nodes. Without a sizer these
    /// nodes measure zero, so images need explicit width and height classes.
    /// Applications install the renderer-backed sizer from
    /// `rui_render::image_sizer`.
    ///
    /// ```rust
    /// use std::rc::Rc;
    /// use rui_core::geom::Size;
    /// use rui_core::scene::ImageSource;
    /// use rui_core::tree::UiTree;
    ///
    /// let mut tree = UiTree::new();
    /// tree.set_image_sizer(Rc::new(|source: &ImageSource| {
    ///     let _ = source;
    ///     Some(Size::new(64.0, 32.0))
    /// }));
    /// ```
    pub fn set_image_sizer(&mut self, sizer: ImageSizer) {
        self.image_sizer = Some(sizer);
    }

    /// Marks image nodes using any of `sources` dirty for layout and paint.
    ///
    /// Called when a late file load or retry changes the intrinsic size of a
    /// source, so an image without explicit dimensions is measured again.
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::sync::Arc;
    /// use rui_core::scene::ImageSource;
    /// use rui_core::tree::UiTree;
    ///
    /// let mut tree = UiTree::new();
    /// tree.invalidate_images(&[ImageSource::File(Arc::from("photo.png"))]);
    /// ```
    pub fn invalidate_images(&mut self, sources: &[ImageSource]) {
        if sources.is_empty() {
            return;
        }
        let matched: Vec<NodeId> = self
            .nodes
            .iter()
            .flatten()
            .filter_map(|node| match &node.kind {
                NodeKind::Image { src, .. } => {
                    let src = untrack(|| src.get());
                    let source = ImageSource::from(src);
                    sources
                        .iter()
                        .any(|changed| changed == &source)
                        .then_some(node.id)
                }
                _ => None,
            })
            .collect();
        for id in matched {
            self.mark_node_dirty(
                id,
                DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::ACCESS,
            );
        }
    }

    /// Returns the editor factory, if one was installed.
    ///
    /// Primitives create their [`TextEditor`](crate::traits::TextEditor)
    /// instances through this factory while mounting. App runners install the
    /// backend factory before mounting the root view.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// assert!(tree.editor_factory().is_none());
    /// ```
    pub fn editor_factory(&self) -> Option<Rc<dyn EditorFactory>> {
        self.editor_factory.clone()
    }

    /// Returns whether the focused node is an editable text field, so app
    /// runners can enable IME input for the window exactly while a field that
    /// accepts text has focus. Read-only and disabled fields do not allow IME.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// tree.mount_view(div());
    /// assert!(!tree.ime_allowed());
    /// ```
    pub fn ime_allowed(&self) -> bool {
        let Some(focused) = self.focus.focused() else {
            return false;
        };
        let Some(node) = self.node(focused) else {
            return false;
        };
        if node.editor().is_none() || node.is_disabled() {
            return false;
        }
        !node
            .attribute("data-readonly")
            .is_some_and(|value| value == "true")
    }

    /// Installs the editor factory used by primitives that mount editors.
    ///
    /// ```rust
    /// use std::rc::Rc;
    /// use rui_core::traits::{EditorFactory, TextEditor};
    /// use rui_core::tree::UiTree;
    ///
    /// struct StubFactory;
    /// impl EditorFactory for StubFactory {
    ///     fn create_editor(&self) -> Box<dyn TextEditor> {
    ///         unimplemented!("stub factory")
    ///     }
    /// }
    ///
    /// let mut tree = UiTree::new();
    /// tree.set_editor_factory(Rc::new(StubFactory));
    /// assert!(tree.editor_factory().is_some());
    /// ```
    pub fn set_editor_factory(&mut self, factory: Rc<dyn EditorFactory>) {
        self.editor_factory = Some(factory);
    }

    /// Attaches or detaches the text editor of a node.
    ///
    /// Editor nodes are measured, painted, and described to assistive technology
    /// from the editor state. Attaching marks the node dirty for layout, paint,
    /// and accessibility so the next frame picks the editor up.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// tree.set_editor(root, None);
    /// assert!(tree.node(root).unwrap().editor().is_none());
    /// ```
    pub fn set_editor(&mut self, node: NodeId, editor: Option<EditorHandle>) {
        let exists = if let Some(target) = self.node_mut(node) {
            target.editor = editor;
            true
        } else {
            false
        };
        if exists {
            self.mark_node_dirty(
                node,
                DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::ACCESS,
            );
        }
    }

    /// Removes and returns the window commands queued by event handlers.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let mut tree = UiTree::new();
    /// assert!(tree.take_window_commands().is_empty());
    /// ```
    pub fn take_window_commands(&mut self) -> Vec<WindowCommand> {
        {
            let mut shared = self.shared.borrow_mut();
            let pending = std::mem::take(&mut shared.window_command_requests);
            self.window_commands.extend(pending);
        }
        std::mem::take(&mut self.window_commands)
    }

    /// Returns the node that currently captures the pointer, if any.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// assert_eq!(tree.pointer_capture(), None);
    /// ```
    pub fn pointer_capture(&self) -> Option<NodeId> {
        self.pointer_capture
    }

    /// Returns the root node, if a view has been mounted.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert_eq!(tree.root(), Some(root));
    /// ```
    pub fn root(&self) -> Option<NodeId> {
        self.roots.first().copied()
    }

    /// Returns all root nodes, in mount order.
    ///
    /// Multiple roots are additional document roots inside the same window; use one
    /// `UiTree` per window because hit testing, focus, hover, and forced frames are
    /// shared across roots. Each root can be advanced with [`UiTree::frame_root`].
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let first = tree.mount_root(div());
    /// let second = tree.mount_root(div());
    /// assert_eq!(tree.roots(), &[first, second]);
    /// assert_eq!(tree.root(), Some(first));
    /// ```
    pub fn roots(&self) -> &[NodeId] {
        &self.roots
    }

    /// Mounts a view as a new document root without removing existing roots.
    ///
    /// Use one `UiTree` per window: multiple roots share hit testing, focus, hover,
    /// and forced frames, so they are only suitable for several document roots in the
    /// same window.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_root(div());
    /// assert_eq!(tree.root(), Some(root));
    /// ```
    pub fn mount_root(&mut self, view: impl View) -> NodeId {
        let owner = self.owner.clone();
        let id = owner.with(|| {
            let mut cx = BuildCx::new(self);
            untrack(|| view.mount(&mut cx))
        });
        self.bump_hit_revision();
        self.roots.push(id);
        self.bump_structure_revision();
        self.request_frame_internal();
        id
    }

    /// Mounts a view as the new document root, replacing any previous tree.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert!(tree.node(root).is_some());
    /// ```
    pub fn mount_view(&mut self, view: impl View) -> NodeId {
        self.reset_tree();
        let owner = self.owner.clone();
        let id = owner.with(|| {
            let mut cx = BuildCx::new(self);
            untrack(|| view.mount(&mut cx))
        });
        self.bump_hit_revision();
        self.roots.push(id);
        self.bump_structure_revision();
        id
    }

    fn reset_tree(&mut self) {
        for index in 0..self.nodes.len() {
            if let Some(mut node) = self.nodes[index].take() {
                dispose_node(&mut node);
                self.node_generations[index] = self.node_generations[index].wrapping_add(1);
                self.free_node_slots.push(index);
            }
        }
        self.bump_hit_revision();
        self.roots.clear();
        self.dirty_nodes.clear();
        self.canvas_nodes.clear();
        self.focus = FocusManager::new();
        self.hovered = None;
        self.pressed = None;
        self.pointer_capture = None;
        self.shared.borrow_mut().pointer_capture = None;
        self.pointer_down = None;
        self.drag = None;
        self.click = None;
        self.touch_scroll = false;
        self.file_drag = None;
        self.suspended_focus = None;
        self.text_selection.reset();
        self.focus_dispatch_depth = 0;
        self.overlay_root = None;
        self.retired_signals.extend(
            self.overlay_entries
                .drain(..)
                .map(|entry| entry.position_signal.entity_id()),
        );
        self.shortcut_registry.borrow_mut().clear();
        self.overlay_next_id = 0;
        self.explicit_scroll_locks = 0;
        self.scroll_lock_count = 0;
        self.event_dismissed.clear();
        self.shared.borrow_mut().scroll_lock_count = 0;
        // Retire the per-node signals like release_node_slot does; the nodes
        // they belong to are gone, so nothing may keep reading them.
        {
            let mut shared = self.shared.borrow_mut();
            self.retired_signals.extend(
                shared
                    .scroll_metrics_signals
                    .drain()
                    .map(|(_, signal)| signal.entity_id()),
            );
            self.retired_signals.extend(
                shared
                    .size_signals
                    .drain()
                    .map(|(_, signal)| signal.entity_id()),
            );
            shared.layout_origins.clear();
        }
        self.sticky_node_count = 0;
        let next_pipeline = self.pipeline.reset_for_new_tree();
        self.pipeline = next_pipeline;
        self.force_frame = true;
        self.force_frame_changed = true;
        let focused_signal = {
            let mut shared = self.shared.borrow_mut();
            shared.invalidations.clear();
            shared.focus_requests.clear();
            shared.scroll_requests.clear();
            shared.child_updates.clear();
            shared.window_command_requests.clear();
            shared.boxes.clear();
            shared.frame_requested = false;
            shared.change_requested = false;
            shared.frame_notified = false;
            shared.focused_ancestors.clear();
            shared.focus_visible = false;
            shared.focused_node_signal
        };
        if let Some(signal) = focused_signal {
            let _ = signal.try_set(None);
        }
        self.bump_structure_revision();
    }

    /// Returns the latent root of the overlay layer, if a portal was mounted.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// tree.mount_view(div());
    /// assert!(tree.overlay_root().is_none());
    /// ```
    pub fn overlay_root(&self) -> Option<NodeId> {
        self.overlay_root
    }

    /// Returns whether the overlay root needs to be framed, including cleanup
    /// work after the last overlay closed.
    pub(crate) fn overlay_has_work(&self) -> bool {
        let Some(root) = self.overlay_root else {
            return false;
        };
        if !self.overlay_entries.is_empty() {
            return true;
        }
        if self
            .node(root)
            .is_some_and(|node| !node.dirty.is_empty() || node.paint_subtree_dirty)
        {
            return true;
        }
        self.pipeline
            .roots
            .get(&root)
            .is_some_and(|state| state.has_cleanup_work())
    }

    /// Updates the dismiss configuration of an overlay layer.
    ///
    /// Returns true when the overlay exists.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::{DismissConfig, OverlayId};
    /// use rui_core::tree::UiTree;
    ///
    /// let mut tree = UiTree::new();
    /// assert!(!tree.configure_overlay_dismiss(OverlayId(1), DismissConfig::default()));
    /// ```
    pub fn configure_overlay_dismiss(&mut self, id: OverlayId, mut config: DismissConfig) -> bool {
        if let Some(entry) = self.overlay_entries.iter_mut().find(|entry| entry.id == id) {
            let mut ignored = std::mem::take(&mut entry.dismiss.outside_ignore);
            ignored.append(&mut config.outside_ignore);
            config.outside_ignore = ignored;
            entry.dismiss = config;
            true
        } else {
            false
        }
    }

    /// Pushes a focus scope rooted at a node.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::focus::FocusScope;
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// tree.push_focus_scope(FocusScope::new(1).trapping(), root);
    /// assert!(tree.focus().top_scope().is_some());
    /// ```
    pub fn push_focus_scope(&mut self, scope: FocusScope, root: NodeId) {
        if self.node(root).is_some() {
            self.focus.push_scope_for(scope, root);
        }
    }

    /// Removes a focus scope by identifier and restores focus if requested.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let mut tree = UiTree::new();
    /// assert!(tree.pop_focus_scope(99).is_none());
    /// ```
    pub fn pop_focus_scope(&mut self, scope_id: u64) -> Option<FocusScope> {
        let (scope, restore) = self.focus.remove_scope_by_id(scope_id)?;
        if scope.restore_on_exit {
            let mut closing = FastSet::default();
            if let Some(root) = restore.as_ref().and_then(|restore| restore.scope_root)
                && self.node(root).is_some()
            {
                let mut ids = Vec::new();
                self.collect_subtree(root, &mut ids);
                closing.extend(ids);
            }
            self.apply_focus_restore(restore, &closing);
        }
        Some(scope)
    }

    fn node_is_logically_attached(&self, id: NodeId) -> bool {
        let mut current = Some(id);
        let mut top = id;
        let mut guard = 0_usize;
        while let Some(check) = current {
            let Some(node) = self.node(check) else {
                return false;
            };
            top = check;
            guard += 1;
            if guard > self.nodes.len() + 1 {
                return false;
            }
            current = node.logical_parent.or(node.parent);
        }
        self.roots.contains(&top) || self.overlay_root == Some(top)
    }

    fn focus_restore_target_valid(&self, id: NodeId) -> bool {
        let Some(node) = self.node(id) else {
            return false;
        };
        if node.is_disabled() {
            return false;
        }
        let mut current = Some(id);
        let mut top = id;
        let mut guard = 0_usize;
        while let Some(check) = current {
            let Some(current_node) = self.node(check) else {
                return false;
            };
            if current_node.computed_style.display == Display::None || current_node.presence_exiting
            {
                return false;
            }
            top = check;
            guard += 1;
            if guard > self.nodes.len() + 1 {
                return false;
            }
            current = current_node.parent;
        }
        self.roots.contains(&top) || self.overlay_root == Some(top)
    }

    /// Returns focus to the saved target only when focus is inside the closed
    /// subtree or empty, or when the focused node outside is no longer a valid
    /// focusable target. A valid focused node outside the closing subtree keeps
    /// focus.
    fn apply_focus_restore(
        &mut self,
        restore: Option<FocusRestore>,
        closing: &FastSet<NodeId>,
    ) -> bool {
        let Some(restore) = restore else {
            return false;
        };
        if let Some(current) = self.focus.focused()
            && !closing.contains(&current)
            && self.focus_restore_target_valid(current)
            && self.node(current).is_some_and(|node| node.is_focusable())
        {
            return false;
        }
        let input = synthetic_input();
        let target = restore
            .target
            .filter(|id| self.focus_restore_target_valid(*id));
        let via_keyboard = restore.focus_visible && target.is_some();
        self.set_focus_inner(target, via_keyboard, &input, true)
    }

    /// Focuses the first tabbable node inside the subtree rooted at the node.
    ///
    /// Returns the focused node, or None when the subtree has no tabbable node.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert!(tree.focus_first_in(root).is_none());
    /// ```
    pub fn focus_first_in(&mut self, root: NodeId) -> Option<NodeId> {
        let mut collected = Vec::new();
        let mut order = 0_usize;
        let mut visited = FastSet::default();
        self.collect_tabbables_in(root, &mut collected, &mut order, &mut visited, &mut None);
        collected.sort_by_key(|(tab_index, document_order, _)| {
            let positive = *tab_index > 0;
            (
                if positive { 0_u8 } else { 1_u8 },
                *tab_index,
                *document_order,
            )
        });
        let target = collected.first().map(|(_, _, id)| *id)?;
        let input = synthetic_input();
        self.set_focus(Some(target), !self.pointer_modality, &input);
        Some(target)
    }

    pub(crate) fn overlay_entry_index(&self, id: OverlayId) -> Option<usize> {
        self.overlay_entries.iter().position(|entry| entry.id == id)
    }

    pub(crate) fn overlay_content_for(&self, id: OverlayId) -> Option<NodeId> {
        self.overlay_entries
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.content)
    }

    fn ensure_overlay_root(&mut self) -> NodeId {
        if let Some(root) = self.overlay_root
            && self.node(root).is_some()
        {
            return root;
        }
        let root = self.create_node(NodeKind::Fragment);
        self.overlay_root = Some(root);
        self.bump_structure_revision();
        root
    }

    pub(crate) fn mount_overlay(&mut self, config: OverlayMountConfig) -> OverlayMount {
        let root = self.ensure_overlay_root();
        self.overlay_next_id += 1;
        let id = OverlayId(self.overlay_next_id);
        let layer = self.create_node(NodeKind::Element {
            tag: Cow::Borrowed("div"),
        });
        if let Some(node) = self.node_mut(layer) {
            node.inline_style = layer_inline_style(config.modal);
        }
        let content = self.create_node(NodeKind::Element {
            tag: Cow::Borrowed("div"),
        });
        let position_signal = {
            let owner = self.owner.clone();
            owner.with(|| crate::reactive::signal(None::<PositionResult>))
        };
        let positioned = !matches!(config.anchor, AnchorSource::None);
        // Until the first layout the requested side stands in for the resolved
        // one, so an entrance animation starts from the right direction.
        let requested = config.options.placement;
        let match_anchor_width = config.options.match_anchor_width;
        if let Some(node) = self.node_mut(content) {
            node.classes.push(ClassBinding::always(config.class));
            if positioned {
                node.classes
                    .push(ClassBinding::always(Prop::closure(move || {
                        portal_position_class(position_signal.get(), match_anchor_width)
                    })));
                node.attributes.push(crate::tree::AttributeBinding::new(
                    "data-side",
                    Prop::closure(move || {
                        position_signal
                            .get()
                            .map_or(requested.side, |result| result.side)
                            .as_str()
                            .to_string()
                            .into()
                    }),
                ));
                node.attributes.push(crate::tree::AttributeBinding::new(
                    "data-align",
                    Prop::closure(move || {
                        position_signal
                            .get()
                            .map_or(requested.align, |result| result.align)
                            .as_str()
                            .to_string()
                            .into()
                    }),
                ));
            }
            if config.modal {
                node.attributes.push(AttributeBinding::new(
                    "tabindex",
                    Prop::Value(Some(String::from("-1"))),
                ));
            }
            node.attributes.extend(config.attrs);
            node.logical_parent = Some(config.placeholder);
            node.test_id = config.test_id.clone();
            node.role = config.role;
        }
        if let Some(node) = self.node_mut(config.placeholder) {
            node.overlay = Some(id);
        }
        self.set_parent_and_append(root, layer);
        self.set_parent_and_append(layer, content);
        let context = OverlayContext::new(id, config.modal, position_signal);
        self.bump_hit_revision();
        self.overlay_entries.push(OverlayEntry {
            id,
            placeholder: config.placeholder,
            layer,
            content,
            modal: config.modal,
            priority: config.priority,
            anchor: config.anchor,
            options: config.options,
            position: None,
            position_signal,
            dismiss: config.dismiss,
            trap_focus: config.trap_focus,
            restore_focus: config.restore_focus,
            auto_focus: config.auto_focus,
            scope_active: false,
            scroll_locked: false,
            last_anchor: None,
            last_viewport: None,
            awaiting_natural_measure: false,
            position_changed_since_scan: false,
            measuring: false,
            natural_size: None,
        });
        let index = self.overlay_entries.len() - 1;
        // The scope is pushed before the portal mounts its children so the
        // saved focus is the state before the layer existed and nested scopes
        // created by children sit above this one.
        self.push_overlay_scope(index);
        self.sync_overlay_layer_order();
        OverlayMount {
            id,
            content,
            context,
        }
    }

    fn push_overlay_scope(&mut self, index: usize) {
        let Some(entry) = self.overlay_entries.get(index) else {
            return;
        };
        if entry.scope_active || (!entry.trap_focus && !entry.restore_focus) {
            return;
        }
        let content = entry.content;
        let trap_focus = entry.trap_focus;
        let restore_focus = entry.restore_focus;
        let mut scope = FocusScope::new(content.0);
        if trap_focus {
            scope = scope.trapping();
        }
        if restore_focus {
            scope = scope.restoring();
        }
        self.push_focus_scope(scope, content);
        self.overlay_entries[index].scope_active = true;
    }

    fn lock_overlay_scroll(&mut self, index: usize) {
        let Some(entry) = self.overlay_entries.get(index) else {
            return;
        };
        if !entry.modal || entry.scroll_locked {
            return;
        }
        self.overlay_entries[index].scroll_locked = true;
        self.scroll_lock_count += 1;
        self.shared.borrow_mut().scroll_lock_count = self.scroll_lock_count;
        self.mark_all_access_dirty();
    }

    fn unlock_overlay_scroll(&mut self, index: usize) {
        let Some(entry) = self.overlay_entries.get(index) else {
            return;
        };
        if !entry.scroll_locked {
            return;
        }
        self.overlay_entries[index].scroll_locked = false;
        self.scroll_lock_count = self.scroll_lock_count.saturating_sub(1);
        self.shared.borrow_mut().scroll_lock_count = self.scroll_lock_count;
        self.mark_all_access_dirty();
    }

    fn auto_focus_overlay(&mut self, index: usize) {
        let Some(entry) = self.overlay_entries.get(index) else {
            return;
        };
        if !entry.auto_focus {
            return;
        }
        let content = entry.content;
        let modal = entry.modal;
        if self
            .focus
            .focused()
            .is_some_and(|focused| self.node(focused).is_some() && self.is_within(focused, content))
        {
            return;
        }
        if self.focus_first_in(content).is_none() && modal {
            let input = synthetic_input();
            self.set_focus(Some(content), !self.pointer_modality, &input);
        }
    }

    fn sync_overlay_layer_order(&mut self) {
        let Some(root) = self.overlay_root.filter(|root| self.node(*root).is_some()) else {
            return;
        };
        let mut normal = Vec::new();
        let mut notifications = Vec::new();
        for entry in &self.overlay_entries {
            match entry.priority {
                OverlayPriority::Normal => normal.push(entry.layer),
                OverlayPriority::Notification => notifications.push(entry.layer),
            }
        }
        normal.extend(notifications);
        if self.node(root).is_some_and(|node| node.children == normal) {
            return;
        }
        if let Some(node) = self.node_mut(root) {
            node.children = normal;
        }
        self.bump_structure_revision();
        self.mark_node_dirty(root, DirtyFlags::PAINT | DirtyFlags::ACCESS);
    }

    pub(crate) fn finish_overlay(&mut self, id: OverlayId) {
        let Some(index) = self.overlay_entry_index(id) else {
            return;
        };
        self.lock_overlay_scroll(index);
        self.auto_focus_overlay(index);
        self.request_frame_internal();
    }

    pub(crate) fn sync_overlay_dirty(&mut self, viewport: Size) {
        let mut marks = Vec::new();
        let count = self.overlay_entries.len();
        for index in 0..count {
            let anchor = self.overlay_entries[index].anchor.clone();
            if matches!(anchor, AnchorSource::None) {
                continue;
            }
            let Some(anchor) = self.overlay_anchor_rect(&anchor, None) else {
                continue;
            };
            let entry = &mut self.overlay_entries[index];
            if entry.last_anchor != Some(anchor) || entry.last_viewport != Some(viewport) {
                // The size limit of the old viewport must not shape the size
                // that decides about the side in the new one.
                let viewport_changed = entry.last_viewport != Some(viewport);
                let remeasure = viewport_changed && entry.position.is_some();
                if remeasure {
                    // Drop the position inside the measuring window, so the
                    // natural pass neither writes the uncapped layout back,
                    // publishes uncapped metrics, nor clamps scroll offsets
                    // against the uncapped viewport.
                    entry.position = None;
                    entry.awaiting_natural_measure = true;
                    entry.measuring = true;
                    entry.natural_size = None;
                } else if viewport_changed {
                    entry.position = None;
                }
                entry.last_anchor = Some(anchor);
                entry.last_viewport = Some(viewport);
                marks.push((entry.content, remeasure));
            }
        }
        for (node, remeasure) in marks {
            self.mark_node_dirty(
                node,
                if remeasure {
                    DirtyFlags::STYLE | DirtyFlags::LAYOUT
                } else {
                    DirtyFlags::STYLE | DirtyFlags::PAINT
                },
            );
        }
    }

    fn overlay_anchor_rect(
        &self,
        source: &AnchorSource,
        framing: Option<&FastMap<NodeId, NodeAnimations>>,
    ) -> Option<Rect> {
        match source {
            AnchorSource::None => None,
            AnchorSource::Rect(rect) => Some(*rect),
            AnchorSource::Point(point) => Some(Rect::from_origin_size(*point, Size::ZERO)),
            AnchorSource::Node(node) => self.node_anchor_aabb(*node, framing),
            AnchorSource::NodeRef(node_ref) => {
                let node = node_ref.id()?;
                self.node_anchor_aabb(node, framing)
            }
        }
    }

    /// Returns whether the entry's anchor still resolves to a rectangle. A
    /// dropped position can only be placed again while the anchor resolves,
    /// so a re-measure drop without one keeps the last position instead.
    fn overlay_anchor_resolves(&self, index: usize) -> bool {
        let anchor = &self.overlay_entries[index].anchor;
        !matches!(anchor, AnchorSource::None) && self.overlay_anchor_rect(anchor, None).is_some()
    }

    fn node_anchor_aabb(
        &self,
        node_id: NodeId,
        framing: Option<&FastMap<NodeId, NodeAnimations>>,
    ) -> Option<Rect> {
        let node = self.node(node_id)?;
        let size = node.bounds.size;
        let local_to_window = match framing {
            Some(animations) => self
                .window_to_local_affine_framing(node_id, animations)
                .and_then(Affine::inverse),
            None => self
                .window_to_local_affine(node_id)
                .and_then(Affine::inverse),
        };
        let Some(local_to_window) = local_to_window else {
            return self.scrolled_bounds(node_id);
        };
        let corners = [
            local_to_window.transform_point(Point::new(0.0, 0.0)),
            local_to_window.transform_point(Point::new(size.width, 0.0)),
            local_to_window.transform_point(Point::new(size.width, size.height)),
            local_to_window.transform_point(Point::new(0.0, size.height)),
        ];
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for corner in corners {
            min_x = min_x.min(corner.x);
            min_y = min_y.min(corner.y);
            max_x = max_x.max(corner.x);
            max_y = max_y.max(corner.y);
        }
        Some(Rect::from_min_max(
            Point::new(min_x, min_y),
            Point::new(max_x, max_y),
        ))
    }

    pub(crate) fn resolve_overlay_positions(
        &mut self,
        viewport: Size,
        framing: &FastMap<NodeId, NodeAnimations>,
    ) -> bool {
        let count = self.overlay_entries.len();
        let mut changed_any = false;
        for index in 0..count {
            let (content, anchor_source, options, previous) = {
                let entry = &self.overlay_entries[index];
                (
                    entry.content,
                    entry.anchor.clone(),
                    entry.options,
                    entry.position,
                )
            };
            if matches!(anchor_source, AnchorSource::None) {
                continue;
            }
            let Some(anchor_rect) = self.overlay_anchor_rect(&anchor_source, Some(framing)) else {
                continue;
            };
            let Some(content_node) = self.node(content) else {
                continue;
            };
            // Hidden content has no size. Forgetting its position also drops
            // the size limit derived from it, so the content is measured at
            // its natural size when it opens and can flip to a larger side.
            if content_node.computed_style.display == Display::None {
                self.overlay_entries[index].position = None;
                continue;
            }
            // A re-measure was requested: wait until the style pass stripped
            // the imposed max-size (it clears STYLE when it re-resolves), so
            // this layout measured the natural size without the limit.
            let style_dirty = content_node.dirty.intersects(DirtyFlags::STYLE);
            let bounds_size = content_node.bounds.size;
            let measuring = self.overlay_entries[index].measuring;
            let natural_size = self.overlay_entries[index].natural_size;
            if self.overlay_entries[index].awaiting_natural_measure && style_dirty {
                continue;
            }
            self.overlay_entries[index].awaiting_natural_measure = false;
            // While measuring, the node bounds still hold the last constrained
            // layout (the natural pass does not write back), so place from the
            // captured natural size instead.
            let size = if measuring {
                natural_size.unwrap_or(bounds_size)
            } else {
                bounds_size
            };
            let result = compute_position(Anchor::Rect(anchor_rect), size, &options, viewport);
            let position_changed = previous != Some(result);
            if position_changed {
                self.overlay_entries[index].position = Some(result);
                self.overlay_entries[index].position_changed_since_scan = true;
                let signal = self.overlay_entries[index].position_signal;
                if signal.get_untracked() != Some(result) {
                    signal.set(Some(result));
                }
                changed_any = true;
            }
            // While measuring, the bounds must keep showing the last
            // constrained layout until the constrained pass writes back, so
            // the subtree is not shifted yet.
            if !measuring {
                let current_bounds = self
                    .node(content)
                    .map(|node| node.bounds)
                    .unwrap_or(Rect::ZERO);
                if current_bounds != result.rect {
                    let delta = Point::new(
                        result.rect.origin.x - current_bounds.origin.x,
                        result.rect.origin.y - current_bounds.origin.y,
                    );
                    self.shift_node_subtree(content, delta, Some(result.rect.size));
                }
            }
            if position_changed {
                self.mark_node_dirty(
                    content,
                    DirtyFlags::STYLE | DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::ACCESS,
                );
            }
        }
        changed_any
    }

    pub(crate) fn apply_overlay_constraints(&mut self, viewport: Size) {
        // When the content changed while a size limit was active, the capped
        // layout can hide the natural size (flex children shrink instead of
        // overflowing), so the side must be decided from a fresh unconstrained
        // measurement. Drop the position and the limit; the style pass strips
        // the imposed max-size, the next layout measures without it, and
        // resolve_overlay_positions places and constrains again.
        for index in 0..self.overlay_entries.len() {
            let changed_since_scan = self.overlay_entries[index].position_changed_since_scan;
            self.overlay_entries[index].position_changed_since_scan = false;
            if self.overlay_entries[index].position.is_none()
                || self.overlay_entries[index].awaiting_natural_measure
            {
                continue;
            }
            let content = self.overlay_entries[index].content;
            let mut ids = Vec::new();
            self.collect_subtree(content, &mut ids);
            let mut external_dirt = false;
            for (position, id) in ids.iter().enumerate() {
                let Some(node) = self.node(*id) else {
                    continue;
                };
                let layout_dirt = node.layout_style_dirty
                    || node
                        .dirty
                        .intersects(DirtyFlags::LAYOUT | DirtyFlags::CHILDREN);
                if !layout_dirt {
                    continue;
                }
                if position == 0
                    && changed_since_scan
                    && !node.dirty.intersects(DirtyFlags::CHILDREN)
                {
                    // Layout dirt on the content node itself that the position
                    // update caused (new insets, stripped limit) is not an
                    // external change. Overlay marks never touch descendants
                    // or set CHILDREN on the content node.
                    continue;
                }
                external_dirt = true;
                break;
            }
            if external_dirt {
                // A dropped position can only be placed again while the
                // anchor resolves. Without one, keep the last valid position
                // and limit so the content keeps updating against them
                // instead of freezing in a measuring window that nothing
                // settles.
                if !self.overlay_anchor_resolves(index) {
                    continue;
                }
                self.overlay_entries[index].position = None;
                self.overlay_entries[index].awaiting_natural_measure = true;
                self.overlay_entries[index].measuring = true;
                self.overlay_entries[index].natural_size = None;
                // STYLE forces the style pass to strip the imposed max-size;
                // LAYOUT keeps the frame loop running until the re-measure.
                self.mark_node_dirty(content, DirtyFlags::STYLE | DirtyFlags::LAYOUT);
            }
        }
        let mut changed = Vec::new();
        let constraints: Vec<(NodeId, Size)> = self
            .overlay_entries
            .iter()
            .filter_map(|entry| {
                entry
                    .position
                    .map(|result| (entry.content, result.max_size))
            })
            .collect();
        for (content, max_size) in constraints {
            let Some(node) = self.node_mut(content) else {
                continue;
            };
            let max_width = overlay_limit(
                node.computed_style.max_width,
                max_size.width,
                viewport.width,
            );
            let max_height = overlay_limit(
                node.computed_style.max_height,
                max_size.height,
                viewport.height,
            );
            if node.computed_style.max_width != max_width
                || node.computed_style.max_height != max_height
            {
                let style = Rc::make_mut(&mut node.computed_style);
                style.max_width = max_width;
                style.max_height = max_height;
                changed.push(content);
            }
        }
        for id in changed {
            self.set_layout_style_dirty(id, true);
            self.mark_node_dirty(id, DirtyFlags::LAYOUT);
        }
    }

    /// Content nodes of overlay entries that are currently measured naturally
    /// (re-measure triggered, position dropped). The layout pass for these
    /// subtrees runs without the size limit and must not write back, clamp,
    /// or publish until the constrained layout has run again.
    pub(crate) fn natural_measuring_content(&self) -> Vec<NodeId> {
        self.overlay_entries
            .iter()
            .filter(|entry| entry.measuring && entry.position.is_none())
            .map(|entry| entry.content)
            .collect()
    }

    /// Content nodes of all overlay entries whose re-measure has not settled
    /// yet (the constrained layout for the new position has not run).
    pub(crate) fn measuring_content(&self) -> Vec<NodeId> {
        self.overlay_entries
            .iter()
            .filter(|entry| entry.measuring)
            .map(|entry| entry.content)
            .collect()
    }

    /// Collects the subtree ids of the given content nodes into a set.
    fn content_subtree_set(&self, content: &[NodeId]) -> FastSet<NodeId> {
        let mut set = FastSet::default();
        for root in content {
            let mut ids = Vec::new();
            self.collect_subtree(*root, &mut ids);
            set.extend(ids);
        }
        set
    }

    /// Captures the natural size the layout pass measured for a content node
    /// whose write-back is skipped while it is measured naturally.
    pub(crate) fn note_natural_size(&mut self, content: NodeId, size: Size) {
        for entry in &mut self.overlay_entries {
            if entry.measuring && entry.position.is_none() && entry.content == content {
                entry.natural_size = Some(size);
            }
        }
    }

    /// Ends the natural measuring window for entries whose new position is
    /// set and whose constrained layout just ran. Called by the frame pipeline
    /// after the layout block of the overlay root.
    pub(crate) fn settle_overlay_measuring(&mut self, layout_ran: bool) {
        if !layout_ran {
            return;
        }
        for entry in &mut self.overlay_entries {
            if entry.measuring && entry.position.is_some() {
                entry.measuring = false;
                entry.natural_size = None;
            }
        }
    }

    /// Returns whether the node lies inside the content subtree of an overlay
    /// entry that is still being measured naturally.
    pub(crate) fn in_measuring_subtree(&self, id: NodeId) -> bool {
        let content = self.measuring_content();
        if content.is_empty() {
            return false;
        }
        let mut current = Some(id);
        let mut guard = 0_usize;
        while let Some(node_id) = current {
            if content.contains(&node_id) {
                return true;
            }
            guard += 1;
            if guard > self.nodes.len() + 1 {
                return false;
            }
            current = self.node(node_id).and_then(|node| node.parent);
        }
        false
    }

    fn shift_node_subtree(&mut self, root: NodeId, delta: Point, new_size: Option<Size>) {
        let mut ids = Vec::new();
        self.collect_subtree(root, &mut ids);
        self.bump_hit_revision();
        for id in ids {
            if let Some(node) = self.node_mut(id) {
                if id == root {
                    let origin = Point::new(
                        node.bounds.origin.x + delta.x,
                        node.bounds.origin.y + delta.y,
                    );
                    let size = new_size.unwrap_or(node.bounds.size);
                    node.bounds = Rect::from_origin_size(origin, size);
                } else {
                    node.bounds.origin = Point::new(
                        node.bounds.origin.x + delta.x,
                        node.bounds.origin.y + delta.y,
                    );
                }
            }
            self.mark_node_dirty(id, DirtyFlags::PAINT | DirtyFlags::ACCESS);
        }
        self.mark_paint_ancestors(root);
    }

    fn entry_exiting(&self, index: usize) -> bool {
        let Some(entry) = self.overlay_entries.get(index) else {
            return false;
        };
        [entry.placeholder, entry.layer, entry.content]
            .into_iter()
            .any(|id| self.node(id).is_some_and(|node| node.presence_exiting))
    }

    /// Returns whether the portal content of an entry is hidden with
    /// `display: none`. Such a layer neither paints nor hit-tests; it must
    /// also not sit in the dismissal, modal, or focus-outside stack.
    fn entry_hidden(&self, index: usize) -> bool {
        let Some(entry) = self.overlay_entries.get(index) else {
            return false;
        };
        self.node(entry.content)
            .is_some_and(|node| node.computed_style.display == Display::None)
    }

    /// Returns whether an overlay entry currently takes part in layering.
    fn entry_inactive(&self, index: usize) -> bool {
        self.entry_exiting(index) || self.entry_hidden(index)
    }

    fn is_within_physical(&self, node: NodeId, ancestor: NodeId) -> bool {
        let mut current = Some(node);
        let mut guard = 0_usize;
        while let Some(id) = current {
            if id == ancestor {
                return true;
            }
            guard += 1;
            if guard > self.nodes.len() + 1 {
                return false;
            }
            current = self.node(id).and_then(|node| node.parent);
        }
        false
    }

    fn is_in_notification_layer(&self, node: NodeId) -> bool {
        self.overlay_entries
            .iter()
            .enumerate()
            .any(|(index, entry)| {
                entry.priority == OverlayPriority::Notification
                    && !self.entry_inactive(index)
                    && self.is_within_physical(node, entry.layer)
            })
    }

    fn dismissed_by_outside_ignored(&self, entry: &OverlayEntry, node: NodeId) -> bool {
        entry
            .dismiss
            .outside_ignore
            .iter()
            .filter_map(|target| target.id())
            .any(|ignored| self.is_within(node, ignored) || self.is_within_physical(node, ignored))
    }

    pub(crate) fn has_modal_overlay(&self) -> bool {
        self.overlay_entries
            .iter()
            .enumerate()
            .any(|(index, entry)| {
                entry.modal
                    && entry.priority == OverlayPriority::Normal
                    && !self.entry_inactive(index)
            })
    }

    pub(crate) fn top_modal_index(&self) -> Option<usize> {
        self.overlay_entries
            .iter()
            .enumerate()
            .rev()
            .find(|(index, entry)| {
                entry.modal
                    && entry.priority == OverlayPriority::Normal
                    && !self.entry_inactive(*index)
            })
            .map(|(index, _)| index)
    }

    pub(crate) fn overlay_layers(&self) -> Vec<(NodeId, NodeId, bool, OverlayPriority)> {
        self.overlay_entries
            .iter()
            .map(|entry| (entry.placeholder, entry.layer, entry.modal, entry.priority))
            .collect()
    }

    pub(crate) fn mark_all_access_dirty(&mut self) {
        let ids: Vec<NodeId> = self.nodes.iter().flatten().map(|node| node.id).collect();
        for id in ids {
            self.add_dirty_flags(id, DirtyFlags::ACCESS);
        }
    }

    fn top_dismissable_index(&self) -> Option<usize> {
        self.overlay_entries
            .iter()
            .enumerate()
            .rev()
            .find(|(index, entry)| {
                entry.priority == OverlayPriority::Normal && !self.entry_inactive(*index)
            })
            .map(|(index, _)| index)
    }

    pub(crate) fn dismiss_top_overlay(&mut self, reason: DismissReason) -> bool {
        let Some(index) = self.top_dismissable_index() else {
            return false;
        };
        self.dismiss_overlay_at(index, reason)
    }

    /// Dismisses an overlay layer by identifier.
    ///
    /// Only the topmost layer reacts to Escape, outside pointer, and focus
    /// outside reasons. Programmatic dismissal may target any layer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::{DismissReason, OverlayId};
    /// use rui_core::tree::UiTree;
    ///
    /// let mut tree = UiTree::new();
    /// assert!(!tree.dismiss_overlay(OverlayId(1), DismissReason::Programmatic));
    /// ```
    pub fn dismiss_overlay(&mut self, id: OverlayId, reason: DismissReason) -> bool {
        let Some(index) = self.overlay_entry_index(id) else {
            return false;
        };
        if reason != DismissReason::Programmatic
            && (self.overlay_entries[index].priority != OverlayPriority::Normal
                || self.entry_inactive(index)
                || self.top_dismissable_index() != Some(index))
        {
            return false;
        }
        self.dismiss_overlay_at(index, reason)
    }

    fn dismiss_overlay_at(&mut self, index: usize, reason: DismissReason) -> bool {
        let Some(entry) = self.overlay_entries.get(index) else {
            return false;
        };
        let allowed = match reason {
            DismissReason::Escape => entry.dismiss.on_escape,
            DismissReason::OutsidePointer => entry.dismiss.on_outside_pointer,
            DismissReason::FocusOutside => entry.dismiss.on_focus_outside,
            DismissReason::Programmatic => true,
        };
        if !allowed {
            return false;
        }
        let id = entry.id;
        if self.event_dismissed.contains(&id) {
            return false;
        }
        let callback = entry.dismiss.on_dismiss.clone();
        let placeholder = entry.placeholder;
        if self.event_active {
            self.event_dismissed.push(id);
        }
        if let Some(callback) = callback {
            callback.call(reason);
        } else {
            self.remove_subtree(placeholder);
        }
        true
    }

    fn dismiss_top_if_outside_pointer(&mut self, hit: Option<NodeId>, primary: bool) -> bool {
        if !primary {
            return false;
        }
        if hit.is_some_and(|node| self.is_in_notification_layer(node)) {
            return false;
        }
        let Some(index) = self.top_dismissable_index() else {
            return false;
        };
        let entry = &self.overlay_entries[index];
        let content = entry.content;
        let ignored = hit.is_some_and(|node| {
            self.is_within(node, content) || self.dismissed_by_outside_ignored(entry, node)
        });
        if ignored {
            return false;
        }
        if !entry.dismiss.on_outside_pointer {
            return false;
        }
        self.dismiss_overlay_at(index, DismissReason::OutsidePointer)
    }

    pub(crate) fn scroll_allowed_for(&self, target: Option<NodeId>) -> bool {
        if self.explicit_scroll_locks > 0 {
            return false;
        }
        let Some(index) = self.top_modal_index() else {
            return true;
        };
        let content = self.overlay_entries[index].content;
        target.is_some_and(|node| {
            self.is_within(node, content) || self.is_in_notification_layer(node)
        })
    }

    /// Mounts a view and appends it as a child of `parent`.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{div, text};
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// let child = tree.mount_child(root, text("dynamic"));
    /// assert_eq!(tree.node(root).unwrap().children(), &[child]);
    /// ```
    pub fn mount_child(&mut self, parent: NodeId, view: impl View) -> NodeId {
        let owner = Owner::try_current().unwrap_or_else(|| self.owner.clone());
        let id = owner.with(|| {
            let mut cx = BuildCx::new(self);
            untrack(|| view.mount(&mut cx))
        });
        self.set_parent_and_append(parent, id);
        id
    }

    /// Returns a node by identifier.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// assert!(tree.node(root).is_some());
    /// ```
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        #[cfg(test)]
        NODE_LOOKUPS.with(|count| count.set(count.get() + 1));
        let (index, generation) = decode_node_id(id)?;
        if *self.node_generations.get(index)? != generation {
            return None;
        }
        self.nodes.get(index).and_then(Option::as_ref)
    }

    /// Returns mutable access to a node by identifier.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// let _node = tree.node_mut(root).unwrap();
    /// assert!(tree.node(root).is_some());
    /// ```
    pub fn node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        let (index, generation) = decode_node_id(id)?;
        if *self.node_generations.get(index)? != generation {
            return None;
        }
        self.nodes.get_mut(index).and_then(Option::as_mut)
    }

    /// Iterates over all live nodes in allocation order.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// tree.mount_view(div());
    /// assert_eq!(tree.nodes().count(), 1);
    /// ```
    pub fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.nodes.iter().filter_map(Option::as_ref)
    }

    /// Removes a node and its whole subtree.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{div, text};
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// let child = tree.mount_child(root, text("bye"));
    /// tree.remove_subtree(child);
    /// assert!(tree.node(child).is_none());
    /// ```
    pub fn remove_subtree(&mut self, id: NodeId) {
        self.remove_subtrees(&[id]);
    }

    /// Removes several nodes and their whole subtrees in one batch.
    ///
    /// The ids are processed in the given order like consecutive
    /// [`UiTree::remove_subtree`] calls — an id already removed through an
    /// earlier id's subtree is skipped — but removed children that share a
    /// parent are detached from that parent in one pass instead of one scan
    /// per node.
    pub(crate) fn remove_subtrees(&mut self, ids: &[NodeId]) {
        // Collect the subtrees in order, skipping ids already covered by an
        // earlier id's subtree (a consecutive remove_subtree call would find
        // the node gone and return early).
        let mut subtree: Vec<NodeId> = Vec::new();
        let mut in_set: FastSet<NodeId> = FastSet::default();
        let mut removed: Vec<(NodeId, bool, Option<NodeId>)> = Vec::with_capacity(ids.len());
        for id in ids {
            if in_set.contains(id) || self.node(*id).is_none() {
                continue;
            }
            let was_root = self.roots.contains(id);
            let parent = self.node(*id).and_then(|node| node.parent);
            self.collect_subtree_unique(*id, &mut subtree, &mut in_set);
            removed.push((*id, was_root, parent));
        }
        if removed.is_empty() {
            return;
        }
        self.bump_structure_revision();
        let mut removed_overlay_ids: Vec<OverlayId> = Vec::new();
        let mut removed_layers: Vec<NodeId> = Vec::new();
        loop {
            let candidates: Vec<(OverlayId, NodeId, NodeId, bool)> = self
                .overlay_entries
                .iter()
                .filter(|entry| !removed_overlay_ids.contains(&entry.id))
                .filter(|entry| {
                    in_set.contains(&entry.placeholder)
                        || in_set.contains(&entry.content)
                        || in_set.contains(&entry.layer)
                })
                .map(|entry| {
                    (
                        entry.id,
                        entry.layer,
                        entry.placeholder,
                        entry.modal || entry.scroll_locked,
                    )
                })
                .collect();
            if candidates.is_empty() {
                break;
            }
            for (overlay_id, layer, _placeholder, _flags) in candidates {
                removed_overlay_ids.push(overlay_id);
                removed_layers.push(layer);
                let mut layer_nodes = Vec::new();
                self.collect_subtree(layer, &mut layer_nodes);
                for node in layer_nodes {
                    if in_set.insert(node) {
                        subtree.push(node);
                    }
                }
            }
        }
        // Detach the removed nodes from their parents in one pass per parent,
        // in the order the parents first appear.
        let removed_ids: FastSet<NodeId> = removed.iter().map(|(id, _, _)| *id).collect();
        let mut seen_parents: FastSet<NodeId> = FastSet::default();
        for (_, _, parent) in &removed {
            let Some(parent) = parent else {
                continue;
            };
            if !seen_parents.insert(*parent) || self.node(*parent).is_none() {
                continue;
            }
            let scanned = match self.node_mut(*parent) {
                Some(parent_node) => {
                    let scanned = parent_node.children.len() as u64;
                    parent_node
                        .children
                        .retain(|child| !removed_ids.contains(child));
                    parent_node
                        .exiting_children
                        .retain(|child| !removed_ids.contains(child));
                    scanned
                }
                None => 0,
            };
            self.detach_child_scans
                .set(self.detach_child_scans.get().wrapping_add(scanned));
            self.mark_node_dirty(
                *parent,
                DirtyFlags::CHILDREN | DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::ACCESS,
            );
        }
        let removed_roots: FastSet<NodeId> = removed
            .iter()
            .filter(|(_, was_root, _)| *was_root)
            .map(|(id, _, _)| *id)
            .collect();
        if !removed_roots.is_empty() {
            self.bump_hit_revision();
            self.roots.retain(|root| !removed_roots.contains(root));
        }
        if let Some(overlay_root) = self.overlay_root
            && !removed_ids.contains(&overlay_root)
            && let Some(root_node) = self.node_mut(overlay_root)
        {
            let before = root_node.children.len();
            root_node
                .children
                .retain(|child| !removed_layers.contains(child));
            if root_node.children.len() != before {
                self.mark_node_dirty(
                    overlay_root,
                    DirtyFlags::CHILDREN
                        | DirtyFlags::LAYOUT
                        | DirtyFlags::PAINT
                        | DirtyFlags::ACCESS,
                );
            }
        }
        let mut removed_modal = false;
        if !removed_overlay_ids.is_empty() {
            let mut scroll_release = 0_usize;
            for entry in &self.overlay_entries {
                if removed_overlay_ids.contains(&entry.id) {
                    if entry.modal {
                        removed_modal = true;
                    }
                    if entry.scroll_locked {
                        scroll_release += 1;
                    }
                }
            }
            for overlay_id in &removed_overlay_ids {
                if let Some(entry) = self
                    .overlay_entries
                    .iter()
                    .find(|entry| entry.id == *overlay_id)
                {
                    let placeholder = entry.placeholder;
                    if let Some(node) = self.node_mut(placeholder)
                        && node.overlay == Some(*overlay_id)
                    {
                        node.overlay = None;
                    }
                }
            }
            if scroll_release > 0 {
                self.scroll_lock_count = self.scroll_lock_count.saturating_sub(scroll_release);
                self.shared.borrow_mut().scroll_lock_count = self.scroll_lock_count;
            }
            if removed_modal {
                self.force_frame = true;
                self.force_frame_changed = true;
                self.mark_all_access_dirty();
            }
        }
        self.bump_hit_revision();
        let retired_signals = &mut self.retired_signals;
        self.overlay_entries.retain(|entry| {
            let removed = removed_overlay_ids.contains(&entry.id);
            if removed {
                retired_signals.push(entry.position_signal.entity_id());
            }
            !removed
        });
        self.sync_overlay_layer_order();
        let (_, restore) = self
            .focus
            .remove_scopes_where(|_scope, root| root.is_some_and(|root| in_set.contains(&root)));
        let restore = restore.map(|restore| FocusRestore {
            target: restore.target.filter(|target| !in_set.contains(target)),
            ..restore
        });
        self.apply_focus_restore(restore, &in_set);
        let down_surviving = self
            .pointer_down
            .as_ref()
            .and_then(|down| self.resolve_surviving(&down.chain, Some(&in_set)));
        let drag_surviving = self
            .drag
            .as_ref()
            .and_then(|drag| self.resolve_surviving(&drag.chain, Some(&in_set)));
        if self.hovered.is_some_and(|node| in_set.contains(&node)) {
            // Fall back to the nearest surviving ancestor like the press and
            // drag chains do, so the hover chain stays connected: surviving
            // ancestors must neither receive a second PointerEnter nor miss
            // their PointerLeave.
            let chain = self.chain_root_to_node(self.hovered);
            self.hovered = self.resolve_surviving(&chain, Some(&in_set));
        }
        if self.pointer_down.is_some() {
            if let Some(target) = down_surviving {
                self.pressed = Some(target);
            } else {
                self.pressed = None;
                self.pointer_down = None;
            }
        } else {
            self.pressed = None;
        }
        if self
            .pointer_capture
            .is_some_and(|node| in_set.contains(&node))
        {
            self.pointer_capture = None;
            self.shared.borrow_mut().pointer_capture = None;
        }
        if self.drag.is_some() && drag_surviving.is_none() {
            self.drag = None;
        }
        if self
            .click
            .as_ref()
            .is_some_and(|click| in_set.contains(&click.target))
        {
            self.click = None;
        }
        if self
            .file_drag
            .as_ref()
            .and_then(|drag| drag.target)
            .is_some_and(|node| in_set.contains(&node))
        {
            self.file_drag = None;
        }
        if self
            .suspended_focus
            .is_some_and(|(node, _)| in_set.contains(&node))
        {
            self.suspended_focus = None;
        }
        if self
            .focus
            .focused()
            .is_some_and(|focused| in_set.contains(&focused) || self.node(focused).is_none())
        {
            let input = synthetic_input();
            self.set_focus_inner(None, false, &input, true);
        }
        for (id, was_root, _) in &removed {
            if *was_root {
                // Parent pointers are untouched by the detach above, so the
                // root ancestor is the same one a consecutive remove_subtree
                // call would have computed.
                let root_id = self.root_ancestor(*id);
                self.pipeline.orphan_removed_root(root_id);
            }
        }
        // Record shared-element bounds before the nodes leave the tree, so an
        // arriving node with the same `layout_id` can fly from them.
        if !self.reduced_motion {
            self.record_shared_elements(&subtree);
        }
        self.pipeline.record_removed_set(&subtree);
        {
            let mut shared = self.shared.borrow_mut();
            for node in &subtree {
                shared.boxes.remove(node);
                shared.layout_origins.remove(node);
            }
            shared
                .child_updates
                .retain(|(target, _)| !in_set.contains(target));
            shared.focus_requests.retain(|request| match request {
                FocusRequest::Focus(node, _) => !in_set.contains(node),
                FocusRequest::Blur => true,
            });
            shared
                .invalidations
                .retain(|(node, _)| !in_set.contains(node));
        }
        for node in &subtree {
            self.release_node_slot(*node);
        }
    }

    pub(crate) fn root_ancestor(&self, id: NodeId) -> NodeId {
        let mut current = id;
        while let Some(parent) = self.node(current).and_then(|node| node.parent) {
            current = parent;
        }
        current
    }

    pub(crate) fn collect_subtree(&self, id: NodeId, out: &mut Vec<NodeId>) {
        let Some(node) = self.node(id) else {
            return;
        };
        out.push(id);
        for child in node.children.clone() {
            self.collect_subtree(child, out);
        }
        for child in node.exiting_children.clone() {
            self.collect_subtree(child, out);
        }
    }

    /// Collects the subtree of `id` into `out`, skipping nodes already in
    /// `seen` so batch removal visits every node exactly once.
    fn collect_subtree_unique(
        &self,
        id: NodeId,
        out: &mut Vec<NodeId>,
        seen: &mut FastSet<NodeId>,
    ) {
        let Some(node) = self.node(id) else {
            return;
        };
        if !seen.insert(id) {
            return;
        }
        out.push(id);
        for child in node.children.clone() {
            self.collect_subtree_unique(child, out, seen);
        }
        for child in node.exiting_children.clone() {
            self.collect_subtree_unique(child, out, seen);
        }
    }

    /// Returns whether the node carries any dirty state, the membership
    /// condition of [`UiTree::dirty_nodes`].
    fn node_is_dirty(node: &Node) -> bool {
        !node.dirty.is_empty() || node.paint_subtree_dirty || node.layout_style_dirty
    }

    /// Adds `flags` to the node's dirty flags and updates the dirty list
    /// membership.
    pub(crate) fn add_dirty_flags(&mut self, id: NodeId, flags: DirtyFlags) {
        let dirty = match self.node_mut(id) {
            // The list already reflects the current state of the node.
            Some(node) if node.dirty.contains(flags) => return,
            Some(node) => {
                node.dirty = node.dirty.union(flags);
                Self::node_is_dirty(node)
            }
            None => return,
        };
        if dirty {
            self.dirty_nodes.insert(id);
        } else {
            self.dirty_nodes.remove(&id);
        }
    }

    /// Removes `flags` from the node's dirty flags and updates the dirty list
    /// membership.
    pub(crate) fn remove_dirty_flags(&mut self, id: NodeId, flags: DirtyFlags) {
        let dirty = match self.node_mut(id) {
            Some(node) if !node.dirty.intersects(flags) => return,
            Some(node) => {
                node.dirty = node.dirty.difference(flags);
                Self::node_is_dirty(node)
            }
            None => return,
        };
        if dirty {
            self.dirty_nodes.insert(id);
        } else {
            self.dirty_nodes.remove(&id);
        }
    }

    /// Sets or clears the node's `paint_subtree_dirty` flag and updates the
    /// dirty list membership.
    pub(crate) fn set_paint_subtree_dirty(&mut self, id: NodeId, dirty: bool) {
        let is_dirty = match self.node_mut(id) {
            Some(node) if node.paint_subtree_dirty == dirty => return,
            Some(node) => {
                node.paint_subtree_dirty = dirty;
                Self::node_is_dirty(node)
            }
            None => return,
        };
        if is_dirty {
            self.dirty_nodes.insert(id);
        } else {
            self.dirty_nodes.remove(&id);
        }
    }

    /// Sets or clears the node's `layout_style_dirty` flag and updates the
    /// dirty list membership.
    pub(crate) fn set_layout_style_dirty(&mut self, id: NodeId, dirty: bool) {
        let is_dirty = match self.node_mut(id) {
            Some(node) if node.layout_style_dirty == dirty => return,
            Some(node) => {
                node.layout_style_dirty = dirty;
                Self::node_is_dirty(node)
            }
            None => return,
        };
        if is_dirty {
            self.dirty_nodes.insert(id);
        } else {
            self.dirty_nodes.remove(&id);
        }
    }

    pub(crate) fn mark_node_dirty(&mut self, id: NodeId, flags: DirtyFlags) {
        self.add_dirty_flags(id, flags);
        if flags.intersects(DirtyFlags::LAYOUT | DirtyFlags::CHILDREN) {
            self.mark_rich_text_ancestor_layout_dirty(id);
        }
        if flags.intersects(DirtyFlags::PAINT | DirtyFlags::LAYOUT | DirtyFlags::CHILDREN) {
            self.mark_paint_ancestors(id);
        }
    }

    /// Marks every rich text ancestor of an inline descendant layout dirty so
    /// the measured paragraph is shaped again. Nested rich text flows into the
    /// outermost paragraph, which is the one that is measured.
    pub(crate) fn mark_rich_text_ancestor_layout_dirty(&mut self, id: NodeId) {
        let mut current = self.node(id).and_then(|node| node.parent);
        let mut guard = 0_usize;
        while let Some(ancestor) = current {
            guard += 1;
            if guard > self.nodes.len() + 1 {
                break;
            }
            let Some(node) = self.node(ancestor) else {
                break;
            };
            if matches!(node.kind, NodeKind::RichText) {
                current = node.parent;
                self.add_dirty_flags(ancestor, DirtyFlags::LAYOUT);
                continue;
            }
            current = node.parent;
        }
    }

    pub(crate) fn mark_paint_ancestors(&mut self, id: NodeId) {
        let mut current = Some(id);
        while let Some(node_id) = current {
            let Some(node) = self.node(node_id) else {
                break;
            };
            // A dirty node other than the start already marked its ancestors.
            if node_id != id && node.paint_subtree_dirty {
                #[cfg(debug_assertions)]
                {
                    let mut ancestor = node.parent;
                    while let Some(node) = ancestor.and_then(|id| self.node(id)) {
                        debug_assert!(
                            node.paint_subtree_dirty,
                            "a paint dirty subtree has a clean ancestor"
                        );
                        ancestor = node.parent;
                    }
                }
                break;
            }
            current = node.parent;
            self.set_paint_subtree_dirty(node_id, true);
        }
    }

    pub(crate) fn request_frame_internal(&self) {
        notify_request(&self.shared, |_| {});
    }

    /// Runs every timer due at `now` and removes it from the queue.
    ///
    /// The due timers are snapshotted in (deadline, id) order, but each
    /// callback is taken out of the queue only just before it runs, so a
    /// callback can still cancel another due timer. Timers scheduled during
    /// the run are not part of the snapshot and wait for the next frame;
    /// this keeps a callback that reschedules itself with an already due
    /// deadline from looping within one frame. Every callback keeps the
    /// existing forced-frame behavior; only callbacks that queued actual tree
    /// work mark that frame as changed for hidden-window presentation.
    pub(crate) fn run_due_timers(&mut self, now: Instant) {
        let mut due: Vec<(Instant, TimerId)> = {
            let mut shared = self.shared.borrow_mut();
            shared.clock = Some(now);
            shared
                .timers
                .iter()
                .filter(|timer| timer.deadline <= now)
                .map(|timer| (timer.deadline, timer.id))
                .collect()
        };
        if due.is_empty() {
            return;
        }
        due.sort_unstable();
        let change_generation = self.shared.borrow().change_generation;
        let shared = self.shared.clone();
        let mut ran = false;
        batch(|| {
            for (_, id) in due {
                let callback = {
                    let mut shared = shared.borrow_mut();
                    let index = shared.timers.iter().position(|timer| timer.id == id);
                    index.and_then(|index| {
                        let mut timer = shared.timers.remove(index);
                        timer.callback.take()
                    })
                };
                if let Some(callback) = callback {
                    ran = true;
                    callback();
                }
            }
        });
        if ran {
            self.force_frame = true;
            if self.shared.borrow().change_generation != change_generation {
                self.force_frame_changed = true;
            }
        }
    }

    /// Returns the earliest pending timer deadline, if any.
    pub(crate) fn next_timer_wakeup(&self) -> Option<Instant> {
        let shared = self.shared.borrow();
        shared.timers.iter().map(|timer| timer.deadline).min()
    }

    /// Releases the signals of removed nodes and overlays. The tree owns them,
    /// so they would otherwise live as long as the tree. A signal that is
    /// still observed waits until its last observer is gone.
    fn release_retired_signals(&mut self) {
        self.retired_signals
            .retain(|id| !crate::reactive::release_unobserved_signal(*id));
    }

    pub(crate) fn begin_frame(&self) {
        {
            let mut shared = self.shared.borrow_mut();
            shared.frame_begin_generation = shared.frame_generation;
            shared.frame_notified = true;
        }
        self.publish_focus_state();
    }

    pub(crate) fn end_frame(&mut self) {
        self.release_retired_signals();
        let callback = {
            let mut shared = self.shared.borrow_mut();
            if shared.frame_requested {
                // A request arrived while this frame was running, after
                // apply_requests consumed the previous one. Keep it pending
                // and deliver the notification now that the frame is over.
                shared.frame_notified = true;
                shared.frame_callback.clone()
            } else {
                shared.frame_notified = false;
                None
            }
        };
        if let Some(callback) = callback {
            callback();
        }
    }

    fn mark_all_style_dirty(&mut self) {
        let ids: Vec<NodeId> = self.nodes.iter().flatten().map(|node| node.id).collect();
        for id in ids {
            self.add_dirty_flags(id, DirtyFlags::STYLE);
        }
    }

    /// Returns the focus manager.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// assert_eq!(tree.focus().focused(), None);
    /// ```
    pub fn focus(&self) -> &FocusManager {
        &self.focus
    }

    /// Returns mutable access to the focus manager.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::tree::NodeId;
    ///
    /// let mut tree = UiTree::new();
    /// tree.focus_mut().focus(NodeId(1), false);
    /// assert_eq!(tree.focus().focused(), Some(NodeId(1)));
    /// ```
    pub fn focus_mut(&mut self) -> &mut FocusManager {
        &mut self.focus
    }

    /// Returns the owner scope of this tree.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// assert!(!tree.owner().is_disposed());
    /// ```
    pub fn owner(&self) -> &Owner {
        &self.owner
    }

    /// Dispatches an input event into the tree using the current time for click counting.
    ///
    /// Equivalent to [`UiTree::handle_event_at`] with [`Instant::now`]. Events
    /// propagate top-down through capture handlers and bottom-up through bubble
    /// handlers, wrapped in a reactive batch so effects run before this method
    /// returns. Pointer input is hit-tested against transforms, clips, z-index, and
    /// `pointer-events-none`.
    ///
    /// Returns `true` when a handler ran or focus state changed.
    ///
    /// ```rust
    /// use rui_core::events::{InputEvent, WindowEvent};
    /// use rui_core::tree::UiTree;
    ///
    /// let mut tree = UiTree::new();
    /// let handled = tree.handle_event(InputEvent::Window(WindowEvent::Focused(false)));
    /// assert!(!handled);
    /// ```
    pub fn handle_event(&mut self, event: InputEvent) -> bool {
        self.handle_event_at(event, Instant::now())
    }

    /// Dispatches an input event using an explicit timestamp for click counting.
    ///
    /// Multi-click detection compares the timestamp against the previous click
    /// within a 500 ms window, which makes click sequences deterministic in tests.
    ///
    /// Returns `true` when a handler ran or focus state changed.
    ///
    /// ```rust
    /// use rui_core::events::{InputEvent, WindowEvent};
    /// use rui_core::tree::UiTree;
    /// use std::time::Instant;
    ///
    /// let mut tree = UiTree::new();
    /// let handled = tree.handle_event_at(
    ///     InputEvent::Window(WindowEvent::Focused(false)),
    ///     Instant::now(),
    /// );
    /// assert!(!handled);
    /// ```
    pub fn handle_event_at(&mut self, event: InputEvent, now: Instant) -> bool {
        self.event_now = now;
        self.shared.borrow_mut().clock = Some(now);
        self.event_dismissed.clear();
        self.event_active = true;
        let handled = batch(|| self.handle_event_inner(&event, now));
        self.apply_requests();
        self.yield_selection_to_editor();
        self.event_active = false;
        self.event_dismissed.clear();
        handled
    }

    fn handle_event_inner(&mut self, event: &InputEvent, now: Instant) -> bool {
        match event {
            InputEvent::ModifiersChanged(modifiers) => {
                let changed = self.modifiers != *modifiers;
                self.modifiers = *modifiers;
                changed
            }
            InputEvent::Pointer(pointer) => self.handle_pointer(pointer, event, now),
            InputEvent::Key(key) => self.handle_key(key, event),
            InputEvent::Ime(ime) => self.handle_ime(ime, event),
            InputEvent::Scroll(scroll) => self.handle_scroll(scroll, event),
            InputEvent::FileDrop(drop) => self.handle_file_drop(drop, event),
            InputEvent::Window(window) => self.handle_window(window, event),
            InputEvent::Access(access) => self.access_action(access.node, access.action.clone()),
            // Resize notifications are dispatched by the frame pipeline with
            // an explicit target node; an externally delivered one has no
            // target and is ignored.
            InputEvent::Resize(_) => false,
        }
    }

    fn handle_pointer(&mut self, pointer: &PointerEvent, input: &InputEvent, now: Instant) -> bool {
        self.last_pointer = Some(pointer.position);
        self.modifiers = pointer.modifiers;
        match pointer.phase {
            PointerPhase::Leave => {
                let handled = self.update_hover(None, input);
                // The pointer left the window. Keeping the position would let
                // the post-frame hover refresh re-enter the node under it and
                // undo the leave on the next frame.
                self.last_pointer = None;
                self.request_frame_internal();
                handled
            }
            PointerPhase::Enter | PointerPhase::Move => {
                if pointer.phase == PointerPhase::Move
                    && pointer.kind == PointerKind::Mouse
                    && pointer.buttons == MouseButtons::default()
                    && self.has_active_pointer_sequence()
                {
                    let _ = self.cancel_pointer(input);
                }
                if let Some(down) = &mut self.pointer_down {
                    down.max_travel = down.max_travel.max(down.start.distance(pointer.position));
                }
                let hit = self.hit_test(pointer.position);
                let mut handled = self.update_hover(hit, input);
                let should_start = self
                    .pointer_down
                    .as_ref()
                    .is_some_and(|down| down.start.distance(pointer.position) > 3.0)
                    && self.drag.as_ref().is_some_and(|drag| !drag.active);
                if should_start {
                    if let Some(drag) = &mut self.drag {
                        drag.active = true;
                    }
                    if let Some(target) = self.drag_target()
                        && self.node(target).is_some()
                    {
                        let result = self.dispatch_event(Event::DragStart, input, target, true);
                        handled |= result.handled;
                        if result.handled
                            && let Some(drag) = &mut self.drag
                        {
                            drag.started = true;
                        }
                    }
                }
                let target = self.pointer_capture.or(hit);
                if let Some(target) = target
                    && self.node(target).is_some()
                {
                    let result = self.dispatch_event(Event::Move, input, target, true);
                    handled |= result.handled;
                }
                let mut drag_handled = false;
                if self.drag.as_ref().is_some_and(|drag| drag.active)
                    && let Some(target) = self.drag_target()
                    && self.node(target).is_some()
                {
                    let result = self.dispatch_event(Event::Drag, input, target, true);
                    handled |= result.handled;
                    drag_handled = result.handled;
                }
                let (passed, claimed) = self
                    .drag
                    .as_ref()
                    .map_or((false, false), |drag| (drag.active, drag.started));
                if self.drag_static_text(pointer.position, passed, claimed) {
                    // The next press starts counting clicks anew.
                    self.click = None;
                    handled = true;
                }
                // An unclaimed touch drag scrolls instead of ending in a
                // click: no drag handler ran, nothing captured the pointer,
                // the press was not default-prevented, and no text selection
                // drag is running. Beyond the touch slop, each move scrolls
                // the press target's scroll chain by the negated finger delta
                // so the content follows the finger.
                if pointer.kind == PointerKind::Touch {
                    let down = self.pointer_down.as_ref().map(|down| {
                        (
                            down.start,
                            down.prevented,
                            self.resolve_surviving(&down.chain, None),
                        )
                    });
                    if let Some((start, prevented, target)) = down
                        && !prevented
                        && !drag_handled
                        && self.pointer_capture.is_none()
                        && !self.drag.as_ref().is_some_and(|drag| drag.started)
                        && !self.text_selection.is_dragging()
                        && (self.touch_scroll || start.distance(pointer.position) > 8.0)
                        && let Some(target) = target
                        && self.node(target).is_some()
                        && self.scroll_allowed_for(Some(target))
                    {
                        self.touch_scroll = true;
                        let delta = Point::new(-pointer.delta.x, -pointer.delta.y);
                        handled |= self.apply_scroll_chain(target, delta) != Point::ZERO;
                    }
                }
                handled
            }
            PointerPhase::Down => {
                // A previous window drag may have swallowed its pointer up.
                self.drag_region_press = None;
                self.touch_scroll = false;
                self.pointer_modality = true;
                let hit = self.hit_test(pointer.position);
                let mut handled = self.update_hover(hit, input);
                let primary =
                    pointer.button.is_none() || matches!(pointer.button, Some(MouseButton::Left));
                if self.pointer_capture.is_none()
                    && self.dismiss_top_if_outside_pointer(hit, primary)
                {
                    handled = true;
                }
                if primary
                    && self.pointer_capture.is_none()
                    && let Some(hit) = hit
                    && let Some(region) = crate::window_drag::drag_region_for(self, hit)
                {
                    let count = self.click_count(region, pointer.position, now);
                    self.next_click_count(region, pointer.position, now);
                    if count == 2 {
                        self.window_commands
                            .push(WindowCommand::TitleBarDoubleClick);
                        self.drag_region_press = None;
                    } else {
                        self.window_commands.push(WindowCommand::StartDrag);
                        self.drag_region_press = Some(region);
                    }
                    return true;
                }
                let click_count = hit.map_or(1, |hit| self.click_count(hit, pointer.position, now));
                let target = self.pointer_capture.or(hit);
                let press_chain = target
                    .map(|target| self.chain_root_to_node(Some(target)))
                    .unwrap_or_default();
                if let Some(target) = target
                    && self.node(target).is_some()
                {
                    if primary {
                        if let Some(focusable) = self.find_focusable(target) {
                            if self.set_focus(Some(focusable), false, input) {
                                handled = true;
                            }
                        } else if self.set_focus(None, false, input) {
                            handled = true;
                        }
                    }
                    let result = self.dispatch_event(Event::Press, input, target, true);
                    handled |= result.handled;
                    if primary {
                        let resolved = self.resolve_surviving(&press_chain, None);
                        self.pressed = resolved;
                        self.pointer_down = Some(PointerDown {
                            chain: press_chain.clone(),
                            start: pointer.position,
                            max_travel: 0.0,
                            prevented: result.default_prevented,
                        });
                        self.drag = Some(DragState {
                            chain: press_chain,
                            active: false,
                            started: false,
                        });
                        if result.default_prevented || self.pointer_capture.is_some() {
                            self.text_selection.cancel_drag();
                        } else {
                            self.press_static_text(
                                target,
                                pointer.position,
                                pointer.modifiers.shift,
                                click_count,
                            );
                        }
                        self.request_frame_internal();
                    }
                }
                handled
            }
            PointerPhase::Up => {
                let hit = self.hit_test(pointer.position);
                let mut handled = self.update_hover(hit, input);
                let primary =
                    pointer.button.is_none() || matches!(pointer.button, Some(MouseButton::Left));
                if self.drag_region_press.is_some() {
                    if primary {
                        self.drag_region_press = None;
                    }
                    return handled;
                }
                let drag_active = self.drag.as_ref().is_some_and(|drag| drag.active);
                let drag_started = self.drag.as_ref().is_some_and(|drag| drag.started);
                // Only a primary release tears down the primary press
                // sequence. The release of another button still reaches its
                // handlers, but leaves an active left press, drag, text
                // selection, and capture untouched.
                if primary
                    && drag_active
                    && let Some(target) = self.drag_target()
                    && self.node(target).is_some()
                {
                    let result = self.dispatch_event(Event::DragEnd, input, target, true);
                    handled |= result.handled;
                }
                if primary {
                    self.drag = None;
                }
                let selected_by_drag = if primary {
                    self.release_static_text()
                } else {
                    false
                };
                let down_target = self
                    .pointer_down
                    .as_ref()
                    .and_then(|down| self.resolve_surviving(&down.chain, None));
                let down = if primary {
                    self.pointer_down.take()
                } else {
                    None
                };
                // The release position counts towards the travel as well, so a
                // press that moved away and back between two events still
                // traveled.
                let max_travel = down.as_ref().map_or(0.0, |down| {
                    down.max_travel.max(down.start.distance(pointer.position))
                });
                let capture_at_up = self.pointer_capture;
                // Capture on the pressed node itself never blocks the click. A
                // strict ancestor may capture on press (scroll containers, drag
                // handles) without losing the child's click, as long as the
                // pointer never left the drag slop. Capture on any other node
                // still suppresses the click.
                let capture_blocks = capture_at_up.is_some_and(|capture| {
                    if Some(capture) == down_target {
                        return false;
                    }
                    let Some(down_target) = down_target else {
                        return true;
                    };
                    if !self
                        .chain_root_to_node(Some(down_target))
                        .contains(&capture)
                    {
                        return true;
                    }
                    let slop = if pointer.kind == PointerKind::Touch {
                        8.0
                    } else {
                        3.0
                    };
                    max_travel > slop
                });
                let release_target = capture_at_up.or(hit).or(down_target);
                if let Some(target) = release_target
                    && self.node(target).is_some()
                {
                    let result = self.dispatch_event(Event::Release, input, target, true);
                    handled |= result.handled;
                }
                // Without a blocking capture the click goes to the node under
                // the pointer, as if nothing had captured; capture on the
                // pressed node itself keeps the click on that node.
                let click_release = if capture_at_up == down_target {
                    capture_at_up.or(hit)
                } else {
                    hit
                };
                if primary
                    && !self.touch_scroll
                    && !drag_started
                    && !selected_by_drag
                    && !capture_blocks
                    && let Some(down_target) = down_target
                    && self.node(down_target).is_some()
                    && let Some(release_target) = click_release
                    && let Some(click_target) = self.common_ancestor(down_target, release_target)
                {
                    let count = self.next_click_count(click_target, pointer.position, now);
                    let result = self.dispatch_event(Event::Click, input, click_target, true);
                    handled |= result.handled;
                    if !result.default_prevented {
                        handled |= self.activate_label(click_target, input);
                    }
                    if count == 2 {
                        let result =
                            self.dispatch_event(Event::DoubleClick, input, click_target, true);
                        handled |= result.handled;
                    } else if count >= 3 {
                        let result =
                            self.dispatch_event(Event::TripleClick, input, click_target, true);
                        handled |= result.handled;
                    }
                }
                if primary {
                    self.pointer_capture = None;
                    self.shared.borrow_mut().pointer_capture = None;
                    if self.pressed.take().is_some() || down.is_some() {
                        self.request_frame_internal();
                    }
                } else if self.pointer_down.is_none()
                    && self.drag.is_none()
                    && self.pressed.is_none()
                    && self.pointer_capture.take().is_some()
                {
                    // No primary press sequence is active, so the capture can
                    // only belong to this button's own press; release it so
                    // it does not linger as stale state.
                    self.shared.borrow_mut().pointer_capture = None;
                    self.request_frame_internal();
                }
                self.touch_scroll = false;
                handled
            }
            PointerPhase::Cancel => {
                let _ = self.cancel_pointer(input);
                false
            }
        }
    }

    /// Whether a press, capture, or drag is still waiting for its pointer up.
    fn has_active_pointer_sequence(&self) -> bool {
        self.pressed.is_some()
            || self.pointer_down.is_some()
            || self.pointer_capture.is_some()
            || self.drag_region_press.is_some()
            || self.drag.is_some()
    }

    /// Ends presses and drags without a click: dispatches `Release` to the
    /// captured or pressed target so handlers can clean up, then drops all
    /// pointer state.
    fn cancel_pointer(&mut self, input: &InputEvent) -> bool {
        let had_press =
            self.pressed.is_some() || self.pointer_down.is_some() || self.pointer_capture.is_some();
        let release_target = self.pointer_capture.or_else(|| {
            self.pointer_down
                .as_ref()
                .and_then(|down| self.resolve_surviving(&down.chain, None))
        });
        let mut handled = false;
        if let Some(target) = release_target
            && self.node(target).is_some()
        {
            handled = self
                .dispatch_event(Event::Release, input, target, true)
                .handled;
        }
        if let Some(drag) = self.file_drag.take()
            && drag.active
            && let Some(target) = drag.target
            && self.node(target).is_some()
        {
            let result = self.dispatch_event(Event::DragEnd, input, target, true);
            handled |= result.handled;
        }
        self.pressed = None;
        self.pointer_down = None;
        self.drag_region_press = None;
        self.drag = None;
        self.touch_scroll = false;
        self.text_selection.cancel_drag();
        self.pointer_capture = None;
        self.shared.borrow_mut().pointer_capture = None;
        if had_press {
            self.request_frame_internal();
        }
        handled
    }

    /// Returns the click count a click on `target` would have now.
    fn click_count(&self, target: NodeId, position: Point, now: Instant) -> u8 {
        match &self.click {
            Some(click)
                if click.target == target
                    && click.position.distance(position) <= 4.0
                    && now.saturating_duration_since(click.time) <= Duration::from_millis(500) =>
            {
                if click.count >= 3 {
                    1
                } else {
                    click.count + 1
                }
            }
            _ => 1,
        }
    }

    fn next_click_count(&mut self, target: NodeId, position: Point, now: Instant) -> u8 {
        let count = self.click_count(target, position, now);
        self.click = Some(ClickState {
            target,
            position,
            count,
            time: now,
        });
        count
    }

    fn handle_key(&mut self, key: &KeyEvent, input: &InputEvent) -> bool {
        self.modifiers = key.modifiers;
        match key.state {
            KeyState::Released => {
                let Some(target) = self.focus.focused() else {
                    return false;
                };
                self.dispatch_event(Event::KeyUp, input, target, true)
                    .handled
            }
            KeyState::Pressed => {
                // A modifier alone (Shift+click, Cmd+click) is not yet
                // keyboard use.
                if !matches!(
                    key.key,
                    Key::Named(
                        NamedKey::Shift | NamedKey::Control | NamedKey::Alt | NamedKey::Meta
                    )
                ) {
                    self.pointer_modality = false;
                }
                let mut handled = false;
                let mut default_prevented = false;
                if let Some(target) = self.focus.focused()
                    && self.node(target).is_some()
                {
                    let result = self.dispatch_event(Event::KeyDown, input, target, true);
                    handled |= result.handled;
                    default_prevented = result.default_prevented;
                }
                if !default_prevented
                    && !key.is_composing
                    && matches!(key.key, Key::Named(NamedKey::Escape))
                    && self.dismiss_top_overlay(DismissReason::Escape)
                {
                    handled = true;
                    default_prevented = true;
                }
                if !default_prevented
                    && !key.is_composing
                    && crate::shortcut::handle_key_shortcut(
                        self,
                        key,
                        input,
                        crate::shortcut::TextPlatform::default(),
                    )
                {
                    handled = true;
                    default_prevented = true;
                }
                if !default_prevented
                    && !key.is_composing
                    && !key.repeat
                    && matches!(key.key, Key::Named(NamedKey::Enter))
                    && let Some(target) = self.focus.focused().filter(|id| {
                        self.node(*id)
                            .is_some_and(|node| node.resolved_role() == AccessRole::Link)
                    })
                {
                    let center = self
                        .node(target)
                        .map(|node| node.bounds.center())
                        .unwrap_or(Point::ZERO);
                    let click_input = synthetic_pointer_input(PointerPhase::Up, center);
                    self.last_pointer = Some(center);
                    let result = self.dispatch_event(Event::Click, &click_input, target, true);
                    handled |= result.handled;
                }
                if !default_prevented && !key.is_composing && self.static_text_key(key) {
                    handled = true;
                    default_prevented = true;
                }
                if !default_prevented
                    && matches!(key.key, Key::Named(NamedKey::Tab))
                    && !key.modifiers.control
                    && !key.modifiers.alt
                    && !key.modifiers.meta
                    && self.tab_focus(key.modifiers.shift)
                {
                    handled = true;
                }
                if !default_prevented
                    && self.explicit_scroll_locks == 0
                    && !key.is_composing
                    && !key.modifiers.control
                    && !key.modifiers.alt
                    && !key.modifiers.meta
                {
                    let focused = self.focus.focused().filter(|id| self.node(*id).is_some());
                    // Typing keys belong to a focused text field even when the
                    // field leaves them unprevented (Space, plain arrows on a
                    // single-line field); they must never scroll ancestors.
                    let text_field = focused.is_some_and(|id| {
                        self.node(id).is_some_and(crate::pipeline::is_text_input)
                    });
                    if !text_field {
                        let (target, fallback_default) = match focused {
                            Some(target) => (Some(target), false),
                            None => (
                                self.last_pointer
                                    .and_then(|position| self.hit_test(position)),
                                true,
                            ),
                        };
                        if self.scroll_allowed_for(target)
                            && self.handle_keyboard_scroll(target, fallback_default, key)
                        {
                            handled = true;
                            default_prevented = true;
                        }
                    }
                }
                if !default_prevented
                    && !key.is_composing
                    && let Some(text) = &key.text
                    && !text.is_empty()
                    && !text.chars().any(|c| c.is_control())
                    && !is_shortcut_modifier(key.modifiers)
                    && let Some(target) = self.focus.focused()
                    && self.node(target).is_some()
                {
                    let result = self.dispatch_event(Event::TextInput, input, target, true);
                    handled |= result.handled;
                }
                handled
            }
        }
    }

    /// Returns whether a node is a scroll container on `axis` (overflow is
    /// not `visible`), regardless of whether its content currently overflows.
    fn node_is_scroll_container(&self, id: NodeId, axis: ScrollAxis) -> bool {
        let Some(node) = self.node(id) else {
            return false;
        };
        let overflow = match axis {
            ScrollAxis::Horizontal => node.computed_style.overflow_x,
            ScrollAxis::Vertical => node.computed_style.overflow_y,
        };
        overflow != Overflow::Visible
    }

    /// Returns whether the node's overscroll behavior blocks scroll chaining
    /// to its ancestors on `axis`.
    fn node_blocks_scroll_chaining(&self, id: NodeId, axis: ScrollAxis) -> bool {
        let Some(node) = self.node(id) else {
            return false;
        };
        if !self.node_is_scroll_container(id, axis) {
            return false;
        }
        let overscroll = match axis {
            ScrollAxis::Horizontal => node.computed_style.overscroll_x,
            ScrollAxis::Vertical => node.computed_style.overscroll_y,
        };
        overscroll != Overscroll::Auto
    }

    /// Finds the first scrollable node in document order along `axis`, used
    /// as the keyboard scroll target when nothing is focused.
    fn default_scroll_target(&self, axis: ScrollAxis) -> Option<NodeId> {
        let mut stack: Vec<NodeId> = self.roots.iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            if self.node_can_scroll(id, axis) {
                return Some(id);
            }
            let Some(node) = self.node(id) else {
                continue;
            };
            for child in node.children.iter().rev() {
                stack.push(*child);
            }
        }
        None
    }

    /// Returns whether `id` or one of its ancestors can scroll on `axis`.
    fn node_has_scrollable_ancestor(&self, id: NodeId, axis: ScrollAxis) -> bool {
        let mut probe = Some(id);
        let mut guard = 0_usize;
        while let Some(current) = probe {
            guard += 1;
            if guard > self.nodes.len() + 1 {
                break;
            }
            if self.node_can_scroll(current, axis) {
                return true;
            }
            probe = self.node(current).and_then(|node| node.parent);
        }
        false
    }

    /// Handles keyboard scrolling for the focused node's nearest scrollable
    /// ancestor (or the first scrollable element when nothing is focused).
    /// Returns `true` when a scroll key was consumed.
    ///
    /// Unconsumed remainder chains to the next ancestor unless an intermediate
    /// scroll container's overscroll behavior blocks the chain on that axis.
    /// With nothing focused, a pointer-derived target outside any scrollable
    /// ancestor falls back to the default scroll target.
    fn handle_keyboard_scroll(
        &mut self,
        target: Option<NodeId>,
        fallback_default: bool,
        key: &KeyEvent,
    ) -> bool {
        let Key::Named(named) = key.key else {
            return false;
        };
        enum ScrollAmount {
            Lines(f32),
            Page(f32),
            ToStart,
            ToEnd,
        }
        let line_height = 40.0_f32;
        let (axis, amount) = match named {
            NamedKey::ArrowDown => (ScrollAxis::Vertical, ScrollAmount::Lines(line_height)),
            NamedKey::ArrowUp => (ScrollAxis::Vertical, ScrollAmount::Lines(-line_height)),
            NamedKey::ArrowRight => (ScrollAxis::Horizontal, ScrollAmount::Lines(line_height)),
            NamedKey::ArrowLeft => (ScrollAxis::Horizontal, ScrollAmount::Lines(-line_height)),
            NamedKey::PageDown => (ScrollAxis::Vertical, ScrollAmount::Page(1.0)),
            NamedKey::PageUp => (ScrollAxis::Vertical, ScrollAmount::Page(-1.0)),
            NamedKey::Home => (ScrollAxis::Vertical, ScrollAmount::ToStart),
            NamedKey::End => (ScrollAxis::Vertical, ScrollAmount::ToEnd),
            // Space pages down, Shift+Space pages up (when not prevented by handlers).
            NamedKey::Space if key.modifiers.shift => {
                (ScrollAxis::Vertical, ScrollAmount::Page(-1.0))
            }
            NamedKey::Space => (ScrollAxis::Vertical, ScrollAmount::Page(1.0)),
            _ => return false,
        };
        let target = match target {
            Some(target)
                if fallback_default && !self.node_has_scrollable_ancestor(target, axis) =>
            {
                match self.default_scroll_target(axis) {
                    Some(target) => target,
                    None => return false,
                }
            }
            Some(target) => target,
            None => match self.default_scroll_target(axis) {
                Some(target) => target,
                None => return false,
            },
        };
        if !self.scroll_allowed_for(Some(target)) {
            return false;
        }
        // The page size is measured on the nearest scrollable container so a
        // remainder passed upward keeps the original key's magnitude.
        let mut probe = Some(target);
        let mut guard = 0_usize;
        let mut viewport_extent = 0.0_f32;
        let mut content_extent = 0.0_f32;
        while let Some(id) = probe {
            guard += 1;
            if guard > self.nodes.len() + 1 {
                break;
            }
            if self.node_can_scroll(id, axis) {
                let content_size = self.scroll_content_size(id);
                let viewport_size = self.scroll_viewport_size(id);
                match axis {
                    ScrollAxis::Horizontal => {
                        viewport_extent = viewport_size.width;
                        content_extent = content_size.width;
                    }
                    ScrollAxis::Vertical => {
                        viewport_extent = viewport_size.height;
                        content_extent = content_size.height;
                    }
                }
                break;
            }
            probe = self.node(id).and_then(|n| n.parent);
        }
        let magnitude = match amount {
            ScrollAmount::Lines(v) => v,
            ScrollAmount::Page(sign) => viewport_extent * 0.9 * sign,
            ScrollAmount::ToStart => -content_extent,
            ScrollAmount::ToEnd => content_extent,
        };
        if magnitude == 0.0 {
            return false;
        }
        let mut remaining = magnitude;
        let mut consumed_total = 0.0_f32;
        let mut current = Some(target);
        guard = 0;
        while let Some(id) = current {
            guard += 1;
            if guard > self.nodes.len() + 1 {
                break;
            }
            if self.node(id).is_none() {
                break;
            }
            let parent = self.node(id).and_then(|n| n.parent);
            if self.node_can_scroll(id, axis) {
                let scroll_delta = match axis {
                    ScrollAxis::Horizontal => Point::new(remaining, 0.0),
                    ScrollAxis::Vertical => Point::new(0.0, remaining),
                };
                let consumed = self.scroll_node_by(id, scroll_delta);
                let consumed_along = match axis {
                    ScrollAxis::Horizontal => consumed.x,
                    ScrollAxis::Vertical => consumed.y,
                };
                if consumed_along != 0.0 {
                    consumed_total += consumed_along;
                    remaining -= consumed_along;
                }
            }
            if self.node_blocks_scroll_chaining(id, axis) {
                break;
            }
            if remaining == 0.0 {
                break;
            }
            current = parent;
        }
        consumed_total != 0.0
    }

    fn handle_ime(&mut self, ime: &ImeEvent, input: &InputEvent) -> bool {
        // A composition stays with its owner until the native enable/disable
        // boundary, so late events cannot leak into a newly focused editor.
        if matches!(ime, ImeEvent::Disabled | ImeEvent::Enabled) {
            self.ime_composition = None;
        }
        if let Some(owner) = self.ime_composition
            && self.focus.focused() != Some(owner)
        {
            return false;
        }
        let Some(target) = self.focus.focused() else {
            return false;
        };
        if self.node(target).is_none() {
            return false;
        }
        match ime {
            ImeEvent::Preedit { text, .. } if !text.is_empty() => {
                self.ime_composition = Some(target);
            }
            ImeEvent::Preedit { .. } | ImeEvent::Commit(_) => {
                self.ime_composition = None;
            }
            _ => {}
        }
        self.dispatch_event(Event::TextInput, input, target, true)
            .handled
    }

    fn handle_scroll(&mut self, scroll: &ScrollEvent, input: &InputEvent) -> bool {
        self.last_pointer = Some(scroll.position);
        self.modifiers = scroll.modifiers;
        let Some(target) = self.hit_test(scroll.position) else {
            return false;
        };
        // Dispatch the semantic Scroll event first so handlers can prevent default.
        let result = self.dispatch_event(Event::Scroll, input, target, true);
        if result.default_prevented || !self.scroll_allowed_for(Some(target)) {
            return result.handled;
        }
        // The event is handled if a handler ran or if any container actually
        // scrolled.
        let consumed = self.apply_scroll_chain(target, scroll.delta);
        result.handled || consumed != Point::ZERO
    }

    /// Returns the cached scrollable content size of a node. The value is
    /// computed during layout by [`UiTree::compute_scroll_content_size`] and
    /// stored on the node. Measured from the padding-box origin, including
    /// start padding, all in-flow and absolutely positioned children, and end
    /// padding.
    pub(crate) fn scroll_content_size(&self, id: NodeId) -> Size {
        self.node(id)
            .map(|n| n.scroll_content_size)
            .unwrap_or(Size::ZERO)
    }

    /// Computes the scrollable content size of a node from its children's
    /// bounds and stores it on the node. Called once per layout pass.
    ///
    /// The extent is measured from the padding-box origin (inside the border),
    /// includes start padding, all children (including absolutely positioned
    /// ones, per CSS scrollable overflow), and end padding. The viewport for
    /// comparison is the padding-box size (bounds minus border).
    pub(crate) fn compute_scroll_content_size(&mut self, id: NodeId) {
        let Some(node) = self.node(id) else {
            return;
        };
        let border = node.layout_border;
        let padding = node.layout_padding;
        let origin_x = node.bounds.origin.x + border.left;
        let origin_y = node.bounds.origin.y + border.top;
        let mut max_x: f32 = padding.left;
        let mut max_y: f32 = padding.top;
        for child in self.effective_children(id) {
            let Some(child_node) = self.node(child) else {
                continue;
            };
            if child_node.computed_style.display == rui_style::Display::None {
                continue;
            }
            let right = child_node.bounds.origin.x + child_node.bounds.size.width - origin_x;
            let bottom = child_node.bounds.origin.y + child_node.bounds.size.height - origin_y;
            max_x = max_x.max(right);
            max_y = max_y.max(bottom);
        }
        max_x += padding.right;
        max_y += padding.bottom;
        let size = Size::new(max_x, max_y);
        if let Some(node_mut) = self.node_mut(id) {
            node_mut.scroll_content_size = size;
        }
    }

    /// Returns the padding-box size of a node (bounds minus border). This is
    /// the viewport extent used for scroll range calculations.
    pub(crate) fn scroll_viewport_size(&self, id: NodeId) -> Size {
        let Some(node) = self.node(id) else {
            return Size::ZERO;
        };
        let border = node.layout_border;
        Size::new(
            (node.bounds.size.width - border.horizontal()).max(0.0),
            (node.bounds.size.height - border.vertical()).max(0.0),
        )
    }

    /// Returns whether a node can scroll along an axis based on its overflow
    /// style and whether its content overflows its viewport.
    pub(crate) fn node_can_scroll(&self, id: NodeId, axis: ScrollAxis) -> bool {
        let Some(node) = self.node(id) else {
            return false;
        };
        let style = &node.computed_style;
        let content_size = self.scroll_content_size(id);
        let viewport_size = self.scroll_viewport_size(id);
        let (overflow, viewport_extent, content_extent) = match axis {
            ScrollAxis::Horizontal => (style.overflow_x, viewport_size.width, content_size.width),
            ScrollAxis::Vertical => (style.overflow_y, viewport_size.height, content_size.height),
        };
        let scrollable_style = matches!(overflow, Overflow::Scroll | Overflow::Auto);
        scrollable_style && content_extent > viewport_extent
    }

    /// Records a node that may need animation, layout-motion, or shared-flight
    /// processing. The set is intentionally conservative and never removes a
    /// live node merely because its current style stopped declaring motion.
    pub(crate) fn sync_motion_node(&mut self, id: NodeId) {
        let candidate = self.node(id).is_some_and(|node| {
            node.layout_id.is_some()
                || !node.computed_style.transition.properties.is_empty()
                || node.computed_style.animation.is_some()
        });
        if candidate {
            self.motion_nodes.insert(id);
        }
    }

    /// Updates the non-zero scroll-offset index after a direct offset write.
    pub(crate) fn sync_scrolled_node(&mut self, id: NodeId) {
        if self
            .node(id)
            .is_some_and(|node| node.scroll_offset != Point::ZERO)
        {
            self.scrolled_nodes.insert(id);
        } else {
            self.scrolled_nodes.remove(&id);
        }
    }

    /// Applies a scroll delta to the nearest scrollable ancestor of `target`,
    /// chaining any unconsumed delta upward through parent scroll containers.
    /// Returns the total consumed delta.
    fn apply_scroll_chain(&mut self, target: NodeId, delta: Point) -> Point {
        if delta == Point::ZERO {
            return Point::ZERO;
        }
        let mut remaining = delta;
        let mut total_consumed = Point::ZERO;
        let mut current = Some(target);
        let mut guard = 0_usize;
        while let Some(id) = current {
            if remaining == Point::ZERO {
                break;
            }
            guard += 1;
            if guard > self.nodes.len() + 1 {
                break;
            }
            let Some(node) = self.node(id) else {
                break;
            };
            let parent = node.parent;
            let offset = node.scroll_offset;
            let viewport = self.scroll_viewport_size(id);
            let content = self.scroll_content_size(id);
            let can_x = self.node_can_scroll(id, ScrollAxis::Horizontal);
            let can_y = self.node_can_scroll(id, ScrollAxis::Vertical);
            if can_x || can_y {
                let axis_delta = Point::new(
                    if can_x { remaining.x } else { 0.0 },
                    if can_y { remaining.y } else { 0.0 },
                );
                if axis_delta != Point::ZERO {
                    let result = apply_scroll_delta(offset, viewport, content, axis_delta);
                    if result.consumed != Point::ZERO {
                        let new_offset =
                            Point::new(offset.x + result.consumed.x, offset.y + result.consumed.y);
                        if let Some(node_mut) = self.node_mut(id) {
                            node_mut.scroll_offset = new_offset;
                            self.bump_hit_revision();
                        }
                        self.sync_scrolled_node(id);
                        self.scroll_revision = self.scroll_revision.wrapping_add(1);
                        self.mark_node_dirty(id, DirtyFlags::PAINT);
                        self.request_frame_internal();
                        total_consumed = Point::new(
                            total_consumed.x + result.consumed.x,
                            total_consumed.y + result.consumed.y,
                        );
                        remaining = Point::new(
                            remaining.x - result.consumed.x,
                            remaining.y - result.consumed.y,
                        );
                    }
                }
            }
            if self.node_blocks_scroll_chaining(id, ScrollAxis::Horizontal) {
                remaining.x = 0.0;
            }
            if self.node_blocks_scroll_chaining(id, ScrollAxis::Vertical) {
                remaining.y = 0.0;
            }
            current = parent;
        }
        if total_consumed != Point::ZERO {
            let root = self.root_ancestor(target);
            self.update_sticky_offsets(root);
        }
        total_consumed
    }

    /// Scrolls a specific node by a delta, clamping to its scrollable range.
    /// Returns the consumed delta.
    pub(crate) fn scroll_node_by(&mut self, id: NodeId, delta: Point) -> Point {
        let Some(node) = self.node(id) else {
            return Point::ZERO;
        };
        let offset = node.scroll_offset;
        let viewport = self.scroll_viewport_size(id);
        let content = self.scroll_content_size(id);
        let result = apply_scroll_delta(offset, viewport, content, delta);
        if result.consumed != Point::ZERO {
            let new_offset = Point::new(offset.x + result.consumed.x, offset.y + result.consumed.y);
            if let Some(node_mut) = self.node_mut(id) {
                node_mut.scroll_offset = new_offset;
                self.bump_hit_revision();
            }
            self.sync_scrolled_node(id);
            self.scroll_revision = self.scroll_revision.wrapping_add(1);
            self.mark_node_dirty(id, DirtyFlags::PAINT);
            self.request_frame_internal();
            let root = self.root_ancestor(id);
            self.update_sticky_offsets(root);
        }
        result.consumed
    }

    /// Re-clamps the scroll offset of a node to its current scrollable range.
    /// Called when the viewport or content size changes during layout.
    pub(crate) fn clamp_scroll_offset(&mut self, id: NodeId) {
        let Some(node) = self.node(id) else {
            return;
        };
        if node.keep_alive_hidden {
            // A hidden keep-alive branch keeps its scroll offset so the
            // position is restored when the branch is shown again. Its
            // content extent collapses while `display: none`, so clamping
            // here would wipe the offset.
            return;
        }
        let offset = node.scroll_offset;
        if offset == Point::ZERO {
            self.scrolled_nodes.remove(&id);
            return;
        }
        let viewport = self.scroll_viewport_size(id);
        let content = self.scroll_content_size(id);
        let max_x = (content.width - viewport.width).max(0.0);
        let max_y = (content.height - viewport.height).max(0.0);
        let clamped = Point::new(offset.x.clamp(0.0, max_x), offset.y.clamp(0.0, max_y));
        if clamped != offset {
            if let Some(node_mut) = self.node_mut(id) {
                node_mut.scroll_offset = clamped;
                self.bump_hit_revision();
            }
            self.scroll_revision = self.scroll_revision.wrapping_add(1);
            self.mark_node_dirty(id, DirtyFlags::PAINT);
        }
        self.sync_scrolled_node(id);
    }

    /// Re-clamps the scroll offsets of all nodes that have a non-zero offset.
    /// Called after layout when children may have changed the scrollable extent.
    /// Nodes inside an overlay content subtree that is currently measured
    /// naturally are skipped: their viewport still holds the last constrained
    /// layout, and the offset is clamped once the constrained layout ran.
    pub(crate) fn clamp_all_scroll_offsets(&mut self) {
        let skip = self.content_subtree_set(&self.natural_measuring_content());
        #[cfg(debug_assertions)]
        let ids: Vec<NodeId> = if self.force_full_pipeline {
            self.nodes
                .iter()
                .flatten()
                .filter(|node| node.scroll_offset != Point::ZERO)
                .map(|node| node.id)
                .collect()
        } else {
            self.scrolled_nodes.iter().copied().collect()
        };
        #[cfg(not(debug_assertions))]
        let ids: Vec<NodeId> = self.scrolled_nodes.iter().copied().collect();
        for id in ids {
            if skip.contains(&id) {
                continue;
            }
            self.clamp_scroll_offset(id);
        }
    }

    /// Publishes scroll metrics and size signals for all nodes that have
    /// registered signal consumers. Called after layout. Only sets signals
    /// when the value actually changed. Nodes inside an overlay content
    /// subtree that is still being measured naturally are skipped until the
    /// constrained layout has run, so consumers never see the uncapped
    /// viewport.
    pub(crate) fn publish_metrics(&mut self, subtree_set: &FastSet<NodeId>) {
        let skip = self.content_subtree_set(&self.measuring_content());
        // Collect updates first to avoid holding the shared borrow while
        // setting signals (which may trigger effects).
        let mut metrics_updates: Vec<(
            crate::reactive::Signal<crate::scroll::ScrollMetrics>,
            crate::scroll::ScrollMetrics,
        )> = Vec::new();
        let mut size_updates: Vec<(crate::reactive::Signal<Size>, Size)> = Vec::new();
        {
            let shared = self.shared.borrow();
            // Only nodes with registered consumers can publish, so the signal
            // maps replace the walk over the whole subtree.
            for (id, sig) in &shared.scroll_metrics_signals {
                if !subtree_set.contains(id) || skip.contains(id) {
                    continue;
                }
                let Some(node) = self.node(*id) else {
                    continue;
                };
                let metrics = crate::scroll::ScrollMetrics {
                    offset: node.scroll_offset,
                    viewport: self.scroll_viewport_size(*id),
                    content: node.scroll_content_size,
                };
                if sig.get_untracked() != metrics {
                    metrics_updates.push((*sig, metrics));
                }
            }
            for (id, sig) in &shared.size_signals {
                if !subtree_set.contains(id) || skip.contains(id) {
                    continue;
                }
                let Some(node) = self.node(*id) else {
                    continue;
                };
                let size = node.bounds.size;
                if sig.get_untracked() != size {
                    size_updates.push((*sig, size));
                }
            }
        }
        for (sig, metrics) in metrics_updates {
            sig.set(metrics);
        }
        for (sig, size) in size_updates {
            sig.set(size);
        }
    }

    /// Updates the tree-level counter that tracks how many nodes are sticky.
    pub(crate) fn track_sticky_transition(&mut self, was_sticky: bool, is_sticky: bool) {
        if was_sticky && !is_sticky {
            self.sticky_node_count = self.sticky_node_count.saturating_sub(1);
        } else if !was_sticky && is_sticky {
            self.sticky_node_count = self.sticky_node_count.saturating_add(1);
        }
    }

    /// Recomputes the sticky offsets of the subtree rooted at `root` in one
    /// top-down pass. Trees without sticky nodes return immediately.
    pub(crate) fn update_sticky_offsets(&mut self, root: NodeId) {
        if self.sticky_node_count == 0 {
            return;
        }
        let mut updates = Vec::new();
        self.collect_sticky_offsets(root, StickyContext::default(), &mut updates);
        let mut changed = false;
        let mut changed_ids = Vec::new();
        for (id, offset) in updates {
            if let Some(node) = self.node_mut(id)
                && node.sticky_offset != offset
            {
                node.sticky_offset = offset;
                self.bump_hit_revision();
                changed = true;
                changed_ids.push(id);
            }
        }
        if !changed {
            return;
        }
        // Parents must rebuild so cached subtrees are placed at their new
        // offset; the sticky node itself can keep its cached picture because
        // `paint_node` translates cached output by the passed offset.
        for id in changed_ids {
            let mut parent = self.node(id).and_then(|node| node.parent);
            if parent.is_none() {
                self.mark_node_dirty(id, DirtyFlags::PAINT);
            }
            while let Some(parent_id) = parent {
                if self.node(parent_id).is_none() {
                    break;
                }
                self.set_paint_subtree_dirty(parent_id, true);
                parent = self.node(parent_id).and_then(|node| node.parent);
            }
        }
    }

    fn collect_sticky_offsets(
        &self,
        id: NodeId,
        ctx: StickyContext,
        updates: &mut Vec<(NodeId, Point)>,
    ) {
        let Some(node) = self.node(id) else {
            return;
        };
        let is_fragment = node.is_fragment();
        let hidden = node.computed_style.display == Display::None;
        if is_fragment {
            if node.sticky_offset != Point::ZERO {
                updates.push((id, Point::ZERO));
            }
            let child_ctx = StickyContext {
                accum: ctx.accum.descend(node),
                ..ctx
            };
            for child in node.children.iter().copied() {
                self.collect_sticky_offsets(child, child_ctx, updates);
            }
            return;
        }
        let pre_origin = Point::new(
            node.bounds.origin.x - ctx.accum.scroll.x + ctx.accum.sticky.x,
            node.bounds.origin.y - ctx.accum.scroll.y + ctx.accum.sticky.y,
        );
        let size = node.bounds.size;
        let style = &node.computed_style;
        let sticky_active = style.position == Position::Sticky && !hidden;
        let offset = if sticky_active {
            let mut shift = Point::ZERO;
            if let Some(container) = ctx.container_y {
                let basis = container.size.height.max(0.0);
                let top = style
                    .inset_top
                    .resolve(16.0, basis)
                    .filter(|value| value.is_finite());
                let bottom = style
                    .inset_bottom
                    .resolve(16.0, basis)
                    .filter(|value| value.is_finite());
                if let Some(top) = top {
                    let target = container.top() + top;
                    if pre_origin.y < target {
                        shift.y = target - pre_origin.y;
                    }
                } else if let Some(bottom) = bottom {
                    let target_bottom = container.bottom() - bottom;
                    if pre_origin.y + size.height > target_bottom {
                        shift.y = target_bottom - (pre_origin.y + size.height);
                    }
                }
            }
            if let Some(container) = ctx.container_x {
                let basis = container.size.width.max(0.0);
                let left = style
                    .inset_left
                    .resolve(16.0, basis)
                    .filter(|value| value.is_finite());
                let right = style
                    .inset_right
                    .resolve(16.0, basis)
                    .filter(|value| value.is_finite());
                if let Some(left) = left {
                    let target = container.left() + left;
                    if pre_origin.x < target {
                        shift.x = target - pre_origin.x;
                    }
                } else if let Some(right) = right {
                    let target_right = container.right() - right;
                    if pre_origin.x + size.width > target_right {
                        shift.x = target_right - (pre_origin.x + size.width);
                    }
                }
            }
            if let Some(block) = ctx.containing_block {
                let basis = block.size.width.max(0.0);
                let margin = |length: Length| {
                    length
                        .resolve(16.0, basis)
                        .filter(|value| value.is_finite())
                        .unwrap_or(0.0)
                };
                let min_x = block.left() + margin(style.margin_left);
                let max_x = block.right() - size.width - margin(style.margin_right);
                let min_y = block.top() + margin(style.margin_top);
                let max_y = block.bottom() - size.height - margin(style.margin_bottom);
                shift.x = clamp_sticky_shift(shift.x, pre_origin.x, min_x, max_x);
                shift.y = clamp_sticky_shift(shift.y, pre_origin.y, min_y, max_y);
            }
            if shift.x.is_finite() && shift.y.is_finite() {
                shift
            } else {
                Point::ZERO
            }
        } else {
            Point::ZERO
        };
        if node.sticky_offset != offset {
            updates.push((id, offset));
        }

        let visual_bounds = Rect::from_origin_size(
            Point::new(pre_origin.x + offset.x, pre_origin.y + offset.y),
            size,
        );
        let inset_rect = |rect: Rect, by: Insets| {
            Rect::from_origin_size(
                Point::new(rect.origin.x + by.left, rect.origin.y + by.top),
                Size::new(
                    (rect.size.width - by.horizontal()).max(0.0),
                    (rect.size.height - by.vertical()).max(0.0),
                ),
            )
        };
        let padding_box = inset_rect(visual_bounds, node.layout_border);
        let mut content_box = inset_rect(padding_box, node.layout_padding);
        if style.overflow_x != Overflow::Visible {
            let extent = (node.scroll_content_size.width
                - node.layout_padding.left
                - node.layout_padding.right)
                .max(0.0);
            if extent > content_box.size.width {
                content_box.size.width = extent;
            }
        }
        if style.overflow_y != Overflow::Visible {
            let extent = (node.scroll_content_size.height
                - node.layout_padding.top
                - node.layout_padding.bottom)
                .max(0.0);
            if extent > content_box.size.height {
                content_box.size.height = extent;
            }
        }
        let child_ctx = StickyContext {
            accum: ctx.accum.descend(node),
            container_x: if style.overflow_x != Overflow::Visible {
                Some(padding_box)
            } else {
                ctx.container_x
            },
            container_y: if style.overflow_y != Overflow::Visible {
                Some(padding_box)
            } else {
                ctx.container_y
            },
            containing_block: Some(content_box),
        };
        for child in node.children.iter().copied() {
            self.collect_sticky_offsets(child, child_ctx, updates);
        }
    }

    /// Revision counter bumped whenever any scroll offset changes.
    pub(crate) fn scroll_revision(&self) -> u64 {
        self.scroll_revision
    }

    /// Records that something a hit test reads has changed: bounds, scroll
    /// or sticky offsets, the style fields listed in `hit_test_style_changed`,
    /// exit state, roots, or overlay entries.
    pub(crate) fn bump_hit_revision(&mut self) {
        self.hit_revision = self.hit_revision.wrapping_add(1);
    }

    /// Bumps the structure revision, invalidating the node lists the frame
    /// pipeline cached per root.
    pub(crate) fn bump_structure_revision(&mut self) {
        self.structure_revision = self.structure_revision.wrapping_add(1);
    }

    /// Returns the current scroll offset of a node.
    pub fn scroll_offset(&self, id: NodeId) -> Point {
        self.node(id)
            .map(|n| n.scroll_offset)
            .unwrap_or(Point::ZERO)
    }

    /// Sets the scroll offset of a node, clamping to its scrollable range.
    pub fn set_scroll_offset(&mut self, id: NodeId, offset: Point) {
        if self.node(id).is_none() {
            return;
        }
        let content = self.scroll_content_size(id);
        let viewport = self.scroll_viewport_size(id);
        let max_x = (content.width - viewport.width).max(0.0);
        let max_y = (content.height - viewport.height).max(0.0);
        let clamped = Point::new(offset.x.clamp(0.0, max_x), offset.y.clamp(0.0, max_y));
        let changed = self.node(id).is_some_and(|n| n.scroll_offset != clamped);
        if changed {
            if let Some(node_mut) = self.node_mut(id) {
                node_mut.scroll_offset = clamped;
                self.bump_hit_revision();
            }
            self.sync_scrolled_node(id);
            self.scroll_revision = self.scroll_revision.wrapping_add(1);
            self.mark_node_dirty(id, DirtyFlags::PAINT);
            self.request_frame_internal();
            let root = self.root_ancestor(id);
            self.update_sticky_offsets(root);
        }
    }

    /// Locks scrolling for the whole tree. While locked, scroll input is
    /// dispatched to handlers but no scroll offset changes. Calls nest.
    pub fn lock_scroll(&mut self) {
        self.explicit_scroll_locks += 1;
        self.scroll_lock_count += 1;
        self.shared.borrow_mut().scroll_lock_count = self.scroll_lock_count;
    }

    /// Releases one level of scroll lock acquired with [`UiTree::lock_scroll`].
    pub fn unlock_scroll(&mut self) {
        self.explicit_scroll_locks = self.explicit_scroll_locks.saturating_sub(1);
        self.scroll_lock_count = self.scroll_lock_count.saturating_sub(1);
        self.shared.borrow_mut().scroll_lock_count = self.scroll_lock_count;
    }

    /// Returns whether scrolling is currently locked.
    pub fn is_scroll_locked(&self) -> bool {
        self.scroll_lock_count > 0
    }

    /// Scrolls the nearest scrollable ancestors of `target` so that `target`
    /// becomes fully visible. After each ancestor is scrolled, the target's
    /// visual position is recomputed so outer containers see the updated
    /// position (nested scroll containers). The viewport is the padding box.
    /// If the target is larger than the viewport, the nearest edge is aligned
    /// and repeated calls do not oscillate.
    /// Returns whether any offset changed.
    pub(crate) fn scroll_into_view(&mut self, target: NodeId) -> bool {
        let Some(target_node) = self.node(target) else {
            return false;
        };
        let target_size = target_node.bounds.size;
        let mut changed = false;
        let mut current = target_node.parent;
        let mut guard = 0_usize;
        while let Some(id) = current {
            guard += 1;
            if guard > self.nodes.len() + 1 {
                break;
            }
            let Some(node) = self.node(id) else {
                break;
            };
            let parent = node.parent;
            let can_x = self.node_can_scroll(id, ScrollAxis::Horizontal);
            let can_y = self.node_can_scroll(id, ScrollAxis::Vertical);
            if can_x || can_y {
                let Some(target_visual) = self.scrolled_bounds(target) else {
                    break;
                };
                // The container's viewport is at its scrolled position
                // (accounting for outer scroll offsets), not its layout
                // position. scrolled_bounds starts from the parent, so the
                // container's own offset is excluded. Scroll requests work in
                // this layout space, without transforms.
                let Some(container_visual) = self.scrolled_bounds(id) else {
                    break;
                };
                let viewport_size = self.scroll_viewport_size(id);
                let border = node.layout_border;
                let viewport_origin = Point::new(
                    container_visual.origin.x + border.left,
                    container_visual.origin.y + border.top,
                );
                let viewport = Rect::from_origin_size(viewport_origin, viewport_size);
                let offset = node.scroll_offset;
                let delta = scroll_into_view_delta(viewport, target_visual, offset);
                let axis_delta = Point::new(
                    if can_x {
                        if target_size.width > viewport_size.width {
                            delta.x.min(0.0)
                        } else {
                            delta.x
                        }
                    } else {
                        0.0
                    },
                    if can_y {
                        if target_size.height > viewport_size.height {
                            delta.y.min(0.0)
                        } else {
                            delta.y
                        }
                    } else {
                        0.0
                    },
                );
                if axis_delta != Point::ZERO {
                    let consumed = self.scroll_node_by(id, axis_delta);
                    if consumed != Point::ZERO {
                        changed = true;
                    }
                }
            }
            current = parent;
        }
        changed
    }

    /// Scrolls the nearest scrollable ancestors of `target` minimally so
    /// that the window-space rectangle `target_rect` (for example an editor
    /// caret) becomes visible. After each ancestor scrolls, the rectangle is
    /// shifted by the consumed delta so outer containers see its new position.
    /// Returns whether any offset changed.
    pub(crate) fn scroll_rect_into_view(&mut self, target: NodeId, target_rect: Rect) -> bool {
        let Some(target_node) = self.node(target) else {
            return false;
        };
        let mut rect = target_rect;
        let mut changed = false;
        let mut current = target_node.parent;
        let mut guard = 0_usize;
        while let Some(id) = current {
            guard += 1;
            if guard > self.nodes.len() + 1 {
                break;
            }
            let Some(node) = self.node(id) else {
                break;
            };
            let parent = node.parent;
            let can_x = self.node_can_scroll(id, ScrollAxis::Horizontal);
            let can_y = self.node_can_scroll(id, ScrollAxis::Vertical);
            if can_x || can_y {
                let Some(container_visual) = self.scrolled_bounds(id) else {
                    break;
                };
                let viewport_size = self.scroll_viewport_size(id);
                let border = node.layout_border;
                let viewport_origin = Point::new(
                    container_visual.origin.x + border.left,
                    container_visual.origin.y + border.top,
                );
                let viewport = Rect::from_origin_size(viewport_origin, viewport_size);
                let offset = node.scroll_offset;
                let delta = scroll_into_view_delta(viewport, rect, offset);
                let axis_delta = Point::new(
                    if can_x {
                        if rect.size.width > viewport_size.width {
                            delta.x.min(0.0)
                        } else {
                            delta.x
                        }
                    } else {
                        0.0
                    },
                    if can_y {
                        if rect.size.height > viewport_size.height {
                            delta.y.min(0.0)
                        } else {
                            delta.y
                        }
                    } else {
                        0.0
                    },
                );
                if axis_delta != Point::ZERO {
                    let before = self.scrolled_bounds(target).map(|bounds| bounds.origin);
                    let consumed = self.scroll_node_by(id, axis_delta);
                    if consumed != Point::ZERO {
                        changed = true;
                        let after = self.scrolled_bounds(target).map(|bounds| bounds.origin);
                        if let (Some(before), Some(after)) = (before, after) {
                            rect.origin.x += after.x - before.x;
                            rect.origin.y += after.y - before.y;
                        } else {
                            rect.origin.x -= consumed.x;
                            rect.origin.y -= consumed.y;
                        }
                    }
                }
            }
            current = parent;
        }
        changed
    }

    fn handle_file_drop(&mut self, file_drop: &FileDropEvent, input: &InputEvent) -> bool {
        match file_drop {
            FileDropEvent::Hovered { position, .. } => {
                self.last_pointer = Some(*position);
                let hit = self.hit_test(*position);
                let previous = self.file_drag.as_ref().and_then(|drag| drag.target);
                let mut handled = false;
                if previous != hit {
                    if let Some(old) = previous
                        && self.node(old).is_some()
                    {
                        let result = self.dispatch_event(Event::DragEnd, input, old, true);
                        handled |= result.handled;
                    }
                    self.file_drag = hit.map(|target| FileDragState {
                        target: Some(target),
                        active: false,
                    });
                    if let Some(target) = hit {
                        let result = self.dispatch_event(Event::DragStart, input, target, true);
                        handled |= result.handled;
                        self.file_drag = Some(FileDragState {
                            target: Some(target),
                            active: true,
                        });
                    }
                } else if let Some(target) = hit {
                    let result = self.dispatch_event(Event::Drag, input, target, true);
                    handled |= result.handled;
                    if let Some(drag) = &mut self.file_drag {
                        drag.active = true;
                    } else {
                        self.file_drag = Some(FileDragState {
                            target: Some(target),
                            active: true,
                        });
                    }
                }
                handled
            }
            FileDropEvent::Dropped { position, .. } => {
                self.last_pointer = Some(*position);
                let hit = self.hit_test(*position);
                let previous = self.file_drag.as_ref().and_then(|drag| drag.target);
                let mut handled = false;
                if let Some(target) = hit.or(previous)
                    && self.node(target).is_some()
                {
                    let result = self.dispatch_event(Event::Drop, input, target, true);
                    handled |= result.handled;
                }
                if let Some(drag) = self.file_drag.take()
                    && drag.active
                    && let Some(target) = drag.target
                    && self.node(target).is_some()
                {
                    let result = self.dispatch_event(Event::DragEnd, input, target, true);
                    handled |= result.handled;
                }
                handled
            }
            FileDropEvent::Left => {
                let mut handled = false;
                if let Some(drag) = self.file_drag.take()
                    && drag.active
                    && let Some(target) = drag.target
                    && self.node(target).is_some()
                {
                    let result = self.dispatch_event(Event::DragEnd, input, target, true);
                    handled |= result.handled;
                }
                handled
            }
        }
    }

    fn handle_window(&mut self, window: &WindowEvent, input: &InputEvent) -> bool {
        match window {
            WindowEvent::Focused(false) => {
                self.set_window_focused(false);
                if let Some(focused) = self.focus.focused() {
                    self.suspended_focus = Some((focused, self.focus.focus_visible()));
                }
                let mut changed = self.set_focus_inner(None, false, input, true);
                if self.modifiers != Modifiers::NONE {
                    self.modifiers = Modifiers::NONE;
                    changed = true;
                }
                changed
            }
            WindowEvent::Focused(true) => {
                self.set_window_focused(true);
                let Some((id, focus_visible)) = self.suspended_focus.take() else {
                    return false;
                };
                if self.node(id).is_some() {
                    self.set_focus(Some(id), focus_visible, input)
                } else {
                    false
                }
            }
            WindowEvent::CloseRequested | WindowEvent::CreateFailed(_) => false,
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged(_) => {
                self.force_frame = true;
                self.force_frame_changed = true;
                self.request_frame_internal();
                false
            }
            WindowEvent::ThemeChanged(dark) => {
                self.system_dark_mode = *dark;
                self.apply_color_scheme();
                false
            }
            WindowEvent::SettingsChanged(settings) => {
                let font_scale = if settings.font_scale.is_finite() && settings.font_scale > 0.0 {
                    settings.font_scale
                } else {
                    1.0
                };
                self.system_dark_mode = settings.dark_mode;
                if self.font_scale != font_scale {
                    self.font_scale = font_scale;
                    self.mark_all_style_dirty();
                    self.request_frame_internal();
                }
                self.apply_color_scheme();
                self.set_reduced_motion(settings.reduced_motion);
                false
            }
        }
    }

    /// Re-runs the hover hit test at the last known pointer position after a
    /// frame. Layout or scroll changes can move nodes under a stationary
    /// pointer; without this, hover would stay on the old node until the mouse
    /// moves again. Returns whether the hovered node changed so the caller can
    /// recompute the frame's cursor from the new layout.
    fn refresh_hover_after_frame(&mut self) -> bool {
        let Some(position) = self.last_pointer else {
            return false;
        };
        // Skip while a pointer is captured or pressed: hover is suppressed
        // during drags and captures.
        if self.pointer_capture.is_some() || self.pressed.is_some() {
            return false;
        }
        let target = self.hit_test(position);
        let previous = self.hovered;
        if target != previous {
            let input = synthetic_input();
            self.update_hover(target, &input);
        }
        self.hovered != previous
    }

    /// Returns the hovered node when it lies below a root framed by this call.
    /// `None` selects the first document root and the overlay root used by
    /// `frame`. Physical `parent` links make portal content belong to the
    /// overlay root rather than its logical parent.
    fn hovered_in_framed_root(&self, root: Option<NodeId>) -> Option<NodeId> {
        self.hovered.filter(|hovered| {
            let mut current = Some(*hovered);
            let mut guard = 0_usize;
            while let Some(id) = current {
                if root == Some(id)
                    || (root.is_none()
                        && (self.roots.first() == Some(&id) || self.overlay_root == Some(id)))
                {
                    return true;
                }
                guard += 1;
                if guard > self.nodes.len() + 1 {
                    return false;
                }
                current = self.node(id).and_then(|node| node.parent);
            }
            false
        })
    }

    fn update_hover(&mut self, target: Option<NodeId>, input: &InputEvent) -> bool {
        let target = target.filter(|id| self.node(*id).is_some());
        if self.hovered == target {
            return false;
        }
        let old_chain = self.chain_root_to_node(self.hovered);
        let new_chain = self.chain_root_to_node(target);
        self.hovered = target;
        let mut handled = false;
        let leaves: Vec<NodeId> = old_chain
            .iter()
            .rev()
            .filter(|node| !new_chain.contains(node))
            .copied()
            .collect();
        for node in leaves {
            if self.node(node).is_some() {
                let result = self.dispatch_event(Event::PointerLeave, input, node, false);
                handled |= result.handled;
            }
        }
        let enters: Vec<NodeId> = new_chain
            .iter()
            .filter(|node| !old_chain.contains(node))
            .copied()
            .collect();
        for node in enters {
            if self.node(node).is_some() {
                let result = self.dispatch_event(Event::PointerEnter, input, node, false);
                handled |= result.handled;
            }
        }
        self.request_frame_internal();
        handled
    }

    fn chain_root_to_node(&self, target: Option<NodeId>) -> Vec<NodeId> {
        let mut chain = Vec::new();
        let mut current = target;
        let mut guard = 0_usize;
        while let Some(node) = current {
            if self.node(node).is_none() {
                break;
            }
            chain.push(node);
            guard += 1;
            if guard > self.nodes.len() + 1 {
                break;
            }
            current = self
                .node(node)
                .and_then(|node| node.logical_parent.or(node.parent));
        }
        chain.reverse();
        chain
    }

    fn resolve_surviving(
        &self,
        chain: &[NodeId],
        excluded: Option<&FastSet<NodeId>>,
    ) -> Option<NodeId> {
        let mut fallback = None;
        for id in chain.iter().rev().copied() {
            if excluded.is_some_and(|set| set.contains(&id)) {
                continue;
            }
            let Some(node) = self.node(id) else {
                continue;
            };
            if !node.is_fragment() {
                return Some(id);
            }
            if fallback.is_none() {
                fallback = Some(id);
            }
        }
        fallback
    }

    fn drag_target(&self) -> Option<NodeId> {
        self.pointer_capture.or_else(|| {
            self.drag
                .as_ref()
                .and_then(|drag| self.resolve_surviving(&drag.chain, None))
        })
    }

    fn common_ancestor(&self, press: NodeId, release: NodeId) -> Option<NodeId> {
        let press_chain = self.chain_root_to_node(Some(press));
        let release_chain = self.chain_root_to_node(Some(release));
        let mut common_end = 0_usize;
        for (left, right) in press_chain.iter().zip(release_chain.iter()) {
            if left != right {
                break;
            }
            if self.node(*left).is_none() {
                break;
            }
            common_end += 1;
        }
        if common_end == 0 {
            return None;
        }
        if let Some(id) = press_chain[..common_end]
            .iter()
            .rev()
            .copied()
            .find(|id| self.node(*id).is_some_and(|node| !node.is_fragment()))
        {
            return Some(id);
        }
        press_chain[..common_end].last().copied()
    }

    fn find_focusable(&self, id: NodeId) -> Option<NodeId> {
        let mut current = Some(id);
        while let Some(node_id) = current {
            let node = self.node(node_id)?;
            if node.is_focusable() {
                return Some(node_id);
            }
            current = node.logical_parent.or(node.parent);
        }
        None
    }

    /// Returns the element that a click on `id` activates through a label.
    ///
    /// The nearest ancestor with a `for` attribute names its control by `id`.
    /// Focusable content between the two handles its own clicks. A control
    /// that cannot take the focus itself, such as a radio group, passes it to
    /// its first tab stop; a disabled control yields nothing. The flag tells
    /// whether the element is the named control itself.
    fn label_target(&self, id: NodeId) -> Option<(NodeId, bool)> {
        let mut current = Some(id);
        while let Some(node_id) = current {
            let node = self.node(node_id)?;
            if node.is_focusable() {
                return None;
            }
            if let Some(reference) = node.attribute("for") {
                let control = crate::pipeline::resolve_dom_id(self, &reference)?;
                let control_node = self.node(control)?;
                if control_node.is_focusable() {
                    return Some((control, true));
                }
                if control_node.is_disabled() {
                    return None;
                }
                let mut stops = Vec::new();
                self.collect_tabbables(control, &mut stops, &mut 0, &mut None);
                return stops.first().map(|(_, _, stop)| (*stop, false));
            }
            current = node.logical_parent.or(node.parent);
        }
        None
    }

    /// Focuses the control of a clicked label and clicks it when it is a
    /// button, checkbox, switch, or radio button.
    fn activate_label(&mut self, id: NodeId, input: &InputEvent) -> bool {
        let Some((target, direct)) = self.label_target(id) else {
            return false;
        };
        let mut handled = self.set_focus(Some(target), false, input);
        let Some(node) = self.node(target) else {
            return handled;
        };
        let clickable = matches!(
            node.resolved_role(),
            AccessRole::Button | AccessRole::Checkbox | AccessRole::Switch | AccessRole::Radio
        );
        if direct && clickable {
            let click = synthetic_pointer_input(PointerPhase::Up, node.bounds.center());
            handled |= self
                .dispatch_event(Event::Click, &click, target, true)
                .handled;
        }
        handled
    }

    fn collect_tabbables(
        &self,
        id: NodeId,
        out: &mut Vec<(i32, usize, NodeId)>,
        order: &mut usize,
        track: &mut Option<(NodeId, Option<usize>)>,
    ) {
        let mut visited = FastSet::default();
        self.collect_tabbables_in(id, out, order, &mut visited, track);
    }

    fn collect_tabbables_in(
        &self,
        id: NodeId,
        out: &mut Vec<(i32, usize, NodeId)>,
        order: &mut usize,
        visited: &mut FastSet<NodeId>,
        track: &mut Option<(NodeId, Option<usize>)>,
    ) {
        if !visited.insert(id) {
            return;
        }
        let Some(node) = self.node(id) else {
            return;
        };
        if !node.is_fragment() {
            if node.computed_style.display == Display::None {
                return;
            }
            if node.is_focusable()
                && let Some(tab_index) = node.tab_index()
                && tab_index >= 0
            {
                out.push((tab_index, *order, id));
            }
        }
        if let Some((target, found)) = track
            && id == *target
            && found.is_none()
        {
            *found = Some(*order);
        }
        *order += 1;
        for child in node.children.iter().copied() {
            self.collect_tabbables_in(child, out, order, visited, track);
        }
        if let Some(overlay_id) = node.overlay
            && let Some(entry) = self
                .overlay_entries
                .iter()
                .find(|entry| entry.id == overlay_id)
        {
            let content = entry.content;
            self.collect_tabbables_in(content, out, order, visited, track);
        }
    }

    fn tab_focus(&mut self, reverse: bool) -> bool {
        let scope_root = self.focus.top_scope_root().or_else(|| {
            self.focus
                .top_scope()
                .filter(|scope| scope.trapped)
                .and_then(|scope| {
                    let id = NodeId(scope.id);
                    if self.node(id).is_some() {
                        Some(id)
                    } else {
                        None
                    }
                })
        });
        let roots: Vec<NodeId> = match scope_root {
            Some(root) => vec![root],
            None => self.roots.clone(),
        };
        let mut collected = Vec::new();
        let mut order = 0_usize;
        let current = self.focus.focused();
        let mut track: Option<(NodeId, Option<usize>)> = current.map(|id| (id, None));
        for root in roots {
            if self.node(root).is_some() {
                self.collect_tabbables(root, &mut collected, &mut order, &mut track);
            }
        }
        let focused_order = track.and_then(|(_, found)| found);
        collected.sort_by_key(|(tab_index, document_order, _)| {
            let positive = *tab_index > 0;
            (
                if positive { 0_u8 } else { 1_u8 },
                *tab_index,
                *document_order,
            )
        });
        let candidates: Vec<NodeId> = collected.iter().map(|(_, _, id)| *id).collect();
        if candidates.is_empty() {
            return false;
        }
        let index = current.and_then(|focused| candidates.iter().position(|id| *id == focused));
        let next = match index {
            Some(i) if reverse => candidates[if i == 0 { candidates.len() - 1 } else { i - 1 }],
            Some(i) => candidates[(i + 1) % candidates.len()],
            None => match current.zip(focused_order) {
                // The focused node is no tab candidate (for example
                // tabindex=-1): continue from its position in document
                // order instead of jumping to the start or end. It takes
                // the place of a zero-tabindex entry at its document order.
                Some((focused, document_order)) => {
                    let tab_index = self
                        .node(focused)
                        .and_then(|node| node.tab_index())
                        .unwrap_or(0)
                        .max(0);
                    let key = (u8::from(tab_index == 0), tab_index, document_order);
                    let position = collected
                        .partition_point(|(ti, order, _)| (u8::from(*ti == 0), *ti, *order) < key);
                    if reverse {
                        if position == 0 {
                            candidates[candidates.len() - 1]
                        } else {
                            collected[position - 1].2
                        }
                    } else if position < collected.len() {
                        collected[position].2
                    } else {
                        candidates[0]
                    }
                }
                // No focused node, or the focused node lies outside the
                // collected roots: keep the previous wrap-around behavior.
                None => {
                    if reverse {
                        candidates[candidates.len() - 1]
                    } else {
                        candidates[0]
                    }
                }
            },
        };
        let input = synthetic_input();
        self.set_focus(Some(next), true, &input)
    }

    fn set_focus(
        &mut self,
        target: Option<NodeId>,
        via_keyboard: bool,
        input: &InputEvent,
    ) -> bool {
        self.set_focus_inner(target, via_keyboard, input, false)
    }

    fn set_focus_inner(
        &mut self,
        target: Option<NodeId>,
        via_keyboard: bool,
        input: &InputEvent,
        force: bool,
    ) -> bool {
        if let Some(id) = target
            && self.node(id).is_none()
        {
            return false;
        }
        if let Some(root) = self.focus.trapping_scope_root()
            && self.node(root).is_some()
        {
            match target {
                Some(id) => {
                    if !self.is_within(id, root)
                        && !self.is_in_notification_layer(id)
                        && self.node_is_logically_attached(id)
                    {
                        return false;
                    }
                }
                None => {
                    if !force {
                        let old = self.focus.focused();
                        if old.is_some_and(|focused| {
                            self.node(focused).is_some() && self.is_within(focused, root)
                        }) {
                            return false;
                        }
                    }
                }
            }
        }
        if let Some(id) = target
            && let Some(index) = self.top_dismissable_index()
        {
            let entry = &self.overlay_entries[index];
            let content = entry.content;
            let dismiss_on_focus = entry.dismiss.on_focus_outside;
            let ignored = self.is_within(id, content)
                || self.is_in_notification_layer(id)
                || self.dismissed_by_outside_ignored(entry, id);
            if dismiss_on_focus && self.focus.focused() != Some(id) && !ignored {
                self.dismiss_overlay_at(index, DismissReason::FocusOutside);
            }
        }
        let old = self.focus.focused();
        let old_visible = self.focus.focus_visible();
        // Text fields take keyboard input, so they show their focus no matter
        // how it arrived.
        let visible = via_keyboard
            || target.is_some_and(|id| self.node(id).is_some_and(crate::pipeline::is_text_field));
        if old == target && (target.is_none() || old_visible == visible) {
            return false;
        }
        match target {
            Some(id) => {
                self.focus.focus(id, visible);
            }
            None => {
                self.focus.blur();
            }
        }
        self.publish_focus_state();
        let changed = old != target || old_visible != self.focus.focus_visible();
        if changed {
            if old != target && self.focus_dispatch_depth < 8 {
                self.focus_dispatch_depth += 1;
                if let Some(old_id) = old
                    && self.node(old_id).is_some()
                {
                    if self.ime_composition == Some(old_id) {
                        let ime_input = InputEvent::Ime(ImeEvent::Disabled);
                        let _ = self.dispatch_event(Event::TextInput, &ime_input, old_id, false);
                    }
                    let _ = self.dispatch_event(Event::Blur, input, old_id, false);
                }
                // A Blur handler can move the focus again through
                // `EventCtx::focus`, which `apply_event_actions` applies at
                // the end of the Blur dispatch; send Focus only when the
                // target is still the focused node.
                if let Some(new_id) = target
                    && self.node(new_id).is_some()
                    && self.focus.focused() == target
                {
                    let _ = self.dispatch_event(Event::Focus, input, new_id, false);
                }
                self.focus_dispatch_depth -= 1;
            }
            // Scroll the newly focused node into view within its scroll
            // containers. Only for keyboard and programmatic focus, not
            // pointer focus: scrolling on click would move the target out
            // from under the pointer.
            let is_pointer_focus = matches!(input, InputEvent::Pointer(_));
            if !is_pointer_focus
                && let Some(new_id) = target
                && self.node(new_id).is_some()
                && old != target
            {
                self.scroll_into_view(new_id);
            }
            self.request_frame_internal();
        }
        changed
    }

    /// Publishes the focused node and its ancestor chain to the shared state
    /// consumed by `focused_node`, `is_focused_within`, and `is_focus_visible`.
    fn publish_focus_state(&self) {
        let focused = self.focus.focused();
        let mut ancestors = Vec::new();
        if let Some(start) = focused {
            let mut current = Some(start);
            let mut guard = 0_usize;
            while let Some(id) = current {
                ancestors.push(id);
                guard += 1;
                if guard > self.nodes.len() + 1 {
                    break;
                }
                current = self
                    .node(id)
                    .and_then(|node| node.logical_parent.or(node.parent));
            }
        }
        let signal = {
            let mut shared = self.shared.borrow_mut();
            shared.focused_ancestors = ancestors;
            shared.focus_visible = focused.is_some() && self.focus.focus_visible();
            shared.focused_node_signal
        };
        if let Some(signal) = signal
            && signal.get_untracked() != focused
        {
            signal.set(focused);
        }
    }

    /// Clears the focus when the focused node became hidden or disabled.
    ///
    /// `framed` holds the nodes of the root that was just styled. The check
    /// reads computed styles, so it only decides for a focused node inside that
    /// root; a node of the other root (main tree versus overlay layer) is
    /// validated when its own root runs, with its own fresh styles.
    pub(crate) fn clear_invalid_focus(&mut self, framed: &FastSet<NodeId>) -> bool {
        let Some(focused) = self.focus.focused() else {
            return false;
        };
        if !framed.contains(&focused) {
            return false;
        }
        let Some(node) = self.node(focused) else {
            let input = synthetic_input();
            return self.set_focus_inner(None, false, &input, true);
        };
        if !node.is_disabled() {
            let mut hidden = false;
            let mut current = Some(focused);
            let mut guard = 0_usize;
            while let Some(id) = current {
                let Some(current_node) = self.node(id) else {
                    break;
                };
                if current_node.computed_style.display == Display::None
                    || current_node.presence_exiting
                {
                    hidden = true;
                    break;
                }
                guard += 1;
                if guard > self.nodes.len() + 1 {
                    break;
                }
                current = current_node.parent;
            }
            if !hidden {
                return false;
            }
        }
        let input = synthetic_input();
        self.set_focus_inner(None, false, &input, true)
    }

    #[allow(clippy::too_many_arguments)]
    fn run_handlers_at(
        &mut self,
        node_id: NodeId,
        semantic: Event,
        input: &InputEvent,
        target: NodeId,
        phase: EventPhase,
        modifiers: Modifiers,
        pointer_position: Option<Point>,
        clipboard: &Rc<dyn Clipboard>,
        actions: &Rc<RefCell<EventActions>>,
    ) -> (bool, bool) {
        let capture = phase == EventPhase::Capture;
        let count = self
            .node(node_id)
            .map(|node| {
                if capture {
                    node.capture_handlers.len()
                } else {
                    node.handlers.len()
                }
            })
            .unwrap_or(0);
        let mut matched = false;
        for index in 0..count {
            if self.node(node_id).is_none() {
                return (matched, true);
            }
            let mut cx = EventCtx::new(
                semantic,
                input,
                target,
                node_id,
                phase,
                modifiers,
                pointer_position,
            );
            cx.set_services(Rc::clone(clipboard), Rc::clone(actions));
            cx.set_now(self.event_now);
            let ran = {
                let Some(node) = self.node_mut(node_id) else {
                    return (matched, true);
                };
                let list = if capture {
                    &mut node.capture_handlers
                } else {
                    &mut node.handlers
                };
                match list.get_mut(index) {
                    Some((event, handler)) if *event == semantic => {
                        handler(&mut cx);
                        true
                    }
                    _ => false,
                }
            };
            if ran {
                matched = true;
                if cx.is_propagation_stopped() {
                    return (matched, true);
                }
            }
        }
        (matched, false)
    }

    pub(crate) fn apply_event_actions(
        &mut self,
        actions: &Rc<RefCell<EventActions>>,
        input: &InputEvent,
    ) -> (bool, bool) {
        let mut changed = false;
        let mut default_prevented = false;
        for _ in 0..16 {
            let taken = {
                let mut pending = actions.borrow_mut();
                if pending.focus.is_none()
                    && !pending.capture_pointer
                    && !pending.release_pointer
                    && !pending.frame_requested
                    && pending.timers.is_empty()
                    && pending.window_commands.is_empty()
                    && !pending.default_prevented
                {
                    None
                } else {
                    Some(std::mem::take(&mut *pending))
                }
            };
            let Some(taken) = taken else {
                break;
            };
            if taken.default_prevented {
                default_prevented = true;
            }
            if let Some(target) = taken.focus
                && self.node(target).is_some()
                && self.set_focus(Some(target), !self.pointer_modality, input)
            {
                changed = true;
            }
            if taken.capture_pointer
                && let Some(node) = taken.capture_node
                && self.node(node).is_some()
            {
                self.pointer_capture = Some(node);
                self.shared.borrow_mut().pointer_capture = Some(node);
                changed = true;
            }
            if taken.release_pointer && self.pointer_capture.take().is_some() {
                self.shared.borrow_mut().pointer_capture = None;
                changed = true;
            }
            if taken.frame_requested {
                self.request_frame_internal();
                changed = true;
            }
            if !taken.timers.is_empty() {
                for action in taken.timers {
                    match action {
                        TimerAction::Schedule {
                            id,
                            deadline,
                            callback,
                        } => {
                            self.shared.borrow_mut().timers.push(ScheduledTimer {
                                id,
                                deadline,
                                callback: Some(callback),
                            });
                            changed = true;
                        }
                        TimerAction::Cancel(id) => {
                            self.shared
                                .borrow_mut()
                                .timers
                                .retain(|timer| timer.id != id);
                            changed = true;
                        }
                    }
                }
            }
            if !taken.window_commands.is_empty() {
                self.window_commands.extend(taken.window_commands);
                changed = true;
            }
        }
        (changed, default_prevented)
    }

    fn dispatch_event(
        &mut self,
        semantic: Event,
        input: &InputEvent,
        target: NodeId,
        bubbles: bool,
    ) -> DispatchResult {
        if self.node(target).is_none() {
            return DispatchResult::default();
        }
        let path = self.chain_root_to_node(Some(target));
        let clipboard = Rc::clone(&self.clipboard);
        let actions = Rc::new(RefCell::new(EventActions::default()));
        let modifiers = self.modifiers;
        let pointer_position = self.last_pointer;
        let mut handled = false;
        let mut stopped = false;
        if bubbles {
            for node_id in &path {
                let (matched, stop) = self.run_handlers_at(
                    *node_id,
                    semantic,
                    input,
                    target,
                    EventPhase::Capture,
                    modifiers,
                    pointer_position,
                    &clipboard,
                    &actions,
                );
                handled |= matched;
                if stop {
                    stopped = true;
                    break;
                }
            }
        }
        if !stopped {
            let bubble_nodes: Vec<NodeId> = if bubbles {
                path.iter().rev().copied().collect()
            } else {
                vec![target]
            };
            for node_id in bubble_nodes {
                let (matched, stop) = self.run_handlers_at(
                    node_id,
                    semantic,
                    input,
                    target,
                    EventPhase::Bubble,
                    modifiers,
                    pointer_position,
                    &clipboard,
                    &actions,
                );
                handled |= matched;
                if stop {
                    break;
                }
            }
        }
        let (changed, default_prevented) = self.apply_event_actions(&actions, input);
        DispatchResult {
            handled: handled || changed,
            default_prevented,
        }
    }

    /// Dispatches a resize notification to the node's `Event::Resize` handlers.
    ///
    /// Called by the frame pipeline after layout on the first layout and
    /// whenever the content size, the border-box size, or the scale factor
    /// changed. The event carries the content size; handlers read the border
    /// box from the node's published bounds. Resize events do not bubble.
    pub(crate) fn dispatch_resize(&mut self, node: NodeId, size: Size, scale: f32) {
        let input = InputEvent::Resize(ResizeEvent { size, scale });
        self.dispatch_event(Event::Resize, &input, node, false);
    }

    /// Advances styles, layout, paint, and accessibility and returns the frame output.
    ///
    /// Works without a window or GPU: callers supply trait-object services. When
    /// nothing changed since the previous frame, no layout, text, or paint work is
    /// repeated and the cached scene with an empty accessibility update is returned.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::{FrameOutput, FrameServices, Size};
    /// use std::time::Instant;
    ///
    /// fn frame(tree: &mut UiTree, services: &mut FrameServices<'_>) -> FrameOutput {
    ///     tree.frame(services, Size::new(800.0, 600.0), 1.0, Instant::now())
    /// }
    /// ```
    pub fn frame(
        &mut self,
        services: &mut FrameServices<'_>,
        size: Size,
        scale: f32,
        now: Instant,
    ) -> FrameOutput {
        let mut output = crate::pipeline::run_frame(self, services, size, scale, now);
        if self.refresh_hover_after_frame() {
            let hovered = self.hovered_in_framed_root(None);
            output.cursor = crate::pipeline::hovered_cursor(self, hovered);
        }
        self.finish_selection_frame();
        crate::scene::prune_image_load_states();
        output
    }

    /// Advances one root node with its own size and services.
    ///
    /// Use this together with [`UiTree::mount_root`] for several document roots in
    /// one window. Keep one `UiTree` per window: input state such as hit testing,
    /// focus, hover, and forced frames is shared by all roots in a tree.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::{FrameOutput, FrameServices, Size};
    /// use std::time::Instant;
    ///
    /// fn frame_root(tree: &mut UiTree, root: rui_core::tree::NodeId, services: &mut FrameServices<'_>) -> FrameOutput {
    ///     tree.frame_root(root, services, Size::new(320.0, 200.0), 1.0, Instant::now())
    /// }
    /// ```
    pub fn frame_root(
        &mut self,
        root: NodeId,
        services: &mut FrameServices<'_>,
        size: Size,
        scale: f32,
        now: Instant,
    ) -> FrameOutput {
        let mut output =
            crate::pipeline::run_frame_root(self, Some(root), services, size, scale, now);
        if self.refresh_hover_after_frame() {
            let hovered = self.hovered_in_framed_root(Some(root));
            output.cursor = crate::pipeline::hovered_cursor(self, hovered);
        }
        self.finish_selection_frame();
        crate::scene::prune_image_load_states();
        output
    }

    pub(crate) fn create_node(&mut self, kind: NodeKind) -> NodeId {
        let index = if let Some(index) = self.free_node_slots.pop() {
            index
        } else {
            let index = self.nodes.len();
            self.nodes.push(None);
            self.node_generations.push(0);
            index
        };
        let generation = self.node_generations[index];
        let id = NodeId(((u64::from(generation)) << 32) | (index as u64 + 1));
        let is_canvas = matches!(kind, NodeKind::Canvas(_));
        let node = Node {
            id,
            parent: None,
            children: Vec::new(),
            exiting_children: Vec::new(),
            kind,
            classes: Vec::new(),
            inline_style: InlineStyle::new(),
            attributes: Vec::new(),
            handlers: Vec::new(),
            capture_handlers: Vec::new(),
            role: None,
            role_fallback: None,
            label: None,
            test_id: None,
            layout_id: None,
            source_location: None,
            component_name: None,
            node_ref: None,
            computed_style: Rc::default(),
            owner: None,
            dirty: DirtyFlags::STYLE
                | DirtyFlags::LAYOUT
                | DirtyFlags::PAINT
                | DirtyFlags::ACCESS
                | DirtyFlags::CHILDREN,
            effects: Vec::new(),
            reactive_effect: None,
            bounds: Rect::ZERO,
            inline_fragments: Vec::new(),
            layout_content_size: Size::ZERO,
            layout_padding: Insets::ZERO,
            layout_border: Insets::ZERO,
            editor: None,
            paint_subtree_dirty: true,
            repainted_last_frame: false,
            layout_style_dirty: false,
            scroll_offset: Point::ZERO,
            sticky_offset: Point::ZERO,
            scroll_content_size: Size::ZERO,
            presence_exiting: false,
            keep_alive_hidden: false,
            logical_parent: None,
            overlay: None,
        };
        self.nodes[index] = Some(node);
        // A fresh node starts fully dirty.
        self.dirty_nodes.insert(id);
        if is_canvas {
            self.canvas_nodes.insert(id);
        }
        id
    }

    fn release_node_slot(&mut self, id: NodeId) {
        let Some((index, generation)) = decode_node_id(id) else {
            return;
        };
        if self.node_generations.get(index).copied() != Some(generation) {
            return;
        }
        self.dirty_nodes.remove(&id);
        self.canvas_nodes.remove(&id);
        self.scrolled_nodes.remove(&id);
        self.motion_nodes.remove(&id);
        if let Some(slot) = self.nodes.get_mut(index)
            && let Some(mut taken) = slot.take()
        {
            if !self.hot_class_text_wraps.is_empty() {
                self.hot_class_text_wraps.retain(|(node, _), _| *node != id);
            }
            if taken.computed_style.position == Position::Sticky {
                self.sticky_node_count = self.sticky_node_count.saturating_sub(1);
            }
            dispose_node(&mut taken);
            // Remove reactive signals associated with this node (C17).
            {
                let mut shared = self.shared.borrow_mut();
                self.retired_signals.extend(
                    shared
                        .scroll_metrics_signals
                        .remove(&id)
                        .map(|signal| signal.entity_id()),
                );
                self.retired_signals.extend(
                    shared
                        .size_signals
                        .remove(&id)
                        .map(|signal| signal.entity_id()),
                );
                self.text_selection.remove_rows(id);
            }
            if let Some(generation) = self.node_generations.get_mut(index) {
                *generation = generation.wrapping_add(1);
            }
            self.free_node_slots.push(index);
        }
    }

    /// Publishes the current scroll metrics for one node even when the values
    /// did not change. A processed scroll request uses this as an
    /// acknowledgement so consumers can clear optimistic offsets.
    fn publish_scroll_metrics_now(&self, id: NodeId) {
        let Some(node) = self.node(id) else {
            return;
        };
        let metrics = crate::scroll::ScrollMetrics {
            offset: node.scroll_offset,
            viewport: self.scroll_viewport_size(id),
            content: node.scroll_content_size,
        };
        let signal = {
            let shared = self.shared.borrow();
            shared.scroll_metrics_signals.get(&id).copied()
        };
        if let Some(signal) = signal {
            signal.set(metrics);
        }
    }

    pub(crate) fn apply_requests(&mut self) {
        for _ in 0..128 {
            let (
                frame_requested,
                change_requested,
                focus_requests,
                scroll_requests,
                scroll_to_requests,
                invalidations,
                child_updates,
                color_scheme_requests,
                window_command_requests,
            ) = {
                let mut shared = self.shared.borrow_mut();
                let frame_requested = shared.frame_requested;
                let change_requested = shared.change_requested;
                shared.frame_requested = false;
                shared.change_requested = false;
                (
                    frame_requested,
                    change_requested,
                    std::mem::take(&mut shared.focus_requests),
                    std::mem::take(&mut shared.scroll_requests),
                    std::mem::take(&mut shared.scroll_to_requests),
                    std::mem::take(&mut shared.invalidations),
                    std::mem::take(&mut shared.child_updates),
                    std::mem::take(&mut shared.color_scheme_requests),
                    std::mem::take(&mut shared.window_command_requests),
                )
            };
            if frame_requested {
                self.force_frame = true;
                self.force_frame_changed |= change_requested;
            }
            self.window_commands.extend(window_command_requests);
            if std::mem::take(&mut self.shared.borrow_mut().clear_text_selection) {
                self.clear_text_selection();
            }
            for node in scroll_requests {
                if self.node(node).is_some() {
                    self.scroll_into_view(node);
                }
            }
            for (node, offset) in scroll_to_requests {
                if self.node(node).is_some() {
                    self.set_scroll_offset(node, offset);
                    self.publish_scroll_metrics_now(node);
                }
            }
            for (node, flags) in invalidations {
                if self.node(node).is_some() {
                    self.mark_node_dirty(node, flags);
                }
            }
            for request in focus_requests {
                let input = synthetic_input();
                match request {
                    FocusRequest::Focus(node, visible) => {
                        if self.node(node).is_some() {
                            let visible = visible.unwrap_or(!self.pointer_modality);
                            self.set_focus(Some(node), visible, &input);
                        }
                    }
                    FocusRequest::Blur => {
                        self.set_focus(None, false, &input);
                    }
                }
            }
            for (node, update) in child_updates {
                if self.node(node).is_none() {
                    continue;
                }
                let mut cx = BuildCx::new(self);
                update(&mut cx);
            }
            for scheme in color_scheme_requests {
                self.set_color_scheme(scheme);
            }
            flush_effects();
            let more = {
                let shared = self.shared.borrow();
                !shared.invalidations.is_empty()
                    || !shared.focus_requests.is_empty()
                    || !shared.scroll_requests.is_empty()
                    || !shared.scroll_to_requests.is_empty()
                    || !shared.child_updates.is_empty()
                    || !shared.color_scheme_requests.is_empty()
                    || !shared.window_command_requests.is_empty()
                    || shared.clear_text_selection
            };
            if !more {
                break;
            }
        }
    }

    /// Replaces all children of `parent`, re-parenting the given nodes and
    /// marking the affected nodes dirty. Shared by [`BuildCx::set_children`]
    /// and the frame pipeline (for `Presence` removal).
    pub(crate) fn replace_children(&mut self, parent: NodeId, children: &[NodeId]) {
        if self.node(parent).is_none() {
            return;
        }
        let existing = self
            .node(parent)
            .map(|node| node.children.clone())
            .unwrap_or_default();
        if existing.as_slice() == children {
            return;
        }
        for child in children.iter().copied() {
            let old_parent = self.node(child).and_then(|node| node.parent);
            if let Some(old_parent) = old_parent
                && old_parent != parent
            {
                if let Some(old) = self.node_mut(old_parent) {
                    old.children.retain(|existing| *existing != child);
                }
                self.mark_node_dirty(
                    old_parent,
                    DirtyFlags::CHILDREN
                        | DirtyFlags::LAYOUT
                        | DirtyFlags::PAINT
                        | DirtyFlags::ACCESS,
                );
            }
        }
        let mut filtered = Vec::with_capacity(children.len());
        for child in children.iter().copied() {
            if self.node(child).is_some() {
                if let Some(node) = self.node_mut(child) {
                    node.parent = Some(parent);
                }
                filtered.push(child);
            }
        }
        if let Some(node) = self.node_mut(parent) {
            node.children = filtered;
        }
        self.bump_structure_revision();
        self.mark_node_dirty(
            parent,
            DirtyFlags::CHILDREN | DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::ACCESS,
        );
    }

    fn set_parent_and_append(&mut self, parent: NodeId, child: NodeId) {
        if self.node(parent).is_none() || self.node(child).is_none() {
            return;
        }
        if let Some(old_parent) = self.node(child).and_then(|node| node.parent)
            && old_parent != parent
            && let Some(old) = self.node_mut(old_parent)
        {
            old.children.retain(|existing| *existing != child);
            old.exiting_children.retain(|existing| *existing != child);
            self.mark_node_dirty(
                old_parent,
                DirtyFlags::CHILDREN | DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::ACCESS,
            );
        }
        if let Some(child_node) = self.node_mut(child) {
            child_node.parent = Some(parent);
        }
        if let Some(parent_node) = self.node_mut(parent)
            && !parent_node.children.contains(&child)
        {
            parent_node.children.push(child);
        }
        self.bump_structure_revision();
        self.mark_node_dirty(
            parent,
            DirtyFlags::CHILDREN | DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::ACCESS,
        );
    }

    /// Returns the non-fragment children reachable through fragments in document order.
    pub(crate) fn effective_children(&self, id: NodeId) -> Vec<NodeId> {
        let Some(node) = self.node(id) else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(node.children.len());
        self.push_effective_children(node, &mut out);
        out
    }

    fn push_effective_children(&self, node: &Node, out: &mut Vec<NodeId>) {
        for child in node.children.iter().copied() {
            match self.node(child) {
                Some(child_node) if child_node.is_fragment() => {
                    self.push_effective_children(child_node, out);
                }
                Some(_) => out.push(child),
                None => {}
            }
        }
    }

    /// Computes the visual bounds of a node in window coordinates: the box
    /// where the node actually appears on screen, including the scroll and
    /// sticky offsets and the transforms of the node and its ancestors, as
    /// opposed to its layout position. Rotation yields the axis-aligned
    /// bounding box of the painted box.
    pub fn visual_bounds(&self, id: NodeId) -> Option<Rect> {
        self.visual_bounds_with(id, None)
    }

    /// Variant of [`visual_bounds`](Self::visual_bounds) for use while a frame
    /// runs: the root being framed is taken out of `pipeline.roots`, so its
    /// animations are passed explicitly and the published box agrees with what
    /// the frame paints and hit-tests.
    pub(crate) fn visual_bounds_framing(
        &self,
        id: NodeId,
        animations: &FastMap<NodeId, NodeAnimations>,
    ) -> Option<Rect> {
        self.visual_bounds_with(id, Some(animations))
    }

    fn visual_bounds_with(
        &self,
        id: NodeId,
        framing: Option<&FastMap<NodeId, NodeAnimations>>,
    ) -> Option<Rect> {
        let node = self.node(id)?;
        // One upward walk collects the ancestor chain, accumulates the scroll
        // and sticky offsets exactly like `scrolled_bounds`, and detects
        // transforms.
        let mut chain = Vec::new();
        let mut offsets = VisualAccum::default();
        let mut transformed = false;
        let mut current = Some(id);
        let mut guard = 0_usize;
        while let Some(node_id) = current {
            guard += 1;
            if guard > self.nodes.len() + 1 {
                break;
            }
            let Some(current_node) = self.node(node_id) else {
                break;
            };
            chain.push(node_id);
            if node_id != id {
                offsets = offsets.descend(current_node);
                if let Some((delta, _)) = self.layout_motion_offset(node_id, framing) {
                    offsets.motion =
                        Point::new(offsets.motion.x + delta.x, offsets.motion.y + delta.y);
                }
            }
            if !current_node.is_fragment() {
                let transform = self.effective_transform(
                    node_id,
                    &current_node.computed_style.transform,
                    current_node.bounds.size,
                    framing,
                );
                transformed |= !transform_is_identity(&transform);
            }
            current = current_node.parent;
        }
        if !transformed {
            // No transform anywhere in the chain: the scrolled rect,
            // bit-identical to the layout-space walk, plus any layout motion.
            let (own_delta, own_size) = self.layout_motion_offset(id, framing).unzip();
            let mut rect = offsets.rect(node);
            if let Some(painted) = own_size {
                rect = Rect::from_origin_size(rect.origin, painted);
            }
            if let Some(own) = own_delta {
                rect = Rect::from_origin_size(
                    Point::new(rect.origin.x + own.x, rect.origin.y + own.y),
                    rect.size,
                );
            }
            return Some(rect);
        }
        // Compose the forward map from the node's border-box local space to
        // window space down from the root, the same walk hit testing uses.
        let mut forward = Affine::IDENTITY;
        let mut parent_origin = Point::ZERO;
        for node_id in chain.iter().rev() {
            let node = self.node(*node_id)?;
            if node.is_fragment() {
                continue;
            }
            let (motion_delta, motion_size) = self.layout_motion_offset(*node_id, framing).unzip();
            let size = motion_size.unwrap_or(node.bounds.size);
            let mut offset = visual_offset_from_parent_origin(node, parent_origin);
            if let Some(delta) = motion_delta {
                offset = Point::new(offset.x + delta.x, offset.y + delta.y);
            }
            let transform =
                self.effective_transform(*node_id, &node.computed_style.transform, size, framing);
            let map = if transform_is_identity(&transform) {
                Affine::translate(offset.x, offset.y)
            } else {
                transform_to_affine(&transform, size).then(Affine::translate(offset.x, offset.y))
            };
            forward = map.then(forward);
            parent_origin = Point::new(
                node.bounds.origin.x + node.scroll_offset.x,
                node.bounds.origin.y + node.scroll_offset.y,
            );
        }
        let (_, target_size) = self.layout_motion_offset(id, framing).unzip();
        Some(crate::pipeline::transform_rect_affine(
            Rect::from_origin_size(Point::ZERO, target_size.unwrap_or(node.bounds.size)),
            forward,
        ))
    }

    /// The scrolled bounds of a node: layout bounds plus the scroll and sticky
    /// offsets of all ancestors, without transforms. Scroll requests work in
    /// this layout space, so [`scroll_into_view`](Self::scroll_into_view) and
    /// [`scroll_rect_into_view`](Self::scroll_rect_into_view) use this instead
    /// of the painted [`visual_bounds`](Self::visual_bounds).
    fn scrolled_bounds(&self, id: NodeId) -> Option<Rect> {
        let node = self.node(id)?;
        let mut offsets = VisualAccum::default();
        let mut current = node.parent;
        let mut guard = 0_usize;
        while let Some(ancestor_id) = current {
            guard += 1;
            if guard > self.nodes.len() + 1 {
                break;
            }
            let Some(ancestor) = self.node(ancestor_id) else {
                break;
            };
            offsets = offsets.descend(ancestor);
            current = ancestor.parent;
        }
        Some(offsets.rect(node))
    }

    pub(crate) fn publish_bounds(&mut self, root: NodeId) {
        // Walk the tree top-down, carrying the accumulated scroll offset.
        // At each node: visual_origin = layout_origin - accumulated_offset,
        // where accumulated_offset includes all ancestor scroll offsets.
        // This is O(n) instead of O(n*depth) from per-node ancestor walks.
        // Subtrees of overlays that are still measured naturally keep their
        // last published boxes until the constrained layout ran.
        let skip = self.content_subtree_set(&self.measuring_content());
        let (version_signal, version) = {
            let mut shared = self.shared.borrow_mut();
            shared.bounds_publish_count = shared.bounds_publish_count.wrapping_add(1);
            let mut order = 0;
            self.publish_node_boxes(
                root,
                VisualAccum::default(),
                &mut order,
                &mut shared.boxes,
                &skip,
            );
            (shared.bounds_version_signal, shared.bounds_publish_count)
        };
        // Set the version outside the shared borrow: the write notifies
        // dependents, which may read the tree (same pattern as
        // `publish_metrics`).
        if let Some(signal) = version_signal {
            signal.set(version);
        }
    }

    /// Publishes a subtree in document order. `offsets` holds the accumulated
    /// scroll and sticky offsets of the ancestors of the current node.
    fn publish_node_boxes(
        &self,
        id: NodeId,
        offsets: VisualAccum,
        order: &mut u32,
        out: &mut FastMap<NodeId, PublishedBoxes>,
        skip: &FastSet<NodeId>,
    ) {
        let Some(node) = self.node(id) else {
            return;
        };
        let inset = |rect: Rect, by: Insets| {
            Rect::from_origin_size(
                Point::new(rect.origin.x + by.left, rect.origin.y + by.top),
                Size::new(
                    (rect.size.width - by.horizontal()).max(0.0),
                    (rect.size.height - by.vertical()).max(0.0),
                ),
            )
        };
        if !skip.contains(&id) {
            let bounds = offsets.rect(node);
            let padding = inset(bounds, node.layout_border);
            out.insert(
                id,
                PublishedBoxes {
                    bounds,
                    padding,
                    content: inset(padding, node.layout_padding),
                    order: *order,
                },
            );
        }
        *order += 1;
        // Children inherit this node's offsets plus its own scroll and sticky shift.
        let child_offsets = offsets.descend(node);
        for child in node.children.iter().copied() {
            self.publish_node_boxes(child, child_offsets, order, out, skip);
        }
    }

    /// Hit-tests a point in window logical pixels and returns the topmost target.
    ///
    /// The traversal respects z-index paint order, transformed boxes, overflow
    /// clips, display-none, and `pointer-events-none`.
    ///
    /// ```rust
    /// use rui_core::geom::Point;
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// assert_eq!(tree.hit_test(Point::ZERO), None);
    /// ```
    pub fn hit_test(&self, point: Point) -> Option<NodeId> {
        // Without a running animation no node needs its animated transform
        // or layout motion looked up. The states in `pipeline.roots` hold
        // every animation of the tree, overlay layers included, and are the
        // only place the per-node lookups (`effective_transform` and
        // `layout_motion_offset`) search as well, so the gate skips nothing
        // they would find.
        let animated = self
            .pipeline
            .roots
            .values()
            .any(|state| !state.animations.is_empty());
        if animated {
            // An animation moves nodes without changing the revisions.
            return self.hit_test_walk(point, true, None);
        }
        let state = (self.hit_revision, self.structure_revision);
        let mut cache = self.hit_cache.borrow_mut();
        if cache.state != state {
            *cache = HitCache {
                state,
                last: None,
                walks: 0,
                extents: None,
            };
        }
        let target = match cache.last {
            Some((last, target)) if last == point => target,
            _ => {
                if cache.walks >= 2 && cache.extents.is_none() {
                    cache.extents = Some(self.hit_extents());
                }
                cache.walks = cache.walks.saturating_add(1);
                let target = self.hit_test_walk(point, false, cache.extents.as_ref());
                cache.last = Some((point, target));
                target
            }
        };
        #[cfg(debug_assertions)]
        {
            let visits = self.hit_test_visits.get();
            let slow_paths = self.hit_test_slow_paths.get();
            debug_assert_eq!(
                target,
                self.hit_test_walk(point, false, None),
                "a hit test input changed without bump_hit_revision, or an extent is too small"
            );
            self.hit_test_visits.set(visits);
            self.hit_test_slow_paths.set(slow_paths);
        }
        target
    }

    /// Walks the overlay layers and roots from the topmost down. With
    /// `extents`, subtrees the point cannot reach are skipped.
    fn hit_test_walk(
        &self,
        point: Point,
        animated: bool,
        extents: Option<&FastMap<NodeId, HitExtent>>,
    ) -> Option<NodeId> {
        for priority in [OverlayPriority::Notification, OverlayPriority::Normal] {
            for (index, entry) in self.overlay_entries.iter().enumerate().rev() {
                if entry.priority != priority || self.entry_inactive(index) {
                    continue;
                }
                let layer = entry.layer;
                if self.node(layer).is_none() {
                    continue;
                }
                if let Some(hit) =
                    self.hit_test_node(layer, point, Point::ZERO, false, animated, extents)
                {
                    return Some(hit);
                }
                if entry.modal && priority == OverlayPriority::Normal {
                    return Some(layer);
                }
            }
        }
        for root in self.roots.iter().rev().copied() {
            let Some(node) = self.node(root) else {
                continue;
            };
            if node.is_fragment() {
                if let Some(hit) =
                    self.hit_test_children(node, point, Point::ZERO, false, animated, extents)
                {
                    return Some(hit);
                }
            } else if let Some(hit) =
                self.hit_test_node(root, point, Point::ZERO, false, animated, extents)
            {
                return Some(hit);
            }
        }
        None
    }

    /// Works out the extent of every node a hit test can reach.
    fn hit_extents(&self) -> FastMap<NodeId, HitExtent> {
        let mut extents = FastMap::default();
        extents.reserve(self.nodes.len());
        for entry in &self.overlay_entries {
            self.hit_extent(entry.layer, Point::ZERO, &mut extents);
        }
        for root in &self.roots {
            self.hit_extent(*root, Point::ZERO, &mut extents);
        }
        extents
    }

    /// Returns the extent of `id` in the space of its parent, whose children
    /// are placed relative to `parent_origin`, and records it together with
    /// the extents below it. The steps mirror `hit_test_node`.
    fn hit_extent(
        &self,
        id: NodeId,
        parent_origin: Point,
        extents: &mut FastMap<NodeId, HitExtent>,
    ) -> HitExtent {
        let Some(node) = self.node(id) else {
            return EMPTY_HIT_EXTENT;
        };
        if node.is_fragment() {
            // Hit testing flattens fragments: their children are tested in
            // the space of the fragment's parent.
            return node
                .children
                .iter()
                .fold(EMPTY_HIT_EXTENT, |extent, child| {
                    union_hit_extent(extent, self.hit_extent(*child, parent_origin, extents))
                });
        }
        let style = &node.computed_style;
        let extent = if style.display == Display::None || node.presence_exiting {
            EMPTY_HIT_EXTENT
        } else {
            let size = node.bounds.size;
            let mut local = [0.0, 0.0, size.width, size.height];
            for fragment in &node.inline_fragments {
                local = union_hit_extent(
                    local,
                    [
                        fragment.origin.x,
                        fragment.origin.y,
                        fragment.origin.x + fragment.size.width,
                        fragment.origin.y + fragment.size.height,
                    ],
                );
            }
            let child_origin = node.bounds.origin + node.scroll_offset;
            let children = node
                .children
                .iter()
                .fold(EMPTY_HIT_EXTENT, |extent, child| {
                    union_hit_extent(extent, self.hit_extent(*child, child_origin, extents))
                });
            // A clip keeps the children inside the node's own box.
            if !style_has_clip(style) {
                local = union_hit_extent(local, children);
            }
            if transform_is_identity(&style.transform) {
                let offset = visual_offset_from_parent_origin(node, parent_origin);
                [
                    local[0] + offset.x - HIT_EXTENT_SLACK,
                    local[1] + offset.y - HIT_EXTENT_SLACK,
                    local[2] + offset.x + HIT_EXTENT_SLACK,
                    local[3] + offset.y + HIT_EXTENT_SLACK,
                ]
            } else {
                UNBOUNDED_HIT_EXTENT
            }
        };
        // A node reached on two ways keeps the union of both.
        extents
            .entry(id)
            .and_modify(|known| *known = union_hit_extent(*known, extent))
            .or_insert(extent);
        extent
    }

    /// Returns the transform used for hit testing: the animated value when a
    /// transform transition or keyframe animation is running on the node, or
    /// the resolved style transform otherwise. Animated translations are
    /// resolved against the element `size`, exactly like painting does.
    ///
    /// While a frame runs, the root being framed is taken out of
    /// `pipeline.roots`, so callers inside the frame pass its animations as
    /// `framing`; everyone else passes `None`.
    /// Returns the layout motion offset and painted size of `id`, consulting
    /// the framing root's animations first and then every root's, like
    /// [`UiTree::effective_transform`] does for transforms. `None` when no
    /// layout motion is running for the node.
    pub(crate) fn layout_motion_offset(
        &self,
        id: NodeId,
        framing: Option<&FastMap<NodeId, NodeAnimations>>,
    ) -> Option<(Point, Size)> {
        if let Some(anims) = framing.and_then(|animations| animations.get(&id))
            && let Some(motion) = anims.layout_offset()
        {
            return Some(motion);
        }
        for state in self.pipeline.roots.values() {
            if let Some(anims) = state.animations.get(&id)
                && let Some(motion) = anims.layout_offset()
            {
                return Some(motion);
            }
        }
        None
    }

    /// Velocity of the node's running layout motion at the last frame, in
    /// window-space components, or zero when no motion runs or the framed
    /// root's state is checked out. Used to carry a removed shared element's
    /// motion into the arriving node's flight.
    pub(crate) fn layout_motion_velocity(&self, id: NodeId) -> [f32; 4] {
        for state in self.pipeline.roots.values() {
            if let Some(anims) = state.animations.get(&id) {
                let Some(now) = state.last_now else {
                    return [0.0; 4];
                };
                if let Some(flight) = anims.flight.as_ref() {
                    return flight.transition.velocity_at(now);
                }
                if let Some(layout) = anims.layout.as_ref()
                    && let Some(transition) = layout.transition.as_ref()
                {
                    return transition.velocity_at(now);
                }
            }
        }
        [0.0; 4]
    }

    /// Records the window rect and velocity of every removed node carrying a
    /// `layout_id`, so an arriving node with the same identifier can fly from
    /// these bounds. Runs while the nodes are still in the tree; a later
    /// record for the same identifier replaces an earlier one.
    fn record_shared_elements(&mut self, subtree: &[NodeId]) {
        let mut records: Vec<(String, SharedElementRecord)> = Vec::new();
        for id in subtree {
            let Some(node) = self.node(*id) else {
                continue;
            };
            let Some(layout_id) = node.layout_id.clone() else {
                continue;
            };
            let Some(window_rect) = self.visual_bounds_with(*id, None) else {
                continue;
            };
            let velocity = self.layout_motion_velocity(*id);
            records.push((
                layout_id,
                SharedElementRecord {
                    window_rect,
                    velocity,
                },
            ));
        }
        for (layout_id, record) in records {
            self.shared_elements.insert(layout_id, record);
        }
    }

    /// Forward affine mapping the local space of `id`'s parent to window
    /// space, composed like the transformed path of
    /// [`UiTree::visual_bounds`] but excluding the node's own offset and
    /// transform. Shared-element flights use it to convert a removed node's
    /// window rect into the arriving node's parent space and to paint the
    /// flight with the ancestors' transforms but without their clips or
    /// opacity.
    pub(crate) fn parent_chain_affine(
        &self,
        id: NodeId,
        framing: Option<&FastMap<NodeId, NodeAnimations>>,
    ) -> Option<Affine> {
        let node = self.node(id)?;
        let mut chain = Vec::new();
        let mut current = node.parent;
        let mut guard = 0_usize;
        while let Some(node_id) = current {
            guard += 1;
            if guard > self.nodes.len() + 1 {
                break;
            }
            let current_node = self.node(node_id)?;
            chain.push(node_id);
            current = current_node.parent;
        }
        let mut forward = Affine::IDENTITY;
        let mut parent_origin = Point::ZERO;
        for node_id in chain.iter().rev() {
            let node = self.node(*node_id)?;
            if node.is_fragment() {
                continue;
            }
            let (motion_delta, motion_size) = self.layout_motion_offset(*node_id, framing).unzip();
            let size = motion_size.unwrap_or(node.bounds.size);
            let mut offset = visual_offset_from_parent_origin(node, parent_origin);
            if let Some(delta) = motion_delta {
                offset = Point::new(offset.x + delta.x, offset.y + delta.y);
            }
            let transform =
                self.effective_transform(*node_id, &node.computed_style.transform, size, framing);
            let map = if transform_is_identity(&transform) {
                Affine::translate(offset.x, offset.y)
            } else {
                transform_to_affine(&transform, size).then(Affine::translate(offset.x, offset.y))
            };
            forward = map.then(forward);
            parent_origin = Point::new(
                node.bounds.origin.x + node.scroll_offset.x,
                node.bounds.origin.y + node.scroll_offset.y,
            );
        }
        Some(forward)
    }

    fn effective_transform(
        &self,
        id: NodeId,
        fallback: &Transform,
        size: Size,
        framing: Option<&FastMap<NodeId, NodeAnimations>>,
    ) -> Transform {
        if let Some(anims) = framing.and_then(|animations| animations.get(&id))
            && let Some(AnimValue::Transform(transform)) = anims.sampled(AnimProperty::Transform)
        {
            return transform.resolve(size);
        }
        for state in self.pipeline.roots.values() {
            if let Some(anims) = state.animations.get(&id)
                && let Some(AnimValue::Transform(transform)) =
                    anims.sampled(AnimProperty::Transform)
            {
                return transform.resolve(size);
            }
        }
        *fallback
    }

    /// Hit-tests the children of `node` in reverse paint order and returns
    /// the first hit. Without fragment children or a z-order effect among
    /// the siblings, the stored child order already is the paint order and
    /// is iterated directly; otherwise a flattened copy is allocated and
    /// sorted when the order actually changes.
    fn hit_test_children(
        &self,
        node: &Node,
        point_parent: Point,
        child_parent_origin: Point,
        exiting: bool,
        animated: bool,
        extents: Option<&FastMap<NodeId, HitExtent>>,
    ) -> Option<NodeId> {
        if self.children_in_paint_order(&node.children) {
            for child in node.children.iter().rev() {
                if let Some(hit) = self.hit_test_node(
                    *child,
                    point_parent,
                    child_parent_origin,
                    exiting,
                    animated,
                    extents,
                ) {
                    return Some(hit);
                }
            }
            return None;
        }
        self.hit_test_slow_paths
            .set(self.hit_test_slow_paths.get().wrapping_add(1));
        let mut children = self.effective_children(node.id);
        if paint_order_changes(self, &children) {
            sort_paint_order(self, &mut children);
        }
        for child in children.into_iter().rev() {
            if let Some(hit) = self.hit_test_node(
                child,
                point_parent,
                child_parent_origin,
                exiting,
                animated,
                extents,
            ) {
                return Some(hit);
            }
        }
        None
    }

    /// Returns whether the stored order of `children` already is their paint
    /// order: no fragment among them and no z-order effect between them. One
    /// pass over the children answers what [`paint_order_changes`] and the
    /// fragment check answer in three.
    fn children_in_paint_order(&self, children: &[NodeId]) -> bool {
        let mut first_z = None;
        let mut sticky = false;
        let mut positioned = false;
        let mut unpositioned = false;
        for child in children {
            // A missing child sorts like a static one at z-index 0.
            let (z_index, position) = match self.node(*child) {
                Some(node) if node.is_fragment() => return false,
                Some(node) => (node.computed_style.z_index, node.computed_style.position),
                None => (0, Position::Static),
            };
            if *first_z.get_or_insert(z_index) != z_index {
                return false;
            }
            sticky |= position == Position::Sticky;
            if position == Position::Static {
                unpositioned = true;
            } else {
                positioned = true;
            }
        }
        !(sticky && positioned && unpositioned)
    }

    fn hit_test_node(
        &self,
        id: NodeId,
        point_parent: Point,
        parent_origin: Point,
        exiting: bool,
        animated: bool,
        extents: Option<&FastMap<NodeId, HitExtent>>,
    ) -> Option<NodeId> {
        let node = self.node(id)?;
        // Written so that an extent with a NaN prunes nothing.
        if let Some(&[left, top, right, bottom]) = extents.and_then(|extents| extents.get(&id))
            && (point_parent.x < left
                || point_parent.y < top
                || point_parent.x > right
                || point_parent.y > bottom)
        {
            return None;
        }
        self.hit_test_visits
            .set(self.hit_test_visits.get().wrapping_add(1));
        let style = &node.computed_style;
        // Nodes mounted into an exiting subtree after the exit began inherit
        // the flag from their ancestors.
        let exiting = exiting || node.presence_exiting;
        if style.display == Display::None || exiting {
            return None;
        }
        let (motion_delta, motion_size) = if animated {
            self.layout_motion_offset(id, None).unzip()
        } else {
            (None, None)
        };
        let size = motion_size.unwrap_or(node.bounds.size);
        let mut offset = visual_offset_from_parent_origin(node, parent_origin);
        if let Some(delta) = motion_delta {
            offset = Point::new(offset.x + delta.x, offset.y + delta.y);
        }
        let transform = if animated {
            self.effective_transform(id, &style.transform, size, None)
        } else {
            style.transform
        };
        let needs_clip = style_has_clip(style);
        let local = if transform_is_identity(&transform) {
            // The inverse of a plain move, without building the matrices.
            Point::new(point_parent.x - offset.x, point_parent.y - offset.y)
        } else {
            transform_to_affine(&transform, size)
                .then(Affine::translate(offset.x, offset.y))
                .inverse()?
                .transform_point(point_parent)
        };
        let border = node.layout_border;
        let children_visible = if needs_clip {
            let radii = style_clip_corners(style, size);
            let clip_size = Size::new(
                (size.width - border.horizontal()).max(0.0),
                (size.height - border.vertical()).max(0.0),
            );
            let clip_radii = shrink_corners(radii, border);
            rounded_rect_contains(
                clip_size,
                clip_radii,
                Point::new(local.x - border.left, local.y - border.top),
            )
        } else {
            true
        };
        if children_visible {
            // Children are visually shifted by the scroll offset; adjust the
            // parent origin so child hit-testing uses scrolled positions.
            let child_parent_origin = node.bounds.origin + node.scroll_offset;
            if let Some(hit) =
                self.hit_test_children(node, local, child_parent_origin, exiting, animated, extents)
            {
                return Some(hit);
            }
        }
        if style.pointer_events == PointerEvents::None {
            return None;
        }
        if !node.inline_fragments.is_empty() {
            return node
                .inline_fragments
                .iter()
                .any(|fragment| fragment.contains(local))
                .then_some(id);
        }
        if size.width > 0.0
            && size.height > 0.0
            && rounded_rect_contains(size, style_clip_corners(style, size), local)
        {
            Some(id)
        } else {
            None
        }
    }

    /// Returns the affine map from window points into the border-box local
    /// space of `node`, composing the inverse of each ancestor's transform map
    /// down from the root — the same walk `hit_test_node` uses, so pointer
    /// mapping and hit-testing always agree. Fragments contribute no map at
    /// any depth, like in hit-testing, which flattens them away when walking
    /// children; a fragment target has no local space of its own and returns
    /// `None`.
    ///
    /// ```rust
    /// use rui_core::geom::Point;
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// let map = tree.window_to_local_affine(root).expect("map");
    /// assert_eq!(map.transform_point(Point::ZERO), Point::ZERO);
    /// ```
    pub fn window_to_local_affine(&self, id: NodeId) -> Option<Affine> {
        self.window_to_local_affine_with(id, None)
    }

    /// Variant for use while a frame runs: the root being framed is taken out
    /// of `pipeline.roots`, so its animations are passed explicitly and the
    /// published map agrees with what the frame paints and hit-tests.
    pub(crate) fn window_to_local_affine_framing(
        &self,
        id: NodeId,
        animations: &FastMap<NodeId, NodeAnimations>,
    ) -> Option<Affine> {
        self.window_to_local_affine_with(id, Some(animations))
    }

    fn window_to_local_affine_with(
        &self,
        id: NodeId,
        framing: Option<&FastMap<NodeId, NodeAnimations>>,
    ) -> Option<Affine> {
        if self.node(id).is_some_and(|node| node.is_fragment()) {
            return None;
        }
        let mut chain = Vec::new();
        let mut current = Some(id);
        while let Some(node_id) = current {
            chain.push(node_id);
            current = self.node(node_id).and_then(|node| node.parent);
        }
        let mut acc = Affine::default();
        let mut parent_origin = Point::ZERO;
        for node_id in chain.iter().rev() {
            let node = self.node(*node_id)?;
            if node.is_fragment() {
                continue;
            }
            let (motion_delta, motion_size) = self.layout_motion_offset(*node_id, framing).unzip();
            let size = motion_size.unwrap_or(node.bounds.size);
            let mut offset = visual_offset_from_parent_origin(node, parent_origin);
            if let Some(delta) = motion_delta {
                offset = Point::new(offset.x + delta.x, offset.y + delta.y);
            }
            let translate = Affine::translate(offset.x, offset.y);
            // The same effective transform hit_test_node uses, so pointer
            // mapping follows running transform animations like painting does.
            let transform =
                self.effective_transform(*node_id, &node.computed_style.transform, size, framing);
            let map = if transform_is_identity(&transform) {
                translate
            } else {
                transform_to_affine(&transform, size).then(translate)
            };
            acc = acc.then(map.inverse()?);
            // Children are visually shifted by this node's scroll offset;
            // adjust the parent origin so descendant offset computations
            // use scrolled positions, exactly as hit_test_node does. A sticky
            // node's own shift is part of its map and cancels for its children.
            parent_origin = Point::new(
                node.bounds.origin.x + node.scroll_offset.x,
                node.bounds.origin.y + node.scroll_offset.y,
            );
        }
        Some(acc)
    }

    /// Maps a window point into the border-box local space of `node` via
    /// [`window_to_local_affine`](Self::window_to_local_affine).
    pub fn window_to_local(&self, id: NodeId, point: Point) -> Option<Point> {
        Some(self.window_to_local_affine(id)?.transform_point(point))
    }

    /// Returns the accessibility actions supported by a node.
    ///
    /// ```rust
    /// use rui_core::access::{AccessAction, AccessRole};
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div().role(AccessRole::Button));
    /// assert!(tree.access_actions(root).contains(&AccessAction::Click));
    /// ```
    pub fn access_actions(&self, node: NodeId) -> Vec<AccessAction> {
        let Some(node_ref) = self.node(node) else {
            return Vec::new();
        };
        let role = node_ref.resolved_role();
        let mut actions = Vec::new();
        let interactive = matches!(
            role,
            AccessRole::Button
                | AccessRole::Link
                | AccessRole::Checkbox
                | AccessRole::Radio
                | AccessRole::Switch
                | AccessRole::MenuItem
                | AccessRole::MenuItemCheckbox
                | AccessRole::MenuItemRadio
                | AccessRole::Tab
                | AccessRole::Option
                | AccessRole::Slider
                | AccessRole::TextInput
                | AccessRole::MultilineTextInput
                | AccessRole::ComboBox
        ) || node_ref
            .handlers
            .iter()
            .any(|(event, _)| matches!(event, Event::Press | Event::Click));
        if interactive {
            actions.push(AccessAction::Click);
        }
        if matches!(
            role,
            AccessRole::Checkbox
                | AccessRole::Switch
                | AccessRole::MenuItemCheckbox
                | AccessRole::MenuItemRadio
        ) || node_ref.attribute("aria-checked").is_some()
            || node_ref.attribute("aria-pressed").is_some()
        {
            actions.push(AccessAction::Toggle);
        }
        if let Some(expanded) = node_ref
            .attribute("aria-expanded")
            .and_then(|value| parse_bool(&value))
        {
            if expanded {
                actions.push(AccessAction::Collapse);
            } else {
                actions.push(AccessAction::Expand);
            }
        }
        if matches!(role, AccessRole::Slider) || node_ref.attribute("aria-valuenow").is_some() {
            actions.push(AccessAction::Increment);
            actions.push(AccessAction::Decrement);
            let value = node_ref
                .attribute("aria-valuenow")
                .and_then(|value| value.trim().parse::<f64>().ok())
                .unwrap_or_default();
            actions.push(AccessAction::SetNumericValue(value));
        }
        if matches!(
            role,
            AccessRole::TextInput | AccessRole::MultilineTextInput | AccessRole::ComboBox
        ) || node_ref.attribute("contenteditable").is_some()
        {
            let value = node_ref
                .attribute("value")
                .or_else(|| node_ref.attribute("aria-valuenow"))
                .map(|value| value.into_owned())
                .unwrap_or_default();
            actions.push(AccessAction::SetValue(value));
            actions.push(AccessAction::ReplaceSelectedText(String::new()));
            let caret = AccessTextPosition::new(node, 0);
            actions.push(AccessAction::SetTextSelection(AccessTextSelection::new(
                caret, caret,
            )));
        }
        if node_ref.computed_style.overflow_y != Overflow::Visible {
            actions.push(AccessAction::ScrollUp);
            actions.push(AccessAction::ScrollDown);
        }
        if node_ref.is_focusable() {
            if self.focus.is_focused(node) {
                actions.push(AccessAction::Blur);
            } else {
                actions.push(AccessAction::Focus);
            }
        }
        actions
    }

    /// Performs an accessibility action by translating it into synthetic events.
    ///
    /// Returns `true` when a handler ran or focus state changed.
    ///
    /// ```rust
    /// use rui_core::access::AccessAction;
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div().attr("tabindex", "0"));
    /// assert!(tree.access_action(root, AccessAction::Focus));
    /// assert_eq!(tree.focus().focused(), Some(root));
    /// ```
    pub fn access_action(&mut self, node: NodeId, action: AccessAction) -> bool {
        if self.node(node).is_none() {
            return false;
        }
        let handled = batch(|| {
            let center = self
                .node(node)
                .map(|node| node.bounds.center())
                .unwrap_or(Point::ZERO);
            match action {
                AccessAction::Focus => {
                    let input = InputEvent::Access(crate::events::AccessEvent { node, action });
                    self.set_focus(Some(node), false, &input)
                }
                AccessAction::Blur => {
                    let contains = self
                        .focus
                        .focused()
                        .is_some_and(|focused| self.is_within(focused, node));
                    if contains {
                        let input = synthetic_input();
                        self.set_focus(None, false, &input)
                    } else {
                        false
                    }
                }
                AccessAction::Click
                | AccessAction::Toggle
                | AccessAction::Expand
                | AccessAction::Collapse => {
                    let input = synthetic_pointer_input(PointerPhase::Up, center);
                    self.last_pointer = Some(center);
                    self.dispatch_event(Event::Click, &input, node, true)
                        .handled
                }
                AccessAction::Increment | AccessAction::Decrement => {
                    let named = match action {
                        AccessAction::Increment => NamedKey::ArrowUp,
                        _ => NamedKey::ArrowDown,
                    };
                    let input = InputEvent::Key(KeyEvent {
                        key: Key::Named(named),
                        physical_key: Key::Unidentified,
                        key_without_modifiers: Key::Unidentified,
                        state: KeyState::Pressed,
                        modifiers: Modifiers::NONE,
                        text: None,
                        repeat: false,
                        is_composing: false,
                    });
                    self.dispatch_event(Event::KeyDown, &input, node, true)
                        .handled
                }
                action @ AccessAction::SetValue(_) => {
                    // Passed as an access event like ReplaceSelectedText, so
                    // editable consumers can replace the whole value instead
                    // of inserting at the caret.
                    let input = InputEvent::Access(AccessEvent::new(node, action));
                    self.dispatch_event(Event::TextInput, &input, node, true)
                        .handled
                }
                action @ AccessAction::SetNumericValue(_) => {
                    let input = InputEvent::Access(AccessEvent::new(node, action));
                    self.dispatch_event(Event::Change, &input, node, true)
                        .handled
                }
                action @ (AccessAction::ReplaceSelectedText(_)
                | AccessAction::SetTextSelection(_)) => {
                    let input = InputEvent::Access(AccessEvent::new(node, action));
                    self.dispatch_event(Event::TextInput, &input, node, true)
                        .handled
                }
                AccessAction::ScrollUp | AccessAction::ScrollDown => {
                    let delta = if matches!(action, AccessAction::ScrollUp) {
                        Point::new(0.0, -40.0)
                    } else {
                        Point::new(0.0, 40.0)
                    };
                    let input = InputEvent::Scroll(ScrollEvent::new(center, delta));
                    self.last_pointer = Some(center);
                    // Like wheel input: dispatch the semantic event first,
                    // then run the scroll chain unless it was prevented.
                    let result = self.dispatch_event(Event::Scroll, &input, node, true);
                    if result.default_prevented || !self.scroll_allowed_for(Some(node)) {
                        result.handled
                    } else {
                        let consumed = self.apply_scroll_chain(node, delta);
                        result.handled || consumed != Point::ZERO
                    }
                }
            }
        });
        self.apply_requests();
        handled
    }

    pub(crate) fn is_within(&self, node: NodeId, ancestor: NodeId) -> bool {
        let mut current = Some(node);
        let mut guard = 0_usize;
        while let Some(id) = current {
            if id == ancestor {
                return true;
            }
            guard += 1;
            if guard > self.nodes.len() + 1 {
                return false;
            }
            current = self
                .node(id)
                .and_then(|node| node.logical_parent.or(node.parent));
        }
        false
    }
}

/// Mount context handed to [`View::mount`].
///
/// ```rust
/// use rui_core::tree::{BuildCx, NodeId, NodeKind, UiTree};
/// use rui_core::view::View;
///
/// fn mount_fragment(cx: &mut BuildCx<'_>) -> NodeId {
///     cx.create_node(NodeKind::Fragment)
/// }
///
/// let mut tree = UiTree::new();
/// struct Custom;
/// impl View for Custom {
///     fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
///         mount_fragment(cx)
///     }
/// }
/// let id = tree.mount_view(Custom);
/// assert_eq!(tree.root(), Some(id));
/// ```
pub struct BuildCx<'a> {
    tree: &'a mut UiTree,
}

impl<'a> BuildCx<'a> {
    /// Creates a mount context borrowing a tree.
    ///
    /// ```rust
    /// use rui_core::tree::{BuildCx, UiTree};
    ///
    /// let mut tree = UiTree::new();
    /// let _cx = BuildCx::new(&mut tree);
    /// ```
    pub fn new(tree: &'a mut UiTree) -> Self {
        Self { tree }
    }

    /// Returns shared access to the tree while mounting.
    ///
    /// ```rust
    /// use rui_core::tree::{BuildCx, NodeKind};
    ///
    /// fn inspect(cx: &mut BuildCx<'_>) {
    ///     assert!(cx.tree().root().is_none());
    ///     let _ = cx.create_node(NodeKind::Fragment);
    /// }
    /// ```
    pub fn tree(&self) -> &UiTree {
        self.tree
    }

    /// Returns mutable access to the tree while mounting.
    ///
    /// ```rust
    /// use rui_core::tree::BuildCx;
    ///
    /// fn touch(cx: &mut BuildCx<'_>) {
    ///     let _root = cx.tree_mut().root();
    /// }
    /// ```
    pub fn tree_mut(&mut self) -> &mut UiTree {
        self.tree
    }

    /// Creates a detached node in the tree.
    ///
    /// ```rust
    /// use rui_core::tree::{BuildCx, NodeKind};
    ///
    /// fn make(cx: &mut BuildCx<'_>) -> rui_core::tree::NodeId {
    ///     cx.create_node(NodeKind::Fragment)
    /// }
    /// ```
    pub fn create_node(&mut self, kind: NodeKind) -> NodeId {
        self.tree.create_node(kind)
    }

    /// Appends `child` to `parent` and sets its parent pointer.
    ///
    /// ```rust
    /// use rui_core::tree::{BuildCx, NodeKind};
    ///
    /// fn pair(cx: &mut BuildCx<'_>) {
    ///     let parent = cx.create_node(NodeKind::Fragment);
    ///     let child = cx.create_node(NodeKind::Fragment);
    ///     cx.append_child(parent, child);
    /// }
    /// ```
    pub fn append_child(&mut self, parent: NodeId, child: NodeId) {
        self.tree.set_parent_and_append(parent, child);
    }

    /// Replaces all children of `parent`.
    ///
    /// ```rust
    /// use rui_core::tree::{BuildCx, NodeKind};
    ///
    /// fn replace(cx: &mut BuildCx<'_>, parent: rui_core::tree::NodeId, children: &[rui_core::tree::NodeId]) {
    ///     cx.set_children(parent, children);
    /// }
    /// ```
    pub fn set_children(&mut self, parent: NodeId, children: &[NodeId]) {
        self.tree.replace_children(parent, children);
    }

    /// Finds the first element-like node in the subtree rooted at `root`.
    ///
    /// Fragments are skipped; text nodes are not considered elements.
    ///
    /// ```rust
    /// use rui_core::tree::{BuildCx, UiTree};
    /// use rui_core::view::{div, Children};
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(Children::new().child(div()));
    /// let cx = BuildCx::new(&mut tree);
    /// assert!(cx.find_first_element(root).is_some());
    /// ```
    pub fn find_first_element(&self, root: NodeId) -> Option<NodeId> {
        let node = self.tree.node(root)?;
        if node.is_element() {
            return Some(root);
        }
        for child in &node.children {
            if let Some(found) = self.find_first_element(*child) {
                return Some(found);
            }
        }
        None
    }

    /// Applies an [`ElementPatch`] to the first element in the subtree at `root`.
    ///
    /// Returns the patched element identifier, or `None` when the subtree contains
    /// no element-like node. This implements the `as_child` contract for primitives.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{div, ElementPatch};
    ///
    /// use rui_core::tree::BuildCx;
    /// use rui_core::access::AccessRole;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// let mut cx = BuildCx::new(&mut tree);
    /// let patched = cx.apply_patch(root, ElementPatch::new().role(AccessRole::Button));
    /// assert_eq!(patched, Some(root));
    /// ```
    pub fn apply_patch(&mut self, root: NodeId, patch: ElementPatch) -> Option<NodeId> {
        let target = self.find_first_element(root)?;
        let node_ref = patch.node_ref.clone();
        if let Some(node) = self.tree.node_mut(target) {
            node.classes.extend(patch.classes);
            if !patch.inline_style.decls().is_empty() {
                node.inline_style = merge_inline_style(&node.inline_style, &patch.inline_style);
            }
            for binding in patch.attributes {
                node.attributes
                    .retain(|existing| existing.name != binding.name);
                node.attributes.push(binding);
            }
            node.handlers.extend(patch.handlers);
            node.capture_handlers.extend(patch.capture_handlers);
            if let Some(role) = patch.role {
                node.role = Some(role);
            }
            if let Some(label) = patch.label {
                node.label = Some(label);
            }
            if let Some(test_id) = patch.test_id {
                node.test_id = Some(test_id);
            }
            if let Some(layout_id) = patch.layout_id {
                node.layout_id = Some(layout_id);
            }
            if let Some(location) = patch.source_location {
                node.source_location = Some(location);
            }
        }
        if let Some(node_ref) = node_ref {
            node_ref.bind(target);
            node_ref.set_handle(self.tree.handle());
        }
        self.tree.sync_motion_node(target);
        self.tree.mark_node_dirty(
            target,
            DirtyFlags::STYLE | DirtyFlags::PAINT | DirtyFlags::ACCESS,
        );
        self.bind_reactive(target);
        Some(target)
    }

    /// Mounts `child` and applies `patch` to its first element-like node (`as_child`).
    ///
    /// Returns the mounted root, which the caller attaches to its parent. That
    /// is a fragment when `child` is one, so siblings of the patched element
    /// stay in the tree and are removed with it. Bind a [`NodeRef`] through the
    /// patch to reach the patched element itself.
    ///
    /// ```rust
    /// use rui_core::tree::{BuildCx, UiTree};
    /// use rui_core::view::{AnyView, Children, ElementPatch, NodeRef, div};
    ///
    /// let mut tree = UiTree::new();
    /// let element = NodeRef::new();
    /// let mut cx = BuildCx::new(&mut tree);
    /// let root = cx.mount_as_child(
    ///     AnyView::new(Children::new().child(div()).child("sibling")),
    ///     ElementPatch::new().node_ref(element.clone()),
    /// );
    /// let children = tree.node(root).unwrap().children();
    /// assert_eq!(children.len(), 2);
    /// assert_eq!(element.id(), Some(children[0]));
    /// ```
    pub fn mount_as_child(&mut self, child: AnyView, patch: ElementPatch) -> NodeId {
        let root = untrack(|| child.mount(self));
        self.apply_patch(root, patch);
        root
    }

    /// Binds a [`NodeRef`] to a node.
    ///
    /// ```rust
    /// use rui_core::tree::{BuildCx, NodeKind};
    /// use rui_core::view::NodeRef;
    ///
    /// fn bind(cx: &mut BuildCx<'_>) {
    ///     let id = cx.create_node(NodeKind::Fragment);
    ///     let node_ref = NodeRef::new();
    ///     cx.bind_node_ref(id, &node_ref);
    ///     assert_eq!(node_ref.id(), Some(id));
    /// }
    /// ```
    pub fn bind_node_ref(&mut self, node: NodeId, node_ref: &NodeRef) {
        node_ref.bind(node);
        node_ref.set_handle(self.tree.handle());
        if let Some(node) = self.tree.node_mut(node) {
            node.node_ref = Some(node_ref.clone());
        }
    }

    /// Returns a tree handle bound to the tree being built.
    ///
    /// ```rust
    /// use rui_core::tree::{BuildCx, NodeKind, UiTree};
    ///
    /// let mut tree = UiTree::new();
    /// let mut cx = BuildCx::new(&mut tree);
    /// let node = cx.create_node(NodeKind::Fragment);
    /// cx.handle().request_focus(node, true);
    /// ```
    pub fn handle(&self) -> TreeHandle {
        self.tree.handle()
    }

    pub(crate) fn child_owner(&mut self, node: NodeId) -> Owner {
        let parent = Owner::try_current().unwrap_or_else(|| self.tree.owner().clone());
        let owner = parent.child();
        if let Some(node) = self.tree.node_mut(node) {
            node.owner = Some(owner.clone());
        }
        owner
    }

    pub(crate) fn in_owner<R>(&mut self, owner: Owner, f: impl FnOnce(&mut Self) -> R) -> R {
        owner.with(|| f(self))
    }

    pub(crate) fn add_effect(&mut self, node: NodeId, effect_handle: Effect) {
        if let Some(node) = self.tree.node_mut(node) {
            node.effects.push(effect_handle);
        }
    }

    pub(crate) fn bind_reactive(&mut self, node: NodeId) {
        // Canvas nodes always get an invalidation effect: the draw closure
        // may read signals, which must trigger a redraw (not a layout).
        let canvas_state = self
            .tree
            .node(node)
            .and_then(|node_ref| match &node_ref.kind {
                NodeKind::Canvas(draw) => Some(Rc::clone(&draw.state)),
                _ => None,
            });
        if let Some(state) = canvas_state {
            self.bind_canvas(node, state);
        }
        let Some(node_ref) = self.tree.node(node) else {
            return;
        };
        let reactive = node_ref.classes.iter().any(|binding| {
            !binding.class.is_value()
                || binding
                    .condition
                    .as_ref()
                    .is_some_and(|condition| !condition.is_value())
        }) || node_ref
            .attributes
            .iter()
            .any(|binding| !binding.value.is_value())
            || node_ref
                .label
                .as_ref()
                .is_some_and(|label| !label.is_value())
            || match &node_ref.kind {
                NodeKind::Text { content } => !content.is_value(),
                NodeKind::Svg { markup } => !markup.is_value(),
                NodeKind::Image { src, alt } => !src.is_value() || !alt.is_value(),
                NodeKind::Surface(id) => !id.is_value(),
                _ => false,
            };
        if !reactive {
            return;
        }
        let classes = node_ref.classes.clone();
        let attributes = node_ref.attributes.clone();
        let label = node_ref.label.clone();
        let kind = node_ref.kind.clone();
        let handle = self.tree.handle();
        let previous: Rc<RefCell<Option<BindingSnapshot>>> = Rc::new(RefCell::new(None));
        let effect_handle = effect(move || {
            let snapshot = evaluate_bindings(&kind, &classes, &attributes, &label);
            let mut slot = previous.borrow_mut();
            let Some(old) = slot.as_ref() else {
                *slot = Some(snapshot);
                return;
            };
            let mut flags = DirtyFlags::NONE;
            if old.text != snapshot.text
                || old.markup != snapshot.markup
                || old.src != snapshot.src
                || old.alt != snapshot.alt
            {
                flags = flags | DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::ACCESS;
            }
            if old.surface != snapshot.surface {
                // A new surface id only swaps the displayed texture.
                flags = flags | DirtyFlags::PAINT;
            }
            if old.classes != snapshot.classes {
                flags = flags | DirtyFlags::STYLE;
            }
            if old.attributes != snapshot.attributes {
                flags = flags | DirtyFlags::STYLE | DirtyFlags::ACCESS;
                // The placeholder is painted into empty editors, so a change
                // must repaint even though it never affects the layout size.
                let placeholder = |attributes: &[(Cow<'static, str>, Cow<'static, str>)]| {
                    attributes
                        .iter()
                        .find(|(name, _)| name.as_ref() == "placeholder")
                        .map(|(_, value)| value.clone())
                };
                if placeholder(&old.attributes) != placeholder(&snapshot.attributes) {
                    flags = flags | DirtyFlags::PAINT;
                }
            }
            if old.label != snapshot.label {
                flags = flags | DirtyFlags::ACCESS;
            }
            *slot = Some(snapshot);
            drop(slot);
            if !flags.is_empty() {
                handle.invalidate(node, flags);
                handle.request_frame();
            }
        });
        if let Some(node_ref) = self.tree.node_mut(node) {
            if let Some(old) = node_ref.reactive_effect.replace(effect_handle) {
                old.dispose();
            }
            node_ref.effects.push(effect_handle);
        }
    }

    /// Creates the invalidation effect for a canvas node.
    ///
    /// The pipeline commits the signals a draw closure reads to this effect.
    /// When one of them changes, the effect body bumps the generation counter
    /// and marks the node paint-dirty, so the next frame re-runs the draw. It
    /// never marks layout dirty.
    fn bind_canvas(&mut self, node: NodeId, state: Rc<CanvasState>) {
        if state.effect_id.get().is_some() {
            return;
        }
        let handle = self.tree.handle();
        let effect_state = Rc::clone(&state);
        let effect_handle = effect(move || {
            let previous = effect_state.generation.get();
            effect_state.generation.set(previous.wrapping_add(1));
            // The first run happens at mount, before the first frame; the
            // pipeline draws on the first frame anyway, so only later runs
            // (triggered by signal changes) invalidate.
            if previous > 0 {
                handle.invalidate(node, DirtyFlags::PAINT);
            }
        });
        state.effect_id.set(Some(effect_handle.entity_id()));
        if let Some(node_ref) = self.tree.node_mut(node) {
            node_ref.effects.push(effect_handle);
        }
    }
}

fn merge_inline_style(base: &InlineStyle, patch: &InlineStyle) -> InlineStyle {
    let mut merged = base.clone();
    for decl in patch.decls() {
        merged = merged.prop(decl.prop);
    }
    merged
}

#[derive(Clone, PartialEq)]
struct BindingSnapshot {
    text: Option<String>,
    markup: Option<String>,
    src: Option<ImageSrc>,
    alt: Option<String>,
    surface: Option<SurfaceId>,
    classes: Vec<Class>,
    attributes: Vec<(Cow<'static, str>, Cow<'static, str>)>,
    label: Option<String>,
}

fn evaluate_bindings(
    kind: &NodeKind,
    classes: &[ClassBinding],
    attributes: &[AttributeBinding],
    label: &Option<Prop<String>>,
) -> BindingSnapshot {
    let mut snapshot = BindingSnapshot {
        text: None,
        markup: None,
        src: None,
        alt: None,
        surface: None,
        classes: classes.iter().filter_map(ClassBinding::resolved).collect(),
        attributes: attributes
            .iter()
            .filter_map(AttributeBinding::resolved)
            .collect(),
        label: label.as_ref().map(Prop::get),
    };
    match kind {
        NodeKind::Text { content } => snapshot.text = Some(content.get()),
        NodeKind::Svg { markup } => snapshot.markup = Some(markup.get()),
        NodeKind::Image { src, alt } => {
            snapshot.src = Some(src.get());
            snapshot.alt = Some(alt.get());
        }
        NodeKind::Surface(id) => snapshot.surface = Some(id.get()),
        NodeKind::Element { .. }
        | NodeKind::RichText
        | NodeKind::Fragment
        | NodeKind::Canvas(_) => {}
    }
    snapshot
}

fn dispose_node(node: &mut Node) {
    if let Some(effect_handle) = node.reactive_effect.take() {
        effect_handle.dispose();
    }
    for effect_handle in node.effects.drain(..) {
        effect_handle.dispose();
    }
    if let Some(owner) = node.owner.take() {
        owner.dispose();
    }
}

fn overlay_limit(user: Length, available: f32, percent_base: f32) -> Length {
    let available = available.max(0.0);
    let limit = user
        .resolve(16.0, percent_base)
        .map_or(available, |value| value.min(available));
    Length::Px(limit.max(0.0))
}

fn synthetic_input() -> InputEvent {
    InputEvent::Window(WindowEvent::Focused(true))
}

fn synthetic_pointer_input(phase: PointerPhase, position: Point) -> InputEvent {
    InputEvent::Pointer(PointerEvent::new(phase, position))
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

/// Implicit accessibility roles of intrinsic tags as (tag, role variant) pairs.
///
/// `view!` gives an intrinsic element without an explicit `role` attribute the
/// role of its tag, and hot reload applies the same table to inserted
/// subtrees. The table mirrors `rui_template::TAG_ROLES` (rui-core cannot
/// depend on rui-template); a test in the `rui` facade compares both tables.
///
/// # Example
///
/// ```
/// use rui_core::tree::TAG_ROLES;
/// assert!(TAG_ROLES.contains(&("button", "Button")));
/// assert!(!TAG_ROLES.iter().any(|(tag, _)| *tag == "div"));
/// ```
pub const TAG_ROLES: &[(&str, &str)] = &[
    ("button", "Button"),
    ("a", "Link"),
    ("h1", "Heading"),
    ("h2", "Heading"),
    ("h3", "Heading"),
    ("h4", "Heading"),
    ("h5", "Heading"),
    ("h6", "Heading"),
    ("p", "Paragraph"),
    ("nav", "Region"),
    ("main", "Region"),
    ("section", "Region"),
    ("article", "Region"),
    ("header", "Region"),
    ("footer", "Region"),
    ("aside", "Region"),
    ("form", "Region"),
    ("ul", "List"),
    ("ol", "List"),
    ("li", "ListItem"),
    ("table", "Table"),
    ("tr", "Row"),
    ("td", "Cell"),
    ("th", "ColumnHeader"),
    ("input", "TextInput"),
    ("textarea", "MultilineTextInput"),
    ("select", "ComboBox"),
    ("dialog", "Dialog"),
    ("progress", "ProgressIndicator"),
    ("hr", "Separator"),
    ("output", "Status"),
];

/// Returns the implicit accessibility role of an intrinsic tag.
///
/// # Example
///
/// ```
/// use rui_core::access::AccessRole;
/// use rui_core::tree::tag_access_role;
/// assert_eq!(tag_access_role("button"), Some(AccessRole::Button));
/// assert_eq!(tag_access_role("h1"), Some(AccessRole::Heading));
/// assert_eq!(tag_access_role("div"), None);
/// ```
pub fn tag_access_role(tag: &str) -> Option<AccessRole> {
    TAG_ROLES
        .iter()
        .find(|(candidate, _)| *candidate == tag)
        .and_then(|(_, role)| role_from_name(role))
}

pub(crate) fn role_from_name(name: &str) -> Option<AccessRole> {
    let role = match name.trim().to_ascii_lowercase().as_str() {
        "button" => AccessRole::Button,
        "checkbox" => AccessRole::Checkbox,
        "radio" => AccessRole::Radio,
        "radiogroup" => AccessRole::RadioGroup,
        "switch" => AccessRole::Switch,
        "slider" => AccessRole::Slider,
        "textbox" | "textinput" | "searchbox" => AccessRole::TextInput,
        "textarea" | "multilinetextinput" | "multiline-text-input" => {
            AccessRole::MultilineTextInput
        }
        "link" => AccessRole::Link,
        "heading" => AccessRole::Heading,
        "img" | "image" => AccessRole::Image,
        "list" => AccessRole::List,
        "listitem" => AccessRole::ListItem,
        "table" => AccessRole::Table,
        "row" => AccessRole::Row,
        "cell" => AccessRole::Cell,
        "columnheader" | "column-header" => AccessRole::ColumnHeader,
        "rowheader" | "row-header" => AccessRole::RowHeader,
        "tree" => AccessRole::Tree,
        "treeitem" | "tree-item" => AccessRole::TreeItem,
        "menu" => AccessRole::Menu,
        "menubar" => AccessRole::MenuBar,
        "menuitem" => AccessRole::MenuItem,
        "menuitemcheckbox" => AccessRole::MenuItemCheckbox,
        "menuitemradio" => AccessRole::MenuItemRadio,
        "dialog" => AccessRole::Dialog,
        "alertdialog" => AccessRole::AlertDialog,
        "tooltip" => AccessRole::Tooltip,
        "tablist" => AccessRole::TabList,
        "tab" => AccessRole::Tab,
        "tabpanel" => AccessRole::TabPanel,
        "combobox" => AccessRole::ComboBox,
        "listbox" => AccessRole::ListBox,
        "option" => AccessRole::Option,
        "progressbar" | "progressindicator" | "progress-indicator" => AccessRole::ProgressIndicator,
        "separator" => AccessRole::Separator,
        "splitter" => AccessRole::Splitter,
        "group" => AccessRole::Group,
        "region" => AccessRole::Region,
        "status" => AccessRole::Status,
        "alert" => AccessRole::Alert,
        "document" => AccessRole::Document,
        "application" => AccessRole::Application,
        "window" => AccessRole::Window,
        "paragraph" => AccessRole::Paragraph,
        "textrun" | "text_run" => AccessRole::TextRun,
        _ => return None,
    };
    Some(role)
}

/// Whether the modifiers mean a shortcut combination rather than text input.
/// Ctrl+Alt is AltGr on Windows and produces characters like @ or €, so it
/// does not count as a shortcut modifier.
fn is_shortcut_modifier(modifiers: Modifiers) -> bool {
    (modifiers.control || modifiers.meta) && !(modifiers.control && modifiers.alt)
}

pub(crate) fn transform_is_identity(transform: &Transform) -> bool {
    transform.translate_x == Length::Px(0.0)
        && transform.translate_y == Length::Px(0.0)
        && transform.scale_x == 1.0
        && transform.scale_y == 1.0
        && transform.rotate_deg == 0.0
}

fn resolve_length(length: Length, basis: f32) -> f32 {
    length.resolve(16.0, basis).unwrap_or(0.0)
}

pub(crate) fn style_transform(style: &ComputedStyle, size: Size) -> Affine {
    transform_to_affine(&style.transform, size)
}

/// Builds the paint-time affine for a single transform value.
pub(crate) fn transform_to_affine(transform: &Transform, size: Size) -> Affine {
    if transform_is_identity(transform) {
        return Affine::IDENTITY;
    }
    let tx = resolve_length(transform.translate_x, size.width);
    let ty = resolve_length(transform.translate_y, size.height);
    let cx = size.width * 0.5;
    let cy = size.height * 0.5;
    Affine::translate(-cx, -cy)
        .then(Affine::scale(transform.scale_x, transform.scale_y))
        .then(Affine::rotate(transform.rotate_deg.to_radians()))
        .then(Affine::translate(cx, cy))
        .then(Affine::translate(tx, ty))
}

pub(crate) fn style_has_clip(style: &ComputedStyle) -> bool {
    style.overflow_x != Overflow::Visible || style.overflow_y != Overflow::Visible
}

pub(crate) fn style_clip_corners(style: &ComputedStyle, size: Size) -> Corners {
    let basis = size.width.min(size.height);
    Corners::new(
        resolve_length(style.border_top_left_radius, basis),
        resolve_length(style.border_top_right_radius, basis),
        resolve_length(style.border_bottom_right_radius, basis),
        resolve_length(style.border_bottom_left_radius, basis),
    )
}

pub(crate) fn shrink_corners(corners: Corners, border: Insets) -> Corners {
    fn shrink(radius: f32, first: f32, second: f32) -> f32 {
        if radius <= 0.0 {
            0.0
        } else {
            (radius - first.max(second)).max(0.0)
        }
    }
    Corners::new(
        shrink(corners.top_left, border.top, border.left),
        shrink(corners.top_right, border.top, border.right),
        shrink(corners.bottom_right, border.bottom, border.right),
        shrink(corners.bottom_left, border.bottom, border.left),
    )
}

fn decode_node_id(id: NodeId) -> Option<(usize, u32)> {
    let low = id.0 & 0xFFFF_FFFF;
    if low == 0 {
        return None;
    }
    let index = usize::try_from(low - 1).ok()?;
    let generation = (id.0 >> 32) as u32;
    Some((index, generation))
}

fn rounded_rect_contains(size: Size, radii: Corners, point: Point) -> bool {
    if point.x < 0.0 || point.y < 0.0 || point.x > size.width || point.y > size.height {
        return false;
    }
    let max_radius = size.width.min(size.height) * 0.5;
    let corners = [
        (radii.top_left.clamp(0.0, max_radius), 0.0_f32, 0.0_f32),
        (radii.top_right.clamp(0.0, max_radius), size.width, 0.0),
        (
            radii.bottom_right.clamp(0.0, max_radius),
            size.width,
            size.height,
        ),
        (radii.bottom_left.clamp(0.0, max_radius), 0.0, size.height),
    ];
    for (radius, cx, cy) in corners {
        if radius <= 0.0 {
            continue;
        }
        // Distance from the center of the corner's arc; a point beyond the
        // center towards the corner lies in the corner's square.
        let (dx, outward_x) = if cx == 0.0 {
            (point.x - radius, point.x < radius)
        } else {
            (point.x - (cx - radius), point.x > cx - radius)
        };
        let (dy, outward_y) = if cy == 0.0 {
            (point.y - radius, point.y < radius)
        } else {
            (point.y - (cy - radius), point.y > cy - radius)
        };
        if outward_x && outward_y && dx * dx + dy * dy > radius * radius {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{Children, Fragment, div};

    #[test]
    fn a_rounded_box_contains_what_lies_inside_its_corner_arcs() {
        let size = Size::new(100.0, 60.0);
        let pill = Corners::new(30.0, 30.0, 30.0, 30.0);
        // The arc centers and the points next to them are inside.
        for point in [
            (30.0, 30.0),
            (29.0, 29.0),
            (71.0, 29.0),
            (71.0, 31.0),
            (29.0, 31.0),
        ] {
            assert!(
                rounded_rect_contains(size, pill, Point::new(point.0, point.1)),
                "{point:?}"
            );
        }
        // The tips of the box are outside, the arcs' ends are inside.
        for point in [
            (1.0, 1.0),
            (99.0, 1.0),
            (99.0, 59.0),
            (1.0, 59.0),
            (8.0, 8.0),
        ] {
            assert!(
                !rounded_rect_contains(size, pill, Point::new(point.0, point.1)),
                "{point:?}"
            );
        }
        for point in [
            (0.5, 30.0),
            (30.0, 0.5),
            (99.5, 30.0),
            (70.0, 59.5),
            (10.0, 10.0),
        ] {
            assert!(
                rounded_rect_contains(size, pill, Point::new(point.0, point.1)),
                "{point:?}"
            );
        }
        // Only the rounded corner cuts anything off, and radii stop at half
        // of the shorter side.
        let one = Corners::new(500.0, 0.0, 0.0, 0.0);
        assert!(!rounded_rect_contains(size, one, Point::new(2.0, 2.0)));
        assert!(rounded_rect_contains(size, one, Point::new(98.0, 2.0)));
        assert!(rounded_rect_contains(size, one, Point::new(2.0, 58.0)));
        assert!(rounded_rect_contains(size, one, Point::new(40.0, 2.0)));
        assert!(!rounded_rect_contains(
            size,
            Corners::ZERO,
            Point::new(101.0, 2.0)
        ));
    }

    #[test]
    fn dynamic_role_attribute_wins_and_falls_back_to_the_tag_role() {
        // The shape view! emits for <button role={dynamic}>: the tag role as
        // fallback plus the role attribute.
        let mut tree = UiTree::new();
        let known = tree.mount_view(div().role_fallback(AccessRole::Button).attr("role", "link"));
        assert_eq!(
            tree.node(known).unwrap().resolved_role(),
            AccessRole::Link,
            "a known dynamic value wins over the tag role"
        );
        let unknown = tree.mount_view(
            div()
                .role_fallback(AccessRole::Button)
                .attr("role", "bogus"),
        );
        assert_eq!(
            tree.node(unknown).unwrap().resolved_role(),
            AccessRole::Button,
            "an unknown dynamic value falls back to the tag role"
        );
        let explicit = tree.mount_view(
            div()
                .role(AccessRole::Dialog)
                .role_fallback(AccessRole::Button)
                .attr("role", "link"),
        );
        assert_eq!(
            tree.node(explicit).unwrap().resolved_role(),
            AccessRole::Dialog,
            "an explicit role wins over the attribute and the fallback"
        );
        let plain = tree.mount_view(div().attr("role", "bogus"));
        assert_eq!(
            tree.node(plain).unwrap().resolved_role(),
            AccessRole::Generic,
            "without a tag role an unknown value resolves to the kind default"
        );
    }

    fn set_test_node(tree: &mut UiTree, id: NodeId, bounds: Rect, style: ComputedStyle) {
        let was_sticky = tree
            .node(id)
            .is_some_and(|node| node.computed_style.position == Position::Sticky);
        let is_sticky = style.position == Position::Sticky;
        if let Some(node) = tree.node_mut(id) {
            node.computed_style = Rc::new(style);
            node.bounds = bounds;
            node.layout_border = Insets::ZERO;
            node.layout_padding = Insets::ZERO;
        }
        tree.track_sticky_transition(was_sticky, is_sticky);
    }

    fn sticky_style() -> ComputedStyle {
        ComputedStyle {
            position: Position::Sticky,
            inset_top: Length::Px(0.0),
            ..ComputedStyle::default()
        }
    }

    #[test]
    fn sticky_offsets_follow_scroll_and_clamp_in_parent() {
        let mut tree = UiTree::new();
        let root = tree.mount_view(div().child(div().child(div())));
        let wrapper = tree.node(root).unwrap().children()[0];
        let header = tree.node(wrapper).unwrap().children()[0];

        let root_style = ComputedStyle {
            overflow_y: Overflow::Auto,
            ..ComputedStyle::default()
        };
        set_test_node(
            &mut tree,
            root,
            Rect::new(0.0, 0.0, 200.0, 100.0),
            root_style,
        );
        set_test_node(
            &mut tree,
            wrapper,
            Rect::new(0.0, 0.0, 200.0, 220.0),
            ComputedStyle::default(),
        );
        let mut header_style = sticky_style();
        header_style.margin_top = Length::Px(0.0);
        set_test_node(
            &mut tree,
            header,
            Rect::new(0.0, 40.0, 200.0, 20.0),
            header_style,
        );
        tree.node_mut(root).unwrap().scroll_content_size = Size::new(200.0, 420.0);
        tree.node_mut(root).unwrap().scroll_offset = Point::new(0.0, 50.0);
        tree.update_sticky_offsets(root);
        assert_eq!(
            tree.node(header).unwrap().sticky_offset,
            Point::new(0.0, 10.0)
        );
        assert_eq!(tree.visual_bounds(header).unwrap().origin.y, 0.0);

        // Fractional scroll around the containing-block handover: the header
        // holds until scroll 200 and then moves up with a fractional offset.
        tree.node_mut(root).unwrap().scroll_offset = Point::new(0.0, 200.5);
        tree.update_sticky_offsets(root);
        assert_eq!(tree.visual_bounds(header).unwrap().origin.y, -0.5);

        // Negative scroll offsets do not panic and add no sticky shift.
        tree.node_mut(root).unwrap().scroll_offset = Point::new(0.0, -25.0);
        tree.update_sticky_offsets(root);
        assert_eq!(tree.node(header).unwrap().sticky_offset, Point::ZERO);
        assert_eq!(tree.visual_bounds(header).unwrap().origin.y, 65.0);

        // display: none clears the stored offset.
        tree.node_mut(root).unwrap().scroll_offset = Point::new(0.0, 50.0);
        tree.update_sticky_offsets(root);
        assert_eq!(tree.node(header).unwrap().sticky_offset.y, 10.0);
        let mut hidden = sticky_style();
        hidden.display = Display::None;
        set_test_node(&mut tree, header, Rect::new(0.0, 40.0, 200.0, 20.0), hidden);
        tree.update_sticky_offsets(root);
        assert_eq!(tree.node(header).unwrap().sticky_offset, Point::ZERO);
    }

    #[test]
    fn visual_bounds_include_transforms_while_published_bounds_stay_layout_based() {
        let mut tree = UiTree::new();
        let root = tree.mount_view(div().child(div().child(div())));
        let parent = tree.node(root).unwrap().children()[0];
        let child = tree.node(parent).unwrap().children()[0];

        set_test_node(
            &mut tree,
            root,
            Rect::new(0.0, 0.0, 400.0, 300.0),
            ComputedStyle::default(),
        );
        let parent_style = ComputedStyle {
            transform: Transform {
                translate_x: Length::Px(150.0),
                ..Transform::IDENTITY
            },
            ..ComputedStyle::default()
        };
        set_test_node(
            &mut tree,
            parent,
            Rect::new(0.0, 0.0, 400.0, 300.0),
            parent_style,
        );
        set_test_node(
            &mut tree,
            child,
            Rect::new(0.0, 0.0, 100.0, 40.0),
            ComputedStyle::default(),
        );
        tree.publish_bounds(root);

        // Published bounds stay layout-based plus scroll offsets.
        assert_eq!(tree.handle().bounds(child).unwrap().origin.x, 0.0);

        // visual_bounds returns the painted box, including the ancestor
        // transform.
        let painted = tree.visual_bounds(child).unwrap();
        assert_eq!(painted.origin.x, 150.0, "ancestor translate must show");
        assert_eq!(painted.origin.y, 0.0);
        assert_eq!(painted.size, Size::new(100.0, 40.0));

        // The node's own transform composes with the ancestor's.
        let child_style = ComputedStyle {
            transform: Transform {
                scale_x: 0.5,
                scale_y: 0.5,
                ..Transform::IDENTITY
            },
            ..ComputedStyle::default()
        };
        set_test_node(
            &mut tree,
            child,
            Rect::new(0.0, 0.0, 100.0, 40.0),
            child_style,
        );
        let painted = tree.visual_bounds(child).unwrap();
        // Scale 0.5 about the center (50, 20) paints x 25..75, y 10..30 in
        // parent space; the ancestor translate shifts that to x 175..225.
        assert_eq!(painted.origin.x, 175.0, "own scale must compose");
        assert_eq!(painted.origin.y, 10.0);
        assert_eq!(painted.size, Size::new(50.0, 20.0));

        // Rotation yields the axis-aligned bounding box.
        let rotated_style = ComputedStyle {
            transform: Transform {
                rotate_deg: 90.0,
                ..Transform::IDENTITY
            },
            ..ComputedStyle::default()
        };
        set_test_node(
            &mut tree,
            child,
            Rect::new(100.0, 100.0, 100.0, 40.0),
            rotated_style,
        );
        let painted = tree.visual_bounds(child).unwrap();
        // Layout box x 100..200, y 100..140, center (150, 120); rotated 90
        // degrees it paints as x 130..170, y 70..170, then the ancestor
        // translate shifts x by 150.
        assert_eq!(painted.origin.x, 280.0, "rotation must yield the AABB");
        assert_eq!(painted.origin.y, 70.0);
        assert_eq!(painted.size, Size::new(40.0, 100.0));
    }

    #[test]
    fn sticky_shift_stays_in_its_direction_outside_parent() {
        let run = |root_bounds: Rect,
                   wrapper_bounds: Rect,
                   header_bounds: Rect,
                   scroll: Point,
                   style: ComputedStyle|
         -> (Point, Rect) {
            let mut tree = UiTree::new();
            let root = tree.mount_view(div().child(div().child(div())));
            let wrapper = tree.node(root).unwrap().children()[0];
            let header = tree.node(wrapper).unwrap().children()[0];
            let root_style = ComputedStyle {
                overflow_x: Overflow::Auto,
                overflow_y: Overflow::Auto,
                ..ComputedStyle::default()
            };
            set_test_node(&mut tree, root, root_bounds, root_style);
            set_test_node(&mut tree, wrapper, wrapper_bounds, ComputedStyle::default());
            set_test_node(&mut tree, header, header_bounds, style);
            tree.node_mut(root).unwrap().scroll_content_size = Size::new(500.0, 500.0);
            tree.node_mut(root).unwrap().scroll_offset = scroll;
            tree.update_sticky_offsets(root);
            (
                tree.node(header).unwrap().sticky_offset,
                tree.visual_bounds(header).unwrap(),
            )
        };

        // top-0: flow box lies below the parent's bottom edge.
        let (offset, bounds) = run(
            Rect::new(0.0, 0.0, 200.0, 100.0),
            Rect::new(0.0, 0.0, 200.0, 40.0),
            Rect::new(0.0, 40.0, 200.0, 20.0),
            Point::new(0.0, 50.0),
            ComputedStyle {
                position: Position::Sticky,
                inset_top: Length::Px(0.0),
                ..ComputedStyle::default()
            },
        );
        assert_eq!(offset, Point::ZERO, "top shift must not move up");
        assert_eq!(bounds.origin, Point::new(0.0, -10.0));

        // left-0: flow box lies right of the parent's right edge.
        let (offset, bounds) = run(
            Rect::new(0.0, 0.0, 200.0, 100.0),
            Rect::new(0.0, 0.0, 40.0, 100.0),
            Rect::new(40.0, 0.0, 20.0, 100.0),
            Point::new(50.0, 0.0),
            ComputedStyle {
                position: Position::Sticky,
                inset_left: Length::Px(0.0),
                ..ComputedStyle::default()
            },
        );
        assert_eq!(offset, Point::ZERO, "left shift must not move left");
        assert_eq!(bounds.origin, Point::new(-10.0, 0.0));

        // bottom-0: flow box lies above the parent's top edge.
        let (offset, bounds) = run(
            Rect::new(0.0, 0.0, 200.0, 100.0),
            Rect::new(0.0, 100.0, 200.0, 100.0),
            Rect::new(0.0, 90.0, 200.0, 20.0),
            Point::ZERO,
            ComputedStyle {
                position: Position::Sticky,
                inset_bottom: Length::Px(0.0),
                ..ComputedStyle::default()
            },
        );
        assert_eq!(offset, Point::ZERO, "bottom shift must not move down");
        assert_eq!(bounds.origin, Point::new(0.0, 90.0));

        // right-0: flow box lies left of the parent's left edge.
        let (offset, bounds) = run(
            Rect::new(0.0, 0.0, 100.0, 100.0),
            Rect::new(100.0, 0.0, 100.0, 100.0),
            Rect::new(90.0, 0.0, 20.0, 100.0),
            Point::ZERO,
            ComputedStyle {
                position: Position::Sticky,
                inset_right: Length::Px(0.0),
                ..ComputedStyle::default()
            },
        );
        assert_eq!(offset, Point::ZERO, "right shift must not move right");
        assert_eq!(bounds.origin, Point::new(90.0, 0.0));
    }

    #[test]
    fn sticky_offset_handles_tall_element_and_oversized_parent() {
        let mut tree = UiTree::new();
        let root = tree.mount_view(div().child(div().child(div())));
        let wrapper = tree.node(root).unwrap().children()[0];
        let header = tree.node(wrapper).unwrap().children()[0];
        let root_style = ComputedStyle {
            overflow_y: Overflow::Auto,
            ..ComputedStyle::default()
        };
        set_test_node(
            &mut tree,
            root,
            Rect::new(0.0, 0.0, 200.0, 100.0),
            root_style,
        );
        set_test_node(
            &mut tree,
            wrapper,
            Rect::new(0.0, 0.0, 200.0, 300.0),
            ComputedStyle::default(),
        );
        set_test_node(
            &mut tree,
            header,
            Rect::new(0.0, 0.0, 200.0, 120.0),
            sticky_style(),
        );
        tree.node_mut(root).unwrap().scroll_content_size = Size::new(200.0, 320.0);
        tree.node_mut(root).unwrap().scroll_offset = Point::new(0.0, 50.0);
        tree.update_sticky_offsets(root);
        let bounds = tree.visual_bounds(header).expect("bounds");
        assert_eq!(bounds.origin.y, 0.0);
        assert_eq!(bounds.size.height, 120.0);

        // The element is taller than its containing block: clamping remains
        // deterministic and never produces NaN/infinity.
        set_test_node(
            &mut tree,
            wrapper,
            Rect::new(0.0, 0.0, 200.0, 50.0),
            ComputedStyle::default(),
        );
        tree.update_sticky_offsets(root);
        let bounds = tree.visual_bounds(header).expect("bounds");
        assert!(bounds.origin.x.is_finite() && bounds.origin.y.is_finite());
        assert!(bounds.size.width.is_finite() && bounds.size.height.is_finite());
    }

    #[test]
    fn paint_order_groups_positioned_siblings_only_with_sticky() {
        let mut tree = UiTree::new();
        let root = tree.mount_view(div().child(div()).child(div()).child(div()).child(div()));
        let children = tree.node(root).unwrap().children().to_vec();
        let static_node = children[0];
        let sticky_node = children[1];
        let absolute_node = children[2];
        let relative_node = children[3];
        set_test_node(&mut tree, sticky_node, Rect::ZERO, sticky_style());
        set_test_node(
            &mut tree,
            absolute_node,
            Rect::ZERO,
            ComputedStyle {
                position: Position::Absolute,
                ..ComputedStyle::default()
            },
        );
        set_test_node(
            &mut tree,
            relative_node,
            Rect::ZERO,
            ComputedStyle {
                position: Position::Relative,
                ..ComputedStyle::default()
            },
        );

        let mut list = vec![sticky_node, static_node];
        sort_paint_order(&tree, &mut list);
        assert_eq!(list, vec![static_node, sticky_node]);

        let mut list = vec![sticky_node, absolute_node, relative_node, static_node];
        sort_paint_order(&tree, &mut list);
        assert_eq!(
            list,
            vec![static_node, sticky_node, absolute_node, relative_node],
            "positioned siblings keep their document order"
        );

        let mut list = vec![absolute_node, static_node];
        sort_paint_order(&tree, &mut list);
        assert_eq!(
            list,
            vec![absolute_node, static_node],
            "without a sticky sibling the existing order is unchanged"
        );

        let negative_sticky = ComputedStyle {
            position: Position::Sticky,
            z_index: -1,
            ..ComputedStyle::default()
        };
        set_test_node(&mut tree, sticky_node, Rect::ZERO, negative_sticky);
        let mut list = vec![sticky_node, static_node];
        sort_paint_order(&tree, &mut list);
        assert_eq!(
            list,
            vec![sticky_node, static_node],
            "z-index remains the primary paint order key"
        );
    }

    #[test]
    fn node_slots_are_reused_and_bounded() {
        let mut tree = UiTree::new();
        let root = tree.mount_view(div());
        assert_eq!(root, NodeId(1));
        let first = tree.mount_child(root, div());
        tree.remove_subtree(first);
        for _ in 0..10_000 {
            let child = tree.mount_child(root, div());
            tree.remove_subtree(child);
        }
        assert!(
            tree.nodes.len() <= 2,
            "node slot storage must reuse removed slots, got {} slots",
            tree.nodes.len()
        );
    }

    #[test]
    fn for_clear_detaches_rows_in_one_batch() {
        let items = crate::reactive::signal((0..2_000_u32).collect::<Vec<_>>());
        let mut tree = UiTree::new();
        let root = tree.mount_view(crate::view::For::new(
            items,
            |item| *item,
            |item| crate::view::text(format!("{item}")),
        ));
        assert_eq!(tree.node(root).unwrap().children().len(), 2_000);
        let before = tree.detach_child_scans.get();
        items.set(Vec::new());
        tree.apply_requests();
        assert_eq!(tree.node(root).unwrap().children().len(), 0);
        let scans = tree.detach_child_scans.get() - before;
        assert!(
            scans <= 4 * 2_000,
            "clearing 2000 rows scanned {scans} child entries; expected one batch pass over the parent"
        );
    }

    #[test]
    fn batch_removal_matches_single_removals_for_nested_ids() {
        // One id inside the subtree of another id in the same batch must end
        // in the same state as consecutive remove_subtree calls, in either
        // order. Identical builds yield identical NodeIds.
        fn build() -> UiTree {
            let mut tree = UiTree::new();
            let root = tree.mount_view(div());
            let parent = tree.mount_child(root, div());
            let child = tree.mount_child(parent, div());
            tree.mount_child(child, div());
            tree.mount_child(root, div());
            tree
        }
        let probe = build();
        let root = probe.root().unwrap();
        let parent = probe.node(root).unwrap().children()[0];
        let child = probe.node(parent).unwrap().children()[0];
        let grandchild = probe.node(child).unwrap().children()[0];
        let sibling = probe.node(root).unwrap().children()[1];

        let mut child_first_sequential = build();
        child_first_sequential.remove_subtree(child);
        child_first_sequential.remove_subtree(parent);

        let mut child_first_batch = build();
        child_first_batch.remove_subtrees(&[child, parent]);

        let mut parent_first_sequential = build();
        parent_first_sequential.remove_subtree(parent);
        parent_first_sequential.remove_subtree(child);

        let mut parent_first_batch = build();
        parent_first_batch.remove_subtrees(&[parent, child]);

        let trees = [
            &child_first_sequential,
            &child_first_batch,
            &parent_first_sequential,
            &parent_first_batch,
        ];
        for tree in &trees {
            assert!(tree.node(parent).is_none());
            assert!(tree.node(child).is_none());
            assert!(tree.node(grandchild).is_none());
            assert!(tree.node(sibling).is_some());
            assert_eq!(tree.node(root).unwrap().children(), &[sibling]);
        }
        let alive: Vec<usize> = trees
            .iter()
            .map(|tree| tree.nodes.iter().filter(|node| node.is_some()).count())
            .collect();
        assert_eq!(
            alive,
            vec![alive[0]; 4],
            "batch and single removals must release the same nodes"
        );
    }

    #[test]
    fn batch_removal_matches_single_removals_for_focus_hover_and_overlay() {
        // Removing several rows at once must leave focus, hover, and open
        // overlays in the same state as removing them one by one: the blur
        // handler of the focused row runs exactly once, the hover falls back
        // to a surviving ancestor, and the overlay entry and its scroll lock
        // are released.
        struct Fixture {
            tree: UiTree,
            root: NodeId,
            rows: [NodeId; 3],
            blurs: Rc<Cell<u32>>,
        }

        fn build() -> Fixture {
            let blurs = Rc::new(Cell::new(0_u32));
            let on_blur = blurs.clone();
            let mut tree = UiTree::new();
            let root = tree.mount_view(
                div()
                    .child(div().attr("tabindex", "0"))
                    .child(
                        div()
                            .attr("tabindex", "0")
                            .on(Event::Blur, move |_cx| on_blur.set(on_blur.get() + 1)),
                    )
                    .child(div().attr("tabindex", "0")),
            );
            let children = tree.node(root).unwrap().children().to_vec();
            let rows = [children[0], children[1], children[2]];
            // A hovered node and an open modal overlay placeholder, both
            // inside the last row; the overlay layer lives under the
            // overlay root like a portal layer does.
            let hovered = tree.mount_child(rows[2], div());
            let placeholder = tree.mount_child(rows[2], div());
            let overlay_root = tree.create_node(NodeKind::Fragment);
            let layer = tree.mount_child(overlay_root, div());
            let content = tree.mount_child(layer, div());
            tree.overlay_root = Some(overlay_root);
            tree.overlay_entries.push(OverlayEntry {
                id: OverlayId(1),
                placeholder,
                layer,
                content,
                modal: true,
                priority: OverlayPriority::Normal,
                anchor: AnchorSource::None,
                options: PositionOptions::default(),
                position: None,
                position_signal: crate::reactive::signal(None),
                dismiss: DismissConfig::default(),
                trap_focus: false,
                restore_focus: false,
                auto_focus: false,
                scope_active: false,
                scroll_locked: true,
                last_anchor: None,
                last_viewport: None,
                awaiting_natural_measure: false,
                position_changed_since_scan: false,
                measuring: false,
                natural_size: None,
            });
            tree.scroll_lock_count = 1;
            tree.shared.borrow_mut().scroll_lock_count = 1;
            tree.focus_mut().focus(rows[1], true);
            tree.hovered = Some(hovered);
            Fixture {
                tree,
                root,
                rows,
                blurs,
            }
        }

        let mut sequential = build();
        let rows = sequential.rows;
        for row in rows {
            sequential.tree.remove_subtree(row);
        }
        let mut batch = build();
        let rows = batch.rows;
        batch.tree.remove_subtrees(&rows);

        for (name, fixture) in [("sequential", &sequential), ("batch", &batch)] {
            let tree = &fixture.tree;
            assert_eq!(
                tree.node(fixture.root).unwrap().children().len(),
                0,
                "{name}: all rows removed"
            );
            assert_eq!(tree.focus().focused(), None, "{name}: focus cleared");
            assert_eq!(
                fixture.blurs.get(),
                1,
                "{name}: the blur handler must run exactly once"
            );
            assert!(
                tree.overlay_entries.is_empty(),
                "{name}: overlay entry released"
            );
            assert_eq!(tree.scroll_lock_count, 0, "{name}: scroll lock released");
            assert!(!tree.is_scroll_locked(), "{name}");
            let hovered = tree
                .hovered
                .unwrap_or_else(|| panic!("{name}: hover fallback"));
            assert!(
                tree.node(hovered).is_some(),
                "{name}: hover falls back to a surviving node"
            );
        }
        assert_eq!(
            sequential.tree.hovered, batch.tree.hovered,
            "batch and single removals must pick the same hover fallback"
        );
    }

    #[test]
    fn reset_tree_retires_node_signals_and_clears_layout_state() {
        let mut tree = UiTree::new();
        let root = tree.mount_view(div().child(div()));
        let child = tree.node(root).unwrap().children()[0];
        // A frame would publish these per-node signals and layout state.
        let handle = tree.handle();
        let _size = handle.size_signal(child);
        let _metrics = handle.scroll_metrics(child);
        tree.shared
            .borrow_mut()
            .layout_origins
            .insert(child, Affine::IDENTITY);
        set_test_node(
            &mut tree,
            child,
            Rect::new(0.0, 0.0, 10.0, 10.0),
            sticky_style(),
        );
        assert_eq!(tree.sticky_node_count, 1);
        // Mounting a new document root resets the whole tree.
        tree.mount_view(div());
        let shared = tree.shared.borrow();
        assert!(shared.size_signals.is_empty());
        assert!(shared.scroll_metrics_signals.is_empty());
        assert!(shared.layout_origins.is_empty());
        drop(shared);
        assert_eq!(tree.sticky_node_count, 0);
        // Both signals were retired for release like release_node_slot does.
        assert_eq!(tree.retired_signals.len(), 2);
    }

    /// Reference implementation of the hit test before the fast path: every
    /// child list is flattened into an allocated copy and sorted
    /// unconditionally. The optimized hit test must agree with it on every
    /// tree, which the comparison test below checks over varied trees.
    fn reference_hit_test(tree: &UiTree, point: Point) -> Option<NodeId> {
        for priority in [OverlayPriority::Notification, OverlayPriority::Normal] {
            for (index, entry) in tree.overlay_entries.iter().enumerate().rev() {
                if entry.priority != priority || tree.entry_inactive(index) {
                    continue;
                }
                let layer = entry.layer;
                if tree.node(layer).is_none() {
                    continue;
                }
                if let Some(hit) = reference_hit_test_node(tree, layer, point, Point::ZERO, false) {
                    return Some(hit);
                }
                if entry.modal && priority == OverlayPriority::Normal {
                    return Some(layer);
                }
            }
        }
        for root in tree.roots.iter().rev().copied() {
            let Some(node) = tree.node(root) else {
                continue;
            };
            if node.is_fragment() {
                let mut children = tree.effective_children(root);
                sort_paint_order(tree, &mut children);
                for child in children.into_iter().rev() {
                    if let Some(hit) =
                        reference_hit_test_node(tree, child, point, Point::ZERO, false)
                    {
                        return Some(hit);
                    }
                }
            } else if let Some(hit) = reference_hit_test_node(tree, root, point, Point::ZERO, false)
            {
                return Some(hit);
            }
        }
        None
    }

    fn reference_hit_test_node(
        tree: &UiTree,
        id: NodeId,
        point_parent: Point,
        parent_origin: Point,
        exiting: bool,
    ) -> Option<NodeId> {
        let node = tree.node(id)?;
        let style = &node.computed_style;
        let exiting = exiting || node.presence_exiting;
        if style.display == Display::None || exiting {
            return None;
        }
        let size = node.bounds.size;
        let offset = visual_offset_from_parent_origin(node, parent_origin);
        let transform = tree.effective_transform(id, &style.transform, size, None);
        let needs_transform = !transform_is_identity(&transform);
        let needs_clip = style_has_clip(style);
        let map = if needs_transform {
            transform_to_affine(&transform, size).then(Affine::translate(offset.x, offset.y))
        } else {
            Affine::translate(offset.x, offset.y)
        };
        let inverse = map.inverse()?;
        let local = inverse.transform_point(point_parent);
        let radii = style_clip_corners(style, size);
        let border = node.layout_border;
        let children_visible = if needs_clip {
            let clip_size = Size::new(
                (size.width - border.horizontal()).max(0.0),
                (size.height - border.vertical()).max(0.0),
            );
            let clip_radii = shrink_corners(radii, border);
            rounded_rect_contains(
                clip_size,
                clip_radii,
                Point::new(local.x - border.left, local.y - border.top),
            )
        } else {
            true
        };
        if children_visible {
            let mut children = tree.effective_children(id);
            sort_paint_order(tree, &mut children);
            let child_parent_origin = node.bounds.origin + node.scroll_offset;
            for child in children.into_iter().rev() {
                if let Some(hit) =
                    reference_hit_test_node(tree, child, local, child_parent_origin, exiting)
                {
                    return Some(hit);
                }
            }
        }
        if style.pointer_events == PointerEvents::None {
            return None;
        }
        if !node.inline_fragments.is_empty() {
            return node
                .inline_fragments
                .iter()
                .any(|fragment| fragment.contains(local))
                .then_some(id);
        }
        if size.width > 0.0 && size.height > 0.0 && rounded_rect_contains(size, radii, local) {
            Some(id)
        } else {
            None
        }
    }

    /// Compares the optimized hit test with the reference over a grid of
    /// points covering the tree and its surroundings.
    fn assert_hit_test_matches_reference(tree: &UiTree, width: f32, height: f32) {
        let mut x = -20.0;
        while x <= width + 20.0 {
            let mut y = -20.0;
            while y <= height + 20.0 {
                let point = Point::new(x, y);
                assert_eq!(
                    tree.hit_test(point),
                    reference_hit_test(tree, point),
                    "hit test disagrees with the reference at {point:?}"
                );
                y += 17.0;
            }
            x += 17.0;
        }
    }

    #[test]
    fn single_pass_paint_order_check_agrees_with_the_sort() {
        let positions = [Position::Static, Position::Relative, Position::Sticky];
        let kinds: Vec<(i32, Position)> = [0, 1]
            .into_iter()
            .flat_map(|z_index| positions.map(|position| (z_index, position)))
            .collect();
        let mut tree = UiTree::new();
        let root = tree.mount_view(div().child(div()).child(div()).child(div()));
        let children = tree.node(root).unwrap().children().to_vec();
        let mut unordered = 0;
        for first in &kinds {
            for second in &kinds {
                for third in &kinds {
                    for (child, (z_index, position)) in children.iter().zip([first, second, third])
                    {
                        let style = ComputedStyle {
                            z_index: *z_index,
                            position: *position,
                            ..ComputedStyle::default()
                        };
                        set_test_node(&mut tree, *child, Rect::new(0.0, 0.0, 10.0, 10.0), style);
                    }
                    let mut sorted = children.clone();
                    sort_paint_order(&tree, &mut sorted);
                    assert_eq!(
                        tree.children_in_paint_order(&children),
                        !paint_order_changes(&tree, &children),
                        "{first:?} {second:?} {third:?}"
                    );
                    if sorted != children {
                        unordered += 1;
                        assert!(!tree.children_in_paint_order(&children));
                    }
                }
            }
        }
        assert!(unordered > 0);
        assert!(tree.children_in_paint_order(&[]));
    }

    #[test]
    fn extents_contain_every_point_the_walk_accepts_on_random_trees() {
        // A fixed seed, so a failure repeats.
        let mut state = 0x2545_F491_4F6C_DD1D_u64;
        let mut random = move |limit: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) % limit
        };
        let mut hits = 0;
        let mut pruned = 0;
        for _ in 0..150 {
            let mut tree = UiTree::new();
            let root = tree.mount_view(div());
            let bounds = Rect::new(0.0, 0.0, 200.0, 200.0);
            set_test_node(&mut tree, root, bounds, ComputedStyle::default());
            let mut parents = vec![root];
            for _ in 0..40 {
                let parent = parents[random(parents.len() as u64) as usize];
                let fragment = random(8) == 0;
                let id = tree.create_node(if fragment {
                    NodeKind::Fragment
                } else {
                    NodeKind::Element { tag: "div".into() }
                });
                tree.set_parent_and_append(parent, id);
                parents.push(id);
                if fragment {
                    continue;
                }
                let mut style = ComputedStyle::default();
                match random(10) {
                    0 => style.display = Display::None,
                    1 => style.pointer_events = PointerEvents::None,
                    2 => style.overflow_x = Overflow::Hidden,
                    3 => style.overflow_y = Overflow::Scroll,
                    4 => style.position = Position::Relative,
                    _ => {}
                }
                match random(12) {
                    0 => style.transform.rotate_deg = random(360) as f32,
                    1 => style.transform.scale_x = 0.5 + random(4) as f32,
                    2 => style.transform.translate_x = Length::Px(random(90) as f32 - 45.0),
                    _ => {}
                }
                style.z_index = random(3) as i32 - 1;
                style.border_top_left_radius = Length::Px(random(30) as f32);
                // Painted outside of the box, but no part of a hit.
                style.ring_width = random(3) as f32 * 8.0;
                let bounds = Rect::new(
                    random(260) as f32 - 30.5,
                    random(260) as f32 - 30.5,
                    random(90) as f32,
                    random(90) as f32,
                );
                set_test_node(&mut tree, id, bounds, style);
                let node = tree.node_mut(id).unwrap();
                node.presence_exiting = random(20) == 0;
                node.scroll_offset = Point::new(random(3) as f32 * 11.0, random(3) as f32 * 13.0);
                node.sticky_offset = Point::new(0.0, random(3) as f32 * 7.0);
                if random(3) == 0 {
                    let width = bounds.size.width.min(6.0) * 0.5;
                    let height = bounds.size.height.min(6.0) * 0.5;
                    node.layout_border = Insets::new(height, width, height, width);
                }
                if random(8) == 0 {
                    node.inline_fragments = vec![
                        Rect::new(-25.0, 4.0, 20.0, 9.0),
                        Rect::new(70.0, 30.0, 45.0, 9.0),
                    ];
                }
            }
            let extents = tree.hit_extents();
            for column in 0..25 {
                for row in 0..25 {
                    let point = Point::new(
                        column as f32 * 13.0 - 60.0 + random(100) as f32 * 0.1,
                        row as f32 * 13.0 - 60.0 + random(100) as f32 * 0.1,
                    );
                    let expected = reference_hit_test(&tree, point);
                    let before = tree.hit_test_visits();
                    assert_eq!(tree.hit_test_walk(point, false, None), expected);
                    let full = tree.hit_test_visits() - before;
                    let found = tree.hit_test_walk(point, false, Some(&extents));
                    assert_eq!(found, expected, "{point:?}");
                    let visited = tree.hit_test_visits() - before - full;
                    hits += usize::from(expected.is_some_and(|id| id != root));
                    pruned += full - visited;
                }
            }
        }
        // The comparison means something only with real targets and skips.
        assert!(hits > 10_000, "{hits}");
        assert!(pruned > 100_000, "{pruned}");
    }

    #[test]
    fn hit_test_fast_path_matches_the_reference_on_varied_trees() {
        // Plain tree without z-order effects: sibling lists iterate the
        // stored children directly without allocating or sorting.
        let mut tree = UiTree::new();
        let root = tree.mount_view(div().child(div()).child(div()).child(div()));
        let first = tree.node(root).unwrap().children()[0];
        let second = tree.node(root).unwrap().children()[1];
        let third = tree.node(root).unwrap().children()[2];
        set_test_node(
            &mut tree,
            root,
            Rect::new(0.0, 0.0, 200.0, 200.0),
            ComputedStyle::default(),
        );
        set_test_node(
            &mut tree,
            first,
            Rect::new(0.0, 0.0, 200.0, 50.0),
            ComputedStyle::default(),
        );
        set_test_node(
            &mut tree,
            second,
            Rect::new(0.0, 50.0, 200.0, 50.0),
            ComputedStyle::default(),
        );
        set_test_node(
            &mut tree,
            third,
            Rect::new(0.0, 100.0, 200.0, 100.0),
            ComputedStyle::default(),
        );
        assert_hit_test_matches_reference(&tree, 200.0, 200.0);
        assert_eq!(tree.hit_test(Point::new(50.0, 75.0)), Some(second));
        assert_eq!(
            tree.hit_test_slow_paths.get(),
            0,
            "plain sibling lists skip the allocating path"
        );
        assert!(tree.hit_test_visits.get() > 0);

        // Overlapping siblings with z-index: the sort changes the order.
        let mut tree = UiTree::new();
        let root = tree.mount_view(div().child(div()).child(div()).child(div()));
        let low = tree.node(root).unwrap().children()[0];
        let high = tree.node(root).unwrap().children()[1];
        let mid = tree.node(root).unwrap().children()[2];
        set_test_node(
            &mut tree,
            root,
            Rect::new(0.0, 0.0, 200.0, 200.0),
            ComputedStyle::default(),
        );
        set_test_node(
            &mut tree,
            low,
            Rect::new(0.0, 0.0, 100.0, 100.0),
            ComputedStyle::default(),
        );
        set_test_node(
            &mut tree,
            high,
            Rect::new(0.0, 0.0, 100.0, 100.0),
            ComputedStyle {
                z_index: 2,
                ..ComputedStyle::default()
            },
        );
        set_test_node(
            &mut tree,
            mid,
            Rect::new(0.0, 0.0, 100.0, 100.0),
            ComputedStyle {
                z_index: 1,
                ..ComputedStyle::default()
            },
        );
        assert_hit_test_matches_reference(&tree, 200.0, 200.0);
        assert_eq!(tree.hit_test(Point::new(50.0, 50.0)), Some(high));
        assert!(
            tree.hit_test_slow_paths.get() > 0,
            "z-index siblings take the sorting path"
        );

        // A sticky child moves positioned siblings after static ones at the
        // same z-index.
        let mut tree = UiTree::new();
        let root = tree.mount_view(div().child(div()).child(div()).child(div()));
        let static_child = tree.node(root).unwrap().children()[0];
        let sticky_child = tree.node(root).unwrap().children()[1];
        let positioned = tree.node(root).unwrap().children()[2];
        set_test_node(
            &mut tree,
            root,
            Rect::new(0.0, 0.0, 200.0, 200.0),
            ComputedStyle::default(),
        );
        for child in [static_child, sticky_child, positioned] {
            set_test_node(
                &mut tree,
                child,
                Rect::new(0.0, 0.0, 100.0, 100.0),
                ComputedStyle::default(),
            );
        }
        set_test_node(
            &mut tree,
            sticky_child,
            Rect::new(0.0, 0.0, 100.0, 100.0),
            ComputedStyle {
                position: Position::Sticky,
                ..ComputedStyle::default()
            },
        );
        set_test_node(
            &mut tree,
            positioned,
            Rect::new(0.0, 0.0, 100.0, 100.0),
            ComputedStyle {
                position: Position::Absolute,
                ..ComputedStyle::default()
            },
        );
        assert_hit_test_matches_reference(&tree, 200.0, 200.0);
        assert_eq!(
            tree.hit_test(Point::new(50.0, 50.0)),
            Some(positioned),
            "positioned siblings paint above static ones in a sticky list"
        );

        // Transformed children: hits follow the inverse-transformed point.
        let mut tree = UiTree::new();
        let root = tree.mount_view(div().child(div()).child(div()));
        let translated = tree.node(root).unwrap().children()[0];
        let rotated = tree.node(root).unwrap().children()[1];
        set_test_node(
            &mut tree,
            root,
            Rect::new(0.0, 0.0, 300.0, 300.0),
            ComputedStyle::default(),
        );
        set_test_node(
            &mut tree,
            translated,
            Rect::new(0.0, 0.0, 100.0, 100.0),
            ComputedStyle {
                transform: Transform {
                    translate_x: Length::Px(150.0),
                    ..Transform::IDENTITY
                },
                ..ComputedStyle::default()
            },
        );
        set_test_node(
            &mut tree,
            rotated,
            Rect::new(200.0, 0.0, 100.0, 100.0),
            ComputedStyle {
                transform: Transform {
                    rotate_deg: 45.0,
                    ..Transform::IDENTITY
                },
                ..ComputedStyle::default()
            },
        );
        assert_hit_test_matches_reference(&tree, 300.0, 300.0);

        // A clipped parent: children outside the clip are not hit, and a
        // point outside the clip skips the whole subtree.
        let mut tree = UiTree::new();
        let root = tree.mount_view(div().child(div().child(div()).child(div())));
        let parent = tree.node(root).unwrap().children()[0];
        let inside = tree.node(parent).unwrap().children()[0];
        let outside = tree.node(parent).unwrap().children()[1];
        set_test_node(
            &mut tree,
            root,
            Rect::new(0.0, 0.0, 300.0, 300.0),
            ComputedStyle::default(),
        );
        set_test_node(
            &mut tree,
            parent,
            Rect::new(0.0, 0.0, 100.0, 100.0),
            ComputedStyle {
                overflow_x: Overflow::Hidden,
                overflow_y: Overflow::Hidden,
                ..ComputedStyle::default()
            },
        );
        set_test_node(
            &mut tree,
            inside,
            Rect::new(10.0, 10.0, 50.0, 50.0),
            ComputedStyle::default(),
        );
        set_test_node(
            &mut tree,
            outside,
            Rect::new(150.0, 150.0, 50.0, 50.0),
            ComputedStyle::default(),
        );
        assert_hit_test_matches_reference(&tree, 300.0, 300.0);
        assert_eq!(tree.hit_test(Point::new(30.0, 30.0)), Some(inside));
        assert_eq!(
            tree.hit_test(Point::new(175.0, 175.0)),
            Some(root),
            "the clipped-away child is not hit"
        );

        // A point outside the clip visits only the root and the clipped
        // parent; the clipped-away subtree is skipped entirely.
        let mut tree = UiTree::new();
        let root = tree.mount_view(div().child(div().child(div()).child(div())));
        let parent = tree.node(root).unwrap().children()[0];
        let inside = tree.node(parent).unwrap().children()[0];
        let outside = tree.node(parent).unwrap().children()[1];
        set_test_node(
            &mut tree,
            root,
            Rect::new(0.0, 0.0, 300.0, 300.0),
            ComputedStyle::default(),
        );
        set_test_node(
            &mut tree,
            parent,
            Rect::new(0.0, 0.0, 100.0, 100.0),
            ComputedStyle {
                overflow_x: Overflow::Hidden,
                overflow_y: Overflow::Hidden,
                ..ComputedStyle::default()
            },
        );
        set_test_node(
            &mut tree,
            inside,
            Rect::new(10.0, 10.0, 50.0, 50.0),
            ComputedStyle::default(),
        );
        set_test_node(
            &mut tree,
            outside,
            Rect::new(150.0, 150.0, 50.0, 50.0),
            ComputedStyle::default(),
        );
        let visits_before = tree.hit_test_visits.get();
        assert_eq!(tree.hit_test(Point::new(175.0, 175.0)), Some(root));
        assert_eq!(
            tree.hit_test_visits.get() - visits_before,
            2,
            "the point outside the clip skips the clipped subtree"
        );

        // Overflow visible: children remain hittable outside the parent.
        let mut tree = UiTree::new();
        let root = tree.mount_view(div().child(div().child(div())));
        let parent = tree.node(root).unwrap().children()[0];
        let child = tree.node(parent).unwrap().children()[0];
        set_test_node(
            &mut tree,
            root,
            Rect::new(0.0, 0.0, 300.0, 300.0),
            ComputedStyle::default(),
        );
        set_test_node(
            &mut tree,
            parent,
            Rect::new(0.0, 0.0, 100.0, 100.0),
            ComputedStyle::default(),
        );
        set_test_node(
            &mut tree,
            child,
            Rect::new(150.0, 150.0, 50.0, 50.0),
            ComputedStyle::default(),
        );
        assert_hit_test_matches_reference(&tree, 300.0, 300.0);
        assert_eq!(tree.hit_test(Point::new(175.0, 175.0)), Some(child));

        // pointer-events none: the node itself is skipped, its children not.
        let mut tree = UiTree::new();
        let root = tree.mount_view(div().child(div().child(div())));
        let parent = tree.node(root).unwrap().children()[0];
        let child = tree.node(parent).unwrap().children()[0];
        set_test_node(
            &mut tree,
            root,
            Rect::new(0.0, 0.0, 200.0, 200.0),
            ComputedStyle::default(),
        );
        set_test_node(
            &mut tree,
            parent,
            Rect::new(0.0, 0.0, 200.0, 200.0),
            ComputedStyle {
                pointer_events: PointerEvents::None,
                ..ComputedStyle::default()
            },
        );
        set_test_node(
            &mut tree,
            child,
            Rect::new(0.0, 0.0, 100.0, 100.0),
            ComputedStyle::default(),
        );
        assert_hit_test_matches_reference(&tree, 200.0, 200.0);
        assert_eq!(tree.hit_test(Point::new(50.0, 50.0)), Some(child));
        assert_eq!(tree.hit_test(Point::new(150.0, 150.0)), Some(root));

        // Fragment children are flattened through the allocating path.
        let mut tree = UiTree::new();
        let root =
            tree.mount_view(div().child(Fragment::new(Children::new().child(div()).child(div()))));
        let fragment = tree.node(root).unwrap().children()[0];
        let first = tree.node(fragment).unwrap().children()[0];
        let second = tree.node(fragment).unwrap().children()[1];
        set_test_node(
            &mut tree,
            root,
            Rect::new(0.0, 0.0, 200.0, 200.0),
            ComputedStyle::default(),
        );
        set_test_node(
            &mut tree,
            first,
            Rect::new(0.0, 0.0, 100.0, 100.0),
            ComputedStyle::default(),
        );
        set_test_node(
            &mut tree,
            second,
            Rect::new(100.0, 0.0, 100.0, 100.0),
            ComputedStyle::default(),
        );
        assert_hit_test_matches_reference(&tree, 200.0, 200.0);
        assert_eq!(tree.hit_test(Point::new(50.0, 50.0)), Some(first));
        assert_eq!(tree.hit_test(Point::new(150.0, 50.0)), Some(second));
        assert!(
            tree.hit_test_slow_paths.get() > 0,
            "fragment children take the allocating path"
        );

        // A fragment root flattens its children at the root level.
        let mut tree = UiTree::new();
        let root = tree.mount_view(Fragment::new(Children::new().child(div()).child(div())));
        let first = tree.node(root).unwrap().children()[0];
        let second = tree.node(root).unwrap().children()[1];
        set_test_node(
            &mut tree,
            first,
            Rect::new(0.0, 0.0, 100.0, 100.0),
            ComputedStyle::default(),
        );
        set_test_node(
            &mut tree,
            second,
            Rect::new(100.0, 0.0, 100.0, 100.0),
            ComputedStyle::default(),
        );
        assert_hit_test_matches_reference(&tree, 200.0, 200.0);
        assert_eq!(tree.hit_test(Point::new(50.0, 50.0)), Some(first));
        assert_eq!(tree.hit_test(Point::new(150.0, 50.0)), Some(second));

        // Overlays: layers hit-test before the main roots, and a modal layer
        // swallows points outside its content.
        let mut tree = UiTree::new();
        let root = tree.mount_view(div().child(div()).child(div().child(div())));
        let main = tree.node(root).unwrap().children()[0];
        let layer = tree.node(root).unwrap().children()[1];
        let content = tree.node(layer).unwrap().children()[0];
        set_test_node(
            &mut tree,
            root,
            Rect::new(0.0, 0.0, 300.0, 300.0),
            ComputedStyle::default(),
        );
        set_test_node(
            &mut tree,
            main,
            Rect::new(0.0, 0.0, 300.0, 300.0),
            ComputedStyle::default(),
        );
        set_test_node(
            &mut tree,
            layer,
            Rect::new(0.0, 0.0, 150.0, 150.0),
            ComputedStyle::default(),
        );
        set_test_node(
            &mut tree,
            content,
            Rect::new(0.0, 0.0, 100.0, 100.0),
            ComputedStyle::default(),
        );
        let position_signal: Signal<Option<PositionResult>> = crate::reactive::signal(None);
        tree.overlay_entries.push(OverlayEntry {
            id: OverlayId(1),
            placeholder: main,
            layer,
            content,
            modal: false,
            priority: OverlayPriority::Normal,
            anchor: AnchorSource::None,
            options: PositionOptions::default(),
            position: None,
            position_signal,
            dismiss: DismissConfig::default(),
            trap_focus: false,
            restore_focus: false,
            auto_focus: false,
            scope_active: true,
            scroll_locked: false,
            last_anchor: None,
            last_viewport: None,
            awaiting_natural_measure: false,
            position_changed_since_scan: false,
            measuring: false,
            natural_size: None,
        });
        assert_hit_test_matches_reference(&tree, 300.0, 300.0);
        assert_eq!(tree.hit_test(Point::new(50.0, 50.0)), Some(content));
        assert_eq!(tree.hit_test(Point::new(200.0, 200.0)), Some(main));
        tree.overlay_entries[0].modal = true;
        assert_hit_test_matches_reference(&tree, 300.0, 300.0);
        assert_eq!(
            tree.hit_test(Point::new(200.0, 200.0)),
            Some(layer),
            "a modal layer swallows points outside its content"
        );
    }
}

#[cfg(test)]
mod event_time_tests {
    use super::*;
    use crate::events::{Event, Key, KeyEvent, KeyState};
    use crate::view::div;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn event_time_is_passed_during_dispatch() {
        let mut tree = UiTree::new();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&seen);
        let root = tree.mount_view(div().on(Event::KeyDown, move |cx| {
            log.borrow_mut().push(cx.now());
        }));
        tree.handle().request_focus(root, true);
        let now = Instant::now();
        // Flush the queued focus request before the key event.
        tree.handle_event_at(InputEvent::ModifiersChanged(Modifiers::NONE), now);
        let key = InputEvent::Key(KeyEvent::new(
            Key::Character(String::from("a")),
            KeyState::Pressed,
        ));
        tree.handle_event_at(key, now);
        assert_eq!(
            seen.borrow().as_slice(),
            &[now],
            "handlers see the dispatch time"
        );
        assert_eq!(
            tree.event_now, now,
            "the tree keeps the last dispatch time as its time source"
        );
    }
}
