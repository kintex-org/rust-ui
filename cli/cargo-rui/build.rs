//! Generates the embedded registry item table from `registry/index.json`.
//!
//! The index and every item document it lists (plus the files those items
//! reference) are watched with `cargo:rerun-if-changed`, so adding or editing
//! a registry item rebuilds the crate without editing `embedded.rs`.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

#[allow(dead_code, missing_docs)]
#[path = "src/json.rs"]
mod json;

use json::Json;

fn slash(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn main() {
    let manifest_dir =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set"));
    let registry = manifest_dir.join("../../registry");
    let index_path = registry.join("index.json");
    println!("cargo:rerun-if-changed={}", index_path.display());
    let index_text = fs::read_to_string(&index_path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", index_path.display()));
    let index = Json::parse(&index_text)
        .unwrap_or_else(|error| panic!("invalid {}: {error}", index_path.display()));
    let entries = index
        .get("items")
        .and_then(Json::as_array)
        .unwrap_or_else(|| panic!("{} has no `items` array", index_path.display()));

    let mut generated = String::new();
    generated.push_str("/// All embedded items, in index order.\n");
    generated.push_str("pub(crate) const ITEMS: &[EmbeddedItem] = &[\n");
    for entry in entries {
        let item_path = entry.get("item").and_then(Json::as_str).unwrap_or_else(|| {
            panic!("{} has an index entry without `item`", index_path.display())
        });
        let item_file = registry.join(item_path);
        println!("cargo:rerun-if-changed={}", item_file.display());
        let item_text = fs::read_to_string(&item_file)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", item_file.display()));
        let item = Json::parse(&item_text)
            .unwrap_or_else(|error| panic!("invalid {}: {error}", item_file.display()));
        let files = item
            .get("files")
            .and_then(Json::as_array)
            .unwrap_or_else(|| panic!("{} has no `files` array", item_file.display()));
        let item_dir = Path::new(item_path).parent().unwrap_or(Path::new(""));

        writeln!(generated, "    EmbeddedItem {{").expect("write to string");
        writeln!(generated, "        item_path: {item_path:?},").expect("write to string");
        let item_rel = format!("/../../registry/{}", slash(Path::new(item_path)));
        writeln!(
            generated,
            "        json: include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), {item_rel:?})),"
        )
        .expect("write to string");
        generated.push_str("        files: &[\n");
        for file in files {
            let file_path = file
                .get("path")
                .and_then(Json::as_str)
                .unwrap_or_else(|| panic!("{} has a file without `path`", item_file.display()));
            let source_rel = slash(&item_dir.join(file_path));
            let full_path = registry.join(&source_rel);
            println!("cargo:rerun-if-changed={}", full_path.display());
            writeln!(generated, "            EmbeddedFile {{").expect("write to string");
            writeln!(generated, "                path: {file_path:?},").expect("write to string");
            if let Some(content) = file.get("content").and_then(Json::as_str) {
                writeln!(generated, "                content: {content:?},")
                    .expect("write to string");
            } else {
                let rel = format!("/../../registry/{source_rel}");
                writeln!(
                    generated,
                    "                content: include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), {rel:?})),"
                )
                .expect("write to string");
            }
            generated.push_str("            },\n");
        }
        generated.push_str("        ],\n");
        generated.push_str("    },\n");
    }
    generated.push_str("];\n");

    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR is set"));
    let out_path = out_dir.join("embedded_items.rs");
    fs::write(&out_path, generated)
        .unwrap_or_else(|error| panic!("cannot write {}: {error}", out_path.display()));
}
