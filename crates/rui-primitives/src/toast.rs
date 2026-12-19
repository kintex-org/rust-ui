//! Toast primitive: queued notifications with automatic dismissal.
//!
//! - Parts: [`Provider`](crate::toast::Provider) (queue and defaults),
//!   [`Viewport`](crate::toast::Viewport) (notification layer), and the
//!   internal toast item
//! - Roles: `alert` for error toasts, `status` for every other kind
//! - Queue: [`Queue`](crate::toast::Queue) holds
//!   [`ToastData`](crate::toast::ToastData) entries; the viewport shows the
//!   oldest `max_visible` entries and moves the rest in as they leave. Pushing
//!   an identifier that is already queued replaces that toast in place
//! - Timing: an entry hides after its duration on the tree clock; hovering the
//!   toast or focusing one of its buttons pauses the timer and leaving resumes
//!   it. A loading toast stays until it is replaced or dismissed
//! - Actions: a toast carries up to two buttons, an action and a cancel button,
//!   reached with Tab and activated with Enter, Space, or a click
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
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use rui_core::access::AccessRole;
use rui_core::events::{Event, TimerId};
use rui_core::overlay::{OverlayPriority, Portal};
use rui_core::reactive::{
    IntoProp, Memo, Prop, Signal, effect, memo, on_cleanup, provide_context, signal, use_context,
};
use rui_core::tree::{BuildCx, NodeId, NodeKind, TreeHandle};
use rui_core::view::{
    AnyView, Children, For, NodeRef, Show, SourceLocation, View, component, div, text,
};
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
    /// Confirmation of a finished action with role `status`.
    Success,
    /// Advisory message with role `status`.
    Warning,
    /// Running operation with role `status`; it never hides on its own.
    Loading,
}

impl ToastKind {
    /// Returns the accessibility role of the toast.
    ///
    /// Only errors use `alert`, which interrupts the screen reader. A warning
    /// is advisory: the action went through and nothing has to happen right
    /// now, so it waits its turn as a `status`. Use [`ToastKind::Error`] for a
    /// message the user has to hear immediately.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::access::AccessRole;
    /// use rui_primitives::toast::ToastKind;
    ///
    /// assert_eq!(ToastKind::Error.role(), AccessRole::Alert);
    /// assert_eq!(ToastKind::Warning.role(), AccessRole::Status);
    /// ```
    pub const fn role(self) -> AccessRole {
        match self {
            Self::Error => AccessRole::Alert,
            Self::Info | Self::Success | Self::Warning | Self::Loading => AccessRole::Status,
        }
    }

    /// Returns the role name for the reactive `role` attribute, which follows
    /// the kind when a toast is replaced.
    const fn role_name(self) -> &'static str {
        match self.role() {
            AccessRole::Alert => "alert",
            _ => "status",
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
            Self::Success => "success",
            Self::Warning => "warning",
            Self::Loading => "loading",
        }
    }
}

/// Passed to the callback of a [`ToastAction`].
///
/// The toast closes after the callback unless it calls
/// [`prevent_dismiss`](Self::prevent_dismiss).
///
/// # Example
///
/// ```rust
/// use rui_primitives::toast::ToastData;
///
/// let toast = ToastData::error("Upload failed")
///     .action("Show details", |event| event.prevent_dismiss());
/// assert_eq!(toast.action.unwrap().label(), "Show details");
/// ```
#[derive(Debug)]
pub struct ToastActionEvent {
    toast_id: u64,
    prevented: Cell<bool>,
}

impl ToastActionEvent {
    /// Returns the identifier of the toast the button belongs to.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::{Queue, ToastData};
    ///
    /// let queue = Queue::new();
    /// let retry = queue.clone();
    /// queue.push(ToastData::error("Upload failed").action("Retry", move |event| {
    ///     retry.push(ToastData::loading("Uploading").id(event.toast_id()));
    /// }));
    /// ```
    pub fn toast_id(&self) -> u64 {
        self.toast_id
    }

    /// Keeps the toast open after the callback.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ToastData;
    ///
    /// let _toast = ToastData::info("Saved").action("Copy link", |event| event.prevent_dismiss());
    /// ```
    pub fn prevent_dismiss(&self) {
        self.prevented.set(true);
    }
}

/// A button of a toast: its label and the callback it runs.
///
/// Two actions are equal when they share the label and the same callback
/// allocation, so a cloned toast equals its original while two separately
/// created closures never do.
///
/// # Example
///
/// ```rust
/// use rui_primitives::toast::ToastAction;
///
/// let undo = ToastAction::new("Undo", |_| {});
/// assert_eq!(undo, undo.clone());
/// assert_ne!(undo, ToastAction::new("Undo", |_| {}));
/// ```
#[derive(Clone)]
pub struct ToastAction {
    label: String,
    callback: Rc<dyn Fn(&ToastActionEvent)>,
}

impl ToastAction {
    /// Creates an action from its label and callback.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ToastAction;
    ///
    /// assert_eq!(ToastAction::new("Undo", |_| {}).label(), "Undo");
    /// ```
    pub fn new(label: impl Into<String>, callback: impl Fn(&ToastActionEvent) + 'static) -> Self {
        Self {
            label: label.into(),
            callback: Rc::new(callback),
        }
    }

    /// Returns the visible label, which is also the accessible name.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ToastAction;
    ///
    /// assert_eq!(ToastAction::new("Undo", |_| {}).label(), "Undo");
    /// ```
    pub fn label(&self) -> &str {
        &self.label
    }
}

impl PartialEq for ToastAction {
    fn eq(&self, other: &Self) -> bool {
        self.label == other.label && Rc::ptr_eq(&self.callback, &other.callback)
    }
}

impl fmt::Debug for ToastAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ToastAction")
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

/// One queued toast.
///
/// Equality compares the content: identifier, texts, kind, duration, and
/// actions (see [`ToastAction`] for how callbacks compare).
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
#[derive(Clone, Debug)]
pub struct ToastData {
    /// Stable identifier used as the list key and for dismissal.
    pub id: u64,
    /// Short message shown as the toast heading.
    pub title: String,
    /// Optional secondary text.
    pub description: Option<String>,
    /// Kind decides the role and the `data-kind` attribute.
    pub kind: ToastKind,
    /// Overrides the provider duration for this toast. A loading toast
    /// ignores it.
    pub duration: Option<Duration>,
    /// Primary button.
    pub action: Option<ToastAction>,
    /// Secondary button, shown before the primary one.
    pub cancel: Option<ToastAction>,
    /// Changes with every push or update, so showing the same content again
    /// still restarts the timer. Not part of the equality.
    revision: u64,
}

impl PartialEq for ToastData {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.title == other.title
            && self.description == other.description
            && self.kind == other.kind
            && self.duration == other.duration
            && self.action == other.action
            && self.cancel == other.cancel
    }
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

    /// Creates a success toast with a generated identifier.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::{ToastData, ToastKind};
    ///
    /// let toast = ToastData::success("Saved");
    /// assert_eq!(toast.kind, ToastKind::Success);
    /// ```
    pub fn success(title: impl Into<String>) -> Self {
        Self::new(title, ToastKind::Success)
    }

    /// Creates a warning toast with a generated identifier.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::{ToastData, ToastKind};
    ///
    /// let toast = ToastData::warning("Storage almost full");
    /// assert_eq!(toast.kind, ToastKind::Warning);
    /// ```
    pub fn warning(title: impl Into<String>) -> Self {
        Self::new(title, ToastKind::Warning)
    }

    /// Creates a loading toast with a generated identifier.
    ///
    /// It stays until the application replaces it by its identifier or the
    /// user dismisses it.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::{Queue, ToastData, ToastKind};
    ///
    /// let queue = Queue::new();
    /// let upload = ToastData::loading("Uploading");
    /// let id = upload.id;
    /// queue.push(upload);
    /// queue.push(ToastData::success("Uploaded").id(id));
    /// assert_eq!(queue.len(), 1);
    /// assert_eq!(queue.signal().get()[0].kind, ToastKind::Success);
    /// ```
    pub fn loading(title: impl Into<String>) -> Self {
        Self::new(title, ToastKind::Loading)
    }

    fn new(title: impl Into<String>, kind: ToastKind) -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            title: title.into(),
            description: None,
            kind,
            duration: None,
            action: None,
            cancel: None,
            revision: 0,
        }
    }

    /// Marks the toast as newly shown.
    fn renewed(mut self) -> Self {
        static NEXT_REVISION: AtomicU64 = AtomicU64::new(1);
        self.revision = NEXT_REVISION.fetch_add(1, Ordering::Relaxed);
        self
    }

    /// Returns when the toast hides, or `None` while it is loading.
    fn timing(&self, default: Duration) -> Timing {
        Timing {
            revision: self.revision,
            duration: (self.kind != ToastKind::Loading).then(|| self.duration.unwrap_or(default)),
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

    /// Adds the primary button.
    ///
    /// The label is also the accessible name. Activating the button runs the
    /// callback and closes the toast, unless the callback calls
    /// [`ToastActionEvent::prevent_dismiss`] or replaced the toast itself.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ToastData;
    ///
    /// let toast = ToastData::success("Thread archived").action("Undo", |_| {});
    /// assert_eq!(toast.action.unwrap().label(), "Undo");
    /// ```
    pub fn action(
        mut self,
        label: impl Into<String>,
        callback: impl Fn(&ToastActionEvent) + 'static,
    ) -> Self {
        self.action = Some(ToastAction::new(label, callback));
        self
    }

    /// Adds the secondary button, which behaves like
    /// [`action`](Self::action) and is shown before it.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ToastData;
    ///
    /// let toast = ToastData::loading("Uploading").cancel("Cancel", |_| {});
    /// assert_eq!(toast.cancel.unwrap().label(), "Cancel");
    /// ```
    pub fn cancel(
        mut self,
        label: impl Into<String>,
        callback: impl Fn(&ToastActionEvent) + 'static,
    ) -> Self {
        self.cancel = Some(ToastAction::new(label, callback));
        self
    }

    /// Replaces the generated identifier.
    ///
    /// Pushing a toast with the identifier of a queued one replaces it.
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

    /// Appends a toast, or replaces the queued toast with the same identifier.
    ///
    /// A replaced toast keeps its position and, while it is visible, its
    /// element and keyboard focus. Its timer starts again with the new
    /// duration; a toast that is hovered or focused waits with the new
    /// duration until the pointer or focus leaves.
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
        let toast = toast.renewed();
        self.signal.update(
            move |items| match items.iter_mut().find(|item| item.id == toast.id) {
                Some(item) => *item = toast,
                None => items.push(toast),
            },
        );
    }

    /// Replaces the toast with the given identifier and reports whether it was
    /// queued.
    ///
    /// Works like [`push`](Self::push) with a queued identifier, but leaves
    /// the queue alone when the user already dismissed the toast. The toast
    /// keeps `id`; the identifier of `toast` is ignored.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::{Queue, ToastData};
    ///
    /// let queue = Queue::new();
    /// let upload = ToastData::loading("Uploading");
    /// let id = upload.id;
    /// queue.push(upload);
    /// assert!(queue.update(id, ToastData::success("Uploaded")));
    /// queue.dismiss(id);
    /// assert!(!queue.update(id, ToastData::error("Upload failed")));
    /// assert!(queue.is_empty());
    /// ```
    pub fn update(&self, id: u64, toast: ToastData) -> bool {
        if self.find(id, |_| ()).is_none() {
            return false;
        }
        self.push(toast.id(id));
        true
    }

    /// Reads the queued toast with the given identifier without tracking.
    fn find<T>(&self, id: u64, read: impl FnOnce(&ToastData) -> T) -> Option<T> {
        self.signal
            .with_untracked(|items| items.iter().find(|item| item.id == id).map(read))
    }

    /// Removes the toast unless it was replaced since `revision`.
    fn dismiss_revision(&self, id: u64, revision: u64) {
        if self.find(id, |item| item.revision) == Some(revision) {
            self.dismiss(id);
        }
    }

    /// Runs a button of a toast and closes the toast afterwards.
    fn activate(&self, id: u64, slot: Slot) {
        let Some((Some(action), revision)) =
            self.find(id, |item| (slot.action(item).cloned(), item.revision))
        else {
            return;
        };
        let event = ToastActionEvent {
            toast_id: id,
            prevented: Cell::new(false),
        };
        (action.callback)(&event);
        if !event.prevented.get() {
            self.dismiss_revision(id, revision);
        }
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
    pub(crate) content_class: Option<Prop<Class>>,
    pub(crate) action_class: Prop<Class>,
    pub(crate) cancel_class: Prop<Class>,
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
    content_class: Option<Prop<Class>>,
    action_class: Option<Prop<Class>>,
    cancel_class: Option<Prop<Class>>,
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

    /// Wraps title and description in one element with this class binding.
    ///
    /// Without it both are direct children of the toast. The wrapper lets a
    /// toast lay out icon, texts, and buttons in one row.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ViewportProps;
    /// use rui_style::Class;
    ///
    /// let _props = ViewportProps::builder().content_class(Class::EMPTY).build();
    /// ```
    pub fn content_class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.content_class = Some(class.into_prop());
        self
    }

    /// Sets the class binding of every primary toast button.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ViewportProps;
    /// use rui_style::Class;
    ///
    /// let _props = ViewportProps::builder().action_class(Class::EMPTY).build();
    /// ```
    pub fn action_class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.action_class = Some(class.into_prop());
        self
    }

    /// Sets the class binding of every secondary toast button.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::toast::ViewportProps;
    /// use rui_style::Class;
    ///
    /// let _props = ViewportProps::builder().cancel_class(Class::EMPTY).build();
    /// ```
    pub fn cancel_class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.cancel_class = Some(class.into_prop());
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
    ///         ToastKind::Error | ToastKind::Warning => text("!"),
    ///         _ => text("i"),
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
    /// A toast with id 7 gets the identifier `toast-7`; its buttons use
    /// `toast-7-close`, `toast-7-action`, and `toast-7-cancel`.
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
            content_class: self.content_class,
            action_class: self.action_class.unwrap_or(Prop::Value(Class::EMPTY)),
            cancel_class: self.cancel_class.unwrap_or(Prop::Value(Class::EMPTY)),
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
            let parts = Rc::new(ItemParts {
                prefix: props.item_prefix,
                class: props.item_class,
                title_class: props.title_class,
                description_class: props.description_class,
                close_class: props.close_class,
                content_class: props.content_class,
                action_class: props.action_class,
                cancel_class: props.cancel_class,
                icon: props.icon,
            });
            let list = For::new(
                each,
                |toast: &ToastData| toast.id,
                move |toast: &ToastData| {
                    toast_item(toast.clone(), queue.clone(), duration, Rc::clone(&parts))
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

/// When a toast hides. A new value restarts the timer.
#[derive(Clone, Copy, PartialEq)]
struct Timing {
    revision: u64,
    duration: Option<Duration>,
}

/// The button slots of a toast that an update can add or remove.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Action,
    Cancel,
}

impl Slot {
    fn action(self, toast: &ToastData) -> Option<&ToastAction> {
        match self {
            Self::Action => toast.action.as_ref(),
            Self::Cancel => toast.cancel.as_ref(),
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Action => "action",
            Self::Cancel => "cancel",
        }
    }
}

/// The button of a toast that holds keyboard focus.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FocusedPart {
    Close,
    Slot(Slot),
}

/// Countdown of one visible toast. It runs while the toast is neither hovered
/// nor focused.
struct Countdown {
    id: u64,
    queue: Queue,
    handle: RefCell<Option<TreeHandle>>,
    timer: Cell<Option<TimerId>>,
    deadline: Cell<Option<Instant>>,
    remaining: Cell<Option<Duration>>,
    revision: Cell<u64>,
    hovered: Cell<bool>,
    focused: Cell<Option<FocusedPart>>,
}

impl Countdown {
    fn new(id: u64, queue: Queue) -> Self {
        Self {
            id,
            queue,
            handle: RefCell::new(None),
            timer: Cell::new(None),
            deadline: Cell::new(None),
            remaining: Cell::new(None),
            revision: Cell::new(0),
            hovered: Cell::new(false),
            focused: Cell::new(None),
        }
    }

    /// Starts over with a new timing.
    fn restart(self: &Rc<Self>, handle: TreeHandle, timing: Timing) {
        *self.handle.borrow_mut() = Some(handle);
        self.stop();
        self.revision.set(timing.revision);
        self.remaining.set(timing.duration);
        self.sync();
    }

    /// Cancels the timer without keeping the remaining time.
    fn stop(&self) {
        self.deadline.set(None);
        if let (Some(id), Some(handle)) = (self.timer.take(), self.handle.borrow().as_ref()) {
            handle.cancel_timer(id);
        }
    }

    fn set_hovered(self: &Rc<Self>, hovered: bool) {
        self.hovered.set(hovered);
        self.sync();
    }

    fn set_focused(self: &Rc<Self>, part: FocusedPart, focused: bool) {
        if focused {
            self.focused.set(Some(part));
        } else if self.focused.get() == Some(part) {
            self.focused.set(None);
        }
        self.sync();
    }

    /// Pauses or resumes the timer to match hover and focus.
    fn sync(self: &Rc<Self>) {
        let Some(handle) = self.handle.borrow().clone() else {
            return;
        };
        if self.hovered.get() || self.focused.get().is_some() {
            if let Some(deadline) = self.deadline.get() {
                self.remaining
                    .set(Some(deadline.saturating_duration_since(handle.now())));
            }
            self.stop();
            return;
        }
        if self.timer.get().is_some() {
            return;
        }
        let Some(remaining) = self.remaining.get() else {
            return;
        };
        let deadline = handle.now() + remaining;
        let countdown = Rc::clone(self);
        let timer = handle.schedule_at(deadline, move || {
            countdown.timer.set(None);
            countdown.deadline.set(None);
            countdown
                .queue
                .dismiss_revision(countdown.id, countdown.revision.get());
        });
        self.timer.set(Some(timer));
        self.deadline.set(Some(deadline));
    }
}

/// Starts the countdown on mount.
///
/// Mounting happens inside a frame, where the tree clock is current. Starting
/// from an effect would use the time of the last frame, which can be long ago
/// in an idle window.
struct StartCountdown {
    countdown: Rc<Countdown>,
    timing: Timing,
}

impl View for StartCountdown {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        self.countdown.restart(cx.handle(), self.timing);
        cx.create_node(NodeKind::Fragment)
    }
}

/// Style hooks and icon shared by all toasts of a viewport.
struct ItemParts {
    prefix: String,
    class: Prop<Class>,
    title_class: Prop<Class>,
    description_class: Prop<Class>,
    close_class: Prop<Class>,
    content_class: Option<Prop<Class>>,
    action_class: Prop<Class>,
    cancel_class: Prop<Class>,
    icon: Option<ToastIcon>,
}

/// Derives a value from the queued toast, so replacing the toast updates its
/// mounted element. Keeps the last value once the toast left the queue.
fn watch<T: Clone + PartialEq + 'static>(
    queue: &Queue,
    toast: &ToastData,
    read: impl Fn(&ToastData) -> T + 'static,
) -> Memo<T> {
    let signal = queue.signal;
    let id = toast.id;
    let last = RefCell::new(read(toast));
    memo(move || {
        signal.with(|items| {
            if let Some(item) = items.iter().find(|item| item.id == id) {
                *last.borrow_mut() = read(item);
            }
        });
        last.borrow().clone()
    })
}

/// One visible toast.
fn toast_item(
    data: ToastData,
    queue: Queue,
    default_duration: Duration,
    parts: Rc<ItemParts>,
) -> impl View {
    component(
        "Toast.Item",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let id = data.id;
            let name = format!("{}-{id}", parts.prefix);
            let kind = watch(&queue, &data, |toast| toast.kind);
            let kind_name = move || kind.get().as_str();
            let countdown = Rc::new(Countdown::new(id, queue.clone()));
            on_cleanup({
                let countdown = Rc::clone(&countdown);
                move || countdown.stop()
            });

            let title = watch(&queue, &data, |toast| toast.title.clone());
            let description = watch(&queue, &data, |toast| {
                toast.description.clone().unwrap_or_default()
            });
            let has_description = watch(&queue, &data, |toast| toast.description.is_some());
            let texts = Children::new()
                .child(
                    div()
                        .test_id(format!("{name}-title"))
                        .class(parts.title_class.clone())
                        .attr("data-kind", kind_name)
                        .child(text(title)),
                )
                .child(Show::new(
                    has_description,
                    {
                        let test_id = format!("{name}-description");
                        let class = parts.description_class.clone();
                        move || {
                            div()
                                .test_id(test_id.clone())
                                .class(class.clone())
                                .attr("data-kind", kind_name)
                                .child(text(description))
                        }
                    },
                    || (),
                ));

            let mut body = Children::new();
            if let Some(icon) = parts.icon.clone() {
                body.push(move || icon(kind.get()));
            }
            match parts.content_class.clone() {
                Some(class) => body.push(div().class(class).child(texts)),
                None => body.push(texts),
            }

            let close_ref = NodeRef::new();
            for (slot, class) in [
                (Slot::Cancel, &parts.cancel_class),
                (Slot::Action, &parts.action_class),
            ] {
                let present = watch(&queue, &data, move |toast| slot.action(toast).is_some());
                let label = watch(&queue, &data, move |toast| {
                    slot.action(toast)
                        .map(|action| action.label.clone())
                        .unwrap_or_default()
                });
                // An update can take away the focused button; the close button
                // then keeps the focus inside the toast.
                effect({
                    let countdown = Rc::clone(&countdown);
                    let close_ref = close_ref.clone();
                    move || {
                        if !present.get()
                            && countdown.focused.get() == Some(FocusedPart::Slot(slot))
                        {
                            close_ref.focus();
                        }
                    }
                });
                let test_id = format!("{name}-{}", slot.as_str());
                let class = class.clone();
                let queue = queue.clone();
                let countdown = Rc::clone(&countdown);
                body.push(Show::new(
                    present,
                    move || {
                        let queue = queue.clone();
                        item_button(
                            PartRoot::new(false)
                                .label(Some(Prop::from(label)))
                                .test_id(Some(test_id.clone()))
                                .class(class.clone())
                                .attr("data-kind", kind_name),
                            FocusedPart::Slot(slot),
                            &countdown,
                            Children::new().child(text(label)),
                            Rc::new(move || queue.activate(id, slot)),
                        )
                    },
                    || (),
                ));
            }
            body.push(item_button(
                PartRoot::new(false)
                    .label(Some(Prop::Value(String::from("Dismiss"))))
                    .test_id(Some(format!("{name}-close")))
                    .class(parts.close_class.clone())
                    .attr("data-state", "open")
                    .attr("data-kind", kind_name)
                    .node_ref(close_ref),
                FocusedPart::Close,
                &countdown,
                Children::new().child(text("×")),
                {
                    let queue = queue.clone();
                    Rc::new(move || {
                        queue.dismiss(id);
                    })
                },
            ));

            let timing = watch(&queue, &data, move |toast| toast.timing(default_duration));
            let enter = Rc::clone(&countdown);
            let leave = Rc::clone(&countdown);
            div()
                .attr("role", move || kind.get().role_name())
                .test_id(name)
                .class(parts.class.clone())
                .class(POINTER_AUTO)
                .attr("data-state", "open")
                .attr("data-kind", kind_name)
                .on(Event::PointerEnter, move |_cx| enter.set_hovered(true))
                .on(Event::PointerLeave, move |_cx| leave.set_hovered(false))
                .child(body)
                .child(move || StartCountdown {
                    countdown: Rc::clone(&countdown),
                    timing: timing.get(),
                })
        },
    )
}

/// Finishes a toast button that pauses the countdown while it is focused.
fn item_button(
    root: PartRoot,
    part: FocusedPart,
    countdown: &Rc<Countdown>,
    children: Children,
    activate: Rc<dyn Fn()>,
) -> AnyView {
    let focus = Rc::clone(countdown);
    let blur = Rc::clone(countdown);
    part_button(
        root.role(Some(AccessRole::Button))
            .on(Event::Focus, move |_cx| focus.set_focused(part, true))
            .on(Event::Blur, move |_cx| blur.set_focused(part, false)),
        children,
        activate,
    )
}
