//! `cargo rui registry build <dir> [--out <dir>]` — builds a hostable registry.

use std::path::{Path, PathBuf};

use crate::error::{Error, codes};
use crate::json::Json;
use crate::paths;
use crate::project;
use crate::registry::{self, ItemFile, RegistryItem, embedded};
use crate::{CommandOutput, Context};

use super::{output, result_json};

/// Runs `registry build` from a source directory into an output directory.
///
/// Reads `<dir>/index.json`, validates every listed item against the
/// registry-item schema, resolves `files[].path` relative to each item
/// document (path-checked and size-capped), and writes a self-contained
/// registry to the output directory (default `<dir>/dist`): one `<name>.json`
/// per item with inline `content`, a fresh `index.json`, and a copy of
/// `registry-item.schema.json`. With `ctx.is_dry_run()` only validation runs.
///
/// # Example
///
/// ```
/// let dir = std::env::temp_dir().join(format!("cargo-rui-doc-build-{}", std::process::id()));
/// let _ = std::fs::remove_dir_all(&dir);
/// let src = dir.join("src");
/// std::fs::create_dir_all(src.join("items")).unwrap();
/// std::fs::write(src.join("index.json"), r#"{"schema":1,"items":[{"name":"x","item":"items/x.json"}]}"#).unwrap();
/// std::fs::write(src.join("items/x.json"), r#"{"name":"x","type":"component","files":[{"path":"x.rs","target":"src/ui/x.rs"}]}"#).unwrap();
/// std::fs::write(src.join("items/x.rs"), "// x\n").unwrap();
/// let ctx = cargo_rui::Context::new(&dir);
/// let output = cargo_rui::commands::registry_build(&ctx, &src, None).unwrap();
/// assert_eq!(output.exit_code, 0);
/// assert!(src.join("dist/x.json").is_file());
/// assert!(src.join("dist/index.json").is_file());
/// std::fs::remove_dir_all(&dir).unwrap();
/// ```
pub fn registry_build(
    ctx: &Context,
    source: &Path,
    out: Option<&Path>,
) -> Result<CommandOutput, Error> {
    let source = absolutize(ctx.root(), source);
    let out_dir = out
        .map(|path| absolutize(ctx.root(), path))
        .unwrap_or_else(|| source.join("dist"));

    let index_path = source.join("index.json");
    let index_text =
        registry::read_capped(&index_path, registry::MAX_LOCAL_BYTES).map_err(|_| {
            Error::new(
                codes::INVALID_INDEX,
                format!(
                    "no readable index.json in {}; a registry source needs one",
                    source.display()
                ),
            )
        })?;
    let entries = registry::parse_index(&index_text)?;

    let mut built: Vec<(String, String)> = Vec::new();
    let mut index_entries = Vec::new();
    let mut file_count = 0_usize;
    for entry in &entries {
        let item_path = source.join(&entry.item);
        let text = registry::read_capped(&item_path, registry::MAX_LOCAL_BYTES)?;
        let json = Json::parse(&text).map_err(|error| {
            Error::new(
                codes::INVALID_ITEM,
                format!("{}: {error}", item_path.display()),
            )
        })?;
        let raw = registry::validate_item(&json)?;
        let item_dir = item_path.parent().unwrap_or(&source).to_path_buf();
        let mut files = Vec::new();
        for file in &raw.files {
            let content = match &file.content {
                Some(content) => content.clone(),
                None => {
                    let relative = paths::validate_relative(&file.path)?;
                    let full = paths::ensure_within_root(&item_dir, &relative)?;
                    registry::read_capped(&full, registry::MAX_FILE_BYTES)?
                }
            };
            if content.len() as u64 > registry::MAX_FILE_BYTES {
                return Err(Error::new(
                    codes::TOO_LARGE,
                    format!(
                        "file `{}` of item `{}` exceeds the limit of {} bytes",
                        file.path,
                        raw.name,
                        registry::MAX_FILE_BYTES
                    ),
                ));
            }
            file_count += 1;
            files.push(ItemFile {
                path: file.path.clone(),
                target: file.target.clone(),
                content,
            });
        }
        let item = RegistryItem {
            name: raw.name.clone(),
            kind: raw.kind.clone(),
            description: raw.description.clone(),
            version: raw.version.clone(),
            crates: raw.crates.clone(),
            features: raw.features.clone(),
            registry_dependencies: raw.registry_dependencies.clone(),
            files,
            tokens_light: raw.tokens_light.clone(),
            tokens_dark: raw.tokens_dark.clone(),
            categories: raw.categories.clone(),
        };
        built.push((
            raw.name.clone(),
            format!("{}\n", registry::item_to_json(&item)),
        ));
        index_entries.push(Json::object(vec![
            ("name".to_string(), Json::string(&entry.name)),
            ("type".to_string(), Json::string(&entry.kind)),
            ("description".to_string(), Json::string(&entry.description)),
            ("version".to_string(), Json::string(&entry.version)),
            (
                "categories".to_string(),
                Json::array(entry.categories.iter().map(Json::string).collect()),
            ),
            (
                "item".to_string(),
                Json::string(format!("{}.json", entry.name)),
            ),
        ]));
    }

    if !ctx.is_dry_run() {
        std::fs::create_dir_all(&out_dir).map_err(|error| {
            Error::new(
                codes::IO_FAILED,
                format!("cannot create {}: {error}", out_dir.display()),
            )
        })?;
        for (name, document) in &built {
            project::write_atomic(&out_dir.join(format!("{name}.json")), document)?;
        }
        let index = Json::object(vec![
            ("schema".to_string(), Json::from(1_u64)),
            ("items".to_string(), Json::array(index_entries)),
        ]);
        project::write_atomic(&out_dir.join("index.json"), &format!("{index}\n"))?;
        project::write_atomic(
            &out_dir.join("registry-item.schema.json"),
            embedded::SCHEMA_JSON,
        )?;
    }

    let verb = if ctx.is_dry_run() {
        "would build"
    } else {
        "built"
    };
    let names: Vec<&str> = built.iter().map(|(name, _)| name.as_str()).collect();
    let text = format!(
        "{verb} {} item(s), {file_count} file(s) into {}{}\n",
        built.len(),
        out_dir.display(),
        if names.is_empty() {
            String::new()
        } else {
            format!(": {}", names.join(", "))
        }
    );
    let json = result_json(
        "registry build",
        vec![
            ("dry_run".to_string(), Json::Bool(ctx.is_dry_run())),
            (
                "source".to_string(),
                Json::string(source.display().to_string()),
            ),
            (
                "out".to_string(),
                Json::string(out_dir.display().to_string()),
            ),
            (
                "items".to_string(),
                Json::array(names.iter().map(|name| Json::string(*name)).collect()),
            ),
            ("files".to_string(), Json::from(file_count)),
        ],
    );
    Ok(output(0, text, json))
}

fn absolutize(root: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    }
}
