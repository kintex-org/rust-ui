//! `cargo-rui` as a library: the rust-ui project CLI.
//!
//! The binary in `src/main.rs` is a thin wrapper around [`execute`]; the
//! inspect/MCP server calls the same [`commands`] functions directly. Every
//! command returns a [`CommandOutput`] with human-readable text, a stable
//! JSON document, and an exit code:
//!
//! | Code | Meaning |
//! | --- | --- |
//! | 0 | success |
//! | 1 | operational error (RUI code in the output) |
//! | 2 | command-line usage error |
//! | 3 | `diff` found changes |
//! | 4 | `update` wrote merge conflict markers |
//!
//! Registry content is untrusted: target paths are checked against symlink
//! escapes, URLs must be https (http only on loopback), responses are
//! size-capped, and existing files are never overwritten without `--force`.

pub mod bundle;
pub mod commands;
pub mod dev;
pub mod json;
pub mod screenshot;

mod error;
mod fetch;
mod hash;
mod header;
mod paths;
mod project;
mod registry;
mod textdiff;
mod toml_edit;

use std::path::{Path, PathBuf};

pub use error::Error;
use json::Json;

/// How a command is invoked: project root plus behavior flags.
///
/// # Example
///
/// ```
/// use cargo_rui::Context;
/// use std::path::Path;
///
/// let ctx = Context::new(Path::new("./my-app")).dry_run(true).force(false);
/// assert_eq!(ctx.root(), Path::new("./my-app"));
/// assert!(ctx.is_dry_run());
/// assert!(!ctx.is_force());
/// ```
#[derive(Clone, Debug)]
pub struct Context {
    root: PathBuf,
    dry_run: bool,
    force: bool,
    json: bool,
}

impl Context {
    /// Creates a context for the project at `root`.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::Context;
    /// use std::path::Path;
    ///
    /// let ctx = Context::new(Path::new("."));
    /// assert_eq!(ctx.root(), Path::new("."));
    /// ```
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            dry_run: false,
            force: false,
            json: false,
        }
    }

    /// Sets whether the command only reports what it would do.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::Context;
    /// use std::path::Path;
    ///
    /// let ctx = Context::new(Path::new(".")).dry_run(true);
    /// assert!(ctx.is_dry_run());
    /// ```
    pub fn dry_run(mut self, yes: bool) -> Self {
        self.dry_run = yes;
        self
    }

    /// Sets whether existing files may be overwritten.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::Context;
    /// use std::path::Path;
    ///
    /// let ctx = Context::new(Path::new(".")).force(true);
    /// assert!(ctx.is_force());
    /// ```
    pub fn force(mut self, yes: bool) -> Self {
        self.force = yes;
        self
    }

    /// Returns the project root.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::Context;
    /// use std::path::Path;
    ///
    /// assert_eq!(Context::new(Path::new("app")).root(), Path::new("app"));
    /// ```
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns whether the command runs in dry-run mode.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::Context;
    /// use std::path::Path;
    ///
    /// assert!(!Context::new(Path::new(".")).is_dry_run());
    /// ```
    pub fn is_dry_run(&self) -> bool {
        self.dry_run
    }

    /// Returns whether overwriting existing files is allowed.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::Context;
    /// use std::path::Path;
    ///
    /// assert!(!Context::new(Path::new(".")).is_force());
    /// ```
    pub fn is_force(&self) -> bool {
        self.force
    }

    /// Returns whether the command was invoked with --json.
    pub(crate) fn is_json(&self) -> bool {
        self.json
    }
}

/// The result of running one command.
///
/// `text` is the human-readable rendering (the JSON document when `--json`
/// was passed to [`execute`]); `json` always holds the stable,
/// machine-readable document for agents and the MCP server.
///
/// # Example
///
/// ```
/// let output = cargo_rui::execute(&["--version".to_string()]);
/// assert_eq!(output.exit_code, 0);
/// assert!(!output.is_error);
/// assert!(output.stderr.is_empty());
/// assert!(output.json.get("ok").is_some()
///     || output.json.get("name").is_some());
/// ```
#[derive(Clone, Debug)]
pub struct CommandOutput {
    /// Process exit code (see the crate documentation for the table).
    pub exit_code: u8,
    /// Human-readable output, or the JSON document in `--json` mode.
    pub text: String,
    /// Stable machine-readable result document.
    pub json: Json,
    /// Whether the output is an error (printed to stderr by the binary).
    pub is_error: bool,
    /// Non-fatal warnings, always printed to stderr by the binary.
    pub stderr: String,
}

const HELP: &str = "cargo-rui — CLI for rust-ui projects

USAGE:
    cargo rui <command> [options]

COMMANDS:
    init [dir]              Create rui.toml, theme.toml, src/ui/, and .rui/
    add <component...>      Copy components from a registry (recursive deps,
                            tokens, and workspace crates are merged in)
    diff [component...]     Show registry changes since copying (exit 3 on changes)
    update <component...>   Three-way merge with registry updates (exit 4 on conflicts)
    search <query>          Search the embedded and configured registries
    registry build <dir>    Build a hostable registry (--out <dir>, default <dir>/dist)
    theme import <file.css> Merge a web theme into theme.toml
    explain <RUIxxxx>       Explain an error code with an example
    screenshot [component]  Render #[story] functions headless (--list, --all,
                            --story <name>, --size WxH, --scale, --dark, --out)
    bundle [targets]        Package the app for macOS, Linux or Windows
    dev                     Build and run the app with hot reload for classes
                            and view! templates (--bin <name>, --poll <ms>,
                            --no-rebuild)

REFERENCES:
    name                    Embedded reference registry
    @namespace/name         Registry from [registries] in rui.toml
    https://…/item.json     Direct item URL (https, or http on localhost)
    ./path/item.json        Direct local item file

OPTIONS:
    --json                  Machine-readable output with a stable schema
    --dry-run               Report what would change without writing
    --force                 Allow overwriting existing files
    --dir <path>            Project root (default: current directory)
    -h, --help              Show this help
    -V, --version           Show version information

EXIT CODES:
    0  success              1  error (RUI code)      2  usage error
    3  diff found changes   4  update had conflicts
";

/// Entry point shared by the binary and tests.
///
/// `args` are the command-line arguments without the program name; a
/// leading `rui` (from `cargo rui …`) is stripped. Returns the command
/// output; the binary prints `text` to stdout, or to stderr when
/// `is_error` is set, and exits with `exit_code`.
///
/// # Example
///
/// ```
/// let output = cargo_rui::execute(&["explain".to_string(), "RUI0042".to_string()]);
/// assert_eq!(output.exit_code, 0);
/// assert!(output.text.contains("RUI0042"));
///
/// let json = cargo_rui::execute(&[
///     "explain".to_string(),
///     "RUI0042".to_string(),
///     "--json".to_string(),
/// ]);
/// assert!(json.text.contains("\"ok\":true"));
/// ```
pub fn execute(args: &[String]) -> CommandOutput {
    let json_mode = args.iter().any(|arg| arg == "--json");
    let mut output = match execute_inner(args) {
        Ok(output) => output,
        Err(Failure::Usage(message)) => CommandOutput {
            exit_code: 2,
            text: format!("error: {message}\n"),
            json: Json::object(vec![
                ("ok".to_string(), Json::Bool(false)),
                ("code".to_string(), Json::string("USAGE")),
                ("message".to_string(), Json::string(&message)),
            ]),
            is_error: true,
            stderr: String::new(),
        },
        Err(Failure::Error(error)) => CommandOutput {
            exit_code: 1,
            text: format!("error: {error}\n"),
            json: Json::object(vec![
                ("ok".to_string(), Json::Bool(false)),
                ("code".to_string(), Json::string(&error.code)),
                ("message".to_string(), Json::string(&error.message)),
            ]),
            is_error: true,
            stderr: String::new(),
        },
    };
    if json_mode {
        output.text = format!("{}\n", output.json);
    }
    output
}

enum Failure {
    Usage(String),
    Error(Error),
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Failure::Error(error)
    }
}

fn execute_inner(args: &[String]) -> Result<CommandOutput, Failure> {
    let mut json_mode = false;
    let mut dry_run = false;
    let mut force = false;
    let mut dir: Option<String> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--json" => json_mode = true,
            "--dry-run" => dry_run = true,
            "--force" => force = true,
            "--dir" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    return Err(Failure::Usage("--dir needs a path".to_string()));
                };
                dir = Some(value.clone());
            }
            other => positional.push(other.to_string()),
        }
        index += 1;
    }
    if positional.first().is_some_and(|arg| arg == "rui") {
        positional.remove(0);
    }

    dispatch(&positional, dir.as_deref(), dry_run, force, json_mode)
}

fn dispatch(
    args: &[String],
    dir: Option<&str>,
    dry_run: bool,
    force: bool,
    json_mode: bool,
) -> Result<CommandOutput, Failure> {
    let Some(command) = args.first() else {
        return Ok(CommandOutput {
            exit_code: 0,
            text: HELP.to_string(),
            json: Json::object(vec![
                ("ok".to_string(), Json::Bool(true)),
                ("command".to_string(), Json::string("help")),
            ]),
            is_error: false,
            stderr: String::new(),
        });
    };
    let rest = &args[1..];
    let root = PathBuf::from(dir.unwrap_or("."));
    let mut ctx = Context::new(&root).dry_run(dry_run).force(force);
    ctx.json = json_mode;
    let usage = |message: String| Failure::Usage(message);
    match command.as_str() {
        "-h" | "--help" | "help" => Ok(CommandOutput {
            exit_code: 0,
            text: HELP.to_string(),
            json: Json::object(vec![
                ("ok".to_string(), Json::Bool(true)),
                ("command".to_string(), Json::string("help")),
            ]),
            is_error: false,
            stderr: String::new(),
        }),
        "-V" | "--version" => Ok(CommandOutput {
            exit_code: 0,
            text: format!("cargo-rui {}\n", env!("CARGO_PKG_VERSION")),
            json: Json::object(vec![
                ("name".to_string(), Json::string("cargo-rui")),
                (
                    "version".to_string(),
                    Json::string(env!("CARGO_PKG_VERSION")),
                ),
            ]),
            is_error: false,
            stderr: String::new(),
        }),
        "init" => {
            if rest.len() > 1 {
                return Err(usage("usage: cargo rui init [dir]".to_string()));
            }
            let ctx = match rest.first() {
                Some(dir) => Context::new(Path::new(dir)).dry_run(dry_run).force(force),
                None => ctx,
            };
            Ok(commands::init(&ctx)?)
        }
        "add" => {
            if rest.is_empty() {
                return Err(usage("usage: cargo rui add <component...>".to_string()));
            }
            Ok(commands::add(&ctx, rest)?)
        }
        "diff" => Ok(commands::diff(&ctx, rest)?),
        "update" => {
            if rest.is_empty() {
                return Err(usage("usage: cargo rui update <component...>".to_string()));
            }
            Ok(commands::update(&ctx, rest)?)
        }
        "search" => {
            if rest.is_empty() {
                return Err(usage("usage: cargo rui search <query>".to_string()));
            }
            Ok(commands::search(&ctx, &rest.join(" "))?)
        }
        "registry" => match rest.first().map(String::as_str) {
            Some("build") => {
                let mut source: Option<String> = None;
                let mut out: Option<String> = None;
                let mut index = 1;
                while index < rest.len() {
                    match rest[index].as_str() {
                        "--out" => {
                            index += 1;
                            let Some(value) = rest.get(index) else {
                                return Err(usage("--out needs a directory".to_string()));
                            };
                            out = Some(value.clone());
                        }
                        other if source.is_none() => source = Some(other.to_string()),
                        other => {
                            return Err(usage(format!("unexpected argument `{other}`")));
                        }
                    }
                    index += 1;
                }
                let Some(source) = source else {
                    return Err(usage(
                        "usage: cargo rui registry build <dir> [--out <dir>]".to_string(),
                    ));
                };
                Ok(commands::registry_build(
                    &ctx,
                    Path::new(&source),
                    out.as_deref().map(Path::new),
                )?)
            }
            _ => Err(usage(
                "usage: cargo rui registry build <dir> [--out <dir>]".to_string(),
            )),
        },
        "theme" => match rest.first().map(String::as_str) {
            Some("import") => {
                let Some(file) = rest.get(1) else {
                    return Err(usage(
                        "usage: cargo rui theme import <file.css>".to_string(),
                    ));
                };
                Ok(commands::theme_import(&ctx, Path::new(file))?)
            }
            _ => Err(usage(
                "usage: cargo rui theme import <file.css>".to_string(),
            )),
        },
        "explain" => {
            let Some(code) = rest.first() else {
                return Err(usage("usage: cargo rui explain <RUIxxxx>".to_string()));
            };
            Ok(commands::explain(code)?)
        }
        "screenshot" => Ok(screenshot::screenshot(&ctx, rest)?),
        "bundle" => Ok(bundle::bundle(&ctx, rest)?),
        "dev" => Ok(dev::dev(&ctx, rest)?),
        other => Err(usage(format!(
            "unknown command `{other}`; run cargo rui --help for usage"
        ))),
    }
}
