//! Tooltip primitive: role `tooltip` with a shared open delay.
//!
//! - Parts: [`Provider`](crate::tooltip::Provider) (shared delay),
//!   [`Root`](crate::tooltip::Root) (state),
//!   [`Trigger`](crate::tooltip::Trigger), and
//!   [`Content`](crate::tooltip::Content)
//! - Keyboard: opens immediately when the trigger receives keyboard focus,
//!   Escape closes, and the trigger points at the content through
//!   `aria-describedby`
//! - Pointer: opens after the configured delay on hover; leaving closes
//!   immediately, also when the trigger moves away from a resting pointer, and
//!   pressing the trigger closes it and keeps it closed
//!   until the pointer leaves and returns
//! - Shared delay: after one tooltip closes, another tooltip in the same
//!   provider opens without delay for the length of the skip window
//! - Placement: anchored at the trigger through [`Popper`](crate::popper::Popper)
//! - State: controlled via `open` or uncontrolled via `default_open`;
//!   `data-state` is `open` or `closed`
//!
//! Timers run on the tree clock, so tests and applications can drive them with
//! explicit frame timestamps. The content never takes focus.
//!
//! # Example
//!
//! ```rust
//! use std::time::Duration;
//!
//! use rui_core::tree::UiTree;
//! use rui_core::view::{Children, text};
//! use rui_primitives::tooltip::{
//!     Content, ContentProps, Provider, ProviderProps, Root, RootProps, Trigger, TriggerProps,
//! };
//!
//! let view = Provider(
//!     ProviderProps::builder()
//!         .delay(Duration::from_millis(400))
//!         .children(
//!             Children::new().child(Root(
//!                 RootProps::builder()
//!                     .children(
//!                         Children::new()
//!                             .child(Trigger(
//!                                 TriggerProps::builder()
//!                                     .label("Help")
//!                                     .children(Children::new().child(text("Help")))
//!                                     .build(),
//!                             ))
//!                             .child(Content(
//!                                 ContentProps::builder()
//!                                     .content(|| {
//!                                         Children::new().child(text("Opens the help panel"))
//!                                     })
//!                                     .build(),
//!                             )),
//!                     )
//!                     .build(),
//!             )),
//!         )
//!         .build(),
//! );
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(view);
//! assert!(tree.node(root).is_some());
//! ```

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use rui_core::access::AccessRole;
use rui_core::events::{Event, EventCtx, InputEvent, TimerId};
use rui_core::overlay::DismissReason;
use rui_core::reactive::{
    Callback, IntoCallback, IntoProp, Prop, on_cleanup, provide_context, use_context,
};
use rui_core::tree::{BuildCx, NodeId, TreeHandle};
use rui_core::view::{AnyView, Children, NodeRef, Presence, SourceLocation, View, component};
use rui_style::Class;

use crate::popper::{Arrow, ArrowProps, Popper, PopperProps, PositionOptions};

pub use crate::popper::{Align, Side};
use crate::shared::{PartRoot, controllable};

/// Default delay before a hover tooltip opens.
pub const DEFAULT_DELAY: Duration = Duration::from_millis(700);

/// Default window after a close in which the next tooltip opens immediately.
pub const DEFAULT_SKIP_DELAY: Duration = Duration::from_millis(300);

/// Delay configuration shared by a group of tooltips.
#[derive(Clone)]
struct ProviderState {
    delay: Duration,
    skip_delay: Duration,
    last_closed: Rc<Cell<Option<std::time::Instant>>>,
}

impl Default for ProviderState {
    fn default() -> Self {
        Self {
            delay: DEFAULT_DELAY,
            skip_delay: DEFAULT_SKIP_DELAY,
            last_closed: Rc::new(Cell::new(None)),
        }
    }
}

/// State a tooltip root provides to its parts.
#[derive(Clone)]
struct Context {
    open: Prop<bool>,
    set_open: Rc<dyn Fn(bool)>,
    provider: ProviderState,
    trigger: NodeRef,
    prefix: String,
    pending: Rc<Cell<Option<TimerId>>>,
    /// Tree handle captured at mount, so the trigger cleanup can cancel a
    /// pending open timer.
    tree: Rc<RefCell<Option<TreeHandle>>>,
}

impl Context {
    /// Reads the context and panics with the part name when the part is used
    /// outside its root.
    fn require(part: &'static str) -> Self {
        use_context::<Self>().unwrap_or_else(|| panic!("{part} must be placed inside Tooltip.Root"))
    }
}

/// Allocates a unique id prefix per root for aria linkage.
fn next_id_prefix() -> String {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    format!("tooltip-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed))
}

/// Requests the open state now or after the provider delay.
fn request_open(
    open: &Prop<bool>,
    set_open: &Rc<dyn Fn(bool)>,
    provider: &ProviderState,
    pending: &Rc<Cell<Option<TimerId>>>,
    immediate: bool,
    cx: &mut EventCtx<'_>,
) {
    if open.get() || pending.get().is_some() {
        return;
    }
    let now = cx.now();
    let in_skip_window = provider
        .last_closed
        .get()
        .is_some_and(|closed| now.saturating_duration_since(closed) <= provider.skip_delay);
    if immediate || in_skip_window {
        set_open(true);
        return;
    }
    let deadline = now + provider.delay;
    let set_open = Rc::clone(set_open);
    let pending_for_timer = Rc::clone(pending);
    let id = cx.schedule_at(deadline, move || {
        pending_for_timer.set(None);
        set_open(true);
    });
    pending.set(Some(id));
}

/// Cancels a pending open and closes an open tooltip.
fn close_now(
    set_open: &Rc<dyn Fn(bool)>,
    provider: &ProviderState,
    pending: &Rc<Cell<Option<TimerId>>>,
    open: &Prop<bool>,
    cx: &mut EventCtx<'_>,
) {
    if let Some(id) = pending.take() {
        cx.cancel_timer(id);
    }
    if open.get() {
        provider.last_closed.set(Some(cx.now()));
        set_open(false);
    }
}

/// Cancels a pending open when the trigger unmounts, so the timer callback
/// never writes the disposed open signal of a removed tooltip.
fn cancel_pending_on_cleanup(context: &Context) {
    let Some(handle) = context.tree.borrow().clone() else {
        return;
    };
    if let Some(timer) = context.pending.take() {
        handle.cancel_timer(timer);
    }
}

/// Captures the tree handle at mount into `tree`, so the cleanup of a part
/// can cancel timers that are still pending when the part unmounts.
struct CaptureHandle<V> {
    child: V,
    tree: Rc<RefCell<Option<TreeHandle>>>,
}

impl<V: View> View for CaptureHandle<V> {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let id = self.child.mount(cx);
        *self.tree.borrow_mut() = Some(cx.handle());
        id
    }
}

/// Props for [`Provider`].
///
/// # Example
///
/// ```rust
/// use std::time::Duration;
///
/// use rui_primitives::tooltip::ProviderProps;
///
/// let _props = ProviderProps::builder()
///     .delay(Duration::from_millis(400))
///     .build();
/// ```
pub struct ProviderProps {
    pub(crate) delay: Duration,
    pub(crate) skip_delay: Duration,
    pub(crate) children: Children,
}

/// Builder for [`ProviderProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::tooltip::ProviderProps;
///
/// let _builder = ProviderProps::builder();
/// ```
#[derive(Default)]
pub struct ProviderPropsBuilder {
    delay: Option<Duration>,
    skip_delay: Option<Duration>,
    children: Option<Children>,
}

impl ProviderProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::tooltip::ProviderProps;
    ///
    /// let _props = ProviderProps::builder().build();
    /// ```
    pub fn builder() -> ProviderPropsBuilder {
        ProviderPropsBuilder::default()
    }
}

impl ProviderPropsBuilder {
    /// Sets the hover delay before a tooltip opens.
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::time::Duration;
    ///
    /// use rui_primitives::tooltip::ProviderProps;
    ///
    /// let _props = ProviderProps::builder()
    ///     .delay(Duration::from_millis(400))
    ///     .build();
    /// ```
    pub fn delay(mut self, delay: Duration) -> Self {
        self.delay = Some(delay);
        self
    }

    /// Sets the window after a close in which the next tooltip opens without
    /// delay.
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::time::Duration;
    ///
    /// use rui_primitives::tooltip::ProviderProps;
    ///
    /// let _props = ProviderProps::builder()
    ///     .skip_delay(Duration::from_millis(200))
    ///     .build();
    /// ```
    pub fn skip_delay(mut self, skip_delay: Duration) -> Self {
        self.skip_delay = Some(skip_delay);
        self
    }

    /// Sets the children of the provider.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::tooltip::ProviderProps;
    ///
    /// let _props = ProviderProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Builds the props with the documented defaults.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::tooltip::ProviderProps;
    ///
    /// let _props = ProviderProps::builder().build();
    /// ```
    pub fn build(self) -> ProviderProps {
        ProviderProps {
            delay: self.delay.unwrap_or(DEFAULT_DELAY),
            skip_delay: self.skip_delay.unwrap_or(DEFAULT_SKIP_DELAY),
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Shares one delay and skip window across the tooltips it contains.
///
/// Tooltips without a provider use the defaults.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::tooltip::{Provider, ProviderProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Provider(
///     ProviderProps::builder().children(Children::new()).build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Provider(props: ProviderProps) -> impl View {
    component(
        "Tooltip.Provider",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            provide_context(ProviderState {
                delay: props.delay,
                skip_delay: props.skip_delay,
                last_closed: Rc::new(Cell::new(None)),
            });
            props.children
        },
    )
}

/// Props for [`Root`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::tooltip::RootProps;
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
/// use rui_primitives::tooltip::RootProps;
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
    /// use rui_primitives::tooltip::RootProps;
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
    /// use rui_primitives::tooltip::RootProps;
    ///
    /// let open = signal(false);
    /// let _props = RootProps::builder().open(open).build();
    /// ```
    pub fn open<M>(mut self, open: impl IntoProp<bool, M>) -> Self {
        self.open = Some(open.into_prop());
        self
    }

    /// Sets the initial state of an uncontrolled tooltip.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::tooltip::RootProps;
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
    /// use rui_primitives::tooltip::RootProps;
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
    /// use rui_primitives::tooltip::RootProps;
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
    /// use rui_primitives::tooltip::RootProps;
    ///
    /// let _props = RootProps::builder().test_id("tooltip").build();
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
    /// use rui_primitives::tooltip::RootProps;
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
    /// use rui_primitives::tooltip::RootProps;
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
    /// use rui_primitives::tooltip::RootProps;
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

/// Renders the tooltip root and provides the context its parts read.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::tooltip::{Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(RootProps::builder().default_open(true).build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Root(props: RootProps) -> impl View {
    component(
        "Tooltip.Root",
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
            let provider = use_context::<ProviderState>().unwrap_or_default();
            let control = controllable(open, default_open, on_open_change);
            let context = Context {
                open: control.read.clone(),
                set_open: Rc::clone(&control.write),
                provider,
                trigger: NodeRef::new(),
                prefix: next_id_prefix(),
                pending: Rc::new(Cell::new(None)),
                tree: Rc::new(RefCell::new(None)),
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
            provide_context(context.clone());
            on_cleanup({
                let context = context.clone();
                move || cancel_pending_on_cleanup(&context)
            });
            CaptureHandle {
                child: PartRoot::new(as_child)
                    .class(class)
                    .test_id(test_id)
                    .attr("data-state", state)
                    .finish(children),
                tree: Rc::clone(&context.tree),
            }
        },
    )
}

/// Props for [`Trigger`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::tooltip::TriggerProps;
///
/// let _props = TriggerProps::builder().label("Help").build();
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
/// use rui_primitives::tooltip::TriggerProps;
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
    /// use rui_primitives::tooltip::TriggerProps;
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
    /// use rui_primitives::tooltip::TriggerProps;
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
    /// use rui_primitives::tooltip::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().label("Help").build();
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
    /// use rui_primitives::tooltip::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().test_id("help").build();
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
    /// use rui_primitives::tooltip::TriggerProps;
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
    /// use rui_primitives::tooltip::TriggerProps;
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
    /// use rui_primitives::tooltip::TriggerProps;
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

/// Renders the trigger; hover opens after the delay, keyboard focus
/// immediately, a pointer press closes the tooltip and suppresses reopening
/// until the pointer leaves and returns, and `aria-describedby` points at the
/// open content.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::tooltip::{Root, RootProps, Trigger, TriggerProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .children(Children::new().child(Trigger(
///             TriggerProps::builder().label("Help").build(),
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
        "Tooltip.Trigger",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = Context::require("Tooltip.Trigger");
            on_cleanup({
                let context = context.clone();
                move || cancel_pending_on_cleanup(&context)
            });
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
            let described_by = {
                let open = context.open.clone();
                let id = format!("{}-content", context.prefix);
                move || if open.get() { Some(id.clone()) } else { None }
            };
            let node_ref = context.trigger.clone();
            // A pointer press on the trigger closes the tooltip and suppresses
            // reopening until the pointer leaves and returns.
            let suppressed = Rc::new(Cell::new(false));
            PartRoot::new(as_child)
                .class(class)
                .role(Some(AccessRole::Button))
                .label(label)
                .test_id(test_id)
                .attr("data-state", state)
                .attr("aria-describedby", described_by)
                .node_ref(node_ref)
                .on(Event::PointerEnter, {
                    let context = context.clone();
                    let suppressed = Rc::clone(&suppressed);
                    move |cx| {
                        // The tree re-runs the hover hit test after a frame and
                        // dispatches a synthetic enter; only a real pointer
                        // moving in counts as hover.
                        if !matches!(cx.input(), InputEvent::Pointer(_)) || suppressed.get() {
                            return;
                        }
                        request_open(
                            &context.open,
                            &context.set_open,
                            &context.provider,
                            &context.pending,
                            false,
                            cx,
                        );
                    }
                })
                .on(Event::PointerLeave, {
                    let context = context.clone();
                    let suppressed = Rc::clone(&suppressed);
                    move |cx| {
                        // Unlike an enter, a synthetic leave counts: when the
                        // trigger scrolls or moves away from a resting pointer,
                        // no pointer leave follows later.
                        suppressed.set(false);
                        close_now(
                            &context.set_open,
                            &context.provider,
                            &context.pending,
                            &context.open,
                            cx,
                        );
                    }
                })
                .on(Event::Press, {
                    let context = context.clone();
                    let suppressed = Rc::clone(&suppressed);
                    move |cx| {
                        if !matches!(cx.input(), InputEvent::Pointer(_)) {
                            return;
                        }
                        suppressed.set(true);
                        close_now(
                            &context.set_open,
                            &context.provider,
                            &context.pending,
                            &context.open,
                            cx,
                        );
                    }
                })
                .on(Event::Focus, {
                    let context = context.clone();
                    move |cx| {
                        // Only keyboard and assistive technology focus open.
                        // Pointer focus does not, neither on the press nor when
                        // it is restored after an overlay closes or the window
                        // regains focus.
                        let opens = match cx.input() {
                            InputEvent::Pointer(_) => false,
                            InputEvent::Access(_) => true,
                            _ => context
                                .tree
                                .borrow()
                                .as_ref()
                                .is_some_and(TreeHandle::is_focus_visible),
                        };
                        if !opens {
                            return;
                        }
                        request_open(
                            &context.open,
                            &context.set_open,
                            &context.provider,
                            &context.pending,
                            true,
                            cx,
                        );
                    }
                })
                .on(Event::KeyDown, {
                    let context = context.clone();
                    move |cx| {
                        let InputEvent::Key(key) = cx.input() else {
                            return;
                        };
                        if cx.target() != cx.current_target()
                            || key.state != rui_core::events::KeyState::Pressed
                        {
                            return;
                        }
                        if matches!(
                            key.key,
                            rui_core::events::Key::Named(rui_core::events::NamedKey::Escape)
                        ) {
                            cx.prevent_default();
                            close_now(
                                &context.set_open,
                                &context.provider,
                                &context.pending,
                                &context.open,
                                cx,
                            );
                        }
                    }
                })
                .on(Event::Blur, {
                    let context = context.clone();
                    move |cx| {
                        close_now(
                            &context.set_open,
                            &context.provider,
                            &context.pending,
                            &context.open,
                            cx,
                        );
                    }
                })
                .finish(children)
        },
    )
}

/// Props for [`Content`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::tooltip::ContentProps;
///
/// let _props = ContentProps::builder().test_id("content").build();
/// ```
pub struct ContentProps {
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) content: Rc<dyn Fn() -> AnyView>,
    pub(crate) side: Side,
    pub(crate) align: Align,
    pub(crate) offset: f32,
    pub(crate) arrow: Option<ArrowProps>,
}

/// Builder for [`ContentProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::tooltip::ContentProps;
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
    arrow: Option<ArrowProps>,
}

impl ContentProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::tooltip::ContentProps;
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
    /// use rui_primitives::tooltip::ContentProps;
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
    /// use rui_primitives::tooltip::ContentProps;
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
    /// use rui_core::view::{Children, text};
    /// use rui_primitives::tooltip::ContentProps;
    ///
    /// let _props = ContentProps::builder()
    ///     .content(|| Children::new().child(text("Hint")))
    ///     .build();
    /// ```
    pub fn content<V: View>(mut self, content: impl Fn() -> V + 'static) -> Self {
        self.content = Some(Rc::new(move || AnyView::new(content())));
        self
    }

    /// Sets the preferred side of the anchor (default top).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::tooltip::{ContentProps, Side};
    ///
    /// let _props = ContentProps::builder().side(Side::Bottom).build();
    /// ```
    pub fn side(mut self, side: Side) -> Self {
        self.side = Some(side);
        self
    }

    /// Sets the alignment along the anchor edge (default center).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::tooltip::{Align, ContentProps};
    ///
    /// let _props = ContentProps::builder().align(Align::Start).build();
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
    /// use rui_primitives::tooltip::ContentProps;
    ///
    /// let _props = ContentProps::builder().offset(4.0).build();
    /// ```
    pub fn offset(mut self, offset: f32) -> Self {
        self.offset = Some(offset);
        self
    }

    /// Adds an arrow on the content edge that points at the trigger.
    ///
    /// The arrow reports the content edge it sits on as `data-side`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::popper::ArrowProps;
    /// use rui_primitives::tooltip::ContentProps;
    ///
    /// let _props = ContentProps::builder()
    ///     .arrow(ArrowProps::builder().build())
    ///     .build();
    /// ```
    pub fn arrow(mut self, arrow: ArrowProps) -> Self {
        self.arrow = Some(arrow);
        self
    }

    /// Builds the props.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::tooltip::ContentProps;
    ///
    /// let _props = ContentProps::builder().build();
    /// ```
    pub fn build(self) -> ContentProps {
        ContentProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            content: self.content.unwrap_or_else(|| Rc::new(|| AnyView::new(()))),
            side: self.side.unwrap_or(Side::Top),
            align: self.align.unwrap_or(Align::Center),
            offset: self.offset.unwrap_or(6.0),
            arrow: self.arrow,
        }
    }
}

/// Renders the content with role `tooltip`, anchored at the trigger.
///
/// The content never takes focus; Escape or a pointer press outside closes it.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::{Children, text};
/// use rui_primitives::tooltip::{Content, ContentProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .default_open(true)
///         .children(Children::new().child(Content(
///             ContentProps::builder()
///                 .content(|| Children::new().child(text("Hint")))
///                 .build(),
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
        arrow,
    } = props;
    component(
        "Tooltip.Content",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = Context::require("Tooltip.Content");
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
                let dismiss = {
                    let set_open = Rc::clone(&set_open);
                    move |_reason: DismissReason| set_open(false)
                };
                let options = PositionOptions {
                    arrow: arrow.as_ref().map(|arrow| arrow.size),
                    ..PositionOptions::default()
                };
                let mut props = PopperProps::builder()
                    .position(options)
                    .anchor(trigger.clone())
                    .side(side)
                    .align(align)
                    .offset(offset)
                    .modal(false)
                    .trap_focus(false)
                    .restore_focus(false)
                    .auto_focus(false)
                    .dismiss_on_escape(true)
                    .dismiss_on_outside_pointer(true)
                    .dismiss_on_focus_outside(true)
                    .outside_ignore(trigger.clone())
                    .role(AccessRole::Tooltip)
                    .class(class.clone())
                    .attr("id", content_id.clone())
                    .attr("data-state", state)
                    .on_dismiss(dismiss);
                if let Some(test_id) = test_id.clone() {
                    props = props.test_id(test_id);
                }
                let mut children = Children::new().child(body);
                if let Some(arrow) = arrow.clone() {
                    children = children.child(Arrow(arrow));
                }
                Popper(props.children(children).build())
            })
        },
    )
}
