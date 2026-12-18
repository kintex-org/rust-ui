//! Integration tests for the reactive runtime.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};

use rui_core::reactive::{
    Owner, Prop, ResourceState, Signal, SignalInfo, Store, batch, effect, flush_effects, memo,
    on_cleanup, provide_context, register_platform_waker, resource, run_ready_tasks, signal,
    spawn_local, store_field, untrack, use_context,
};

struct CountingWaker {
    wakes: AtomicUsize,
}

impl Wake for CountingWaker {
    fn wake(self: Arc<Self>) {
        self.wakes.fetch_add(1, Ordering::SeqCst);
    }
}

fn counting_waker() -> (Arc<CountingWaker>, Waker) {
    let state = Arc::new(CountingWaker {
        wakes: AtomicUsize::new(0),
    });
    (state.clone(), Waker::from(state))
}

struct Gate<T> {
    value: Mutex<Option<T>>,
    waker: Mutex<Option<Waker>>,
    dropped: AtomicBool,
}

impl<T> Gate<T> {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            value: Mutex::new(None),
            waker: Mutex::new(None),
            dropped: AtomicBool::new(false),
        })
    }

    fn complete(&self, value: T) {
        *self.value.lock().unwrap_or_else(|e| e.into_inner()) = Some(value);
        let waker = self.waker.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

struct GateFuture<T> {
    gate: Arc<Gate<T>>,
}

impl<T> GateFuture<T> {
    fn new(gate: Arc<Gate<T>>) -> Self {
        Self { gate }
    }
}

impl<T> Future for GateFuture<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        let mut value = self.gate.value.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(value) = value.take() {
            return Poll::Ready(value);
        }
        *self.gate.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(cx.waker().clone());
        match value.take() {
            Some(value) => Poll::Ready(value),
            None => Poll::Pending,
        }
    }
}

impl<T> Drop for GateFuture<T> {
    fn drop(&mut self) {
        self.gate.dropped.store(true, Ordering::SeqCst);
    }
}

fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else if let Some(message) = payload.downcast_ref::<&str>() {
        String::from(*message)
    } else {
        String::from("<non-string panic>")
    }
}

#[test]
fn diamond_dependency_is_glitch_free_and_evaluates_each_node_once() {
    let source = signal(1_i32);
    let left_runs = Rc::new(Cell::new(0_u32));
    let right_runs = Rc::new(Cell::new(0_u32));
    let joined_runs = Rc::new(Cell::new(0_u32));
    let left_counter = left_runs.clone();
    let right_counter = right_runs.clone();
    let joined_counter = joined_runs.clone();
    let left = memo(move || {
        left_counter.set(left_counter.get() + 1);
        source.get() * 2
    });
    let right = memo(move || {
        right_counter.set(right_counter.get() + 1);
        source.get() + 1
    });
    let joined = memo(move || {
        joined_counter.set(joined_counter.get() + 1);
        left.get() + right.get()
    });
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let _effect = effect(move || {
        log.borrow_mut().push(joined.get());
    });
    assert_eq!(&*seen.borrow(), &[4]);
    assert_eq!(left_runs.get(), 1);
    assert_eq!(right_runs.get(), 1);
    assert_eq!(joined_runs.get(), 1);

    source.set(2);
    assert_eq!(&*seen.borrow(), &[4, 7]);
    assert_eq!(left_runs.get(), 2);
    assert_eq!(right_runs.get(), 2);
    assert_eq!(joined_runs.get(), 2);

    batch(|| {
        source.set(10);
        source.set(20);
    });
    assert_eq!(&*seen.borrow(), &[4, 7, 61]);
    assert_eq!(left_runs.get(), 3);
    assert_eq!(right_runs.get(), 3);
    assert_eq!(joined_runs.get(), 3);
}

#[test]
fn memo_only_notifies_dependents_when_the_value_changes() {
    let source = signal(1_i32);
    let parity_runs = Rc::new(Cell::new(0_u32));
    let parity_counter = parity_runs.clone();
    let parity = memo(move || {
        parity_counter.set(parity_counter.get() + 1);
        source.get() % 2
    });
    let downstream_runs = Rc::new(Cell::new(0_u32));
    let downstream_counter = downstream_runs.clone();
    let downstream = memo(move || {
        downstream_counter.set(downstream_counter.get() + 1);
        parity.get() * 10
    });
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let _effect = effect(move || {
        log.borrow_mut().push(downstream.get());
    });
    assert_eq!(&*seen.borrow(), &[10]);
    assert_eq!(parity_runs.get(), 1);
    assert_eq!(downstream_runs.get(), 1);

    source.set(3);
    assert_eq!(&*seen.borrow(), &[10]);
    assert_eq!(parity_runs.get(), 2);
    assert_eq!(downstream_runs.get(), 1);

    source.set(2);
    assert_eq!(&*seen.borrow(), &[10, 0]);
    assert_eq!(parity_runs.get(), 3);
    assert_eq!(downstream_runs.get(), 2);
}

#[test]
fn dynamic_dependencies_replace_old_subscriptions() {
    let flag = signal(true);
    let first = signal(1_i32);
    let second = signal(10_i32);
    let runs = Rc::new(Cell::new(0_u32));
    let run_counter = runs.clone();
    let sum = memo(move || {
        run_counter.set(run_counter.get() + 1);
        if flag.get() {
            first.get()
        } else {
            second.get()
        }
    });
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let _effect = effect(move || {
        log.borrow_mut().push(sum.get());
    });
    assert_eq!(&*seen.borrow(), &[1]);

    first.set(2);
    assert_eq!(&*seen.borrow(), &[1, 2]);
    flag.set(false);
    assert_eq!(&*seen.borrow(), &[1, 2, 10]);
    let runs_after_switch = runs.get();
    first.set(3);
    assert_eq!(&*seen.borrow(), &[1, 2, 10]);
    assert_eq!(runs.get(), runs_after_switch);
    second.set(11);
    assert_eq!(&*seen.borrow(), &[1, 2, 10, 11]);
    assert_eq!(runs.get(), runs_after_switch + 1);

    let tracked = Rc::new(Cell::new(0_u32));
    let tracked_counter = tracked.clone();
    let _observer = effect(move || {
        let value = untrack(|| first.get());
        let _ = value;
        tracked_counter.set(tracked_counter.get() + 1);
    });
    let tracked_after_setup = tracked.get();
    first.set(4);
    assert_eq!(tracked.get(), tracked_after_setup);
}

#[test]
fn batch_coalesces_cascading_effects_and_flush_is_public() {
    let trigger = signal(0_i32);
    let middle = signal(0_i32);
    let result = signal(0_i32);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let _first = effect(move || {
        let value = trigger.get();
        if value > 0 {
            middle.set(value * 2);
        }
    });
    let _second = effect(move || {
        result.set(middle.get() + 1);
    });
    let log_effect = seen.clone();
    let _third = effect(move || {
        log_effect.borrow_mut().push(result.get());
    });
    assert_eq!(&*seen.borrow(), &[1]);

    batch(|| {
        trigger.set(1);
        trigger.set(2);
        trigger.set(3);
    });
    assert_eq!(middle.get(), 6);
    assert_eq!(result.get(), 7);
    assert_eq!(&*seen.borrow(), &[1, 7]);
    flush_effects();
    assert_eq!(&*seen.borrow(), &[1, 7]);
}

#[test]
fn deterministic_effect_order_follows_creation() {
    let source = signal(0_i32);
    let log = Rc::new(RefCell::new(Vec::new()));
    let first_log = log.clone();
    let _first = effect(move || {
        let value = source.get();
        first_log.borrow_mut().push(("first", value));
    });
    let second_log = log.clone();
    let _second = effect(move || {
        let value = source.get();
        second_log.borrow_mut().push(("second", value));
    });
    assert_eq!(&*log.borrow(), &[("first", 0), ("second", 0)]);
    source.set(1);
    assert_eq!(
        &*log.borrow(),
        &[("first", 0), ("second", 0), ("first", 1), ("second", 1),]
    );
}

#[test]
fn effect_runs_in_child_owner_sees_creation_context_and_cleans_before_rerun() {
    let owner = Owner::new();
    let trigger = signal(0_i32);
    let cleanups = Rc::new(Cell::new(0_u32));
    let context_log = Rc::new(RefCell::new(Vec::new()));
    let weak_log: Rc<RefCell<Vec<Weak<()>>>> = Rc::new(RefCell::new(Vec::new()));
    owner.with(|| {
        provide_context(77_u32);
        let cleanup_counter = cleanups.clone();
        let context_log = context_log.clone();
        let weak_log = weak_log.clone();
        let _effect = effect(move || {
            let value = trigger.get();
            context_log.borrow_mut().push((value, use_context::<u32>()));
            let temp = signal(Rc::new(()));
            weak_log.borrow_mut().push(Rc::downgrade(&temp.get()));
            let cleanup = cleanup_counter.clone();
            on_cleanup(move || cleanup.set(cleanup.get() + 1));
        });
    });
    assert_eq!(*context_log.borrow(), vec![(0, Some(77))]);
    assert_eq!(cleanups.get(), 0);
    assert!(weak_log.borrow()[0].upgrade().is_some());

    trigger.set(1);
    assert_eq!(cleanups.get(), 1);
    assert_eq!(*context_log.borrow(), vec![(0, Some(77)), (1, Some(77))]);
    assert!(weak_log.borrow()[0].upgrade().is_none());
    assert!(weak_log.borrow()[1].upgrade().is_some());

    owner.dispose();
    assert_eq!(cleanups.get(), 2);
    assert!(weak_log.borrow()[1].upgrade().is_none());
}

#[test]
fn nested_effects_are_disposed_with_the_outer_run_owner() {
    let outer = signal(0_i32);
    let inner_trigger = signal(0_i32);
    let inner_runs = Rc::new(Cell::new(0_u32));
    let inner_cleanups = Rc::new(Cell::new(0_u32));
    let runs = inner_runs.clone();
    let cleanups = inner_cleanups.clone();
    let _outer = effect(move || {
        let _ = outer.get();
        let runs = runs.clone();
        let cleanups = cleanups.clone();
        let _inner = effect(move || {
            let _ = inner_trigger.get();
            runs.set(runs.get() + 1);
            let cleanups = cleanups.clone();
            on_cleanup(move || cleanups.set(cleanups.get() + 1));
        });
    });
    assert_eq!(inner_runs.get(), 1);
    assert_eq!(inner_cleanups.get(), 0);

    inner_trigger.set(1);
    assert_eq!(inner_runs.get(), 2);
    assert_eq!(inner_cleanups.get(), 1);

    outer.set(1);
    assert_eq!(inner_runs.get(), 3);
    assert_eq!(inner_cleanups.get(), 2);

    inner_trigger.set(2);
    assert_eq!(inner_runs.get(), 4);
    assert_eq!(inner_cleanups.get(), 3);
}

#[test]
fn effect_loop_is_stopped_with_a_diagnostic_and_runtime_recovers() {
    let count = signal(0_u32);
    let trigger = signal(false);
    let handle = effect(move || {
        if trigger.get() {
            count.set(count.get() + 1);
        }
    })
    .named("increment");
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        trigger.set(true);
    }));
    let message = panic_message(result.expect_err("loop must panic"));
    assert!(message.contains("reactive loop"), "{message}");
    assert!(message.contains("increment"), "{message}");
    assert!(handle.is_disposed());

    count.set(500);
    assert_eq!(count.get(), 500);

    let other = signal(0_u32);
    let seen = Rc::new(Cell::new(0_u32));
    let log = seen.clone();
    let _effect = effect(move || log.set(other.get()));
    other.set(9);
    assert_eq!(seen.get(), 9);
}

#[test]
fn panic_in_effect_or_batch_leaves_runtime_usable() {
    let trigger = signal(0_u32);
    let handle = effect(move || {
        if trigger.get() == 1 {
            panic!("effect exploded");
        }
    });
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        trigger.set(1);
    }));
    let message = panic_message(result.expect_err("effect panics"));
    assert!(message.contains("effect exploded"));
    handle.dispose();

    let batch_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        batch(|| {
            trigger.set(2);
            panic!("batch exploded");
        });
    }));
    assert!(batch_result.is_err());
    assert_eq!(trigger.get(), 2);

    let source = signal(0_u32);
    let seen = Rc::new(Cell::new(0_u32));
    let log = seen.clone();
    let _effect = effect(move || log.set(source.get()));
    source.set(4);
    assert_eq!(seen.get(), 4);
}

#[test]
fn owner_dispose_frees_nodes_children_tasks_and_stale_handles_are_safe() {
    let parent = Owner::new();
    let child = parent.child();
    let grandchild = child.child();
    let marker = Rc::new(());
    let weak_marker = Rc::downgrade(&marker);
    let child_signal = child.with(|| signal(marker));
    let grand_marker = Rc::new(());
    let weak_grand = Rc::downgrade(&grand_marker);
    let grand_signal = grandchild.with(|| signal(grand_marker));
    let cleaned = Rc::new(Cell::new(false));
    let cleanup_flag = cleaned.clone();
    child.with(move || on_cleanup(move || cleanup_flag.set(true)));
    let child_memo = child.with(|| {
        let source = signal(3_i32);
        memo(move || source.get() * 2)
    });

    assert!(child_signal.try_get().is_some());
    assert_eq!(child_memo.try_get(), Some(6));
    parent.dispose();
    assert!(child.is_disposed());
    assert!(grandchild.is_disposed());
    assert!(cleaned.get());
    assert!(weak_marker.upgrade().is_none());
    assert!(weak_grand.upgrade().is_none());

    let signal_panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = child_signal.get();
    }));
    assert!(panic_message(signal_panic.expect_err("disposed signal")).contains("disposed"));
    assert_eq!(child_signal.try_get(), None);
    assert!(child_signal.try_with(|_value| ()).is_none());
    assert!(!child_signal.try_set(Rc::new(())));
    assert!(!child_signal.try_update(|_| {}));

    let memo_panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = child_memo.get();
    }));
    assert!(panic_message(memo_panic.expect_err("disposed memo")).contains("disposed"));
    assert_eq!(child_memo.try_get(), None);
    assert_eq!(child_memo.try_get_untracked(), None);
    assert_eq!(grand_signal.try_get(), None);

    let old_owner = Owner::new();
    let old = old_owner.with(|| signal(7_i32));
    old_owner.dispose();
    let fresh = signal(99_i32);
    assert_eq!(fresh.get(), 99);
    assert_eq!(old.try_get(), None);
    assert_eq!(old.try_get_untracked(), None);
}

#[test]
fn explicit_effect_dispose_stops_reruns_and_releases_run_owner() {
    let source = signal(0_i32);
    let runs = Rc::new(Cell::new(0_u32));
    let cleanups = Rc::new(Cell::new(0_u32));
    let runs_counter = runs.clone();
    let cleanup_counter = cleanups.clone();
    let weak_log: Rc<RefCell<Vec<Weak<()>>>> = Rc::new(RefCell::new(Vec::new()));
    let weak_log_clone = weak_log.clone();
    let handle = effect(move || {
        let _ = source.get();
        runs_counter.set(runs_counter.get() + 1);
        let temp = signal(Rc::new(()));
        weak_log_clone.borrow_mut().push(Rc::downgrade(&temp.get()));
        let cleanup = cleanup_counter.clone();
        on_cleanup(move || cleanup.set(cleanup.get() + 1));
    });
    source.set(1);
    assert_eq!(runs.get(), 2);
    assert_eq!(cleanups.get(), 1);
    assert!(weak_log.borrow()[0].upgrade().is_none());
    assert!(weak_log.borrow()[1].upgrade().is_some());

    handle.dispose();
    assert!(handle.is_disposed());
    assert_eq!(cleanups.get(), 2);
    assert!(weak_log.borrow()[1].upgrade().is_none());
    source.set(2);
    assert_eq!(runs.get(), 2);
    handle.dispose();
}

#[test]
fn debug_names_and_owner_signal_listing_feed_inspect_state() {
    let owner = Owner::new();
    let (count, hidden, opaque) = owner.with(|| {
        let count = signal(3_i32).named("count");
        let hidden = signal(String::from("x")).with_name("hidden");
        let opaque = signal(());
        (count, hidden, opaque)
    });
    let infos = owner.signals();
    assert_eq!(infos.len(), 3);
    let count_info = infos
        .iter()
        .find(|info| info.name.as_deref() == Some("count"))
        .expect("named count");
    assert_eq!(count_info.debug_value.as_deref(), Some("3"));
    let hidden_info = infos
        .iter()
        .find(|info| info.name.as_deref() == Some("hidden"))
        .expect("named hidden");
    assert_eq!(hidden_info.debug_value, None);
    assert!(infos.iter().any(|info| info.name.is_none()));

    count.set(10);
    assert_eq!(count.name().as_deref(), Some("count"));
    assert_eq!(
        count.info().expect("alive").debug_value.as_deref(),
        Some("10")
    );
    let _memo = owner.with(|| memo(|| 1_i8).named("derived"));
    let _effect = owner.with(|| effect(|| {}).named("sync"));
    assert_eq!(owner.signals().len(), 3);
    assert!(hidden.try_get().is_some());
    assert!(opaque.try_get().is_some());

    owner.dispose();
    assert!(owner.signals().is_empty());
    assert_eq!(count.info(), None);
    assert_eq!(count.name(), None);
}

#[derive(Clone)]
struct CounterStore {
    count: Signal<i32>,
    label: Signal<String>,
}

impl CounterStore {
    fn new(count: i32, label: String) -> Self {
        Self {
            count: store_field("Counter.count", count),
            label: store_field("Counter.label", label),
        }
    }
}

impl Store for CounterStore {
    fn signals(&self) -> Vec<SignalInfo> {
        [self.count.info(), self.label.info()]
            .into_iter()
            .flatten()
            .collect()
    }
}

#[test]
fn store_field_supports_derived_store_expansion() {
    let owner = Owner::new();
    let store = owner.with(|| CounterStore::new(2, String::from("two")));
    assert_eq!(store.count.get(), 2);
    assert_eq!(store.label.get(), "two");
    assert_eq!(store.signals().len(), 2);
    store.count.set(5);
    let store_infos = store.signals();
    let count_info = store_infos
        .iter()
        .find(|info| info.name.as_deref() == Some("Counter.count"))
        .expect("store field name");
    assert_eq!(count_info.debug_value.as_deref(), Some("5"));
    let owner_infos = owner.signals();
    assert_eq!(owner_infos.len(), 2);
    assert!(owner_infos[0].name.as_deref() == Some("Counter.count"));
    owner.dispose();
    assert_eq!(store.count.try_get(), None);
    assert_eq!(store.label.try_get(), None);
}

#[test]
fn spawn_local_wakes_from_another_thread_and_uses_platform_waker() {
    let (platform, waker) = counting_waker();
    register_platform_waker(waker);
    let gate = Gate::new();
    let result = signal(0_i32);
    let seen = Rc::new(Cell::new(0_i32));
    let log = seen.clone();
    let _effect = effect(move || log.set(result.get()));

    let task_gate = gate.clone();
    spawn_local(async move {
        let value = GateFuture::new(task_gate).await;
        result.set(value);
    });
    assert_eq!(result.get(), 0);

    let thread_gate = gate.clone();
    let handle = std::thread::spawn(move || {
        thread_gate.complete(42);
    });
    handle.join().expect("waker thread");
    assert!(platform.wakes.load(Ordering::SeqCst) > 0);
    assert_eq!(result.get(), 0);

    run_ready_tasks();
    assert_eq!(result.get(), 42);
    assert_eq!(seen.get(), 42);
    assert!(gate.dropped.load(Ordering::SeqCst));
}

#[test]
fn spawn_local_task_is_cancelled_with_its_owner() {
    let gate = Gate::new();
    let owner = Owner::new();
    owner.with(|| {
        let task_gate = gate.clone();
        spawn_local(async move {
            let _ = GateFuture::new(task_gate).await;
        });
    });
    assert!(!gate.dropped.load(Ordering::SeqCst));
    owner.dispose();
    assert!(gate.dropped.load(Ordering::SeqCst));

    gate.complete(1);
    run_ready_tasks();
    assert!(owner.is_disposed());
}

#[test]
fn resource_reloads_when_reads_change_sync_and_async() {
    let sync_source = signal(2_i32);
    let sync_value = resource(move || {
        let value = sync_source.get();
        async move { value * 2 }
    });
    assert_eq!(sync_value.state(), ResourceState::Ready(4));
    sync_source.set(5);
    assert_eq!(sync_value.state(), ResourceState::Ready(10));
    sync_source.set(6);
    assert_eq!(sync_value.state(), ResourceState::Ready(12));

    let async_source = signal(3_i32);
    let async_value = resource(move || async move { async_source.get() * 3 });
    assert_eq!(async_value.state(), ResourceState::Ready(9));
    async_source.set(4);
    assert_eq!(async_value.state(), ResourceState::Ready(12));
    async_source.set(5);
    assert_eq!(async_value.state(), ResourceState::Ready(15));
}

#[test]
fn resource_discards_stale_results_after_reload() {
    let source = signal(1_i32);
    let gates = Rc::new(RefCell::new(VecDeque::new()));
    let first = Gate::new();
    let second = Gate::new();
    gates.borrow_mut().push_back(first.clone());
    gates.borrow_mut().push_back(second.clone());
    let gates_loader = gates.clone();
    let value = resource(move || {
        let offset = source.get();
        let gate = gates_loader
            .borrow_mut()
            .pop_front()
            .expect("prepared gate");
        async move { GateFuture::new(gate).await + offset }
    });
    assert_eq!(value.try_state(), Some(ResourceState::Pending));

    source.set(2);
    assert!(first.dropped.load(Ordering::SeqCst));
    assert_eq!(value.try_state(), Some(ResourceState::Pending));

    first.complete(100);
    run_ready_tasks();
    assert_eq!(value.try_state(), Some(ResourceState::Pending));

    second.complete(5);
    run_ready_tasks();
    assert_eq!(value.try_state(), Some(ResourceState::Ready(7)));
}

#[test]
fn send_handle_brings_values_from_another_thread_into_a_signal() {
    let (platform, waker) = counting_waker();
    register_platform_waker(waker);
    let count = signal(0_i32);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let _effect = effect(move || log.borrow_mut().push(count.get()));
    let sender = count.sender();

    let handle = std::thread::spawn(move || {
        sender.set(7);
        sender.update(|value| *value += 1);
    });
    handle.join().expect("sender thread");
    assert!(platform.wakes.load(Ordering::SeqCst) > 0);
    assert_eq!(count.get(), 0);

    run_ready_tasks();
    assert_eq!(count.get(), 8);
    assert_eq!(&*seen.borrow(), &[0, 8]);

    let disposed_owner = Owner::new();
    let disposed_signal = disposed_owner.with(|| signal(0_i32));
    let stale_sender = disposed_signal.sender();
    disposed_owner.dispose();
    stale_sender.set(99);
    run_ready_tasks();
    assert_eq!(disposed_signal.try_get(), None);
}

struct YieldOnce {
    yielded: bool,
}

impl YieldOnce {
    fn new() -> Self {
        Self { yielded: false }
    }
}

impl Future for YieldOnce {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.yielded {
            Poll::Ready(())
        } else {
            self.yielded = true;
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }
}

struct BusyRequeueProbe {
    phase: u8,
    platform: Arc<CountingWaker>,
    observed: Rc<Cell<bool>>,
}

impl Future for BusyRequeueProbe {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        match self.phase {
            0 => {
                self.phase = 1;
                cx.waker().wake_by_ref();
                Poll::Pending
            }
            1 => {
                self.phase = 2;
                cx.waker().wake_by_ref();
                let before = self.platform.wakes.load(Ordering::SeqCst);
                run_ready_tasks();
                let after = self.platform.wakes.load(Ordering::SeqCst);
                self.observed.set(after > before);
                Poll::Ready(())
            }
            _ => Poll::Ready(()),
        }
    }
}

#[test]
fn run_ready_tasks_requeues_unpolled_tasks_and_wakes_platform() {
    let (platform, waker) = counting_waker();
    register_platform_waker(waker);
    let completed = Rc::new(Cell::new(0_usize));
    for _ in 0..1_025 {
        let completed = completed.clone();
        spawn_local(async move {
            YieldOnce::new().await;
            completed.set(completed.get() + 1);
        });
    }
    assert_eq!(completed.get(), 0);
    let wakes_before = platform.wakes.load(Ordering::SeqCst);

    run_ready_tasks();
    assert_eq!(completed.get(), 1_024);
    assert!(platform.wakes.load(Ordering::SeqCst) > wakes_before);

    run_ready_tasks();
    assert_eq!(completed.get(), 1_025);
}

#[test]
fn run_ready_tasks_wakes_platform_when_requeueing_busy_task() {
    let (platform, waker) = counting_waker();
    register_platform_waker(waker);
    let observed = Rc::new(Cell::new(false));
    spawn_local(BusyRequeueProbe {
        phase: 0,
        platform: platform.clone(),
        observed: observed.clone(),
    });
    run_ready_tasks();
    assert!(
        observed.get(),
        "requeueing the currently running task must wake the platform"
    );
}

#[test]
fn more_than_ten_thousand_effects_on_one_signal_complete_without_loop_panic() {
    let owner = Owner::new();
    let source = signal(0_u32);
    let runs = Rc::new(Cell::new(0_u32));
    let _effects = owner.with(|| {
        (0..10_001_u32)
            .map(|_| {
                let runs = runs.clone();
                effect(move || {
                    let _ = source.get();
                    runs.set(runs.get() + 1);
                })
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(runs.get(), 10_001);
    source.set(1);
    assert_eq!(runs.get(), 20_002);
    owner.dispose();
}

#[test]
fn loop_that_keeps_creating_effects_is_still_detected() {
    let trigger = signal(0_u32);
    let created = Rc::new(Cell::new(0_u32));
    let created_counter = created.clone();
    let handle = effect(move || {
        if trigger.get() == 0 {
            return;
        }
        let counter = created_counter.clone();
        effect(move || {
            let value = trigger.get();
            counter.set(counter.get() + 1);
            if value < u32::MAX {
                trigger.set(value + 1);
            }
        });
    })
    .named("spawner");

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        trigger.set(1);
    }));
    let message = panic_message(result.expect_err("loop must panic"));
    assert!(message.contains("reactive loop"), "{message}");
    assert!(created.get() > 0);
    assert!(handle.is_disposed());

    let recovered = signal(0_u32);
    let seen = Rc::new(Cell::new(0_u32));
    let log = seen.clone();
    let _effect = effect(move || log.set(recovered.get()));
    recovered.set(7);
    assert_eq!(seen.get(), 7);
}

#[test]
fn effects_created_during_flush_expand_the_total_run_limit() {
    const ROWS: usize = 5_000;
    let owner = Owner::new();
    owner.with(|| {
        let build = signal(false);
        let broadcast = signal(false);
        let row_version = signal(0_u32);
        let row_runs = Rc::new(Cell::new(0_u32));
        let built = Rc::new(Cell::new(false));
        let row_handles = Rc::new(RefCell::new(Vec::with_capacity(ROWS)));

        let build_runs = row_runs.clone();
        let build_built = built.clone();
        let build_handles = row_handles.clone();
        let _builder = effect(move || {
            if !build.get() || build_built.replace(true) {
                return;
            }
            for _ in 0..ROWS {
                let row_runs = build_runs.clone();
                let handle = effect(move || {
                    let _ = row_version.get();
                    row_runs.set(row_runs.get() + 1);
                });
                build_handles.borrow_mut().push(handle);
            }
        });
        let _setter = effect(move || {
            if broadcast.get() {
                row_version.set(1);
            }
        });

        batch(|| {
            build.set(true);
            broadcast.set(true);
        });

        assert_eq!(row_handles.borrow().len(), ROWS);
        assert_eq!(row_runs.get(), (ROWS * 2) as u32);
    });
    owner.dispose();
}

#[test]
fn memo_runs_in_origin_owner_context_and_disposes_run_owner_before_recompute() {
    let owner = Owner::new();
    let other = Owner::new();
    let source = signal(0_i32);
    let cleanups = Rc::new(Cell::new(0_u32));
    let context_log = Rc::new(RefCell::new(Vec::new()));
    let weak_log: Rc<RefCell<Vec<Weak<()>>>> = Rc::new(RefCell::new(Vec::new()));

    let memo_handle = {
        let cleanups = cleanups.clone();
        let context_log = context_log.clone();
        let weak_log = weak_log.clone();
        owner.with(|| {
            provide_context(77_u32);
            memo(move || {
                let value = source.get();
                context_log.borrow_mut().push((value, use_context::<u32>()));
                let temp = signal(Rc::new(()));
                weak_log.borrow_mut().push(Rc::downgrade(&temp.get()));
                let cleanup = cleanups.clone();
                on_cleanup(move || cleanup.set(cleanup.get() + 1));
                value * 2
            })
        })
    };

    assert_eq!(*context_log.borrow(), vec![(0, Some(77))]);
    assert_eq!(cleanups.get(), 0);
    assert_eq!(owner.signals().len(), 0);
    assert!(weak_log.borrow()[0].upgrade().is_some());

    other.with(|| {
        provide_context(99_u32);
        source.set(1);
        assert_eq!(memo_handle.get(), 2);
    });
    assert_eq!(cleanups.get(), 1);
    assert_eq!(*context_log.borrow(), vec![(0, Some(77)), (1, Some(77))]);
    assert!(weak_log.borrow()[0].upgrade().is_none());
    assert!(weak_log.borrow()[1].upgrade().is_some());

    source.set(2);
    assert_eq!(memo_handle.get_untracked(), 4);
    assert_eq!(cleanups.get(), 2);
    assert_eq!(context_log.borrow().last().copied(), Some((2, Some(77))));
    assert!(weak_log.borrow()[1].upgrade().is_none());
    assert!(weak_log.borrow()[2].upgrade().is_some());

    owner.dispose();
    assert_eq!(cleanups.get(), 3);
    assert!(weak_log.borrow()[2].upgrade().is_none());
    other.dispose();
}

#[test]
fn effect_stops_checking_deps_after_first_change() {
    let selected = signal(true);
    let details_source = signal(Some(1_i32));
    let details = memo(move || {
        details_source
            .get()
            .expect("details must not be refreshed while deselected")
    });
    let log = Rc::new(RefCell::new(Vec::new()));
    let log_effect = log.clone();
    let _effect = effect(move || {
        if selected.get() {
            log_effect.borrow_mut().push(Some(details.get()));
        } else {
            log_effect.borrow_mut().push(None);
        }
    });
    assert_eq!(&*log.borrow(), &[Some(1)]);

    batch(|| {
        selected.set(false);
        details_source.set(None);
    });
    assert_eq!(&*log.borrow(), &[Some(1), None]);
}

#[test]
fn memo_stops_checking_deps_after_first_change() {
    let selected = signal(true);
    let details_source = signal(Some(1_i32));
    let details = memo(move || {
        details_source
            .get()
            .expect("details must not be refreshed while deselected")
    });
    let outer = memo(move || {
        if selected.get() {
            Some(details.get())
        } else {
            None
        }
    });
    assert_eq!(outer.get(), Some(1));

    batch(|| {
        selected.set(false);
        details_source.set(None);
    });
    assert_eq!(outer.get(), None);
}

#[test]
fn effect_is_rescheduled_when_initial_read_memo_becomes_dirty() {
    let source = signal(0_i32);
    let derived = memo(move || source.get() + 1);
    let log = Rc::new(RefCell::new(Vec::new()));
    let did_set = Rc::new(Cell::new(false));
    let log_effect = log.clone();
    let did_set_effect = did_set.clone();
    let _effect = effect(move || {
        let value = derived.get();
        log_effect.borrow_mut().push(value);
        if !did_set_effect.replace(true) {
            source.set(10);
        }
    });
    assert_eq!(&*log.borrow(), &[1, 11]);
    assert_eq!(derived.get_untracked(), 11);
}

#[test]
fn spawn_local_poll_does_not_track_reads_to_surrounding_observer() {
    let trigger = signal(0_i32);
    let other = signal(0_i32);
    let runs = Rc::new(Cell::new(0_u32));
    let runs_effect = runs.clone();
    let _effect = effect(move || {
        let _ = trigger.get();
        runs_effect.set(runs_effect.get() + 1);
        spawn_local(async move {
            let _ = other.get();
        });
    });
    assert_eq!(runs.get(), 1);

    other.set(1);
    assert_eq!(runs.get(), 1);

    trigger.set(1);
    assert_eq!(runs.get(), 2);
}

#[test]
fn register_platform_waker_wakes_immediately_for_pending_ready_task() {
    spawn_local(async {
        YieldOnce::new().await;
    });
    let (platform, waker) = counting_waker();
    register_platform_waker(waker);
    assert!(platform.wakes.load(Ordering::SeqCst) > 0);
    run_ready_tasks();
}

#[test]
fn register_platform_waker_wakes_immediately_for_pending_remote_update() {
    let value = signal(0_i32);
    let sender = value.sender();
    sender.set(3);
    let (platform, waker) = counting_waker();
    register_platform_waker(waker);
    assert!(platform.wakes.load(Ordering::SeqCst) > 0);
    run_ready_tasks();
    assert_eq!(value.get(), 3);
}

#[test]
fn dropping_last_owner_handle_disposes_scope_with_effects_like_without() {
    let source = signal(0_i32);
    let runs = Rc::new(Cell::new(0_u32));
    let cleanups = Rc::new(Cell::new(0_u32));
    let weak_marker;
    {
        let owner = Owner::new();
        let marker = Rc::new(());
        weak_marker = Rc::downgrade(&marker);
        let runs_effect = runs.clone();
        let cleanups_owner = cleanups.clone();
        owner.with(move || {
            let _marker_signal = signal(marker);
            let _effect = effect(move || {
                let _ = source.get();
                runs_effect.set(runs_effect.get() + 1);
            });
            on_cleanup(move || cleanups_owner.set(cleanups_owner.get() + 1));
        });
    }
    assert_eq!(runs.get(), 1);
    assert_eq!(cleanups.get(), 1);
    assert!(weak_marker.upgrade().is_none());

    source.set(5);
    assert_eq!(runs.get(), 1);

    let plain_cleanups = Rc::new(Cell::new(0_u32));
    let plain_flag = plain_cleanups.clone();
    {
        let owner = Owner::new();
        owner.with(move || {
            on_cleanup(move || plain_flag.set(plain_flag.get() + 1));
        });
    }
    assert_eq!(plain_cleanups.get(), 1);
}

#[test]
fn prop_with_borrows_and_tracks_reactive_reads() {
    let value = signal(String::from("abc"));
    let prop: Prop<String> = Prop::signal(value);
    let lazy = signal(0_u32);
    let lazy_prop: Prop<u32> = Prop::closure(move || lazy.get() + 1);

    let runs = Rc::new(Cell::new(0_u32));
    let runs_seen = runs.clone();
    let _effect = effect(move || {
        let _ = prop.with(|text| text.len());
        let _ = lazy_prop.with(|number| *number);
        runs_seen.set(runs_seen.get() + 1);
    });
    assert_eq!(runs.get(), 1);

    value.set(String::from("updated"));
    assert_eq!(runs.get(), 2);
    lazy.set(4);
    assert_eq!(runs.get(), 3);
}

#[test]
fn prop_with_untracked_does_not_subscribe() {
    let value = signal(1_u32);
    let prop: Prop<u32> = Prop::signal(value);
    let proxy = signal(0_u32);
    let proxy_prop: Prop<u32> = Prop::closure(move || proxy.get());
    let prop_in_effect = prop.clone();
    let proxy_in_effect = proxy_prop.clone();

    let runs = Rc::new(Cell::new(0_u32));
    let runs_seen = runs.clone();
    let _effect = effect(move || {
        let _ = prop_in_effect.with_untracked(|number| *number);
        let _ = proxy_in_effect.with_untracked(|number| *number);
        runs_seen.set(runs_seen.get() + 1);
    });
    assert_eq!(runs.get(), 1);

    value.set(2);
    proxy.set(3);
    assert_eq!(runs.get(), 1);
    assert_eq!(prop.with(|number| *number), 2);
    assert_eq!(proxy_prop.with_untracked(|number| *number), 3);
    assert_eq!(Prop::value(9_u32).with_untracked(|number| *number), 9);
    assert_eq!(Prop::value(8_u32).with(|number| *number), 8);
}
