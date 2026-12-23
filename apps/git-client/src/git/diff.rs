//! Unified diffs and the patches built from them.

/// Most bytes of a diff the app reads; larger diffs show a notice.
///
/// # Example
///
/// ```rust
/// assert_eq!(git_client::git::MAX_DIFF_BYTES, 8 * 1024 * 1024);
/// ```
pub const MAX_DIFF_BYTES: usize = 8 * 1024 * 1024;

/// Most lines of a diff the app shows.
pub(crate) const MAX_DIFF_LINES: usize = 100_000;

/// The kind of a line inside a hunk.
///
/// # Example
///
/// ```rust
/// use git_client::git::LineKind;
///
/// assert_eq!(LineKind::Added.sign(), "+");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    /// Unchanged.
    Context,
    /// Only in the new version.
    Added,
    /// Only in the old version.
    Removed,
    /// The `\ No newline at end of file` marker.
    NoNewline,
}

impl LineKind {
    /// Returns the sign column of the line.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::LineKind;
    ///
    /// assert_eq!(LineKind::Removed.sign(), "-");
    /// ```
    pub fn sign(self) -> &'static str {
        match self {
            Self::Added => "+",
            Self::Removed => "-",
            Self::Context | Self::NoNewline => " ",
        }
    }
}

/// One line of a hunk with its position in both versions.
///
/// # Example
///
/// ```rust
/// use git_client::git::{DiffBody, parse_diff};
///
/// let diff = parse_diff(b"@@ -1 +1 @@\n-old\n+new\n");
/// let DiffBody::Text(hunks) = &diff.body else { panic!("text") };
/// assert_eq!(hunks[0].lines[0].content(), b"old");
/// assert_eq!(hunks[0].lines[0].old_no, Some(1));
/// assert_eq!(hunks[0].lines[1].new_no, Some(1));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    /// Added, removed or unchanged.
    pub kind: LineKind,
    /// The line as git printed it, with its sign and without the `\n`.
    pub raw: Vec<u8>,
    /// Line number in the old version.
    pub old_no: Option<u32>,
    /// Line number in the new version.
    pub new_no: Option<u32>,
}

impl DiffLine {
    /// Returns the text of the line without sign and carriage return.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::{DiffLine, LineKind};
    ///
    /// let line = DiffLine {
    ///     kind: LineKind::Added,
    ///     raw: b"+text\r".to_vec(),
    ///     old_no: None,
    ///     new_no: Some(1),
    /// };
    /// assert_eq!(line.content(), b"text");
    /// ```
    pub fn content(&self) -> &[u8] {
        let body = self.raw.get(1..).unwrap_or_default();
        body.strip_suffix(b"\r").unwrap_or(body)
    }
}

/// One block of changes.
///
/// # Example
///
/// ```rust
/// use git_client::git::{DiffBody, parse_diff};
///
/// let diff = parse_diff(b"@@ -3,0 +4 @@ fn main()\n+x\n");
/// let DiffBody::Text(hunks) = &diff.body else { panic!("text") };
/// assert_eq!(hunks[0].header(), "@@ -3,0 +4 @@ fn main()");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    /// The `@@` line without the `\n`.
    pub header: Vec<u8>,
    /// The lines of the block.
    pub lines: Vec<DiffLine>,
}

impl Hunk {
    /// Returns the `@@` line for the screen.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::Hunk;
    ///
    /// let hunk = Hunk { header: b"@@ -1 +1 @@".to_vec(), lines: Vec::new() };
    /// assert_eq!(hunk.header(), "@@ -1 +1 @@");
    /// ```
    pub fn header(&self) -> String {
        String::from_utf8_lossy(&self.header).trim_end().to_string()
    }
}

/// What a diff holds.
///
/// # Example
///
/// ```rust
/// use git_client::git::{DiffBody, parse_diff};
///
/// let diff = parse_diff(b"diff --git a/x b/x\nBinary files a/x and b/x differ\n");
/// assert_eq!(diff.body, DiffBody::Binary);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffBody {
    /// Text changes; empty for a pure rename or mode change.
    Text(Vec<Hunk>),
    /// Git does not show the content.
    Binary,
    /// Too large to show.
    TooLarge,
    /// Unresolved merge conflict.
    Conflict,
}

/// The diff of one file.
///
/// # Example
///
/// ```rust
/// use git_client::git::parse_diff;
///
/// let diff = parse_diff(b"diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b\n");
/// assert_eq!((diff.added, diff.removed), (1, 1));
/// let patch = diff.hunk_patch(0).unwrap();
/// assert!(patch.ends_with(b"@@ -1 +1 @@\n-a\n+b\n"));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDiff {
    /// The lines before the first hunk.
    pub header: Vec<Vec<u8>>,
    /// The content.
    pub body: DiffBody,
    /// Added lines.
    pub added: usize,
    /// Removed lines.
    pub removed: usize,
    /// Single hunks can be staged: the diff changes the content of one
    /// existing file.
    pub partial: bool,
}

impl FileDiff {
    /// Returns a diff without content, for the notices.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::{DiffBody, FileDiff};
    ///
    /// assert!(!FileDiff::notice(DiffBody::TooLarge).partial);
    /// ```
    pub fn notice(body: DiffBody) -> Self {
        Self {
            header: Vec::new(),
            body,
            added: 0,
            removed: 0,
            partial: false,
        }
    }

    /// Builds a patch holding only hunk `index`, or `None` when the diff does
    /// not allow staging single hunks.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::parse_diff;
    ///
    /// let diff = parse_diff(b"diff --git a/x b/x\nnew file mode 100644\n@@ -0,0 +1 @@\n+a\n");
    /// assert!(diff.hunk_patch(0).is_none());
    /// ```
    pub fn hunk_patch(&self, index: usize) -> Option<Vec<u8>> {
        let DiffBody::Text(hunks) = &self.body else {
            return None;
        };
        let hunk = hunks.get(index).filter(|_| self.partial)?;
        let mut patch = Vec::new();
        let lines = self
            .header
            .iter()
            // A mode change belongs to the whole file, not to one hunk.
            .filter(|line| !line.starts_with(b"old mode ") && !line.starts_with(b"new mode "))
            .chain(std::iter::once(&hunk.header))
            .chain(hunk.lines.iter().map(|line| &line.raw));
        for line in lines {
            patch.extend_from_slice(line);
            patch.push(b'\n');
        }
        Some(patch)
    }
}

/// Parses the unified diff of one file.
///
/// # Example
///
/// ```rust
/// use git_client::git::{DiffBody, parse_diff};
///
/// assert_eq!(parse_diff(b"").body, DiffBody::Text(Vec::new()));
/// ```
pub fn parse_diff(output: &[u8]) -> FileDiff {
    let mut header: Vec<Vec<u8>> = Vec::new();
    let mut hunks: Vec<Hunk> = Vec::new();
    let (mut added, mut removed, mut total) = (0, 0, 0);
    let mut partial = true;
    let mut binary = false;
    // Lines still expected in the open hunk, and the next line numbers.
    let (mut old_left, mut new_left) = (0u32, 0u32);
    let (mut old_no, mut new_no) = (0u32, 0u32);
    let body = output.strip_suffix(b"\n").unwrap_or(output);
    for line in body.split(|byte| *byte == b'\n') {
        let open = old_left > 0 || new_left > 0;
        let marker = line.first() == Some(&b'\\');
        if (open || marker)
            && let Some(hunk) = hunks.last_mut()
        {
            let kind = match line.first() {
                Some(b'+') => LineKind::Added,
                Some(b'-') => LineKind::Removed,
                Some(b'\\') => LineKind::NoNewline,
                _ => LineKind::Context,
            };
            let mut entry = DiffLine {
                kind,
                raw: line.to_vec(),
                old_no: None,
                new_no: None,
            };
            if matches!(kind, LineKind::Context | LineKind::Removed) {
                entry.old_no = Some(old_no);
                old_no += 1;
                old_left = old_left.saturating_sub(1);
            }
            if matches!(kind, LineKind::Context | LineKind::Added) {
                entry.new_no = Some(new_no);
                new_no += 1;
                new_left = new_left.saturating_sub(1);
            }
            added += usize::from(kind == LineKind::Added);
            removed += usize::from(kind == LineKind::Removed);
            total += 1;
            if total > MAX_DIFF_LINES {
                return FileDiff::notice(DiffBody::TooLarge);
            }
            hunk.lines.push(entry);
        } else if line.starts_with(b"@@@") {
            return FileDiff::notice(DiffBody::Conflict);
        } else if let Some(range) = line.strip_prefix(b"@@ -") {
            let text = String::from_utf8_lossy(range);
            let mut parts = text.split(' ');
            let old = parse_range(parts.next().unwrap_or_default());
            let new = parse_range(parts.next().unwrap_or_default().trim_start_matches('+'));
            (old_no, old_left) = old;
            (new_no, new_left) = new;
            hunks.push(Hunk {
                header: line.to_vec(),
                lines: Vec::new(),
            });
        } else if !line.is_empty() {
            binary |= line.starts_with(b"Binary files ") || line == b"GIT binary patch";
            // A second section, for example a file that became a symbolic
            // link, cannot be split into single hunks.
            partial &= !(line.starts_with(b"diff --git ") && !header.is_empty())
                && !line.starts_with(b"new file mode ")
                && !line.starts_with(b"deleted file mode ")
                && !line.starts_with(b"rename from ")
                && !line.starts_with(b"copy from ");
            header.push(line.to_vec());
        }
    }
    if binary {
        return FileDiff {
            header,
            ..FileDiff::notice(DiffBody::Binary)
        };
    }
    partial &= !header.is_empty() && !hunks.is_empty();
    FileDiff {
        header,
        body: DiffBody::Text(hunks),
        added,
        removed,
        partial,
    }
}

/// Parses `start,count` of a hunk header; the count defaults to one.
fn parse_range(range: &str) -> (u32, u32) {
    let mut parts = range.splitn(2, ',');
    let start = parts.next().and_then(|n| n.parse().ok()).unwrap_or(0);
    let count = parts.next().map_or(1, |n| n.parse().unwrap_or(0));
    (start, count)
}
