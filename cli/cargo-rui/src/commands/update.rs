//! `cargo rui update <name>...` — three-way merge with the registry.

use std::path::PathBuf;

use crate::error::{Error, codes};
use crate::hash::sha256_hex;
use crate::header::{self, Header};
use crate::json::Json;
use crate::paths;
use crate::project::{self, CratePlan, FeaturePlan, LockedFile, TokenPlan};
use crate::registry::Loader;
use crate::textdiff::{has_conflict_markers, merge3, normalize_lf, unified_diff};
use crate::{CommandOutput, Context};

use super::add::plan_mod_wiring;
use super::{load_locked, output, result_json, target_names};

/// Runs `update` for the given components (all locked items when empty).
///
/// For every locked file the original (`.rui/original/`), the current
/// project file, and the new registry version are merged three-way on
/// LF-normalized text, so CRLF files merge cleanly and are written back
/// with the local file's line ending.
/// Non-overlapping changes apply cleanly; overlapping different changes
/// write `<<<<<<< local` / `>>>>>>> registry` conflict markers and the exit
/// code is 4. A file that still contains conflict markers from an earlier
/// run is refused with RUI0023 before anything is merged or reported as
/// up-to-date. Local edits are never overwritten silently: they are merged,
/// and new upstream files that exist with local changes are refused with a
/// diff unless `ctx.is_force()`. New upstream files are copied and wired
/// into their directory's `mod.rs` with `pub mod` lines, and facade
/// features the new registry version requests are added to the `rui`
/// dependency in `Cargo.toml` (or printed as a manual instruction when the
/// dependency form cannot be edited). All writes are staged before any is
/// committed, so a failure leaves no half-updated component. With
/// `ctx.is_dry_run()` nothing is written.
///
/// # Example
///
/// ```
/// let dir = std::env::temp_dir().join(format!("cargo-rui-doc-update-{}", std::process::id()));
/// let _ = std::fs::remove_dir_all(&dir);
/// std::fs::create_dir_all(&dir).unwrap();
/// let ctx = cargo_rui::Context::new(&dir);
/// cargo_rui::commands::init(&ctx).unwrap();
/// std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"doc\"\n\n[dependencies]\n").unwrap();
/// cargo_rui::commands::add(&ctx, &["button".to_string()]).unwrap();
/// let output = cargo_rui::commands::update(&ctx, &["button".to_string()]).unwrap();
/// assert_eq!(output.exit_code, 0); // registry unchanged, local unchanged
/// std::fs::remove_dir_all(&dir).unwrap();
/// ```
pub fn update(ctx: &Context, names: &[String]) -> Result<CommandOutput, Error> {
    let project = project::load_project(ctx.root())?;
    let mut lock = project::load_lock(ctx.root())?;
    let mut loader = Loader::new(&project.root, &project.registries);
    let names = target_names(&lock, names);

    let theme_path = project.root.join("theme.toml");
    let mut theme_text = super::read_project_file(&theme_path, "run `cargo rui init` first")?;
    let mut cargo_text: Option<String> = None;

    // Every write is collected here and committed once at the end.
    let mut writes: Vec<(PathBuf, String)> = Vec::new();

    let mut total_conflicts = 0_usize;
    let mut text = String::new();
    let mut items_json = Vec::new();
    // Targets of new upstream files, wired into `mod.rs` like `add` does.
    let mut new_targets: Vec<String> = Vec::new();
    // Facade features the current registry versions request.
    let mut requested_features: Vec<String> = Vec::new();

    for name in &names {
        let locked = load_locked(&project, &lock, &mut loader, name)?;
        let mut entry = locked.entry.clone();
        let item = locked.item.clone();
        let remote_label = format!("registry {}@{}", item.name, item.version);
        for feature in &item.features {
            if !requested_features.contains(feature) {
                requested_features.push(feature.clone());
            }
        }

        // Remote files by final target, resolved and confined like `add`.
        let mut remote: Vec<(String, &str)> = Vec::with_capacity(item.files.len());
        for file in &item.files {
            remote.push((
                project::component_target(&project, &file.target)?,
                file.content.as_str(),
            ));
        }

        // New tokens/crates of the upstream version merge like `add` does.
        let mut token_delta = TokenPlan::default();
        project::plan_tokens(
            &theme_text,
            &item.tokens_light,
            &item.tokens_dark,
            &mut token_delta,
        )?;
        theme_text = project::apply_tokens(&theme_text, &token_delta)?;
        if !item.crates.is_empty() || !item.features.is_empty() {
            if cargo_text.is_none() {
                let cargo_path = project.root.join("Cargo.toml");
                cargo_text = Some(super::read_project_file(&cargo_path, "")?);
            }
            if let Some(cargo) = cargo_text.take() {
                let mut crate_delta = CratePlan::default();
                project::plan_crates(&cargo, &item.crates, &mut crate_delta)?;
                cargo_text = Some(project::apply_crates(&cargo, &crate_delta)?);
            }
        }

        let mut item_conflicts = 0_usize;
        let mut files_json = Vec::new();

        for locked_file in entry.files.clone() {
            let target_rel = paths::validate_relative(&locked_file.target)?;
            let absolute = paths::ensure_within_root(&project.root, &target_rel)?;
            let local_raw = std::fs::read_to_string(&absolute).map_err(|_| {
                Error::new(
                    codes::LOCKED_FILE_MISSING,
                    format!(
                        "{} is missing; restore it or re-add with --force",
                        absolute.display()
                    ),
                )
            })?;
            let local = header::strip(&local_raw);
            // Compare and merge on LF-normalized text so CRLF files do not
            // turn every line into a change; the merged file is written
            // back with the local file's line ending.
            let local_lf: &str = &normalize_lf(local);
            let crlf = local_raw.contains("\r\n");
            // Refuse files that still carry conflict markers from an
            // earlier run — before the up-to-date shortcut, which would
            // otherwise leave the markers in place forever (RUI0023).
            if has_conflict_markers(local) {
                return Err(Error::new(
                    codes::UNRESOLVED_CONFLICT,
                    format!(
                        "{} still contains merge conflict markers; resolve them, then run `cargo rui update` again",
                        locked_file.target
                    ),
                ));
            }
            let base_path = project::original_path(&project.root, &entry.name, &locked_file.target);
            let base = std::fs::read_to_string(&base_path).map_err(|_| {
                Error::new(
                    codes::LOCKED_FILE_MISSING,
                    format!(
                        "stored original {} is missing; re-add the component with --force",
                        base_path.display()
                    ),
                )
            })?;
            let Some((_, remote_content)) = remote
                .iter()
                .find(|(target, _)| target == &locked_file.target)
            else {
                text.push_str(&format!(
                    "{}: removed upstream; leaving the local file untouched\n",
                    locked_file.target
                ));
                files_json.push(Json::object(vec![
                    ("target".to_string(), Json::string(&locked_file.target)),
                    ("status".to_string(), Json::string("removed-upstream")),
                ]));
                continue;
            };
            let remote_sha = sha256_hex(remote_content.as_bytes());
            if remote_sha == locked_file.sha256 {
                files_json.push(Json::object(vec![
                    ("target".to_string(), Json::string(&locked_file.target)),
                    ("status".to_string(), Json::string("up-to-date")),
                ]));
                continue;
            }
            let merged = merge3(&base, local_lf, remote_content, "local", &remote_label);
            item_conflicts += merged.conflicts;
            let status = if merged.conflicts > 0 {
                "conflict"
            } else if merged.text == local_lf {
                "up-to-date"
            } else {
                "merged"
            };
            if merged.text != local_lf {
                let header = Header {
                    name: entry.name.clone(),
                    version: item.version.clone(),
                    sha256: remote_sha.clone(),
                    source: entry.source.clone(),
                };
                let mut content = format!(
                    "{}{}",
                    header::render(&locked_file.target, &header),
                    merged.text
                );
                if crlf {
                    content = content.replace('\n', "\r\n");
                }
                writes.push((absolute, content));
            }
            // The stored original always advances to the new upstream
            // content, so the next update merges against the right base.
            writes.push((base_path, remote_content.to_string()));
            match status {
                "conflict" => text.push_str(&format!(
                    "{}: conflict ({} region(s)), markers written\n",
                    locked_file.target, merged.conflicts
                )),
                "merged" => text.push_str(&format!("{}: merged\n", locked_file.target)),
                _ => text.push_str(&format!("{}: local changes kept\n", locked_file.target)),
            }
            files_json.push(Json::object(vec![
                ("target".to_string(), Json::string(&locked_file.target)),
                ("status".to_string(), Json::string(status)),
                ("conflicts".to_string(), Json::from(merged.conflicts)),
            ]));
            if let Some(file) = entry
                .files
                .iter_mut()
                .find(|f| f.target == locked_file.target)
            {
                file.sha256 = remote_sha;
            }
        }

        // Files that are new upstream are added like `add`.
        for file in &item.files {
            let target = project::component_target(&project, &file.target)?;
            if entry.files.iter().any(|locked| locked.target == target) {
                continue;
            }
            let absolute = project.root.join(&target);
            let sha256 = sha256_hex(file.content.as_bytes());
            if absolute.exists() {
                let current = std::fs::read_to_string(&absolute).map_err(|error| {
                    Error::new(
                        codes::IO_FAILED,
                        format!("cannot read {}: {error}", absolute.display()),
                    )
                })?;
                if normalize_lf(header::strip(&current)) != normalize_lf(file.content.as_str())
                    && !ctx.is_force()
                {
                    let diff = unified_diff(
                        header::strip(&current),
                        &file.content,
                        &format!("a/{target} (local)"),
                        &format!("b/{target} (registry {}@{})", item.name, item.version),
                    );
                    return Err(Error::new(
                        codes::REFUSING_OVERWRITE,
                        format!(
                            "new upstream file {target} exists with local changes; pass --force or merge by hand\n{diff}"
                        ),
                    ));
                }
            }
            let header = Header {
                name: entry.name.clone(),
                version: item.version.clone(),
                sha256: sha256.clone(),
                source: entry.source.clone(),
            };
            let content = format!("{}{}", header::render(&target, &header), file.content);
            writes.push((absolute, content));
            let original = project::original_path(&project.root, &entry.name, &target);
            writes.push((original, file.content.clone()));
            text.push_str(&format!("{target}: added (new upstream)\n"));
            files_json.push(Json::object(vec![
                ("target".to_string(), Json::string(&target)),
                ("status".to_string(), Json::string("added")),
            ]));
            new_targets.push(target.clone());
            entry.files.push(LockedFile { target, sha256 });
        }
        entry.version = item.version.clone();

        total_conflicts += item_conflicts;
        lock.items.insert(entry.name.clone(), entry.clone());
        items_json.push(Json::object(vec![
            ("name".to_string(), Json::string(&entry.name)),
            ("version".to_string(), Json::string(&entry.version)),
            ("conflicts".to_string(), Json::from(item_conflicts)),
            ("files".to_string(), Json::array(files_json)),
        ]));
    }

    // New upstream files get their `pub mod` lines, and newly requested
    // facade features are ensured on the `rui` dependency, like `add` does.
    let mod_wiring = if new_targets.is_empty() {
        Vec::new()
    } else {
        plan_mod_wiring(&project, new_targets.iter().map(String::as_str))?
    };
    let mut features = FeaturePlan::default();
    if let Some(cargo) = cargo_text.take() {
        if requested_features.is_empty() {
            cargo_text = Some(cargo);
        } else {
            project::plan_features(&cargo, &requested_features, &mut features)?;
            cargo_text = Some(project::apply_features(&cargo, &features)?);
        }
    }

    if !ctx.is_dry_run() {
        let current_theme = super::read_project_file(&theme_path, "")?;
        if current_theme != theme_text {
            writes.push((theme_path, theme_text));
        }
        if let Some(cargo_text) = &cargo_text {
            let cargo_path = project.root.join("Cargo.toml");
            let current = super::read_project_file(&cargo_path, "")?;
            if current != *cargo_text {
                writes.push((cargo_path, cargo_text.clone()));
            }
        }
        for wiring in &mod_wiring {
            let current = std::fs::read_to_string(&wiring.absolute).unwrap_or_default();
            if current != wiring.content {
                writes.push((wiring.absolute.clone(), wiring.content.clone()));
            }
        }
        // The lock file is committed last: the project never records a
        // component that is only partially on disk.
        writes.push((project::lock_path(&project.root), project::lock_text(&lock)));
        project::write_all(&writes)?;
    }

    for wiring in &mod_wiring {
        let modules: Vec<String> = wiring
            .added
            .iter()
            .map(|name| format!("pub mod {name};"))
            .collect();
        text.push_str(&format!(
            "{} {} ({})\n",
            if ctx.is_dry_run() {
                "would wire"
            } else {
                "wired"
            },
            wiring.target,
            modules.join(", ")
        ));
    }
    if !features.add.is_empty() {
        text.push_str(&format!(
            "{} features: {}\n",
            if ctx.is_dry_run() {
                "would add"
            } else {
                "added"
            },
            features.add.join(", ")
        ));
    }
    if let Some(line) = &features.manual_line {
        text.push_str(&format!(
            "features: Cargo.toml left unchanged; add this line to the `rui` dependency:\n  {line}\n"
        ));
    }
    if total_conflicts > 0 {
        text.push_str(&format!(
            "{total_conflicts} conflict(s); resolve the markers and run update again\n"
        ));
    }
    let json = result_json(
        "update",
        vec![
            ("dry_run".to_string(), Json::Bool(ctx.is_dry_run())),
            ("items".to_string(), Json::array(items_json)),
            ("conflicts".to_string(), Json::from(total_conflicts)),
            (
                "features".to_string(),
                Json::object(vec![
                    (
                        "added".to_string(),
                        Json::array(features.add.iter().map(Json::string).collect()),
                    ),
                    (
                        "kept".to_string(),
                        Json::array(features.kept.iter().map(Json::string).collect()),
                    ),
                    (
                        "manual".to_string(),
                        Json::array(features.manual.iter().map(Json::string).collect()),
                    ),
                    (
                        "manual_line".to_string(),
                        match &features.manual_line {
                            Some(line) => Json::string(line),
                            None => Json::Null,
                        },
                    ),
                ]),
            ),
            (
                "modules".to_string(),
                Json::array(
                    mod_wiring
                        .iter()
                        .map(|wiring| {
                            Json::object(vec![
                                ("target".to_string(), Json::string(&wiring.target)),
                                (
                                    "added".to_string(),
                                    Json::array(wiring.added.iter().map(Json::string).collect()),
                                ),
                            ])
                        })
                        .collect(),
                ),
            ),
        ],
    );
    Ok(output(if total_conflicts > 0 { 4 } else { 0 }, text, json))
}
