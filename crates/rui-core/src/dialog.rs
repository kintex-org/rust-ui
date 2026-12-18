//! UI-thread-bound file dialog requests.
//!
//! Event handlers and reactive tasks usually have no `&mut dyn Platform` at
//! hand, so this module provides free functions that queue open and save dialog
//! requests on the UI thread. An application runner activates the queue with
//! [`DialogQueueGuard`], drains it wherever it flushes window commands and
//! after wakeups via [`drain_dialog_requests`], and dispatches each request to
//! [`Platform::open_file_dialog`] or [`Platform::save_file_dialog`]. Every
//! successfully queued request also wakes the registered platform waker, so
//! re-entrant callbacks and tasks do not wait for an unrelated input event.
//! Without a running app on the thread the callback receives
//! [`PlatformError::Unsupported`] immediately; when the last guard drops,
//! still-queued requests fail with [`PlatformError::Dialog`].
//!
//! The queue is thread-local because [`OpenDialogCallback`] and
//! [`SaveDialogCallback`] are not `Send`: callbacks are invoked on the thread
//! that queued them, and only plain result data crosses to native worker
//! threads inside the platform backend. No queue borrow is ever held while a
//! callback runs, so callbacks may re-enter these functions.
//!
//! # Example
//!
//! ```rust
//! use rui_core::dialog::{DialogQueueGuard, open_file_dialog, take_dialog_requests};
//! use rui_core::traits::OpenDialogOptions;
//!
//! let guard = DialogQueueGuard::new();
//! open_file_dialog(OpenDialogOptions::default(), Box::new(|_result| {}));
//! assert_eq!(take_dialog_requests().len(), 1);
//! drop(guard); // fails requests that are still queued
//! ```

use std::cell::RefCell;
use std::collections::VecDeque;
use std::marker::PhantomData;
use std::rc::Rc;

use crate::traits::{
    OpenDialogCallback, OpenDialogOptions, Platform, PlatformError, SaveDialogCallback,
    SaveDialogOptions,
};

/// One queued file dialog request with its options and parked callback.
///
/// # Example
///
/// ```rust
/// use rui_core::dialog::DialogRequest;
/// use rui_core::traits::OpenDialogOptions;
///
/// let request = DialogRequest::Open(OpenDialogOptions::default(), Box::new(|_result| {}));
/// assert!(matches!(request, DialogRequest::Open(..)));
/// ```
pub enum DialogRequest {
    /// Open-file dialog request.
    Open(OpenDialogOptions, OpenDialogCallback),
    /// Save-file dialog request.
    Save(SaveDialogOptions, SaveDialogCallback),
}

impl DialogRequest {
    /// Invokes the parked callback with the given error.
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::cell::RefCell;
    /// use std::rc::Rc;
    ///
    /// use rui_core::dialog::DialogRequest;
    /// use rui_core::traits::{OpenDialogOptions, PlatformError};
    ///
    /// let result = Rc::new(RefCell::new(None));
    /// let slot = Rc::clone(&result);
    /// let request = DialogRequest::Open(
    ///     OpenDialogOptions::default(),
    ///     Box::new(move |r| *slot.borrow_mut() = Some(r)),
    /// );
    /// request.fail(PlatformError::Dialog(String::from("closed")));
    /// assert!(matches!(
    ///     result.borrow().as_ref(),
    ///     Some(Err(PlatformError::Dialog(_)))
    /// ));
    /// ```
    pub fn fail(self, error: PlatformError) {
        match self {
            Self::Open(_, callback) => callback(Err(error)),
            Self::Save(_, callback) => callback(Err(error)),
        }
    }
}

struct DialogState {
    queue: VecDeque<DialogRequest>,
    active: usize,
}

thread_local! {
    static STATE: RefCell<DialogState> = const {
        RefCell::new(DialogState {
            queue: VecDeque::new(),
            active: 0,
        })
    };
}

/// Error reported when no application runner owns the queue on this thread.
fn unsupported_error() -> PlatformError {
    PlatformError::Unsupported(String::from("file dialogs require a running app"))
}

/// Error reported for requests still queued when the owning app shuts down.
fn shutdown_error() -> PlatformError {
    PlatformError::Dialog(String::from(
        "the application exited before the dialog request was dispatched",
    ))
}

/// Queues `request` when the queue is active, or hands it back for an
/// immediate failure. The queue borrow ends before the caller runs any
/// callback.
fn enqueue(request: DialogRequest) -> Result<(), DialogRequest> {
    let result = STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state.active > 0 {
            state.queue.push_back(request);
            Ok(())
        } else {
            Err(request)
        }
    });
    if result.is_ok() {
        // Native callbacks and tasks may enqueue without another input event.
        // Wake the runner so re-entrant requests get their own drain.
        crate::reactive::wake_platform();
    }
    result
}

/// Queues an open-file dialog request on the UI thread.
///
/// Without a running app (no live [`DialogQueueGuard`] on this thread) the
/// callback receives [`PlatformError::Unsupported`] immediately. Otherwise the
/// request stays queued until the app drains the queue, for example through
/// [`drain_dialog_requests`], and the platform invokes the callback with the
/// selected paths or `Ok(None)` when the user cancels.
///
/// # Example
///
/// ```rust
/// use std::cell::RefCell;
/// use std::rc::Rc;
///
/// use rui_core::dialog::open_file_dialog;
/// use rui_core::traits::{OpenDialogOptions, PlatformError};
///
/// // Without a running app the callback fails immediately:
/// let result = Rc::new(RefCell::new(None));
/// let slot = Rc::clone(&result);
/// open_file_dialog(
///     OpenDialogOptions::default(),
///     Box::new(move |r| *slot.borrow_mut() = Some(r)),
/// );
/// assert!(matches!(
///     result.borrow().as_ref(),
///     Some(Err(PlatformError::Unsupported(_)))
/// ));
/// ```
pub fn open_file_dialog(options: OpenDialogOptions, callback: OpenDialogCallback) {
    if let Err(request) = enqueue(DialogRequest::Open(options, callback)) {
        request.fail(unsupported_error());
    }
}

/// Queues a save-file dialog request on the UI thread.
///
/// Behaves like [`open_file_dialog`]; the callback receives the chosen path or
/// `Ok(None)` when the user cancels.
///
/// # Example
///
/// ```rust
/// use std::cell::RefCell;
/// use std::rc::Rc;
///
/// use rui_core::dialog::save_file_dialog;
/// use rui_core::traits::{PlatformError, SaveDialogOptions};
///
/// // Without a running app the callback fails immediately:
/// let result = Rc::new(RefCell::new(None));
/// let slot = Rc::clone(&result);
/// save_file_dialog(
///     SaveDialogOptions::default(),
///     Box::new(move |r| *slot.borrow_mut() = Some(r)),
/// );
/// assert!(matches!(
///     result.borrow().as_ref(),
///     Some(Err(PlatformError::Unsupported(_)))
/// ));
/// ```
pub fn save_file_dialog(options: SaveDialogOptions, callback: SaveDialogCallback) {
    if let Err(request) = enqueue(DialogRequest::Save(options, callback)) {
        request.fail(unsupported_error());
    }
}

/// Takes all queued requests, leaving the queue empty.
///
/// The queue borrow is released before the returned callbacks can run, so
/// callers may invoke them re-entrantly. Test harnesses use this to answer
/// requests themselves instead of dispatching them to a platform.
///
/// # Example
///
/// ```rust
/// use rui_core::dialog::{DialogQueueGuard, open_file_dialog, take_dialog_requests};
/// use rui_core::traits::OpenDialogOptions;
///
/// let _guard = DialogQueueGuard::new();
/// open_file_dialog(OpenDialogOptions::default(), Box::new(|_result| {}));
/// assert_eq!(take_dialog_requests().len(), 1);
/// assert!(take_dialog_requests().is_empty());
/// ```
pub fn take_dialog_requests() -> Vec<DialogRequest> {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.queue.drain(..).collect()
    })
}

/// Dispatches every queued request to `platform` and returns how many were
/// dispatched.
///
/// Runs on the UI thread wherever the app flushes window commands and after
/// wakeups. The platform parks each callback and reports the native result
/// back on the same thread. Requests queued re-entrantly by a callback (the
/// platform may fail a request synchronously) stay queued for the next drain.
///
/// # Example
///
/// ```no_run
/// use rui_core::dialog::drain_dialog_requests;
/// use rui_core::traits::Platform;
///
/// fn flush(platform: &mut dyn Platform) -> usize {
///     drain_dialog_requests(platform)
/// }
/// ```
///
/// This example is `no_run` because draining requires a running platform
/// backend.
pub fn drain_dialog_requests(platform: &mut dyn Platform) -> usize {
    let requests = take_dialog_requests();
    let dispatched = requests.len();
    for request in requests {
        match request {
            DialogRequest::Open(options, callback) => platform.open_file_dialog(options, callback),
            DialogRequest::Save(options, callback) => platform.save_file_dialog(options, callback),
        }
    }
    dispatched
}

/// Fails every queued request with [`PlatformError::Dialog`], leaving the
/// queue empty.
///
/// Requests queued re-entrantly by a failure callback remain queued while the
/// queue is still active. [`DialogQueueGuard`] deactivates the queue before
/// failing, so dropping the last guard rejects re-entrant requests with
/// [`PlatformError::Unsupported`] instead.
///
/// # Example
///
/// ```rust
/// use std::cell::RefCell;
/// use std::rc::Rc;
///
/// use rui_core::dialog::{DialogQueueGuard, fail_pending_dialog_requests, open_file_dialog};
/// use rui_core::traits::{OpenDialogOptions, PlatformError};
///
/// let _guard = DialogQueueGuard::new();
/// let result = Rc::new(RefCell::new(None));
/// let slot = Rc::clone(&result);
/// open_file_dialog(
///     OpenDialogOptions::default(),
///     Box::new(move |r| *slot.borrow_mut() = Some(r)),
/// );
/// fail_pending_dialog_requests();
/// assert!(matches!(
///     result.borrow().as_ref(),
///     Some(Err(PlatformError::Dialog(_)))
/// ));
/// ```
pub fn fail_pending_dialog_requests() {
    for request in take_dialog_requests() {
        request.fail(shutdown_error());
    }
}

/// Activates the dialog queue on the current thread for one application run.
///
/// While at least one guard is alive, [`open_file_dialog`] and
/// [`save_file_dialog`] queue requests instead of failing them. Dropping the
/// last guard deactivates the queue and fails still-queued requests with
/// [`PlatformError::Dialog`]; guards nest through a depth counter. The guard
/// is `!Send` because the queue is thread-local and must be dropped on the
/// thread that created it.
///
/// # Example
///
/// ```rust
/// use std::cell::RefCell;
/// use std::rc::Rc;
///
/// use rui_core::dialog::{DialogQueueGuard, open_file_dialog};
/// use rui_core::traits::{OpenDialogOptions, PlatformError};
///
/// let result = Rc::new(RefCell::new(None));
/// {
///     let _guard = DialogQueueGuard::new();
///     let slot = Rc::clone(&result);
///     open_file_dialog(
///         OpenDialogOptions::default(),
///         Box::new(move |r| *slot.borrow_mut() = Some(r)),
///     );
///     // Queued, not yet dispatched:
///     assert!(result.borrow().is_none());
/// } // The guard drops and fails the still-queued request:
/// assert!(matches!(
///     result.borrow().as_ref(),
///     Some(Err(PlatformError::Dialog(_)))
/// ));
/// ```
pub struct DialogQueueGuard {
    _not_send: PhantomData<Rc<()>>,
}

impl DialogQueueGuard {
    /// Activates the queue on the current thread.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::dialog::DialogQueueGuard;
    ///
    /// let guard = DialogQueueGuard::new();
    /// drop(guard);
    /// ```
    pub fn new() -> Self {
        STATE.with(|state| state.borrow_mut().active += 1);
        Self {
            _not_send: PhantomData,
        }
    }
}

impl Default for DialogQueueGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for DialogQueueGuard {
    fn drop(&mut self) {
        let last = STATE.with(|state| {
            let mut state = state.borrow_mut();
            state.active = state.active.saturating_sub(1);
            state.active == 0
        });
        if last {
            // Deactivated first: requests queued re-entrantly by the failure
            // callbacks below are rejected with Unsupported instead of being
            // queued again.
            fail_pending_dialog_requests();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Wake, Waker};
    use std::time::Instant;

    use super::*;
    use crate::access::AccessUpdate;
    use crate::geom::{Rect, Size};
    use crate::traits::{Cursor, MenuSpec, WindowCommand, WindowId, WindowOptions};

    type OpenResult = Result<Option<Vec<PathBuf>>, PlatformError>;
    type SaveResult = Result<Option<PathBuf>, PlatformError>;

    fn open_slot() -> (Rc<RefCell<Option<OpenResult>>>, OpenDialogCallback) {
        let slot = Rc::new(RefCell::new(None));
        let captured = Rc::clone(&slot);
        let callback = Box::new(move |result: OpenResult| *captured.borrow_mut() = Some(result));
        (slot, callback)
    }

    fn save_slot() -> (Rc<RefCell<Option<SaveResult>>>, SaveDialogCallback) {
        let slot = Rc::new(RefCell::new(None));
        let captured = Rc::clone(&slot);
        let callback = Box::new(move |result: SaveResult| *captured.borrow_mut() = Some(result));
        (slot, callback)
    }

    /// Platform stub that records dispatched dialogs, or fails them
    /// synchronously like a platform without a running event loop.
    #[derive(Default)]
    struct RecordingPlatform {
        open_titles: Vec<String>,
        save_titles: Vec<String>,
        fail_immediately: bool,
    }

    impl Platform for RecordingPlatform {
        fn create_window(&mut self, _options: WindowOptions) -> Result<WindowId, PlatformError> {
            unimplemented!("recording platform stub")
        }

        fn close_window(&mut self, _id: WindowId) -> Result<(), PlatformError> {
            unimplemented!("recording platform stub")
        }

        fn window_ids(&self) -> Vec<WindowId> {
            Vec::new()
        }

        fn window_size(&self, _id: WindowId) -> Option<Size> {
            None
        }

        fn scale_factor(&self, _id: WindowId) -> f32 {
            1.0
        }

        fn clipboard_write(&mut self, _text: &str) -> Result<(), PlatformError> {
            Ok(())
        }

        fn clipboard_read(&mut self) -> Result<Option<String>, PlatformError> {
            Ok(None)
        }

        fn primary_selection_write(&mut self, _text: &str) -> Result<(), PlatformError> {
            Ok(())
        }

        fn primary_selection_read(&mut self) -> Result<Option<String>, PlatformError> {
            Ok(None)
        }

        fn set_cursor(&mut self, _id: WindowId, _cursor: Cursor) {}

        fn set_ime_area(&mut self, _id: WindowId, _area: Option<Rect>) {}

        fn set_ime_allowed(&mut self, _id: WindowId, _allowed: bool) {}

        fn set_ime_session(&mut self, _id: WindowId, _session: u64) {}

        fn update_access(&mut self, _id: WindowId, _update: AccessUpdate) {}

        fn request_redraw(&mut self, _id: WindowId) {}

        fn open_file_dialog(&mut self, options: OpenDialogOptions, callback: OpenDialogCallback) {
            if self.fail_immediately {
                callback(Err(PlatformError::Unsupported(String::from(
                    "file dialogs require a running event loop",
                ))));
            } else {
                self.open_titles.push(options.title);
            }
        }

        fn save_file_dialog(&mut self, options: SaveDialogOptions, callback: SaveDialogCallback) {
            if self.fail_immediately {
                callback(Err(PlatformError::Unsupported(String::from(
                    "file dialogs require a running event loop",
                ))));
            } else {
                self.save_titles.push(options.title);
            }
        }

        fn set_menu(&mut self, _menu: Option<MenuSpec>) -> Result<(), PlatformError> {
            Ok(())
        }

        fn schedule_wakeup(&mut self, _deadline: Instant) {}

        fn waker(&self) -> Waker {
            Waker::noop().clone()
        }

        fn window_command(&mut self, _id: WindowId, _command: WindowCommand) {}
    }

    #[test]
    fn without_a_running_app_callbacks_get_unsupported() {
        let (open, open_callback) = open_slot();
        open_file_dialog(OpenDialogOptions::default(), open_callback);
        assert!(matches!(
            open.borrow().as_ref(),
            Some(Err(PlatformError::Unsupported(message))) if message.contains("running app")
        ));

        let (save, save_callback) = save_slot();
        save_file_dialog(SaveDialogOptions::default(), save_callback);
        assert!(matches!(
            save.borrow().as_ref(),
            Some(Err(PlatformError::Unsupported(_)))
        ));
    }

    #[test]
    fn guard_queues_requests_in_fifo_order_without_invoking_callbacks() {
        let _guard = DialogQueueGuard::new();
        let (first, first_callback) = open_slot();
        let (second, second_callback) = save_slot();
        open_file_dialog(
            OpenDialogOptions {
                title: String::from("first"),
                ..Default::default()
            },
            first_callback,
        );
        save_file_dialog(
            SaveDialogOptions {
                title: String::from("second"),
                ..Default::default()
            },
            second_callback,
        );

        let requests = take_dialog_requests();
        assert_eq!(requests.len(), 2);
        match &requests[0] {
            DialogRequest::Open(options, _) => assert_eq!(options.title, "first"),
            DialogRequest::Save(..) => panic!("expected an open request first"),
        }
        match &requests[1] {
            DialogRequest::Save(options, _) => assert_eq!(options.title, "second"),
            DialogRequest::Open(..) => panic!("expected a save request second"),
        }
        assert!(take_dialog_requests().is_empty());
        assert!(first.borrow().is_none());
        assert!(second.borrow().is_none());
    }

    #[test]
    fn drain_dispatches_every_request_to_the_platform() {
        let _guard = DialogQueueGuard::new();
        let mut platform = RecordingPlatform::default();
        let (_open, open_callback) = open_slot();
        let (_save, save_callback) = save_slot();
        open_file_dialog(
            OpenDialogOptions {
                title: String::from("open"),
                ..Default::default()
            },
            open_callback,
        );
        save_file_dialog(
            SaveDialogOptions {
                title: String::from("save"),
                ..Default::default()
            },
            save_callback,
        );

        assert_eq!(drain_dialog_requests(&mut platform), 2);
        assert_eq!(platform.open_titles, vec![String::from("open")]);
        assert_eq!(platform.save_titles, vec![String::from("save")]);
        assert!(take_dialog_requests().is_empty());
        assert_eq!(drain_dialog_requests(&mut platform), 0);
    }

    #[test]
    fn dropping_the_last_guard_fails_pending_requests() {
        let (open, open_callback) = open_slot();
        {
            let _guard = DialogQueueGuard::new();
            open_file_dialog(OpenDialogOptions::default(), open_callback);
            assert!(open.borrow().is_none());
        }
        assert!(matches!(
            open.borrow().as_ref(),
            Some(Err(PlatformError::Dialog(message))) if message.contains("exited")
        ));

        // After the guard is gone, new requests are rejected immediately.
        let (late, late_callback) = open_slot();
        open_file_dialog(OpenDialogOptions::default(), late_callback);
        assert!(matches!(
            late.borrow().as_ref(),
            Some(Err(PlatformError::Unsupported(_)))
        ));
    }

    #[test]
    fn nested_guards_keep_the_queue_active_until_the_last_drop() {
        let (open, open_callback) = open_slot();
        let first = DialogQueueGuard::new();
        let second = DialogQueueGuard::new();
        open_file_dialog(OpenDialogOptions::default(), open_callback);
        drop(first);
        assert!(open.borrow().is_none());
        drop(second);
        assert!(matches!(
            open.borrow().as_ref(),
            Some(Err(PlatformError::Dialog(_)))
        ));
    }

    #[test]
    fn reentrant_requests_during_guard_drop_are_rejected_without_borrow_panics() {
        let outer = Rc::new(RefCell::new(None));
        let inner = Rc::new(RefCell::new(None));
        {
            let _guard = DialogQueueGuard::new();
            let outer_captured = Rc::clone(&outer);
            let inner_captured = Rc::clone(&inner);
            open_file_dialog(
                OpenDialogOptions::default(),
                Box::new(move |result| {
                    *outer_captured.borrow_mut() = Some(result);
                    // Re-entrant request while the queue is being failed:
                    let slot = Rc::clone(&inner_captured);
                    open_file_dialog(
                        OpenDialogOptions::default(),
                        Box::new(move |r| *slot.borrow_mut() = Some(r)),
                    );
                }),
            );
        }
        assert!(matches!(
            outer.borrow().as_ref(),
            Some(Err(PlatformError::Dialog(_)))
        ));
        // The re-entrant request saw the deactivated queue and failed fast:
        assert!(matches!(
            inner.borrow().as_ref(),
            Some(Err(PlatformError::Unsupported(_)))
        ));
    }

    #[test]
    fn reentrant_requests_while_active_stay_queued_for_the_next_drain() {
        let _guard = DialogQueueGuard::new();
        let outer = Rc::new(RefCell::new(None));
        let followed = Rc::new(RefCell::new(None));
        let outer_captured = Rc::clone(&outer);
        let followed_captured = Rc::clone(&followed);
        open_file_dialog(
            OpenDialogOptions::default(),
            Box::new(move |result| {
                *outer_captured.borrow_mut() = Some(result);
                let slot = Rc::clone(&followed_captured);
                open_file_dialog(
                    OpenDialogOptions::default(),
                    Box::new(move |r| *slot.borrow_mut() = Some(r)),
                );
            }),
        );

        fail_pending_dialog_requests();
        assert!(matches!(
            outer.borrow().as_ref(),
            Some(Err(PlatformError::Dialog(_)))
        ));
        // The re-entrant request stayed queued while the queue is active:
        assert_eq!(take_dialog_requests().len(), 1);
        assert!(followed.borrow().is_none());
    }

    #[test]
    fn reentrant_requests_wake_the_platform_for_the_next_drain() {
        struct Counter(AtomicUsize);
        impl Counter {
            fn increment(&self) {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
        impl Wake for Counter {
            fn wake(self: Arc<Self>) {
                self.increment();
            }

            fn wake_by_ref(self: &Arc<Self>) {
                self.increment();
            }
        }

        let counter = Arc::new(Counter(AtomicUsize::new(0)));
        crate::reactive::register_platform_waker(Waker::from(Arc::clone(&counter)));
        let _guard = DialogQueueGuard::new();
        open_file_dialog(
            OpenDialogOptions::default(),
            Box::new(|_result| {
                save_file_dialog(SaveDialogOptions::default(), Box::new(|_result| {}));
            }),
        );
        assert_eq!(counter.0.load(Ordering::Relaxed), 1);

        let request = take_dialog_requests().remove(0);
        match request {
            DialogRequest::Open(_, callback) => callback(Ok(None)),
            DialogRequest::Save(..) => panic!("expected the open request"),
        }
        assert_eq!(counter.0.load(Ordering::Relaxed), 2);
        assert!(matches!(
            take_dialog_requests().as_slice(),
            [DialogRequest::Save(..)]
        ));
        crate::reactive::register_platform_waker(Waker::noop().clone());
    }

    #[test]
    fn synchronous_platform_callbacks_may_reenter_the_queue() {
        let _guard = DialogQueueGuard::new();
        let mut platform = RecordingPlatform {
            fail_immediately: true,
            ..Default::default()
        };
        let calls = Rc::new(RefCell::new(0_usize));
        let captured = Rc::clone(&calls);
        open_file_dialog(
            OpenDialogOptions::default(),
            Box::new(move |_result| {
                *captured.borrow_mut() += 1;
                // Re-entrant request while the drain dispatches:
                open_file_dialog(OpenDialogOptions::default(), Box::new(|_r| {}));
            }),
        );

        assert_eq!(drain_dialog_requests(&mut platform), 1);
        assert_eq!(*calls.borrow(), 1);
        // The re-entrant request is still queued for the next drain:
        assert_eq!(take_dialog_requests().len(), 1);
    }
}
