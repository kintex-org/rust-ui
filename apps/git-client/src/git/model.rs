//! The data and actions of the app, and the traits that provide them.

use std::path::Path;
use std::sync::Arc;

use super::branch::Branch;
use super::command::{CancelToken, GitError};
use super::diff::FileDiff;
use super::log::{CommitDetail, CommitSummary, LogQuery};
use super::path::RepoPath;
use super::status::{FileChange, Status};

/// Everything shown about the current state of a repository.
///
/// # Example
///
/// ```rust
/// use git_client::git::Snapshot;
///
/// assert!(Snapshot::default().branches.is_empty());
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// Work tree, index and head.
    pub status: Status,
    /// Local branches first, then remote-tracking ones.
    pub branches: Vec<Branch>,
    /// Names of the configured remotes.
    pub remotes: Vec<String>,
    /// A merge is waiting for its commit.
    pub merging: bool,
}

/// Which diff to read.
///
/// # Example
///
/// ```rust
/// use git_client::git::{ChangeKind, DiffTarget, FileChange};
///
/// let target = DiffTarget::Staged(FileChange::new("a.rs", ChangeKind::Added));
/// assert_eq!(target.file().path.display(), "a.rs");
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DiffTarget {
    /// The work tree against the index.
    Unstaged(FileChange),
    /// The index against the head.
    Staged(FileChange),
    /// A commit against its first parent.
    Commit {
        /// Full commit hash.
        id: String,
        /// The changed file.
        file: FileChange,
    },
}

impl DiffTarget {
    /// Returns the file of the diff.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::{ChangeKind, DiffTarget, FileChange};
    ///
    /// let file = FileChange::new("a", ChangeKind::Modified);
    /// assert_eq!(DiffTarget::Unstaged(file.clone()).file(), &file);
    /// ```
    pub fn file(&self) -> &FileChange {
        match self {
            Self::Unstaged(file) | Self::Staged(file) | Self::Commit { file, .. } => file,
        }
    }
}

/// What applying a single-hunk patch does.
///
/// # Example
///
/// ```rust
/// use git_client::git::HunkMode;
///
/// assert_ne!(HunkMode::Stage, HunkMode::Unstage);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HunkMode {
    /// Apply to the index.
    Stage,
    /// Take back out of the index.
    Unstage,
    /// Remove from the work tree.
    Discard,
}

/// A command that changes the repository. The app runs one at a time.
///
/// # Example
///
/// ```rust
/// use git_client::git::Action;
///
/// assert_eq!(Action::Push.name(), "Push");
/// assert!(Action::Fetch.is_network());
/// assert!(!Action::StageAll.is_network());
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Add files to the index, including deletions.
    Stage(Vec<RepoPath>),
    /// Add every change to the index.
    StageAll,
    /// Take files back out of the index.
    Unstage(Vec<RepoPath>),
    /// Empty the index back to the head.
    UnstageAll,
    /// Throw away work tree changes; untracked files are deleted.
    Discard(Vec<FileChange>),
    /// Apply a patch holding one hunk.
    ApplyHunk {
        /// The patch, as built by [`FileDiff::hunk_patch`].
        patch: Vec<u8>,
        /// Where it goes.
        mode: HunkMode,
    },
    /// Commit the index.
    Commit {
        /// Subject, blank line and body.
        message: String,
        /// Replace the last commit.
        amend: bool,
    },
    /// Check out a local branch.
    Switch(String),
    /// Create and check out a local branch for a remote-tracking one.
    Track(String),
    /// Create a branch at the head.
    CreateBranch {
        /// The new name.
        name: String,
        /// Check it out right away.
        switch: bool,
    },
    /// Delete a local branch.
    DeleteBranch {
        /// The branch.
        name: String,
        /// Delete even when it is not merged.
        force: bool,
    },
    /// Fetch all remotes and prune deleted branches.
    Fetch,
    /// Fast-forward to the upstream.
    Pull,
    /// Push the branch, publishing it when it has no upstream.
    Push,
}

impl Action {
    /// Returns the name used in messages, for example `Push`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::Action;
    ///
    /// assert_eq!(Action::UnstageAll.name(), "Unstage all");
    /// ```
    pub fn name(&self) -> &'static str {
        match self {
            Self::Stage(_) => "Stage",
            Self::StageAll => "Stage all",
            Self::Unstage(_) => "Unstage",
            Self::UnstageAll => "Unstage all",
            Self::Discard(_) => "Discard",
            Self::ApplyHunk { mode, .. } => match mode {
                HunkMode::Stage => "Stage hunk",
                HunkMode::Unstage => "Unstage hunk",
                HunkMode::Discard => "Discard hunk",
            },
            Self::Commit { amend: false, .. } => "Commit",
            Self::Commit { amend: true, .. } => "Amend",
            Self::Switch(_) | Self::Track(_) => "Switch branch",
            Self::CreateBranch { .. } => "Create branch",
            Self::DeleteBranch { .. } => "Delete branch",
            Self::Fetch => "Fetch",
            Self::Pull => "Pull",
            Self::Push => "Push",
        }
    }

    /// Returns whether the action talks to a remote and can be cancelled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::Action;
    ///
    /// assert!(Action::Pull.is_network());
    /// ```
    pub fn is_network(&self) -> bool {
        matches!(self, Self::Fetch | Self::Pull | Self::Push)
    }
}

/// Opens repositories.
///
/// # Example
///
/// ```rust,no_run
/// use git_client::git::{Backend, CliGit};
///
/// let repository = CliGit::new().open(std::path::Path::new("."));
/// assert!(repository.is_ok());
/// ```
pub trait Backend: Send + Sync + 'static {
    /// Opens the repository holding `path`.
    fn open(&self, path: &Path) -> Result<Arc<dyn Repository>, GitError>;
}

/// One open repository. All methods block and run on worker threads.
///
/// # Example
///
/// ```rust,no_run
/// use git_client::git::{Action, Backend, CancelToken, CliGit};
///
/// let repository = CliGit::new().open(std::path::Path::new(".")).unwrap();
/// repository.run(&Action::StageAll, &CancelToken::new()).unwrap();
/// ```
pub trait Repository: Send + Sync {
    /// The top directory of the work tree.
    fn root(&self) -> &Path;
    /// Reads status, branches and remotes.
    fn snapshot(&self) -> Result<Snapshot, GitError>;
    /// Reads the diff of one file.
    fn diff(&self, target: &DiffTarget) -> Result<FileDiff, GitError>;
    /// Reads a page of the history, newest first.
    fn log(&self, query: &LogQuery) -> Result<Vec<CommitSummary>, GitError>;
    /// Reads one commit with its message and files.
    fn commit_detail(&self, id: &str) -> Result<CommitDetail, GitError>;
    /// Reads the message of the last commit, for amending.
    fn head_message(&self) -> Result<String, GitError>;
    /// Runs an action. The token stops network actions.
    fn run(&self, action: &Action, cancel: &CancelToken) -> Result<(), GitError>;
}
