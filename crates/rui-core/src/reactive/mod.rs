//! Fine-grained reactivity: signals, memos, effects, resources, and ownership.
//!
//! The runtime is thread-local and intended for the UI thread. `Signal` and `Memo`
//! are `Copy` handles into a generational arena, so they can be moved into closures
//! freely while stale handles are rejected with a clear message or `try_` methods.
//!
//! Signals, memos, effects, and spawned tasks belong to the current [`Owner`]. Disposing
//! an owner releases its reactive nodes, cancels its tasks, disposes child owners, and
//! runs registered cleanups. Memos are glitch-free: dependents re-run only when a value
//! actually changed and diamond graphs evaluate each node at most once.
//!
//! Effects run synchronously after the outermost [`batch`] completes; event dispatch
//! such as `UiTree::handle_event` wraps its work in a batch. Each effect execution runs
//! inside a dedicated child owner that is disposed before the next run, while context
//! lookup still sees the creation site. The executor uses a real [`std::task::Waker`]:
//! register the platform waker via [`register_platform_waker`] (usually with
//! `Platform::waker()`) and call [`run_ready_tasks`] from `AppHandler::wakeup`. The same
//! wakeup path applies updates queued by a [`SignalSender`] from another thread.
//!
//! `#[derive(Store)]` (implemented by `rui-macros`) expands each field to a named signal
//! created with [`store_field`] or [`store_field_opaque`] and implements [`Store`] so
//! the inspect `state` view can list field names and debug values; see [`store_field`]
//! for the expected expansion.
//!
//! # Example
//!
//! ```rust
//! use rui_core::reactive::{effect, signal};
//! use std::cell::Cell;
//! use std::rc::Rc;
//!
//! let count = signal(0_i32);
//! let seen = Rc::new(Cell::new(0));
//! let seen_in_effect = seen.clone();
//! let _effect = effect(move || seen_in_effect.set(count.get()));
//! count.set(3);
//! assert_eq!(seen.get(), 3);
//! ```

mod arena;
mod executor;
mod graph;
mod owner;
mod props;

pub(crate) use arena::EntityId;
pub(crate) use executor::wake_platform;
pub use executor::{
    Resource, ResourceState, SignalSender, register_platform_waker, resource, run_ready_tasks,
    spawn_local,
};
pub use graph::{
    Effect, Memo, Signal, SignalInfo, SignalObserver, Store, batch, effect, flush_effects, memo,
    signal, store_field, store_field_opaque, untrack,
};
pub(crate) use graph::{
    release_unobserved_signal, replace_observer_deps, run_observed_versions,
    signal_subscriber_count,
};
pub(crate) use owner::WeakOwner;
pub use owner::{Owner, on_cleanup, provide_context, use_context};
pub use props::{
    AttrClosureTag, AttrMemoTag, AttrSignalTag, AttrTag, AttrValue, Callback, CallbackTag,
    ClosureTag, FnArgTag, FnZeroTag, ImageClosureTag, ImageSrcTag, IntoCallback, IntoProp, MemoTag,
    Prop, PropTag, SignalTag, StrTag, ValueTag,
};
