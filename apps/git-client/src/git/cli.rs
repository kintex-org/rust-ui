//! The real implementation: the installed `git`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::branch::{BRANCH_FORMAT, parse_branches};
use super::command::{CancelToken, GitError, Invocation, Output, Runner};
use super::diff::{DiffBody, FileDiff, MAX_DIFF_BYTES, parse_diff};
use super::log::{
    CommitDetail, CommitSummary, LOG_FORMAT, LogQuery, parse_commit, parse_log, parse_name_status,
};
use super::model::{Action, Backend, DiffTarget, HunkMode, Repository, Snapshot};
use super::path::{RepoPath, os_from_bytes};
use super::status::{ChangeKind, FileChange, parse_status};

/// Most bytes read from any command that is not a diff.
const OUTPUT_LIMIT: usize = 64 * 1024 * 1024;

const DATE: &str = "--date=format-local:%Y-%m-%d %H:%M";

/// Git access through the installed `git` program.
///
/// # Example
///
/// ```rust
/// use git_client::git::CliGit;
///
/// let git = CliGit::new().env("GIT_CONFIG_NOSYSTEM", "1");
/// let _ = git;
/// ```
#[derive(Clone, Debug)]
pub struct CliGit {
    runner: Runner,
}

impl Default for CliGit {
    fn default() -> Self {
        Self::new()
    }
}

impl CliGit {
    /// Uses `git` from the `PATH`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::CliGit;
    ///
    /// let _ = CliGit::new();
    /// ```
    pub fn new() -> Self {
        Self::with_program("git")
    }

    /// Uses another git program.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::{Backend, CliGit, GitError};
    ///
    /// let git = CliGit::with_program("no-such-git");
    /// let error = git.open(&std::env::temp_dir()).err();
    /// assert_eq!(error, Some(GitError::NotInstalled));
    /// ```
    pub fn with_program(program: impl Into<OsString>) -> Self {
        Self {
            runner: Runner {
                program: program.into(),
                envs: Vec::new(),
            },
        }
    }

    /// Sets an environment variable for every git process.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::CliGit;
    ///
    /// let _ = CliGit::new().env("GIT_CONFIG_GLOBAL", "/dev/null");
    /// ```
    pub fn env(mut self, key: impl Into<OsString>, value: impl Into<OsString>) -> Self {
        self.runner.envs.push((key.into(), value.into()));
        self
    }
}

impl Backend for CliGit {
    fn open(&self, path: &Path) -> Result<Arc<dyn Repository>, GitError> {
        let folder = if path.is_file() {
            path.parent().unwrap_or(path)
        } else {
            path
        };
        if !folder.is_dir() {
            return Err(GitError::NotARepository(format!(
                "{} is not a folder.",
                folder.display()
            )));
        }
        let output = self.runner.run(Invocation {
            cwd: folder,
            args: args(["rev-parse", "--show-toplevel"]),
            stdin: None,
            limit: OUTPUT_LIMIT,
            cancel: None,
        })?;
        if !output.status.success() {
            return Err(GitError::NotARepository(output.stderr));
        }
        let top = output.stdout.strip_suffix(b"\n").unwrap_or(&output.stdout);
        Ok(Arc::new(CliRepository {
            runner: self.runner.clone(),
            root: PathBuf::from(os_from_bytes(top)),
        }))
    }
}

struct CliRepository {
    runner: Runner,
    root: PathBuf,
}

fn args<const N: usize>(list: [&str; N]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

/// Appends `--` and the paths.
fn push_paths<'a>(list: &mut Vec<OsString>, paths: impl IntoIterator<Item = &'a RepoPath>) {
    list.push("--".into());
    list.extend(paths.into_iter().map(RepoPath::to_os));
}

/// Rejects names that git would read as an option or as revision syntax.
fn check_name(command: &str, name: &str) -> Result<(), GitError> {
    if name.is_empty() || name.starts_with('-') || name.contains("@{") {
        return Err(GitError::Failed {
            command: command.into(),
            stderr: format!("'{name}' is not a valid branch name."),
        });
    }
    Ok(())
}

fn refused(command: &str, message: &str) -> GitError {
    GitError::Failed {
        command: command.into(),
        stderr: message.into(),
    }
}

fn check_id(id: &str) -> Result<(), GitError> {
    if !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(refused("show", "That is not a commit hash."))
    }
}

impl CliRepository {
    fn output(
        &self,
        list: Vec<OsString>,
        stdin: Option<Vec<u8>>,
        limit: usize,
        cancel: Option<&CancelToken>,
    ) -> Result<Output, GitError> {
        self.runner.run(Invocation {
            cwd: &self.root,
            args: list,
            stdin,
            limit,
            cancel,
        })
    }

    /// Runs a command that must succeed and returns its standard output.
    fn read(&self, list: Vec<OsString>) -> Result<Vec<u8>, GitError> {
        self.write(list, None, None)
    }

    fn write(
        &self,
        list: Vec<OsString>,
        stdin: Option<Vec<u8>>,
        cancel: Option<&CancelToken>,
    ) -> Result<Vec<u8>, GitError> {
        let command = list
            .first()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let output = self.output(list, stdin, OUTPUT_LIMIT, cancel)?;
        if output.status.success() {
            return Ok(output.stdout);
        }
        // Hooks and `commit` report on standard output.
        let printed = String::from_utf8_lossy(&output.stdout);
        let stderr = [output.stderr.as_str(), printed.trim_end()]
            .iter()
            .filter(|text| !text.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join("\n");
        Err(GitError::Failed { command, stderr })
    }

    /// Whether `name` resolves to a commit.
    fn resolves(&self, name: &str) -> Result<bool, GitError> {
        let mut list = args(["rev-parse", "--quiet", "--verify", "--end-of-options"]);
        list.push(format!("{name}^{{commit}}").into());
        Ok(self
            .output(list, None, OUTPUT_LIMIT, None)?
            .status
            .success())
    }

    fn remotes(&self) -> Result<Vec<String>, GitError> {
        Ok(String::from_utf8_lossy(&self.read(args(["remote"]))?)
            .lines()
            .map(str::to_string)
            .collect())
    }

    fn check_new_branch(&self, name: &str) -> Result<(), GitError> {
        check_name("branch", name)?;
        let mut list = args(["check-ref-format", "--branch"]);
        list.push(name.into());
        let output = self.output(list, None, OUTPUT_LIMIT, None)?;
        if output.status.success() {
            Ok(())
        } else {
            Err(refused(
                "branch",
                &format!("'{name}' is not a valid branch name."),
            ))
        }
    }

    fn diff_output(&self, mut list: Vec<OsString>, expected: i32) -> Result<FileDiff, GitError> {
        let output = self.output(std::mem::take(&mut list), None, MAX_DIFF_BYTES, None)?;
        if output.truncated {
            return Ok(FileDiff::notice(DiffBody::TooLarge));
        }
        match output.status.code() {
            Some(0) => Ok(parse_diff(&output.stdout)),
            Some(code) if code == expected => Ok(parse_diff(&output.stdout)),
            _ => Err(GitError::Failed {
                command: "diff".into(),
                stderr: output.stderr,
            }),
        }
    }

    fn push(&self, cancel: &CancelToken) -> Result<(), GitError> {
        let status = parse_status(&self.read(args([
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=no",
        ]))?)?;
        let Some(branch) = status.head.branch else {
            return Err(refused(
                "push",
                "The head is detached. Switch to a branch before pushing.",
            ));
        };
        let mut list = args(["push"]);
        if status.head.upstream.is_none() {
            let remotes = self.remotes()?;
            let remote = remotes
                .iter()
                .find(|name| *name == "origin")
                .or_else(|| remotes.first())
                .ok_or_else(|| refused("push", "This repository has no remote."))?;
            check_name("push", remote)?;
            check_name("push", &branch)?;
            list.extend(["--set-upstream".into(), remote.into(), branch.into()]);
        }
        self.write(list, None, Some(cancel)).map(drop)
    }
}

/// The options every diff needs, so user configuration cannot change the
/// format.
const DIFF_OPTIONS: [&str; 7] = [
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--src-prefix=a/",
    "--dst-prefix=b/",
    "--unified=3",
    "--find-renames",
];

impl Repository for CliRepository {
    fn root(&self) -> &Path {
        &self.root
    }

    fn snapshot(&self) -> Result<Snapshot, GitError> {
        let status = parse_status(&self.read(args([
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=all",
            "--find-renames",
        ]))?)?;
        let mut list = args(["for-each-ref"]);
        list.push(format!("--format={BRANCH_FORMAT}").into());
        list.extend(args(["refs/heads", "refs/remotes"]));
        let branches = parse_branches(&self.read(list)?);
        Ok(Snapshot {
            status,
            branches,
            remotes: self.remotes()?,
            merging: self.resolves("MERGE_HEAD")?,
        })
    }

    fn diff(&self, target: &DiffTarget) -> Result<FileDiff, GitError> {
        match target {
            DiffTarget::Unstaged(file) if file.kind == ChangeKind::Conflicted => {
                Ok(FileDiff::notice(DiffBody::Conflict))
            }
            DiffTarget::Unstaged(file) if file.kind == ChangeKind::Untracked => {
                // A nested repository is listed as a folder; there is no diff.
                if file.path.as_bytes().ends_with(b"/") {
                    return Ok(FileDiff::notice(DiffBody::Text(Vec::new())));
                }
                let mut list = args(["diff", "--no-index"]);
                list.extend(args(DIFF_OPTIONS));
                list.extend(["--".into(), "/dev/null".into(), file.path.to_os()]);
                // `--no-index` exits with 1 when the files differ.
                self.diff_output(list, 1)
            }
            DiffTarget::Unstaged(file) => {
                let mut list = args(["diff"]);
                list.extend(args(DIFF_OPTIONS));
                push_paths(&mut list, file.paths());
                self.diff_output(list, 0)
            }
            DiffTarget::Staged(file) => {
                let mut list = args(["diff", "--cached"]);
                list.extend(args(DIFF_OPTIONS));
                push_paths(&mut list, file.paths());
                self.diff_output(list, 0)
            }
            DiffTarget::Commit { id, file } => {
                check_id(id)?;
                let mut list = args([
                    "show",
                    "--format=",
                    "--no-show-signature",
                    "--diff-merges=first-parent",
                ]);
                list.extend(args(DIFF_OPTIONS));
                list.push(id.into());
                push_paths(&mut list, file.paths());
                self.diff_output(list, 0)
            }
        }
    }

    fn log(&self, query: &LogQuery) -> Result<Vec<CommitSummary>, GitError> {
        if !self.resolves("HEAD")? {
            return Ok(Vec::new());
        }
        let search = query.search.trim();
        let mut list = args(["log", "--no-show-signature", "--decorate=full", DATE, "-z"]);
        list.push(format!("--format={LOG_FORMAT}").into());
        let hash = (4..=64).contains(&search.len())
            && search.bytes().all(|byte| byte.is_ascii_hexdigit())
            && self.resolves(search)?;
        if hash {
            if query.skip > 0 {
                return Ok(Vec::new());
            }
            list.extend(["--max-count=1".into(), search.into(), "--".into()]);
            return Ok(parse_log(&self.read(list)?));
        }
        list.push(format!("--skip={}", query.skip).into());
        list.push(format!("--max-count={}", query.limit).into());
        if let Some(path) = search.strip_prefix("path:") {
            list.push("--".into());
            if !path.trim().is_empty() {
                list.push(path.trim().into());
            }
        } else if !search.is_empty() {
            list.extend(args(["--regexp-ignore-case", "--fixed-strings"]));
            list.push(match search.strip_prefix("author:") {
                Some(author) => format!("--author={}", author.trim()).into(),
                None => format!("--grep={search}").into(),
            });
        }
        Ok(parse_log(&self.read(list)?))
    }

    fn commit_detail(&self, id: &str) -> Result<CommitDetail, GitError> {
        check_id(id)?;
        let mut list = args([
            "show",
            "--no-patch",
            "--no-show-signature",
            "--decorate=full",
            DATE,
        ]);
        list.push(format!("--format={LOG_FORMAT}%x00%b").into());
        list.extend([id.into(), "--".into()]);
        let output = self.read(list)?;
        let text = String::from_utf8_lossy(&output);
        let (head, body) = text.split_once('\0').unwrap_or((&text, ""));
        let summary = parse_commit(head).ok_or_else(|| refused("show", "Unreadable commit."))?;
        let mut list = args([
            "show",
            "--format=",
            "--no-show-signature",
            "--diff-merges=first-parent",
            "--name-status",
            "--find-renames",
            "-z",
        ]);
        list.extend([id.into(), "--".into()]);
        Ok(CommitDetail {
            summary,
            body: body.trim_end().into(),
            files: parse_name_status(&self.read(list)?),
        })
    }

    fn head_message(&self) -> Result<String, GitError> {
        let output = self.read(args([
            "log",
            "--max-count=1",
            "--no-show-signature",
            "--format=%B",
        ]))?;
        Ok(String::from_utf8_lossy(&output).trim_end().to_string())
    }

    fn run(&self, action: &Action, cancel: &CancelToken) -> Result<(), GitError> {
        match action {
            Action::Stage(paths) => {
                let mut list = args(["add", "--all"]);
                push_paths(&mut list, paths);
                self.read(list)?;
            }
            Action::StageAll => {
                self.read(args(["add", "--all"]))?;
            }
            // `reset` also works before the first commit.
            Action::Unstage(paths) => {
                let mut list = args(["reset", "--quiet"]);
                push_paths(&mut list, paths);
                self.read(list)?;
            }
            Action::UnstageAll => {
                self.read(args(["reset", "--quiet"]))?;
            }
            Action::Discard(files) => self.discard(files)?,
            Action::ApplyHunk { patch, mode } => {
                let mut list = args(["apply", "--whitespace=nowarn"]);
                match mode {
                    HunkMode::Stage => list.push("--cached".into()),
                    HunkMode::Unstage => list.extend(args(["--cached", "--reverse"])),
                    HunkMode::Discard => list.push("--reverse".into()),
                }
                list.push("-".into());
                self.write(list, Some(patch.clone()), None)?;
            }
            Action::Commit { message, amend } => {
                let mut list = args(["commit", "--quiet", "--file=-"]);
                if *amend {
                    list.push("--amend".into());
                }
                self.write(list, Some(message.clone().into_bytes()), None)?;
            }
            Action::Switch(name) => {
                check_name("switch", name)?;
                let mut list = args(["switch", "--quiet"]);
                list.push(name.into());
                self.read(list)?;
            }
            Action::Track(name) => {
                check_name("switch", name)?;
                let mut list = args(["switch", "--quiet", "--track"]);
                list.push(name.into());
                self.read(list)?;
            }
            Action::CreateBranch { name, switch } => {
                self.check_new_branch(name)?;
                let mut list = if *switch {
                    args(["switch", "--quiet", "--create"])
                } else {
                    args(["branch"])
                };
                list.push(name.into());
                self.read(list)?;
            }
            Action::DeleteBranch { name, force } => {
                check_name("branch", name)?;
                let mut list = args(["branch", if *force { "-D" } else { "-d" }]);
                list.push(name.into());
                self.read(list)?;
            }
            Action::Fetch => {
                if self.remotes()?.is_empty() {
                    return Err(refused("fetch", "This repository has no remote."));
                }
                self.write(args(["fetch", "--all", "--prune"]), None, Some(cancel))?;
            }
            Action::Pull => {
                self.write(
                    args(["pull", "--ff-only", "--no-rebase"]),
                    None,
                    Some(cancel),
                )?;
            }
            Action::Push => self.push(cancel)?,
        }
        Ok(())
    }
}

impl CliRepository {
    fn discard(&self, files: &[FileChange]) -> Result<(), GitError> {
        let (untracked, tracked): (Vec<&FileChange>, Vec<&FileChange>) = files
            .iter()
            .partition(|file| file.kind == ChangeKind::Untracked);
        if !tracked.is_empty() {
            let mut list = args(["restore", "--worktree"]);
            push_paths(&mut list, tracked.iter().map(|file| &file.path));
            self.read(list)?;
        }
        if !untracked.is_empty() {
            let mut list = args(["clean", "--force", "--quiet"]);
            push_paths(&mut list, untracked.iter().map(|file| &file.path));
            self.read(list)?;
        }
        Ok(())
    }
}
