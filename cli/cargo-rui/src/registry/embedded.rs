//! The reference registry from `registry/`, embedded at compile time.
//!
//! `build.rs` generates the `ITEMS` table from `registry/index.json` and the
//! item documents; editing a file under `registry/` rebuilds this crate.
//! `INDEX_JSON` and `SCHEMA_JSON` stay `include_str!` constants. A unit test
//! below and a test in `tests/cli.rs` compare the embedded copy with the
//! on-disk `registry/` folder to catch drift.

/// One embedded file of a registry item.
pub(crate) struct EmbeddedFile {
    /// Path as referenced by the item document.
    pub(crate) path: &'static str,
    /// File content.
    pub(crate) content: &'static str,
}

/// One embedded registry item.
pub(crate) struct EmbeddedItem {
    /// Item document path as listed in the index.
    pub(crate) item_path: &'static str,
    /// Raw item document JSON.
    pub(crate) json: &'static str,
    /// Files the item document references by path.
    pub(crate) files: &'static [EmbeddedFile],
}

/// Raw `registry/index.json`.
pub(crate) const INDEX_JSON: &str = include_str!("../../../../registry/index.json");

/// Raw `registry/registry-item.schema.json`, copied by `registry build`.
pub(crate) const SCHEMA_JSON: &str = include_str!("../../../../registry/registry-item.schema.json");

include!(concat!(env!("OUT_DIR"), "/embedded_items.rs"));

/// Finds an embedded item by its index path.
pub(crate) fn item(item_path: &str) -> Option<&'static EmbeddedItem> {
    ITEMS.iter().find(|item| item.item_path == item_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::Json;
    use std::path::Path;

    #[test]
    fn embedded_registry_matches_the_disk_index_and_files() {
        let registry = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../registry");
        let index_text = std::fs::read_to_string(registry.join("index.json")).expect("index");
        assert_eq!(INDEX_JSON, index_text);
        let index = Json::parse(&index_text).expect("valid index json");
        let entries = index
            .get("items")
            .and_then(Json::as_array)
            .expect("index items");
        assert_eq!(ITEMS.len(), entries.len(), "index and embedded item count");
        for (entry, embedded) in entries.iter().zip(ITEMS) {
            let item_path = entry
                .get("item")
                .and_then(Json::as_str)
                .expect("index entry item path");
            assert_eq!(embedded.item_path, item_path);
            let disk_json = std::fs::read_to_string(registry.join(item_path))
                .unwrap_or_else(|error| panic!("read {item_path}: {error}"));
            assert_eq!(embedded.json, disk_json, "item document {item_path}");
            let item = Json::parse(&disk_json).expect("valid item json");
            let files = item
                .get("files")
                .and_then(Json::as_array)
                .unwrap_or_else(|| panic!("{item_path} has no files"));
            let embedded_paths: Vec<&str> = embedded.files.iter().map(|file| file.path).collect();
            let disk_paths: Vec<&str> = files
                .iter()
                .map(|file| file.get("path").and_then(Json::as_str).expect("file path"))
                .collect();
            assert_eq!(embedded_paths, disk_paths, "file list of {item_path}");
            let item_dir = Path::new(item_path).parent().unwrap_or(Path::new(""));
            for (file, embedded_file) in files.iter().zip(embedded.files) {
                let path = file.get("path").and_then(Json::as_str).expect("file path");
                let expected = match file.get("content").and_then(Json::as_str) {
                    Some(content) => content.to_string(),
                    None => std::fs::read_to_string(registry.join(item_dir).join(path))
                        .unwrap_or_else(|error| panic!("read {path}: {error}")),
                };
                assert_eq!(embedded_file.content, expected, "content of {path}");
            }
        }
        assert_eq!(
            item("items/button.json").map(|entry| entry.item_path),
            Some("items/button.json")
        );
        assert!(item("items/missing.json").is_none());
    }
}
