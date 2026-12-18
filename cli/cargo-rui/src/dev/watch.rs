//! Polling source watcher for `cargo rui dev`.
//!
//! The watcher snapshots every `src/**/*.rs` file of the package after each
//! successful build (the baseline) and re-reads them on every poll period.
//! Files are compared by content, so editor save strategies that preserve
//! mtimes cannot hide a change. File names are relative to the workspace root
//! with `/` separators, matching the `file!()` form the compiled app stores.

use std::collections::BTreeMap;
use std::path::Path;

/// One detected source change with both sides of the comparison.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Change {
    /// Workspace-root-relative file name with `/` separators.
    pub(crate) file: String,
    /// Build-time content, empty for a new file.
    pub(crate) baseline: String,
    /// Current content, empty for a deleted file.
    pub(crate) current: String,
}

/// The build-time source state of one package.
#[derive(Clone, Debug, Default)]
pub(crate) struct Baseline {
    files: BTreeMap<String, String>,
}

impl Baseline {
    /// Reads every `src/**/*.rs` file of the package below `package_dir`.
    pub(crate) fn snapshot(package_dir: &Path, workspace_root: &Path) -> std::io::Result<Self> {
        Ok(Self {
            files: collect(package_dir, workspace_root)?,
        })
    }

    /// Returns the changes between this baseline and the current disk state,
    /// sorted by file name. New files have an empty baseline, deleted files an
    /// empty current side.
    ///
    /// `sent` holds the last content the session sent per file. A file whose
    /// disk content is back at the baseline produces no regular change, but the
    /// app still holds that file's overrides: such a file is reported once with
    /// identical sides, so the app drops its overrides for it.
    pub(crate) fn diff(
        &self,
        package_dir: &Path,
        workspace_root: &Path,
        sent: &BTreeMap<String, String>,
    ) -> std::io::Result<Vec<Change>> {
        let current = collect(package_dir, workspace_root)?;
        let mut changes = Vec::new();
        for (file, content) in &current {
            match self.files.get(file) {
                Some(baseline) if baseline == content => {}
                Some(baseline) => changes.push(Change {
                    file: file.clone(),
                    baseline: baseline.clone(),
                    current: content.clone(),
                }),
                None => changes.push(Change {
                    file: file.clone(),
                    baseline: String::new(),
                    current: content.clone(),
                }),
            }
        }
        for (file, baseline) in &self.files {
            if !current.contains_key(file) {
                changes.push(Change {
                    file: file.clone(),
                    baseline: baseline.clone(),
                    current: String::new(),
                });
            }
        }
        for (file, last) in sent {
            if changes.iter().any(|change| change.file == *file) {
                continue;
            }
            let disk = current.get(file).map(String::as_str).unwrap_or("");
            let base = self.files.get(file).map(String::as_str).unwrap_or("");
            if disk == base && last != disk {
                changes.push(Change {
                    file: file.clone(),
                    baseline: base.to_string(),
                    current: disk.to_string(),
                });
            }
        }
        changes.sort_by(|left, right| left.file.cmp(&right.file));
        Ok(changes)
    }
}

/// Collects all `.rs` files below `<package_dir>/src` keyed by their
/// workspace-root-relative name.
fn collect(package_dir: &Path, workspace_root: &Path) -> std::io::Result<BTreeMap<String, String>> {
    let mut files = BTreeMap::new();
    let src = package_dir.join("src");
    if src.is_dir() {
        collect_dir(&src, package_dir, workspace_root, &mut files)?;
    }
    Ok(files)
}

fn collect_dir(
    dir: &Path,
    package_dir: &Path,
    workspace_root: &Path,
    files: &mut BTreeMap<String, String>,
) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            collect_dir(&path, package_dir, workspace_root, files)?;
        } else if path.is_file() && path.extension().is_some_and(|ext| ext == "rs") {
            let name = relative_name(&path, package_dir, workspace_root);
            let content = std::fs::read_to_string(&path)?;
            files.insert(name, content);
        }
    }
    Ok(())
}

/// The `file!()` form of a path: relative to the workspace root when possible
/// (cargo compiles workspace members from the workspace root), otherwise
/// relative to the package directory, always with `/` separators.
fn relative_name(path: &Path, package_dir: &Path, workspace_root: &Path) -> String {
    let relative = path
        .strip_prefix(workspace_root)
        .or_else(|_| path.strip_prefix(package_dir))
        .unwrap_or(path);
    relative
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir {
        path: std::path::PathBuf,
    }

    impl TempDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("cargo-rui-dev-watch-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }

        fn write(&self, rel: &str, content: &str) {
            let path = self.path.join(rel);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("create parent");
            std::fs::write(path, content).expect("write file");
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn snapshot_collects_src_recursively_with_workspace_relative_names() {
        let dir = TempDir::new("snapshot");
        let package = dir.path.join("member");
        dir.write("member/src/main.rs", "fn main() {}\n");
        dir.write("member/src/ui/button.rs", "pub fn button() {}\n");
        dir.write("member/other/ignored.rs", "pub fn ignored() {}\n");
        dir.write("member/src/notes.txt", "not rust\n");

        let baseline = Baseline::snapshot(&package, &dir.path).expect("snapshot");
        let names: Vec<&String> = baseline.files.keys().collect();
        assert_eq!(names, vec!["member/src/main.rs", "member/src/ui/button.rs"]);
    }

    #[test]
    fn diff_detects_changed_new_and_deleted_files() {
        let dir = TempDir::new("diff");
        let package = dir.path.join("member");
        dir.write("member/src/main.rs", "fn main() {}\n");
        dir.write("member/src/ui.rs", "pub fn ui() {}\n");
        let baseline = Baseline::snapshot(&package, &dir.path).expect("snapshot");
        assert!(
            baseline
                .diff(&package, &dir.path, &BTreeMap::new())
                .expect("diff")
                .is_empty()
        );

        dir.write("member/src/main.rs", "fn main() { println!(\"hi\"); }\n");
        dir.write("member/src/new.rs", "pub fn new() {}\n");
        std::fs::remove_file(package.join("src/ui.rs")).expect("remove file");

        let changes = baseline
            .diff(&package, &dir.path, &BTreeMap::new())
            .expect("diff");
        let names: Vec<&str> = changes.iter().map(|change| change.file.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "member/src/main.rs",
                "member/src/new.rs",
                "member/src/ui.rs"
            ]
        );
        assert_eq!(changes[0].baseline, "fn main() {}\n");
        assert_eq!(changes[0].current, "fn main() { println!(\"hi\"); }\n");
        assert_eq!(changes[1].baseline, "", "a new file has an empty baseline");
        assert_eq!(
            changes[2].current, "",
            "a deleted file has an empty current side"
        );
    }

    #[test]
    fn diff_compares_content_not_mtime() {
        let dir = TempDir::new("content");
        let package = dir.path.join("member");
        dir.write("member/src/main.rs", "fn main() {}\n");
        let baseline = Baseline::snapshot(&package, &dir.path).expect("snapshot");
        // Rewrite the same content: no change even though the file was touched.
        dir.write("member/src/main.rs", "fn main() {}\n");
        assert!(
            baseline
                .diff(&package, &dir.path, &BTreeMap::new())
                .expect("diff")
                .is_empty()
        );
    }

    #[test]
    fn diff_reports_a_file_back_at_baseline_once() {
        let dir = TempDir::new("revert");
        let package = dir.path.join("member");
        dir.write("member/src/main.rs", "fn main() {}\n");
        dir.write("member/src/ui.rs", "pub fn ui() {}\n");
        let baseline = Baseline::snapshot(&package, &dir.path).expect("snapshot");
        let edited = String::from("fn main() { println!(\"hi\"); }\n");
        let mut sent = BTreeMap::new();
        sent.insert(String::from("member/src/main.rs"), edited.clone());
        sent.insert(
            String::from("member/src/ui.rs"),
            String::from("pub fn ui() {}\n"),
        );

        // main.rs is back at the baseline, ui.rs was sent unchanged content:
        // only main.rs is reported, with identical sides.
        let changes = baseline.diff(&package, &dir.path, &sent).expect("diff");
        assert_eq!(changes.len(), 1, "{changes:?}");
        assert_eq!(changes[0].file, "member/src/main.rs");
        assert_eq!(changes[0].baseline, "fn main() {}\n");
        assert_eq!(changes[0].current, "fn main() {}\n");

        // After the revert was sent, the same disk state reports nothing.
        sent.insert(
            String::from("member/src/main.rs"),
            String::from("fn main() {}\n"),
        );
        assert!(
            baseline
                .diff(&package, &dir.path, &sent)
                .expect("diff")
                .is_empty(),
            "a revert is sent exactly once"
        );
    }

    #[test]
    fn missing_src_directory_yields_an_empty_baseline() {
        let dir = TempDir::new("nosrc");
        let baseline = Baseline::snapshot(&dir.path, &dir.path).expect("snapshot");
        assert!(baseline.files.is_empty());
        assert!(
            baseline
                .diff(&dir.path, &dir.path, &BTreeMap::new())
                .expect("diff")
                .is_empty()
        );
    }
}
