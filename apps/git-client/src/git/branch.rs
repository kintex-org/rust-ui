//! `git for-each-ref` over local and remote branches.

/// The `--format` that [`parse_branches`] reads.
pub(crate) const BRANCH_FORMAT: &str =
    "%(HEAD)%00%(refname)%00%(upstream:short)%00%(upstream:track,nobracket)%00%(symref)";

/// A local or remote-tracking branch.
///
/// # Example
///
/// ```rust
/// use git_client::git::parse_branches;
///
/// let branches = parse_branches(b"*\0refs/heads/main\0origin/main\0ahead 1\0\n");
/// assert!(branches[0].current);
/// assert_eq!(branches[0].name, "main");
/// assert_eq!(branches[0].ahead, 1);
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Branch {
    /// Short name: `main`, or `origin/main` for a remote branch.
    pub name: String,
    /// A remote-tracking branch.
    pub remote: bool,
    /// The checked out branch.
    pub current: bool,
    /// The upstream of a local branch.
    pub upstream: Option<String>,
    /// Commits not in the upstream.
    pub ahead: u32,
    /// Upstream commits not in the branch.
    pub behind: u32,
    /// The upstream was deleted on the remote.
    pub gone: bool,
}

/// Parses `git for-each-ref` output in the app's format, one ref per line.
///
/// Symbolic refs such as `origin/HEAD` are left out.
///
/// # Example
///
/// ```rust
/// use git_client::git::parse_branches;
///
/// let branches = parse_branches(b" \0refs/remotes/origin/dev\0\0\0\n");
/// assert!(branches[0].remote);
/// assert_eq!(branches[0].name, "origin/dev");
/// ```
pub fn parse_branches(output: &[u8]) -> Vec<Branch> {
    let text = String::from_utf8_lossy(output);
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split('\0');
            let head = fields.next()?;
            let refname = fields.next()?;
            let upstream = fields.next().unwrap_or_default();
            let track = fields.next().unwrap_or_default();
            if fields.next().is_some_and(|symref| !symref.is_empty()) {
                return None;
            }
            let (name, remote) = match refname.strip_prefix("refs/heads/") {
                Some(name) => (name, false),
                None => (refname.strip_prefix("refs/remotes/")?, true),
            };
            let mut branch = Branch {
                name: name.into(),
                remote,
                current: head == "*",
                upstream: Some(upstream.to_string()).filter(|name| !name.is_empty()),
                gone: track == "gone",
                ..Branch::default()
            };
            for part in track.split(", ") {
                if let Some(count) = part.strip_prefix("ahead ") {
                    branch.ahead = count.parse().unwrap_or(0);
                } else if let Some(count) = part.strip_prefix("behind ") {
                    branch.behind = count.parse().unwrap_or(0);
                }
            }
            Some(branch)
        })
        .collect()
}
