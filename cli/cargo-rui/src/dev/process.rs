//! The real dev host: cargo metadata, build, process spawn, and transport
//! connect for `cargo rui dev`.
//!
//! Cargo is only ever started with argument lists (`std::process::Command`),
//! never through a shell. The build streams cargo's stderr live to this
//! process's stderr and keeps a tail for error messages; the executable is
//! resolved from cargo's JSON `compiler-artifact` messages. The app process
//! receives the loopback address and the session token through the
//! `RUI_HOT_RELOAD_ADDR` and `RUI_HOT_RELOAD_TOKEN` environment variables;
//! the token is never logged.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use crate::dev::wire::{self, Connection};
use crate::dev::{ChildExit, DevChild, DevConnection, DevHost, ProjectInfo};
use crate::error::{Error, codes};
use crate::json::Json;

/// How long to wait for the app to bind its dev listener.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// Tail kept from cargo's stderr for error messages.
const STDERR_TAIL_LIMIT: usize = 4000;

/// The production dev host.
pub(crate) struct CargoHost {
    json_mode: bool,
}

impl CargoHost {
    /// Creates the host; `json_mode` redirects the app's stdout and stderr to
    /// this process's stderr so stdout stays a pure JSON document.
    pub(crate) fn new(json_mode: bool) -> Self {
        Self { json_mode }
    }
}

impl DevHost for CargoHost {
    fn project(&self, root: &Path) -> Result<ProjectInfo, Error> {
        let root = crate::paths::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let manifest = root.join("Cargo.toml");
        if !manifest.is_file() {
            return Err(Error::new(
                codes::DEV_PROJECT_INVALID,
                format!(
                    "no Cargo.toml in {}; run cargo rui dev inside the package directory of the app",
                    root.display()
                ),
            ));
        }
        let metadata = cargo_metadata(&root)?;
        let package = find_package(&metadata, &root)?;
        let package_dir = manifest
            .parent()
            .expect("manifest has a parent")
            .to_path_buf();
        let workspace_root = metadata
            .get("workspace_root")
            .and_then(Json::as_str)
            .map(PathBuf::from)
            .ok_or_else(|| {
                Error::new(
                    codes::DEV_PROJECT_INVALID,
                    "cargo metadata is missing `workspace_root`",
                )
            })?;
        let bins = binary_targets(package)?;
        ensure_rui_dependency(&manifest)?;
        let name = package
            .get("name")
            .and_then(Json::as_str)
            .unwrap_or("package")
            .to_string();
        Ok(ProjectInfo {
            package_name: name,
            package_dir,
            workspace_root,
            bins,
        })
    }

    fn build(&mut self, project: &ProjectInfo, bin: &str) -> Result<PathBuf, Error> {
        let mut child = Command::new(cargo_program())
            .arg("build")
            .arg("--message-format=json-render-diagnostics")
            .arg("--features")
            .arg("rui/hot-reload")
            .arg("--bin")
            .arg(bin)
            .current_dir(&project.package_dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| {
                Error::new(
                    codes::DEV_BUILD_FAILED,
                    format!(
                        "cannot run cargo to build the app: {error}; check that cargo is on PATH"
                    ),
                )
            })?;
        let stdout_pipe = child
            .stdout
            .take()
            .ok_or_else(|| Error::new(codes::DEV_BUILD_FAILED, "cannot capture cargo stdout"))?;
        let stderr_pipe = child
            .stderr
            .take()
            .ok_or_else(|| Error::new(codes::DEV_BUILD_FAILED, "cannot capture cargo stderr"))?;
        let stdout_thread = std::thread::spawn(move || -> std::io::Result<Vec<u8>> {
            let mut reader = stdout_pipe;
            let mut buffer = Vec::new();
            let mut chunk = [0_u8; 8192];
            loop {
                let read = reader.read(&mut chunk)?;
                if read == 0 {
                    break;
                }
                buffer.extend_from_slice(&chunk[..read]);
            }
            Ok(buffer)
        });
        let stderr_thread = std::thread::spawn(move || -> std::io::Result<String> {
            let mut reader = stderr_pipe;
            let mut tail = String::new();
            let mut chunk = [0_u8; 8192];
            loop {
                let read = reader.read(&mut chunk)?;
                if read == 0 {
                    break;
                }
                {
                    use std::io::Write;
                    let mut handle = std::io::stderr().lock();
                    let _ = handle.write_all(&chunk[..read]);
                    let _ = handle.flush();
                }
                push_tail(&mut tail, &String::from_utf8_lossy(&chunk[..read]));
            }
            Ok(tail)
        });
        let status = child.wait().map_err(|error| {
            Error::new(
                codes::DEV_BUILD_FAILED,
                format!("waiting for cargo failed: {error}"),
            )
        })?;
        let stdout = stdout_thread
            .join()
            .map_err(|_| Error::new(codes::DEV_BUILD_FAILED, "cargo stdout reader panicked"))?
            .map_err(|error| {
                Error::new(
                    codes::DEV_BUILD_FAILED,
                    format!("reading cargo stdout failed: {error}"),
                )
            })?;
        let stderr_tail = stderr_thread
            .join()
            .map_err(|_| Error::new(codes::DEV_BUILD_FAILED, "cargo stderr reader panicked"))?
            .map_err(|error| {
                Error::new(
                    codes::DEV_BUILD_FAILED,
                    format!("reading cargo stderr failed: {error}"),
                )
            })?;
        let stdout = String::from_utf8_lossy(&stdout).into_owned();
        if !status.success() {
            let mut detail = rendered_diagnostics(&stdout);
            if !stderr_tail.trim().is_empty() {
                if !detail.is_empty() && !detail.ends_with('\n') {
                    detail.push('\n');
                }
                detail.push_str(&stderr_tail);
            }
            if detail.trim().is_empty() {
                detail = stdout;
            }
            return Err(Error::new(
                codes::DEV_BUILD_FAILED,
                format!(
                    "building the app failed ({status}):\n{}",
                    excerpt(&detail, 4000)
                ),
            ));
        }
        executable_from_output(&stdout, bin, &project.package_dir)
    }

    fn spawn(
        &mut self,
        executable: &Path,
        addr: &str,
        token: &str,
    ) -> Result<Box<dyn DevChild>, Error> {
        let mut command = Command::new(executable);
        command
            .env(wire::ENV_ADDR, addr)
            .env(wire::ENV_TOKEN, token);
        if self.json_mode {
            command
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
        }
        let mut child = command.spawn().map_err(|error| {
            Error::new(
                codes::DEV_APP_FAILED,
                format!("cannot start the app at {}: {error}", executable.display()),
            )
        })?;
        if self.json_mode {
            relay_to_stderr(&mut child);
        }
        Ok(Box::new(RealChild { child }))
    }

    fn connect(&mut self, addr: &str, token: &str) -> Result<Box<dyn DevConnection>, Error> {
        let connection = wire::connect(addr, token, CONNECT_TIMEOUT).map_err(|error| {
            Error::new(
                codes::DEV_APP_FAILED,
                format!("cannot connect to the app's hot-reload listener at {addr}: {error}"),
            )
        })?;
        Ok(Box::new(connection))
    }
}

impl DevConnection for Connection {
    fn send_update(
        &mut self,
        file: &str,
        baseline: &str,
        current: &str,
    ) -> std::io::Result<wire::Status> {
        Connection::send_update(self, file, baseline, current)
    }
}

/// A running app process.
struct RealChild {
    child: Child,
}

impl DevChild for RealChild {
    fn try_wait(&mut self) -> std::io::Result<ChildExit> {
        Ok(match self.child.try_wait()? {
            None => ChildExit::Running,
            Some(status) => match status.code() {
                Some(code) => ChildExit::Exited(code),
                None => ChildExit::Signaled,
            },
        })
    }

    fn kill(&mut self) -> std::io::Result<()> {
        self.child.kill()?;
        self.child.wait()?;
        Ok(())
    }
}

/// Copies the app's piped stdout and stderr to this process's stderr so
/// `--json` keeps stdout pure. The threads end when the app exits.
fn relay_to_stderr(child: &mut Child) {
    if let Some(stdout) = child.stdout.take() {
        std::thread::spawn(move || relay(stdout));
    }
    if let Some(stderr) = child.stderr.take() {
        std::thread::spawn(move || relay(stderr));
    }
}

fn relay(mut reader: impl Read) {
    use std::io::Write;
    let mut chunk = [0_u8; 8192];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                let mut handle = std::io::stderr().lock();
                let _ = handle.write_all(&chunk[..read]);
                let _ = handle.flush();
            }
        }
    }
}

/// The cargo binary, honoring the `CARGO` environment variable.
fn cargo_program() -> std::ffi::OsString {
    std::env::var_os("CARGO").unwrap_or_else(|| std::ffi::OsString::from("cargo"))
}

/// Runs `cargo metadata --no-deps` in `root` and parses the JSON document.
fn cargo_metadata(root: &Path) -> Result<Json, Error> {
    let output = Command::new(cargo_program())
        .arg("metadata")
        .arg("--no-deps")
        .arg("--format-version")
        .arg("1")
        .current_dir(root)
        .output()
        .map_err(|error| {
            Error::new(
                codes::DEV_PROJECT_INVALID,
                format!(
                    "cannot run cargo metadata in {}: {error}; check that cargo is on PATH",
                    root.display()
                ),
            )
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let detail = if stderr.trim().is_empty() {
            stdout.to_string()
        } else {
            stderr.to_string()
        };
        return Err(Error::new(
            codes::DEV_PROJECT_INVALID,
            format!(
                "cargo metadata failed in {}: {}",
                root.display(),
                excerpt(&detail, 2000)
            ),
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    Json::parse(&stdout).map_err(|error| {
        Error::new(
            codes::DEV_PROJECT_INVALID,
            format!("cargo metadata returned invalid JSON: {error}"),
        )
    })
}

/// Finds the package whose manifest lies directly in `root`.
fn find_package<'a>(metadata: &'a Json, root: &Path) -> Result<&'a Json, Error> {
    let packages = metadata
        .get("packages")
        .and_then(Json::as_array)
        .ok_or_else(|| {
            Error::new(
                codes::DEV_PROJECT_INVALID,
                "cargo metadata is missing `packages`",
            )
        })?;
    for package in packages {
        let Some(manifest) = package.get("manifest_path").and_then(Json::as_str) else {
            continue;
        };
        let manifest = PathBuf::from(manifest);
        let dir = manifest.parent().unwrap_or(&manifest);
        let dir = crate::paths::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        if dir == root {
            return Ok(package);
        }
    }
    Err(Error::new(
        codes::DEV_PROJECT_INVALID,
        format!(
            "{} is no package directory (workspace roots without their own package have none); run cargo rui dev inside the app's package",
            root.display()
        ),
    ))
}

/// The binary target names of a package from cargo metadata.
fn binary_targets(package: &Json) -> Result<Vec<String>, Error> {
    let targets = package
        .get("targets")
        .and_then(Json::as_array)
        .ok_or_else(|| {
            Error::new(
                codes::DEV_PROJECT_INVALID,
                "cargo metadata package is missing `targets`",
            )
        })?;
    let mut bins = Vec::new();
    for target in targets {
        let is_bin = target
            .get("kind")
            .and_then(Json::as_array)
            .is_some_and(|kinds| kinds.iter().any(|kind| kind.as_str() == Some("bin")));
        if is_bin && let Some(name) = target.get("name").and_then(Json::as_str) {
            bins.push(name.to_string());
        }
    }
    Ok(bins)
}

/// Checks that the package's Cargo.toml declares a dependency named `rui`,
/// which the `--features rui/hot-reload` forwarding needs.
fn ensure_rui_dependency(manifest: &Path) -> Result<(), Error> {
    let text = std::fs::read_to_string(manifest).map_err(|error| {
        Error::new(
            codes::IO_FAILED,
            format!("cannot read {}: {error}", manifest.display()),
        )
    })?;
    let value: toml::Value = toml::from_str(&text).map_err(|error| {
        Error::new(
            codes::INVALID_TOML,
            format!("{} is invalid TOML: {error}", manifest.display()),
        )
    })?;
    let declared = value
        .get("dependencies")
        .and_then(|dependencies| dependencies.get("rui"))
        .is_some();
    if declared {
        return Ok(());
    }
    Err(Error::new(
        codes::DEV_FEATURE_MISSING,
        format!(
            "{} has no dependency named `rui`; cargo rui dev forwards the hot-reload feature as `--features rui/hot-reload`, which needs that name. Name the dependency `rui` or add `features = [\"hot-reload\"]` to it yourself",
            manifest.display()
        ),
    ))
}

/// Extracts the executable cargo reported for the binary target `bin`.
fn executable_from_output(output: &str, bin: &str, root: &Path) -> Result<PathBuf, Error> {
    let mut found: Option<PathBuf> = None;
    for line in output.lines() {
        let line = line.trim();
        if !line.starts_with('{') {
            continue;
        }
        let Ok(message) = Json::parse(line) else {
            continue;
        };
        if message.get("reason").and_then(Json::as_str) != Some("compiler-artifact") {
            continue;
        }
        let Some(target) = message.get("target") else {
            continue;
        };
        if target.get("name").and_then(Json::as_str) != Some(bin) {
            continue;
        }
        let is_bin = target
            .get("kind")
            .and_then(Json::as_array)
            .is_some_and(|kinds| kinds.iter().any(|kind| kind.as_str() == Some("bin")));
        if !is_bin {
            continue;
        }
        let Some(executable) = message.get("executable").and_then(Json::as_str) else {
            continue;
        };
        if executable.is_empty() {
            continue;
        }
        let path = PathBuf::from(executable);
        found = Some(if path.is_absolute() {
            path
        } else {
            root.join(path)
        });
    }
    found.ok_or_else(|| {
        Error::new(
            codes::DEV_BUILD_FAILED,
            format!("cargo did not report an executable for binary `{bin}`"),
        )
    })
}

/// The rendered compiler diagnostics from cargo's JSON stdout.
fn rendered_diagnostics(stdout: &str) -> String {
    let mut out = String::new();
    for line in stdout.lines() {
        let Ok(value) = Json::parse(line) else {
            continue;
        };
        if value.get("reason").and_then(Json::as_str) != Some("compiler-message") {
            continue;
        }
        if let Some(rendered) = value
            .get("message")
            .and_then(|message| message.get("rendered"))
            .and_then(Json::as_str)
        {
            out.push_str(rendered);
            if !rendered.ends_with('\n') {
                out.push('\n');
            }
        }
    }
    out
}

/// Keeps the last `STDERR_TAIL_LIMIT` characters of a stream.
fn push_tail(tail: &mut String, chunk: &str) {
    tail.push_str(chunk);
    if tail.len() > STDERR_TAIL_LIMIT {
        let cut = tail.len() - STDERR_TAIL_LIMIT;
        let start = tail
            .char_indices()
            .map(|(index, _)| index)
            .find(|index| *index >= cut)
            .unwrap_or(tail.len());
        tail.drain(..start);
    }
}

/// Shortens a text to at most `limit` characters, marking the cut.
fn excerpt(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let mut result: String = text.chars().take(limit).collect();
    result.push_str("\n… (output truncated)");
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executable_resolution_reads_compiler_artifacts() {
        let output = concat!(
            "{\"reason\":\"compiler-artifact\",\"target\":{\"name\":\"app\",\"kind\":[\"bin\"]},\"executable\":\"/tmp/target/debug/app\"}\n",
            "{\"reason\":\"compiler-artifact\",\"target\":{\"name\":\"app\",\"kind\":[\"lib\"]},\"executable\":null}\n",
            "{\"reason\":\"build-finished\",\"success\":true}\n",
        );
        let path = executable_from_output(output, "app", Path::new("/proj")).expect("executable");
        assert_eq!(path, PathBuf::from("/tmp/target/debug/app"));
        let error = executable_from_output(output, "other", Path::new("/proj")).unwrap_err();
        assert_eq!(error.code, codes::DEV_BUILD_FAILED);
    }

    #[test]
    fn relative_executables_resolve_against_the_package() {
        let output = "{\"reason\":\"compiler-artifact\",\"target\":{\"name\":\"app\",\"kind\":[\"bin\"]},\"executable\":\"target/debug/app\"}\n";
        let path = executable_from_output(output, "app", Path::new("/proj")).expect("executable");
        assert_eq!(path, PathBuf::from("/proj/target/debug/app"));
    }

    #[test]
    fn rendered_diagnostics_collects_compiler_messages() {
        let stdout = concat!(
            "{\"reason\":\"compiler-message\",\"message\":{\"rendered\":\"error: broken\\n\"}}\n",
            "{\"reason\":\"build-finished\",\"success\":false}\n",
        );
        assert_eq!(rendered_diagnostics(stdout), "error: broken\n");
    }

    #[test]
    fn tail_keeps_the_end_of_the_stream() {
        let mut tail = String::new();
        push_tail(&mut tail, &"a".repeat(3000));
        push_tail(&mut tail, &"b".repeat(3000));
        assert!(tail.len() <= STDERR_TAIL_LIMIT);
        assert!(tail.ends_with(&"b".repeat(1000)));
    }

    #[test]
    fn excerpt_marks_truncation() {
        let long = "x".repeat(5000);
        let short = excerpt(&long, 100);
        assert!(short.contains("truncated"));
        assert_eq!(excerpt("short", 100), "short");
    }

    #[test]
    fn rui_dependency_check_reads_the_manifest() {
        let dir =
            std::env::temp_dir().join(format!("cargo-rui-dev-manifest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let manifest = dir.join("Cargo.toml");
        std::fs::write(
            &manifest,
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nrui = { path = \"../rui\" }\n",
        )
        .expect("write manifest");
        ensure_rui_dependency(&manifest).expect("rui declared");
        std::fs::write(
            &manifest,
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nmy-ui = { path = \"../rui\", package = \"rui\" }\n",
        )
        .expect("write manifest");
        let error = ensure_rui_dependency(&manifest).unwrap_err();
        assert_eq!(error.code, codes::DEV_FEATURE_MISSING);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
