//! `git status --porcelain=v2 --branch -z`.

use super::command::GitError;
use super::path::RepoPath;

/// What happened to a file.
///
/// # Example
///
/// ```rust
/// use git_client::git::ChangeKind;
///
/// assert_eq!(ChangeKind::Modified.letter(), "M");
/// assert_eq!(ChangeKind::Untracked.label(), "Untracked");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChangeKind {
    /// A new file in the index.
    Added,
    /// Content or mode changed.
    Modified,
    /// The file was removed.
    Deleted,
    /// The file moved, possibly with edits.
    Renamed,
    /// The file was copied from another one.
    Copied,
    /// For example a file that became a symbolic link.
    TypeChanged,
    /// Not known to git yet.
    Untracked,
    /// Both sides of a merge changed the file.
    Conflicted,
}

impl ChangeKind {
    /// Returns the one-letter code shown in file lists.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::ChangeKind;
    ///
    /// assert_eq!(ChangeKind::Renamed.letter(), "R");
    /// ```
    pub fn letter(self) -> &'static str {
        match self {
            Self::Added => "A",
            Self::Modified => "M",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::Copied => "C",
            Self::TypeChanged => "T",
            Self::Untracked => "U",
            Self::Conflicted => "!",
        }
    }

    /// Returns the name of the change for screen readers and headings.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::ChangeKind;
    ///
    /// assert_eq!(ChangeKind::Deleted.label(), "Deleted");
    /// ```
    pub fn label(self) -> &'static str {
        match self {
            Self::Added => "Added",
            Self::Modified => "Modified",
            Self::Deleted => "Deleted",
            Self::Renamed => "Renamed",
            Self::Copied => "Copied",
            Self::TypeChanged => "Type changed",
            Self::Untracked => "Untracked",
            Self::Conflicted => "Conflicted",
        }
    }

    pub(crate) fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            b'A' => Self::Added,
            b'M' => Self::Modified,
            b'D' => Self::Deleted,
            b'R' => Self::Renamed,
            b'C' => Self::Copied,
            b'T' => Self::TypeChanged,
            b'U' => Self::Conflicted,
            _ => return None,
        })
    }
}

/// One changed file.
///
/// # Example
///
/// ```rust
/// use git_client::git::{ChangeKind, FileChange, RepoPath};
///
/// let change = FileChange::new("src/lib.rs", ChangeKind::Modified);
/// assert_eq!(change.path, RepoPath::new("src/lib.rs"));
/// assert!(change.paths().eq([&change.path]));
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FileChange {
    /// The current path.
    pub path: RepoPath,
    /// The previous path of a rename or copy.
    pub orig: Option<RepoPath>,
    /// What happened.
    pub kind: ChangeKind,
}

impl FileChange {
    /// Creates a change without a previous path.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::{ChangeKind, FileChange};
    ///
    /// let change = FileChange::new("new.txt", ChangeKind::Untracked);
    /// assert!(change.orig.is_none());
    /// ```
    pub fn new(path: impl AsRef<[u8]>, kind: ChangeKind) -> Self {
        Self {
            path: RepoPath::new(path),
            orig: None,
            kind,
        }
    }

    /// Returns the paths git needs to address this change: the previous path
    /// of a rename or copy first, then the current one.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::{ChangeKind, FileChange, RepoPath};
    ///
    /// let mut change = FileChange::new("b.txt", ChangeKind::Renamed);
    /// change.orig = Some(RepoPath::new("a.txt"));
    /// assert_eq!(change.paths().count(), 2);
    /// ```
    pub fn paths(&self) -> impl Iterator<Item = &RepoPath> {
        // A copy leaves its source in place, so only a rename addresses both.
        self.orig
            .iter()
            .filter(|_| self.kind == ChangeKind::Renamed)
            .chain(std::iter::once(&self.path))
    }
}

/// The checked out commit and branch.
///
/// # Example
///
/// ```rust
/// use git_client::git::Head;
///
/// let head = Head { oid: Some(String::from("0123456789")), ..Head::default() };
/// assert_eq!(head.name(), "Detached at 0123456");
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Head {
    /// The commit, `None` in a repository without commits.
    pub oid: Option<String>,
    /// The branch, `None` when the head is detached.
    pub branch: Option<String>,
    /// The upstream of the branch.
    pub upstream: Option<String>,
    /// Commits the branch has and the upstream does not.
    pub ahead: u32,
    /// Commits the upstream has and the branch does not.
    pub behind: u32,
}

impl Head {
    /// Returns the branch name, or where a detached head points.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::Head;
    ///
    /// let head = Head { branch: Some(String::from("main")), ..Head::default() };
    /// assert_eq!(head.name(), "main");
    /// ```
    pub fn name(&self) -> String {
        match (&self.branch, &self.oid) {
            (Some(branch), _) => branch.clone(),
            (None, Some(oid)) => format!("Detached at {}", oid.get(..7).unwrap_or(oid)),
            (None, None) => String::from("No commits"),
        }
    }
}

/// The state of the work tree and the index.
///
/// # Example
///
/// ```rust
/// use git_client::git::{ChangeKind, parse_status};
///
/// let output = b"# branch.head main\0? notes.txt\0";
/// let status = parse_status(output).unwrap();
/// assert_eq!(status.head.branch.as_deref(), Some("main"));
/// assert_eq!(status.unstaged[0].kind, ChangeKind::Untracked);
/// assert!(status.staged.is_empty());
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// The checked out commit and branch.
    pub head: Head,
    /// Changes in the index.
    pub staged: Vec<FileChange>,
    /// Changes in the work tree, untracked files and conflicts.
    pub unstaged: Vec<FileChange>,
}

/// Parses the output of `git status --porcelain=v2 --branch -z`.
///
/// # Example
///
/// ```rust
/// use git_client::git::parse_status;
///
/// let status = parse_status(b"# branch.oid (initial)\0# branch.head main\0").unwrap();
/// assert!(status.head.oid.is_none());
/// ```
pub fn parse_status(output: &[u8]) -> Result<Status, GitError> {
    let mut status = Status::default();
    let mut records = output.split(|byte| *byte == 0);
    while let Some(record) = records.next() {
        if record.is_empty() {
            continue;
        }
        let broken = || GitError::Io(String::from("unexpected output of git status"));
        match record.split_first() {
            Some((b'#', rest)) => header(&mut status.head, &String::from_utf8_lossy(rest)),
            Some((b'?', rest)) => {
                let path = rest.strip_prefix(b" ").ok_or_else(broken)?;
                status
                    .unstaged
                    .push(FileChange::new(path, ChangeKind::Untracked));
            }
            Some((b'!', _)) => {}
            Some((kind @ (b'1' | b'2' | b'u'), _)) => {
                // Fields before the path: see git-status(1), "Porcelain
                // Format Version 2". The path is last and may hold spaces.
                let fields = match kind {
                    b'1' => 8,
                    b'2' => 9,
                    _ => 10,
                };
                let mut parts = record.splitn(fields + 1, |byte| *byte == b' ');
                let xy = parts.nth(1).ok_or_else(broken)?;
                let path = parts.nth(fields - 2).ok_or_else(broken)?;
                let orig = if *kind == b'2' {
                    Some(RepoPath::new(records.next().ok_or_else(broken)?))
                } else {
                    None
                };
                let change = |code: u8| {
                    ChangeKind::from_code(code).map(|change_kind| FileChange {
                        path: RepoPath::new(path),
                        orig: orig.clone().filter(|_| matches!(code, b'R' | b'C')),
                        kind: change_kind,
                    })
                };
                if *kind == b'u' {
                    status
                        .unstaged
                        .push(FileChange::new(path, ChangeKind::Conflicted));
                } else if let [index, tree] = xy {
                    status.staged.extend(change(*index));
                    status.unstaged.extend(change(*tree));
                }
            }
            _ => return Err(broken()),
        }
    }
    Ok(status)
}

fn header(head: &mut Head, line: &str) {
    let mut words = line.split_whitespace();
    match (words.next(), words.next()) {
        (Some("branch.oid"), Some(oid)) if oid != "(initial)" => head.oid = Some(oid.into()),
        (Some("branch.head"), Some(name)) if name != "(detached)" => {
            head.branch = Some(name.into());
        }
        (Some("branch.upstream"), Some(name)) => head.upstream = Some(name.into()),
        (Some("branch.ab"), Some(ahead)) => {
            head.ahead = ahead.trim_start_matches('+').parse().unwrap_or(0);
            head.behind = words
                .next()
                .and_then(|behind| behind.trim_start_matches('-').parse().ok())
                .unwrap_or(0);
        }
        _ => {}
    }
}
