//! `cargo rui diff [name]...` — shows registry changes since copying.

use crate::error::{Error, codes};
use crate::hash::sha256_hex;
use crate::json::Json;
use crate::project::{self, Project};
use crate::registry::Loader;
use crate::textdiff::unified_diff;
use crate::{CommandOutput, Context};

use super::{load_locked, output, result_json, target_names};

/// Runs `diff` for the given components (all locked items when empty).
///
/// Compares the stored originals in `.rui/original/` with the current
/// registry version and renders a unified diff per changed file. Exit code
/// is 3 when any difference exists, 0 when everything is up to date.
///
/// # Example
///
/// ```
/// let dir = std::env::temp_dir().join(format!("cargo-rui-doc-diff-{}", std::process::id()));
/// let _ = std::fs::remove_dir_all(&dir);
/// std::fs::create_dir_all(&dir).unwrap();
/// let ctx = cargo_rui::Context::new(&dir);
/// cargo_rui::commands::init(&ctx).unwrap();
/// std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"doc\"\n\n[dependencies]\n").unwrap();
/// cargo_rui::commands::add(&ctx, &["button".to_string()]).unwrap();
/// let output = cargo_rui::commands::diff(&ctx, &[]).unwrap();
/// assert_eq!(output.exit_code, 0); // nothing changed upstream
/// assert!(output.text.contains("up to date"));
/// std::fs::remove_dir_all(&dir).unwrap();
/// ```
pub fn diff(ctx: &Context, names: &[String]) -> Result<CommandOutput, Error> {
    let project = project::load_project(ctx.root())?;
    let lock = project::load_lock(ctx.root())?;
    let mut loader = Loader::new(&project.root, &project.registries);
    let names = target_names(&lock, names);

    let mut any_changes = false;
    let mut text = String::new();
    let mut items_json = Vec::new();
    for name in &names {
        let locked = load_locked(&project, &lock, &mut loader, name)?;
        let report = diff_item(&project, &locked.entry, &locked.item)?;
        if report.changed {
            any_changes = true;
        }
        text.push_str(&report.text);
        items_json.push(report.json);
    }
    if names.is_empty() {
        text.push_str("no components added yet; run `cargo rui add <name>`\n");
    }
    let json = result_json(
        "diff",
        vec![
            ("items".to_string(), Json::array(items_json)),
            ("changed".to_string(), Json::Bool(any_changes)),
        ],
    );
    Ok(output(if any_changes { 3 } else { 0 }, text, json))
}

struct ItemDiff {
    changed: bool,
    text: String,
    json: Json,
}

fn diff_item(
    project: &Project,
    entry: &project::LockEntry,
    item: &crate::registry::RegistryItem,
) -> Result<ItemDiff, Error> {
    let mut changed = false;
    let mut text = String::new();
    let mut files_json = Vec::new();

    let mut remote: Vec<(String, &str)> = Vec::with_capacity(item.files.len());
    for file in &item.files {
        remote.push((
            project::component_target(project, &file.target)?,
            file.content.as_str(),
        ));
    }

    for locked_file in &entry.files {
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
        match remote
            .iter()
            .find(|(target, _)| target == &locked_file.target)
        {
            Some((_, content)) => {
                let remote_sha = sha256_hex(content.as_bytes());
                if remote_sha == locked_file.sha256 {
                    files_json.push(file_json(&locked_file.target, "up-to-date", None));
                    continue;
                }
                changed = true;
                let diff = unified_diff(
                    &base,
                    content,
                    &format!("a/{} (locked {})", locked_file.target, entry.version),
                    &format!("b/{} (registry {})", locked_file.target, item.version),
                );
                text.push_str(&diff);
                files_json.push(file_json(&locked_file.target, "modified", Some(&diff)));
            }
            None => {
                changed = true;
                text.push_str(&format!(
                    "{} was removed upstream (locked {})\n",
                    locked_file.target, entry.version
                ));
                files_json.push(file_json(&locked_file.target, "removed-upstream", None));
            }
        }
    }
    for (target, _) in &remote {
        if !entry.files.iter().any(|file| &file.target == target) {
            changed = true;
            text.push_str(&format!(
                "{target} is new upstream (registry {})\n",
                item.version
            ));
            files_json.push(file_json(target, "new-upstream", None));
        }
    }

    if !changed {
        text.push_str(&format!(
            "{} is up to date (version {})\n",
            entry.name, entry.version
        ));
    }
    let status = if changed { "changed" } else { "up-to-date" };
    let json = Json::object(vec![
        ("name".to_string(), Json::string(&entry.name)),
        ("locked_version".to_string(), Json::string(&entry.version)),
        ("registry_version".to_string(), Json::string(&item.version)),
        ("status".to_string(), Json::string(status)),
        ("files".to_string(), Json::array(files_json)),
    ]);
    Ok(ItemDiff {
        changed,
        text,
        json,
    })
}

fn file_json(target: &str, status: &str, diff: Option<&str>) -> Json {
    let mut fields = vec![
        ("target".to_string(), Json::string(target)),
        ("status".to_string(), Json::string(status)),
    ];
    if let Some(diff) = diff {
        fields.push(("diff".to_string(), Json::string(diff)));
    }
    Json::object(fields)
}
