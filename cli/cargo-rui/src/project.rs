//! Project state: `rui.toml`, `.rui/lock.json`, originals, and file plans.
//!
//! `cargo rui add` copies registry files into the project and records what it
//! did in `.rui/lock.json`; the unmodified registry content is stored under
//! `.rui/original/` so `diff` and `update` can three-way merge. All writes go
//! through [`write_atomic`] (temporary file + rename).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Deserialize;

use crate::error::{Error, codes};
use crate::json::Json;
use crate::paths;
use crate::registry::CrateDep;
use crate::toml_edit::{self, Insert};

/// Directory inside the project that holds CLI state.
pub(crate) const STATE_DIR: &str = ".rui";

/// The `mod.rs` template `init` writes into the component directory and
/// `add` extends with `pub mod` lines for every copied file.
pub(crate) const UI_MOD_TEMPLATE: &str = "//! Components copied into this project by `cargo rui add`.\n//!\n//! `cargo rui add <name>` appends a `pub mod <name>;` line for every copied\n//! file, so the components compile as part of the project.\n";

/// A loaded rust-ui project.
#[derive(Clone, Debug)]
pub(crate) struct Project {
    /// Project root directory.
    pub(crate) root: PathBuf,
    /// UI directory from `rui.toml` (`[ui] dir`).
    pub(crate) ui_dir: String,
    /// Configured registry namespaces from `rui.toml`.
    pub(crate) registries: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct RuiManifest {
    project: ProjectSection,
    #[serde(default)]
    ui: UiSection,
    #[serde(default)]
    registries: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct ProjectSection {
    name: String,
}

#[derive(Debug, Deserialize)]
struct UiSection {
    #[serde(default = "default_ui_dir")]
    dir: String,
}

impl Default for UiSection {
    fn default() -> Self {
        Self {
            dir: default_ui_dir(),
        }
    }
}

fn default_ui_dir() -> String {
    "src/ui".to_string()
}

/// Loads the project at `root`; fails with RUI0001 when `rui.toml` is
/// missing or invalid.
pub(crate) fn load_project(root: &Path) -> Result<Project, Error> {
    let manifest_path = root.join("rui.toml");
    let text = std::fs::read_to_string(&manifest_path).map_err(|_| {
        Error::new(
            codes::NOT_INITIALIZED,
            format!(
                "no rui.toml in {}; run `cargo rui init` first",
                root.display()
            ),
        )
    })?;
    let manifest: RuiManifest = toml::from_str(&text).map_err(|error| {
        Error::new(
            codes::NOT_INITIALIZED,
            format!("{} is invalid: {error}", manifest_path.display()),
        )
    })?;
    if manifest.project.name.is_empty() {
        return Err(Error::new(
            codes::NOT_INITIALIZED,
            format!("{} has an empty [project] name", manifest_path.display()),
        ));
    }
    Ok(Project {
        root: root.to_path_buf(),
        ui_dir: manifest.ui.dir,
        registries: manifest.registries,
    })
}

/// One file recorded in the lock file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LockedFile {
    /// Project-relative target path.
    pub(crate) target: String,
    /// SHA-256 hex of the registry content when it was copied.
    pub(crate) sha256: String,
}

/// One item recorded in the lock file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LockEntry {
    /// Item name.
    pub(crate) name: String,
    /// Item version when copied.
    pub(crate) version: String,
    /// The reference as passed to `add` (re-resolved by `diff`/`update`).
    pub(crate) source: String,
    /// Copied files with their content hashes.
    pub(crate) files: Vec<LockedFile>,
    /// Cargo dependencies that were added, as `name@version`.
    pub(crate) crates: Vec<String>,
    /// Light tokens that were added.
    pub(crate) tokens_light: Vec<String>,
    /// Dark tokens that were added.
    pub(crate) tokens_dark: Vec<String>,
}

/// The `.rui/lock.json` state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Lock {
    /// Items by name.
    pub(crate) items: BTreeMap<String, LockEntry>,
}

/// Loads `.rui/lock.json`; a missing file means an empty lock.
pub(crate) fn load_lock(root: &Path) -> Result<Lock, Error> {
    let path = root.join(STATE_DIR).join("lock.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Lock::default()),
        Err(error) => {
            return Err(Error::new(
                codes::IO_FAILED,
                format!("cannot read {}: {error}", path.display()),
            ));
        }
    };
    parse_lock(&text)
}

/// Parses lock file JSON.
pub(crate) fn parse_lock(text: &str) -> Result<Lock, Error> {
    let invalid = |message: String| {
        Error::new(
            codes::INVALID_INDEX,
            format!("invalid lock file: {message}"),
        )
    };
    let json = Json::parse(text).map_err(&invalid)?;
    if json.get("schema").and_then(Json::as_i64) != Some(1) {
        return Err(invalid("missing `\"schema\": 1`".to_string()));
    }
    let mut lock = Lock::default();
    let Some(items) = json.get("items").and_then(Json::as_object) else {
        return Ok(lock);
    };
    for (name, entry) in items {
        let string = |field: &str| -> Result<String, Error> {
            entry
                .get(field)
                .and_then(Json::as_str)
                .map(str::to_string)
                .ok_or_else(|| invalid(format!("item `{name}`: missing `{field}`")))
        };
        let string_list = |field: &str| -> Vec<String> {
            entry
                .get(field)
                .and_then(Json::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default()
        };
        let files = entry
            .get("files")
            .and_then(Json::as_array)
            .map(|files| {
                files
                    .iter()
                    .filter_map(|file| {
                        Some(LockedFile {
                            target: file.get("target")?.as_str()?.to_string(),
                            sha256: file.get("sha256")?.as_str()?.to_string(),
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let tokens = entry.get("tokens");
        let token_list = |mode: &str| -> Vec<String> {
            tokens
                .and_then(|tokens| tokens.get(mode))
                .and_then(Json::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default()
        };
        lock.items.insert(
            name.clone(),
            LockEntry {
                name: name.clone(),
                version: string("version")?,
                source: string("source")?,
                files,
                crates: string_list("crates"),
                tokens_light: token_list("light"),
                tokens_dark: token_list("dark"),
            },
        );
    }
    Ok(lock)
}

/// Serializes the lock file.
pub(crate) fn lock_to_json(lock: &Lock) -> Json {
    let items = lock
        .items
        .values()
        .map(|entry| {
            let files = entry
                .files
                .iter()
                .map(|file| {
                    Json::object(vec![
                        ("target".to_string(), Json::string(&file.target)),
                        ("sha256".to_string(), Json::string(&file.sha256)),
                    ])
                })
                .collect();
            (
                entry.name.clone(),
                Json::object(vec![
                    ("version".to_string(), Json::string(&entry.version)),
                    ("source".to_string(), Json::string(&entry.source)),
                    ("files".to_string(), Json::array(files)),
                    (
                        "crates".to_string(),
                        Json::array(entry.crates.iter().map(Json::string).collect()),
                    ),
                    (
                        "tokens".to_string(),
                        Json::object(vec![
                            (
                                "light".to_string(),
                                Json::array(entry.tokens_light.iter().map(Json::string).collect()),
                            ),
                            (
                                "dark".to_string(),
                                Json::array(entry.tokens_dark.iter().map(Json::string).collect()),
                            ),
                        ]),
                    ),
                ]),
            )
        })
        .collect();
    Json::object(vec![
        ("schema".to_string(), Json::from(1_u64)),
        ("items".to_string(), Json::object(items)),
    ])
}

/// Serializes the lock file as it should appear on disk.
pub(crate) fn lock_text(lock: &Lock) -> String {
    format!("{}\n", lock_to_json(lock))
}

/// Path of `.rui/lock.json`.
pub(crate) fn lock_path(root: &Path) -> PathBuf {
    root.join(STATE_DIR).join("lock.json")
}

/// Path of the stored original of a locked file.
pub(crate) fn original_path(root: &Path, name: &str, target: &str) -> PathBuf {
    root.join(STATE_DIR)
        .join("original")
        .join(name)
        .join(target)
}

/// Resolves a registry target to a project-relative path inside the
/// configured component directory (`[ui] dir` in `rui.toml`).
///
/// The target is relative to the component directory; a leading `src/ui/`
/// (the default location) is stripped first. The result is validated
/// (RUI0042 on absolute paths, `..`, or separators) and confined twice: no
/// symlink may lead outside the project, and no symlink inside the
/// component directory may lead outside it. Returns the project-relative
/// target with forward slashes.
pub(crate) fn component_target(project: &Project, raw: &str) -> Result<String, Error> {
    let stripped = raw.strip_prefix("src/ui/").unwrap_or(raw);
    let relative = paths::validate_relative(stripped)?;
    let ui_dir = paths::validate_relative(&project.ui_dir)?;
    let final_rel = ui_dir.join(&relative);
    paths::ensure_within_root(&project.root, &final_rel)?;
    paths::ensure_within_dir(&project.root, &ui_dir, &relative)?;
    Ok(slash_path(&final_rel))
}

/// Renders a path with forward slashes for lock files and headers.
pub(crate) fn slash_path(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Planned theme token changes for one `add`/`update` run.
#[derive(Clone, Debug, Default)]
pub(crate) struct TokenPlan {
    /// `(name, value)` lines to add to `[color]`.
    pub(crate) light: Vec<(String, String)>,
    /// `(name, value)` lines to add to `[color.dark]`.
    pub(crate) dark: Vec<(String, String)>,
    /// Tokens that already existed and were left untouched.
    pub(crate) kept: Vec<String>,
}

/// Validates registry tokens and plans the theme.toml additions.
///
/// Every value must parse as a color (RUI0011 otherwise). A dark token
/// needs a light value, either from the same item or already present in
/// `theme.toml`, because `[color.dark]` entries require one.
pub(crate) fn plan_tokens(
    theme_text: &str,
    light: &BTreeMap<String, String>,
    dark: &BTreeMap<String, String>,
    plan: &mut TokenPlan,
) -> Result<(), Error> {
    let existing_light = toml_edit::list_keys(theme_text, "color")?;
    let existing_dark = toml_edit::list_keys(theme_text, "color.dark")?;
    for (name, value) in light {
        validate_color(name, value)?;
        if existing_light.contains(name) || plan.light.iter().any(|(key, _)| key == name) {
            plan.kept.push(name.clone());
        } else {
            plan.light.push((name.clone(), value.clone()));
        }
    }
    for (name, value) in dark {
        validate_color(name, value)?;
        let has_light = existing_light.contains(name)
            || plan.light.iter().any(|(key, _)| key == name)
            || light.contains_key(name);
        if !has_light {
            return Err(Error::new(
                codes::INVALID_TOKEN,
                format!(
                    "token `{name}` has a dark value but no light value; add a light token first"
                ),
            ));
        }
        if existing_dark.contains(name) || plan.dark.iter().any(|(key, _)| key == name) {
            plan.kept.push(format!("{name} (dark)"));
        } else {
            plan.dark.push((name.clone(), value.clone()));
        }
    }
    Ok(())
}

fn validate_color(name: &str, value: &str) -> Result<(), Error> {
    rui_style::Rgba::parse(value).map_err(|error| {
        Error::new(
            codes::INVALID_TOKEN,
            format!("token `{name}` has an invalid color `{value}`: {error}"),
        )
    })?;
    Ok(())
}

/// Applies a token plan to theme.toml text, preserving comments and
/// formatting. Returns the new text.
pub(crate) fn apply_tokens(theme_text: &str, plan: &TokenPlan) -> Result<String, Error> {
    let mut text = theme_text.to_string();
    for (name, value) in &plan.light {
        let (updated, _) = toml_edit::insert_value(&text, "color", name, &toml_edit::quote(value))?;
        text = updated;
    }
    for (name, value) in &plan.dark {
        let (updated, _) =
            toml_edit::insert_value(&text, "color.dark", name, &toml_edit::quote(value))?;
        text = updated;
    }
    Ok(text)
}

/// Planned Cargo.toml dependency changes.
#[derive(Clone, Debug, Default)]
pub(crate) struct CratePlan {
    /// `(name, version_requirement)` lines to add to `[dependencies]`.
    pub(crate) add: Vec<(String, String)>,
    /// Dependencies that already existed.
    pub(crate) kept: Vec<String>,
}

/// Facade features a registry item may request. The list is fixed because
/// the feature names are part of the `rui` facade contract; anything else
/// fails with RUI0013.
pub(crate) const ALLOWED_FEATURES: &[&str] = &["icons", "code", "code-all", "markdown"];

/// Validates one requested facade feature against [`ALLOWED_FEATURES`].
pub(crate) fn validate_feature(feature: &str, context: &str) -> Result<(), Error> {
    if ALLOWED_FEATURES.contains(&feature) {
        return Ok(());
    }
    Err(Error::new(
        codes::DEPENDENCY_REFUSED,
        format!(
            "{context}: requested facade feature `{feature}`; only the rui facade features ({}) are allowed — use an item that needs only these features",
            ALLOWED_FEATURES.join(", ")
        ),
    ))
}

/// Workspace crates a registry item may request. The list is fixed because
/// the crates are unpublished: a `rui-*` prefix alone would let anyone
/// squat an arbitrary name on crates.io. Anything else fails with RUI0013.
const ALLOWED_CRATES: &[&str] = &[
    "rui",
    "rui-core",
    "rui-style",
    "rui-macros",
    "rui-layout",
    "rui-text",
    "rui-render",
    "rui-platform",
    "rui-primitives",
    "rui-inspect",
    "rui-test",
];

/// Validates requested crates against the dependency policy and plans the
/// Cargo.toml additions.
///
/// Only the fixed list of rui workspace crates is added automatically; any
/// other crate fails with RUI0013 because registry content is untrusted.
pub(crate) fn plan_crates(
    cargo_text: &str,
    crates: &[CrateDep],
    plan: &mut CratePlan,
) -> Result<(), Error> {
    let existing = toml_edit::list_keys(cargo_text, "dependencies")?;
    for dep in crates {
        if !ALLOWED_CRATES.contains(&dep.name.as_str()) {
            return Err(Error::new(
                codes::DEPENDENCY_REFUSED,
                format!(
                    "registry requested crate `{}`; only the rui workspace crates ({}) are added automatically — add other crates to Cargo.toml yourself",
                    dep.name,
                    ALLOWED_CRATES.join(", ")
                ),
            ));
        }
        if existing.contains(&dep.name) || plan.add.iter().any(|(name, _)| name == &dep.name) {
            plan.kept.push(dep.name.clone());
            continue;
        }
        let version = dep.version.clone().unwrap_or_else(|| "*".to_string());
        plan.add.push((dep.name.clone(), version));
    }
    Ok(())
}

/// Applies a crate plan to Cargo.toml text. Returns the new text.
pub(crate) fn apply_crates(cargo_text: &str, plan: &CratePlan) -> Result<String, Error> {
    let mut text = cargo_text.to_string();
    for (name, version) in &plan.add {
        let (updated, outcome) =
            toml_edit::insert_value(&text, "dependencies", name, &toml_edit::quote(version))?;
        if outcome == Insert::Added {
            text = updated;
        }
    }
    Ok(text)
}

/// Planned facade feature changes for the `rui` dependency.
#[derive(Clone, Debug, Default)]
pub(crate) struct FeaturePlan {
    /// Features to add to the existing `rui` dependency in Cargo.toml.
    pub(crate) add: Vec<String>,
    /// Requested features already enabled on the `rui` dependency.
    pub(crate) kept: Vec<String>,
    /// Requested features that could not be written because the dependency
    /// form is not safely editable.
    pub(crate) manual: Vec<String>,
    /// Exact Cargo.toml line for the manual features, when there are any.
    pub(crate) manual_line: Option<String>,
}

/// Validates requested facade features and plans the `rui` dependency edit.
///
/// Features are added to an existing `rui` dependency (`rui = "x"`, an inline
/// table or `[dependencies.rui]`). When the dependency form cannot be edited
/// safely, the plan records the missing features and the exact line the user
/// needs instead of touching Cargo.toml.
pub(crate) fn plan_features(
    cargo_text: &str,
    features: &[String],
    plan: &mut FeaturePlan,
) -> Result<(), Error> {
    let mut requested: Vec<String> = Vec::new();
    for feature in plan.manual.iter().chain(features) {
        if !requested.contains(feature) {
            requested.push(feature.clone());
        }
    }
    for feature in features {
        validate_feature(feature, "registry")?;
    }
    if requested.is_empty() {
        return Ok(());
    }
    match toml_edit::add_dependency_features(cargo_text, "rui", &requested)? {
        toml_edit::FeatureChange::Updated { added, kept, .. } => {
            for feature in added {
                if !plan.add.contains(&feature) {
                    plan.add.push(feature);
                }
            }
            for feature in kept {
                if !plan.kept.contains(&feature) {
                    plan.kept.push(feature);
                }
            }
        }
        toml_edit::FeatureChange::Unchanged { kept } => {
            for feature in kept {
                if !plan.kept.contains(&feature) {
                    plan.kept.push(feature);
                }
            }
        }
        toml_edit::FeatureChange::Manual {
            missing,
            kept,
            line,
        } => {
            plan.manual = missing;
            for feature in kept {
                if !plan.kept.contains(&feature) {
                    plan.kept.push(feature);
                }
            }
            plan.manual_line = Some(line);
        }
    }
    Ok(())
}

/// Applies a feature plan to Cargo.toml text. Returns the new text.
pub(crate) fn apply_features(cargo_text: &str, plan: &FeaturePlan) -> Result<String, Error> {
    if plan.add.is_empty() {
        return Ok(cargo_text.to_string());
    }
    match toml_edit::add_dependency_features(cargo_text, "rui", &plan.add)? {
        toml_edit::FeatureChange::Updated { text, .. } => Ok(text),
        toml_edit::FeatureChange::Unchanged { .. } => Ok(cargo_text.to_string()),
        toml_edit::FeatureChange::Manual { line, .. } => Err(Error::new(
            codes::INVALID_TOML,
            format!("cannot edit the `rui` dependency in Cargo.toml; add `{line}` manually"),
        )),
    }
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A write staged in a temporary file next to its target.
///
/// Staging all writes of a command before committing any of them keeps a
/// failure half-way from leaving a half-installed component: when staging
/// fails, every staged temporary file is discarded and nothing was renamed.
pub(crate) struct StagedWrite {
    temp: PathBuf,
    target: PathBuf,
}

impl StagedWrite {
    /// Renames the temporary file over the target.
    ///
    /// `std::fs::rename` replaces an existing target on all supported
    /// platforms, so there is no remove-and-retry fallback: deleting the
    /// target first could destroy the user's file when the rename then
    /// fails. On failure the temporary file is discarded and the target is
    /// left untouched.
    pub(crate) fn commit(self) -> Result<(), Error> {
        if let Err(error) = std::fs::rename(&self.temp, &self.target) {
            let _ = std::fs::remove_file(&self.temp);
            return Err(Error::new(
                codes::IO_FAILED,
                format!(
                    "cannot rename {} to {}: {error}",
                    self.temp.display(),
                    self.target.display()
                ),
            ));
        }
        Ok(())
    }

    /// Removes the temporary file without committing.
    pub(crate) fn discard(self) {
        let _ = std::fs::remove_file(&self.temp);
    }
}

/// Stages one write: creates parent directories and writes a temporary file
/// next to the target. When the target exists, its permissions are copied
/// to the temporary file so the rename preserves them.
pub(crate) fn stage_write(path: &Path, content: &str) -> Result<StagedWrite, Error> {
    let parent = path.parent().ok_or_else(|| {
        Error::new(
            codes::IO_FAILED,
            format!("{} has no parent directory", path.display()),
        )
    })?;
    std::fs::create_dir_all(parent).map_err(|error| {
        Error::new(
            codes::IO_FAILED,
            format!("cannot create {}: {error}", parent.display()),
        )
    })?;
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let temp = parent.join(format!(
        ".{file_name}.rui-tmp-{}-{counter}",
        std::process::id()
    ));
    std::fs::write(&temp, content).map_err(|error| {
        Error::new(
            codes::IO_FAILED,
            format!("cannot write {}: {error}", temp.display()),
        )
    })?;
    if let Ok(metadata) = std::fs::metadata(path) {
        let _ = std::fs::set_permissions(&temp, metadata.permissions());
    }
    Ok(StagedWrite {
        temp,
        target: path.to_path_buf(),
    })
}

/// The previous state of a write target, captured for rollback.
enum OldState {
    /// The target did not exist before the write.
    Missing,
    /// The target existed with these bytes.
    Content(Vec<u8>),
    /// The target existed but could not be read; rollback leaves it alone.
    Unreadable,
}

/// Stages every write, then commits them in order.
///
/// When staging fails, all staged temporary files are discarded and nothing
/// was committed, so a failed command leaves no half-installed component.
/// When a commit fails, the remaining staged files are discarded and every
/// file committed before it is restored to its previous content (best
/// effort); the lock file is always committed last, so the project never
/// records a component that is only partially on disk.
pub(crate) fn write_all(writes: &[(PathBuf, String)]) -> Result<(), Error> {
    let mut staged: Vec<StagedWrite> = Vec::with_capacity(writes.len());
    for (path, content) in writes {
        match stage_write(path, content) {
            Ok(write) => staged.push(write),
            Err(error) => {
                for write in staged {
                    write.discard();
                }
                return Err(error);
            }
        }
    }
    // Snapshot the previous content of every target for rollback.
    let old_states: Vec<OldState> = writes
        .iter()
        .map(|(path, _)| match std::fs::read(path) {
            Ok(bytes) => OldState::Content(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => OldState::Missing,
            Err(_) => OldState::Unreadable,
        })
        .collect();
    let mut iter = staged.into_iter().zip(old_states);
    let mut committed: Vec<(PathBuf, OldState)> = Vec::new();
    while let Some((write, old)) = iter.next() {
        let target = write.target.clone();
        if let Err(error) = write.commit() {
            for (rest, _) in iter {
                rest.discard();
            }
            // Roll back the files already replaced, newest first.
            let mut rollback_notes = String::new();
            for (path, old) in committed.into_iter().rev() {
                let result = match old {
                    OldState::Missing => std::fs::remove_file(&path).map_err(|e| e.to_string()),
                    OldState::Content(bytes) => {
                        std::fs::write(&path, bytes).map_err(|e| e.to_string())
                    }
                    OldState::Unreadable => Ok(()),
                };
                if let Err(note) = result {
                    rollback_notes
                        .push_str(&format!("; rollback of {} failed: {note}", path.display()));
                }
            }
            return Err(Error::new(
                codes::IO_FAILED,
                format!("{}{rollback_notes}", error.message),
            ));
        }
        committed.push((target, old));
    }
    Ok(())
}

/// Writes `content` to `path` atomically (stage + commit), for single files.
pub(crate) fn write_atomic(path: &Path, content: &str) -> Result<(), Error> {
    stage_write(path, content)?.commit()
}

/// Detects whether cargo's output indicates a network failure while fetching
/// dependencies (git, registry, or crates.io index).
pub(crate) fn is_network_error(output: &str) -> bool {
    let lower = output.to_ascii_lowercase();
    let patterns = [
        "failed to connect",
        "could not resolve host",
        "could not resolve",
        "temporary failure in name resolution",
        "connection refused",
        "connection timed out",
        "network is unreachable",
        "failed to fetch",
        "unable to update",
        "error: failed to get",
        "failed to download",
        "error sending request",
        "dns error",
        "failed to lookup address",
        "no such host",
        "operations timed out",
        "ssl_connect_error",
        "failed to load source for dependency",
    ];
    if patterns.iter().any(|p| lower.contains(p)) {
        return true;
    }
    // "updating crates.io index" / "updating git repository" are progress
    // messages; they only indicate a network failure when paired with an
    // error in the same output.
    (lower.contains("updating crates.io index") || lower.contains("updating git repository"))
        && lower.contains("error")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_network_error_detects_common_patterns() {
        assert!(is_network_error(
            "error: failed to connect to github.com: Could not resolve host"
        ));
        assert!(is_network_error(
            "error: failed to fetch https://crates.io/api/v1/crates/foo: connection refused"
        ));
        assert!(is_network_error(
            "updating crates.io index\nerror: failed to get foo as a dependency"
        ));
        assert!(is_network_error(
            "error: failed to load source for dependency `foo`"
        ));
        assert!(is_network_error("Temporary failure in name resolution"));
        assert!(!is_network_error(
            "error: could not compile foo due to previous error"
        ));
        assert!(!is_network_error("warning: unused variable"));
        assert!(!is_network_error("updating crates.io index"));
    }

    #[test]
    fn lock_roundtrip() {
        let mut lock = Lock::default();
        lock.items.insert(
            "button".to_string(),
            LockEntry {
                name: "button".to_string(),
                version: "0.1.0".to_string(),
                source: "button".to_string(),
                files: vec![LockedFile {
                    target: "src/ui/button.rs".to_string(),
                    sha256: "abc".to_string(),
                }],
                crates: vec!["rui-primitives@0.1".to_string()],
                tokens_light: vec!["card".to_string()],
                tokens_dark: vec!["card".to_string()],
            },
        );
        let text = format!("{}\n", lock_to_json(&lock));
        let parsed = parse_lock(&text).expect("parses");
        assert_eq!(parsed, lock);
    }

    #[test]
    fn component_target_confines_to_ui_dir() {
        let unique = format!(
            "cargo-rui-project-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        );
        let root = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(root.join("ui")).expect("ui dir");
        let project = Project {
            root: root.clone(),
            ui_dir: "ui".to_string(),
            registries: BTreeMap::new(),
        };
        // The default location is rebased onto the configured ui dir.
        assert_eq!(
            component_target(&project, "src/ui/button.rs").expect("target"),
            "ui/button.rs"
        );
        // A plain target is relative to the ui dir.
        assert_eq!(
            component_target(&project, "card.rs").expect("target"),
            "ui/card.rs"
        );
        // Escapes are refused.
        assert!(component_target(&project, "../evil.rs").is_err());
        assert!(component_target(&project, "/abs.rs").is_err());
        let default = Project {
            ui_dir: "src/ui".to_string(),
            ..project
        };
        std::fs::create_dir_all(root.join("src/ui")).expect("default ui dir");
        assert_eq!(
            component_target(&default, "src/ui/button.rs").expect("target"),
            "src/ui/button.rs"
        );
        std::fs::remove_dir_all(&root).expect("cleanup");
    }

    #[test]
    fn token_plan_validates_and_dedupes() {
        let theme = "[color]\nbackground = \"#fff\"\n\n[color.dark]\nbackground = \"#000\"\n";
        let mut plan = TokenPlan::default();
        let light = BTreeMap::from([
            ("background".to_string(), "#ffffff".to_string()),
            ("card".to_string(), "oklch(1 0 0)".to_string()),
        ]);
        let dark = BTreeMap::from([("card".to_string(), "oklch(0.2 0 0)".to_string())]);
        plan_tokens(theme, &light, &dark, &mut plan).expect("valid tokens");
        assert_eq!(plan.light.len(), 1);
        assert_eq!(plan.light[0].0, "card");
        assert_eq!(plan.dark.len(), 1);
        assert_eq!(plan.kept, vec!["background"]);

        let updated = apply_tokens(theme, &plan).expect("applies");
        assert!(updated.contains("card = \"oklch(1 0 0)\""));
        assert!(updated.contains("[color.dark]"));
        assert!(updated.contains("background = \"#fff\""));

        // Dark without any light value is refused.
        let mut plan = TokenPlan::default();
        let dark_only = BTreeMap::from([("ghost".to_string(), "#000000".to_string())]);
        let error = plan_tokens(theme, &BTreeMap::new(), &dark_only, &mut plan)
            .expect_err("dark without light must fail");
        assert_eq!(error.code, codes::INVALID_TOKEN);

        // Invalid colors are refused.
        let mut plan = TokenPlan::default();
        let bad = BTreeMap::from([("x".to_string(), "not-a-color".to_string())]);
        assert!(plan_tokens(theme, &bad, &BTreeMap::new(), &mut plan).is_err());
    }

    #[test]
    fn crate_plan_enforces_rui_family() {
        let cargo = "[package]\nname = \"app\"\n\n[dependencies]\nrui = \"0.1\"\n";
        let mut plan = CratePlan::default();
        plan_crates(
            cargo,
            &[
                CrateDep {
                    name: "rui".to_string(),
                    version: Some("0.1".to_string()),
                },
                CrateDep {
                    name: "rui-primitives".to_string(),
                    version: Some("0.1".to_string()),
                },
            ],
            &mut plan,
        )
        .expect("workspace crates allowed");
        assert_eq!(plan.add.len(), 1);
        assert_eq!(plan.add[0].0, "rui-primitives");
        assert_eq!(plan.kept, vec!["rui"]);
        let updated = apply_crates(cargo, &plan).expect("applies");
        assert!(updated.contains("rui-primitives = \"0.1\""));
        assert!(updated.contains("[package]"));

        let mut plan = CratePlan::default();
        let error = plan_crates(
            cargo,
            &[CrateDep {
                name: "serde".to_string(),
                version: None,
            }],
            &mut plan,
        )
        .expect_err("foreign crates refused");
        assert_eq!(error.code, codes::DEPENDENCY_REFUSED);

        // A `rui-*` prefix alone is not enough: the crates are unpublished,
        // so only the fixed workspace list is allowed.
        let mut plan = CratePlan::default();
        let error = plan_crates(
            cargo,
            &[CrateDep {
                name: "rui-impostor".to_string(),
                version: Some("0.1".to_string()),
            }],
            &mut plan,
        )
        .expect_err("unknown rui-* crate refused");
        assert_eq!(error.code, codes::DEPENDENCY_REFUSED);

        // Sub-tables and dotted keys count as existing entries.
        let workspace_cargo = "[dependencies]\nrui.workspace = true\n";
        let mut plan = CratePlan::default();
        plan_crates(
            workspace_cargo,
            &[CrateDep {
                name: "rui".to_string(),
                version: Some("0.1".to_string()),
            }],
            &mut plan,
        )
        .expect("workspace dependency recognized");
        assert!(plan.add.is_empty());
        assert_eq!(plan.kept, vec!["rui"]);
    }

    fn temp_dir(name: &str) -> PathBuf {
        let unique = format!(
            "cargo-rui-project-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        );
        let root = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&root).expect("temp dir");
        root
    }

    #[test]
    fn write_all_rolls_back_committed_files_on_failure() {
        let root = temp_dir("rollback");
        let first = root.join("a.txt");
        std::fs::write(&first, "old content").expect("seed file");
        // A directory as the second target makes its rename fail after the
        // first file was already replaced.
        let blocked = root.join("blocked");
        std::fs::create_dir_all(&blocked).expect("blocked dir");

        let error = write_all(&[
            (first.clone(), "new content".to_string()),
            (blocked.clone(), "x".to_string()),
        ])
        .expect_err("commit must fail");
        assert_eq!(error.code, codes::IO_FAILED);
        // The already-committed file was restored to its old content.
        assert_eq!(
            std::fs::read_to_string(&first).expect("read back"),
            "old content"
        );
        // The blocked target is untouched and no temp files remain.
        assert!(blocked.is_dir());
        for entry in std::fs::read_dir(&root).expect("root dir") {
            let name = entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned();
            assert!(!name.contains(".rui-tmp-"), "leftover temp file {name}");
        }
        std::fs::remove_dir_all(&root).expect("cleanup");
    }

    #[test]
    fn write_all_removes_previously_missing_files_on_rollback() {
        let root = temp_dir("rollback-missing");
        let created = root.join("new.txt");
        let blocked = root.join("blocked");
        std::fs::create_dir_all(&blocked).expect("blocked dir");
        let error = write_all(&[
            (created.clone(), "content".to_string()),
            (blocked.clone(), "x".to_string()),
        ])
        .expect_err("commit must fail");
        assert_eq!(error.code, codes::IO_FAILED);
        assert!(!created.exists(), "rolled-back file must be removed");
        std::fs::remove_dir_all(&root).expect("cleanup");
    }

    #[cfg(unix)]
    #[test]
    fn write_all_preserves_target_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_dir("permissions");
        let target = root.join("secret.txt");
        std::fs::write(&target, "old").expect("seed file");
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600))
            .expect("set mode");
        write_all(&[(target.clone(), "new".to_string())]).expect("write");
        let mode = std::fs::metadata(&target)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "permissions must survive the rename");
        assert_eq!(std::fs::read_to_string(&target).expect("read"), "new");
        std::fs::remove_dir_all(&root).expect("cleanup");
    }
}
