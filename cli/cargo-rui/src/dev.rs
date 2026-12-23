//! `cargo rui dev` — dev server with hot reload for classes and `view!`
//! templates (stage 1, without recompiling).
//!
//! The command builds the current package's app with the facade's
//! `hot-reload` feature forwarded as `--features rui/hot-reload`, starts the
//! binary, and watches `src/**/*.rs` with a fixed polling period. On a change
//! it sends the build-time baseline and the current source of the file to the
//! app over a loopback connection authenticated with a per-session token
//! (environment variables `RUI_HOT_RELOAD_ADDR` and `RUI_HOT_RELOAD_TOKEN`,
//! never logged). The diff runs inside the app; the answer tells this command
//! whether patches were applied, a rebuild is required, or the file has a
//! syntax error. A required rebuild restarts the session automatically unless
//! `--no-rebuild` was passed. The rebuild builds before the running app is
//! stopped; a failed build is reported as an event, keeps the previous app
//! and its baseline, and is retried on the next source change. Progress goes
//! to stderr; `--json` collects the events into a stable document. The wire
//! protocol and the decision to run the diff in the app are documented in
//! `docs/content/5.reference/architecture.md`.

mod process;
mod token;
mod watch;
mod wire;

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::commands::output;
use crate::error::{Error, codes};
use crate::json::Json;
use crate::{CommandOutput, Context};

use process::CargoHost;
use wire::Status;

const USAGE: &str =
    "usage: cargo rui dev [--bin <name>] [--poll <ms>] [--no-rebuild] [--json] [--dry-run]";

/// Default polling period for source changes.
const DEFAULT_POLL: Duration = Duration::from_millis(500);

/// The resolved Cargo project of the app.
#[derive(Clone, Debug)]
pub(crate) struct ProjectInfo {
    /// Package name from cargo metadata.
    pub(crate) package_name: String,
    /// Directory of the package's Cargo.toml.
    pub(crate) package_dir: PathBuf,
    /// Workspace root; source names are relative to it.
    pub(crate) workspace_root: PathBuf,
    /// Binary target names of the package.
    pub(crate) bins: Vec<String>,
}

/// The state of an app process after polling it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChildExit {
    /// The process is still running.
    Running,
    /// The process exited with this code.
    Exited(i32),
    /// The process ended without a code, for example after a signal.
    Signaled,
}

/// A running app process.
pub(crate) trait DevChild {
    /// Polls the process: still running, exited with a code, or ended
    /// without one.
    fn try_wait(&mut self) -> std::io::Result<ChildExit>;
    /// Terminates the process and reaps it.
    fn kill(&mut self) -> std::io::Result<()>;
}

/// An authenticated connection to the app's dev listener.
pub(crate) trait DevConnection {
    /// Sends one source update and returns the app's answer.
    fn send_update(&mut self, file: &str, baseline: &str, current: &str)
    -> std::io::Result<Status>;
}

/// The environment the session loop runs against; the production
/// implementation is [`CargoHost`], tests use fakes.
pub(crate) trait DevHost {
    /// Resolves the package at `root`.
    fn project(&self, root: &Path) -> Result<ProjectInfo, Error>;
    /// Builds the binary and returns its executable.
    fn build(&mut self, project: &ProjectInfo, bin: &str) -> Result<PathBuf, Error>;
    /// Starts the app with the dev environment variables set.
    fn spawn(
        &mut self,
        executable: &Path,
        addr: &str,
        token: &str,
    ) -> Result<Box<dyn DevChild>, Error>;
    /// Connects to the app's dev listener and authenticates.
    fn connect(&mut self, addr: &str, token: &str) -> Result<Box<dyn DevConnection>, Error>;
}

/// One session event, rendered live on stderr in text mode and collected
/// into the `--json` document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// A build of the app started.
    Build {
        /// The binary target being built.
        bin: String,
    },
    /// The app process started.
    Started,
    /// Patches for a file were applied in the app.
    Patched {
        /// The changed file.
        file: String,
        /// Number of patches.
        count: u32,
    },
    /// A file changed without a template difference.
    Unchanged {
        /// The changed file.
        file: String,
    },
    /// The app reported that a rebuild is required.
    RebuildRequired {
        /// The changed file.
        file: String,
        /// Why the running build must be replaced.
        reason: String,
    },
    /// An automatic rebuild and restart happened.
    Rebuild {
        /// The changed file that triggered it.
        file: String,
        /// Why the running build had to be replaced.
        reason: String,
    },
    /// A rebuild during the session failed; the previous app and its
    /// baseline stay, and the next source change retries the build.
    BuildFailed {
        /// The build error message.
        message: String,
    },
    /// The app reported a syntax error in the edited file.
    SyntaxError {
        /// The changed file.
        file: String,
        /// The parser message.
        message: String,
    },
    /// A non-fatal problem; the session continues.
    Warning {
        /// The warning text.
        message: String,
    },
    /// The app process exited.
    AppExited {
        /// The exit code, or `None` when the process was signaled.
        status: Option<i32>,
    },
}

impl Event {
    /// The live stderr line in text mode.
    fn text(&self) -> String {
        match self {
            Self::Build { bin } => {
                format!("building `{bin}` with feature rui/hot-reload …")
            }
            Self::Started => String::from("app started"),
            Self::Patched { file, count } => {
                format!("{file}: {count} patch(es) applied")
            }
            Self::Unchanged { file } => format!("{file}: no template change"),
            Self::RebuildRequired { file, reason } => {
                format!("{file}: rebuild required: {reason}")
            }
            Self::Rebuild { reason, .. } => format!("rebuilding and restarting: {reason}"),
            Self::BuildFailed { message } => format!("build failed: {message}"),
            Self::SyntaxError { file, message } => {
                format!("{file}: syntax error: {message}")
            }
            Self::Warning { message } => format!("warning: {message}"),
            Self::AppExited { status } => match status {
                Some(code) => format!("app exited with status {code}"),
                None => String::from("app exited (signaled)"),
            },
        }
    }

    /// The JSON rendering inside the `--json` document.
    fn json(&self) -> Json {
        match self {
            Self::Build { bin } => Json::object(vec![
                ("event".to_string(), Json::string("build")),
                ("bin".to_string(), Json::string(bin)),
            ]),
            Self::Started => Json::object(vec![("event".to_string(), Json::string("started"))]),
            Self::Patched { file, count } => Json::object(vec![
                ("event".to_string(), Json::string("patched")),
                ("file".to_string(), Json::string(file)),
                ("count".to_string(), Json::from(u64::from(*count))),
            ]),
            Self::Unchanged { file } => Json::object(vec![
                ("event".to_string(), Json::string("unchanged")),
                ("file".to_string(), Json::string(file)),
            ]),
            Self::RebuildRequired { file, reason } => Json::object(vec![
                ("event".to_string(), Json::string("rebuild-required")),
                ("file".to_string(), Json::string(file)),
                ("reason".to_string(), Json::string(reason)),
            ]),
            Self::Rebuild { file, reason } => Json::object(vec![
                ("event".to_string(), Json::string("rebuild")),
                ("file".to_string(), Json::string(file)),
                ("reason".to_string(), Json::string(reason)),
            ]),
            Self::BuildFailed { message } => Json::object(vec![
                ("event".to_string(), Json::string("build-failed")),
                ("message".to_string(), Json::string(message)),
            ]),
            Self::SyntaxError { file, message } => Json::object(vec![
                ("event".to_string(), Json::string("syntax-error")),
                ("file".to_string(), Json::string(file)),
                ("message".to_string(), Json::string(message)),
            ]),
            Self::Warning { message } => Json::object(vec![
                ("event".to_string(), Json::string("warning")),
                ("message".to_string(), Json::string(message)),
            ]),
            Self::AppExited { status } => Json::object(vec![
                ("event".to_string(), Json::string("app-exited")),
                (
                    "status".to_string(),
                    match status {
                        Some(code) => Json::from(i64::from(*code)),
                        None => Json::Null,
                    },
                ),
            ]),
        }
    }
}

/// How the session loop behaves.
pub(crate) struct SessionConfig {
    /// Polling period for source changes.
    poll: Duration,
    /// Whether a required rebuild restarts the session automatically.
    auto_rebuild: bool,
    /// Whether progress is printed live to stderr (text mode).
    live: bool,
    /// Whether the running executable is locked during a build (Windows):
    /// the app is stopped before the build instead of after it.
    lock_running_executable: bool,
}

/// How a session ended.
pub(crate) enum SessionEnd {
    /// The app process exited with this code.
    AppExited(Option<i32>),
}

/// Runs `cargo rui dev`: build, start, watch, hot-reload, rebuild.
///
/// # Example
///
/// ```rust
/// let dir = std::env::temp_dir().join("cargo-rui-dev-doc-example");
/// let _ = std::fs::create_dir_all(&dir);
/// let ctx = cargo_rui::Context::new(&dir).dry_run(true);
/// // No Cargo.toml in the directory: the project cannot be resolved.
/// let error = cargo_rui::dev::dev(&ctx, &[]).unwrap_err();
/// assert_eq!(error.code, "RUI0032");
/// ```
pub fn dev(ctx: &Context, args: &[String]) -> Result<CommandOutput, Error> {
    let mut no_rebuild = false;
    let mut poll = DEFAULT_POLL;
    let mut bin: Option<String> = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--no-rebuild" => no_rebuild = true,
            "--poll" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    return Ok(usage_output(format!("--poll needs milliseconds; {USAGE}")));
                };
                let Ok(ms) = value.parse::<u64>() else {
                    return Ok(usage_output(format!(
                        "--poll expects milliseconds, got {value:?}; {USAGE}"
                    )));
                };
                poll = Duration::from_millis(ms.max(10));
            }
            "--bin" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    return Ok(usage_output(format!("--bin needs a name; {USAGE}")));
                };
                bin = Some(value.clone());
            }
            other => {
                return Ok(usage_output(format!("unknown argument `{other}`; {USAGE}")));
            }
        }
        index += 1;
    }

    let root = ctx.root().to_path_buf();
    let mut host = CargoHost::new(ctx.is_json());
    if ctx.is_dry_run() {
        let project = host.project(&root)?;
        let bin = select_bin(&project, bin.as_deref())?;
        let text = format!(
            "would build `{}` in {} with --features rui/hot-reload, start it, and watch {}/src/**/*.rs every {} ms{}\n",
            bin,
            project.package_dir.display(),
            project.package_dir.display(),
            poll.as_millis(),
            if no_rebuild {
                " (automatic rebuild disabled)"
            } else {
                ""
            },
        );
        let json = crate::commands::result_json(
            "dev",
            vec![
                ("dry_run".to_string(), Json::Bool(true)),
                ("bin".to_string(), Json::string(&bin)),
                ("package".to_string(), Json::string(&project.package_name)),
                (
                    "package_dir".to_string(),
                    Json::string(project.package_dir.display().to_string()),
                ),
                (
                    "features".to_string(),
                    Json::array(vec![Json::string("rui/hot-reload")]),
                ),
                ("poll_ms".to_string(), Json::from(poll.as_millis() as u64)),
                ("auto_rebuild".to_string(), Json::Bool(!no_rebuild)),
            ],
        );
        return Ok(output(0, text, json));
    }

    let config = SessionConfig {
        poll,
        auto_rebuild: !no_rebuild,
        live: !ctx.is_json(),
        lock_running_executable: cfg!(windows),
    };
    let mut events = Vec::new();
    match run_session(&mut host, &root, bin.as_deref(), &config, &mut events) {
        Ok(SessionEnd::AppExited(Some(0))) => {
            let applied = events
                .iter()
                .filter(|event| matches!(event, Event::Patched { .. }))
                .count();
            let text =
                format!("dev session ended: app exited cleanly ({applied} update(s) applied)\n");
            let json = session_json(true, "app-exited", None, &events);
            Ok(output(0, text, json))
        }
        Ok(SessionEnd::AppExited(status)) => {
            let message = match status {
                Some(code) => format!("the app exited with status {code}"),
                None => String::from("the app exited after a signal"),
            };
            let text = format!("error: {message}\n");
            let mut json = session_json(false, "app-failed", Some(&message), &events);
            if let Json::Object(entries) = &mut json {
                entries.push(("code".to_string(), Json::string(codes::DEV_APP_FAILED)));
            }
            Ok(CommandOutput {
                exit_code: 1,
                text,
                json,
                is_error: true,
                stderr: String::new(),
            })
        }
        Err(error) => Err(error),
    }
}

/// The usage-error output, mirroring the other commands.
fn usage_output(message: String) -> CommandOutput {
    CommandOutput {
        exit_code: 2,
        text: format!("error: {message}\n"),
        json: Json::object(vec![
            ("ok".to_string(), Json::Bool(false)),
            ("command".to_string(), Json::string("dev")),
            ("code".to_string(), Json::string("USAGE")),
            ("message".to_string(), Json::string(message)),
        ]),
        is_error: true,
        stderr: String::new(),
    }
}

/// Builds the final `--json` document of a session.
fn session_json(ok: bool, exit: &str, message: Option<&str>, events: &[Event]) -> Json {
    let mut entries = vec![
        ("ok".to_string(), Json::Bool(ok)),
        ("command".to_string(), Json::string("dev")),
        ("exit".to_string(), Json::string(exit)),
    ];
    if let Some(message) = message {
        entries.push(("message".to_string(), Json::string(message)));
    }
    entries.push((
        "events".to_string(),
        Json::array(events.iter().map(Event::json).collect()),
    ));
    Json::object(entries)
}

/// Picks the binary to run: the `--bin` argument, or the single binary target.
fn select_bin(project: &ProjectInfo, bin_arg: Option<&str>) -> Result<String, Error> {
    match bin_arg {
        Some(name) => {
            if project.bins.iter().any(|bin| bin == name) {
                Ok(name.to_string())
            } else {
                Err(Error::new(
                    codes::DEV_NO_BINARY,
                    format!(
                        "no binary target named `{name}`; available: {}",
                        project.bins.join(", ")
                    ),
                ))
            }
        }
        None => match project.bins.as_slice() {
            [single] => Ok(single.clone()),
            [] => Err(Error::new(
                codes::DEV_NO_BINARY,
                format!(
                    "the package `{}` has no binary target; add a `src/main.rs` or a `[[bin]]` section",
                    project.package_name
                ),
            )),
            several => Err(Error::new(
                codes::DEV_NO_BINARY,
                format!(
                    "the package `{}` has several binaries ({}); pass --bin <name>",
                    project.package_name,
                    several.join(", ")
                ),
            )),
        },
    }
}

/// Reserves a free loopback port for the app's dev listener.
fn free_addr() -> Result<String, Error> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|error| {
        Error::new(
            codes::DEV_APP_FAILED,
            format!("cannot reserve a loopback port for the dev listener: {error}"),
        )
    })?;
    let addr = listener.local_addr().map_err(|error| {
        Error::new(
            codes::DEV_APP_FAILED,
            format!("cannot read the dev listener address: {error}"),
        )
    })?;
    Ok(format!("127.0.0.1:{}", addr.port()))
}

/// Emits one event: live on stderr in text mode, always collected.
fn emit(events: &mut Vec<Event>, config: &SessionConfig, event: Event) {
    if config.live {
        eprintln!("cargo rui dev: {}", event.text());
    }
    events.push(event);
}

/// The source baseline of the package; a read error ends the session.
fn snapshot_baseline(project: &ProjectInfo) -> Result<watch::Baseline, Error> {
    watch::Baseline::snapshot(&project.package_dir, &project.workspace_root).map_err(|error| {
        Error::new(
            codes::IO_FAILED,
            format!(
                "cannot read the sources below {}: {error}",
                project.package_dir.join("src").display()
            ),
        )
    })
}

/// A started app process with its optional hot-reload connection.
struct StartedApp {
    /// The running app process.
    child: Box<dyn DevChild>,
    /// The hot-reload connection, or `None` when the app has no listener.
    connection: Option<Box<dyn DevConnection>>,
}

/// Spawns the app and connects to its dev listener; a missing listener
/// degrades to a warning and no connection.
fn start_app(
    host: &mut dyn DevHost,
    executable: &Path,
    config: &SessionConfig,
    events: &mut Vec<Event>,
) -> Result<StartedApp, Error> {
    let addr = free_addr()?;
    let token = token::generate_token();
    let child = host.spawn(executable, &addr, &token)?;
    emit(events, config, Event::Started);
    let connection = match host.connect(&addr, &token) {
        Ok(connection) => Some(connection),
        Err(error) => {
            emit(
                events,
                config,
                Event::Warning {
                    message: format!(
                        "the app does not accept hot-reload connections ({error}); continuing without hot reload"
                    ),
                },
            );
            None
        }
    };
    Ok(StartedApp { child, connection })
}

/// The outcome of a rebuild attempt during a running session.
enum RebuildOutcome {
    /// The build succeeded; replace the app with this executable and
    /// baseline.
    Built {
        /// The freshly built executable.
        executable: PathBuf,
        /// The source state taken before the build.
        baseline: watch::Baseline,
    },
    /// The build failed; the session keeps the previous app and baseline.
    Failed,
}

/// Attempts a rebuild while the session keeps running.
///
/// The baseline is taken before the build so that edits saved during the
/// build are noticed afterwards. Where the running executable is locked
/// (Windows), the app is stopped before the build; everywhere else the old
/// app keeps running until the build succeeded. A failed build is reported
/// as an event and does not end the session.
fn attempt_rebuild(
    host: &mut dyn DevHost,
    project: &ProjectInfo,
    bin: &str,
    config: &SessionConfig,
    events: &mut Vec<Event>,
    child: &mut Option<Box<dyn DevChild>>,
    connection: &mut Option<Box<dyn DevConnection>>,
) -> Result<RebuildOutcome, Error> {
    let baseline = snapshot_baseline(project)?;
    emit(
        events,
        config,
        Event::Build {
            bin: bin.to_string(),
        },
    );
    if config.lock_running_executable {
        if let Some(mut old) = child.take() {
            let _ = old.kill();
        }
        *connection = None;
    }
    Ok(match host.build(project, bin) {
        Ok(executable) => RebuildOutcome::Built {
            executable,
            baseline,
        },
        Err(error) => {
            emit(
                events,
                config,
                Event::BuildFailed {
                    message: error.message,
                },
            );
            RebuildOutcome::Failed
        }
    })
}

/// Runs the build-watch-reload loop until the app exits.
fn run_session(
    host: &mut dyn DevHost,
    root: &Path,
    bin_arg: Option<&str>,
    config: &SessionConfig,
    events: &mut Vec<Event>,
) -> Result<SessionEnd, Error> {
    let project = host.project(root)?;
    let bin = select_bin(&project, bin_arg)?;

    // The baseline is taken before the build so that edits saved during the
    // build are noticed afterwards. Only this first build may still end the
    // session on a compile error.
    emit(events, config, Event::Build { bin: bin.clone() });
    let mut baseline = snapshot_baseline(&project)?;
    let executable = host.build(&project, &bin)?;
    let StartedApp { child, connection } = start_app(host, &executable, config, events)?;
    let mut child = Some(child);
    let mut connection = connection;
    // Last content sent per file in this app instance; a re-send of the
    // same content would re-apply the same patches on every poll.
    let mut sent: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    // Set when a rebuild was requested but the build failed: the previous
    // app and its baseline stay, and the next source change retries the
    // build instead of looping here.
    let mut rebuild_pending = false;

    loop {
        std::thread::sleep(config.poll);
        if let Some(active) = child.as_mut() {
            match active.try_wait() {
                Ok(ChildExit::Running) => {}
                Ok(ChildExit::Exited(status)) => {
                    emit(
                        events,
                        config,
                        Event::AppExited {
                            status: Some(status),
                        },
                    );
                    return Ok(SessionEnd::AppExited(Some(status)));
                }
                Ok(ChildExit::Signaled) => {
                    emit(events, config, Event::AppExited { status: None });
                    return Ok(SessionEnd::AppExited(None));
                }
                Err(error) => {
                    emit(
                        events,
                        config,
                        Event::Warning {
                            message: format!("cannot read the app process state: {error}"),
                        },
                    );
                }
            }
        }
        if connection.is_none() && !rebuild_pending {
            continue;
        }
        let changes = match baseline.diff(&project.package_dir, &project.workspace_root, &sent) {
            Ok(changes) => changes,
            Err(error) => {
                emit(
                    events,
                    config,
                    Event::Warning {
                        message: format!("cannot re-read the sources: {error}"),
                    },
                );
                continue;
            }
        };
        // Changes whose content this app instance has not handled yet.
        let fresh: Vec<&watch::Change> = changes
            .iter()
            .filter(|change| sent.get(&change.file) != Some(&change.current))
            .collect();
        // A pending rebuild is retried on the next source change, not in a
        // loop; a fresh rebuild demand builds right away.
        let mut rebuild_now = rebuild_pending && !fresh.is_empty();
        if !rebuild_pending && !fresh.is_empty() {
            let mut lost = false;
            for change in &fresh {
                let Some(active) = connection.as_mut() else {
                    break;
                };
                let result = active.send_update(&change.file, &change.baseline, &change.current);
                if result.is_ok() {
                    sent.insert(change.file.clone(), change.current.clone());
                }
                match result {
                    Ok(Status::Unchanged) => {
                        emit(
                            events,
                            config,
                            Event::Unchanged {
                                file: change.file.clone(),
                            },
                        );
                    }
                    Ok(Status::Patched(count)) => {
                        emit(
                            events,
                            config,
                            Event::Patched {
                                file: change.file.clone(),
                                count,
                            },
                        );
                    }
                    Ok(Status::Rebuild(reason)) => {
                        emit(
                            events,
                            config,
                            Event::RebuildRequired {
                                file: change.file.clone(),
                                reason: reason.clone(),
                            },
                        );
                        if config.auto_rebuild {
                            emit(
                                events,
                                config,
                                Event::Rebuild {
                                    file: change.file.clone(),
                                    reason,
                                },
                            );
                            rebuild_now = true;
                            break;
                        }
                        emit(
                            events,
                            config,
                            Event::Warning {
                                message: String::from(
                                    "automatic rebuild is disabled (--no-rebuild); restart cargo rui dev to pick up the change",
                                ),
                            },
                        );
                    }
                    Ok(Status::Syntax(message)) => {
                        emit(
                            events,
                            config,
                            Event::SyntaxError {
                                file: change.file.clone(),
                                message,
                            },
                        );
                    }
                    Err(error) => {
                        emit(
                            events,
                            config,
                            Event::Warning {
                                message: format!(
                                    "hot-reload connection lost ({error}); continuing without hot reload"
                                ),
                            },
                        );
                        lost = true;
                        break;
                    }
                }
            }
            if lost {
                connection = None;
            }
        }
        if !rebuild_now {
            continue;
        }
        // Build before stopping the old app; only a successful build
        // replaces it. A failed build keeps the session alive and is
        // retried on the next source change.
        match attempt_rebuild(
            host,
            &project,
            &bin,
            config,
            events,
            &mut child,
            &mut connection,
        )? {
            RebuildOutcome::Built {
                executable,
                baseline: new_baseline,
            } => {
                // On a locked executable attempt_rebuild already stopped
                // the app before the build.
                if let Some(mut old) = child.take() {
                    let _ = old.kill();
                }
                let StartedApp {
                    child: new_child,
                    connection: new_connection,
                } = start_app(host, &executable, config, events)?;
                child = Some(new_child);
                connection = new_connection;
                baseline = new_baseline;
                sent.clear();
                rebuild_pending = false;
            }
            RebuildOutcome::Failed => {
                rebuild_pending = true;
                // Mark this disk state as handled so the same change does
                // not retrigger the build on every poll.
                for change in &fresh {
                    sent.insert(change.file.clone(), change.current.clone());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex, MutexGuard};

    use super::*;

    /// Shared fake state between the fake host, child, and connection.
    struct FakeState {
        builds: Vec<String>,
        spawns: usize,
        kills: usize,
        /// Order of build, spawn and kill calls, for ordering assertions.
        order: Vec<&'static str>,
        updates: Vec<(String, String, String)>,
        script: Vec<Status>,
        /// Whether each build fails, by build number; empty means success.
        build_script: Vec<bool>,
        /// Content written to `src/main.rs` during each build, by build
        /// number; `None` writes nothing.
        build_writes: Vec<Option<String>>,
        wait_count: usize,
        /// Content written to `src/main.rs` on each try_wait, by wait number.
        writes: Vec<String>,
        exit_after_updates: Option<usize>,
        exit_after_waits: Option<usize>,
        exit_code: i32,
        exit_signaled: bool,
        main_rs: PathBuf,
    }

    impl FakeState {
        fn lock(state: &Arc<Mutex<Self>>) -> MutexGuard<'_, Self> {
            state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
        }
    }

    struct FakeHost {
        state: Arc<Mutex<FakeState>>,
        project: ProjectInfo,
        connect_fails: bool,
    }

    impl DevHost for FakeHost {
        fn project(&self, _root: &Path) -> Result<ProjectInfo, Error> {
            Ok(self.project.clone())
        }

        fn build(&mut self, _project: &ProjectInfo, bin: &str) -> Result<PathBuf, Error> {
            let mut state = FakeState::lock(&self.state);
            state.builds.push(bin.to_string());
            state.order.push("build");
            if !state.build_writes.is_empty()
                && let Some(content) = state.build_writes.remove(0)
            {
                std::fs::write(&state.main_rs, content).expect("write fake source during build");
            }
            let fail = !state.build_script.is_empty() && state.build_script.remove(0);
            if fail {
                return Err(Error::new(codes::DEV_BUILD_FAILED, "fake compile error"));
            }
            Ok(PathBuf::from("/fake/app"))
        }

        fn spawn(
            &mut self,
            _executable: &Path,
            _addr: &str,
            _token: &str,
        ) -> Result<Box<dyn DevChild>, Error> {
            let mut state = FakeState::lock(&self.state);
            state.spawns += 1;
            state.order.push("spawn");
            Ok(Box::new(FakeChild {
                state: Arc::clone(&self.state),
                exited: false,
            }))
        }

        fn connect(&mut self, _addr: &str, _token: &str) -> Result<Box<dyn DevConnection>, Error> {
            if self.connect_fails {
                return Err(Error::new(codes::DEV_APP_FAILED, "fake connect failure"));
            }
            Ok(Box::new(FakeConnection {
                state: Arc::clone(&self.state),
            }))
        }
    }

    struct FakeChild {
        state: Arc<Mutex<FakeState>>,
        exited: bool,
    }

    impl DevChild for FakeChild {
        fn try_wait(&mut self) -> std::io::Result<ChildExit> {
            let mut state = FakeState::lock(&self.state);
            state.wait_count += 1;
            if let Some(content) = state.writes.get(state.wait_count - 1).cloned() {
                std::fs::write(&state.main_rs, content).expect("write fake source");
            }
            let due = self.exited
                || state
                    .exit_after_updates
                    .is_some_and(|limit| state.updates.len() >= limit)
                || state
                    .exit_after_waits
                    .is_some_and(|limit| state.wait_count >= limit);
            if due {
                if state.exit_signaled {
                    Ok(ChildExit::Signaled)
                } else {
                    Ok(ChildExit::Exited(state.exit_code))
                }
            } else {
                Ok(ChildExit::Running)
            }
        }

        fn kill(&mut self) -> std::io::Result<()> {
            let mut state = FakeState::lock(&self.state);
            state.kills += 1;
            state.order.push("kill");
            self.exited = true;
            Ok(())
        }
    }

    struct FakeConnection {
        state: Arc<Mutex<FakeState>>,
    }

    impl DevConnection for FakeConnection {
        fn send_update(
            &mut self,
            file: &str,
            baseline: &str,
            current: &str,
        ) -> std::io::Result<Status> {
            let mut state = FakeState::lock(&self.state);
            state
                .updates
                .push((file.to_string(), baseline.to_string(), current.to_string()));
            Ok(if state.script.is_empty() {
                Status::Patched(1)
            } else {
                state.script.remove(0)
            })
        }
    }

    struct Fixture {
        dir: PathBuf,
        state: Arc<Mutex<FakeState>>,
        host: FakeHost,
    }

    impl Fixture {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "cargo-rui-dev-session-{name}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            let package = dir.join("member");
            std::fs::create_dir_all(package.join("src")).expect("create src");
            let main_rs = package.join("src/main.rs");
            std::fs::write(&main_rs, "fn main() {}\n").expect("write main.rs");
            let state = Arc::new(Mutex::new(FakeState {
                builds: Vec::new(),
                spawns: 0,
                kills: 0,
                order: Vec::new(),
                updates: Vec::new(),
                script: Vec::new(),
                build_script: Vec::new(),
                build_writes: Vec::new(),
                wait_count: 0,
                writes: Vec::new(),
                exit_after_updates: None,
                exit_after_waits: None,
                exit_code: 0,
                exit_signaled: false,
                main_rs,
            }));
            let host = FakeHost {
                state: Arc::clone(&state),
                project: ProjectInfo {
                    package_name: String::from("member"),
                    package_dir: package,
                    workspace_root: dir.clone(),
                    bins: vec![String::from("app")],
                },
                connect_fails: false,
            };
            Self { dir, state, host }
        }

        fn config(&self) -> SessionConfig {
            SessionConfig {
                poll: Duration::from_millis(5),
                auto_rebuild: true,
                live: false,
                lock_running_executable: false,
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn polling_detects_a_change_and_sends_baseline_and_current() {
        let mut fixture = Fixture::new("poll");
        {
            let mut state = FakeState::lock(&fixture.state);
            state.writes = vec![String::from("fn main() { println!(\"hi\"); }\n")];
            state.script = vec![Status::Patched(2)];
            state.exit_after_updates = Some(1);
        }
        let mut events = Vec::new();
        let config = fixture.config();
        let end = run_session(&mut fixture.host, &fixture.dir, None, &config, &mut events)
            .expect("session runs");
        assert!(matches!(end, SessionEnd::AppExited(Some(0))));

        let state = FakeState::lock(&fixture.state);
        assert_eq!(state.builds, vec![String::from("app")]);
        assert_eq!(state.spawns, 1);
        assert_eq!(
            state.updates,
            vec![(
                String::from("member/src/main.rs"),
                String::from("fn main() {}\n"),
                String::from("fn main() { println!(\"hi\"); }\n"),
            )]
        );
        drop(state);
        assert!(events.contains(&Event::Patched {
            file: String::from("member/src/main.rs"),
            count: 2,
        }));
        assert!(events.contains(&Event::AppExited { status: Some(0) }));
    }

    #[test]
    fn identical_content_is_not_sent_again() {
        let mut fixture = Fixture::new("resend");
        {
            let mut state = FakeState::lock(&fixture.state);
            // The edited content stays on disk for several polls; only the
            // first poll may send it, later polls must not re-apply it.
            state.writes = vec![String::from("fn main() { println!(\"hi\"); }\n")];
            state.script = vec![Status::Patched(1)];
            state.exit_after_waits = Some(4);
        }
        let mut events = Vec::new();
        let config = fixture.config();
        let end = run_session(&mut fixture.host, &fixture.dir, None, &config, &mut events)
            .expect("session runs");
        assert!(matches!(end, SessionEnd::AppExited(Some(0))));

        let state = FakeState::lock(&fixture.state);
        assert_eq!(
            state.updates.len(),
            1,
            "the same content is sent exactly once: {:?}",
            state.updates
        );
        drop(state);
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, Event::Patched { .. }))
                .count(),
            1,
            "one patch event: {events:?}"
        );
    }

    #[test]
    fn revert_to_baseline_is_sent_once() {
        let mut fixture = Fixture::new("revert");
        {
            let mut state = FakeState::lock(&fixture.state);
            // Edit on the first wait, back to the build baseline on the second.
            state.writes = vec![
                String::from("fn main() { println!(\"hi\"); }\n"),
                String::from("fn main() {}\n"),
            ];
            state.script = vec![Status::Patched(1), Status::Unchanged];
            state.exit_after_waits = Some(5);
        }
        let mut events = Vec::new();
        let config = fixture.config();
        let end = run_session(&mut fixture.host, &fixture.dir, None, &config, &mut events)
            .expect("session runs");
        assert!(matches!(end, SessionEnd::AppExited(Some(0))));

        let state = FakeState::lock(&fixture.state);
        assert_eq!(
            state.updates,
            vec![
                (
                    String::from("member/src/main.rs"),
                    String::from("fn main() {}\n"),
                    String::from("fn main() { println!(\"hi\"); }\n"),
                ),
                (
                    String::from("member/src/main.rs"),
                    String::from("fn main() {}\n"),
                    String::from("fn main() {}\n"),
                ),
            ],
            "the revert is sent once with identical sides: {:?}",
            state.updates
        );
        drop(state);
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, Event::Patched { .. }))
                .count(),
            1,
            "one patch event: {events:?}"
        );
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, Event::Unchanged { .. }))
                .count(),
            1,
            "the revert is reported once, not on every poll: {events:?}"
        );
    }

    #[test]
    fn partial_revert_sends_the_remaining_content() {
        let mut fixture = Fixture::new("partial");
        {
            let mut state = FakeState::lock(&fixture.state);
            // Two changes land together, then only one of them is reverted.
            state.writes = vec![
                String::from("fn main() { let a = 1; let b = 2; }\n"),
                String::from("fn main() { let b = 2; }\n"),
            ];
            state.script = vec![Status::Patched(2), Status::Patched(1)];
            state.exit_after_updates = Some(2);
        }
        let mut events = Vec::new();
        let config = fixture.config();
        let end = run_session(&mut fixture.host, &fixture.dir, None, &config, &mut events)
            .expect("session runs");
        assert!(matches!(end, SessionEnd::AppExited(Some(0))));

        let state = FakeState::lock(&fixture.state);
        assert_eq!(state.updates.len(), 2, "{:?}", state.updates);
        assert_eq!(
            state.updates[1].1, "fn main() {}\n",
            "the baseline stays the build stand"
        );
        assert_eq!(
            state.updates[1].2, "fn main() { let b = 2; }\n",
            "the remaining change is sent as the new current content"
        );
    }

    #[test]
    fn rebuild_required_restarts_build_and_app() {
        let mut fixture = Fixture::new("rebuild");
        {
            let mut state = FakeState::lock(&fixture.state);
            state.writes = vec![
                String::from("fn main() { let x = 1; }\n"),
                String::from("fn main() { let y = 2; }\n"),
            ];
            state.script = vec![
                Status::Rebuild(String::from("structure changed")),
                Status::Patched(1),
            ];
            state.exit_after_updates = Some(2);
        }
        let mut events = Vec::new();
        let config = fixture.config();
        let end = run_session(&mut fixture.host, &fixture.dir, None, &config, &mut events)
            .expect("session runs");
        assert!(matches!(end, SessionEnd::AppExited(Some(0))));

        let state = FakeState::lock(&fixture.state);
        assert_eq!(state.builds.len(), 2, "the app is built again");
        assert_eq!(state.spawns, 2, "the app is restarted");
        assert_eq!(state.updates.len(), 2);
        assert_eq!(state.updates[0].1, "fn main() {}\n");
        assert_eq!(state.updates[0].2, "fn main() { let x = 1; }\n");
        // After the rebuild the new baseline is the current disk state.
        assert_eq!(state.updates[1].1, "fn main() { let x = 1; }\n");
        assert_eq!(state.updates[1].2, "fn main() { let y = 2; }\n");
        drop(state);
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, Event::Build { .. }))
                .count(),
            2
        );
        assert!(events.contains(&Event::RebuildRequired {
            file: String::from("member/src/main.rs"),
            reason: String::from("structure changed"),
        }));
        assert!(
            events
                .iter()
                .any(|event| matches!(event, Event::Rebuild { .. }))
        );
    }

    #[test]
    fn a_failed_rebuild_keeps_the_old_app_and_retries_on_the_next_change() {
        let mut fixture = Fixture::new("failed-rebuild");
        {
            let mut state = FakeState::lock(&fixture.state);
            // The first build succeeds, the rebuild fails, the retry after
            // the next edit succeeds again.
            state.build_script = vec![false, true, false];
            state.writes = vec![
                String::from("fn main() { let x = 1; }\n"),
                String::from("fn main() { let y = 2; }\n"),
            ];
            state.script = vec![
                Status::Rebuild(String::from("structure changed")),
                Status::Patched(1),
            ];
            state.exit_after_waits = Some(6);
        }
        let mut events = Vec::new();
        let config = fixture.config();
        let end = run_session(&mut fixture.host, &fixture.dir, None, &config, &mut events)
            .expect("session runs");
        assert!(matches!(end, SessionEnd::AppExited(Some(0))));

        let state = FakeState::lock(&fixture.state);
        assert_eq!(state.builds.len(), 3, "no retry loop: {:?}", state.builds);
        assert_eq!(state.spawns, 2, "the old app survives the failed build");
        assert_eq!(
            state.kills, 1,
            "the old app is stopped only after a successful build"
        );
        drop(state);
        assert!(events.iter().any(|event| matches!(
            event,
            Event::BuildFailed { message } if message.contains("fake compile error")
        )));
        assert!(events.contains(&Event::RebuildRequired {
            file: String::from("member/src/main.rs"),
            reason: String::from("structure changed"),
        }));
    }

    #[test]
    fn the_rebuild_builds_before_stopping_the_old_app() {
        let mut fixture = Fixture::new("build-first");
        {
            let mut state = FakeState::lock(&fixture.state);
            state.writes = vec![String::from("fn main() { let x = 1; }\n")];
            // An edit saved while the rebuild runs.
            state.build_writes = vec![None, Some(String::from("fn main() { let z = 3; }\n"))];
            state.script = vec![
                Status::Rebuild(String::from("structure changed")),
                Status::Patched(1),
            ];
            state.exit_after_updates = Some(2);
        }
        let mut events = Vec::new();
        let config = fixture.config();
        let end = run_session(&mut fixture.host, &fixture.dir, None, &config, &mut events)
            .expect("session runs");
        assert!(matches!(end, SessionEnd::AppExited(Some(0))));

        let state = FakeState::lock(&fixture.state);
        assert_eq!(
            state.order,
            vec!["build", "spawn", "build", "kill", "spawn"],
            "the build runs before the old app is stopped"
        );
        assert_eq!(state.updates.len(), 2, "{:?}", state.updates);
        // The baseline of the restarted app is the state before the build,
        // so the edit saved during the build arrives as a change.
        assert_eq!(state.updates[1].1, "fn main() { let x = 1; }\n");
        assert_eq!(state.updates[1].2, "fn main() { let z = 3; }\n");
    }

    #[test]
    fn a_locked_executable_is_stopped_before_the_build_and_the_session_watches_on() {
        let mut fixture = Fixture::new("locked");
        {
            let mut state = FakeState::lock(&fixture.state);
            state.build_script = vec![false, true, false];
            state.writes = vec![String::from("fn main() { let x = 1; }\n")];
            // The fix for the compile error is saved while the failing
            // build runs.
            state.build_writes = vec![None, Some(String::from("fn main() { let y = 2; }\n")), None];
            state.script = vec![Status::Rebuild(String::from("structure changed"))];
            state.exit_after_waits = Some(5);
        }
        let mut config = fixture.config();
        config.lock_running_executable = true;
        let mut events = Vec::new();
        let end = run_session(&mut fixture.host, &fixture.dir, None, &config, &mut events)
            .expect("session runs");
        assert!(matches!(end, SessionEnd::AppExited(Some(0))));

        let state = FakeState::lock(&fixture.state);
        assert_eq!(state.builds.len(), 3, "{:?}", state.builds);
        assert_eq!(state.spawns, 2);
        assert_eq!(state.kills, 1, "the app is stopped before the build");
        assert_eq!(
            state.order,
            vec!["build", "spawn", "kill", "build", "build", "spawn"],
            "the stop precedes the failing build, and the session retries"
        );
        drop(state);
        assert!(
            events
                .iter()
                .any(|event| matches!(event, Event::BuildFailed { .. }))
        );
    }

    #[test]
    fn no_rebuild_keeps_the_session_running_with_a_warning() {
        let mut fixture = Fixture::new("norebuild");
        {
            let mut state = FakeState::lock(&fixture.state);
            state.writes = vec![String::from("fn main() { let x = 1; }\n")];
            state.script = vec![Status::Rebuild(String::from("structure changed"))];
            state.exit_after_updates = Some(1);
        }
        let mut config = fixture.config();
        config.auto_rebuild = false;
        let mut events = Vec::new();
        let end = run_session(&mut fixture.host, &fixture.dir, None, &config, &mut events)
            .expect("session runs");
        assert!(matches!(end, SessionEnd::AppExited(Some(0))));

        let state = FakeState::lock(&fixture.state);
        assert_eq!(state.builds.len(), 1, "no automatic rebuild");
        assert_eq!(state.spawns, 1);
        drop(state);
        assert!(events.iter().any(|event| matches!(
            event,
            Event::Warning { message } if message.contains("--no-rebuild")
        )));
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, Event::Rebuild { .. }))
        );
    }

    #[test]
    fn syntax_errors_are_reported_and_the_session_continues() {
        let mut fixture = Fixture::new("syntax");
        {
            let mut state = FakeState::lock(&fixture.state);
            state.writes = vec![
                String::from("fn main() {\n"),
                String::from("fn main() { println!(\"ok\"); }\n"),
            ];
            state.script = vec![
                Status::Syntax(String::from("unexpected end of input")),
                Status::Patched(1),
            ];
            state.exit_after_updates = Some(2);
        }
        let mut events = Vec::new();
        let config = fixture.config();
        let end = run_session(&mut fixture.host, &fixture.dir, None, &config, &mut events)
            .expect("session runs");
        assert!(matches!(end, SessionEnd::AppExited(Some(0))));
        assert!(events.contains(&Event::SyntaxError {
            file: String::from("member/src/main.rs"),
            message: String::from("unexpected end of input"),
        }));
        let state = FakeState::lock(&fixture.state);
        assert_eq!(state.builds.len(), 1, "a syntax error never rebuilds");
    }

    #[test]
    fn a_missing_listener_degrades_to_a_warning() {
        let mut fixture = Fixture::new("nolistener");
        fixture.host.connect_fails = true;
        {
            let mut state = FakeState::lock(&fixture.state);
            state.exit_after_waits = Some(3);
        }
        let mut events = Vec::new();
        let config = fixture.config();
        let end = run_session(&mut fixture.host, &fixture.dir, None, &config, &mut events)
            .expect("session runs");
        assert!(matches!(end, SessionEnd::AppExited(Some(0))));
        let state = FakeState::lock(&fixture.state);
        assert!(
            state.updates.is_empty(),
            "nothing is sent without a listener"
        );
        drop(state);
        assert!(events.iter().any(|event| matches!(
            event,
            Event::Warning { message } if message.contains("without hot reload")
        )));
    }

    #[test]
    fn a_failing_app_exit_is_reported() {
        let mut fixture = Fixture::new("failed");
        {
            let mut state = FakeState::lock(&fixture.state);
            state.exit_after_waits = Some(2);
            state.exit_code = 101;
        }
        let mut events = Vec::new();
        let config = fixture.config();
        let end = run_session(&mut fixture.host, &fixture.dir, None, &config, &mut events)
            .expect("session runs");
        assert!(matches!(end, SessionEnd::AppExited(Some(101))));
        assert!(events.contains(&Event::AppExited { status: Some(101) }));
    }

    #[test]
    fn a_signaled_app_exit_is_reported() {
        let mut fixture = Fixture::new("signaled");
        {
            let mut state = FakeState::lock(&fixture.state);
            state.exit_after_waits = Some(2);
            state.exit_signaled = true;
        }
        let mut events = Vec::new();
        let config = fixture.config();
        let end = run_session(&mut fixture.host, &fixture.dir, None, &config, &mut events)
            .expect("session runs");
        assert!(matches!(end, SessionEnd::AppExited(None)));
        assert!(events.contains(&Event::AppExited { status: None }));
    }

    #[test]
    fn bin_selection_rejects_missing_and_ambiguous_targets() {
        let mut project = ProjectInfo {
            package_name: String::from("member"),
            package_dir: PathBuf::from("/tmp/member"),
            workspace_root: PathBuf::from("/tmp"),
            bins: Vec::new(),
        };
        let error = select_bin(&project, None).unwrap_err();
        assert_eq!(error.code, codes::DEV_NO_BINARY);
        project.bins = vec![String::from("a"), String::from("b")];
        let error = select_bin(&project, None).unwrap_err();
        assert_eq!(error.code, codes::DEV_NO_BINARY);
        assert_eq!(select_bin(&project, Some("b")).expect("chosen"), "b");
        let error = select_bin(&project, Some("c")).unwrap_err();
        assert_eq!(error.code, codes::DEV_NO_BINARY);
        project.bins = vec![String::from("only")];
        assert_eq!(select_bin(&project, None).expect("single"), "only");
    }

    #[test]
    fn unknown_arguments_are_usage_errors() {
        let dir = std::env::temp_dir().join(format!("cargo-rui-dev-args-{}", std::process::id()));
        let ctx = Context::new(&dir);
        let output = dev(&ctx, &["--bogus".to_string()]).expect("usage output");
        assert_eq!(output.exit_code, 2);
        assert_eq!(
            output.json.get("code").and_then(Json::as_str),
            Some("USAGE")
        );
        let output = dev(&ctx, &["--poll".to_string(), "abc".to_string()]).expect("usage output");
        assert_eq!(output.exit_code, 2);
        let output = dev(&ctx, &["--bin".to_string()]).expect("usage output");
        assert_eq!(output.exit_code, 2);
    }
}
