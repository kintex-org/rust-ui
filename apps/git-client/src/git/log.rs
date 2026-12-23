//! History: `git log` and `git show`.

use super::path::RepoPath;
use super::status::{ChangeKind, FileChange};

/// The `--format` that [`parse_log`] reads; records end with NUL (`-z`).
pub(crate) const LOG_FORMAT: &str = "%H%x1f%h%x1f%an%x1f%ae%x1f%at%x1f%ad%x1f%P%x1f%D%x1f%s";

/// Which part of the history to load.
///
/// # Example
///
/// ```rust
/// use git_client::git::LogQuery;
///
/// let query = LogQuery { skip: 0, limit: 200, search: String::from("author:ada") };
/// assert_eq!(query.limit, 200);
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogQuery {
    /// Commits to leave out from the newest end.
    pub skip: usize,
    /// Most commits to return.
    pub limit: usize,
    /// Empty, words of a commit message, `author:name`, `path:file` or a
    /// commit hash.
    pub search: String,
}

/// A name pointing at a commit.
///
/// # Example
///
/// ```rust
/// use git_client::git::RefName;
///
/// assert_eq!(RefName::Tag(String::from("v1")).name(), "v1");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefName {
    /// A detached head.
    Head,
    /// The checked out branch.
    Current(String),
    /// Another local branch.
    Branch(String),
    /// A remote-tracking branch.
    Remote(String),
    /// A tag.
    Tag(String),
}

impl RefName {
    /// Returns the short name.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::RefName;
    ///
    /// assert_eq!(RefName::Head.name(), "HEAD");
    /// ```
    pub fn name(&self) -> &str {
        match self {
            Self::Head => "HEAD",
            Self::Current(name) | Self::Branch(name) | Self::Remote(name) | Self::Tag(name) => name,
        }
    }
}

/// One line of the history.
///
/// # Example
///
/// ```rust
/// use git_client::git::parse_log;
///
/// let line = "0a1b\u{1f}0a\u{1f}Ada\u{1f}ada@example.com\u{1f}0\u{1f}1970-01-01\u{1f}\u{1f}\u{1f}Start\0";
/// let commits = parse_log(line.as_bytes());
/// assert_eq!(commits[0].subject, "Start");
/// assert_eq!(commits[0].author, "Ada");
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommitSummary {
    /// Full commit hash.
    pub id: String,
    /// Abbreviated hash.
    pub short: String,
    /// Author name.
    pub author: String,
    /// Author address.
    pub email: String,
    /// Author time in seconds since 1970.
    pub time: i64,
    /// Author time as local date and time.
    pub date: String,
    /// Parent hashes; more than one for a merge.
    pub parents: Vec<String>,
    /// Branches and tags on this commit.
    pub refs: Vec<RefName>,
    /// First line of the message.
    pub subject: String,
}

/// A commit with its full message and changed files.
///
/// # Example
///
/// ```rust
/// use git_client::git::CommitDetail;
///
/// assert!(CommitDetail::default().files.is_empty());
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommitDetail {
    /// The line of the history.
    pub summary: CommitSummary,
    /// The message after the first line.
    pub body: String,
    /// Files changed against the first parent.
    pub files: Vec<FileChange>,
}

/// Parses `git log -z` output in the app's format.
///
/// # Example
///
/// ```rust
/// use git_client::git::parse_log;
///
/// assert!(parse_log(b"").is_empty());
/// ```
pub fn parse_log(output: &[u8]) -> Vec<CommitSummary> {
    output
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
        .filter_map(|record| parse_commit(&String::from_utf8_lossy(record)))
        .collect()
}

pub(crate) fn parse_commit(record: &str) -> Option<CommitSummary> {
    let mut fields = record.splitn(9, '\x1f');
    Some(CommitSummary {
        id: fields.next()?.trim_start_matches('\n').into(),
        short: fields.next()?.into(),
        author: fields.next()?.into(),
        email: fields.next()?.into(),
        time: fields.next()?.parse().unwrap_or(0),
        date: fields.next()?.into(),
        parents: fields.next()?.split_whitespace().map(Into::into).collect(),
        refs: parse_refs(fields.next()?),
        subject: fields.next()?.into(),
    })
}

/// Parses `%D` with `--decorate=full`.
fn parse_refs(names: &str) -> Vec<RefName> {
    names
        .split(", ")
        .filter_map(|name| {
            if let Some(branch) = name.strip_prefix("HEAD -> refs/heads/") {
                Some(RefName::Current(branch.into()))
            } else if name == "HEAD" {
                Some(RefName::Head)
            } else if let Some(tag) = name.strip_prefix("tag: refs/tags/") {
                Some(RefName::Tag(tag.into()))
            } else if let Some(branch) = name.strip_prefix("refs/heads/") {
                Some(RefName::Branch(branch.into()))
            } else {
                let remote = name.strip_prefix("refs/remotes/")?;
                (!remote.ends_with("/HEAD")).then(|| RefName::Remote(remote.into()))
            }
        })
        .collect()
}

/// Parses `--name-status -z` output.
///
/// # Example
///
/// ```rust
/// use git_client::git::{ChangeKind, parse_name_status};
///
/// let files = parse_name_status(b"R087\0old.txt\0new.txt\0M\0a.rs\0");
/// assert_eq!(files[0].kind, ChangeKind::Renamed);
/// assert_eq!(files[0].path.display(), "new.txt");
/// assert_eq!(files[1].kind, ChangeKind::Modified);
/// ```
pub fn parse_name_status(output: &[u8]) -> Vec<FileChange> {
    let mut records = output.split(|byte| *byte == 0);
    let mut files = Vec::new();
    while let Some(status) = records.next() {
        // `git show` may put a blank line before the list.
        let Some(code) = status.iter().find(|byte| !byte.is_ascii_whitespace()) else {
            continue;
        };
        let Some(kind) = ChangeKind::from_code(*code) else {
            continue;
        };
        let Some(first) = records.next() else {
            break;
        };
        let (path, orig) = if matches!(kind, ChangeKind::Renamed | ChangeKind::Copied) {
            let Some(second) = records.next() else {
                break;
            };
            (second, Some(RepoPath::new(first)))
        } else {
            (first, None)
        };
        files.push(FileChange {
            path: RepoPath::new(path),
            orig,
            kind,
        });
    }
    files
}
