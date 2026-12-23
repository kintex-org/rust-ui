//! Git access without any UI code.
//!
//! The app talks to a repository through the [`Backend`] and [`Repository`]
//! traits, so tests can use fixed data. [`CliGit`] is the real
//! implementation: it runs the installed `git` with an argument list and reads
//! only machine formats.
//!
//! # Example
//!
//! ```rust,no_run
//! use git_client::git::{Backend, CliGit};
//!
//! let repository = CliGit::new().open(std::path::Path::new(".")).unwrap();
//! let snapshot = repository.snapshot().unwrap();
//! println!("{} staged files", snapshot.status.staged.len());
//! ```

mod branch;
mod cli;
mod command;
mod diff;
mod log;
mod model;
mod path;
mod status;

pub use branch::{Branch, parse_branches};
pub use cli::CliGit;
pub use command::{CancelToken, GitError};
pub use diff::{DiffBody, DiffLine, FileDiff, Hunk, LineKind, MAX_DIFF_BYTES, parse_diff};
pub use log::{CommitDetail, CommitSummary, LogQuery, RefName, parse_log, parse_name_status};
pub use model::{Action, Backend, DiffTarget, HunkMode, Repository, Snapshot};
pub use path::RepoPath;
pub use status::{ChangeKind, FileChange, Head, Status, parse_status};
