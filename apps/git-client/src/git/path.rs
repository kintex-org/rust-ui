//! Paths exactly as git reports them.

use std::ffi::OsString;
use std::sync::Arc;

/// A path relative to the repository root, kept as the bytes git printed.
///
/// Git paths are byte strings and need not be valid UTF-8. The bytes are what
/// goes back to git; [`RepoPath::display`] is only for the screen.
///
/// # Example
///
/// ```rust
/// use git_client::git::RepoPath;
///
/// let path = RepoPath::new("src/main.rs");
/// assert_eq!(path.name(), "main.rs");
/// assert_eq!(path.parent(), "src");
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RepoPath(Arc<[u8]>);

impl RepoPath {
    /// Wraps the bytes of a path.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::RepoPath;
    ///
    /// assert_eq!(RepoPath::new("a b.txt").as_bytes(), b"a b.txt");
    /// ```
    pub fn new(bytes: impl AsRef<[u8]>) -> Self {
        Self(Arc::from(bytes.as_ref()))
    }

    /// Returns the raw bytes.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::RepoPath;
    ///
    /// assert_eq!(RepoPath::new("x").as_bytes(), b"x");
    /// ```
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Returns the path for the screen, replacing bytes that are not UTF-8.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::RepoPath;
    ///
    /// assert_eq!(RepoPath::new([b'a', 0xff]).display(), "a\u{fffd}");
    /// ```
    pub fn display(&self) -> String {
        String::from_utf8_lossy(&self.0).into_owned()
    }

    /// Returns the path as an argument for a child process.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::RepoPath;
    ///
    /// assert_eq!(RepoPath::new("a.txt").to_os(), "a.txt");
    /// ```
    pub fn to_os(&self) -> OsString {
        os_from_bytes(&self.0)
    }

    /// Returns the last component for the screen.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::RepoPath;
    ///
    /// assert_eq!(RepoPath::new("docs/guide.md").name(), "guide.md");
    /// ```
    pub fn name(&self) -> String {
        String::from_utf8_lossy(&self.0[self.split()..]).into_owned()
    }

    /// Returns the directory part for the screen, empty at the root.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::RepoPath;
    ///
    /// assert_eq!(RepoPath::new("README.md").parent(), "");
    /// ```
    pub fn parent(&self) -> String {
        let end = self.split().saturating_sub(1);
        String::from_utf8_lossy(&self.0[..end]).into_owned()
    }

    /// Returns the file extension in lower case, empty without one.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::RepoPath;
    ///
    /// assert_eq!(RepoPath::new("src/Lib.RS").extension(), "rs");
    /// ```
    pub fn extension(&self) -> String {
        let name = self.name();
        match name.rsplit_once('.') {
            Some((stem, extension)) if !stem.is_empty() => extension.to_ascii_lowercase(),
            _ => String::new(),
        }
    }

    /// Byte index where the last component starts. A trailing slash (an
    /// untracked nested repository) belongs to the name.
    fn split(&self) -> usize {
        let body = self.0.strip_suffix(b"/").unwrap_or(&self.0);
        body.iter()
            .rposition(|byte| *byte == b'/')
            .map_or(0, |at| at + 1)
    }
}

/// Converts bytes printed by git into an operating system string.
#[cfg(unix)]
pub(crate) fn os_from_bytes(bytes: &[u8]) -> OsString {
    use std::os::unix::ffi::OsStringExt;
    OsString::from_vec(bytes.to_vec())
}

/// Converts bytes printed by git into an operating system string. Git for
/// Windows prints paths as UTF-8.
#[cfg(not(unix))]
pub(crate) fn os_from_bytes(bytes: &[u8]) -> OsString {
    OsString::from(String::from_utf8_lossy(bytes).into_owned())
}
