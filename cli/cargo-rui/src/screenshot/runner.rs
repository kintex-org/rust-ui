//! Generated runner package and subprocess protocol for headless stories.
//!
//! The generated Cargo package lives under the Cargo target directory in a
//! per-project runner folder and depends on the user's library crate and the
//! rui facade. cargo-rui itself never links wgpu or user code; it runs cargo and
//! the runner binary with argument lists only.
//!
//! The runner reads a request file from its work directory (so story IDs and
//! paths never hit argv size limits), writes results progressively after each
//! story, and the parent restarts it for the remaining stories when a story
//! aborts, exits, or hangs past its time limit.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::error::{Error, codes};
use crate::json::Json;

static RUN_COUNTER: AtomicU64 = AtomicU64::new(0);

const RUNNER_NAME: &str = "rui-screenshot-runner";
const DEFAULT_STORY_TIMEOUT_MS: u64 = 60_000;
const STORY_TIMEOUT_ENV: &str = "RUI_STORY_TIMEOUT_MS";
const STDERR_TAIL_LIMIT: usize = 16_000;

#[derive(Debug, Deserialize)]
struct CargoManifest {
    package: Option<CargoPackage>,
    lib: Option<CargoLib>,
    #[serde(default)]
    dependencies: BTreeMap<String, toml::Value>,
}

#[derive(Debug, Deserialize)]
struct CargoPackage {
    name: String,
}

#[derive(Debug, Deserialize)]
struct CargoLib {
    name: Option<String>,
}

fn build_error(message: impl Into<String>) -> Error {
    Error::new(codes::STORY_BUILD_FAILED, message)
}

fn run_error(message: impl Into<String>) -> Error {
    Error::new(codes::STORY_RUN_FAILED, message)
}

fn excerpt(text: &str, limit: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= limit {
        return trimmed.to_string();
    }
    let mut tail: Vec<char> = trimmed.chars().rev().take(limit).collect();
    tail.reverse();
    format!("…{}", tail.into_iter().collect::<String>())
}

fn push_tail(tail: &mut String, text: &str, limit: usize) {
    tail.push_str(text);
    if tail.len() > limit {
        let mut cut = tail.len() - limit;
        while !tail.is_char_boundary(cut) {
            cut += 1;
        }
        tail.drain(..cut);
    }
}

fn cargo_program() -> OsString {
    std::env::var_os("CARGO")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| OsString::from("cargo"))
}

fn parse_manifest(path: &Path) -> Result<CargoManifest, Error> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        build_error(format!(
            "cannot read {}: {error}; run cargo rui screenshot from a Cargo package root",
            path.display()
        ))
    })?;
    toml::from_str(&text).map_err(|error| {
        build_error(format!(
            "{} is invalid: {error}; fix the manifest and retry",
            path.display()
        ))
    })
}

fn parse_toml_value(path: &Path, what: &str) -> Result<toml::Value, Error> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| build_error(format!("cannot read {what} {}: {error}", path.display())))?;
    toml::from_str(&text).map_err(|error| {
        build_error(format!(
            "{what} {} is invalid: {error}; fix the manifest and retry",
            path.display()
        ))
    })
}

fn table_get<'a>(value: &'a toml::Value, key: &str) -> Option<&'a toml::Value> {
    value.as_table().and_then(|table| table.get(key))
}

fn dependency_table(value: &toml::Value) -> Result<toml::Table, Error> {
    match value {
        toml::Value::String(version) => {
            let mut table = toml::Table::new();
            table.insert("version".to_string(), toml::Value::String(version.clone()));
            Ok(table)
        }
        toml::Value::Table(table) => Ok(table.clone()),
        other => Err(build_error(format!(
            "Cargo.toml dependency `rui` must be a version string or a table, got {}",
            other.type_str()
        ))),
    }
}

fn merge_features(table: &mut toml::Table, extra: &[String]) {
    let mut features: Vec<String> = table
        .get("features")
        .and_then(toml::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(toml::Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    for feature in extra {
        if !features.iter().any(|existing| existing == feature) {
            features.push(feature.clone());
        }
    }
    if !features.is_empty() {
        table.insert(
            "features".to_string(),
            toml::Value::Array(features.into_iter().map(toml::Value::String).collect()),
        );
    }
}

fn feature_list(value: &toml::Value, field: &str) -> Result<Vec<String>, Error> {
    let Some(array) = value.as_array() else {
        return Err(build_error(format!(
            "dependency `rui` field `{field}` must be an array of strings"
        )));
    };
    let mut features = Vec::with_capacity(array.len());
    for item in array {
        let Some(name) = item.as_str() else {
            return Err(build_error(format!(
                "dependency `rui` field `{field}` must be an array of strings"
            )));
        };
        features.push(name.to_string());
    }
    Ok(features)
}

/// Resolves the user's `rui` dependency for the generated runner manifest.
///
/// Every Cargo source field (version, path, git, branch, tag, rev, registry,
/// package, features, default-features) is preserved; only relative paths are
/// made absolute. `workspace = true` inherits the workspace dependency and
/// merges features added in the member manifest.
fn resolve_rui_dependency(
    manifest_dir: &Path,
    workspace_root: &Path,
    manifest: &CargoManifest,
    workspace_manifest: Option<&toml::Value>,
) -> Result<toml::Value, Error> {
    let Some(spec) = manifest.dependencies.get("rui") else {
        return Err(build_error(format!(
            "{} has no [dependencies] rui entry; add `rui = {{ path = \"…\" }}` so the story runner can link it",
            manifest_dir.join("Cargo.toml").display()
        )));
    };
    let uses_workspace = spec
        .as_table()
        .and_then(|table| table.get("workspace"))
        .and_then(toml::Value::as_bool)
        == Some(true);
    let (mut table, base_dir) = if uses_workspace {
        let workspace_spec = workspace_manifest
            .and_then(|root| table_get(root, "workspace"))
            .and_then(|workspace| table_get(workspace, "dependencies"))
            .and_then(|deps| table_get(deps, "rui"))
            .ok_or_else(|| {
                build_error(format!(
                    "rui uses workspace = true but no [workspace.dependencies] rui entry was found in {}",
                    workspace_root.join("Cargo.toml").display()
                ))
            })?;
        let mut table = dependency_table(workspace_spec)?;
        if let Some(member) = spec.as_table() {
            if let Some(features) = member.get("features") {
                merge_features(&mut table, &feature_list(features, "features")?);
            }
            if let Some(default_features) = member
                .get("default-features")
                .and_then(toml::Value::as_bool)
            {
                table.insert(
                    "default-features".to_string(),
                    toml::Value::Boolean(default_features),
                );
            }
        }
        (table, workspace_root.to_path_buf())
    } else {
        (dependency_table(spec)?, manifest_dir.to_path_buf())
    };
    table.remove("workspace");
    table.remove("optional");
    if let Some(path_value) = table.get("path").cloned() {
        let Some(raw) = path_value.as_str() else {
            return Err(build_error(
                "Cargo.toml dependency `rui` field `path` must be a string",
            ));
        };
        let raw_path = Path::new(raw);
        let resolved = if raw_path.is_absolute() {
            raw_path.to_path_buf()
        } else {
            base_dir.join(raw_path)
        };
        let resolved = crate::paths::canonicalize(&resolved).map_err(|error| {
            build_error(format!(
                "rui path dependency {} cannot be resolved: {error}; check the path in Cargo.toml",
                resolved.display()
            ))
        })?;
        table.insert(
            "path".to_string(),
            toml::Value::String(path_string(&resolved)),
        );
    }
    let has_source = ["path", "git", "version", "registry"]
        .iter()
        .any(|key| table.contains_key(*key));
    if !has_source {
        return Err(build_error(
            "Cargo.toml dependency `rui` needs a path, git, registry, or version so the story runner can link it",
        ));
    }
    Ok(toml::Value::Table(table))
}

fn workspace_patches(
    workspace_root: &Path,
    workspace_manifest: Option<&toml::Value>,
) -> Result<Option<toml::Value>, Error> {
    let Some(manifest) = workspace_manifest else {
        return Ok(None);
    };
    let Some(patch) = table_get(manifest, "patch") else {
        return Ok(None);
    };
    let Some(patch_table) = patch.as_table() else {
        return Err(build_error(format!(
            "[patch] in {} must be a table",
            workspace_root.join("Cargo.toml").display()
        )));
    };
    let mut result = toml::Table::new();
    for (source, deps) in patch_table {
        let Some(deps_table) = deps.as_table() else {
            return Err(build_error(format!(
                "[patch.{source}] in {} must be a table",
                workspace_root.join("Cargo.toml").display()
            )));
        };
        let mut rewritten = toml::Table::new();
        for (name, dependency) in deps_table {
            let mut rewritten_dependency = dependency.clone();
            if let Some(dep_table) = rewritten_dependency.as_table_mut()
                && let Some(raw) = dep_table.get("path").and_then(toml::Value::as_str)
            {
                let raw_path = Path::new(raw);
                let resolved = if raw_path.is_absolute() {
                    raw_path.to_path_buf()
                } else {
                    workspace_root.join(raw_path)
                };
                let resolved = crate::paths::canonicalize(&resolved).unwrap_or(resolved);
                dep_table.insert(
                    "path".to_string(),
                    toml::Value::String(path_string(&resolved)),
                );
            }
            rewritten.insert(name.clone(), rewritten_dependency);
        }
        result.insert(source.clone(), toml::Value::Table(rewritten));
    }
    Ok(Some(toml::Value::Table(result)))
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn valid_crate_ident(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

struct RunnerSetup {
    crate_name: String,
    crate_ident: String,
    rui_dependency: toml::Value,
    root: PathBuf,
    workspace_root: PathBuf,
    patches: Option<toml::Value>,
}

fn runner_setup(
    project_root: &Path,
    manifest: &CargoManifest,
    workspace_root: &Path,
    workspace_manifest: Option<&toml::Value>,
) -> Result<RunnerSetup, Error> {
    let manifest_path = project_root.join("Cargo.toml");
    let Some(package) = manifest.package.as_ref() else {
        return Err(build_error(format!(
            "{} has no [package] section; run cargo rui screenshot from a library package root",
            manifest_path.display()
        )));
    };
    let explicit_lib = manifest.lib.as_ref();
    if explicit_lib.is_none() && !project_root.join("src/lib.rs").is_file() {
        return Err(build_error(format!(
            "{} has no library target (src/lib.rs or [lib]); stories must live in a library crate",
            manifest_path.display()
        )));
    }
    let crate_ident = explicit_lib
        .and_then(|lib| lib.name.clone())
        .unwrap_or_else(|| package.name.replace('-', "_"));
    if !valid_crate_ident(&crate_ident) {
        return Err(build_error(format!(
            "library crate name `{crate_ident}` is not a valid Rust identifier; set [lib] name in Cargo.toml"
        )));
    }
    let rui_dependency =
        resolve_rui_dependency(project_root, workspace_root, manifest, workspace_manifest)?;
    let patches = workspace_patches(workspace_root, workspace_manifest)?;
    Ok(RunnerSetup {
        crate_name: package.name.clone(),
        crate_ident,
        rui_dependency,
        root: project_root.to_path_buf(),
        workspace_root: workspace_root.to_path_buf(),
        patches,
    })
}

const RUNNER_SOURCE: &str = r#"//! Generated by cargo-rui screenshot. Do not edit.

extern crate __RUI_USER_CRATE__ as _;

use rui::geom::Size;
use rui::test::{StoryRenderError, StoryRenderOptions, render_story, stories};
use std::env;
use std::fs;
use std::panic::{self, AssertUnwindSafe};

fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn hex_decode(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    if bytes.len() % 2 != 0 {
        return Err(String::from("hex field has an odd length"));
    }
    let digit = |byte: u8| -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let mut index = 0;
    while index < bytes.len() {
        let high = digit(bytes[index]).ok_or_else(|| String::from("hex field has a non-hex character"))?;
        let low = digit(bytes[index + 1]).ok_or_else(|| String::from("hex field has a non-hex character"))?;
        out.push((high << 4) | low);
        index += 2;
    }
    String::from_utf8(out).map_err(|_| String::from("hex field is not UTF-8"))
}

fn write_atomic(path: &str, content: &str) -> Result<(), String> {
    let temp = format!("{path}.tmp-{}", std::process::id());
    fs::write(&temp, content).map_err(|error| format!("cannot write {temp}: {error}"))?;
    fs::rename(&temp, path).map_err(|error| {
        let _ = fs::remove_file(&temp);
        format!("cannot replace {path}: {error}")
    })
}

fn write_result(result_path: &str, results: &[String], current: Option<&str>) -> Result<(), String> {
    let mut out = String::from("{\"ok\":true,\"results\":[");
    for (index, result) in results.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(result);
    }
    out.push_str("],\"current\":");
    match current {
        Some(id) => {
            out.push('"');
            out.push_str(&json_escape(id));
            out.push('"');
        }
        None => out.push_str("null"),
    }
    out.push('}');
    write_atomic(result_path, &out)
}

struct Request {
    width: f32,
    height: f32,
    scale: f32,
    dark: bool,
    result_path: String,
    stories_list: Vec<(String, String)>,
}

fn parse_request() -> Result<(String, Request), String> {
    let path = env::args()
        .nth(1)
        .ok_or_else(|| String::from("usage: rui-screenshot-runner <request-file>"))?;
    let text = fs::read_to_string(&path)
        .map_err(|error| format!("cannot read request file {path}: {error}"))?;
    let mut mode: Option<String> = None;
    let mut width: Option<f32> = None;
    let mut height: Option<f32> = None;
    let mut scale: Option<f32> = None;
    let mut dark: Option<bool> = None;
    let mut result_path: Option<String> = None;
    let mut stories_list: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        let mut parts = line.split(' ');
        match parts.next() {
            Some("mode") => {
                mode = Some(
                    parts
                        .next()
                        .ok_or_else(|| String::from("mode needs a value"))?
                        .to_string(),
                );
            }
            Some("width") => {
                width = Some(
                    parts
                        .next()
                        .ok_or_else(|| String::from("width needs a value"))?
                        .parse()
                        .map_err(|_| String::from("invalid width"))?,
                );
            }
            Some("height") => {
                height = Some(
                    parts
                        .next()
                        .ok_or_else(|| String::from("height needs a value"))?
                        .parse()
                        .map_err(|_| String::from("invalid height"))?,
                );
            }
            Some("scale") => {
                scale = Some(
                    parts
                        .next()
                        .ok_or_else(|| String::from("scale needs a value"))?
                        .parse()
                        .map_err(|_| String::from("invalid scale"))?,
                );
            }
            Some("dark") => {
                dark = Some(match parts.next() {
                    Some("0") => false,
                    Some("1") => true,
                    _ => return Err(String::from("dark must be 0 or 1")),
                });
            }
            Some("result") => {
                let raw = parts
                    .next()
                    .ok_or_else(|| String::from("result needs a path"))?;
                result_path = Some(hex_decode(raw)?);
            }
            Some("story") => {
                let id = hex_decode(
                    parts
                        .next()
                        .ok_or_else(|| String::from("story needs an id"))?,
                )?;
                let out = hex_decode(
                    parts
                        .next()
                        .ok_or_else(|| String::from("story needs an output path"))?,
                )?;
                stories_list.push((id, out));
            }
            Some("") | None => {}
            Some(other) => return Err(format!("unknown request field {other:?}")),
        }
    }
    let mode = mode.ok_or_else(|| String::from("request is missing mode"))?;
    let result_path = result_path.ok_or_else(|| String::from("request is missing result"))?;
    Ok((
        mode,
        Request {
            width: width.unwrap_or(320.0),
            height: height.unwrap_or(200.0),
            scale: scale.unwrap_or(1.0),
            dark: dark.unwrap_or(false),
            result_path,
            stories_list,
        },
    ))
}

fn list(request: &Request) -> Result<(), String> {
    let stories = stories();
    let mut out = String::from("{\"ok\":true,\"stories\":[");
    for (index, story) in stories.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"name\":\"{}\",\"id\":\"{}\",\"source_file\":\"{}\",\"component\":\"{}\"}}",
            json_escape(&story.name),
            json_escape(&story.id),
            json_escape(&story.source_file),
            json_escape(&story.component)
        ));
    }
    out.push_str("]}");
    write_atomic(&request.result_path, &out)
}

fn render(request: &Request) -> Result<(), String> {
    let all = stories();
    let options = StoryRenderOptions {
        size: Size::new(request.width, request.height),
        scale: request.scale,
        dark: request.dark,
    };
    let mut results: Vec<String> = Vec::new();
    for (id, out_path) in &request.stories_list {
        write_result(&request.result_path, &results, Some(id))?;
        let Some(story) = all.iter().find(|story| &story.id == id).cloned() else {
            results.push(format!(
                "{{\"id\":\"{}\",\"status\":\"error\",\"kind\":\"missing\",\"message\":\"story id is not registered\"}}",
                json_escape(id)
            ));
            write_result(&request.result_path, &results, None)?;
            continue;
        };
        let story_id = json_escape(&story.id);
        let story_name = json_escape(&story.name);
        let result = panic::catch_unwind(AssertUnwindSafe(|| render_story(&story, &options)));
        let entry = match result {
            Ok(Ok(image)) => match fs::write(out_path, &image.png) {
                Ok(()) => format!(
                    "{{\"id\":\"{}\",\"name\":\"{}\",\"status\":\"ok\",\"width\":{},\"height\":{}}}",
                    story_id, story_name, image.width, image.height
                ),
                Err(error) => format!(
                    "{{\"id\":\"{}\",\"name\":\"{}\",\"status\":\"error\",\"kind\":\"io\",\"message\":\"{}\"}}",
                    story_id,
                    story_name,
                    json_escape(&error.to_string())
                ),
            },
            Ok(Err(error)) => {
                let (kind, message) = match error {
                    StoryRenderError::NotFound(_) => ("missing", error.to_string()),
                    StoryRenderError::InvalidArgument(_) => ("invalid", error.to_string()),
                    StoryRenderError::Render(_) => ("gpu", error.to_string()),
                };
                format!(
                    "{{\"id\":\"{}\",\"name\":\"{}\",\"status\":\"error\",\"kind\":\"{}\",\"message\":\"{}\"}}",
                    story_id,
                    story_name,
                    kind,
                    json_escape(&message)
                )
            }
            Err(payload) => {
                let message = if let Some(text) = payload.downcast_ref::<&str>() {
                    (*text).to_string()
                } else if let Some(text) = payload.downcast_ref::<String>() {
                    text.clone()
                } else {
                    String::from("panic with non-string payload")
                };
                format!(
                    "{{\"id\":\"{}\",\"name\":\"{}\",\"status\":\"panicked\",\"message\":\"{}\"}}",
                    story_id,
                    story_name,
                    json_escape(&message)
                )
            }
        };
        results.push(entry);
        write_result(&request.result_path, &results, None)?;
    }
    Ok(())
}

fn main() {
    panic::set_hook(Box::new(|_| {}));
    let outcome = parse_request().and_then(|(mode, request)| match mode.as_str() {
        "list" => list(&request),
        "render" => render(&request),
        other => Err(format!("unknown request mode {other:?}")),
    });
    if let Err(message) = outcome {
        eprintln!("rui-screenshot-runner: {message}");
        std::process::exit(2);
    }
}
"#;

fn write_if_changed(path: &Path, content: &str) -> Result<(), Error> {
    if let Ok(existing) = std::fs::read_to_string(path)
        && existing == content
    {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            build_error(format!(
                "cannot create runner directory {}: {error}",
                parent.display()
            ))
        })?;
    }
    std::fs::write(path, content).map_err(|error| {
        build_error(format!(
            "cannot write generated story runner file {}: {error}",
            path.display()
        ))
    })
}

/// The name of the file next to the runner that stores the hash of the
/// workspace lockfile last copied into the runner.
const LOCK_HASH_FILE: &str = "Cargo.lock.workspace-sha256";

fn copy_lockfile(workspace_root: &Path, runner_dir: &Path) -> Result<(), Error> {
    let source = workspace_root.join("Cargo.lock");
    let target = runner_dir.join("Cargo.lock");
    let hash_path = runner_dir.join(LOCK_HASH_FILE);
    let bytes = match std::fs::read(&source) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(build_error(format!(
                "cannot read workspace lockfile {}: {error}",
                source.display()
            )));
        }
    };
    let digest = crate::hash::sha256_hex(&bytes);
    // Copy only when the workspace lockfile changed since the last copy
    // (or the runner lockfile is missing), so a `cargo update` in the
    // workspace reaches the runner. An unchanged workspace lockfile leaves
    // the runner's own resolved lockfile untouched: once cargo has resolved
    // the runner package, that lockfile is authoritative and must not be
    // overwritten, otherwise --locked would always fail because the
    // workspace lockfile does not contain the runner package.
    let copied = std::fs::read_to_string(&hash_path).ok();
    if target.exists() && copied.as_deref() == Some(digest.as_str()) {
        return Ok(());
    }
    std::fs::write(&target, &bytes).map_err(|error| {
        build_error(format!(
            "cannot copy workspace lockfile {} to {}: {error}",
            source.display(),
            target.display()
        ))
    })?;
    std::fs::write(&hash_path, &digest).map_err(|error| {
        build_error(format!(
            "cannot write the workspace lockfile hash {}: {error}",
            hash_path.display()
        ))
    })?;
    Ok(())
}

fn runner_manifest(setup: &RunnerSetup) -> Result<String, Error> {
    let mut root = toml::Table::new();
    let mut package = toml::Table::new();
    package.insert(
        "name".to_string(),
        toml::Value::String(RUNNER_NAME.to_string()),
    );
    package.insert(
        "version".to_string(),
        toml::Value::String("0.0.0".to_string()),
    );
    package.insert(
        "edition".to_string(),
        toml::Value::String("2024".to_string()),
    );
    package.insert("publish".to_string(), toml::Value::Boolean(false));
    root.insert("package".to_string(), toml::Value::Table(package));
    root.insert(
        "workspace".to_string(),
        toml::Value::Table(toml::Table::new()),
    );
    let mut bin = toml::Table::new();
    bin.insert(
        "name".to_string(),
        toml::Value::String(runner_binary_name(&setup.root)),
    );
    bin.insert(
        "path".to_string(),
        toml::Value::String("src/main.rs".to_string()),
    );
    root.insert(
        "bin".to_string(),
        toml::Value::Array(vec![toml::Value::Table(bin)]),
    );
    let mut dependencies = toml::Table::new();
    let mut user_dependency = toml::Table::new();
    user_dependency.insert(
        "path".to_string(),
        toml::Value::String(path_string(&setup.root)),
    );
    dependencies.insert(
        setup.crate_name.clone(),
        toml::Value::Table(user_dependency),
    );
    dependencies.insert("rui".to_string(), setup.rui_dependency.clone());
    root.insert("dependencies".to_string(), toml::Value::Table(dependencies));
    if let Some(patches) = &setup.patches {
        root.insert("patch".to_string(), patches.clone());
    }
    toml::to_string(&toml::Value::Table(root)).map_err(|error| {
        build_error(format!(
            "cannot serialize generated story runner manifest: {error}"
        ))
    })
}

struct ProjectMetadata {
    workspace_root: PathBuf,
    target_directory: PathBuf,
}

fn load_metadata(project_root: &Path) -> Result<ProjectMetadata, Error> {
    let output = Command::new(cargo_program())
        .arg("metadata")
        .arg("--no-deps")
        .arg("--format-version")
        .arg("1")
        .current_dir(project_root)
        .output()
        .map_err(|error| {
            build_error(format!(
                "cannot run cargo metadata in {}: {error}; check that cargo is on PATH",
                project_root.display()
            ))
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let detail = if stderr.trim().is_empty() {
            stdout.to_string()
        } else {
            stderr.to_string()
        };
        return Err(build_error(format!(
            "cargo metadata failed in {}: {}",
            project_root.display(),
            excerpt(&detail, 2000)
        )));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json = Json::parse(&stdout)
        .map_err(|error| build_error(format!("cargo metadata returned invalid JSON: {error}")))?;
    let read_path = |field: &str| -> Result<PathBuf, Error> {
        let raw = json
            .get(field)
            .and_then(Json::as_str)
            .ok_or_else(|| build_error(format!("cargo metadata is missing `{field}`")))?;
        let path = PathBuf::from(raw);
        Ok(if path.is_absolute() {
            path
        } else {
            project_root.join(path)
        })
    };
    let workspace_root = read_path("workspace_root")?;
    let target_directory = read_path("target_directory")?;
    Ok(ProjectMetadata {
        workspace_root,
        target_directory,
    })
}

fn runner_folder_name(package_name: &str, project_root: &Path) -> String {
    let sanitized: String = package_name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    let base = if sanitized.is_empty() {
        String::from("project")
    } else {
        sanitized
    };
    format!("{base}-{}", project_digest(project_root))
}

/// Returns the name of the runner binary of a project.
///
/// Cargo puts the binaries of all projects that share a target directory into
/// one folder. With one name for all, a second run could replace the binary
/// between the build and the start of the first and answer with its stories.
fn runner_binary_name(project_root: &Path) -> String {
    format!("{RUNNER_NAME}-{}", project_digest(project_root))
}

fn project_digest(project_root: &Path) -> String {
    let mut digest = crate::hash::sha256_hex(path_string(project_root).as_bytes());
    digest.truncate(12);
    digest
}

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

fn run_cargo_build(
    manifest_path: &Path,
    project_root: &Path,
    binary_name: &str,
    locked: bool,
    offline: bool,
) -> Result<String, Error> {
    let mut command = Command::new(cargo_program());
    command
        .arg("build")
        .arg("--manifest-path")
        .arg(manifest_path)
        .arg("--bin")
        .arg(binary_name)
        .arg("--message-format=json-render-diagnostics");
    if locked {
        command.arg("--locked");
    }
    if offline {
        command.arg("--offline");
    }
    let mut child = command
        .current_dir(project_root)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            build_error(format!(
                "cannot run cargo to build the story runner: {error}; check that cargo is on PATH"
            ))
        })?;
    let stdout_pipe = child.stdout.take().ok_or_else(|| {
        build_error("cannot capture cargo stdout while building the story runner")
    })?;
    let stderr_pipe = child.stderr.take().ok_or_else(|| {
        build_error("cannot capture cargo stderr while building the story runner")
    })?;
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
                let mut handle = std::io::stderr().lock();
                let _ = handle.write_all(&chunk[..read]);
                let _ = handle.flush();
            }
            push_tail(
                &mut tail,
                &String::from_utf8_lossy(&chunk[..read]),
                STDERR_TAIL_LIMIT,
            );
        }
        Ok(tail)
    });
    let status = child.wait().map_err(|error| {
        build_error(format!(
            "waiting for cargo while building the story runner failed: {error}"
        ))
    })?;
    let stdout = stdout_thread
        .join()
        .map_err(|_| build_error("cargo stdout reader thread panicked"))?
        .map_err(|error| build_error(format!("reading cargo stdout failed: {error}")))?;
    let stderr_tail = stderr_thread
        .join()
        .map_err(|_| build_error("cargo stderr reader thread panicked"))?
        .map_err(|error| build_error(format!("reading cargo stderr failed: {error}")))?;
    let stdout = String::from_utf8_lossy(&stdout).into_owned();
    if !status.success() {
        let diagnostics = rendered_diagnostics(&stdout);
        let mut detail = diagnostics;
        if !stderr_tail.trim().is_empty() {
            if !detail.is_empty() && !detail.ends_with('\n') {
                detail.push('\n');
            }
            detail.push_str(&stderr_tail);
        }
        if detail.trim().is_empty() {
            detail = stdout;
        }
        if crate::project::is_network_error(&detail) {
            return Err(Error::new(
                codes::NETWORK_UNAVAILABLE,
                format!(
                    "building the story runner failed because the network was unreachable while fetching dependencies ({status}):\n{}; check the network/VPN/proxy, use --offline with a warm cache, or vendor the sources",
                    excerpt(&detail, 4000)
                ),
            ));
        }
        return Err(build_error(format!(
            "building the story runner failed ({status}):\n{}",
            excerpt(&detail, 4000)
        )));
    }
    Ok(stdout)
}

pub(super) struct BuiltRunner {
    root: PathBuf,
    runner_dir: PathBuf,
    target_directory: PathBuf,
    binary: PathBuf,
}

pub(super) fn build_runner(
    project_root: &Path,
    locked: bool,
    offline: bool,
) -> Result<BuiltRunner, Error> {
    let project_root = crate::paths::canonicalize(project_root).map_err(|error| {
        build_error(format!(
            "cannot resolve project root {}: {error}",
            project_root.display()
        ))
    })?;
    let manifest_path = project_root.join("Cargo.toml");
    let manifest = parse_manifest(&manifest_path)?;
    if manifest.package.is_none() {
        return Err(build_error(format!(
            "{} has no [package] section; run cargo rui screenshot from a library package root",
            manifest_path.display()
        )));
    }
    if manifest.lib.is_none() && !project_root.join("src/lib.rs").is_file() {
        return Err(build_error(format!(
            "{} has no library target (src/lib.rs or [lib]); stories must live in a library crate",
            manifest_path.display()
        )));
    }
    let metadata = load_metadata(&project_root)?;
    let workspace_root = crate::paths::canonicalize(&metadata.workspace_root)
        .unwrap_or(metadata.workspace_root.clone());
    let workspace_manifest = if workspace_root.join("Cargo.toml").is_file() {
        Some(parse_toml_value(
            &workspace_root.join("Cargo.toml"),
            "workspace manifest",
        )?)
    } else {
        None
    };
    let setup = runner_setup(
        &project_root,
        &manifest,
        &workspace_root,
        workspace_manifest.as_ref(),
    )?;
    let runner_dir = metadata
        .target_directory
        .join("rui-runner")
        .join(runner_folder_name(&setup.crate_name, &project_root));
    let manifest_path = runner_dir.join("Cargo.toml");
    let source_path = runner_dir.join("src").join("main.rs");
    let manifest_text = runner_manifest(&setup)?;
    write_if_changed(&manifest_path, &manifest_text)?;
    let source = RUNNER_SOURCE.replace("__RUI_USER_CRATE__", &setup.crate_ident);
    write_if_changed(&source_path, &source)?;
    copy_lockfile(&setup.workspace_root, &runner_dir)?;

    let binary_name = runner_binary_name(&project_root);
    let stdout = run_cargo_build(&manifest_path, &project_root, &binary_name, locked, offline)?;
    let mut binary = None;
    for line in stdout.lines() {
        let Ok(value) = Json::parse(line) else {
            continue;
        };
        if value.get("reason").and_then(Json::as_str) != Some("compiler-artifact") {
            continue;
        }
        let Some(executable) = value.get("executable").and_then(Json::as_str) else {
            continue;
        };
        let is_target = value
            .get("target")
            .and_then(|target| target.get("name"))
            .and_then(Json::as_str)
            == Some(binary_name.as_str());
        if is_target {
            binary = Some(PathBuf::from(executable));
        }
    }
    let Some(binary) = binary else {
        return Err(run_error(
            "cargo built the story runner but did not report its executable path; check Cargo.toml [[bin]] settings",
        ));
    };
    Ok(BuiltRunner {
        root: project_root,
        runner_dir,
        target_directory: metadata.target_directory,
        binary,
    })
}

struct WorkDir {
    path: PathBuf,
}

impl WorkDir {
    fn create(runner_dir: &Path) -> Result<Self, Error> {
        let id = RUN_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = runner_dir.join(format!("work-{}-{id}", std::process::id()));
        if path.exists() {
            let _ = std::fs::remove_dir_all(&path);
        }
        std::fs::create_dir_all(&path).map_err(|error| {
            run_error(format!(
                "cannot create story runner work directory {}: {error}",
                path.display()
            ))
        })?;
        Ok(Self { path })
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub(super) struct RawStory {
    pub(super) name: String,
    pub(super) id: String,
    pub(super) source_file: String,
    pub(super) component: String,
}

pub(super) struct RawRenderResult {
    pub(super) id: String,
    pub(super) status: String,
    pub(super) kind: Option<String>,
    pub(super) message: Option<String>,
    pub(super) width: Option<u32>,
    pub(super) height: Option<u32>,
    pub(super) png: Option<Vec<u8>>,
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn write_work_file(path: &Path, content: &str) -> Result<(), Error> {
    std::fs::write(path, content).map_err(|error| {
        run_error(format!(
            "cannot write story runner request {}: {error}",
            path.display()
        ))
    })
}

struct AttemptOutcome {
    status: Option<ExitStatus>,
    timed_out: bool,
    stderr_tail: String,
}

struct PartialState {
    current: Option<String>,
}

fn partial_state(result_path: &Path) -> Option<PartialState> {
    let text = std::fs::read_to_string(result_path).ok()?;
    let json = Json::parse(&text).ok()?;
    json.get("results").and_then(Json::as_array)?;
    let current = json
        .get("current")
        .and_then(Json::as_str)
        .map(str::to_string);
    Some(PartialState { current })
}

fn run_runner_attempt(
    runner: &BuiltRunner,
    request_path: &Path,
    result_path: &Path,
    timeout: Duration,
) -> Result<AttemptOutcome, Error> {
    let mut child = Command::new(&runner.binary)
        .arg(request_path)
        .current_dir(&runner.root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            run_error(format!(
                "cannot start story runner {}: {error}",
                runner.binary.display()
            ))
        })?;
    let stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| run_error("cannot capture story runner stderr"))?;
    let stderr_thread = std::thread::spawn(move || -> String {
        let mut reader = stderr_pipe;
        let mut tail = String::new();
        let mut chunk = [0_u8; 4096];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(read) => push_tail(
                    &mut tail,
                    &String::from_utf8_lossy(&chunk[..read]),
                    STDERR_TAIL_LIMIT,
                ),
            }
        }
        tail
    });
    let mut current: Option<String> = None;
    let mut current_started: Option<Instant> = None;
    let mut status: Option<ExitStatus> = None;
    let mut timed_out = false;
    loop {
        if let Some(state) = partial_state(result_path)
            && state.current != current
        {
            current = state.current;
            current_started = current.as_ref().map(|_| Instant::now());
        }
        match child.try_wait() {
            Ok(Some(finished)) => {
                status = Some(finished);
                break;
            }
            Ok(None) => {}
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(run_error(format!(
                    "waiting for story runner failed: {error}"
                )));
            }
        }
        if current.is_some() && current_started.is_some_and(|start| start.elapsed() >= timeout) {
            let _ = child.kill();
            let _ = child.wait();
            timed_out = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    let stderr_tail = stderr_thread.join().unwrap_or_default();
    Ok(AttemptOutcome {
        status,
        timed_out,
        stderr_tail,
    })
}

fn story_timeout() -> Duration {
    std::env::var(STORY_TIMEOUT_ENV)
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|millis| *millis > 0)
        .map(Duration::from_millis)
        .unwrap_or_else(|| Duration::from_millis(DEFAULT_STORY_TIMEOUT_MS))
}

struct PartialResults {
    items: Vec<RawRenderResult>,
    current: Option<String>,
}

fn parse_render_results(
    json: &Json,
    output_paths: &[PathBuf],
    require_all: bool,
) -> Result<PartialResults, Error> {
    if json.get("ok").and_then(Json::as_bool) != Some(true) {
        let message = json
            .get("message")
            .and_then(Json::as_str)
            .unwrap_or("story runner rejected the render request");
        return Err(run_error(format!("story runner render failed: {message}")));
    }
    let Some(items) = json.get("results").and_then(Json::as_array) else {
        return Err(run_error(
            "story runner result is missing the `results` array",
        ));
    };
    if require_all && items.len() != output_paths.len() {
        return Err(run_error(format!(
            "story runner returned {} results for {} requested stories",
            items.len(),
            output_paths.len()
        )));
    }
    let mut results = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let string = |field: &str| item.get(field).and_then(Json::as_str).map(str::to_string);
        let id = string("id")
            .ok_or_else(|| run_error("story runner render result is missing string field `id`"))?;
        let status = string("status").ok_or_else(|| {
            run_error("story runner render result is missing string field `status`")
        })?;
        let png = if status == "ok" {
            let path = output_paths.get(index).ok_or_else(|| {
                run_error("story runner returned more results than requested stories")
            })?;
            let bytes = std::fs::read(path).map_err(|error| {
                run_error(format!(
                    "story runner reported success but did not write {}: {error}",
                    path.display()
                ))
            })?;
            Some(bytes)
        } else {
            None
        };
        let number = |field: &str| -> Option<u32> {
            item.get(field)
                .and_then(Json::as_i64)
                .and_then(|value| u32::try_from(value).ok())
        };
        results.push(RawRenderResult {
            id,
            status,
            kind: string("kind"),
            message: string("message"),
            width: number("width"),
            height: number("height"),
            png,
        });
    }
    let current = json
        .get("current")
        .and_then(Json::as_str)
        .map(str::to_string);
    Ok(PartialResults {
        items: results,
        current,
    })
}

fn stderr_suffix(stderr: &str) -> String {
    let trimmed = stderr.trim();
    if trimmed.is_empty() {
        String::new()
    } else {
        format!(": {}", excerpt(trimmed, 600))
    }
}

impl BuiltRunner {
    pub(super) fn target_directory(&self) -> &Path {
        &self.target_directory
    }

    pub(super) fn list_stories(&self) -> Result<Vec<RawStory>, Error> {
        let work = WorkDir::create(&self.runner_dir)?;
        let result_path = work.path.join("result-list.json");
        let request_path = work.path.join("request-list.txt");
        let request = format!(
            "mode list\nresult {}\n",
            hex_encode(result_path.to_string_lossy().as_bytes())
        );
        write_work_file(&request_path, &request)?;
        let output = Command::new(&self.binary)
            .arg(&request_path)
            .current_dir(&self.root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .map_err(|error| {
                run_error(format!(
                    "cannot start story runner {}: {error}",
                    self.binary.display()
                ))
            })?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(run_error(format!(
                "story runner exited with {}: {}",
                output.status,
                excerpt(&stderr, 2000)
            )));
        }
        let text = std::fs::read_to_string(&result_path).map_err(|error| {
            run_error(format!(
                "story runner did not write its result file {}: {error}",
                result_path.display()
            ))
        })?;
        let json = Json::parse(&text).map_err(|error| {
            run_error(format!(
                "story runner wrote invalid JSON to {}: {error}",
                result_path.display()
            ))
        })?;
        if json.get("ok").and_then(Json::as_bool) != Some(true) {
            let message = json
                .get("message")
                .and_then(Json::as_str)
                .unwrap_or("story runner rejected the list request");
            return Err(run_error(format!("story runner list failed: {message}")));
        }
        let Some(items) = json.get("stories").and_then(Json::as_array) else {
            return Err(run_error(
                "story runner result is missing the `stories` array",
            ));
        };
        let mut stories = Vec::with_capacity(items.len());
        for item in items {
            let string = |field: &str| -> Result<String, Error> {
                item.get(field)
                    .and_then(Json::as_str)
                    .map(str::to_string)
                    .ok_or_else(|| {
                        run_error(format!(
                            "story runner story entry is missing string field `{field}`"
                        ))
                    })
            };
            stories.push(RawStory {
                name: string("name")?,
                id: string("id")?,
                source_file: string("source_file")?,
                component: string("component")?,
            });
        }
        Ok(stories)
    }

    pub(super) fn render(
        &self,
        ids: &[String],
        width: u32,
        height: u32,
        scale: f32,
        dark: bool,
    ) -> Result<Vec<RawRenderResult>, Error> {
        let work = WorkDir::create(&self.runner_dir)?;
        let timeout = story_timeout();
        let mut outcomes: Vec<Option<RawRenderResult>> = (0..ids.len()).map(|_| None).collect();
        let mut pending: Vec<usize> = (0..ids.len()).collect();
        let mut attempt = 0_usize;
        while !pending.is_empty() {
            attempt += 1;
            if attempt > ids.len() + 1 {
                return Err(run_error(
                    "story runner made no progress while recovering failed stories; retry after checking the stories",
                ));
            }
            let result_path = work.path.join(format!("result-render-{attempt}.json"));
            let request_path = work.path.join(format!("request-render-{attempt}.txt"));
            let mut output_paths = Vec::with_capacity(pending.len());
            for slot in 0..pending.len() {
                output_paths.push(work.path.join(format!("render-{attempt}-{slot}.png")));
            }
            let mut request = String::new();
            request.push_str("mode render\n");
            request.push_str(&format!(
                "width {width}\nheight {height}\nscale {scale}\ndark {}\n",
                u8::from(dark)
            ));
            request.push_str(&format!(
                "result {}\n",
                hex_encode(result_path.to_string_lossy().as_bytes())
            ));
            for (slot, &original) in pending.iter().enumerate() {
                request.push_str(&format!(
                    "story {} {}\n",
                    hex_encode(ids[original].as_bytes()),
                    hex_encode(output_paths[slot].to_string_lossy().as_bytes())
                ));
            }
            write_work_file(&request_path, &request)?;
            let attempt_outcome = run_runner_attempt(self, &request_path, &result_path, timeout)?;
            let result_json = std::fs::read_to_string(&result_path)
                .ok()
                .and_then(|text| Json::parse(&text).ok());
            let (completed, current_id) = match result_json.as_ref() {
                Some(json) => {
                    let parsed = parse_render_results(json, &output_paths, false)?;
                    (parsed.items, parsed.current)
                }
                None => (Vec::new(), None),
            };
            if completed.len() > pending.len() {
                return Err(run_error(format!(
                    "story runner returned {} results for {} requested stories",
                    completed.len(),
                    pending.len()
                )));
            }
            for (slot, item) in completed.iter().enumerate() {
                let expected_id = &ids[pending[slot]];
                if item.id != *expected_id {
                    return Err(run_error(format!(
                        "story runner answered for {} instead of {}; rebuild the project and retry",
                        item.id, expected_id
                    )));
                }
            }
            let completed_count = completed.len();
            for (slot, item) in completed.into_iter().enumerate() {
                outcomes[pending[slot]] = Some(item);
            }
            if completed_count == pending.len() {
                pending.clear();
                break;
            }
            let status_text = attempt_outcome
                .status
                .map(|status| status.to_string())
                .unwrap_or_else(|| String::from("no exit status"));
            let success = attempt_outcome
                .status
                .is_some_and(|status| status.success());
            if !attempt_outcome.timed_out && !success && result_json.is_none() {
                return Err(run_error(format!(
                    "story runner exited with {status_text} before writing results:{}",
                    stderr_suffix(&attempt_outcome.stderr_tail)
                )));
            }
            if !attempt_outcome.timed_out
                && !success
                && completed_count == 0
                && current_id.is_none()
            {
                return Err(run_error(format!(
                    "story runner exited with {status_text} before rendering stories:{}",
                    stderr_suffix(&attempt_outcome.stderr_tail)
                )));
            }
            if !attempt_outcome.timed_out && success && current_id.is_none() {
                return Err(run_error(format!(
                    "story runner exited with success without rendering story {}; no further progress is possible{}",
                    ids[pending[completed_count]],
                    stderr_suffix(&attempt_outcome.stderr_tail)
                )));
            }
            let culprit_slot = completed_count;
            let culprit_original = pending[culprit_slot];
            let culprit_id = &ids[culprit_original];
            let (kind, message) = if attempt_outcome.timed_out {
                (
                    "timeout",
                    format!(
                        "story did not finish within {} ms; check for an infinite loop or blocking call in the story ({STORY_TIMEOUT_ENV} overrides the limit)",
                        timeout.as_millis()
                    ),
                )
            } else if !success {
                let detail = stderr_suffix(&attempt_outcome.stderr_tail);
                if current_id.as_deref() == Some(culprit_id.as_str()) {
                    (
                        "aborted",
                        format!(
                            "story terminated the story runner process ({status_text}) while rendering this story{detail}"
                        ),
                    )
                } else {
                    (
                        "aborted",
                        format!(
                            "story runner exited with {status_text} before finishing this story{detail}"
                        ),
                    )
                }
            } else {
                (
                    "aborted",
                    format!(
                        "story exited the story runner process before finishing (status: success){}",
                        stderr_suffix(&attempt_outcome.stderr_tail)
                    ),
                )
            };
            outcomes[culprit_original] = Some(RawRenderResult {
                id: culprit_id.clone(),
                status: String::from("error"),
                kind: Some(String::from(kind)),
                message: Some(message),
                width: None,
                height: None,
                png: None,
            });
            pending = pending[completed_count + 1..].to_vec();
        }
        Ok(outcomes
            .into_iter()
            .map(|outcome| {
                outcome.expect("every story receives an outcome or a synthesized failure")
            })
            .collect())
    }
}

pub(super) fn list_raw_stories(project_root: &Path) -> Result<Vec<RawStory>, Error> {
    build_runner(project_root, false, false)?.list_stories()
}

pub(super) fn render_raw(
    project_root: &Path,
    ids: &[String],
    width: u32,
    height: u32,
    scale: f32,
    dark: bool,
) -> Result<Vec<RawRenderResult>, Error> {
    build_runner(project_root, false, false)?.render(ids, width, height, scale, dark)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(name: &str) -> Self {
            let unique = format!(
                "cargo-rui-runner-{name}-{}-{}",
                std::process::id(),
                RUN_COUNTER.fetch_add(1, Ordering::Relaxed)
            );
            let path = std::env::temp_dir().join(unique);
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create test dir");
            Self { path }
        }

        fn write(&self, relative: &str, content: &str) {
            let path = self.path.join(relative);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("create parent");
            std::fs::write(path, content).expect("write test file");
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn manifest_from(text: &str) -> CargoManifest {
        toml::from_str(text).expect("test manifest parses")
    }

    fn setup_with_manifest(
        project_dir: &Path,
        workspace_root: &Path,
        manifest_text: &str,
        workspace_text: Option<&str>,
    ) -> RunnerSetup {
        let manifest = manifest_from(manifest_text);
        let workspace: Option<toml::Value> =
            workspace_text.map(|text| toml::from_str(text).expect("workspace manifest parses"));
        runner_setup(project_dir, &manifest, workspace_root, workspace.as_ref())
            .expect("setup resolves")
    }

    fn generated_dependency(setup: &RunnerSetup) -> toml::Value {
        let text = runner_manifest(setup).expect("manifest serializes");
        let value: toml::Value = toml::from_str(&text).expect("generated manifest parses");
        value
            .get("dependencies")
            .and_then(|deps| deps.get("rui"))
            .cloned()
            .unwrap_or_else(|| panic!("missing rui dependency in:\n{text}"))
    }

    #[test]
    fn preserves_git_registry_package_and_feature_fields() {
        let root = TestDir::new("spec");
        let text = "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nname = \"probe\"\n[dependencies]\nrui = { git = \"https://example.invalid/rust-ui\", branch = \"main\", package = \"rui\", features = [\"theme\", \"inspect\"], default-features = false }\n";
        let setup = setup_with_manifest(&root.path, &root.path, text, None);
        let dep = generated_dependency(&setup);
        let table = dep.as_table().expect("table");
        assert_eq!(
            table.get("git").and_then(toml::Value::as_str),
            Some("https://example.invalid/rust-ui")
        );
        assert_eq!(
            table.get("branch").and_then(toml::Value::as_str),
            Some("main")
        );
        assert_eq!(
            table.get("package").and_then(toml::Value::as_str),
            Some("rui")
        );
        assert_eq!(
            table.get("default-features").and_then(toml::Value::as_bool),
            Some(false)
        );
        let features: Vec<&str> = table
            .get("features")
            .and_then(toml::Value::as_array)
            .expect("features")
            .iter()
            .filter_map(toml::Value::as_str)
            .collect();
        assert_eq!(features, ["theme", "inspect"]);

        let registry = "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nname = \"probe\"\n[dependencies]\nrui = { version = \"0.1\", registry = \"private\", tag = \"v0.1.0\" }\n";
        let setup = setup_with_manifest(&root.path, &root.path, registry, None);
        let dep = generated_dependency(&setup);
        let table = dep.as_table().expect("table");
        assert_eq!(
            table.get("registry").and_then(toml::Value::as_str),
            Some("private")
        );
        assert_eq!(
            table.get("tag").and_then(toml::Value::as_str),
            Some("v0.1.0")
        );
        assert_eq!(
            table.get("version").and_then(toml::Value::as_str),
            Some("0.1")
        );

        let rev = "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nname = \"probe\"\n[dependencies]\nrui = { git = \"https://example.invalid/rust-ui\", rev = \"abc123\" }\n";
        let setup = setup_with_manifest(&root.path, &root.path, rev, None);
        let dep = generated_dependency(&setup);
        assert_eq!(
            dep.as_table()
                .and_then(|table| table.get("rev"))
                .and_then(toml::Value::as_str),
            Some("abc123")
        );
    }

    #[test]
    fn absolutizes_relative_paths_and_keeps_other_fields() {
        let root = TestDir::new("path");
        let rui_dir = root.path.join("vendor").join("rui");
        std::fs::create_dir_all(&rui_dir).expect("create rui dir");
        std::fs::write(rui_dir.join("Cargo.toml"), "[package]\nname = \"rui\"\n")
            .expect("write rui manifest");
        let text = "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nname = \"probe\"\n[dependencies]\nrui = { path = \"vendor/rui\", version = \"0.1.0\", features = [\"x\"] }\n";
        let setup = setup_with_manifest(&root.path, &root.path, text, None);
        let dep = generated_dependency(&setup);
        let table = dep.as_table().expect("table");
        let path = table
            .get("path")
            .and_then(toml::Value::as_str)
            .expect("path");
        assert!(Path::new(path).is_absolute(), "{path}");
        assert_eq!(
            Path::new(path),
            crate::paths::canonicalize(&rui_dir).expect("canonical rui dir")
        );
        assert_eq!(
            table.get("version").and_then(toml::Value::as_str),
            Some("0.1.0")
        );
        assert_eq!(
            table
                .get("features")
                .and_then(toml::Value::as_array)
                .map(Vec::len),
            Some(1)
        );
    }

    #[test]
    fn inherits_workspace_dependency_and_merges_member_features() {
        let root = TestDir::new("workspace");
        let member = root.path.join("crates").join("app");
        let rui_dir = root.path.join("crates").join("rui");
        std::fs::create_dir_all(&member).expect("create member");
        std::fs::create_dir_all(&rui_dir).expect("create rui crate");
        std::fs::write(rui_dir.join("Cargo.toml"), "[package]\nname = \"rui\"\n")
            .expect("write rui manifest");
        let workspace = "[workspace]\nmembers = [\"crates/app\"]\n[workspace.dependencies]\nrui = { path = \"crates/rui\", version = \"0.1.0\", features = [\"theme\"], default-features = false }\n";
        let member_text = "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nname = \"probe\"\n[dependencies]\nrui = { workspace = true, features = [\"inspect\", \"theme\"], optional = true }\n";
        let setup = setup_with_manifest(&member, &root.path, member_text, Some(workspace));
        let dep = generated_dependency(&setup);
        let table = dep.as_table().expect("table");
        assert!(!table.contains_key("workspace"));
        assert!(!table.contains_key("optional"));
        assert_eq!(
            table.get("default-features").and_then(toml::Value::as_bool),
            Some(false)
        );
        let features: Vec<&str> = table
            .get("features")
            .and_then(toml::Value::as_array)
            .expect("features")
            .iter()
            .filter_map(toml::Value::as_str)
            .collect();
        assert_eq!(features, ["theme", "inspect"]);
        let path = table
            .get("path")
            .and_then(toml::Value::as_str)
            .expect("path");
        assert_eq!(
            Path::new(path),
            crate::paths::canonicalize(&rui_dir).expect("canonical rui dir")
        );
    }

    #[test]
    fn copies_workspace_patches_and_lockfile_into_runner() {
        let root = TestDir::new("patches");
        let vendor = root.path.join("vendor").join("foo");
        std::fs::create_dir_all(&vendor).expect("create vendor");
        let workspace = "[workspace]\nmembers = []\n[patch.crates-io]\nfoo = { path = \"vendor/foo\", version = \"1.2.3\" }\n";
        let root_manifest: toml::Value =
            toml::from_str(workspace).expect("workspace manifest parses");
        let patches = workspace_patches(&root.path, Some(&root_manifest))
            .expect("patches resolve")
            .expect("patches exist");
        let patch_path = patches
            .get("crates-io")
            .and_then(|source| source.get("foo"))
            .and_then(|dep| dep.get("path"))
            .and_then(toml::Value::as_str)
            .expect("patch path");
        assert_eq!(
            Path::new(patch_path),
            crate::paths::canonicalize(&vendor).expect("canonical vendor")
        );
        root.write("Cargo.lock", "version = 4\n");
        let runner_dir = root.path.join("runner");
        std::fs::create_dir_all(&runner_dir).expect("create runner dir");
        copy_lockfile(&root.path, &runner_dir).expect("copy lockfile");
        assert_eq!(
            std::fs::read_to_string(runner_dir.join("Cargo.lock")).expect("runner lockfile"),
            "version = 4\n"
        );

        let manifest_text = "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nname = \"probe\"\n[dependencies]\nrui = \"0.1\"\n";
        let manifest = manifest_from(manifest_text);
        let setup = runner_setup(&root.path, &manifest, &root.path, Some(&root_manifest))
            .expect("setup resolves");
        let generated = runner_manifest(&setup).expect("manifest serializes");
        let parsed: toml::Value = toml::from_str(&generated).expect("generated manifest parses");
        assert!(parsed.get("workspace").is_some(), "{generated}");
        assert!(
            parsed
                .get("patch")
                .and_then(|patch| patch.get("crates-io"))
                .and_then(|source| source.get("foo"))
                .is_some(),
            "{generated}"
        );
        assert_eq!(
            parsed
                .get("dependencies")
                .and_then(|deps| deps.get("rui"))
                .and_then(|dep| dep.get("version"))
                .and_then(toml::Value::as_str),
            Some("0.1"),
            "{generated}"
        );
    }

    #[test]
    fn lockfile_is_copied_again_when_the_workspace_lock_changes() {
        let root = TestDir::new("lockrefresh");
        root.write("Cargo.lock", "version = 4\n");
        let runner_dir = root.path.join("runner");
        std::fs::create_dir_all(&runner_dir).expect("create runner dir");

        copy_lockfile(&root.path, &runner_dir).expect("first copy");
        assert_eq!(
            std::fs::read_to_string(runner_dir.join("Cargo.lock")).expect("runner lockfile"),
            "version = 4\n"
        );

        // Cargo resolved the runner package into its own lockfile; an
        // unchanged workspace lockfile must not overwrite it.
        root.write("runner/Cargo.lock", "version = 4\nrunner\n");
        copy_lockfile(&root.path, &runner_dir).expect("second copy");
        assert_eq!(
            std::fs::read_to_string(runner_dir.join("Cargo.lock")).expect("runner lockfile"),
            "version = 4\nrunner\n",
            "an unchanged workspace lockfile leaves the resolved runner lockfile alone"
        );

        // After `cargo update` in the workspace the new lockfile is copied
        // again, so screenshots pick up the new dependency versions.
        root.write("Cargo.lock", "version = 4\nupdated = true\n");
        copy_lockfile(&root.path, &runner_dir).expect("third copy");
        assert_eq!(
            std::fs::read_to_string(runner_dir.join("Cargo.lock")).expect("runner lockfile"),
            "version = 4\nupdated = true\n"
        );

        // And once copied, the new state is stable again.
        root.write("runner/Cargo.lock", "version = 4\nupdated = true\nrunner\n");
        copy_lockfile(&root.path, &runner_dir).expect("fourth copy");
        assert_eq!(
            std::fs::read_to_string(runner_dir.join("Cargo.lock")).expect("runner lockfile"),
            "version = 4\nupdated = true\nrunner\n"
        );
    }

    #[test]
    fn runner_folders_are_unique_per_project() {
        let left = runner_folder_name("app", Path::new("/tmp/project-a"));
        let right = runner_folder_name("app", Path::new("/tmp/project-b"));
        assert_ne!(left, right);
        assert!(left.starts_with("app-"));
        assert!(!left.contains('/'));
    }

    #[test]
    fn runner_binaries_are_unique_per_project() {
        // They share one folder of the target directory.
        let left = runner_binary_name(Path::new("/tmp/project-a"));
        let right = runner_binary_name(Path::new("/tmp/project-b"));
        assert_ne!(left, right);
        assert!(left.starts_with("rui-screenshot-runner-"));
    }

    #[test]
    fn request_hex_encoding_roundtrips_arbitrary_text() {
        let sample = "src/ui/button.rs:4:8 and a path with spaces π";
        let encoded = hex_encode(sample.as_bytes());
        assert!(encoded.chars().all(|ch| ch.is_ascii_hexdigit()));
        let decoded: Vec<u8> = (0..encoded.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&encoded[index..index + 2], 16).expect("hex"))
            .collect();
        assert_eq!(String::from_utf8(decoded).expect("utf8"), sample);
    }
}
