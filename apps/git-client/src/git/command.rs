//! Running the installed `git`.

use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

/// Why a git operation failed.
///
/// # Example
///
/// ```rust
/// use git_client::git::GitError;
///
/// let error = GitError::Failed {
///     command: String::from("push"),
///     stderr: String::from("fatal: no upstream"),
/// };
/// assert_eq!(error.to_string(), "git push failed: fatal: no upstream");
/// assert_eq!(error.stderr(), "fatal: no upstream");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitError {
    /// No `git` program was found.
    NotInstalled,
    /// The folder is not inside a work tree; carries git's message.
    NotARepository(String),
    /// Git ran and reported an error.
    Failed {
        /// The subcommand, for example `push`.
        command: String,
        /// What git wrote to standard error (or output, when that is empty).
        stderr: String,
    },
    /// The user cancelled the operation.
    Cancelled,
    /// Starting or reading the process failed.
    Io(String),
}

impl GitError {
    /// Returns git's own message, or the description of the error.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::GitError;
    ///
    /// assert_eq!(GitError::Cancelled.stderr(), "The operation was cancelled.");
    /// ```
    pub fn stderr(&self) -> String {
        match self {
            Self::NotARepository(stderr) | Self::Failed { stderr, .. } => stderr.clone(),
            other => other.to_string(),
        }
    }
}

impl std::fmt::Display for GitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotInstalled => f.write_str("Git is not installed or not on the PATH."),
            Self::NotARepository(stderr) => write!(f, "Not a git repository: {stderr}"),
            Self::Failed { command, stderr } => write!(f, "git {command} failed: {stderr}"),
            Self::Cancelled => f.write_str("The operation was cancelled."),
            Self::Io(message) => write!(f, "Could not run git: {message}"),
        }
    }
}

impl std::error::Error for GitError {}

/// Cancels a running git process from another thread.
///
/// # Example
///
/// ```rust
/// use git_client::git::CancelToken;
///
/// let token = CancelToken::new();
/// let other = token.clone();
/// other.cancel();
/// assert!(token.is_cancelled());
/// ```
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// Creates a token that is not cancelled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::CancelToken;
    ///
    /// assert!(!CancelToken::new().is_cancelled());
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::CancelToken;
    ///
    /// let token = CancelToken::new();
    /// token.cancel();
    /// assert!(token.is_cancelled());
    /// ```
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// Returns whether cancellation was requested.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::git::CancelToken;
    ///
    /// assert!(!CancelToken::new().is_cancelled());
    /// ```
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// The result of one git process.
pub(crate) struct Output {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: String,
    /// Standard output exceeded the limit and was cut off.
    pub truncated: bool,
}

/// How to start git: the program and extra environment variables.
#[derive(Clone, Debug)]
pub(crate) struct Runner {
    pub program: OsString,
    pub envs: Vec<(OsString, OsString)>,
}

/// One invocation of git.
pub(crate) struct Invocation<'a> {
    pub cwd: &'a Path,
    pub args: Vec<OsString>,
    pub stdin: Option<Vec<u8>>,
    pub limit: usize,
    pub cancel: Option<&'a CancelToken>,
}

/// How often a cancellable process is checked.
const POLL: Duration = Duration::from_millis(20);

impl Runner {
    fn command(&self, cwd: &Path) -> Command {
        let mut command = Command::new(&self.program);
        command
            .current_dir(cwd)
            // Inherited repository overrides would point git somewhere else.
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            // The app has no terminal: git must fail instead of prompting.
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("SSH_ASKPASS_REQUIRE", "never")
            .env("GCM_INTERACTIVE", "never")
            .env("GIT_EDITOR", "true")
            .env("GIT_PAGER", "cat")
            // Reading the status must not take the index lock.
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("LC_ALL", "C");
        for (key, value) in &self.envs {
            command.env(key, value);
        }
        for option in [
            "core.quotePath=false",
            "color.ui=false",
            "diff.suppressBlankEmpty=false",
        ] {
            command.arg("-c").arg(option);
        }
        // Paths are file names, never patterns.
        command.arg("--literal-pathspecs").arg("--no-pager");
        command
    }

    pub fn run(&self, invocation: Invocation<'_>) -> Result<Output, GitError> {
        let Invocation {
            cwd,
            args,
            stdin,
            limit,
            cancel,
        } = invocation;
        if cancel.is_some_and(CancelToken::is_cancelled) {
            return Err(GitError::Cancelled);
        }
        let mut command = self.command(cwd);
        command
            .args(args.iter().map(OsStr::new))
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|error| match error.kind() {
            // A missing working directory reports NotFound as well.
            std::io::ErrorKind::NotFound if cwd.is_dir() => GitError::NotInstalled,
            _ => GitError::Io(error.to_string()),
        })?;
        if let (Some(input), Some(mut pipe)) = (stdin, child.stdin.take()) {
            // Written on its own thread so a full output pipe cannot block it.
            thread::spawn(move || {
                let _ = pipe.write_all(&input);
            });
        }
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let (out_tx, out_rx) = mpsc::channel();
        let (err_tx, err_rx) = mpsc::channel();
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let mut truncated = false;
            if let Some(pipe) = stdout {
                let mut limited = pipe.take(limit as u64 + 1);
                let _ = limited.read_to_end(&mut bytes);
                if bytes.len() > limit {
                    bytes.truncate(limit);
                    truncated = true;
                    // Drain the rest so git can finish.
                    let _ = std::io::copy(&mut limited.into_inner(), &mut std::io::sink());
                }
            }
            let _ = out_tx.send((bytes, truncated));
        });
        thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = stderr {
                let _ = pipe.read_to_end(&mut bytes);
            }
            let _ = err_tx.send(bytes);
        });
        let status = wait(&mut child, cancel)?;
        let (stdout, truncated) = receive(&out_rx, cancel)?;
        let stderr = receive(&err_rx, cancel)?;
        Ok(Output {
            status,
            stdout,
            stderr: String::from_utf8_lossy(&stderr).trim_end().to_string(),
            truncated,
        })
    }
}

fn wait(child: &mut Child, cancel: Option<&CancelToken>) -> Result<ExitStatus, GitError> {
    let io = |error: std::io::Error| GitError::Io(error.to_string());
    let Some(cancel) = cancel else {
        return child.wait().map_err(io);
    };
    loop {
        if let Some(status) = child.try_wait().map_err(io)? {
            return Ok(status);
        }
        if cancel.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(GitError::Cancelled);
        }
        thread::sleep(POLL);
    }
}

/// Waits for a reader thread. A helper such as ssh can keep a pipe open after
/// git was stopped, so cancellation also ends this wait.
fn receive<T>(receiver: &mpsc::Receiver<T>, cancel: Option<&CancelToken>) -> Result<T, GitError> {
    let gone = || GitError::Io(String::from("reading git's output failed"));
    let Some(cancel) = cancel else {
        return receiver.recv().map_err(|_| gone());
    };
    loop {
        match receiver.recv_timeout(POLL) {
            Ok(value) => return Ok(value),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(gone()),
            Err(mpsc::RecvTimeoutError::Timeout) if cancel.is_cancelled() => {
                return Err(GitError::Cancelled);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}
