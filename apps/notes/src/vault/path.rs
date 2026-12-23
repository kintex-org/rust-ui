//! Paths inside a notes folder and the rules for names typed by the user.

use std::fmt;

/// Longest name a user may give a note or folder, in bytes. It leaves room for
/// the suffixes added to avoid collisions.
const MAX_NAME_BYTES: usize = 200;

/// File name stems Windows reserves for devices.
const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Why a name typed by the user cannot be used.
///
/// # Example
///
/// ```rust
/// use notes::{NameError, check_name};
///
/// assert_eq!(check_name(".."), Err(NameError::Reserved));
/// assert_eq!(check_name("a/b"), Err(NameError::Separator));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameError {
    /// Nothing but whitespace.
    Empty,
    /// Contains `/` or `\`.
    Separator,
    /// Contains a character no common file system accepts.
    Character,
    /// `.`, `..` or a device name Windows reserves.
    Reserved,
    /// Starts with a dot, which would hide the file.
    Hidden,
    /// Ends with a dot or a space, which Windows removes.
    TrailingDot,
    /// Longer than 200 bytes.
    TooLong,
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "Enter a name.",
            Self::Separator => "A name cannot contain / or \\.",
            Self::Character => "A name cannot contain < > : \" | ? * or control characters.",
            Self::Reserved => "That name is reserved by the system.",
            Self::Hidden => "A name cannot start with a dot.",
            Self::TrailingDot => "A name cannot end with a dot or a space.",
            Self::TooLong => "That name is too long.",
        })
    }
}

/// Checks a name typed by the user for a new note or folder. Surrounding
/// whitespace is ignored; the trimmed name is returned.
///
/// # Example
///
/// ```rust
/// use notes::check_name;
///
/// assert_eq!(check_name("  Über uns "), Ok("Über uns"));
/// assert!(check_name("nul.md").is_err());
/// ```
pub fn check_name(name: &str) -> Result<&str, NameError> {
    // A trailing space is only trimmed, not reported: people type it by habit.
    let name = name.trim();
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    if name == "." || name == ".." {
        return Err(NameError::Reserved);
    }
    if name.contains(['/', '\\']) {
        return Err(NameError::Separator);
    }
    if name
        .chars()
        .any(|c| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
    {
        return Err(NameError::Character);
    }
    if name.starts_with('.') {
        return Err(NameError::Hidden);
    }
    if name.ends_with('.') {
        return Err(NameError::TrailingDot);
    }
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    if RESERVED.iter().any(|word| word.eq_ignore_ascii_case(stem)) {
        return Err(NameError::Reserved);
    }
    if name.len() > MAX_NAME_BYTES {
        return Err(NameError::TooLong);
    }
    Ok(name)
}

/// A path relative to the notes folder, with `/` between its parts. The empty
/// path is the folder itself. A `NotePath` never contains `.` or `..`.
///
/// # Example
///
/// ```rust
/// use notes::NotePath;
///
/// let path = NotePath::parse("work/Plan.md").expect("valid path");
/// assert_eq!(path.name(), "Plan.md");
/// assert_eq!(path.stem(), "Plan");
/// assert_eq!(path.parent().as_str(), "work");
/// assert!(NotePath::parse("../outside.md").is_none());
/// ```
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NotePath(String);

impl NotePath {
    /// The notes folder itself.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes::NotePath;
    ///
    /// assert!(NotePath::root().is_root());
    /// ```
    pub fn root() -> Self {
        Self(String::new())
    }

    /// Reads a relative path. Returns `None` for absolute paths and for paths
    /// with empty, `.` or `..` parts.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes::NotePath;
    ///
    /// assert!(NotePath::parse("a/b.md").is_some());
    /// assert!(NotePath::parse("/etc/passwd").is_none());
    /// assert!(NotePath::parse("a//b").is_none());
    /// ```
    pub fn parse(path: &str) -> Option<Self> {
        if path.is_empty() {
            return Some(Self::root());
        }
        let valid = path.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && !part.contains('\0')
                && !(cfg!(windows) && part.contains(['\\', ':']))
        });
        valid.then(|| Self(path.to_string()))
    }

    /// The path as text.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes::NotePath;
    ///
    /// assert_eq!(NotePath::root().as_str(), "");
    /// ```
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether this is the notes folder itself.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes::NotePath;
    ///
    /// assert!(!NotePath::parse("a.md").expect("valid").is_root());
    /// ```
    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    /// The parts from the folder down.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes::NotePath;
    ///
    /// let path = NotePath::parse("a/b.md").expect("valid");
    /// assert_eq!(path.parts().collect::<Vec<_>>(), ["a", "b.md"]);
    /// ```
    pub fn parts(&self) -> impl Iterator<Item = &str> {
        self.0.split('/').filter(|part| !part.is_empty())
    }

    /// The last part.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes::NotePath;
    ///
    /// assert_eq!(NotePath::parse("a/b.md").expect("valid").name(), "b.md");
    /// ```
    pub fn name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or_default()
    }

    /// The name without the Markdown extension.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes::NotePath;
    ///
    /// assert_eq!(NotePath::parse("v1.2 notes.markdown").expect("valid").stem(), "v1.2 notes");
    /// ```
    pub fn stem(&self) -> &str {
        let name = self.name();
        match name.rsplit_once('.') {
            Some((stem, extension)) if !stem.is_empty() && is_markdown_extension(extension) => stem,
            _ => name,
        }
    }

    /// The folder that holds this path; the notes folder for a top level path.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes::NotePath;
    ///
    /// assert!(NotePath::parse("a.md").expect("valid").parent().is_root());
    /// ```
    pub fn parent(&self) -> Self {
        match self.0.rsplit_once('/') {
            Some((parent, _)) => Self(parent.to_string()),
            None => Self::root(),
        }
    }

    /// The path of `name` inside this folder. `name` must be a single part.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes::NotePath;
    ///
    /// let folder = NotePath::parse("work").expect("valid");
    /// assert_eq!(folder.join("a.md").as_str(), "work/a.md");
    /// ```
    pub fn join(&self, name: &str) -> Self {
        debug_assert!(!name.contains('/') && name != "." && name != "..");
        if self.0.is_empty() {
            Self(name.to_string())
        } else {
            Self(format!("{}/{name}", self.0))
        }
    }

    /// Whether this path is `folder` or lies inside it.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes::NotePath;
    ///
    /// let folder = NotePath::parse("a").expect("valid");
    /// assert!(folder.join("b.md").is_within(&folder));
    /// assert!(!NotePath::parse("ab").expect("valid").is_within(&folder));
    /// ```
    pub fn is_within(&self, folder: &Self) -> bool {
        folder.is_root()
            || self.0 == folder.0
            || self
                .0
                .strip_prefix(&folder.0)
                .is_some_and(|rest| rest.starts_with('/'))
    }

    /// The path after `from` was renamed to `to`; unchanged when this path does
    /// not lie within `from`.
    pub(crate) fn moved(&self, from: &Self, to: &Self) -> Self {
        if self == from {
            to.clone()
        } else if !from.is_root() && self.is_within(from) {
            Self(format!("{}{}", to.0, &self.0[from.0.len()..]))
        } else {
            self.clone()
        }
    }
}

impl fmt::Debug for NotePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.0)
    }
}

impl fmt::Display for NotePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Whether a file extension marks a Markdown note.
pub(crate) fn is_markdown_extension(extension: &str) -> bool {
    extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("markdown")
}

/// Whether a file name is a Markdown note.
pub(crate) fn is_markdown_name(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(stem, extension)| !stem.is_empty() && is_markdown_extension(extension))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_the_user_are_checked() {
        for (name, error) in [
            ("", NameError::Empty),
            ("   ", NameError::Empty),
            (".", NameError::Reserved),
            ("..", NameError::Reserved),
            ("a/b", NameError::Separator),
            ("..\\b", NameError::Separator),
            ("a:b", NameError::Character),
            ("a\tb", NameError::Character),
            (".git", NameError::Hidden),
            ("end.", NameError::TrailingDot),
            ("CON", NameError::Reserved),
            ("com1.md", NameError::Reserved),
            ("Aux .txt", NameError::Reserved),
        ] {
            assert_eq!(check_name(name), Err(error), "{name:?}");
        }
        assert_eq!(check_name(&"ä".repeat(101)), Err(NameError::TooLong));
        for name in ["Über uns", "console", "a.b", "2026-12-23", "日記"] {
            assert_eq!(check_name(name), Ok(name));
        }
    }

    #[test]
    fn paths_reject_escapes() {
        for path in ["..", "../a", "a/../../b", "/abs", "a//b", "a/.", "a/"] {
            assert_eq!(NotePath::parse(path), None, "{path:?}");
        }
    }

    #[test]
    fn moving_a_folder_moves_what_is_inside() {
        let from = NotePath::parse("a").unwrap();
        let to = NotePath::parse("x/y").unwrap();
        let inner = NotePath::parse("a/b.md").unwrap();
        assert_eq!(inner.moved(&from, &to).as_str(), "x/y/b.md");
        assert_eq!(from.moved(&from, &to), to);
        let sibling = NotePath::parse("ab.md").unwrap();
        assert_eq!(sibling.moved(&from, &to), sibling);
    }
}
