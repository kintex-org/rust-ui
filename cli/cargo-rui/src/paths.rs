//! Target path validation.
//!
//! Registry content is untrusted, so every target path a registry item
//! requests is checked twice: syntactically (relative, no `..`) and against
//! the real filesystem (no symlink may lead outside the project).

use std::path::{Component, Path, PathBuf};

use crate::error::{Error, codes};

/// Validates a project-relative path from untrusted registry content.
///
/// Rejects empty paths, absolute paths, and any `..` component with
/// RUI0042. Returns the normalized relative path.
pub(crate) fn validate_relative(raw: &str) -> Result<PathBuf, Error> {
    let path = Path::new(raw);
    if raw.is_empty() {
        return Err(Error::new(
            codes::PATH_ESCAPE,
            "empty target path in registry item",
        ));
    }
    // Control characters (escape sequences, line breaks) would corrupt
    // header comments, lock files, and terminal output.
    if raw.chars().any(|c| c.is_control()) {
        return Err(Error::new(
            codes::PATH_ESCAPE,
            format!("target path `{raw}` contains control characters"),
        ));
    }
    // Drive letters and backslashes are separators on Windows but plain
    // characters on Unix; rejecting them keeps targets portable and stops
    // cross-platform escapes.
    let drive =
        raw.len() >= 2 && raw.as_bytes()[0].is_ascii_alphabetic() && raw.as_bytes()[1] == b':';
    if drive || raw.contains('\\') {
        return Err(Error::new(
            codes::PATH_ESCAPE,
            format!("target path `{raw}` is not a portable relative path"),
        ));
    }
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(Error::new(
                    codes::PATH_ESCAPE,
                    format!(
                        "target path `{raw}` leaves the project; use a relative path without `..`"
                    ),
                ));
            }
            Component::CurDir => {}
            Component::Normal(part) => normalized.push(part),
        }
    }
    if normalized.as_os_str().is_empty() {
        return Err(Error::new(
            codes::PATH_ESCAPE,
            format!("target path `{raw}` is not a usable relative path"),
        ));
    }
    Ok(normalized)
}

/// Resolves `relative` against `root` and proves the result stays inside
/// `root`, resolving symlinks of every existing path component.
///
/// The deepest existing ancestor of the target is canonicalized and must
/// start with the canonicalized project root; otherwise RUI0042 is returned.
/// Components that do not exist yet cannot be symlinks, so checking the
/// deepest existing ancestor covers the whole path.
pub(crate) fn ensure_within_root(root: &Path, relative: &Path) -> Result<PathBuf, Error> {
    let root_canon = std::fs::canonicalize(root).map_err(|error| {
        Error::new(
            codes::NOT_INITIALIZED,
            format!("cannot resolve project root {}: {error}", root.display()),
        )
    })?;
    let candidate = root.join(relative);
    let ancestor = deepest_existing_ancestor(&candidate).ok_or_else(|| {
        Error::new(
            codes::PATH_ESCAPE,
            format!("cannot resolve any ancestor of {}", candidate.display()),
        )
    })?;
    ensure_canonical_within(&ancestor_canon(ancestor)?, &root_canon, relative)?;
    Ok(candidate)
}

/// Confines `relative` to the directory `dir_rel` inside `root`, on top of
/// the project-level check.
///
/// When the directory exists, the deepest existing ancestor of the candidate
/// is canonicalized and must start with the canonicalized directory, so a
/// symlink inside the component directory cannot point outside it. When the
/// directory does not exist yet, no symlink inside it can exist and the
/// project-level check alone applies.
pub(crate) fn ensure_within_dir(
    root: &Path,
    dir_rel: &Path,
    relative: &Path,
) -> Result<PathBuf, Error> {
    let dir_abs = root.join(dir_rel);
    let candidate = dir_abs.join(relative);
    let Ok(dir_canon) = std::fs::canonicalize(&dir_abs) else {
        return Ok(candidate);
    };
    let ancestor = deepest_existing_ancestor(&candidate).ok_or_else(|| {
        Error::new(
            codes::PATH_ESCAPE,
            format!("cannot resolve any ancestor of {}", candidate.display()),
        )
    })?;
    ensure_canonical_within(&ancestor_canon(ancestor)?, &dir_canon, relative)?;
    Ok(candidate)
}

/// Returns the deepest existing ancestor of `path` (the path itself when it
/// exists).
fn deepest_existing_ancestor(path: &Path) -> Option<&Path> {
    let mut ancestor = path;
    loop {
        if std::fs::symlink_metadata(ancestor).is_ok() {
            return Some(ancestor);
        }
        ancestor = ancestor.parent()?;
    }
}

fn ancestor_canon(ancestor: &Path) -> Result<PathBuf, Error> {
    std::fs::canonicalize(ancestor).map_err(|error| {
        Error::new(
            codes::PATH_ESCAPE,
            format!("cannot resolve {}: {error}", ancestor.display()),
        )
    })
}

fn ensure_canonical_within(
    ancestor_canon: &Path,
    root_canon: &Path,
    relative: &Path,
) -> Result<(), Error> {
    if !ancestor_canon.starts_with(root_canon) {
        return Err(Error::new(
            codes::PATH_ESCAPE,
            format!(
                "target path `{}` leaves the allowed directory (resolves to {})",
                relative.display(),
                ancestor_canon.display()
            ),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_absolute_and_parent_paths() {
        for raw in [
            "/etc/passwd",
            "../outside.rs",
            "a/../../b.rs",
            "",
            "C:/evil.rs",
            "a\u{1b}[31m.rs",
            "a\nb.rs",
        ] {
            assert!(validate_relative(raw).is_err(), "accepted {raw:?}",);
        }
    }

    #[test]
    fn accepts_plain_relative_paths() {
        assert_eq!(
            validate_relative("src/ui/button.rs").expect("valid"),
            PathBuf::from("src/ui/button.rs")
        );
        assert_eq!(
            validate_relative("./button.rs").expect("valid"),
            PathBuf::from("button.rs")
        );
    }

    #[test]
    fn detects_symlink_escape() {
        let unique = format!(
            "cargo-rui-paths-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        );
        let base = std::env::temp_dir().join(unique);
        let project = base.join("project");
        let outside = base.join("outside");
        std::fs::create_dir_all(&project).expect("project dir");
        std::fs::create_dir_all(&outside).expect("outside dir");
        std::fs::write(outside.join("secret.rs"), "secret").expect("secret file");

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, project.join("link")).expect("symlink");
            let error = ensure_within_root(&project, Path::new("link/secret.rs"))
                .expect_err("symlink escape must fail");
            assert_eq!(error.code, codes::PATH_ESCAPE);
        }

        let ok = ensure_within_root(&project, Path::new("src/ui/button.rs")).expect("inside");
        assert!(ok.starts_with(&project));
        std::fs::remove_dir_all(&base).expect("cleanup");
    }
}
