//! Small local executor, platform wakeups, resources, and cross-thread signal senders.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{HashSet, VecDeque};
use std::fmt;
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Wake, Waker};

use super::arena::EntityId;
use super::graph::{
    RT, Signal, current_effect_id, merge_node_deps, notify_source_changed, run_observed_versions,
    schedule_effect_if_deps_changed, signal, signal_cell, untrack,
};
use super::owner::{Owner, OwnerInner, target_owner};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

type RemoteApply = Box<dyn FnOnce(&mut dyn Any) + Send>;

struct RemoteUpdate {
    node: EntityId,
    apply: RemoteApply,
}

pub(crate) struct SharedExecutor {
    ready_tasks: Mutex<VecDeque<EntityId>>,
    remote_updates: Mutex<VecDeque<RemoteUpdate>>,
    platform_waker: Mutex<Option<Waker>>,
}

impl SharedExecutor {
    pub(crate) fn new() -> Self {
        Self {
            ready_tasks: Mutex::new(VecDeque::new()),
            remote_updates: Mutex::new(VecDeque::new()),
            platform_waker: Mutex::new(None),
        }
    }

    fn push_ready(&self, task: EntityId) {
        lock(&self.ready_tasks).push_back(task);
    }

    fn push_remote(&self, update: RemoteUpdate) {
        lock(&self.remote_updates).push_back(update);
    }

    pub(crate) fn wake_platform(&self) {
        let waker = lock(&self.platform_waker).clone();
        if let Some(waker) = waker {
            waker.wake_by_ref();
        }
    }
}

pub(crate) struct TaskEntry {
    pub(crate) future: Rc<RefCell<Pin<Box<dyn Future<Output = ()>>>>>,
    pub(crate) owner: Weak<OwnerInner>,
    pub(crate) observe: Option<EntityId>,
    pub(crate) waker: Waker,
    pub(crate) polling: bool,
}

struct TaskWaker {
    shared: Arc<SharedExecutor>,
    task: EntityId,
}

impl Wake for TaskWaker {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.shared.push_ready(self.task);
        self.shared.wake_platform();
    }
}

fn allocate_task<F>(future: F, observe: Option<EntityId>) -> EntityId
where
    F: Future<Output = ()> + 'static,
{
    let owner = target_owner();
    let id = RT.with(|rt| {
        let mut rt = rt.borrow_mut();
        let id = rt.tasks.reserve();
        let shared = rt.shared.clone();
        let waker = Waker::from(Arc::new(TaskWaker { shared, task: id }));
        let boxed: Pin<Box<dyn Future<Output = ()>>> = Box::pin(future);
        rt.tasks.put(
            id,
            TaskEntry {
                future: Rc::new(RefCell::new(boxed)),
                owner: Rc::downgrade(&owner.inner),
                observe,
                waker,
                polling: false,
            },
        );
        id
    });
    owner.inner.owned_tasks.borrow_mut().push(id);
    id
}

fn spawn_deferred_tracked<F>(future: F, observe: Option<EntityId>)
where
    F: Future<Output = ()> + 'static,
{
    let id = allocate_task(future, observe);
    RT.with(|rt| {
        rt.borrow_mut().deferred_task_polls.push(id);
    });
}

pub(crate) fn drain_deferred_task_polls() {
    loop {
        let ids = RT.with(|rt| {
            let mut rt = rt.borrow_mut();
            std::mem::take(&mut rt.deferred_task_polls)
        });
        if ids.is_empty() {
            break;
        }
        for id in ids {
            let _ = poll_task(id);
        }
    }
}

fn poll_task(id: EntityId) -> bool {
    let snapshot = RT.with(|rt| {
        let mut rt = rt.borrow_mut();
        let entry = rt.tasks.get_mut(id)?;
        if entry.polling {
            return None;
        }
        entry.polling = true;
        Some((
            entry.future.clone(),
            entry.waker.clone(),
            entry.observe,
            entry.owner.clone(),
        ))
    });
    let Some((future, waker, observe, owner_weak)) = snapshot else {
        return false;
    };

    struct PollGuard {
        id: EntityId,
    }

    impl Drop for PollGuard {
        fn drop(&mut self) {
            RT.with(|rt| {
                let mut rt = rt.borrow_mut();
                if let Some(entry) = rt.tasks.get_mut(self.id) {
                    entry.polling = false;
                }
            });
        }
    }
    let _guard = PollGuard { id };

    let owner = owner_weak.upgrade().map(|inner| Owner { inner });
    let poll_once = || -> Poll<()> {
        let mut cx = Context::from_waker(&waker);
        let mut future_borrow = future.borrow_mut();
        if let Some(observer) = observe {
            let (result, deps) =
                run_observed_versions(observer, || future_borrow.as_mut().poll(&mut cx));
            RT.with(|rt| {
                let mut rt = rt.borrow_mut();
                merge_node_deps(&mut rt, observer, deps);
            });
            schedule_effect_if_deps_changed(observer);
            result
        } else {
            untrack(|| future_borrow.as_mut().poll(&mut cx))
        }
    };
    let result = match owner {
        Some(owner) => owner.with(poll_once),
        None => poll_once(),
    };

    if result.is_ready() {
        let removed = RT.with(|rt| {
            let mut rt = rt.borrow_mut();
            rt.deferred_task_polls.retain(|task| *task != id);
            rt.tasks.remove(id)
        });
        if let Some(entry) = removed {
            if let Some(owner_inner) = entry.owner.upgrade() {
                owner_inner
                    .owned_tasks
                    .borrow_mut()
                    .retain(|task| *task != id);
            }
            drop(entry);
        }
    }
    true
}

/// Registers the platform waker used when tasks or cross-thread signal senders
/// become ready from another thread.
///
/// The platform backend creates this waker via [`crate::traits::Platform::waker`]
/// and normally forwards the resulting event to [`run_ready_tasks`] from
/// `AppHandler::wakeup`.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::register_platform_waker;
/// use std::task::Waker;
///
/// register_platform_waker(Waker::noop().clone());
/// ```
pub fn register_platform_waker(waker: Waker) {
    let shared = RT.with(|rt| rt.borrow().shared.clone());
    *lock(&shared.platform_waker) = Some(waker);
    let pending = !lock(&shared.ready_tasks).is_empty() || !lock(&shared.remote_updates).is_empty();
    if pending {
        shared.wake_platform();
    }
}

pub(crate) fn wake_platform() {
    let shared = RT.with(|rt| rt.borrow().shared.clone());
    shared.wake_platform();
}

fn apply_remote_updates() {
    let shared = RT.with(|rt| rt.borrow().shared.clone());
    let updates: Vec<RemoteUpdate> = {
        let mut queue = lock(&shared.remote_updates);
        queue.drain(..).collect()
    };
    for update in updates {
        let Some(cell) = signal_cell(update.node) else {
            continue;
        };
        {
            let mut borrowed = cell.borrow_mut();
            let value: &mut dyn Any = &mut **borrowed;
            (update.apply)(value);
        }
        notify_source_changed(update.node);
    }
}

/// Applies values sent from other threads and polls all tasks that have been woken.
///
/// Effects are flushed once after all remote updates and task polls have been
/// processed. Call this from `AppHandler::wakeup` after registering
/// [`register_platform_waker`].
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::{run_ready_tasks, spawn_local};
///
/// spawn_local(async {});
/// run_ready_tasks();
/// ```
pub fn run_ready_tasks() {
    super::graph::batch(|| {
        apply_remote_updates();
        let mut budget: usize = 1_024;
        loop {
            let shared = RT.with(|rt| rt.borrow().shared.clone());
            let ready: Vec<EntityId> = {
                let mut queue = lock(&shared.ready_tasks);
                queue.drain(..).collect()
            };
            if ready.is_empty() {
                break;
            }
            let mut seen = HashSet::new();
            let mut unique = Vec::new();
            for id in ready {
                if seen.insert(id) {
                    unique.push(id);
                }
            }
            let mut polled_any = false;
            let mut remaining = Vec::new();
            for (index, id) in unique.iter().copied().enumerate() {
                if budget == 0 {
                    remaining.extend_from_slice(&unique[index..]);
                    break;
                }
                let exists = RT.with(|rt| rt.borrow().tasks.contains(id));
                if !exists {
                    continue;
                }
                if poll_task(id) {
                    budget -= 1;
                    polled_any = true;
                } else {
                    // A re-entrant poll woke the task that is currently running.
                    remaining.push(id);
                    remaining.extend_from_slice(&unique[index + 1..]);
                    break;
                }
            }
            if !remaining.is_empty() {
                {
                    let mut queue = lock(&shared.ready_tasks);
                    for id in remaining.into_iter().rev() {
                        queue.push_front(id);
                    }
                }
                shared.wake_platform();
                break;
            }
            if budget == 0 {
                if !lock(&shared.ready_tasks).is_empty() {
                    shared.wake_platform();
                }
                break;
            }
            if !polled_any {
                break;
            }
        }
        apply_remote_updates();
    });
}

/// Spawns a non-`Send` future on the UI thread.
///
/// The task is owned by the current owner and is cancelled when that owner is
/// disposed. Its waker is a real [`std::task::Waker`] that queues the task and wakes
/// the registered platform waker from any thread.
///
/// ```rust
/// use rui_core::reactive::spawn_local;
///
/// spawn_local(async {
///     let _ = 1 + 1;
/// });
/// ```
pub fn spawn_local<F>(future: F)
where
    F: Future<Output = ()> + 'static,
{
    let id = allocate_task(future, None);
    let _ = poll_task(id);
}

/// Cloneable handle that sends a value into a signal from another thread or runtime.
///
/// Updates are queued and applied on the UI thread when [`run_ready_tasks`] runs;
/// queued updates for a disposed signal are discarded.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::{run_ready_tasks, signal};
///
/// let count = signal(0_u32);
/// let sender = count.sender();
/// sender.set(9);
/// run_ready_tasks();
/// assert_eq!(count.get(), 9);
/// ```
pub struct SignalSender<T> {
    node: EntityId,
    shared: Arc<SharedExecutor>,
    _marker: PhantomData<T>,
}

impl<T> Clone for SignalSender<T> {
    fn clone(&self) -> Self {
        Self {
            node: self.node,
            shared: self.shared.clone(),
            _marker: PhantomData,
        }
    }
}

impl<T> fmt::Debug for SignalSender<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignalSender")
            .field("id", &self.node.packed())
            .finish()
    }
}

impl<T: Send + 'static> SignalSender<T> {
    fn push(&self, apply: RemoteApply) {
        self.shared.push_remote(RemoteUpdate {
            node: self.node,
            apply,
        });
        self.shared.wake_platform();
    }

    /// Queues a value that replaces the signal value on the UI thread.
    ///
    /// ```rust
    /// use rui_core::reactive::{run_ready_tasks, signal};
    ///
    /// let count = signal(0_u32);
    /// let sender = count.sender();
    /// sender.set(4);
    /// run_ready_tasks();
    /// assert_eq!(count.get(), 4);
    /// ```
    pub fn set(&self, value: T) {
        self.push(Box::new(move |slot: &mut dyn Any| {
            if let Some(target) = slot.downcast_mut::<T>() {
                *target = value;
            }
        }));
    }

    /// Queues a mutation applied to the signal value on the UI thread.
    ///
    /// ```rust
    /// use rui_core::reactive::{run_ready_tasks, signal};
    ///
    /// let count = signal(1_u32);
    /// let sender = count.sender();
    /// sender.update(|value| *value += 2);
    /// run_ready_tasks();
    /// assert_eq!(count.get(), 3);
    /// ```
    pub fn update(&self, f: impl FnOnce(&mut T) + Send + 'static) {
        self.push(Box::new(move |slot: &mut dyn Any| {
            if let Some(target) = slot.downcast_mut::<T>() {
                f(target);
            }
        }));
    }
}

impl<T: 'static> Signal<T> {
    /// Creates a thread-safe sender handle for updating this signal from other
    /// threads or runtimes.
    ///
    /// ```rust
    /// use rui_core::reactive::{run_ready_tasks, signal};
    ///
    /// let count = signal(0_i32);
    /// let sender = count.sender();
    /// sender.set(5);
    /// run_ready_tasks();
    /// assert_eq!(count.get(), 5);
    /// ```
    pub fn sender(&self) -> SignalSender<T>
    where
        T: Send,
    {
        let shared = RT.with(|rt| rt.borrow().shared.clone());
        SignalSender {
            node: self.id,
            shared,
            _marker: PhantomData,
        }
    }
}

/// A resource state produced by [`resource`].
///
/// ```rust
/// use rui_core::reactive::ResourceState;
///
/// let state: ResourceState<u32> = ResourceState::Ready(7);
/// assert_eq!(state, ResourceState::Ready(7));
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ResourceState<T> {
    /// The future has not completed yet.
    #[default]
    Pending,
    /// The future completed with a value.
    Ready(T),
    /// The future failed with an error message.
    Failed(String),
}

/// Handle to an asynchronous value created with [`resource`].
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::{resource, ResourceState};
///
/// let value = resource(|| async { 42_u32 });
/// assert_eq!(value.state(), ResourceState::Ready(42));
/// assert_eq!(value.get(), Some(42));
/// ```
pub struct Resource<T> {
    state: Signal<ResourceState<T>>,
}

impl<T> Copy for Resource<T> {}

impl<T> Clone for Resource<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Resource<T> {
    /// Returns the current state, tracking the observer.
    ///
    /// Panics if the owning scope was disposed; use [`Resource::try_state`] for a
    /// non-panicking lookup.
    ///
    /// ```rust
    /// use rui_core::reactive::{resource, ResourceState};
    ///
    /// let value = resource(|| async { "ok" });
    /// assert_eq!(value.state(), ResourceState::Ready("ok"));
    /// ```
    pub fn state(&self) -> ResourceState<T>
    where
        T: Clone,
    {
        self.state
            .try_get()
            .expect("resource was disposed: its owner is gone or the handle is stale")
    }

    /// Returns the current state, or `None` when the resource was disposed.
    ///
    /// ```rust
    /// use rui_core::reactive::{Owner, resource, ResourceState};
    ///
    /// let owner = Owner::new();
    /// let value = owner.with(|| resource(|| async { 1_u8 }));
    /// assert_eq!(value.try_state(), Some(ResourceState::Ready(1)));
    /// owner.dispose();
    /// assert_eq!(value.try_state(), None);
    /// ```
    pub fn try_state(&self) -> Option<ResourceState<T>>
    where
        T: Clone,
    {
        self.state.try_get()
    }

    /// Returns the value when the resource is ready.
    ///
    /// ```rust
    /// use rui_core::reactive::resource;
    ///
    /// let value = resource(|| async { 1_u8 });
    /// assert_eq!(value.get(), Some(1));
    /// ```
    pub fn get(&self) -> Option<T>
    where
        T: Clone,
    {
        match self.state() {
            ResourceState::Ready(value) => Some(value),
            ResourceState::Pending | ResourceState::Failed(_) => None,
        }
    }

    /// Returns `true` while the resource is pending.
    ///
    /// ```rust
    /// use rui_core::reactive::resource;
    ///
    /// let value = resource(|| async { () });
    /// assert!(!value.is_loading());
    /// ```
    pub fn is_loading(&self) -> bool {
        self.state
            .try_with(|state| matches!(state, ResourceState::Pending))
            .unwrap_or_else(|| {
                panic!("resource was disposed: its owner is gone or the handle is stale")
            })
    }
}

/// Creates a resource signal backed by an async task on the UI thread.
///
/// The loader runs inside an internal effect: signals read while producing the future
/// or while polling it become dependencies, and changing any of them starts a new
/// load. The previous task is cancelled with its run owner, its state switches back
/// to [`ResourceState::Pending`], and results from older loads are discarded even if
/// they complete late.
///
/// ```rust
/// use rui_core::reactive::{resource, ResourceState};
///
/// let answer = resource(|| async { 21_u32 * 2 });
/// assert_eq!(answer.state(), ResourceState::Ready(42));
/// ```
pub fn resource<T, Fut>(f: impl Fn() -> Fut + 'static) -> Resource<T>
where
    T: Clone + 'static,
    Fut: Future<Output = T> + 'static,
{
    let state = signal(ResourceState::Pending);
    let generation = Rc::new(Cell::new(0_u64));
    let generation_effect = generation.clone();
    let _reload = super::graph::effect(move || {
        let current = generation_effect.get().wrapping_add(1);
        generation_effect.set(current);
        state.set(ResourceState::Pending);
        let future = f();
        let generation_task = generation_effect.clone();
        let observer = current_effect_id();
        spawn_deferred_tracked(
            async move {
                let value = future.await;
                if generation_task.get() == current {
                    state.set(ResourceState::Ready(value));
                }
            },
            observer,
        );
    });
    Resource { state }
}
