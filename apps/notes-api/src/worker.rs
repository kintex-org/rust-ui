//! The bridge between blocking worker threads and the UI thread.
//!
//! Two delivery patterns live here:
//!
//! - [`BlockingRunner`] decides *where* a blocking job runs. The app uses
//!   [`thread_runner`], which spawns a worker thread; tests inject a runner
//!   that captures the job so they can run it manually and stay deterministic.
//! - [`channel`] is a tiny oneshot that turns a blocking job into a
//!   [`Future`]: the worker thread sends the result and wakes the task, the
//!   executor polls it on the UI thread. [`spawn_blocking`] combines both.
//!
//! Results that travel through a [`rui::reactive::SignalSender`] instead (the
//! list, create, update, and delete flows in [`crate::AppState`]) do not need
//! this module's channel; they queue straight into a signal.

use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Decides where a blocking job runs.
///
/// The job is `Send` because a real runner moves it to a worker thread; the
/// runner itself is only called on the UI thread, so it may capture
/// thread-local state (tests do exactly that).
///
/// # Example
///
/// ```rust
/// use notes_api::worker::BlockingRunner;
/// use std::rc::Rc;
///
/// let runner: BlockingRunner = Rc::new(|job| {
///     std::thread::spawn(job);
/// });
/// runner(Box::new(|| {
///     // blocking work, off the UI thread
/// }));
/// ```
pub type BlockingRunner = Rc<dyn Fn(Box<dyn FnOnce() + Send + 'static>)>;

/// The production runner: every job gets its own worker thread.
///
/// # Example
///
/// ```rust
/// use notes_api::worker::thread_runner;
///
/// let runner = thread_runner();
/// runner(Box::new(|| {
///     // blocking work, off the UI thread
/// }));
/// ```
pub fn thread_runner() -> BlockingRunner {
    Rc::new(|job| {
        std::thread::spawn(job);
    })
}

struct Shared<T> {
    state: Mutex<State<T>>,
}

enum State<T> {
    /// No value yet; holds the waker of a pending poll, if any.
    Empty(Option<Waker>),
    /// The value is ready to take.
    Full(T),
    /// The receiver was dropped or already delivered.
    Closed,
}

/// The sending half of a oneshot channel; wakes the receiver's task.
///
/// # Example
///
/// ```rust
/// use notes_api::worker::channel;
///
/// let (sender, receiver) = channel::<u32>();
/// sender.send(7);
/// ```
pub struct Sender<T> {
    shared: Arc<Shared<T>>,
}

impl<T> Sender<T> {
    /// Delivers the value and wakes the task that waits for it.
    ///
    /// Sending after the receiver was dropped discards the value silently.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::worker::channel;
    ///
    /// let (sender, _receiver) = channel::<u32>();
    /// sender.send(7);
    /// ```
    pub fn send(self, value: T) {
        let waker = {
            let mut state = lock(&self.shared.state);
            let waker = match &mut *state {
                State::Empty(slot) => slot.take(),
                State::Full(_) | State::Closed => return,
            };
            *state = State::Full(value);
            waker
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

/// The receiving half of a oneshot channel; a future that resolves to the value.
///
/// # Example
///
/// ```rust
/// use notes_api::worker::channel;
/// use std::future::Future;
///
/// let (sender, mut receiver) = channel::<u32>();
/// sender.send(7);
/// let waker = std::task::Waker::noop().clone();
/// let mut cx = std::task::Context::from_waker(&waker);
/// let poll = std::pin::Pin::new(&mut receiver).poll(&mut cx);
/// assert!(matches!(poll, std::task::Poll::Ready(7)));
/// ```
pub struct Receiver<T> {
    shared: Arc<Shared<T>>,
}

impl<T> Future for Receiver<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        let mut state = lock(&self.shared.state);
        match std::mem::replace(&mut *state, State::Closed) {
            State::Empty(_previous_waker) => {
                // The latest waker wins; the executor re-polls after a wake.
                *state = State::Empty(Some(cx.waker().clone()));
                Poll::Pending
            }
            State::Full(value) => Poll::Ready(value),
            State::Closed => panic!("oneshot receiver polled after completion"),
        }
    }
}

impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        *lock(&self.shared.state) = State::Closed;
    }
}

/// Creates a oneshot channel connecting one worker thread to one UI task.
///
/// # Example
///
/// ```rust
/// use notes_api::worker::channel;
///
/// let (sender, receiver) = channel::<String>();
/// sender.send(String::from("Data"));
/// drop(receiver);
/// ```
pub fn channel<T>() -> (Sender<T>, Receiver<T>) {
    let shared = Arc::new(Shared {
        state: Mutex::new(State::Empty(None)),
    });
    (
        Sender {
            shared: shared.clone(),
        },
        Receiver { shared },
    )
}

/// Runs a blocking job through `runner` and returns a future of its result.
///
/// The future registers its waker on the first poll; when the worker thread
/// sends the result, the waker queues the task back onto the UI thread, where
/// the executor polls it to completion. Dropping the future (for example when
/// a `resource` reload cancels its task) discards a late result.
///
/// # Example
///
/// ```rust
/// use notes_api::worker::{BlockingRunner, spawn_blocking};
/// use std::future::Future;
/// use std::rc::Rc;
///
/// // A runner that executes the job inline keeps this example deterministic.
/// let runner: BlockingRunner = Rc::new(|job| job());
/// let receiver = spawn_blocking(&runner, || 21 * 2);
/// let waker = std::task::Waker::noop().clone();
/// let mut cx = std::task::Context::from_waker(&waker);
/// let mut receiver = receiver;
/// let poll = std::pin::Pin::new(&mut receiver).poll(&mut cx);
/// assert!(matches!(poll, std::task::Poll::Ready(42)));
/// ```
pub fn spawn_blocking<T, F>(runner: &BlockingRunner, job: F) -> Receiver<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let (sender, receiver) = channel();
    runner(Box::new(move || sender.send(job())));
    receiver
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noop_cx() -> Context<'static> {
        // A leaked noop waker keeps the context valid for the test body.
        let waker: &'static Waker = Box::leak(Box::new(Waker::noop().clone()));
        Context::from_waker(waker)
    }

    #[test]
    fn delivers_the_value_and_wakes_the_task() {
        let (sender, mut receiver) = channel::<u32>();
        let mut cx = noop_cx();
        assert!(Pin::new(&mut receiver).poll(&mut cx).is_pending());
        sender.send(9);
        match Pin::new(&mut receiver).poll(&mut cx) {
            Poll::Ready(value) => assert_eq!(value, 9),
            Poll::Pending => panic!("expected the delivered value"),
        }
    }

    #[test]
    fn send_before_poll_is_ready_immediately() {
        let (sender, mut receiver) = channel::<u32>();
        sender.send(3);
        let mut cx = noop_cx();
        match Pin::new(&mut receiver).poll(&mut cx) {
            Poll::Ready(value) => assert_eq!(value, 3),
            Poll::Pending => panic!("expected the delivered value"),
        }
    }

    #[test]
    fn send_after_drop_discards_the_value() {
        let (sender, receiver) = channel::<u32>();
        drop(receiver);
        sender.send(1); // must not panic
    }

    #[test]
    fn spawn_blocking_runs_the_job_through_the_runner() {
        let ran = Rc::new(std::cell::Cell::new(false));
        let ran_job = ran.clone();
        let runner: BlockingRunner = Rc::new(move |job| {
            ran_job.set(true);
            job();
        });
        let mut receiver = spawn_blocking(&runner, || String::from("ok"));
        assert!(ran.get());
        let mut cx = noop_cx();
        match Pin::new(&mut receiver).poll(&mut cx) {
            Poll::Ready(value) => assert_eq!(value, "ok"),
            Poll::Pending => panic!("expected the delivered value"),
        }
    }
}
