//! Toast primitive: queued notifications with automatic dismissal.
//!
//! - Parts: [`Provider`](crate::toast::Provider) (queue and defaults),
//!   [`Viewport`](crate::toast::Viewport) (notification layer), and the
//!   internal toast item
//! - Roles: `status` for information toasts, `alert` for error toasts
//! - Queue: [`Queue`](crate::toast::Queue) holds
//!   [`ToastData`](crate::toast::ToastData) entries; the viewport shows the
//!   oldest `max_visible` entries and moves the rest in as they leave
//! - Timing: an entry hides after its duration on the tree clock; hovering the
//!   toast or focusing its close button pauses the timer and leaving resumes it
//! - Layer: the viewport is an
//!   [`OverlayPriority::Notification`](rui_core::overlay::OverlayPriority::Notification)
//!   layer, so it stays visible and clickable above modal dialogs and outside
//!   the dismissal stack
//!
//! Timers run on the tree clock. Tests drive them with explicit timestamps
//! instead of waiting.
//!
//! # Example
//!
//! ```rust
//! use std::time::Duration;
//!
//! use rui_core::tree::UiTree;
//! use rui_core::view::Children;
//! use rui_primitives::toast::{
//!     Provider, ProviderProps, Queue, ToastData, Viewport, ViewportProps,
//! };
//!
//! let queue = Queue::new();
//! let view = Provider(
//!     ProviderProps::builder()
//!         .queue(queue.clone())
//!         .duration(Duration::from_secs(5))
//!         .children(Children::new().child(Viewport(ViewportProps::builder().build())))
//!         .build(),
//! );
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(view);
//! assert!(tree.node(root).is_some());
//! queue.push(ToastData::info("Saved"));
//! assert_eq!(queue.len(), 1);
//! ```

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use rui_core::access::AccessRole;
use rui_core::events::{Event, EventCtx, TimerId};
use rui_core::overlay::{OverlayPriority, Portal};
use rui_core::reactive::{
    IntoProp, Prop, Signal, on_cleanup, provide_context, signal, use_context,
};
use rui_core::tree::{BuildCx, NodeId, NodeKind, TreeHandle};
use rui_core::view::{AnyView, Children, For, SourceLocation, View, component, div, text};
use rui_style::{Class, Condition, PointerEvents, Prop as StyleProp, StyleDecl};

use crate::shared::{PartRoot, part_button};

/// Class that makes a toast clickable inside a pass-through notification layer.
const POINTER_AUTO: Class = Class::from_static(
    "pointer-events-auto",
    &[StyleDecl::new(
        Condition::Always,
        StyleProp::PointerEvents(PointerEvents::Auto),
    )],
);

/// Default number of visible toasts.
pub const DEFAULT_MAX_VISIBLE: usize = 3;

/// Default visible duration of one toast.
pub const DEFAULT_DURATION: Duration = Duration::from_secs(5);

/// Semantic kind of a toast.
///
/// # Example
///
/// ```rust
/// use rui_primitives::toast::ToastKind;
///
/// assert_eq!(ToastKind::Error.as_str(), "error");
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToastKind {
    /// Informational message with role `status`.
    #[default]
    Info,
    /// Error message with role `alert`.
    Error,
}

impl ToastKind {
    /// Returns the accessibility role of the toast.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::access::AccessRole;
    /// use rui_primitives::toast::ToastKind;
    ///
    /// assert_eq!(ToastKind::Error.role(), AccessRole::Alert);
    /// ```
    pub const fn role(self) -> AccessRole {
        match self {
            Self::Info => AccessRole::Status,
            Self::Error => AccessRole::Alert,
        }
    }

    /// Returns the lower-case name used for the `data-kind` attribute.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ToastKind;
    ///
    /// assert_eq!(ToastKind::Info.as_str(), "info");
    /// ```
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Error => "error",
        }
    }
}

/// One queued toast.
///
/// # Example
///
/// ```rust
/// use rui_primitives::toast::ToastData;
///
/// let toast = ToastData::info("Saved").description("All changes are on disk.");
/// assert_eq!(toast.title, "Saved");
/// assert!(toast.description.is_some());
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct ToastData {
    /// Stable identifier used as the list key and for dismissal.
    pub id: u64,
    /// Short message shown as the toast heading.
    pub title: String,
    /// Optional secondary text.
    pub description: Option<String>,
    /// Kind decides the role and the `data-kind` attribute.
    pub kind: ToastKind,
    /// Overrides the provider duration for this toast.
    pub duration: Option<Duration>,
}

impl ToastData {
    /// Creates an informational toast with a generated identifier.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::{ToastData, ToastKind};
    ///
    /// let toast = ToastData::info("Saved");
    /// assert_eq!(toast.kind, ToastKind::Info);
    /// ```
    pub fn info(title: impl Into<String>) -> Self {
        Self::new(title, ToastKind::Info)
    }

    /// Creates an error toast with a generated identifier.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::{ToastData, ToastKind};
    ///
    /// let toast = ToastData::error("Upload failed");
    /// assert_eq!(toast.kind, ToastKind::Error);
    /// ```
    pub fn error(title: impl Into<String>) -> Self {
        Self::new(title, ToastKind::Error)
    }

    fn new(title: impl Into<String>, kind: ToastKind) -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            title: title.into(),
            description: None,
            kind,
            duration: None,
        }
    }

    /// Sets the secondary text.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ToastData;
    ///
    /// let toast = ToastData::info("Saved").description("On disk.");
    /// assert_eq!(toast.description.as_deref(), Some("On disk."));
    /// ```
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Overrides the provider duration for this toast.
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::time::Duration;
    ///
    /// use rui_primitives::toast::ToastData;
    ///
    /// let toast = ToastData::info("Saved").duration(Duration::from_secs(2));
    /// assert_eq!(toast.duration, Some(Duration::from_secs(2)));
    /// ```
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = Some(duration);
        self
    }

    /// Replaces the generated identifier.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ToastData;
    ///
    /// let toast = ToastData::info("Saved").id(42);
    /// assert_eq!(toast.id, 42);
    /// ```
    pub fn id(mut self, id: u64) -> Self {
        self.id = id;
        self
    }
}

/// Reactive queue of toasts shared by a provider and its viewport.
///
/// # Example
///
/// ```rust
/// use rui_primitives::toast::{Queue, ToastData};
///
/// let queue = Queue::new();
/// let toast = ToastData::info("Saved");
/// let id = toast.id;
/// queue.push(toast);
/// assert!(queue.dismiss(id));
/// assert!(queue.is_empty());
/// ```
#[derive(Clone)]
pub struct Queue {
    signal: Signal<Vec<ToastData>>,
}

impl Default for Queue {
    fn default() -> Self {
        Self::new()
    }
}

impl Queue {
    /// Creates an empty queue.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::Queue;
    ///
    /// assert!(Queue::new().is_empty());
    /// ```
    pub fn new() -> Self {
        Self {
            signal: signal(Vec::new()),
        }
    }

    /// Returns the reactive signal behind the queue.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::Queue;
    ///
    /// let queue = Queue::new();
    /// assert!(queue.signal().get().is_empty());
    /// ```
    pub fn signal(&self) -> Signal<Vec<ToastData>> {
        self.signal
    }

    /// Appends a toast.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::{Queue, ToastData};
    ///
    /// let queue = Queue::new();
    /// queue.push(ToastData::info("Saved"));
    /// assert_eq!(queue.len(), 1);
    /// ```
    pub fn push(&self, toast: ToastData) {
        self.signal.update(move |items| items.push(toast));
    }

    /// Removes the toast with the given identifier and reports whether it was
    /// queued.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::{Queue, ToastData};
    ///
    /// let queue = Queue::new();
    /// let toast = ToastData::info("Saved");
    /// let id = toast.id;
    /// queue.push(toast);
    /// assert!(queue.dismiss(id));
    /// ```
    pub fn dismiss(&self, id: u64) -> bool {
        let mut removed = false;
        self.signal.update(|items| {
            let before = items.len();
            items.retain(|item| item.id != id);
            removed = items.len() != before;
        });
        removed
    }

    /// Removes every toast.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::{Queue, ToastData};
    ///
    /// let queue = Queue::new();
    /// queue.push(ToastData::info("Saved"));
    /// queue.clear();
    /// assert!(queue.is_empty());
    /// ```
    pub fn clear(&self) {
        self.signal.set(Vec::new());
    }

    /// Returns the number of queued toasts.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::Queue;
    ///
    /// assert_eq!(Queue::new().len(), 0);
    /// ```
    pub fn len(&self) -> usize {
        self.signal.get().len()
    }

    /// Returns whether no toast is queued.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::Queue;
    ///
    /// assert!(Queue::new().is_empty());
    /// ```
    pub fn is_empty(&self) -> bool {
        self.signal.get().is_empty()
    }
}

/// Configuration a provider shares with its viewport.
#[derive(Clone)]
struct Config {
    queue: Queue,
    max_visible: usize,
    duration: Duration,
}

/// Props for [`Provider`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::toast::ProviderProps;
///
/// let _props = ProviderProps::builder().max_visible(2).build();
/// ```
pub struct ProviderProps {
    pub(crate) queue: Option<Queue>,
    pub(crate) max_visible: usize,
    pub(crate) duration: Duration,
    pub(crate) children: Children,
}

/// Builder for [`ProviderProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::toast::ProviderProps;
///
/// let _builder = ProviderProps::builder();
/// ```
#[derive(Default)]
pub struct ProviderPropsBuilder {
    queue: Option<Queue>,
    max_visible: Option<usize>,
    duration: Option<Duration>,
    children: Option<Children>,
}

impl ProviderProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ProviderProps;
    ///
    /// let _props = ProviderProps::builder().build();
    /// ```
    pub fn builder() -> ProviderPropsBuilder {
        ProviderPropsBuilder::default()
    }
}

impl ProviderPropsBuilder {
    /// Sets the queue the application pushes toasts into.
    ///
    /// Without a queue the provider creates one, but the application then has
    /// no handle to push toasts.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::{ProviderProps, Queue};
    ///
    /// let queue = Queue::new();
    /// let _props = ProviderProps::builder().queue(queue).build();
    /// ```
    pub fn queue(mut self, queue: Queue) -> Self {
        self.queue = Some(queue);
        self
    }

    /// Sets how many toasts are visible at once (default 3).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ProviderProps;
    ///
    /// let _props = ProviderProps::builder().max_visible(1).build();
    /// ```
    pub fn max_visible(mut self, max_visible: usize) -> Self {
        self.max_visible = Some(max_visible);
        self
    }

    /// Sets the default visible duration of one toast (default 5 seconds).
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::time::Duration;
    ///
    /// use rui_primitives::toast::ProviderProps;
    ///
    /// let _props = ProviderProps::builder()
    ///     .duration(Duration::from_secs(2))
    ///     .build();
    /// ```
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = Some(duration);
        self
    }

    /// Sets the children of the provider.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::toast::ProviderProps;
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
    /// use rui_primitives::toast::ProviderProps;
    ///
    /// let _props = ProviderProps::builder().build();
    /// ```
    pub fn build(self) -> ProviderProps {
        ProviderProps {
            queue: self.queue,
            max_visible: self.max_visible.unwrap_or(DEFAULT_MAX_VISIBLE),
            duration: self.duration.unwrap_or(DEFAULT_DURATION),
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Provides the toast queue and defaults to a viewport.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::toast::{Provider, ProviderProps, Queue};
///
/// let queue = Queue::new();
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Provider(
///     ProviderProps::builder()
///         .queue(queue)
///         .children(Children::new())
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Provider(props: ProviderProps) -> impl View {
    component(
        "Toast.Provider",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let config = Config {
                queue: props.queue.unwrap_or_default(),
                max_visible: props.max_visible,
                duration: props.duration,
            };
            provide_context(config);
            props.children
        },
    )
}

/// Builds the icon of a toast from its kind.
type ToastIcon = Rc<dyn Fn(ToastKind) -> AnyView>;

/// Props for [`Viewport`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::toast::ViewportProps;
///
/// let _props = ViewportProps::builder().test_id("toasts").build();
/// ```
pub struct ViewportProps {
    pub(crate) class: Prop<Class>,
    pub(crate) item_class: Prop<Class>,
    pub(crate) title_class: Prop<Class>,
    pub(crate) description_class: Prop<Class>,
    pub(crate) close_class: Prop<Class>,
    pub(crate) icon: Option<ToastIcon>,
    pub(crate) test_id: Option<String>,
    pub(crate) item_prefix: String,
    pub(crate) max_visible: Option<usize>,
}

/// Builder for [`ViewportProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::toast::ViewportProps;
///
/// let _builder = ViewportProps::builder();
/// ```
#[derive(Default)]
pub struct ViewportPropsBuilder {
    class: Option<Prop<Class>>,
    item_class: Option<Prop<Class>>,
    title_class: Option<Prop<Class>>,
    description_class: Option<Prop<Class>>,
    close_class: Option<Prop<Class>>,
    icon: Option<ToastIcon>,
    test_id: Option<String>,
    item_prefix: Option<String>,
    max_visible: Option<usize>,
}

impl ViewportProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ViewportProps;
    ///
    /// let _props = ViewportProps::builder().build();
    /// ```
    pub fn builder() -> ViewportPropsBuilder {
        ViewportPropsBuilder::default()
    }
}

impl ViewportPropsBuilder {
    /// Sets the class binding of the viewport layer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ViewportProps;
    /// use rui_style::Class;
    ///
    /// let _props = ViewportProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the class binding of every toast element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ViewportProps;
    /// use rui_style::Class;
    ///
    /// let _props = ViewportProps::builder().item_class(Class::EMPTY).build();
    /// ```
    pub fn item_class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.item_class = Some(class.into_prop());
        self
    }

    /// Sets the class binding of every toast title element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ViewportProps;
    /// use rui_style::Class;
    ///
    /// let _props = ViewportProps::builder().title_class(Class::EMPTY).build();
    /// ```
    pub fn title_class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.title_class = Some(class.into_prop());
        self
    }

    /// Sets the class binding of every toast description element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ViewportProps;
    /// use rui_style::Class;
    ///
    /// let _props = ViewportProps::builder()
    ///     .description_class(Class::EMPTY)
    ///     .build();
    /// ```
    pub fn description_class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.description_class = Some(class.into_prop());
        self
    }

    /// Sets the class binding of every toast close button.
    ///
    /// The viewport renders the close button itself, so this hook is the only
    /// way to give it a hit area and styling.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ViewportProps;
    /// use rui_style::Class;
    ///
    /// let _props = ViewportProps::builder().close_class(Class::EMPTY).build();
    /// ```
    pub fn close_class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.close_class = Some(class.into_prop());
        self
    }

    /// Sets the icon rendered in front of the title of every toast.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::text;
    /// use rui_primitives::toast::{ToastKind, ViewportProps};
    ///
    /// let _props = ViewportProps::builder()
    ///     .icon(|kind| match kind {
    ///         ToastKind::Info => text("i"),
    ///         ToastKind::Error => text("!"),
    ///     })
    ///     .build();
    /// ```
    pub fn icon<V: View>(mut self, icon: impl Fn(ToastKind) -> V + 'static) -> Self {
        self.icon = Some(Rc::new(move |kind| AnyView::new(icon(kind))));
        self
    }

    /// Sets the test identifier of the viewport layer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ViewportProps;
    ///
    /// let _props = ViewportProps::builder().test_id("toasts").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Sets the test identifier prefix of the toasts (default `toast`).
    ///
    /// A toast with id 7 gets the identifier `toast-7`; its close button uses
    /// `toast-7-close`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ViewportProps;
    ///
    /// let _props = ViewportProps::builder().item_prefix("notice").build();
    /// ```
    pub fn item_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.item_prefix = Some(prefix.into());
        self
    }

    /// Overrides how many toasts the viewport shows at once.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ViewportProps;
    ///
    /// let _props = ViewportProps::builder().max_visible(1).build();
    /// ```
    pub fn max_visible(mut self, max_visible: usize) -> Self {
        self.max_visible = Some(max_visible);
        self
    }

    /// Builds the props.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ViewportProps;
    ///
    /// let _props = ViewportProps::builder().build();
    /// ```
    pub fn build(self) -> ViewportProps {
        ViewportProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            item_class: self.item_class.unwrap_or(Prop::Value(Class::EMPTY)),
            title_class: self.title_class.unwrap_or(Prop::Value(Class::EMPTY)),
            description_class: self.description_class.unwrap_or(Prop::Value(Class::EMPTY)),
            close_class: self.close_class.unwrap_or(Prop::Value(Class::EMPTY)),
            icon: self.icon,
            test_id: self.test_id,
            item_prefix: self.item_prefix.unwrap_or_else(|| String::from("toast")),
            max_visible: self.max_visible,
        }
    }
}

/// Renders the notification layer with the visible toasts.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::toast::{Provider, ProviderProps, Viewport, ViewportProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Provider(
///     ProviderProps::builder()
///         .children(Children::new().child(Viewport(ViewportProps::builder().build())))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Viewport(props: ViewportProps) -> impl View {
    component(
        "Toast.Viewport",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let config = use_context::<Config>()
                .expect("Toast.Viewport must be placed inside Toast.Provider");
            let max_visible = props.max_visible.unwrap_or(config.max_visible);
            let queue = config.queue.clone();
            let each = {
                let queue = queue.clone();
                move || {
                    let items = queue.signal.get();
                    items.into_iter().take(max_visible).collect::<Vec<_>>()
                }
            };
            let duration = config.duration;
            let prefix = props.item_prefix.clone();
            let item_class = props.item_class.clone();
            let title_class = props.title_class.clone();
            let description_class = props.description_class.clone();
            let close_class = props.close_class.clone();
            let icon = props.icon.clone();
            let list = For::new(
                each,
                |toast: &ToastData| toast.id,
                move |toast: &ToastData| ToastItem {
                    data: toast.clone(),
                    queue: queue.clone(),
                    duration,
                    prefix: prefix.clone(),
                    class: item_class.clone(),
                    title_class: title_class.clone(),
                    description_class: description_class.clone(),
                    close_class: close_class.clone(),
                    icon: icon.clone(),
                },
            );
            let mut portal = Portal::new()
                .priority(OverlayPriority::Notification)
                .modal(false)
                .dismiss_on_escape(false)
                .dismiss_on_outside_pointer(false)
                .dismiss_on_focus_outside(false)
                .class(props.class)
                .child(list);
            if let Some(test_id) = props.test_id {
                portal = portal.test_id(test_id);
            }
            portal
        },
    )
}

/// Timer state of one visible toast.
#[derive(Clone)]
struct TimerState {
    timer: Rc<Cell<Option<TimerId>>>,
    deadline: Rc<Cell<Option<Instant>>>,
    remaining: Rc<Cell<Duration>>,
    handle: Rc<RefCell<Option<TreeHandle>>>,
}

impl TimerState {
    fn new(duration: Duration) -> Self {
        Self {
            timer: Rc::new(Cell::new(None)),
            deadline: Rc::new(Cell::new(None)),
            remaining: Rc::new(Cell::new(duration)),
            handle: Rc::new(RefCell::new(None)),
        }
    }
}

/// Schedules the dismissal of one toast on mount.
struct ArmTimer {
    state: TimerState,
    duration: Duration,
    dismiss: Rc<dyn Fn()>,
}

impl View for ArmTimer {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let handle = cx.handle();
        let deadline = handle.now() + self.duration;
        let state = self.state;
        *state.handle.borrow_mut() = Some(handle.clone());
        let timer = Rc::clone(&state.timer);
        let dismiss = self.dismiss;
        let id = handle.schedule_at(deadline, move || {
            timer.set(None);
            dismiss();
        });
        state.timer.set(Some(id));
        state.deadline.set(Some(deadline));
        cx.create_node(NodeKind::Fragment)
    }
}

/// Cancels the pending dismissal when the toast leaves the tree.
fn disarm_timer(state: TimerState) -> impl View {
    component(
        "Toast.DisarmTimer",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let handle = state.handle.borrow().clone();
            on_cleanup(move || {
                if let (Some(handle), Some(id)) = (handle.as_ref(), state.timer.take()) {
                    handle.cancel_timer(id);
                }
            });
        },
    )
}

/// Pauses the dismissal timer and keeps the remaining time.
fn pause_timer(state: &TimerState, cx: &mut EventCtx<'_>) {
    if let Some(id) = state.timer.take() {
        cx.cancel_timer(id);
    }
    if let Some(deadline) = state.deadline.take() {
        state
            .remaining
            .set(deadline.saturating_duration_since(cx.now()));
    }
}

/// Resumes the dismissal timer with the remaining time.
fn resume_timer(state: &TimerState, dismiss: &Rc<dyn Fn()>, cx: &mut EventCtx<'_>) {
    if state.timer.get().is_some() {
        return;
    }
    let remaining = state.remaining.get();
    if remaining.is_zero() {
        dismiss();
        return;
    }
    let deadline = cx.now() + remaining;
    let timer = Rc::clone(&state.timer);
    let dismiss = Rc::clone(dismiss);
    let id = cx.schedule_at(deadline, move || {
        timer.set(None);
        dismiss();
    });
    state.timer.set(Some(id));
    state.deadline.set(Some(deadline));
}

/// One visible toast.
struct ToastItem {
    data: ToastData,
    queue: Queue,
    duration: Duration,
    prefix: String,
    class: Prop<Class>,
    title_class: Prop<Class>,
    description_class: Prop<Class>,
    close_class: Prop<Class>,
    icon: Option<ToastIcon>,
}

impl View for ToastItem {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let ToastItem {
            data,
            queue,
            duration,
            prefix,
            class,
            title_class,
            description_class,
            close_class,
            icon,
        } = self;
        let state = TimerState::new(data.duration.unwrap_or(duration));
        let dismiss: Rc<dyn Fn()> = {
            let queue = queue.clone();
            let id = data.id;
            Rc::new(move || {
                queue.dismiss(id);
            })
        };
        let timer = ArmTimer {
            state: state.clone(),
            duration: data.duration.unwrap_or(duration),
            dismiss: Rc::clone(&dismiss),
        };
        let role = data.kind.role();
        let kind = data.kind.as_str();
        let mut body = Children::new();
        if let Some(icon) = icon {
            body.push(icon(data.kind));
        }
        body.push(
            div()
                .test_id(format!("{prefix}-{}-title", data.id))
                .class(title_class)
                .attr("data-kind", kind)
                .child(text(data.title.clone())),
        );
        if let Some(description) = data.description.clone() {
            body.push(
                div()
                    .test_id(format!("{prefix}-{}-description", data.id))
                    .class(description_class)
                    .attr("data-kind", kind)
                    .child(text(description)),
            );
        }
        let close_state = state.clone();
        let close_dismiss = Rc::clone(&dismiss);
        let close = part_button(
            PartRoot::new(false)
                .role(Some(AccessRole::Button))
                .label(Some(Prop::Value(String::from("Dismiss"))))
                .test_id(Some(format!("{prefix}-{}-close", data.id)))
                .class(close_class)
                .attr("data-state", "open")
                .attr("data-kind", kind)
                .on(Event::Focus, move |cx| pause_timer(&close_state, cx))
                .on(Event::Blur, {
                    let state = state.clone();
                    let dismiss = Rc::clone(&close_dismiss);
                    move |cx| resume_timer(&state, &dismiss, cx)
                }),
            Children::new().child(text("×")),
            close_dismiss,
        );
        let hover_state = state.clone();
        let hover_dismiss = Rc::clone(&dismiss);
        let element = div()
            .role(role)
            .test_id(format!("{prefix}-{}", data.id))
            .class(class)
            .class(POINTER_AUTO)
            .attr("data-state", "open")
            .attr("data-kind", kind)
            .on(Event::PointerEnter, {
                let state = hover_state.clone();
                move |cx| pause_timer(&state, cx)
            })
            .on(Event::PointerLeave, move |cx| {
                resume_timer(&hover_state, &hover_dismiss, cx)
            })
            .child(body)
            .child(close)
            .child(timer)
            .child(disarm_timer(state));
        element.mount(cx)
    }
}
