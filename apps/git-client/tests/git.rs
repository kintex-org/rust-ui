//! The git layer against real temporary repositories.

#[path = "support/repo.rs"]
mod repo;

use git_client::git::{
    Action, Backend, CancelToken, ChangeKind, DiffBody, DiffTarget, FileChange, GitError, HunkMode,
    LineKind, LogQuery, RefName, RepoPath, Repository,
};
use repo::{TempDir, TestRepo, backend, git, run, snapshot};

fn names(files: &[FileChange]) -> Vec<(String, ChangeKind)> {
    files
        .iter()
        .map(|file| (file.path.display(), file.kind))
        .collect()
}

fn hunks(repository: &std::sync::Arc<dyn Repository>, target: &DiffTarget) -> usize {
    match repository.diff(target).expect("diff").body {
        DiffBody::Text(hunks) => hunks.len(),
        other => panic!("not text: {other:?}"),
    }
}

/// Twenty numbered lines, so edits at both ends give two hunks.
fn numbered() -> String {
    (1..=20).map(|n| format!("line {n}\n")).collect()
}

#[test]
fn names_with_spaces_umlauts_and_pattern_characters() {
    let repo = TestRepo::new("names mit Ümlaut");
    let odd = [
        "Mit Leerzeichen.txt",
        "Überraschung ß.md",
        "star*.txt",
        ":colon",
        "-dash",
        "sub dir/inner.txt",
    ];
    for name in odd {
        repo.write(name, "one\n");
    }
    let repository = repo.open();
    let before = snapshot(&repository);
    assert_eq!(before.status.unstaged.len(), odd.len());
    assert!(before.status.head.oid.is_none());
    assert_eq!(before.status.head.branch.as_deref(), Some("main"));

    for file in &before.status.unstaged {
        let diff = repository
            .diff(&DiffTarget::Unstaged(file.clone()))
            .expect("untracked diff");
        assert_eq!(diff.added, 1, "{}", file.path.display());
        run(&repository, Action::Stage(vec![file.path.clone()]));
    }
    let staged = snapshot(&repository).status.staged;
    assert_eq!(staged.len(), odd.len());

    // Unstaging works before the first commit, and `*` stays a file name.
    run(
        &repository,
        Action::Unstage(vec![RepoPath::new("star*.txt")]),
    );
    let status = snapshot(&repository).status;
    assert_eq!(status.staged.len(), odd.len() - 1);
    assert_eq!(
        names(&status.unstaged),
        [("star*.txt".into(), ChangeKind::Untracked)]
    );

    run(&repository, Action::UnstageAll);
    assert!(snapshot(&repository).status.staged.is_empty());
    run(&repository, Action::StageAll);
    run(
        &repository,
        Action::Commit {
            message: "Start: Ümlaute\n\n# not a comment\nBody".into(),
            amend: false,
        },
    );
    assert!(snapshot(&repository).status.unstaged.is_empty());
    let log = repository
        .log(&LogQuery {
            limit: 10,
            ..LogQuery::default()
        })
        .expect("log");
    assert_eq!(log[0].subject, "Start: Ümlaute");
    let detail = repository.commit_detail(&log[0].id).expect("detail");
    assert_eq!(detail.body, "# not a comment\nBody");
    assert_eq!(detail.files.len(), odd.len());
}

#[cfg(target_os = "linux")]
#[test]
fn names_that_are_not_utf8() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let repo = TestRepo::new("bytes");
    std::fs::write(repo.path().join(OsStr::from_bytes(b"caf\xe9.txt")), "x\n").unwrap();
    let repository = repo.open();
    let status = snapshot(&repository).status;
    assert_eq!(status.unstaged[0].path.as_bytes(), b"caf\xe9.txt");
    run(
        &repository,
        Action::Stage(vec![status.unstaged[0].path.clone()]),
    );
    let staged = snapshot(&repository).status.staged;
    assert_eq!(staged[0].kind, ChangeKind::Added);
}

/// APFS refuses such file names, so the index is filled directly.
#[cfg(unix)]
#[test]
fn a_tree_entry_that_is_not_utf8_keeps_its_bytes() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let repo = TestRepo::new("bytes-index");
    repo.write("seed", "x\n");
    repo.commit_all("seed");
    let blob = repo.git(&["rev-parse", "HEAD:seed"]);
    let entry = [
        OsStr::new("update-index"),
        OsStr::new("--add"),
        OsStr::new("--cacheinfo"),
        OsStr::new("100644"),
        OsStr::new(blob.trim()),
        OsStr::from_bytes(b"caf\xe9.txt"),
    ];
    git(repo.path(), &entry);
    let repository = repo.open();
    let status = snapshot(&repository).status;
    assert_eq!(status.staged[0].path.as_bytes(), b"caf\xe9.txt");
    assert_eq!(status.staged[0].path.display(), "caf\u{fffd}.txt");
    let diff = repository
        .diff(&DiffTarget::Staged(status.staged[0].clone()))
        .expect("diff");
    assert_eq!(diff.added, 1);
    run(
        &repository,
        Action::Unstage(vec![status.staged[0].path.clone()]),
    );
    assert!(snapshot(&repository).status.staged.is_empty());
}

#[test]
fn hunks_are_staged_unstaged_and_discarded_one_at_a_time() {
    let repo = TestRepo::new("hunks");
    repo.write("a file.txt", numbered());
    repo.commit_all("numbers");
    repo.write(
        "a file.txt",
        numbered()
            .replace("line 2\n", "line two\n")
            .replace("line 19\n", "line nineteen\n"),
    );
    let repository = repo.open();
    let file = snapshot(&repository).status.unstaged[0].clone();
    let unstaged = DiffTarget::Unstaged(file.clone());
    let diff = repository.diff(&unstaged).expect("diff");
    assert!(diff.partial);
    assert_eq!(hunks(&repository, &unstaged), 2);

    // Stage only the second hunk.
    run(
        &repository,
        Action::ApplyHunk {
            patch: diff.hunk_patch(1).expect("patch"),
            mode: HunkMode::Stage,
        },
    );
    let cached = repo.git(&["diff", "--cached"]);
    assert!(cached.contains("+line nineteen"), "{cached}");
    assert!(!cached.contains("line two"), "{cached}");
    let status = snapshot(&repository).status;
    assert_eq!(status.staged.len(), 1);
    assert_eq!(status.unstaged.len(), 1);

    // Take it out of the index again.
    let staged = DiffTarget::Staged(status.staged[0].clone());
    let diff = repository.diff(&staged).expect("staged diff");
    run(
        &repository,
        Action::ApplyHunk {
            patch: diff.hunk_patch(0).expect("patch"),
            mode: HunkMode::Unstage,
        },
    );
    assert_eq!(repo.git(&["diff", "--cached"]), "");

    // Discard the first hunk from the work tree only.
    let diff = repository.diff(&unstaged).expect("diff");
    run(
        &repository,
        Action::ApplyHunk {
            patch: diff.hunk_patch(0).expect("patch"),
            mode: HunkMode::Discard,
        },
    );
    assert_eq!(
        repo.read("a file.txt"),
        numbered().replace("line 19\n", "line nineteen\n")
    );
}

#[test]
fn hunk_staging_keeps_crlf_and_a_missing_final_newline() {
    let repo = TestRepo::new("crlf");
    let old: String = (1..=12).map(|n| format!("row {n}\r\n")).collect::<String>() + "end";
    repo.write("dos.txt", &old);
    repo.commit_all("dos");
    let new = old
        .replace("row 1\r\n", "row one\r\n")
        .replace("end", "END");
    repo.write("dos.txt", &new);
    let repository = repo.open();
    let file = snapshot(&repository).status.unstaged[0].clone();
    let diff = repository.diff(&DiffTarget::Unstaged(file)).expect("diff");
    let DiffBody::Text(found) = &diff.body else {
        panic!("text");
    };
    assert_eq!(found.len(), 2);
    assert!(
        found[1]
            .lines
            .iter()
            .any(|line| line.kind == LineKind::NoNewline)
    );
    for hunk in [1, 0] {
        let patch = diff.hunk_patch(hunk).expect("patch");
        run(
            &repository,
            Action::ApplyHunk {
                patch,
                mode: HunkMode::Stage,
            },
        );
    }
    assert_eq!(repo.git(&["diff"]), "");
    assert_eq!(repo.git(&["show", ":dos.txt"]), new);
}

#[test]
fn a_stale_patch_is_refused() {
    let repo = TestRepo::new("stale");
    repo.write("f", "a\n");
    repo.commit_all("a");
    repo.write("f", "b\n");
    let repository = repo.open();
    let file = snapshot(&repository).status.unstaged[0].clone();
    let patch = repository
        .diff(&DiffTarget::Unstaged(file))
        .expect("diff")
        .hunk_patch(0)
        .expect("patch");
    repo.write("f", "c\n");
    repo.git(&["add", "f"]);
    let error = repository
        .run(
            &Action::ApplyHunk {
                patch,
                mode: HunkMode::Stage,
            },
            &CancelToken::new(),
        )
        .expect_err("the index moved on");
    assert!(matches!(&error, GitError::Failed { command, .. } if command == "apply"));
    assert!(error.stderr().contains("patch"), "{error}");
}

#[test]
fn renames_are_one_change_and_can_be_unstaged() {
    let repo = TestRepo::new("rename");
    repo.write("old name.txt", numbered());
    repo.commit_all("numbers");
    repo.git(&["mv", "old name.txt", "neuer Name.txt"]);
    repo.write("neuer Name.txt", numbered().replace("line 3\n", "drei\n"));
    repo.git(&["add", "neuer Name.txt"]);
    let repository = repo.open();
    let status = snapshot(&repository).status;
    let change = status.staged[0].clone();
    assert_eq!(change.kind, ChangeKind::Renamed);
    assert_eq!(change.orig, Some(RepoPath::new("old name.txt")));
    let diff = repository
        .diff(&DiffTarget::Staged(change.clone()))
        .expect("diff");
    assert_eq!((diff.added, diff.removed), (1, 1));
    assert!(!diff.partial, "a rename is staged as a whole file");

    run(
        &repository,
        Action::Unstage(change.paths().cloned().collect()),
    );
    assert!(snapshot(&repository).status.staged.is_empty());
}

#[test]
fn binary_and_very_large_files_get_a_notice() {
    let repo = TestRepo::new("binary");
    repo.write("image.bin", [0u8, 1, 2, 0, 3]);
    repo.write("huge.txt", "x".repeat(9 * 1024 * 1024));
    let repository = repo.open();
    let files = snapshot(&repository).status.unstaged;
    for file in files {
        let expected = if file.path.display() == "image.bin" {
            DiffBody::Binary
        } else {
            DiffBody::TooLarge
        };
        let diff = repository.diff(&DiffTarget::Unstaged(file)).expect("diff");
        assert_eq!(diff.body, expected);
    }
}

#[test]
fn discard_restores_tracked_files_and_deletes_untracked_ones() {
    let repo = TestRepo::new("discard");
    repo.write("kept.txt", "kept\n");
    repo.write("gone.txt", "gone\n");
    repo.commit_all("two files");
    repo.write("kept.txt", "changed\n");
    std::fs::remove_file(repo.path().join("gone.txt")).unwrap();
    repo.write("dir/new.txt", "new\n");
    let repository = repo.open();
    let files = snapshot(&repository).status.unstaged;
    assert_eq!(files.len(), 3);
    run(&repository, Action::Discard(files));
    assert_eq!(repo.read("kept.txt"), "kept\n");
    assert_eq!(repo.read("gone.txt"), "gone\n");
    assert!(!repo.path().join("dir/new.txt").exists());
    assert!(snapshot(&repository).status.unstaged.is_empty());
}

#[test]
fn detached_head_amend_and_merge_state() {
    let repo = TestRepo::new("detached");
    repo.write("f", "1\n");
    repo.commit_all("first");
    repo.write("f", "2\n");
    repo.commit_all("second");
    repo.git(&["switch", "--quiet", "--detach", "HEAD~1"]);
    let repository = repo.open();
    let status = snapshot(&repository).status;
    assert!(status.head.branch.is_none());
    assert!(status.head.name().starts_with("Detached at "));
    let error = repository
        .run(&Action::Push, &CancelToken::new())
        .expect_err("detached");
    assert!(error.stderr().contains("detached"), "{error}");
    let log = repository
        .log(&LogQuery {
            limit: 5,
            ..LogQuery::default()
        })
        .expect("log");
    assert_eq!(log[0].refs, [RefName::Head]);

    run(&repository, Action::Switch("main".into()));
    assert_eq!(repository.head_message().unwrap(), "second");
    run(
        &repository,
        Action::Commit {
            message: "second, amended".into(),
            amend: true,
        },
    );
    assert_eq!(repository.head_message().unwrap(), "second, amended");
    assert!(!snapshot(&repository).merging);
}

#[test]
fn history_pages_and_searches() {
    let repo = TestRepo::new("history");
    for n in 1..=5 {
        repo.write(&format!("file{n}.txt"), format!("{n}\n"));
        repo.commit_all(&format!("commit number {n}"));
    }
    repo.git(&["tag", "v1.0", "HEAD~2"]);
    repo.git(&["config", "log.showSignature", "true"]);
    repo.git(&["config", "log.decorate", "no"]);
    repo.git(&["config", "diff.noprefix", "true"]);
    let repository = repo.open();
    let page = |skip, search: &str| {
        repository
            .log(&LogQuery {
                skip,
                limit: 2,
                search: search.into(),
            })
            .expect("log")
    };
    let subjects = |skip, search: &str| {
        page(skip, search)
            .into_iter()
            .map(|commit| commit.subject)
            .collect::<Vec<_>>()
    };
    assert_eq!(subjects(0, ""), ["commit number 5", "commit number 4"]);
    assert_eq!(subjects(4, ""), ["commit number 1"]);
    assert_eq!(subjects(0, "NUMBER 3"), ["commit number 3"]);
    assert_eq!(subjects(0, "author:test").len(), 2);
    assert!(subjects(0, "author:nobody").is_empty());
    assert_eq!(subjects(0, "path:file2.txt"), ["commit number 2"]);
    let third = page(0, "number 3").remove(0);
    assert_eq!(third.refs, [RefName::Tag("v1.0".into())]);
    assert_eq!(subjects(0, &third.short), ["commit number 3"]);
    assert!(subjects(1, &third.short).is_empty());
    // A leading dash is only text to search for.
    assert!(subjects(0, "--all").is_empty());

    let detail = repository.commit_detail(&third.id).expect("detail");
    assert_eq!(
        detail.files,
        [FileChange::new("file3.txt", ChangeKind::Added)]
    );
    let diff = repository
        .diff(&DiffTarget::Commit {
            id: third.id,
            file: detail.files[0].clone(),
        })
        .expect("commit diff");
    assert_eq!(diff.added, 1);
    assert!(repository.commit_detail("--all").is_err());
}

#[test]
fn a_merge_lists_its_changes_against_the_first_parent() {
    let repo = TestRepo::new("merge");
    repo.write("base", "base\n");
    repo.commit_all("base");
    repo.git(&["switch", "--quiet", "--create", "side"]);
    repo.write("side.txt", "side\n");
    repo.commit_all("side work");
    repo.git(&["switch", "--quiet", "main"]);
    repo.write("main.txt", "main\n");
    repo.commit_all("main work");
    repo.git(&["merge", "--quiet", "--no-edit", "side"]);
    let repository = repo.open();
    let head = repository
        .log(&LogQuery {
            limit: 1,
            ..LogQuery::default()
        })
        .unwrap()
        .remove(0);
    assert_eq!(head.parents.len(), 2);
    let detail = repository.commit_detail(&head.id).unwrap();
    assert_eq!(
        names(&detail.files),
        [("side.txt".into(), ChangeKind::Added)]
    );
}

#[test]
fn conflicts_are_listed_and_named() {
    let repo = TestRepo::new("conflict");
    repo.write("f", "base\n");
    repo.commit_all("base");
    repo.git(&["switch", "--quiet", "--create", "side"]);
    repo.write("f", "side\n");
    repo.commit_all("side");
    repo.git(&["switch", "--quiet", "main"]);
    repo.write("f", "main\n");
    repo.commit_all("main");
    let merge = std::process::Command::new("git")
        .current_dir(repo.path())
        .args(["merge", "side"])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(!merge.status.success());
    let repository = repo.open();
    let found = snapshot(&repository);
    assert!(found.merging);
    assert_eq!(
        names(&found.status.unstaged),
        [("f".into(), ChangeKind::Conflicted)]
    );
    let diff = repository
        .diff(&DiffTarget::Unstaged(found.status.unstaged[0].clone()))
        .unwrap();
    assert_eq!(diff.body, DiffBody::Conflict);
}

#[test]
fn branches_are_created_switched_and_deleted() {
    let repo = TestRepo::new("branches");
    repo.write("f", "1\n");
    repo.commit_all("first");
    let repository = repo.open();
    let current = || {
        snapshot(&repository)
            .branches
            .into_iter()
            .find(|branch| branch.current)
            .map(|branch| branch.name)
    };
    run(
        &repository,
        Action::CreateBranch {
            name: "feature/ümlaut".into(),
            switch: true,
        },
    );
    assert_eq!(current().as_deref(), Some("feature/ümlaut"));
    repo.write("f", "2\n");
    repo.commit_all("only on the feature");
    run(&repository, Action::Switch("main".into()));
    let delete = |force| Action::DeleteBranch {
        name: "feature/ümlaut".into(),
        force,
    };
    let error = repository
        .run(&delete(false), &CancelToken::new())
        .expect_err("not merged");
    assert!(error.stderr().contains("not fully merged"), "{error}");
    run(&repository, delete(true));
    assert_eq!(snapshot(&repository).branches.len(), 1);

    for name in ["-d", "--force", "", "a b", "@{-1}", "x..y"] {
        let action = Action::CreateBranch {
            name: name.into(),
            switch: true,
        };
        assert!(
            repository.run(&action, &CancelToken::new()).is_err(),
            "{name:?} must be refused"
        );
    }
    let action = Action::Switch("--detach".into());
    assert!(repository.run(&action, &CancelToken::new()).is_err());
    assert_eq!(current().as_deref(), Some("main"));
}

#[test]
fn publish_fetch_and_fast_forward_pull_against_a_local_remote() {
    let remote = TempDir::new("remote.git");
    git(
        remote.path(),
        &["init", "--quiet", "--bare", "--initial-branch=main"],
    );
    let repo = TestRepo::new("origin-user");
    repo.write("f", "1\n");
    repo.commit_all("first");
    let repository = repo.open();
    let error = repository
        .run(&Action::Push, &CancelToken::new())
        .expect_err("no remote");
    assert!(error.stderr().contains("no remote"), "{error}");
    repo.git(&["remote", "add", "origin", remote.path().to_str().unwrap()]);

    run(&repository, Action::Push);
    let head = snapshot(&repository).status.head;
    assert_eq!(head.upstream.as_deref(), Some("origin/main"));

    // Someone else pushes a commit.
    let other = TempDir::new("other");
    git(
        other.path(),
        &["clone", "--quiet", remote.path().to_str().unwrap(), "."],
    );
    git(other.path(), &["config", "user.name", "Other"]);
    git(other.path(), &["config", "user.email", "other@example.com"]);
    std::fs::write(other.path().join("g"), "other\n").unwrap();
    git(other.path(), &["add", "g"]);
    git(other.path(), &["commit", "--quiet", "-m", "from elsewhere"]);
    git(other.path(), &["push", "--quiet"]);

    run(&repository, Action::Fetch);
    assert_eq!(snapshot(&repository).status.head.behind, 1);
    run(&repository, Action::Pull);
    assert_eq!(repo.read("g"), "other\n");

    // A diverged branch is refused by both pull and push, with git's words.
    repo.write("f", "local\n");
    repo.commit_all("local");
    std::fs::write(other.path().join("g"), "again\n").unwrap();
    git(other.path(), &["commit", "--quiet", "-am", "again"]);
    git(other.path(), &["push", "--quiet"]);
    let push = repository
        .run(&Action::Push, &CancelToken::new())
        .expect_err("rejected");
    assert!(push.stderr().contains("rejected"), "{push}");
    let pull = repository
        .run(&Action::Pull, &CancelToken::new())
        .expect_err("not fast-forward");
    assert!(pull.stderr().contains("fast-forward"), "{pull}");

    // A remote branch gets a local one that tracks it.
    git(other.path(), &["switch", "--quiet", "--create", "topic"]);
    git(
        other.path(),
        &["push", "--quiet", "--set-upstream", "origin", "topic"],
    );
    run(&repository, Action::Fetch);
    run(&repository, Action::Track("origin/topic".into()));
    let head = snapshot(&repository).status.head;
    assert_eq!(head.branch.as_deref(), Some("topic"));
    assert_eq!(head.upstream.as_deref(), Some("origin/topic"));
}

#[test]
fn cancelled_network_actions_stop() {
    let repo = TestRepo::new("cancel");
    repo.write("f", "1\n");
    repo.commit_all("first");
    // A transport that never answers.
    repo.git(&["remote", "add", "origin", "ssh://example.invalid/repo.git"]);
    repo.git(&["config", "core.sshCommand", "sleep 30 #"]);
    let repository = repo.open();
    let token = CancelToken::new();
    let other = token.clone();
    let started = std::time::Instant::now();
    let canceller = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        other.cancel();
    });
    let result = repository.run(&Action::Fetch, &token);
    canceller.join().unwrap();
    assert_eq!(result, Err(GitError::Cancelled));
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}

#[test]
fn opening_something_else_fails_with_a_message() {
    let dir = TempDir::new("plain");
    let error = backend().open(dir.path()).err().expect("not a repository");
    assert!(matches!(&error, GitError::NotARepository(message) if !message.is_empty()));
    assert!(backend().open(&dir.path().join("missing")).is_err());

    let repo = TestRepo::new("open-inside");
    repo.write("deep/er/file.txt", "x\n");
    let repository = backend()
        .open(&repo.path().join("deep/er/file.txt"))
        .expect("a file inside");
    assert_eq!(
        repository.root().canonicalize().unwrap(),
        repo.path().canonicalize().unwrap()
    );
}
