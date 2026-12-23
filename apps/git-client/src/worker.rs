//! Running blocking work away from the UI thread.
//!
//! # Example
//!
//! ```rust
//! use git_client::worker::thread_runner;
//! use std::sync::mpsc;
//!
//! let (sender, receiver) = mpsc::channel();
//! thread_runner()(Box::new(move || sender.send(1).unwrap()));
//! assert_eq!(receiver.recv(), Ok(1));
//! ```

use std::rc::Rc;

/// Runs a blocking job: on a thread in the app, captured in tests so they
/// decide when a result arrives.
///
/// # Example
///
/// ```rust
/// use git_client::worker::BlockingRunner;
/// use std::rc::Rc;
///
/// let inline: BlockingRunner = Rc::new(|job| job());
/// inline(Box::new(|| {}));
/// ```
pub type BlockingRunner = Rc<dyn Fn(Box<dyn FnOnce() + Send>)>;

/// Returns the runner of the app: one thread per job.
///
/// # Example
///
/// ```rust
/// use git_client::worker::thread_runner;
///
/// let (sender, receiver) = std::sync::mpsc::channel();
/// thread_runner()(Box::new(move || sender.send(1).unwrap()));
/// assert_eq!(receiver.recv(), Ok(1));
/// ```
pub fn thread_runner() -> BlockingRunner {
    Rc::new(|job| {
        std::thread::spawn(job);
    })
}
