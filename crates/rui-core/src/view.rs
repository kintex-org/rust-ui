//! `View` contract, type-erased views, fragments, and the element builder.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use rui_style::{Class, InlineStyle};

use crate::access::AccessRole;
use crate::canvas::CanvasDraw;
use crate::events::{Event, EventCtx, EventHandler};
use crate::geom::Rect;
use crate::reactive::{IntoProp, Memo, Owner, Prop, Signal, effect, untrack};
use crate::scene::{ImageSrc, SurfaceId};
use crate::tree::{
    AttributeBinding, BuildCx, ClassBinding, NodeId, NodeKind, PresenceExit, PresenceLifecycle,
    TreeHandle,
};

pub use crate::overlay::Portal;

/// Source position attached by macros for diagnostics and inspection.
///
/// # Example
///
/// ```rust
/// use rui_core::view::SourceLocation;
///
/// let location = SourceLocation::new("src/main.rs", 12, 5);
/// assert_eq!(location.to_string(), "src/main.rs:12:5");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SourceLocation {
    /// Source file path.
    pub file: &'static str,
    /// One-based line number.
    pub line: u32,
    /// One-based column number.
    pub column: u32,
}

impl SourceLocation {
    /// Creates a source location in a const context.
    ///
    /// ```rust
    /// use rui_core::view::SourceLocation;
    ///
    /// const LOC: SourceLocation = SourceLocation::new("app.rs", 1, 1);
    /// assert_eq!(LOC.line, 1);
    /// ```
    pub const fn new(file: &'static str, line: u32, column: u32) -> Self {
        Self { file, line, column }
    }
}

impl fmt::Display for SourceLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}:{}", self.file, self.line, self.column)
    }
}

/// Cloneable handle that is bound to the node it was attached to.
///
/// Pass `node_ref` to an element and read the node identifier after mounting.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::{div, NodeRef};
///
/// let mut tree = UiTree::new();
/// let handle = NodeRef::new();
/// let root = tree.mount_view(div().node_ref(handle.clone()));
/// assert_eq!(handle.id(), Some(root));
/// ```
#[derive(Clone, Debug, Default)]
pub struct NodeRef {
    id: Rc<Cell<Option<NodeId>>>,
    handle: Rc<RefCell<Option<TreeHandle>>>,
}

impl NodeRef {
    /// Creates an unbound node reference.
    ///
    /// ```rust
    /// use rui_core::view::NodeRef;
    ///
    /// assert!(!NodeRef::new().is_bound());
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the bound node identifier, if the referenced element has mounted.
    ///
    /// ```rust
    /// use rui_core::view::NodeRef;
    ///
    /// assert_eq!(NodeRef::new().id(), None);
    /// ```
    pub fn id(&self) -> Option<NodeId> {
        self.id.get()
    }

    /// Returns whether the reference is bound to a node.
    ///
    /// ```rust
    /// use rui_core::view::NodeRef;
    ///
    /// assert!(!NodeRef::default().is_bound());
    /// ```
    pub fn is_bound(&self) -> bool {
        self.id.get().is_some()
    }

    /// Requests keyboard focus for the referenced node.
    ///
    /// `focus-visible` follows the last input, like `element.focus()` in a
    /// browser: the node shows its focus ring unless the last input was a
    /// pointer press. Text fields always show it. Use
    /// [`TreeHandle::request_focus`] to decide it explicitly.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{div, NodeRef};
    ///
    /// let mut tree = UiTree::new();
    /// let handle = NodeRef::new();
    /// let root = tree.mount_view(div().node_ref(handle.clone()));
    /// handle.focus();
    /// assert_eq!(handle.id(), Some(root));
    /// ```
    pub fn focus(&self) {
        if let (Some(id), Some(handle)) = (self.id.get(), self.handle.borrow().clone()) {
            handle.request_programmatic_focus(id);
        }
    }

    /// Requests that keyboard focus is cleared for the bound node.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{div, NodeRef};
    ///
    /// let mut tree = UiTree::new();
    /// let handle = NodeRef::new();
    /// tree.mount_view(div().node_ref(handle.clone()));
    /// handle.blur();
    /// ```
    pub fn blur(&self) {
        if let Some(handle) = self.handle.borrow().clone() {
            handle.blur();
        }
    }

    /// Returns the node bounds in window coordinates from the last frame.
    ///
    /// The bounds are layout-based plus scroll and sticky offsets and exclude
    /// transforms; see [`UiTree::visual_bounds`](crate::tree::UiTree::visual_bounds)
    /// for the painted box including transforms.
    ///
    /// ```rust
    /// use rui_core::geom::Rect;
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{div, NodeRef};
    ///
    /// let mut tree = UiTree::new();
    /// let handle = NodeRef::new();
    /// tree.mount_view(div().node_ref(handle.clone()));
    /// let bounds: Option<Rect> = handle.bounds();
    /// assert_eq!(bounds, None);
    /// ```
    pub fn bounds(&self) -> Option<Rect> {
        let id = self.id.get()?;
        let handle = self.handle.borrow().clone()?;
        handle.bounds(id)
    }

    /// Compares the document order of this node and `other` within the same
    /// document root, as published by the last frame.
    ///
    /// Returns `None` when either reference is unbound or no frame has run
    /// yet, the same condition as [`NodeRef::bounds`]. Composite widgets use
    /// this to navigate in document order even when items were reordered
    /// without remounting.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{div, NodeRef};
    ///
    /// let mut tree = UiTree::new();
    /// let a = NodeRef::new();
    /// let b = NodeRef::new();
    /// tree.mount_view(div().node_ref(a.clone()).child(div().node_ref(b.clone())));
    /// assert_eq!(a.document_order(&b), None);
    /// ```
    pub fn document_order(&self, other: &NodeRef) -> Option<std::cmp::Ordering> {
        let id = self.id.get()?;
        let other_id = other.id.get()?;
        let handle = self.handle.borrow().clone()?;
        handle.document_order(id, other_id)
    }

    /// Requests that the referenced node is scrolled into view.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{div, NodeRef};
    ///
    /// let mut tree = UiTree::new();
    /// let handle = NodeRef::new();
    /// tree.mount_view(div().node_ref(handle.clone()));
    /// handle.scroll_into_view();
    /// ```
    pub fn scroll_into_view(&self) {
        if let (Some(id), Some(handle)) = (self.id.get(), self.handle.borrow().clone()) {
            handle.scroll_into_view(id);
        }
    }

    pub(crate) fn bind(&self, id: NodeId) {
        self.id.set(Some(id));
    }

    pub(crate) fn set_handle(&self, handle: TreeHandle) {
        *self.handle.borrow_mut() = Some(handle);
    }
}

/// A type that can mount itself into a [`crate::tree::UiTree`] and return its root [`NodeId`].
///
/// Fragments and dynamic content mount as [`NodeKind::Fragment`] nodes that pass
/// layout and paint through to their children.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::{BuildCx, NodeId, NodeKind, UiTree};
/// use rui_core::view::View;
///
/// struct Empty;
/// impl View for Empty {
///     fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
///         cx.create_node(NodeKind::Fragment)
///     }
/// }
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Empty);
/// assert!(tree.node(root).unwrap().is_fragment());
/// ```
pub trait View: 'static {
    /// Mounts the view and returns the root node.
    ///
    /// ```rust
    /// use rui_core::tree::{BuildCx, NodeId, NodeKind};
    /// use rui_core::view::View;
    ///
    /// fn mount_empty(cx: &mut BuildCx<'_>) -> NodeId {
    ///     struct Empty;
    ///     impl View for Empty {
    ///         fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
    ///             cx.create_node(NodeKind::Fragment)
    ///         }
    ///     }
    ///     Empty.mount(cx)
    /// }
    /// ```
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId;
}

trait DynView {
    fn mount_box(self: Box<Self>, cx: &mut BuildCx<'_>) -> NodeId;
}

impl<T: View> DynView for T {
    fn mount_box(self: Box<Self>, cx: &mut BuildCx<'_>) -> NodeId {
        (*self).mount(cx)
    }
}

/// Type-erased view stored in children lists and builder collections.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::{div, AnyView};
///
/// let mut tree = UiTree::new();
/// let view = AnyView::new(div());
/// let root = tree.mount_view(view);
/// assert!(tree.node(root).is_some());
/// ```
pub struct AnyView {
    inner: Box<dyn DynView>,
}

impl fmt::Debug for AnyView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AnyView(..)")
    }
}

impl AnyView {
    /// Erases a concrete view.
    ///
    /// ```rust
    /// use rui_core::view::{div, AnyView};
    ///
    /// let _view = AnyView::new(div());
    /// ```
    pub fn new(view: impl View) -> Self {
        Self {
            inner: Box::new(view),
        }
    }

    /// Mounts the erased view.
    ///
    /// ```rust
    /// use rui_core::tree::{BuildCx, UiTree};
    /// use rui_core::view::{div, AnyView};
    ///
    /// let mut tree = UiTree::new();
    /// let mut cx = BuildCx::new(&mut tree);
    /// let _id = AnyView::new(div()).mount(&mut cx);
    /// ```
    pub fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        self.inner.mount_box(cx)
    }
}

impl View for AnyView {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        AnyView::mount(self, cx)
    }
}

/// Collection of child views; mounts as a fragment node.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::{div, Children};
///
/// let children = Children::new().child(div());
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(children);
/// assert!(tree.node(root).unwrap().is_fragment());
/// ```
#[derive(Default)]
pub struct Children {
    views: Vec<AnyView>,
}

impl fmt::Debug for Children {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Children")
            .field("len", &self.views.len())
            .finish()
    }
}

impl Children {
    /// Creates an empty children collection.
    ///
    /// ```rust
    /// use rui_core::view::Children;
    ///
    /// assert!(Children::new().is_empty());
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a child view and returns the collection.
    ///
    /// ```rust
    /// use rui_core::view::{div, Children};
    ///
    /// let children = Children::new().child(div()).child(div());
    /// assert_eq!(children.len(), 2);
    /// ```
    pub fn child(mut self, child: impl View) -> Self {
        self.views.push(AnyView::new(child));
        self
    }

    /// Appends a child view in place.
    ///
    /// ```rust
    /// use rui_core::view::{div, Children};
    ///
    /// let mut children = Children::new();
    /// children.push(div());
    /// assert_eq!(children.len(), 1);
    /// ```
    pub fn push(&mut self, child: impl View) {
        self.views.push(AnyView::new(child));
    }

    /// Returns the number of children.
    ///
    /// ```rust
    /// use rui_core::view::Children;
    ///
    /// assert_eq!(Children::new().len(), 0);
    /// ```
    pub fn len(&self) -> usize {
        self.views.len()
    }

    /// Returns whether there are no children.
    ///
    /// ```rust
    /// use rui_core::view::Children;
    ///
    /// assert!(Children::new().is_empty());
    /// ```
    pub fn is_empty(&self) -> bool {
        self.views.is_empty()
    }
}

impl View for Children {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let fragment = Fragment::new(self);
        fragment.mount(cx)
    }
}

/// Fragment view; creates a [`NodeKind::Fragment`] node that layout and paint traverse
/// transparently.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::{div, Children, Fragment};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Fragment::new(Children::new().child(div())));
/// assert!(tree.node(root).unwrap().is_fragment());
/// ```
pub struct Fragment {
    children: Children,
}

impl Fragment {
    /// Creates a fragment wrapping the given children.
    ///
    /// ```rust
    /// use rui_core::view::{Children, Fragment};
    ///
    /// let fragment = Fragment::new(Children::new());
    /// let _ = fragment;
    /// ```
    pub fn new(children: Children) -> Self {
        Self { children }
    }
}

fn mount_fragment(
    cx: &mut BuildCx<'_>,
    build: impl FnOnce(&mut BuildCx<'_>) -> Vec<NodeId>,
) -> NodeId {
    let id = cx.create_node(NodeKind::Fragment);
    let owner = cx.child_owner(id);
    cx.in_owner(owner, |cx| {
        let children = build(cx);
        cx.set_children(id, &children);
    });
    id
}

impl View for Fragment {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        mount_fragment(cx, |cx| {
            self.children
                .views
                .into_iter()
                .map(|child| untrack(|| child.mount(cx)))
                .collect()
        })
    }
}

impl View for () {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        mount_fragment(cx, |_cx| Vec::new())
    }
}

impl View for String {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        text(self).mount(cx)
    }
}

impl View for &'static str {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        text(self).mount(cx)
    }
}

impl View for Signal<String> {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        text(self).mount(cx)
    }
}

impl View for Memo<String> {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        text(self).mount(cx)
    }
}

impl<V: View> View for Option<V> {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        mount_fragment(cx, |cx| {
            self.map(|view| vec![untrack(|| view.mount(cx))])
                .unwrap_or_default()
        })
    }
}

impl<V: View> View for Vec<V> {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        mount_fragment(cx, |cx| {
            self.into_iter()
                .map(|view| untrack(|| view.mount(cx)))
                .collect()
        })
    }
}

impl<F, V> View for F
where
    F: Fn() -> V + 'static,
    V: View,
{
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let id = cx.create_node(NodeKind::Fragment);
        let owner = cx.child_owner(id);
        type Mounted = (AnyView, Owner);
        let initial: Rc<RefCell<Option<Mounted>>> = Rc::new(RefCell::new(None));
        let pending: Rc<RefCell<Option<Mounted>>> = Rc::new(RefCell::new(None));
        let current: Rc<RefCell<Option<NodeId>>> = Rc::new(RefCell::new(None));
        let mounted_owner: Rc<RefCell<Option<Owner>>> = Rc::new(RefCell::new(None));
        let scheduled = Rc::new(Cell::new(false));
        let first = Rc::new(Cell::new(true));
        let handle = cx.handle();
        let effect_handle = cx.in_owner(owner.clone(), |_cx| {
            let initial = Rc::clone(&initial);
            let pending = Rc::clone(&pending);
            let current = Rc::clone(&current);
            let mounted_owner = Rc::clone(&mounted_owner);
            let scheduled = Rc::clone(&scheduled);
            let first = Rc::clone(&first);
            let owner = owner.clone();
            let handle = handle.clone();
            effect(move || {
                let value_owner = owner.child();
                let view = AnyView::new(value_owner.with(&self));
                if first.replace(false) {
                    *initial.borrow_mut() = Some((view, value_owner));
                    return;
                }
                let stale = pending.borrow_mut().replace((view, value_owner));
                if let Some((_, old_owner)) = stale {
                    old_owner.dispose();
                }
                if scheduled.replace(true) {
                    return;
                }
                let pending = Rc::clone(&pending);
                let current = Rc::clone(&current);
                let mounted_owner = Rc::clone(&mounted_owner);
                let scheduled = Rc::clone(&scheduled);
                let handle = handle.clone();
                handle.queue_child_update(
                    id,
                    Box::new(move |cx| {
                        scheduled.set(false);
                        if cx.tree().node(id).is_none() {
                            return;
                        }
                        let next = pending.borrow_mut().take();
                        let Some((view, value_owner)) = next else {
                            return;
                        };
                        if let Some(old) = current.borrow_mut().take() {
                            cx.tree_mut().remove_subtree(old);
                        }
                        if let Some(old_owner) = mounted_owner.borrow_mut().take() {
                            old_owner.dispose();
                        }
                        let child =
                            cx.in_owner(value_owner.clone(), |cx| untrack(|| view.mount(cx)));
                        *mounted_owner.borrow_mut() = Some(value_owner);
                        *current.borrow_mut() = Some(child);
                        cx.set_children(id, &[child]);
                    }),
                );
            })
        });
        cx.add_effect(id, effect_handle);
        let initial = initial.borrow_mut().take();
        cx.in_owner(owner, |cx| {
            let children: Vec<NodeId> = match initial {
                Some((view, value_owner)) => {
                    let child = cx.in_owner(value_owner.clone(), |cx| untrack(|| view.mount(cx)));
                    *mounted_owner.borrow_mut() = Some(value_owner);
                    vec![child]
                }
                None => Vec::new(),
            };
            *current.borrow_mut() = children.first().copied();
            cx.set_children(id, &children);
        });
        id
    }
}

/// Fragment node produced by [`component`]; evaluates its body on mount.
///
/// The body runs inside a fresh child owner of the current owner, so context
/// provided by a parent component is visible to the children of this component.
/// Disposing the fragment node disposes the component's owner and its effects.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::{NodeKind, UiTree};
/// use rui_core::view::{component, div, AnyView, SourceLocation, View};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(component("Root", SourceLocation::new("app.rs", 1, 1), || div()));
/// assert!(tree.node(root).unwrap().is_fragment());
/// ```
pub struct ComponentView {
    name: &'static str,
    location: SourceLocation,
    kind: ComponentKind,
    body: Box<dyn FnOnce() -> AnyView>,
}

impl fmt::Debug for ComponentView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ComponentView")
            .field("name", &self.name)
            .field("location", &self.location)
            .finish()
    }
}

impl ComponentView {
    /// Returns the component name used for diagnostics and inspection.
    ///
    /// ```rust
    /// use rui_core::view::{component, div, SourceLocation};
    ///
    /// let view = component("Card", SourceLocation::new("card.rs", 1, 1), || div());
    /// assert_eq!(view.name(), "Card");
    /// ```
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Returns the source location attached to the component.
    ///
    /// ```rust
    /// use rui_core::view::{component, div, SourceLocation};
    ///
    /// let view = component("Card", SourceLocation::new("card.rs", 1, 1), || div());
    /// assert_eq!(view.location().line, 1);
    /// ```
    pub fn location(&self) -> SourceLocation {
        self.location
    }
}

/// Creates a component view that runs `body` only when mounted.
///
/// This is the hand-written form of a component scope: children and hooks are
/// evaluated inside the component's own child owner, never during builder
/// construction. `#[component]` emits [`component_def`] and `view!` emits
/// [`component_call`], which share this mount behavior and collapse to one
/// scope per component call.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::{component, div, SourceLocation};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(component("Panel", SourceLocation::new("panel.rs", 3, 1), || div()));
/// assert!(tree.node(root).unwrap().is_fragment());
/// ```
pub fn component<V: View>(
    name: &'static str,
    location: SourceLocation,
    body: impl FnOnce() -> V + 'static,
) -> ComponentView {
    ComponentView {
        name,
        location,
        kind: ComponentKind::Plain,
        body: Box::new(move || AnyView::new(body())),
    }
}

/// How a component view was created, selecting its mount behavior.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ComponentKind {
    /// Created through [`component`]; always mounts its own scope node.
    Plain,
    /// Emitted by `#[component]`; adopts a pending call-site location.
    Def,
    /// Emitted by `view!` for a component call; provides the call-site location.
    Call,
}

/// Call-site location provided by a `view!` component call while its body is
/// constructed and mounted.
struct CallSiteOverride {
    location: SourceLocation,
    consumed: bool,
}

thread_local! {
    static CALL_SITE_STACK: RefCell<Vec<CallSiteOverride>> = const { RefCell::new(Vec::new()) };
}

/// Pops the pending call-site override when the scope exits, even on panic.
struct CallSiteGuard;

impl Drop for CallSiteGuard {
    fn drop(&mut self) {
        CALL_SITE_STACK.with(|stack| {
            stack.borrow_mut().pop();
        });
    }
}

/// Creates the component view emitted by `#[component]`.
///
/// When the function is called from a `view!` component call, the pending
/// call-site location replaces the definition-site location so inspection sees
/// one scope at the call site; a direct call keeps the definition site.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::{component_def, div, SourceLocation};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(component_def("Panel", SourceLocation::new("panel.rs", 3, 1), || div()));
/// assert_eq!(tree.node(root).unwrap().component_name(), Some("Panel"));
/// ```
pub fn component_def<V: View>(
    name: &'static str,
    location: SourceLocation,
    body: impl FnOnce() -> V + 'static,
) -> ComponentView {
    let location = CALL_SITE_STACK.with(|stack| {
        let mut stack = stack.borrow_mut();
        match stack.last_mut() {
            Some(pending) if !pending.consumed => {
                pending.consumed = true;
                pending.location
            }
            _ => location,
        }
    });
    ComponentView {
        name,
        location,
        kind: ComponentKind::Def,
        body: Box::new(move || AnyView::new(body())),
    }
}

/// Creates the component view emitted by `view!` for a component call.
///
/// The call provides the call-site source location: when the callee is a
/// `#[component]` function its scope adopts that location, and when the callee
/// is hand-written the call mounts the scope node itself. Either way exactly
/// one scope appears in the tree.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::{component_call, div, SourceLocation};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(component_call("Panel", SourceLocation::new("app.rs", 9, 1), || div()));
/// assert_eq!(tree.node(root).unwrap().component_name(), Some("Panel"));
/// ```
pub fn component_call<V: View>(
    name: &'static str,
    location: SourceLocation,
    body: impl FnOnce() -> V + 'static,
) -> ComponentView {
    ComponentView {
        name,
        location,
        kind: ComponentKind::Call,
        body: Box::new(move || AnyView::new(body())),
    }
}

/// Mounts a component scope node with `body` inside its own child owner.
fn mount_scope(
    cx: &mut BuildCx<'_>,
    name: &'static str,
    location: SourceLocation,
    body: impl FnOnce() -> AnyView,
) -> NodeId {
    let id = cx.create_node(NodeKind::Fragment);
    if let Some(node) = cx.tree_mut().node_mut(id) {
        node.source_location = Some(location);
        node.component_name = Some(name);
    }
    let owner = cx.child_owner(id);
    cx.in_owner(owner, |cx| {
        let child = untrack(|| body().mount(cx));
        cx.set_children(id, &[child]);
    });
    id
}

impl View for ComponentView {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let ComponentView {
            name,
            location,
            kind,
            body,
        } = self;
        match kind {
            ComponentKind::Call => {
                CALL_SITE_STACK.with(|stack| {
                    stack.borrow_mut().push(CallSiteOverride {
                        location,
                        consumed: false,
                    });
                });
                let guard = CallSiteGuard;
                let view = untrack(body);
                let consumed = CALL_SITE_STACK.with(|stack| {
                    stack
                        .borrow()
                        .last()
                        .is_some_and(|pending| pending.consumed)
                });
                drop(guard);
                if consumed {
                    // A #[component] callee adopted the call-site location and
                    // mounts its own scope node.
                    untrack(|| view.mount(cx))
                } else {
                    // Hand-written callee: the call mounts the scope node.
                    mount_scope(cx, name, location, move || view)
                }
            }
            ComponentKind::Plain | ComponentKind::Def => mount_scope(cx, name, location, body),
        }
    }
}

/// Keyed list view that renders one child per item of a reactive collection.
///
/// `For` mounts a fragment node in its own child owner and evaluates the `each`
/// property during mount. The `key` callback identifies items for reconciliation;
/// `children` builds a view for each item.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::signal;
/// use rui_core::tree::UiTree;
/// use rui_core::view::{div, For};
///
/// let items = signal(vec![1_u32, 2_u32]);
/// let list = For::new(
///     items,
///     |item| *item,
///     |item| div().attr("data-item", format!("{item}")),
/// );
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(list);
/// assert!(tree.node(root).unwrap().is_fragment());
/// ```
pub struct For {
    mount: Box<dyn FnOnce(&mut BuildCx<'_>) -> NodeId>,
}

impl fmt::Debug for For {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("For(..)")
    }
}

type ForQueue<T, K> = Rc<RefCell<Option<(Vec<T>, Vec<K>)>>>;

impl For {
    /// Creates a keyed list view from an `each` property, a key function, and a child builder.
    ///
    /// The `each` property is tracked in a reactive effect. When the key sequence changes
    /// the fragment reconciles its children by key in O(n) using a hash map: kept keys keep
    /// their nodes, removed keys dispose their subtrees, and new keys mount fresh children.
    /// Each row mounts in its own child owner of the list owner, so the signals, memos,
    /// effects, cleanups, and shortcuts a row closure creates are released when the row is
    /// removed, the way `Show` releases a replaced branch; a handle kept beyond its row's
    /// lifetime must use the `try_` accessors. Reused rows keep their owner, context lookups
    /// from a row still reach the list's ancestors, and disposing the list disposes every
    /// row owner.
    /// A changed item with an unchanged key does not rebuild its row; read signals inside
    /// the item (or use a reactive child view) to update content in place. Pending changes
    /// are discarded when the keys return to the currently mounted sequence before the next
    /// frame. Reactivity still works with a non-reactive vector because the effect runs
    /// once at mount.
    ///
    /// Duplicate keys are handled deterministically without panicking or losing nodes:
    /// the first old entry with a key is available for reuse, later old duplicates are
    /// removed; in the new list the first occurrence reuses the old node and subsequent
    /// duplicates mount fresh nodes.
    ///
    /// ```rust
    /// use rui_core::view::{text, For};
    /// use rui_style::Class;
    ///
    /// let list = For::new(
    ///     vec![String::from("a"), String::from("b")],
    ///     |item| item.clone(),
    ///     |item| text(item.clone()),
    /// );
    /// let _ = (list, Class::EMPTY);
    /// ```
    pub fn new<T, K, V, M>(
        each: impl IntoProp<Vec<T>, M>,
        key: impl Fn(&T) -> K + 'static,
        children: impl Fn(&T) -> V + 'static,
    ) -> Self
    where
        T: Clone + 'static,
        K: Eq + std::hash::Hash + 'static,
        V: View,
    {
        Self::with_exit_filter(each, key, children, |_| true)
    }

    /// Creates a keyed list whose removed rows play their `exit:` animation
    /// only when `exit_filter` returns true for the row's key.
    ///
    /// Without a filter every removed row whose top element declares `exit:`
    /// classes plays its exit animation. A virtualized list uses the filter
    /// to exclude rows that only left the mounted window: they are removed
    /// immediately, while rows deleted from the data exit.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::{text, For};
    ///
    /// let data = vec![1_u32, 2, 3];
    /// let list = For::with_exit_filter(
    ///     data.clone(),
    ///     |item| *item,
    ///     |item| text(item.to_string()),
    ///     move |key| !data.contains(key),
    /// );
    /// let _ = list;
    /// ```
    pub fn with_exit_filter<T, K, V, M>(
        each: impl IntoProp<Vec<T>, M>,
        key: impl Fn(&T) -> K + 'static,
        children: impl Fn(&T) -> V + 'static,
        exit_filter: impl Fn(&K) -> bool + 'static,
    ) -> Self
    where
        T: Clone + 'static,
        K: Eq + std::hash::Hash + 'static,
        V: View,
    {
        let each = each.into_prop();
        let key: Rc<dyn Fn(&T) -> K> = Rc::new(key);
        let children: Rc<dyn Fn(&T) -> V> = Rc::new(children);
        let exit_filter: Rc<dyn Fn(&K) -> bool> = Rc::new(exit_filter);
        let mount = Box::new(move |cx: &mut BuildCx<'_>| {
            let id = cx.create_node(NodeKind::Fragment);
            let owner = cx.child_owner(id);
            let entries: Rc<RefCell<Vec<(K, NodeId, Owner)>>> = Rc::new(RefCell::new(Vec::new()));
            // Items playing an exit animation, keyed for revival: a key that
            // returns while its row exits reuses the same node.
            let exiting: Rc<RefCell<Vec<(K, NodeId, Owner)>>> = Rc::new(RefCell::new(Vec::new()));
            let initial: ForQueue<T, K> = Rc::new(RefCell::new(None));
            let pending: ForQueue<T, K> = Rc::new(RefCell::new(None));
            let scheduled = Rc::new(Cell::new(false));
            let handle = cx.handle();
            let key_for_effect = Rc::clone(&key);
            let entries_for_effect = Rc::clone(&entries);
            let initial_for_effect = Rc::clone(&initial);
            let pending_for_effect = Rc::clone(&pending);
            let scheduled_for_effect = Rc::clone(&scheduled);
            let children_for_update = Rc::clone(&children);
            let entries_for_update = Rc::clone(&entries);
            let exiting_for_update = Rc::clone(&exiting);
            let exit_filter_for_update = Rc::clone(&exit_filter);
            let pending_for_update = Rc::clone(&pending);
            let scheduled_for_update = Rc::clone(&scheduled);
            let owner_for_update = owner.clone();
            let first = Rc::new(Cell::new(true));
            let effect_handle = cx.in_owner(owner.clone(), |_cx| {
                effect(move || {
                    let items = each.get();
                    let keys: Vec<K> = items.iter().map(|item| key_for_effect(item)).collect();
                    if first.replace(false) {
                        *initial_for_effect.borrow_mut() = Some((items, keys));
                        return;
                    }
                    let same = {
                        let entries = entries_for_effect.borrow();
                        entries.len() == keys.len()
                            && entries
                                .iter()
                                .zip(keys.iter())
                                .all(|((old, _, _), new)| old == new)
                    };
                    if same {
                        *pending_for_effect.borrow_mut() = None;
                        return;
                    }
                    *pending_for_effect.borrow_mut() = Some((items, keys));
                    if scheduled_for_effect.replace(true) {
                        return;
                    }
                    let pending = Rc::clone(&pending_for_update);
                    let entries = Rc::clone(&entries_for_update);
                    let exiting = Rc::clone(&exiting_for_update);
                    let exit_filter = Rc::clone(&exit_filter_for_update);
                    let scheduled = Rc::clone(&scheduled_for_update);
                    let children = Rc::clone(&children_for_update);
                    let owner = owner_for_update.clone();
                    handle.queue_child_update(
                        id,
                        Box::new(move |cx| {
                            scheduled.set(false);
                            if cx.tree().node(id).is_none() {
                                return;
                            }
                            let Some((items, keys)) = pending.borrow_mut().take() else {
                                return;
                            };
                            cx.in_owner(owner.clone(), |cx| {
                                // Drop exiting entries whose node is gone (the
                                // exit finished and the pipeline removed it).
                                exiting
                                    .borrow_mut()
                                    .retain(|(_, node_id, _)| cx.tree().node(*node_id).is_some());
                                let old_entries = std::mem::take(&mut *entries.borrow_mut());
                                // Keep old node IDs and row owners in original
                                // order for deterministic removal.
                                let old_node_ids: Vec<NodeId> =
                                    old_entries.iter().map(|(_, id, _)| *id).collect();
                                let old_owners: Vec<Owner> = old_entries
                                    .iter()
                                    .map(|(_, _, row_owner)| row_owner.clone())
                                    .collect();
                                // Build a key -> first-old-index map for O(1)
                                // lookups. Duplicate keys in the old list: only
                                // the first entry is available for reuse; later
                                // duplicates are removed. In the new list, the
                                // first occurrence of a key reuses the old node;
                                // subsequent duplicates mount fresh nodes. This
                                // is deterministic, never panics, and never
                                // loses a node silently. The map borrows the
                                // entries so the keys can move into the exiting
                                // list at removal time.
                                let mut key_map: std::collections::HashMap<&K, usize> =
                                    std::collections::HashMap::with_capacity(old_entries.len());
                                for (index, (k, _, _)) in old_entries.iter().enumerate() {
                                    key_map.entry(k).or_insert(index);
                                }
                                let mut reused = vec![false; old_node_ids.len()];
                                let mut new_entries: Vec<(K, NodeId, Owner)> =
                                    Vec::with_capacity(keys.len());
                                let mut child_ids: Vec<NodeId> = Vec::with_capacity(keys.len());
                                for (item, key_value) in items.iter().zip(keys) {
                                    let (child_id, row_owner) = match key_map.get(&key_value) {
                                        Some(&old_index) if !reused[old_index] => {
                                            reused[old_index] = true;
                                            (old_node_ids[old_index], old_owners[old_index].clone())
                                        }
                                        _ => {
                                            // A key returning while its row
                                            // exits revives the same node.
                                            let revived = {
                                                let mut map = exiting.borrow_mut();
                                                map.iter()
                                                    .position(|(k, _, _)| k == &key_value)
                                                    .map(|index| map.remove(index))
                                            };
                                            match revived {
                                                Some((_, node_id, row_owner)) => {
                                                    cx.tree_mut().revive_exit(node_id);
                                                    (node_id, row_owner)
                                                }
                                                None => {
                                                    // Each row mounts in its own child
                                                    // owner of the list owner, so the
                                                    // row's signals, effects, and
                                                    // cleanups are released when the
                                                    // row is removed.
                                                    let row_owner = owner.child();
                                                    let child_id = cx
                                                        .in_owner(row_owner.clone(), |cx| {
                                                            untrack(|| children(item).mount(cx))
                                                        });
                                                    (child_id, row_owner)
                                                }
                                            }
                                        }
                                    };
                                    child_ids.push(child_id);
                                    new_entries.push((key_value, child_id, row_owner));
                                }
                                // Remove old entries that were not reused, in
                                // their original order for deterministic
                                // cleanup. A row whose top element declares
                                // `exit:` plays an exit animation: it leaves
                                // the layout at once, keeps painting until its
                                // exit animations finish, and its owner is
                                // disposed then. Reduced motion removes
                                // immediately.
                                drop(key_map);
                                let reduced_motion = cx.tree().reduced_motion;
                                let mut removed_ids: Vec<NodeId> = Vec::new();
                                let mut removed_owners: Vec<Owner> = Vec::new();
                                for (index, (key, node_id, row_owner)) in
                                    old_entries.into_iter().enumerate()
                                {
                                    if reused[index] {
                                        continue;
                                    }
                                    let plays_exit = !reduced_motion
                                        && untrack(|| exit_filter(&key))
                                        && untrack(|| cx.tree().declares_exit(node_id));
                                    if plays_exit {
                                        cx.tree_mut().begin_exit(node_id, row_owner.clone());
                                        exiting.borrow_mut().push((key, node_id, row_owner));
                                    } else {
                                        removed_ids.push(node_id);
                                        removed_owners.push(row_owner);
                                    }
                                }
                                cx.tree_mut().remove_subtrees(&removed_ids);
                                for row_owner in removed_owners {
                                    row_owner.dispose();
                                }
                                *entries.borrow_mut() = new_entries;
                                cx.set_children(id, &child_ids);
                            });
                        }),
                    );
                })
            });
            cx.add_effect(id, effect_handle);
            let initial = initial.borrow_mut().take();
            let row_parent = owner.clone();
            cx.in_owner(owner, |cx| {
                let Some((items, keys)) = initial else {
                    return;
                };
                let mut entries_for_mount = Vec::with_capacity(items.len());
                let mut child_ids = Vec::with_capacity(items.len());
                for (item, key_value) in items.iter().zip(keys) {
                    let row_owner = row_parent.child();
                    let child_id =
                        cx.in_owner(row_owner.clone(), |cx| untrack(|| children(item).mount(cx)));
                    child_ids.push(child_id);
                    entries_for_mount.push((key_value, child_id, row_owner));
                }
                *entries.borrow_mut() = entries_for_mount;
                cx.set_children(id, &child_ids);
            });
            id
        });
        Self { mount }
    }
}

impl View for For {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        (self.mount)(cx)
    }
}

type ShowBranch = Rc<RefCell<Box<dyn FnMut() -> AnyView>>>;

/// Conditional view that mounts either `children` or `fallback` from a bool property.
///
/// Both branches are closures so only the chosen branch is evaluated. The result
/// mounts as a fragment node in its own child owner.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::signal;
/// use rui_core::tree::UiTree;
/// use rui_core::view::{div, text, Show};
///
/// let open = signal(true);
/// let view = Show::new(open, || div().child(text("open")), || text("closed"));
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(view);
/// assert!(tree.node(root).unwrap().is_fragment());
/// ```
pub struct Show {
    when: Prop<bool>,
    children: ShowBranch,
    fallback: ShowBranch,
}

impl fmt::Debug for Show {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Show(..)")
    }
}

impl Show {
    /// Creates a conditional view from a bool property and two branch closures.
    ///
    /// The `when` property is tracked in a reactive effect. The fragment rebuilds
    /// its children only when the bool value changes, disposing the old subtree and
    /// mounting the newly selected branch; unchanged runs keep the existing subtree,
    /// and true -> false -> true before the next frame keeps it as well. Both branch
    /// closures are evaluated untracked so reactive reads inside them do not re-run
    /// the effect. They are `FnMut` so they can run again on later toggles; only the
    /// selected branch is evaluated.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{Show, text};
    ///
    /// let open = signal(true);
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(Show::new(open, || text("yes"), || text("no")));
    /// open.set(false);
    /// assert_eq!(tree.node(root).unwrap().children().len(), 1);
    /// ```
    pub fn new<M, V, F>(
        when: impl IntoProp<bool, M>,
        mut children: impl FnMut() -> V + 'static,
        mut fallback: impl FnMut() -> F + 'static,
    ) -> Self
    where
        V: View,
        F: View,
    {
        let when = when.into_prop();
        let children: ShowBranch =
            Rc::new(RefCell::new(Box::new(move || AnyView::new(children()))));
        let fallback: ShowBranch =
            Rc::new(RefCell::new(Box::new(move || AnyView::new(fallback()))));
        Self {
            when,
            children,
            fallback,
        }
    }
}

impl View for Show {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let id = cx.create_node(NodeKind::Fragment);
        let owner = cx.child_owner(id);
        type Mounted = (bool, AnyView, Owner);
        let initial: Rc<RefCell<Option<Mounted>>> = Rc::new(RefCell::new(None));
        let pending: Rc<RefCell<Option<Mounted>>> = Rc::new(RefCell::new(None));
        let current: Rc<RefCell<Option<NodeId>>> = Rc::new(RefCell::new(None));
        let mounted_owner: Rc<RefCell<Option<Owner>>> = Rc::new(RefCell::new(None));
        // The branch playing its exit animation, with the desired value it
        // was mounted for: toggling back to that value revives the node.
        let exiting: Rc<RefCell<Option<(bool, NodeId, Owner)>>> = Rc::new(RefCell::new(None));
        let applied: Rc<Cell<Option<bool>>> = Rc::new(Cell::new(None));
        let scheduled = Rc::new(Cell::new(false));
        let first = Rc::new(Cell::new(true));
        let handle = cx.handle();
        let Show {
            when,
            children,
            fallback,
        } = self;
        let effect_handle = cx.in_owner(owner.clone(), |_cx| {
            let initial = Rc::clone(&initial);
            let pending = Rc::clone(&pending);
            let current = Rc::clone(&current);
            let mounted_owner = Rc::clone(&mounted_owner);
            let exiting = Rc::clone(&exiting);
            let applied = Rc::clone(&applied);
            let scheduled = Rc::clone(&scheduled);
            let first = Rc::clone(&first);
            let owner = owner.clone();
            let handle = handle.clone();
            effect(move || {
                let desired = when.get();
                if applied.get() == Some(desired) {
                    let stale = pending.borrow_mut().take();
                    if let Some((_, _, old_owner)) = stale {
                        old_owner.dispose();
                    }
                    return;
                }
                let value_owner = owner.child();
                let view = value_owner.with(|| {
                    untrack(|| {
                        if desired {
                            (children.borrow_mut())()
                        } else {
                            (fallback.borrow_mut())()
                        }
                    })
                });
                let view = AnyView::new(view);
                if first.replace(false) {
                    *initial.borrow_mut() = Some((desired, view, value_owner));
                    return;
                }
                let stale = pending.borrow_mut().replace((desired, view, value_owner));
                if let Some((_, _, old_owner)) = stale {
                    old_owner.dispose();
                }
                if scheduled.replace(true) {
                    return;
                }
                let pending = Rc::clone(&pending);
                let current = Rc::clone(&current);
                let mounted_owner = Rc::clone(&mounted_owner);
                let exiting = Rc::clone(&exiting);
                let applied = Rc::clone(&applied);
                let scheduled = Rc::clone(&scheduled);
                let handle = handle.clone();
                handle.queue_child_update(
                    id,
                    Box::new(move |cx| {
                        scheduled.set(false);
                        if cx.tree().node(id).is_none() {
                            return;
                        }
                        // Drop a stale exiting slot whose node is gone (the
                        // exit finished and the pipeline removed it).
                        let stale_node = exiting.borrow().as_ref().map(|(_, node_id, _)| *node_id);
                        if let Some(node_id) = stale_node
                            && cx.tree().node(node_id).is_none()
                            && let Some((_, _, owner)) = exiting.borrow_mut().take()
                        {
                            owner.dispose();
                        }
                        let next = pending.borrow_mut().take();
                        let Some((desired, view, value_owner)) = next else {
                            return;
                        };
                        // Toggling back to the branch that is exiting revives
                        // its node instead of mounting a fresh one.
                        let revived = {
                            let mut slot = exiting.borrow_mut();
                            match slot.as_ref() {
                                Some((exit_desired, node_id, _))
                                    if *exit_desired == desired
                                        && cx.tree().node(*node_id).is_some() =>
                                {
                                    slot.take().map(|(_, node_id, owner)| (node_id, owner))
                                }
                                _ => None,
                            }
                        };
                        if let Some((node_id, owner)) = revived {
                            // The freshly built view is dropped; the revived
                            // node keeps its id and running transitions.
                            value_owner.dispose();
                            cx.tree_mut().revive_exit(node_id);
                            *mounted_owner.borrow_mut() = Some(owner);
                            *current.borrow_mut() = Some(node_id);
                            applied.set(Some(desired));
                            cx.set_children(id, &[node_id]);
                            return;
                        }
                        if let Some(old) = current.borrow_mut().take() {
                            let old_owner = mounted_owner.borrow_mut().take();
                            let plays_exit = !cx.tree().reduced_motion
                                && untrack(|| cx.tree().declares_exit(old));
                            if plays_exit {
                                if let Some(owner) = old_owner {
                                    let old_desired = applied.get().unwrap_or(!desired);
                                    cx.tree_mut().begin_exit(old, owner.clone());
                                    *exiting.borrow_mut() = Some((old_desired, old, owner));
                                } else {
                                    cx.tree_mut().remove_subtree(old);
                                }
                            } else {
                                cx.tree_mut().remove_subtree(old);
                                if let Some(owner) = old_owner {
                                    owner.dispose();
                                }
                            }
                        } else if let Some(old_owner) = mounted_owner.borrow_mut().take() {
                            old_owner.dispose();
                        }
                        let child =
                            cx.in_owner(value_owner.clone(), |cx| untrack(|| view.mount(cx)));
                        *mounted_owner.borrow_mut() = Some(value_owner);
                        *current.borrow_mut() = Some(child);
                        applied.set(Some(desired));
                        cx.set_children(id, &[child]);
                    }),
                );
            })
        });
        cx.add_effect(id, effect_handle);
        let initial = initial.borrow_mut().take();
        cx.in_owner(owner, |cx| {
            let children: Vec<NodeId> = match initial {
                Some((desired, view, value_owner)) => {
                    let child = cx.in_owner(value_owner.clone(), |cx| untrack(|| view.mount(cx)));
                    *mounted_owner.borrow_mut() = Some(value_owner);
                    applied.set(Some(desired));
                    vec![child]
                }
                None => Vec::new(),
            };
            *current.borrow_mut() = children.first().copied();
            cx.set_children(id, &children);
        });
        id
    }
}

/// Multi-branch view that mounts exactly one case for the current value of a
/// key property, with an optional fallback.
///
/// `Switch` is the multi-branch counterpart to [`Show`]: instead of a bool it
/// tracks a `Prop<K>` (typically an enum) and mounts the branch whose key
/// equals the current value. The result mounts as a fragment node in its own
/// child owner, like `Show`.
///
/// Switching disposes the old subtree and its owner and mounts the new
/// branch in the next child update, using the same mechanism as `Show`
/// (a queued child update on the tree handle).
/// An unchanged key keeps the existing subtree, and A -> B -> A within one
/// frame keeps it as well. Branch closures are evaluated untracked, so
/// reactive reads inside them do not re-run the tracking effect; only the
/// selected branch is evaluated.
///
/// # Keep-alive branches
///
/// With [`Switch::keep_alive`], inactive branches are not disposed. They
/// stay mounted but hidden (`display: none`), which excludes them from
/// layout, paint, hit testing, focus traversal, and the accessibility tree
/// while their reactive state — signals, text input contents, scroll
/// offsets, and running effects — is preserved. Branches are built lazily on
/// first activation, and switching back re-shows the existing subtree
/// without rebuilding it.
///
/// # Focus and announcements
///
/// When the active branch changes and focus was inside the old branch (or on
/// nothing), focus moves into the new branch: the first focusable element in
/// document order, preferring elements with an `autofocus` attribute. With
/// keep-alive, returning to a branch restores the element that held focus
/// when the branch was last hidden, if it still exists. Opt out with
/// [`Switch::focus_on_change`]. The container of a newly activated branch
/// also receives a polite `aria-live` attribute unless it already carries
/// one, so a screen reader announces the focus change plus the new screen's
/// content.
///
/// `Switch` is a builder API; the `view!` macro has no `<Switch>` control
/// element.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::signal;
/// use rui_core::tree::UiTree;
/// use rui_core::view::{Switch, div, text};
///
/// #[derive(Clone, Copy, PartialEq)]
/// enum Screen {
///     List,
///     Form,
/// }
///
/// let screen = signal(Screen::List);
/// let view = Switch::new(screen)
///     .case(Screen::List, || div().child(text("list")))
///     .case(Screen::Form, || div().child(text("form")))
///     .fallback(|| text("?"));
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(view);
/// assert!(tree.node(root).unwrap().is_fragment());
/// ```
pub struct Switch<K> {
    value: Prop<K>,
    cases: Vec<(K, ShowBranch)>,
    fallback: Option<ShowBranch>,
    keep_alive: bool,
    focus_on_change: bool,
}

impl<K> fmt::Debug for Switch<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Switch")
            .field("cases", &self.cases.len())
            .field("fallback", &self.fallback.is_some())
            .field("keep_alive", &self.keep_alive)
            .field("focus_on_change", &self.focus_on_change)
            .finish()
    }
}

impl<K: PartialEq + Clone + 'static> Switch<K> {
    /// Creates a switch view from a key property. Cases are added with
    /// [`Switch::case`], an optional default branch with [`Switch::fallback`].
    /// The key type `K` is inferred from the property and the cases, so a
    /// `Switch::new(..)` chain always includes at least one `case`.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_core::view::{Switch, text};
    ///
    /// let screen = signal(0_u8);
    /// let switch = Switch::new(screen).case(0_u8, || text("zero"));
    /// let _ = switch;
    /// ```
    pub fn new<M>(value: impl IntoProp<K, M>) -> Self {
        Self {
            value: value.into_prop(),
            cases: Vec::new(),
            fallback: None,
            keep_alive: false,
            focus_on_change: true,
        }
    }

    /// Adds a branch mounted while the key property equals `key`. When the
    /// same key is added twice, the first branch wins.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_core::view::{Switch, text};
    ///
    /// let screen = signal(0_u8);
    /// let switch = Switch::new(screen).case(0_u8, || text("zero"));
    /// let _ = switch;
    /// ```
    pub fn case<V: View>(mut self, key: K, mut branch: impl FnMut() -> V + 'static) -> Self {
        self.cases.push((
            key,
            Rc::new(RefCell::new(Box::new(move || AnyView::new(branch())))),
        ));
        self
    }

    /// Sets the branch mounted when no case key matches the current value.
    /// Without a fallback, an unmatched value mounts nothing.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_core::view::{Switch, text};
    ///
    /// let screen = signal(0_u8);
    /// let switch = Switch::new(screen)
    ///     .case(0_u8, || text("zero"))
    ///     .fallback(|| text("other"));
    /// let _ = switch;
    /// ```
    pub fn fallback<V: View>(mut self, mut branch: impl FnMut() -> V + 'static) -> Self {
        self.fallback = Some(Rc::new(RefCell::new(Box::new(move || {
            AnyView::new(branch())
        }))));
        self
    }

    /// Keeps inactive branches mounted but hidden instead of disposing them.
    ///
    /// A hidden branch resolves to `display: none`: it takes no space, is
    /// not painted, receives no pointer events, is skipped by focus
    /// traversal, and is left out of the accessibility tree. Its owner,
    /// effects, signals, text editors, and scroll offsets stay alive, so
    /// switching back restores the branch exactly as it was. Branches are
    /// built lazily on first activation.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_core::view::{Switch, text};
    ///
    /// let screen = signal(0_u8);
    /// let switch = Switch::new(screen)
    ///     .case(0_u8, || text("zero"))
    ///     .case(1_u8, || text("one"))
    ///     .keep_alive();
    /// let _ = switch;
    /// ```
    pub fn keep_alive(mut self) -> Self {
        self.keep_alive = true;
        self
    }

    /// Sets whether a branch change moves focus into the new branch.
    ///
    /// Enabled by default: when the active branch changes and focus was
    /// inside the old branch or on nothing, the first focusable element of
    /// the new branch receives focus — elements with an `autofocus`
    /// attribute first, and with keep-alive the element that held focus when
    /// the branch was last hidden is restored. Pass `false` to leave focus
    /// untouched on branch changes.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_core::view::{Switch, text};
    ///
    /// let screen = signal(0_u8);
    /// let switch = Switch::new(screen)
    ///     .case(0_u8, || text("zero"))
    ///     .focus_on_change(false);
    /// let _ = switch;
    /// ```
    pub fn focus_on_change(mut self, on: bool) -> Self {
        self.focus_on_change = on;
        self
    }
}

impl<K: PartialEq + Clone + 'static> View for Switch<K> {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let id = cx.create_node(NodeKind::Fragment);
        let owner = cx.child_owner(id);
        // A mounted keep-alive branch: its root node, the owner it runs in,
        // and the node that held focus when the branch was last hidden.
        struct BranchEntry {
            node: NodeId,
            owner: Owner,
            focused: Option<NodeId>,
        }
        // Mounted keep-alive branches in mounting order. Only filled when
        // `keep_alive` is set; without it every switch disposes the old
        // branch as before.
        let cache: Rc<RefCell<Vec<(K, BranchEntry)>>> = Rc::new(RefCell::new(Vec::new()));
        // The branch a change requests: a freshly evaluated view with the
        // owner it runs in, an already mounted keep-alive branch that only
        // needs to be shown again, or nothing when no case matches and no
        // fallback is set.
        enum PendingBranch {
            Fresh(AnyView, Owner),
            Cached(NodeId),
            Empty,
        }
        let initial: Rc<RefCell<Option<(K, PendingBranch)>>> = Rc::new(RefCell::new(None));
        let pending: Rc<RefCell<Option<(K, PendingBranch)>>> = Rc::new(RefCell::new(None));
        let current: Rc<RefCell<Option<NodeId>>> = Rc::new(RefCell::new(None));
        let mounted_owner: Rc<RefCell<Option<Owner>>> = Rc::new(RefCell::new(None));
        let applied: Rc<RefCell<Option<K>>> = Rc::new(RefCell::new(None));
        // The branch playing its exit animation, with the key it was mounted
        // for: switching back to that key revives the node.
        let exiting: Rc<RefCell<Option<(K, NodeId, Owner)>>> = Rc::new(RefCell::new(None));
        let scheduled = Rc::new(Cell::new(false));
        let first = Rc::new(Cell::new(true));
        let handle = cx.handle();
        let Switch {
            value,
            cases,
            fallback,
            keep_alive,
            focus_on_change,
        } = self;
        let effect_handle = cx.in_owner(owner.clone(), |_cx| {
            let initial = Rc::clone(&initial);
            let pending = Rc::clone(&pending);
            let current = Rc::clone(&current);
            let mounted_owner = Rc::clone(&mounted_owner);
            let applied = Rc::clone(&applied);
            let exiting = Rc::clone(&exiting);
            let cache = Rc::clone(&cache);
            let scheduled = Rc::clone(&scheduled);
            let first = Rc::clone(&first);
            let owner = owner.clone();
            let handle = handle.clone();
            effect(move || {
                let desired = value.get();
                if applied.borrow().as_ref() == Some(&desired) {
                    let stale = pending.borrow_mut().take();
                    if let Some((_, PendingBranch::Fresh(_, old_owner))) = stale {
                        old_owner.dispose();
                    }
                    return;
                }
                // Keep-alive branches are built lazily: a key that already
                // has a mounted branch reuses it instead of evaluating the
                // branch closure again. Entries whose owner was disposed are
                // skipped: their effects are dead, so the branch is rebuilt
                // rather than shown as a zombie.
                let cached = if keep_alive {
                    cache
                        .borrow()
                        .iter()
                        .find(|(key, entry)| *key == desired && !entry.owner.is_disposed())
                        .map(|(_, entry)| entry.node)
                } else {
                    None
                };
                let branch = match cached {
                    Some(node) => PendingBranch::Cached(node),
                    None => {
                        let branch = cases
                            .iter()
                            .find(|(key, _)| *key == desired)
                            .map(|(_, branch)| Rc::clone(branch))
                            .or_else(|| fallback.as_ref().map(Rc::clone));
                        match branch {
                            Some(branch) => {
                                let value_owner = owner.child();
                                let view = value_owner.with(|| untrack(|| (branch.borrow_mut())()));
                                PendingBranch::Fresh(view, value_owner)
                            }
                            None => PendingBranch::Empty,
                        }
                    }
                };
                if first.replace(false) {
                    *initial.borrow_mut() = Some((desired, branch));
                    return;
                }
                let stale = pending.borrow_mut().replace((desired, branch));
                if let Some((_, PendingBranch::Fresh(_, old_owner))) = stale {
                    old_owner.dispose();
                }
                if scheduled.replace(true) {
                    return;
                }
                let pending = Rc::clone(&pending);
                let current = Rc::clone(&current);
                let mounted_owner = Rc::clone(&mounted_owner);
                let applied = Rc::clone(&applied);
                let exiting = Rc::clone(&exiting);
                let cache = Rc::clone(&cache);
                let scheduled = Rc::clone(&scheduled);
                let handle = handle.clone();
                handle.queue_child_update(
                    id,
                    Box::new(move |cx| {
                        scheduled.set(false);
                        if cx.tree().node(id).is_none() {
                            return;
                        }
                        let next = pending.borrow_mut().take();
                        let Some((desired, branch)) = next else {
                            return;
                        };
                        // Drop a stale exiting slot whose node is gone (the
                        // exit finished and the pipeline removed it).
                        let stale_node = exiting.borrow().as_ref().map(|(_, node_id, _)| *node_id);
                        if let Some(node_id) = stale_node
                            && cx.tree().node(node_id).is_none()
                            && let Some((_, _, owner)) = exiting.borrow_mut().take()
                        {
                            owner.dispose();
                        }
                        // Switching back to the branch that is exiting revives
                        // its node instead of mounting a fresh one.
                        let revived = {
                            let mut slot = exiting.borrow_mut();
                            match slot.as_ref() {
                                Some((key, node_id, _))
                                    if *key == desired && cx.tree().node(*node_id).is_some() =>
                                {
                                    slot.take().map(|(_, node_id, owner)| (node_id, owner))
                                }
                                _ => None,
                            }
                        };
                        if let Some((node_id, owner)) = revived {
                            // The freshly built branch is dropped; the
                            // revived node keeps its id and transitions.
                            if let PendingBranch::Fresh(_, value_owner) = &branch {
                                value_owner.dispose();
                            }
                            cx.tree_mut().revive_exit(node_id);
                            *mounted_owner.borrow_mut() = Some(owner);
                            *current.borrow_mut() = Some(node_id);
                            *applied.borrow_mut() = Some(desired);
                            cx.set_children(id, &[node_id]);
                            cx.tree_mut().set_branch_live_announcement(node_id);
                            return;
                        }
                        let old_root = *current.borrow();
                        // The focus condition is evaluated before the old
                        // branch is hidden or removed: focus was inside the
                        // old branch or on nothing at all.
                        let focused_old = old_root.and_then(|root| cx.tree().focused_within(root));
                        let move_focus = focus_on_change
                            && (focused_old.is_some() || cx.tree().focus().focused().is_none());
                        // Remember which node held focus in a keep-alive
                        // branch so it can be restored when the branch is
                        // shown again.
                        if keep_alive && let Some(root) = old_root {
                            let mut cache = cache.borrow_mut();
                            if let Some((_, entry)) =
                                cache.iter_mut().find(|(_, entry)| entry.node == root)
                            {
                                entry.focused = focused_old;
                            }
                        }
                        match branch {
                            PendingBranch::Fresh(view, value_owner) => {
                                if keep_alive {
                                    if let Some(old) = old_root {
                                        cx.tree_mut().set_subtree_keep_alive_hidden(old, true);
                                    }
                                    let child = cx.in_owner(value_owner.clone(), |cx| {
                                        untrack(|| view.mount(cx))
                                    });
                                    cache.borrow_mut().push((
                                        desired.clone(),
                                        BranchEntry {
                                            node: child,
                                            owner: value_owner,
                                            focused: None,
                                        },
                                    ));
                                    let children: Vec<NodeId> = cache
                                        .borrow()
                                        .iter()
                                        .map(|(_, entry)| entry.node)
                                        .collect();
                                    cx.set_children(id, &children);
                                    *current.borrow_mut() = Some(child);
                                    cx.tree_mut().set_branch_live_announcement(child);
                                    if move_focus {
                                        cx.tree_mut().request_branch_focus(child, None);
                                    }
                                } else {
                                    if let Some(old) = current.borrow_mut().take() {
                                        let old_owner = mounted_owner.borrow_mut().take();
                                        let plays_exit = !cx.tree().reduced_motion
                                            && untrack(|| cx.tree().declares_exit(old));
                                        match (plays_exit, old_owner) {
                                            (true, Some(owner)) => {
                                                let old_key = applied.borrow().clone();
                                                cx.tree_mut().begin_exit(old, owner.clone());
                                                if let Some(key) = old_key {
                                                    *exiting.borrow_mut() = Some((key, old, owner));
                                                }
                                            }
                                            (_, old_owner) => {
                                                cx.tree_mut().remove_subtree(old);
                                                if let Some(owner) = old_owner {
                                                    owner.dispose();
                                                }
                                            }
                                        }
                                    } else if let Some(old_owner) =
                                        mounted_owner.borrow_mut().take()
                                    {
                                        old_owner.dispose();
                                    }
                                    let child = cx.in_owner(value_owner.clone(), |cx| {
                                        untrack(|| view.mount(cx))
                                    });
                                    *mounted_owner.borrow_mut() = Some(value_owner);
                                    *current.borrow_mut() = Some(child);
                                    cx.set_children(id, &[child]);
                                    cx.tree_mut().set_branch_live_announcement(child);
                                    if move_focus {
                                        cx.tree_mut().request_branch_focus(child, None);
                                    }
                                }
                            }
                            PendingBranch::Cached(node) => {
                                if let Some(old) = old_root
                                    && old != node
                                {
                                    cx.tree_mut().set_subtree_keep_alive_hidden(old, true);
                                }
                                cx.tree_mut().set_subtree_keep_alive_hidden(node, false);
                                *current.borrow_mut() = Some(node);
                                cx.tree_mut().set_branch_live_announcement(node);
                                if move_focus {
                                    let preferred = cache
                                        .borrow()
                                        .iter()
                                        .find(|(_, entry)| entry.node == node)
                                        .and_then(|(_, entry)| entry.focused);
                                    cx.tree_mut().request_branch_focus(node, preferred);
                                }
                            }
                            PendingBranch::Empty => {
                                if keep_alive {
                                    if let Some(old) = old_root {
                                        cx.tree_mut().set_subtree_keep_alive_hidden(old, true);
                                    }
                                } else {
                                    if let Some(old) = current.borrow_mut().take() {
                                        let old_owner = mounted_owner.borrow_mut().take();
                                        let plays_exit = !cx.tree().reduced_motion
                                            && untrack(|| cx.tree().declares_exit(old));
                                        match (plays_exit, old_owner) {
                                            (true, Some(owner)) => {
                                                let old_key = applied.borrow().clone();
                                                cx.tree_mut().begin_exit(old, owner.clone());
                                                if let Some(key) = old_key {
                                                    *exiting.borrow_mut() = Some((key, old, owner));
                                                }
                                            }
                                            (_, old_owner) => {
                                                cx.tree_mut().remove_subtree(old);
                                                if let Some(owner) = old_owner {
                                                    owner.dispose();
                                                }
                                            }
                                        }
                                    } else if let Some(old_owner) =
                                        mounted_owner.borrow_mut().take()
                                    {
                                        old_owner.dispose();
                                    }
                                    cx.set_children(id, &[]);
                                }
                                *current.borrow_mut() = None;
                            }
                        }
                        *applied.borrow_mut() = Some(desired);
                    }),
                );
            })
        });
        cx.add_effect(id, effect_handle);
        let initial = initial.borrow_mut().take();
        cx.in_owner(owner, |cx| {
            let children: Vec<NodeId> = match initial {
                Some((desired, PendingBranch::Fresh(view, value_owner))) => {
                    let child = cx.in_owner(value_owner.clone(), |cx| untrack(|| view.mount(cx)));
                    *current.borrow_mut() = Some(child);
                    *applied.borrow_mut() = Some(desired.clone());
                    if keep_alive {
                        cache.borrow_mut().push((
                            desired,
                            BranchEntry {
                                node: child,
                                owner: value_owner,
                                focused: None,
                            },
                        ));
                        cache.borrow().iter().map(|(_, entry)| entry.node).collect()
                    } else {
                        *mounted_owner.borrow_mut() = Some(value_owner);
                        vec![child]
                    }
                }
                Some((desired, PendingBranch::Empty)) => {
                    *applied.borrow_mut() = Some(desired);
                    Vec::new()
                }
                Some((_, PendingBranch::Cached(node))) => {
                    // The cache starts empty, so the first branch is never
                    // cached; mount the node if that ever changes.
                    *current.borrow_mut() = Some(node);
                    vec![node]
                }
                None => Vec::new(),
            };
            cx.set_children(id, &children);
        });
        id
    }
}
/// Keeps a child mounted while `when` is true and until exit animations finish
/// after `when` turns false.
///
/// `Presence` is the mounting counterpart to the style system's exit
/// animations. When `when` flips to `false`, the child stays mounted so the
/// style change (for example `data-[state=closed]:opacity-0` with
/// `transition-opacity`) can play out. Once no finite animation runs in the
/// subtree, it is removed; infinite animations never block removal. The exit
/// bound is time-based, derived from the running finite animations, so a long
/// exit is never cut off and a pure delay phase does not wake every frame.
///
/// The child is responsible for declaring its exit style; `Presence` only
/// controls the mount lifetime. Bind `data-state` to the same signal that
/// drives `when` so the exit transition triggers when `when` turns false.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::signal;
/// use rui_core::tree::UiTree;
/// use rui_core::view::{Presence, div, text};
///
/// let open = signal(true);
/// let view = Presence::new(open, || div().child(text("panel")));
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(view);
/// assert!(tree.node(root).unwrap().is_fragment());
/// ```
pub struct Presence {
    when: Prop<bool>,
    children: ShowBranch,
}

impl fmt::Debug for Presence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Presence(..)")
    }
}

impl Presence {
    /// Creates a presence controller from a bool property and a child closure.
    ///
    /// The child is mounted while `when` is true. When `when` turns false the
    /// child stays mounted until no finite animation runs in its subtree, then
    /// is removed. Turning `when` back to true during the exit cancels the
    /// removal and keeps the current subtree.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{Presence, text};
    ///
    /// let open = signal(true);
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(Presence::new(open, || text("hello")));
    /// assert_eq!(tree.node(root).unwrap().children().len(), 1);
    /// ```
    pub fn new<M, V>(
        when: impl IntoProp<bool, M>,
        mut children: impl FnMut() -> V + 'static,
    ) -> Self
    where
        V: View,
    {
        let when = when.into_prop();
        let children: ShowBranch =
            Rc::new(RefCell::new(Box::new(move || AnyView::new(children()))));
        Self { when, children }
    }
}

impl View for Presence {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let id = cx.create_node(NodeKind::Fragment);
        let owner = cx.child_owner(id);
        let current: Rc<RefCell<Option<NodeId>>> = Rc::new(RefCell::new(None));
        let mounted_owner: Rc<RefCell<Option<Owner>>> = Rc::new(RefCell::new(None));
        let state: Rc<Cell<PresenceLifecycle>> = Rc::new(Cell::new(PresenceLifecycle::Closed));
        let desired: Rc<Cell<bool>> = Rc::new(Cell::new(false));
        let scheduled: Rc<Cell<bool>> = Rc::new(Cell::new(false));
        let first: Rc<Cell<bool>> = Rc::new(Cell::new(true));
        let handle = cx.handle();
        let Presence { when, children } = self;

        // Initial mount, synchronously: the doc examples and tests expect the
        // child to be present immediately after `mount_view`.
        let initial = untrack(|| when.get());
        desired.set(initial);
        if initial {
            let value_owner = owner.child();
            let view = value_owner.with(|| untrack(|| (children.borrow_mut())()));
            let child = cx.in_owner(value_owner.clone(), |cx| untrack(|| view.mount(cx)));
            *mounted_owner.borrow_mut() = Some(value_owner);
            *current.borrow_mut() = Some(child);
            state.set(PresenceLifecycle::Open);
            cx.set_children(id, &[child]);
        }

        let effect_handle = cx.in_owner(owner.clone(), |_cx| {
            let current = Rc::clone(&current);
            let mounted_owner = Rc::clone(&mounted_owner);
            let state = Rc::clone(&state);
            let desired = Rc::clone(&desired);
            let scheduled = Rc::clone(&scheduled);
            let first = Rc::clone(&first);
            let owner = owner.clone();
            let children = Rc::clone(&children);
            effect(move || {
                let value = when.get();
                desired.set(value);
                if first.replace(false) {
                    // The initial state was already applied synchronously.
                    return;
                }
                if scheduled.replace(true) {
                    return;
                }
                let current = Rc::clone(&current);
                let mounted_owner = Rc::clone(&mounted_owner);
                let state = Rc::clone(&state);
                let desired = Rc::clone(&desired);
                let scheduled = Rc::clone(&scheduled);
                let owner = owner.clone();
                let children = Rc::clone(&children);
                handle.queue_child_update(
                    id,
                    Box::new(move |cx| {
                        scheduled.set(false);
                        presence_update(
                            cx,
                            id,
                            &owner,
                            &children,
                            &current,
                            &mounted_owner,
                            &state,
                            &desired,
                        );
                    }),
                );
            })
        });
        cx.add_effect(id, effect_handle);
        id
    }
}

/// Runs one step of the `Presence` state machine.
///
/// At most one update is ever scheduled; it reads the desired state when it
/// executes, so any number of `when` changes before the frame collapse into a
/// single transition. The states are `Closed` (nothing mounted), `Open`
/// (child mounted), and `Exiting` (child kept mounted while the pipeline
/// waits for the exit animations to finish). Mounting is synchronous inside
/// the update, so no separate mounting state is needed.
#[allow(clippy::too_many_arguments)]
fn presence_update(
    cx: &mut BuildCx<'_>,
    id: NodeId,
    owner: &Owner,
    children: &ShowBranch,
    current: &Rc<RefCell<Option<NodeId>>>,
    mounted_owner: &Rc<RefCell<Option<Owner>>>,
    state: &Rc<Cell<PresenceLifecycle>>,
    desired: &Rc<Cell<bool>>,
) {
    if cx.tree().node(id).is_none() {
        return;
    }
    let wanted = desired.get();
    match state.get() {
        PresenceLifecycle::Closed => {
            if !wanted {
                return;
            }
            let value_owner = owner.child();
            let view = value_owner.with(|| untrack(|| (children.borrow_mut())()));
            let child = cx.in_owner(value_owner.clone(), |cx| untrack(|| view.mount(cx)));
            *mounted_owner.borrow_mut() = Some(value_owner);
            *current.borrow_mut() = Some(child);
            cx.set_children(id, &[child]);
            state.set(PresenceLifecycle::Open);
        }
        PresenceLifecycle::Open => {
            if wanted {
                return;
            }
            // Begin the exit: keep the child mounted, mark the subtree as
            // exiting, and register a pipeline watch that removes the subtree
            // once no finite animation is running in it anymore.
            if let Some(child) = current.borrow().as_ref().copied() {
                cx.tree_mut().set_subtree_exiting(child, true);
            }
            state.set(PresenceLifecycle::Exiting);
            cx.tree_mut().add_presence_exit(PresenceExit {
                fragment: id,
                current: Rc::clone(current),
                mounted_owner: Rc::clone(mounted_owner),
                state: Rc::clone(state),
                desired: Rc::clone(desired),
                warmup: true,
                visible: None,
            });
        }
        PresenceLifecycle::Exiting => {
            if !wanted {
                return;
            }
            // Re-entry during the exit: cancel the removal and keep the
            // current subtree.
            cx.tree_mut().remove_presence_exit(id);
            if let Some(child) = current.borrow().as_ref().copied() {
                cx.tree_mut().set_subtree_exiting(child, false);
            }
            state.set(PresenceLifecycle::Open);
        }
    }
}

/// Keeps a permanently mounted child visible until its exit animations finish.
///
/// [`Presence`] removes its child after the exit. Lists whose items must stay
/// registered while closed use `ExitVisibility` instead: the child is mounted
/// once, and `visible` follows `when`, except that it turns false only after
/// the last finite animation in the subtree ended. The caller hides the child
/// while both `when` and `visible` are false.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::signal;
/// use rui_core::tree::UiTree;
/// use rui_core::view::{ExitVisibility, div};
///
/// let open = signal(true);
/// let visible = signal(true);
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(ExitVisibility::new(open, visible, div()));
/// assert_eq!(tree.node(root).unwrap().children().len(), 1);
/// ```
pub struct ExitVisibility {
    when: Prop<bool>,
    visible: Signal<bool>,
    child: AnyView,
}

impl fmt::Debug for ExitVisibility {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ExitVisibility(..)")
    }
}

impl ExitVisibility {
    /// Mounts `child` and keeps `visible` in step with `when`.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_core::view::{ExitVisibility, text};
    ///
    /// let open = signal(false);
    /// let _view = ExitVisibility::new(open, signal(false), text("list"));
    /// ```
    pub fn new<M>(when: impl IntoProp<bool, M>, visible: Signal<bool>, child: impl View) -> Self {
        Self {
            when: when.into_prop(),
            visible,
            child: AnyView::new(child),
        }
    }
}

impl View for ExitVisibility {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let Self {
            when,
            visible,
            child,
        } = self;
        let id = cx.create_node(NodeKind::Fragment);
        let owner = cx.child_owner(id);
        let child = cx.in_owner(owner.clone(), |cx| untrack(|| child.mount(cx)));
        cx.set_children(id, &[child]);

        let initial = untrack(|| when.get());
        visible.set(initial);
        let desired = Rc::new(Cell::new(initial));
        let state = Rc::new(Cell::new(if initial {
            PresenceLifecycle::Open
        } else {
            PresenceLifecycle::Closed
        }));
        let first = Cell::new(true);
        let handle = cx.handle();
        let effect_handle = cx.in_owner(owner, |_cx| {
            effect(move || {
                let wanted = when.get();
                desired.set(wanted);
                if first.replace(false) {
                    return;
                }
                if wanted {
                    visible.set(true);
                }
                let desired = Rc::clone(&desired);
                let state = Rc::clone(&state);
                handle.queue_child_update(
                    id,
                    Box::new(move |cx| {
                        let tree = cx.tree_mut();
                        if tree.node(id).is_none() {
                            return;
                        }
                        match (state.get(), desired.get()) {
                            (PresenceLifecycle::Open, false) => {
                                tree.set_subtree_exiting(child, true);
                                state.set(PresenceLifecycle::Exiting);
                                tree.add_presence_exit(PresenceExit {
                                    fragment: id,
                                    current: Rc::new(RefCell::new(Some(child))),
                                    mounted_owner: Rc::new(RefCell::new(None)),
                                    state: Rc::clone(&state),
                                    desired: Rc::clone(&desired),
                                    warmup: true,
                                    visible: Some(visible),
                                });
                            }
                            (PresenceLifecycle::Exiting | PresenceLifecycle::Closed, true) => {
                                tree.remove_presence_exit(id);
                                tree.set_subtree_exiting(child, false);
                                state.set(PresenceLifecycle::Open);
                            }
                            _ => {}
                        }
                    }),
                );
            })
        });
        cx.add_effect(id, effect_handle);
        id
    }
}

enum BuilderKind {
    Div,
    RichText,
    Text(Prop<String>),
    Image {
        src: Prop<ImageSrc>,
        alt: Prop<String>,
    },
    Svg(Prop<String>),
    Canvas(CanvasDraw),
    Surface(Prop<SurfaceId>),
}

/// Builder for div, text, image, SVG, and canvas elements.
///
/// `Element` is the builder under the `view!` macro. Builder calls are chainable and
/// consume the element, so the resulting value can be passed directly to
/// [`crate::tree::UiTree::mount_view`].
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::{div, text};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(
///     div()
///         .class(rui_style::Class::EMPTY)
///         .attr("data-state", "open")
///         .child(text("Hello")),
/// );
/// assert_eq!(tree.node(root).unwrap().children().len(), 1);
/// ```
pub struct Element {
    kind: BuilderKind,
    classes: Vec<ClassBinding>,
    inline_style: InlineStyle,
    attributes: Vec<AttributeBinding>,
    handlers: Vec<(Event, EventHandler)>,
    capture_handlers: Vec<(Event, EventHandler)>,
    role: Option<AccessRole>,
    role_fallback: Option<AccessRole>,
    label: Option<Prop<String>>,
    test_id: Option<String>,
    layout_id: Option<String>,
    children: Vec<AnyView>,
    node_ref: Option<NodeRef>,
    source_location: Option<SourceLocation>,
}

impl fmt::Debug for Element {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Element")
            .field("classes", &self.classes.len())
            .field("attributes", &self.attributes.len())
            .field("children", &self.children.len())
            .finish()
    }
}

/// Creates a `div` element builder.
///
/// ```rust
/// use rui_core::view::div;
///
/// let element = div();
/// let _ = element;
/// ```
pub fn div() -> Element {
    Element::new(BuilderKind::Div)
}

/// Creates a rich text paragraph builder whose inline children are measured and
/// painted as one paragraph.
///
/// Text nodes and element nodes added as children keep their classes, roles,
/// labels, handlers, `node_ref`, `tabindex` and reactive structure, but do not
/// receive layout boxes of their own. Inline backgrounds, radii, horizontal
/// padding, borders and focus rings paint per line fragment; hit testing uses
/// line fragments while `bounds()` and `scroll_into_view()` use their union.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::{rich_text, text};
/// use rui_style::Class;
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(
///     rich_text()
///         .child(text("Hello "))
///         .child(text("world").class(Class::EMPTY)),
/// );
/// assert_eq!(tree.node(root).unwrap().children().len(), 2);
/// ```
pub fn rich_text() -> Element {
    Element::new(BuilderKind::RichText)
}

/// Creates a text element builder that accepts static text, strings, signals, memos,
/// or closures through [`Prop<String>`].
///
/// ```rust
/// use rui_core::reactive::signal;
/// use rui_core::view::text;
///
/// let _static = text("Hello");
/// let _dynamic = text(signal(String::from("Hello")));
/// ```
pub fn text<M>(content: impl IntoProp<String, M>) -> Element {
    Element::new(BuilderKind::Text(content.into_prop()))
}

/// Creates an image element builder.
///
/// `src` accepts a file path or inline SVG string, pre-decoded RGBA pixels
/// (`Image` or `Arc<Image>`), or encoded image bytes (`Arc<[u8]>`) through
/// [`ImageSrc`]. String properties, signals, memos, and closures keep working.
///
/// ```rust
/// use std::sync::Arc;
/// use rui_core::scene::Image;
/// use rui_core::view::img;
///
/// let _image = img("logo.svg", "Logo");
/// let _rgba = img(Image::new(1, 1, vec![255; 4]), "Pixel");
/// let _shared = img(Arc::new(Image::new(1, 1, vec![255; 4])), "Shared");
/// let _bytes = img(Arc::<[u8]>::from(vec![0_u8; 4]), "Bytes");
/// ```
pub fn img<SM, AM>(src: impl IntoProp<ImageSrc, SM>, alt: impl IntoProp<String, AM>) -> Element {
    Element::new(BuilderKind::Image {
        src: src.into_prop(),
        alt: alt.into_prop(),
    })
}

/// Creates an SVG element builder from markup.
///
/// ```rust
/// use rui_core::view::svg;
///
/// let _icon = svg("<svg viewBox=\"0 0 16 16\"></svg>");
/// ```
pub fn svg<M>(markup: impl IntoProp<String, M>) -> Element {
    Element::new(BuilderKind::Svg(markup.into_prop()))
}

/// Creates a canvas element builder from a draw closure.
///
/// The frame pipeline invokes the closure after layout with the content size
/// and turns the recorded commands into path and glyph run scene items.
///
/// ```rust
/// use rui_core::canvas::{CanvasContext, CanvasDraw};
/// use rui_core::view::canvas;
///
/// let _element = canvas(CanvasDraw::new(|ctx: &mut CanvasContext, size| {
///     let _ = (ctx, size);
/// }));
/// ```
pub fn canvas(draw: CanvasDraw) -> Element {
    Element::new(BuilderKind::Canvas(draw))
}

/// Creates a surface element builder displaying an external GPU texture.
///
/// The frame pipeline emits a surface scene item for the element's content
/// box; the renderer draws the texture registered under `id` or painted by a
/// registered surface paint function.
///
/// ```rust
/// use rui_core::scene::SurfaceId;
/// use rui_core::view::surface;
///
/// let _element = surface(SurfaceId(1));
/// ```
pub fn surface<M>(id: impl IntoProp<SurfaceId, M>) -> Element {
    Element::new(BuilderKind::Surface(id.into_prop()))
}

impl Element {
    fn new(kind: BuilderKind) -> Self {
        Self {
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
            children: Vec::new(),
            node_ref: None,
            source_location: None,
        }
    }

    /// Appends a class binding evaluated on read.
    ///
    /// Accepts a plain `Class`, a signal or memo of `Class`, a [`Prop`], or a
    /// closure returning `Class` through [`IntoProp`].
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_core::view::div;
    /// use rui_style::Class;
    ///
    /// let _element = div().class(Class::EMPTY);
    /// let class = signal(Class::EMPTY);
    /// let _reactive = div().class(class);
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.classes.push(ClassBinding::always(class.into_prop()));
        self
    }

    /// Appends a class while the condition property evaluates to true.
    ///
    /// The condition is stored as a [`Prop<bool>`] and re-evaluated whenever the
    /// node's classes are read, so toggling a signal updates the element.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_core::view::div;
    /// use rui_style::Class;
    ///
    /// let active = signal(true);
    /// let _element = div().class_if(active, Class::EMPTY);
    /// ```
    pub fn class_if<CM, KM>(
        mut self,
        condition: impl IntoProp<bool, CM>,
        class: impl IntoProp<Class, KM>,
    ) -> Self {
        self.classes.push(ClassBinding {
            class: class.into_prop(),
            condition: Some(condition.into_prop()),
        });
        self
    }

    /// Appends inline style declarations using a builder closure.
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_style::px;
    ///
    /// let _element = div().style(|style| style.padding_x(px(13.0)));
    /// ```
    pub fn style(mut self, build: impl FnOnce(InlineStyle) -> InlineStyle) -> Self {
        self.inline_style = build(self.inline_style);
        self
    }

    /// Sets a reactive attribute, replacing an existing binding with the same key.
    ///
    /// Accepts `&'static str`, `String`, or `bool` values (with `false` removing the
    /// attribute), as well as signals, memos, and closures through [`IntoProp`].
    /// A resolved `None` removes the attribute from the node.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_core::view::div;
    ///
    /// let state = signal(String::from("open"));
    /// let _element = div().attr("data-state", state);
    /// let _toggled = div().attr("disabled", false);
    /// ```
    pub fn attr<M>(
        mut self,
        name: impl Into<Cow<'static, str>>,
        value: impl IntoProp<Option<String>, M>,
    ) -> Self {
        let name = name.into();
        self.attributes.retain(|binding| binding.name != name);
        self.attributes
            .push(AttributeBinding::new(name, value.into_prop()));
        self
    }

    /// Sets the accessibility role.
    ///
    /// ```rust
    /// use rui_core::access::AccessRole;
    /// use rui_core::view::div;
    ///
    /// let _element = div().role(AccessRole::Button);
    /// ```
    pub fn role(mut self, role: AccessRole) -> Self {
        self.role = Some(role);
        self
    }

    /// Sets the accessibility role used when no explicit role resolves.
    ///
    /// `view!` emits this for the implicit tag role when the element carries a
    /// `role` attribute: a dynamic value that names a known role wins, and any
    /// other value falls back to the tag role.
    ///
    /// ```rust
    /// use rui_core::access::AccessRole;
    /// use rui_core::view::div;
    ///
    /// let _element = div().role_fallback(AccessRole::Button);
    /// ```
    pub fn role_fallback(mut self, role: AccessRole) -> Self {
        self.role_fallback = Some(role);
        self
    }

    /// Sets the accessible label binding evaluated on read.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_core::view::div;
    ///
    /// let _element = div().label("Close dialog");
    /// let dynamic = signal(String::from("Open"));
    /// let _reactive = div().label(dynamic);
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Sets the test identifier used by inspection and tests.
    ///
    /// ```rust
    /// use rui_core::view::div;
    ///
    /// let _element = div().test_id("submit");
    /// ```
    pub fn test_id(mut self, id: impl Into<String>) -> Self {
        self.test_id = Some(id.into());
        self
    }

    /// Sets the shared-element identifier used by layout motion.
    ///
    /// When a node with this identifier unmounts in one place and another
    /// node with the same identifier mounts in the same frame, the arriving
    /// node flies from the old bounds to its new bounds when it carries the
    /// `transition-layout` class, which supplies the timing.
    ///
    /// ```rust
    /// use rui_core::view::div;
    ///
    /// let _element = div().layout_id("cover");
    /// ```
    pub fn layout_id(mut self, id: impl Into<String>) -> Self {
        self.layout_id = Some(id.into());
        self
    }

    /// Registers a handler for a semantic event.
    ///
    /// ```rust
    /// use rui_core::events::Event;
    /// use rui_core::view::div;
    ///
    /// let _element = div().on(Event::Click, |cx| {
    ///     cx.stop_propagation();
    /// });
    /// ```
    pub fn on<F>(mut self, event: Event, handler: F) -> Self
    where
        F: for<'a, 'b> FnMut(&'a mut EventCtx<'b>) + 'static,
    {
        let handler: EventHandler = Box::new(handler);
        self.handlers.push((event, handler));
        self
    }

    /// Registers a capture-phase handler that runs top-down before bubble handlers.
    ///
    /// Capture handlers run from the root towards the event target; bubble handlers
    /// registered with [`Element::on`] run from the target back to the root.
    ///
    /// ```rust
    /// use rui_core::events::Event;
    /// use rui_core::view::div;
    ///
    /// let _element = div().on_capture(Event::Click, |cx| {
    ///     cx.stop_propagation();
    /// });
    /// ```
    pub fn on_capture<F>(mut self, event: Event, handler: F) -> Self
    where
        F: for<'a, 'b> FnMut(&'a mut EventCtx<'b>) + 'static,
    {
        let handler: EventHandler = Box::new(handler);
        self.capture_handlers.push((event, handler));
        self
    }

    /// Appends a child view.
    ///
    /// ```rust
    /// use rui_core::view::{div, text};
    ///
    /// let _element = div().child(text("child"));
    /// ```
    pub fn child(mut self, child: impl View) -> Self {
        self.children.push(AnyView::new(child));
        self
    }

    /// Appends several child views.
    ///
    /// ```rust
    /// use rui_core::view::{div, text};
    ///
    /// let _element = div().children([text("a"), text("b")]);
    /// ```
    pub fn children<V: View>(mut self, children: impl IntoIterator<Item = V>) -> Self {
        for child in children {
            self.children.push(AnyView::new(child));
        }
        self
    }

    /// Attaches a node reference that is bound during mount.
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{div, NodeRef};
    ///
    /// let handle = NodeRef::new();
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div().node_ref(handle.clone()));
    /// assert_eq!(handle.id(), Some(root));
    /// ```
    pub fn node_ref(mut self, node_ref: NodeRef) -> Self {
        self.node_ref = Some(node_ref);
        self
    }

    /// Attaches the macro-provided source location.
    ///
    /// ```rust
    /// use rui_core::view::{div, SourceLocation};
    ///
    /// let _element = div().source_location(SourceLocation::new("src/main.rs", 1, 1));
    /// ```
    pub fn source_location(mut self, location: SourceLocation) -> Self {
        self.source_location = Some(location);
        self
    }
}

impl View for Element {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let kind = match self.kind {
            BuilderKind::Div => NodeKind::Element {
                tag: Cow::Borrowed("div"),
            },
            BuilderKind::RichText => NodeKind::RichText,
            BuilderKind::Text(content) => NodeKind::Text { content },
            BuilderKind::Image { src, alt } => NodeKind::Image { src, alt },
            BuilderKind::Svg(markup) => NodeKind::Svg { markup },
            BuilderKind::Canvas(draw) => NodeKind::Canvas(draw),
            BuilderKind::Surface(id) => NodeKind::Surface(id),
        };
        let id = cx.create_node(kind);
        if let Some(node) = cx.tree_mut().node_mut(id) {
            node.classes = self.classes;
            node.inline_style = self.inline_style;
            node.attributes = self.attributes;
            node.handlers = self.handlers;
            node.capture_handlers = self.capture_handlers;
            node.role = self.role;
            node.role_fallback = self.role_fallback;
            node.label = self.label;
            node.test_id = self.test_id;
            node.layout_id = self.layout_id;
            node.source_location = self.source_location;
        }
        cx.tree_mut().sync_motion_node(id);
        if let Some(node_ref) = &self.node_ref {
            cx.bind_node_ref(id, node_ref);
        }
        if self.source_location.is_some() {
            cx.tree_mut().apply_hot_mount_overrides(id);
        }
        let child_ids: Vec<NodeId> = self
            .children
            .into_iter()
            .map(|child| untrack(|| child.mount(cx)))
            .collect();
        cx.set_children(id, &child_ids);
        if self.source_location.is_some() {
            cx.tree_mut().apply_hot_mount_child_overrides(id);
        }
        cx.bind_reactive(id);
        id
    }
}

/// Patch applied to the first element-like node when a primitive uses `as_child`.
///
/// # Example
///
/// ```rust
/// use rui_core::access::AccessRole;
/// use rui_core::view::ElementPatch;
///
/// let patch = ElementPatch::new()
///     .class(rui_style::Class::EMPTY)
///     .attr("data-state", "closed")
///     .role(AccessRole::Button);
/// let _ = patch;
/// ```
#[derive(Default)]
pub struct ElementPatch {
    pub(crate) classes: Vec<ClassBinding>,
    pub(crate) inline_style: InlineStyle,
    pub(crate) attributes: Vec<AttributeBinding>,
    pub(crate) handlers: Vec<(Event, EventHandler)>,
    pub(crate) capture_handlers: Vec<(Event, EventHandler)>,
    pub(crate) role: Option<AccessRole>,
    pub(crate) label: Option<Prop<String>>,
    pub(crate) test_id: Option<String>,
    pub(crate) layout_id: Option<String>,
    pub(crate) source_location: Option<SourceLocation>,
    pub(crate) node_ref: Option<NodeRef>,
}

impl fmt::Debug for ElementPatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ElementPatch")
            .field("classes", &self.classes.len())
            .field("attributes", &self.attributes.len())
            .field("role", &self.role)
            .finish()
    }
}

impl ElementPatch {
    /// Creates an empty patch.
    ///
    /// ```rust
    /// use rui_core::view::ElementPatch;
    ///
    /// let _patch = ElementPatch::new();
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a reactive class binding to the patched element.
    ///
    /// ```rust
    /// use rui_core::view::ElementPatch;
    /// use rui_style::Class;
    ///
    /// let _patch = ElementPatch::new().class(Class::EMPTY);
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.classes.push(ClassBinding::always(class.into_prop()));
        self
    }

    /// Adds a class while the condition property evaluates to true.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_core::view::ElementPatch;
    /// use rui_style::Class;
    ///
    /// let active = signal(false);
    /// let _patch = ElementPatch::new().class_if(active, Class::EMPTY);
    /// ```
    pub fn class_if<CM, KM>(
        mut self,
        condition: impl IntoProp<bool, CM>,
        class: impl IntoProp<Class, KM>,
    ) -> Self {
        self.classes.push(ClassBinding {
            class: class.into_prop(),
            condition: Some(condition.into_prop()),
        });
        self
    }

    /// Sets a reactive attribute on the patched element.
    ///
    /// ```rust
    /// use rui_core::view::ElementPatch;
    ///
    /// let _patch = ElementPatch::new().attr("data-disabled", "true");
    /// ```
    pub fn attr<M>(
        mut self,
        name: impl Into<Cow<'static, str>>,
        value: impl IntoProp<Option<String>, M>,
    ) -> Self {
        let name = name.into();
        self.attributes.retain(|binding| binding.name != name);
        self.attributes
            .push(AttributeBinding::new(name, value.into_prop()));
        self
    }

    /// Registers an event handler on the patched element.
    ///
    /// ```rust
    /// use rui_core::events::Event;
    /// use rui_core::view::ElementPatch;
    ///
    /// let _patch = ElementPatch::new().on(Event::Press, |_cx| {});
    /// ```
    pub fn on<F>(mut self, event: Event, handler: F) -> Self
    where
        F: for<'a, 'b> FnMut(&'a mut EventCtx<'b>) + 'static,
    {
        let handler: EventHandler = Box::new(handler);
        self.handlers.push((event, handler));
        self
    }

    /// Registers a capture-phase handler on the patched element.
    ///
    /// ```rust
    /// use rui_core::events::Event;
    /// use rui_core::view::ElementPatch;
    ///
    /// let _patch = ElementPatch::new().on_capture(Event::Click, |_cx| {});
    /// ```
    pub fn on_capture<F>(mut self, event: Event, handler: F) -> Self
    where
        F: for<'a, 'b> FnMut(&'a mut EventCtx<'b>) + 'static,
    {
        let handler: EventHandler = Box::new(handler);
        self.capture_handlers.push((event, handler));
        self
    }

    /// Sets the accessibility role on the patched element.
    ///
    /// ```rust
    /// use rui_core::access::AccessRole;
    /// use rui_core::view::ElementPatch;
    ///
    /// let _patch = ElementPatch::new().role(AccessRole::Dialog);
    /// ```
    pub fn role(mut self, role: AccessRole) -> Self {
        self.role = Some(role);
        self
    }

    /// Sets the accessible label binding on the patched element.
    ///
    /// ```rust
    /// use rui_core::view::ElementPatch;
    ///
    /// let _patch = ElementPatch::new().label("Open");
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Sets the test identifier on the patched element.
    ///
    /// ```rust
    /// use rui_core::view::ElementPatch;
    ///
    /// let _patch = ElementPatch::new().test_id("dialog-trigger");
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Sets the shared-element identifier on the patched element.
    ///
    /// See [`Element::layout_id`] for the flight behavior.
    ///
    /// ```rust
    /// use rui_core::view::ElementPatch;
    ///
    /// let _patch = ElementPatch::new().layout_id("cover");
    /// ```
    pub fn layout_id(mut self, layout_id: impl Into<String>) -> Self {
        self.layout_id = Some(layout_id.into());
        self
    }

    /// Attaches a source location to the patched element.
    ///
    /// ```rust
    /// use rui_core::view::{ElementPatch, SourceLocation};
    ///
    /// let _patch = ElementPatch::new().source_location(SourceLocation::new("x.rs", 1, 1));
    /// ```
    pub fn source_location(mut self, location: SourceLocation) -> Self {
        self.source_location = Some(location);
        self
    }

    /// Binds a node reference to the patched element.
    ///
    /// ```rust
    /// use rui_core::view::{ElementPatch, NodeRef};
    ///
    /// let _patch = ElementPatch::new().node_ref(NodeRef::new());
    /// ```
    pub fn node_ref(mut self, node_ref: NodeRef) -> Self {
        self.node_ref = Some(node_ref);
        self
    }
}
