//! `cargo rui search <query>` — searches all configured registries.

use std::collections::BTreeMap;

use crate::error::Error;
use crate::json::Json;
use crate::project;
use crate::registry::Loader;
use crate::{CommandOutput, Context};

use super::{output_with_warnings, result_json};

/// Runs `search` for a query string.
///
/// Searches the embedded reference registry plus every `[registries]`
/// namespace from `rui.toml` (when the project has one). Matching is a
/// case-insensitive substring check over name, description, and categories;
/// an empty query lists everything. Registries that fail to load are
/// reported as warnings on stderr (and in the JSON document) instead of
/// failing the command. Control characters in registry text are removed
/// before terminal output.
///
/// # Example
///
/// ```
/// let dir = std::env::temp_dir().join(format!("cargo-rui-doc-search-{}", std::process::id()));
/// let _ = std::fs::remove_dir_all(&dir);
/// std::fs::create_dir_all(&dir).unwrap();
/// let ctx = cargo_rui::Context::new(&dir);
/// let output = cargo_rui::commands::search(&ctx, "button").unwrap();
/// assert_eq!(output.exit_code, 0);
/// assert!(output.text.contains("button"));
/// std::fs::remove_dir_all(&dir).unwrap();
/// ```
pub fn search(ctx: &Context, query: &str) -> Result<CommandOutput, Error> {
    let (registries, root, mut warnings) = match project::load_project(ctx.root()) {
        Ok(project) => (project.registries.clone(), project.root.clone(), Vec::new()),
        Err(error) => (
            BTreeMap::new(),
            ctx.root().to_path_buf(),
            vec![format!(
                "rui.toml not loaded ({error}); searching the embedded registry only"
            )],
        ),
    };
    let mut loader = Loader::new(&root, &registries);
    let (indexes, load_warnings) = loader.load_all_indexes();
    warnings.extend(load_warnings);

    let needle = query.to_lowercase();
    let mut matches: Vec<(String, String, Json)> = Vec::new();
    let mut text = String::new();
    for (source, index) in &indexes {
        for entry in &index.entries {
            let haystack = format!(
                "{} {} {}",
                entry.name,
                entry.description,
                entry.categories.join(" ")
            )
            .to_lowercase();
            if !needle.is_empty() && !haystack.contains(&needle) {
                continue;
            }
            text.push_str(&format!(
                "{:<12} {:<20} {:<8} {}\n",
                crate::registry::clean_text(source),
                crate::registry::clean_text(&entry.name),
                crate::registry::clean_text(&entry.version),
                crate::registry::clean_text(&entry.description)
            ));
            matches.push((
                source.clone(),
                entry.name.clone(),
                Json::object(vec![
                    ("source".to_string(), Json::string(source)),
                    ("name".to_string(), Json::string(&entry.name)),
                    ("type".to_string(), Json::string(&entry.kind)),
                    ("version".to_string(), Json::string(&entry.version)),
                    ("description".to_string(), Json::string(&entry.description)),
                    (
                        "categories".to_string(),
                        Json::array(entry.categories.iter().map(Json::string).collect()),
                    ),
                ]),
            ));
        }
    }
    matches.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    let matches: Vec<Json> = matches.into_iter().map(|(_, _, json)| json).collect();
    if matches.is_empty() {
        text.push_str(&format!("no matches for `{query}`\n"));
    }
    let mut stderr = String::new();
    for warning in &warnings {
        stderr.push_str(&format!("warning: {warning}\n"));
    }
    let json = result_json(
        "search",
        vec![
            ("query".to_string(), Json::string(query)),
            ("matches".to_string(), Json::array(matches)),
            (
                "warnings".to_string(),
                Json::array(warnings.iter().map(Json::string).collect()),
            ),
        ],
    );
    Ok(output_with_warnings(0, text, json, stderr))
}
