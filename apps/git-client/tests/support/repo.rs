//! Temporary real repositories with the user's git configuration switched off.
//!
//! Each test target uses a different part of it.
#![allow(dead_code)]

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use git_client::git::{Action, Backend, CancelToken, CliGit, Repository, Snapshot};

/// A folder below the system temp folder, removed on drop.
pub struct TempDir(PathBuf);

impl TempDir {
    /// Creates an empty folder whose name holds `label`.
    pub fn new(label: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "git-client-test-{}-{}-{label}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("temp dir");
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs git with an isolated configuration and returns its output.
pub fn git<S: AsRef<OsStr>>(cwd: &Path, args: &[S]) -> String {
    let output = Command::new("git")
        .current_dir(cwd)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("LC_ALL", "C")
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args.iter().map(AsRef::as_ref).collect::<Vec<_>>(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The backend the tests use: same isolation as [`git`].
pub fn backend() -> CliGit {
    CliGit::new()
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
}

/// A repository on `main` with a local identity.
pub struct TestRepo {
    pub dir: TempDir,
}

impl TestRepo {
    pub fn new(label: &str) -> Self {
        let repo = Self {
            dir: TempDir::new(label),
        };
        repo.git(&["init", "--quiet", "--initial-branch=main"]);
        repo.identify();
        repo
    }

    pub fn identify(&self) {
        self.git(&["config", "user.name", "Test Author"]);
        self.git(&["config", "user.email", "author@example.com"]);
        self.git(&["config", "commit.gpgsign", "false"]);
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    pub fn git(&self, args: &[&str]) -> String {
        git(self.path(), args)
    }

    pub fn write(&self, name: &str, content: impl AsRef<[u8]>) {
        let path = self.path().join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("parent");
        }
        std::fs::write(path, content).expect("write");
    }

    pub fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path().join(name)).expect("read")
    }

    pub fn commit_all(&self, message: &str) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--message", message]);
    }

    pub fn open(&self) -> Arc<dyn Repository> {
        backend().open(self.path()).expect("open")
    }
}

/// Runs an action and expects success.
pub fn run(repository: &Arc<dyn Repository>, action: Action) {
    repository
        .run(&action, &CancelToken::new())
        .unwrap_or_else(|error| panic!("{action:?}: {error}"));
}

pub fn snapshot(repository: &Arc<dyn Repository>) -> Snapshot {
    repository.snapshot().expect("snapshot")
}
