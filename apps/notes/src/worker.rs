//! Where blocking work runs.

use std::rc::Rc;

/// Runs a blocking job. The job is `Send` because the app moves it to a worker
/// thread; the runner itself is only called on the UI thread, so tests can
/// collect jobs and run them when they choose.
///
/// # Example
///
/// ```rust
/// use notes::BlockingRunner;
/// use std::rc::Rc;
///
/// let inline: BlockingRunner = Rc::new(|job| job());
/// inline(Box::new(|| {}));
/// ```
pub type BlockingRunner = Rc<dyn Fn(Box<dyn FnOnce() + Send + 'static>)>;

/// The runner of the app: every job gets its own thread.
///
/// # Example
///
/// ```rust
/// let runner = notes::thread_runner();
/// runner(Box::new(|| {}));
/// ```
pub fn thread_runner() -> BlockingRunner {
    Rc::new(|job| {
        std::thread::spawn(job);
    })
}
