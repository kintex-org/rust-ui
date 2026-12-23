//! Integration tests for the cargo-rui commands.
//!
//! Every command runs against temporary projects with a test registry on
//! disk; the only network use is a loopback HTTP server for the URL
//! registry test. No test touches the real registry/ folder except the
//! drift check that compares it with the embedded copy.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use cargo_rui::json::Json;

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let unique = format!(
            "cargo-rui-test-{}-{}-{}",
            name,
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn join(&self, rel: &str) -> PathBuf {
        self.path.join(rel)
    }

    fn write(&self, rel: &str, content: &str) {
        let path = self.join(rel);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("create parent");
        std::fs::write(&path, content).expect("write file");
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.join(rel)).expect("read file")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_string()).collect()
}

/// Runs the CLI against `dir` and returns (exit code, stdout text, json).
fn run(dir: &Path, items: &[&str]) -> (u8, String, Json) {
    let mut full = vec!["--dir".to_string(), dir.display().to_string()];
    full.extend(args(items));
    let output = cargo_rui::execute(&full);
    let json = Json::parse(output.text.trim()).unwrap_or(output.json.clone());
    (output.exit_code, output.text, json)
}

/// Creates an initialized project with a Cargo.toml.
fn project(name: &str) -> TempDir {
    let dir = TempDir::new(name);
    dir.write(
        "Cargo.toml",
        "[package]\nname = \"test-app\"\nversion = \"0.1.0\"\n\n[dependencies]\n",
    );
    let (code, _, _) = run(dir.path(), &["init"]);
    assert_eq!(code, 0, "init failed");
    dir
}

/// Writes a test registry with several items exercising the features.
fn test_registry(dir: &TempDir) {
    dir.write(
        "reg/index.json",
        r#"{"schema":1,"items":[
            {"name":"dep","type":"component","description":"dependency item","version":"0.1.0","item":"items/dep.json"},
            {"name":"parent","type":"component","description":"depends on dep","version":"0.1.0","item":"items/parent.json"},
            {"name":"tokened","type":"component","description":"brings tokens","version":"0.1.0","item":"items/tokened.json"},
            {"name":"evil","type":"component","description":"escapes the project","version":"0.1.0","item":"items/evil.json"},
            {"name":"greedy","type":"component","description":"wants serde","version":"0.1.0","item":"items/greedy.json"}
        ]}"#,
    );
    dir.write(
        "reg/items/dep.json",
        r#"{"name":"dep","type":"component","version":"0.1.0","files":[{"path":"dep.rs","target":"src/ui/dep.rs"}]}"#,
    );
    dir.write("reg/items/dep.rs", "// dep v1\npub fn dep() {}\n");
    dir.write(
        "reg/items/parent.json",
        r#"{"name":"parent","type":"component","version":"0.1.0","registry_dependencies":["dep"],"files":[{"path":"parent.rs","target":"src/ui/parent.rs"}]}"#,
    );
    dir.write("reg/items/parent.rs", "// parent v1\npub fn parent() {}\n");
    dir.write(
        "reg/items/tokened.json",
        r##"{"name":"tokened","type":"component","version":"0.1.0","files":[{"path":"tokened.rs","target":"src/ui/tokened.rs"}],"tokens":{"light":{"brand":"#112233"},"dark":{"brand":"#332211"}}}"##,
    );
    dir.write("reg/items/tokened.rs", "// tokened\n");
    dir.write(
        "reg/items/evil.json",
        r#"{"name":"evil","type":"component","version":"0.1.0","files":[{"path":"evil.rs","target":"../evil.rs"}]}"#,
    );
    dir.write("reg/items/evil.rs", "// evil\n");
    dir.write(
        "reg/items/greedy.json",
        r#"{"name":"greedy","type":"component","version":"0.1.0","crates":["serde@1"],"files":[{"path":"greedy.rs","target":"src/ui/greedy.rs"}]}"#,
    );
    dir.write("reg/items/greedy.rs", "// greedy\n");
}

fn add_namespace(dir: &TempDir) {
    let manifest = dir.read("rui.toml");
    dir.write(
        "rui.toml",
        &format!("{manifest}\n[registries]\ntest = \"reg\"\n"),
    );
}

fn reference_registry_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../registry")
}

/// Names of all items listed by the reference registry index.
fn registry_index_names() -> Vec<String> {
    let path = reference_registry_dir().join("index.json");
    let text = std::fs::read_to_string(&path).expect("read registry/index.json");
    let json = Json::parse(&text).expect("parse registry/index.json");
    json.get("items")
        .and_then(Json::as_array)
        .expect("registry index items")
        .iter()
        .map(|item| {
            item.get("name")
                .and_then(Json::as_str)
                .expect("index item name")
                .to_string()
        })
        .collect()
}

/// Module names targeted by all reference registry items.
fn registry_module_names() -> Vec<String> {
    let registry = reference_registry_dir();
    let index_text =
        std::fs::read_to_string(registry.join("index.json")).expect("read registry index");
    let index = Json::parse(&index_text).expect("parse registry index");
    let mut modules = Vec::new();
    for entry in index
        .get("items")
        .and_then(Json::as_array)
        .expect("registry index items")
    {
        let item_path = entry
            .get("item")
            .and_then(Json::as_str)
            .expect("index item path");
        let text = std::fs::read_to_string(registry.join(item_path)).expect("read item");
        let item = Json::parse(&text).expect("parse item");
        for file in item
            .get("files")
            .and_then(Json::as_array)
            .expect("item files")
        {
            let target = file
                .get("target")
                .and_then(Json::as_str)
                .expect("file target");
            let name = target.rsplit('/').next().unwrap_or(target);
            if let Some(stem) = name.strip_suffix(".rs")
                && stem != "mod"
            {
                modules.push(stem.to_string());
            }
        }
    }
    modules
}

/// Writes a test registry whose items request the given facade features.
fn feature_registry(dir: &TempDir, items: &[(&str, &str)]) {
    let entries: Vec<String> = items
        .iter()
        .map(|(name, _)| {
            format!(
                r#"{{"name":"{name}","type":"component","description":"needs features","version":"0.1.0","item":"items/{name}.json"}}"#
            )
        })
        .collect();
    dir.write(
        "reg/index.json",
        &format!(r#"{{"schema":1,"items":[{}]}}"#, entries.join(",")),
    );
    for (name, features) in items {
        dir.write(
            &format!("reg/items/{name}.json"),
            &format!(
                r#"{{"name":"{name}","type":"component","version":"0.1.0","features":{features},"files":[{{"path":"{name}.rs","target":"src/ui/{name}.rs"}}]}}"#
            ),
        );
        dir.write(&format!("reg/items/{name}.rs"), &format!("// {name}\n"));
    }
    add_namespace(dir);
}

#[test]
fn init_creates_project_and_refuses_second_run() {
    let dir = TempDir::new("init");
    let (code, text, json) = run(dir.path(), &["init", "--json"]);
    assert_eq!(code, 0, "{text}");
    assert_eq!(json.get("ok").and_then(Json::as_bool), Some(true));
    assert!(dir.join("rui.toml").is_file());
    assert!(dir.join("theme.toml").is_file());
    assert!(dir.join("AGENTS.md").is_file());
    let agents = dir.read("AGENTS.md");
    assert!(agents.contains("src/ui"), "{agents}");
    assert!(agents.contains("cargo rui add"), "{agents}");
    assert!(dir.join("src/ui").is_dir());
    assert!(dir.join("src/ui/mod.rs").is_file());
    assert!(dir.join(".rui").is_dir());

    let (code, _, json) = run(dir.path(), &["init", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0002"));

    // --force replaces.
    let (code, _, _) = run(dir.path(), &["init", "--force"]);
    assert_eq!(code, 0);
}

#[test]
fn init_dry_run_writes_nothing() {
    let dir = TempDir::new("init-dry");
    let (code, _, _) = run(dir.path(), &["init", "--dry-run"]);
    assert_eq!(code, 0);
    assert!(!dir.join("rui.toml").exists());
    assert!(!dir.join("AGENTS.md").exists());
}

#[test]
fn add_embedded_component_copies_file_header_original_and_lock() {
    let dir = project("add-embedded");
    let (code, text, _) = run(dir.path(), &["add", "button"]);
    assert_eq!(code, 0, "{text}");
    let copied = dir.read("src/ui/button.rs");
    assert!(
        copied.starts_with("// src/ui/button.rs — rui-registry name=button version=0.1.0 sha256=")
    );
    assert!(copied.contains("source=button"));
    assert!(copied.contains("use rui::primitives::pressable::"));
    // Original stored for the merge, without the header.
    let original = dir.read(".rui/original/button/src/ui/button.rs");
    assert!(!original.starts_with("// src/ui/button.rs — rui-registry"));
    assert!(original.contains("variants!"));
    // Lock records version, source, and hash.
    let lock = dir.read(".rui/lock.json");
    let lock = Json::parse(&lock).expect("lock json");
    let entry = lock
        .get("items")
        .and_then(|items| items.get("button"))
        .expect("button entry");
    assert_eq!(entry.get("version").and_then(Json::as_str), Some("0.1.0"));
    assert_eq!(entry.get("source").and_then(Json::as_str), Some("button"));
    // The facade `rui` re-exports the primitives, so no crate is added
    // and the manifest stays untouched.
    let cargo = dir.read("Cargo.toml");
    assert!(!cargo.contains("rui-primitives"), "{cargo}");
    assert!(cargo.contains("[package]"));
}

#[test]
fn add_wires_pub_mod_lines_into_the_ui_module_file() {
    let dir = project("add-wiring");
    // init writes the module file template.
    let template = dir.read("src/ui/mod.rs");
    assert!(template.contains("cargo rui add"), "{template}");
    assert!(
        !template.lines().any(|line| line.starts_with("pub mod ")),
        "{template}"
    );

    let (code, text, json) = run(dir.path(), &["add", "button", "card", "--json"]);
    assert_eq!(code, 0, "{text}");
    let module = dir.read("src/ui/mod.rs");
    assert!(module.contains("pub mod button;"), "{module}");
    assert!(module.contains("pub mod card;"), "{module}");
    assert!(module.starts_with(&template), "{module}");
    let modules = json
        .get("modules")
        .and_then(Json::as_array)
        .expect("modules");
    assert_eq!(modules.len(), 1);
    let first = modules.first().expect("first module");
    assert_eq!(
        first.get("target").and_then(Json::as_str),
        Some("src/ui/mod.rs")
    );
    let added: Vec<&str> = first
        .get("added")
        .and_then(Json::as_array)
        .expect("added")
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert_eq!(added, ["button", "card"]);

    // Re-adding adds no duplicate lines.
    let (code, text, _) = run(dir.path(), &["add", "button", "card"]);
    assert_eq!(code, 0, "{text}");
    let again = dir.read("src/ui/mod.rs");
    assert_eq!(again.matches("pub mod button;").count(), 1, "{again}");
    assert_eq!(again.matches("pub mod card;").count(), 1, "{again}");

    // A private `mod` declaration counts as wired and stays untouched.
    let dir = project("add-wiring-private");
    dir.write("src/ui/mod.rs", "mod button;\n");
    let (code, text, _) = run(dir.path(), &["add", "button"]);
    assert_eq!(code, 0, "{text}");
    let module = dir.read("src/ui/mod.rs");
    assert_eq!(module, "mod button;\n", "{module}");

    // Existing custom content is preserved and the line is appended.
    let dir = project("add-wiring-custom");
    dir.write("src/ui/mod.rs", "//! My components.\n\npub mod extra;\n");
    let (code, text, _) = run(dir.path(), &["add", "button"]);
    assert_eq!(code, 0, "{text}");
    let module = dir.read("src/ui/mod.rs");
    assert_eq!(
        module, "//! My components.\n\npub mod extra;\npub mod button;\n",
        "{module}"
    );
}

#[test]
fn add_all_five_components_writes_files_and_tokens() {
    let dir = project("add-five");
    let components = ["button", "card", "input", "switch", "tabs"];
    let (code, text, json) = run(
        dir.path(),
        &["add", "button", "card", "input", "switch", "tabs", "--json"],
    );
    assert_eq!(code, 0, "{text}");
    let items = json.get("items").and_then(Json::as_array).expect("items");
    let names: Vec<&str> = items
        .iter()
        .filter_map(|item| item.get("name").and_then(Json::as_str))
        .collect();
    assert_eq!(names, components);
    for name in components {
        let target = format!("src/ui/{name}.rs");
        let copied = dir.read(&target);
        assert!(
            copied.starts_with(&format!(
                "// {target} — rui-registry name={name} version=0.1.0 sha256="
            )),
            "{copied}"
        );
        assert!(copied.contains("use rui::prelude::*;"), "{copied}");
        assert!(!copied.contains("rui_primitives"), "{copied}");
        if name != "card" {
            assert!(copied.contains("rui::primitives::"), "{copied}");
        }
        assert!(
            dir.join(&format!(".rui/original/{name}/{target}"))
                .is_file()
        );
    }
    let lock = Json::parse(&dir.read(".rui/lock.json")).expect("lock json");
    for name in components {
        assert!(
            lock.get("items")
                .and_then(|items| items.get(name))
                .is_some(),
            "missing lock entry for {name}"
        );
    }
    let cargo = dir.read("Cargo.toml");
    assert_eq!(
        cargo, "[package]\nname = \"test-app\"\nversion = \"0.1.0\"\n\n[dependencies]\n",
        "adding the five components must not edit Cargo.toml"
    );

    let theme_text = dir.read("theme.toml");
    let theme = rui_style::Theme::from_toml(&theme_text).expect("theme.toml parses");
    // Tokens declared by the items land once in light and once in dark mode.
    for token in ["card", "card-foreground", "muted-foreground", "destructive"] {
        assert_eq!(
            theme_text.matches(&format!("{token} = ")).count(),
            2,
            "{token} must be present in [color] and [color.dark]:\n{theme_text}"
        );
        let color = theme
            .get_color(token)
            .unwrap_or_else(|| panic!("missing theme token {token}"));
        assert!(
            color.light.a > 0.0 && color.dark.a > 0.0,
            "{token} needs opaque light and dark colors"
        );
    }
    // Every token referenced by the five components resolves in both modes.
    for token in [
        "background",
        "foreground",
        "primary",
        "primary-foreground",
        "muted",
        "muted-foreground",
        "accent",
        "accent-foreground",
        "border",
        "input",
        "ring",
        "card",
        "card-foreground",
        "destructive",
        "destructive-foreground",
    ] {
        assert!(
            theme.get_color(token).is_some(),
            "component token {token} is missing after init + add"
        );
    }

    // Each component also works on its own in a fresh project.
    for name in components {
        let dir = project(&format!("add-{name}"));
        let (code, text, _) = run(dir.path(), &["add", name]);
        assert_eq!(code, 0, "{name}: {text}");
        assert!(dir.join(&format!("src/ui/{name}.rs")).is_file());
        let cargo = dir.read("Cargo.toml");
        assert!(!cargo.contains("rui-primitives"), "{cargo}");
        rui_style::Theme::from_toml(&dir.read("theme.toml"))
            .unwrap_or_else(|error| panic!("{name} theme.toml invalid: {error}"));
    }
}

#[test]
fn add_multiple_and_recursive_dependencies() {
    let dir = project("add-recursive");
    test_registry(&dir);
    add_namespace(&dir);
    let (code, text, json) = run(
        dir.path(),
        &["add", "@test/parent", "@test/tokened", "--json"],
    );
    assert_eq!(code, 0, "{text}");
    // The recursive dependency was added first.
    assert!(dir.join("src/ui/dep.rs").is_file());
    assert!(dir.join("src/ui/parent.rs").is_file());
    assert!(dir.join("src/ui/tokened.rs").is_file());
    let items = json.get("items").and_then(Json::as_array).expect("items");
    let names: Vec<&str> = items
        .iter()
        .filter_map(|item| item.get("name").and_then(Json::as_str))
        .collect();
    assert_eq!(names, vec!["dep", "parent", "tokened"]);
    // Tokens landed in light and dark sections.
    let theme = dir.read("theme.toml");
    assert!(theme.contains("brand = \"#112233\""));
    assert!(theme.contains("brand = \"#332211\""));
}

#[test]
fn add_preserves_theme_comments_and_formatting() {
    let dir = project("add-comments");
    test_registry(&dir);
    add_namespace(&dir);
    let theme = dir.read("theme.toml");
    let customized = format!("# my custom comment\n{theme}");
    dir.write("theme.toml", &customized);
    let (code, _, _) = run(dir.path(), &["add", "@test/tokened"]);
    assert_eq!(code, 0);
    let updated = dir.read("theme.toml");
    assert!(updated.starts_with("# my custom comment\n"));
    // Everything except the two inserted lines is byte-identical.
    let stripped = updated
        .replace("brand = \"#112233\"\n", "")
        .replace("brand = \"#332211\"\n", "");
    assert_eq!(stripped, customized);
}

#[test]
fn add_refuses_foreign_crates() {
    let dir = project("add-foreign");
    test_registry(&dir);
    add_namespace(&dir);
    let (code, _, json) = run(dir.path(), &["add", "@test/greedy", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0013"));
    // Nothing was written.
    assert!(!dir.join("src/ui/greedy.rs").exists());
    assert!(!dir.read("Cargo.toml").contains("serde"));
}

#[test]
fn add_enables_features_on_version_string_dependency() {
    let dir = project("features-version");
    feature_registry(
        &dir,
        &[
            ("featured", r#"["icons","code"]"#),
            ("extra", r#"["code","markdown"]"#),
        ],
    );
    let manifest = "[package]\nname = \"test-app\"\nversion = \"0.1.0\"\n\n# keep comment\n[dependencies]\nrui = \"0.1\"\nother = \"1\"\n";
    dir.write("Cargo.toml", manifest);
    let (code, text, _) = run(dir.path(), &["add", "@test/featured"]);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("added features: icons, code"), "{text}");
    let cargo = dir.read("Cargo.toml");
    assert_eq!(
        cargo,
        "[package]\nname = \"test-app\"\nversion = \"0.1.0\"\n\n# keep comment\n[dependencies]\nrui = { version = \"0.1\", features = [\"icons\", \"code\"] }\nother = \"1\"\n"
    );

    // Re-adding is idempotent and reports the features as kept.
    let (code, text, json) = run(dir.path(), &["add", "@test/featured", "--json"]);
    assert_eq!(code, 0, "{text}");
    assert_eq!(dir.read("Cargo.toml"), cargo);
    let features = json.get("features").expect("features plan");
    assert!(
        features
            .get("added")
            .and_then(Json::as_array)
            .expect("added")
            .is_empty()
    );
    let kept: Vec<&str> = features
        .get("kept")
        .and_then(Json::as_array)
        .expect("kept")
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert_eq!(kept, ["icons", "code"]);
    assert!(features.get("manual_line").and_then(Json::as_str).is_none());

    // A second item adds only the missing feature without duplicates.
    let (code, text, json) = run(dir.path(), &["add", "@test/extra", "--json"]);
    assert_eq!(code, 0, "{text}");
    let cargo = dir.read("Cargo.toml");
    assert!(
        cargo.contains(
            "rui = { version = \"0.1\", features = [\"icons\", \"code\", \"markdown\"] }"
        ),
        "{cargo}"
    );
    assert_eq!(cargo.matches("markdown").count(), 1, "{cargo}");
    let added: Vec<&str> = json
        .get("features")
        .and_then(|features| features.get("added"))
        .and_then(Json::as_array)
        .expect("added")
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert_eq!(added, ["markdown"]);
}

#[test]
fn add_enables_features_on_inline_table_dependency() {
    let dir = project("features-inline");
    feature_registry(&dir, &[("featured", r#"["icons","code"]"#)]);
    dir.write(
        "Cargo.toml",
        "[package]\nname = \"test-app\"\nversion = \"0.1.0\"\n\n[dependencies]\n# keep comment\nrui = { git = \"https://example.com/rust-ui\", features = [\"inspect\"] } # keep trailing\nother = \"1\"\n",
    );
    let (code, text, _) = run(dir.path(), &["add", "@test/featured"]);
    assert_eq!(code, 0, "{text}");
    let cargo = dir.read("Cargo.toml");
    assert_eq!(
        cargo,
        "[package]\nname = \"test-app\"\nversion = \"0.1.0\"\n\n[dependencies]\n# keep comment\nrui = { git = \"https://example.com/rust-ui\", features = [\"inspect\", \"icons\", \"code\"] } # keep trailing\nother = \"1\"\n"
    );

    // An inline table without a features field gets one appended.
    let dir = project("features-inline-new");
    feature_registry(&dir, &[("featured", r#"["icons"]"#)]);
    dir.write(
        "Cargo.toml",
        "[package]\nname = \"test-app\"\nversion = \"0.1.0\"\n\n[dependencies]\nrui = { git = \"https://example.com/rust-ui\", default-features = false }\n",
    );
    let (code, text, _) = run(dir.path(), &["add", "@test/featured"]);
    assert_eq!(code, 0, "{text}");
    assert_eq!(
        dir.read("Cargo.toml"),
        "[package]\nname = \"test-app\"\nversion = \"0.1.0\"\n\n[dependencies]\nrui = { git = \"https://example.com/rust-ui\", default-features = false, features = [\"icons\"] }\n"
    );
}

#[test]
fn add_enables_features_on_dependency_subtable() {
    let dir = project("features-subtable");
    feature_registry(&dir, &[("featured", r#"["icons"]"#)]);
    dir.write(
        "Cargo.toml",
        "[package]\nname = \"test-app\"\nversion = \"0.1.0\"\n\n[dependencies.rui]\ngit = \"https://example.com/rust-ui\"\nfeatures = [\"inspect\"] # keep comment\n\n[dev-dependencies]\nother = \"1\"\n",
    );
    let (code, text, _) = run(dir.path(), &["add", "@test/featured"]);
    assert_eq!(code, 0, "{text}");
    assert_eq!(
        dir.read("Cargo.toml"),
        "[package]\nname = \"test-app\"\nversion = \"0.1.0\"\n\n[dependencies.rui]\ngit = \"https://example.com/rust-ui\"\nfeatures = [\"inspect\", \"icons\"] # keep comment\n\n[dev-dependencies]\nother = \"1\"\n"
    );

    // A sub-table without a features key gets a new line.
    let dir = project("features-subtable-new");
    feature_registry(&dir, &[("featured", r#"["icons"]"#)]);
    dir.write(
        "Cargo.toml",
        "[package]\nname = \"test-app\"\nversion = \"0.1.0\"\n\n[dependencies.rui]\ngit = \"https://example.com/rust-ui\"\n\n[dev-dependencies]\nother = \"1\"\n",
    );
    let (code, text, _) = run(dir.path(), &["add", "@test/featured"]);
    assert_eq!(code, 0, "{text}");
    assert_eq!(
        dir.read("Cargo.toml"),
        "[package]\nname = \"test-app\"\nversion = \"0.1.0\"\n\n[dependencies.rui]\ngit = \"https://example.com/rust-ui\"\nfeatures = [\"icons\"]\n\n[dev-dependencies]\nother = \"1\"\n"
    );
}

#[test]
fn add_leaves_uneditable_dependency_form_and_prints_line() {
    let dir = project("features-workspace");
    feature_registry(&dir, &[("featured", r#"["icons","code"]"#)]);
    let manifest = "[package]\nname = \"test-app\"\nversion = \"0.1.0\"\n\n[dependencies]\nrui = { workspace = true }\n";
    dir.write("Cargo.toml", manifest);
    let (code, text, _) = run(dir.path(), &["add", "@test/featured"]);
    assert_eq!(code, 0, "{text}");
    assert_eq!(dir.read("Cargo.toml"), manifest);
    assert!(
        text.contains("rui = { workspace = true, features = [\"icons\", \"code\"] }"),
        "{text}"
    );

    let (code, text, json) = run(dir.path(), &["add", "@test/featured", "--json"]);
    assert_eq!(code, 0, "{text}");
    assert_eq!(dir.read("Cargo.toml"), manifest);
    let features = json.get("features").expect("features plan");
    let manual: Vec<&str> = features
        .get("manual")
        .and_then(Json::as_array)
        .expect("manual")
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert_eq!(manual, ["icons", "code"]);
    assert_eq!(
        features.get("manual_line").and_then(Json::as_str),
        Some("rui = { workspace = true, features = [\"icons\", \"code\"] }")
    );
    assert!(
        features
            .get("added")
            .and_then(Json::as_array)
            .expect("added")
            .is_empty()
    );

    // A dotted workspace key and a [dependencies.rui] sub-table stay untouched too.
    let dir = project("features-dotted");
    feature_registry(&dir, &[("featured", r#"["icons"]"#)]);
    let manifest = "[package]\nname = \"test-app\"\nversion = \"0.1.0\"\n\n[dependencies]\nrui.workspace = true\n";
    dir.write("Cargo.toml", manifest);
    let (code, text, _) = run(dir.path(), &["add", "@test/featured"]);
    assert_eq!(code, 0, "{text}");
    assert_eq!(dir.read("Cargo.toml"), manifest);
    assert!(
        text.contains("rui = { workspace = true, features = [\"icons\"] }"),
        "{text}"
    );

    let dir = project("features-subtable-workspace");
    feature_registry(&dir, &[("featured", r#"["icons"]"#)]);
    let manifest = "[package]\nname = \"test-app\"\nversion = \"0.1.0\"\n\n[dependencies.rui]\nworkspace = true\n";
    dir.write("Cargo.toml", manifest);
    let (code, text, _) = run(dir.path(), &["add", "@test/featured"]);
    assert_eq!(code, 0, "{text}");
    assert_eq!(dir.read("Cargo.toml"), manifest);
    assert!(text.contains("features = [\"icons\"]"), "{text}");
}

#[test]
fn add_refuses_unknown_feature_and_registry_build_validates_features() {
    let dir = project("features-unknown");
    feature_registry(&dir, &[("bad", r#"["teleport"]"#)]);
    let manifest =
        "[package]\nname = \"test-app\"\nversion = \"0.1.0\"\n\n[dependencies]\nrui = \"0.1\"\n";
    dir.write("Cargo.toml", manifest);
    let (code, _, json) = run(dir.path(), &["add", "@test/bad", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0013"));
    assert_eq!(dir.read("Cargo.toml"), manifest);
    assert!(!dir.join("src/ui/bad.rs").exists());

    let (code, _, json) = run(
        dir.path(),
        &["registry", "build", "reg", "--out", "dist", "--json"],
    );
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0013"));
    assert!(!dir.join("dist").exists());
}

#[test]
fn registry_build_preserves_features_and_schema_lists_them() {
    let dir = project("build-features");
    feature_registry(&dir, &[("featured", r#"["icons","markdown"]"#)]);
    let (code, text, _) = run(dir.path(), &["registry", "build", "reg", "--out", "dist"]);
    assert_eq!(code, 0, "{text}");
    let built = Json::parse(&dir.read("dist/featured.json")).expect("built item json");
    let features: Vec<&str> = built
        .get("features")
        .and_then(Json::as_array)
        .expect("built features")
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert_eq!(features, ["icons", "markdown"]);

    let schema =
        std::fs::read_to_string(reference_registry_dir().join("registry-item.schema.json"))
            .expect("read schema");
    let schema = Json::parse(&schema).expect("parse schema");
    let allowed: Vec<&str> = schema
        .get("properties")
        .and_then(|properties| properties.get("features"))
        .and_then(|features| features.get("items"))
        .and_then(|items| items.get("enum"))
        .and_then(Json::as_array)
        .expect("schema features enum")
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert_eq!(allowed, ["icons", "code", "code-all", "markdown"]);
}

#[test]
fn add_refuses_overwrite_without_force() {
    let dir = project("add-overwrite");
    let (code, _, _) = run(dir.path(), &["add", "button"]);
    assert_eq!(code, 0);
    dir.write("src/ui/button.rs", "// local changes\n");
    let (code, _, json) = run(dir.path(), &["add", "button", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0007"));
    assert_eq!(dir.read("src/ui/button.rs"), "// local changes\n");

    let (code, _, _) = run(dir.path(), &["add", "button", "--force"]);
    assert_eq!(code, 0);
    assert!(dir.read("src/ui/button.rs").contains("variants!"));
}

/// Writes a registry where `top` depends on `base`.
fn dependency_registry(dir: &TempDir, base_json: &str, base_rs: &str) {
    dir.write(
        "reg/index.json",
        r#"{"schema":1,"items":[
            {"name":"base","type":"component","description":"base item","version":"0.1.0","item":"items/base.json"},
            {"name":"top","type":"component","description":"depends on base","version":"0.1.0","item":"items/top.json"}
        ]}"#,
    );
    dir.write("reg/items/base.json", base_json);
    dir.write("reg/items/base.rs", base_rs);
    dir.write(
        "reg/items/top.json",
        r#"{"name":"top","type":"component","version":"0.1.0","registry_dependencies":["base"],"files":[{"path":"top.rs","target":"src/ui/top.rs"}]}"#,
    );
    dir.write("reg/items/top.rs", "// top v1\npub fn top() {}\n");
    add_namespace(dir);
}

#[test]
fn add_keeps_locked_dependency_with_local_changes() {
    let dir = project("add-kept-dep");
    dependency_registry(
        &dir,
        r#"{"name":"base","type":"component","version":"0.1.0","files":[{"path":"base.rs","target":"src/ui/base.rs"}]}"#,
        "// base v1\npub fn base() {}\n",
    );
    let (code, _, _) = run(dir.path(), &["add", "@test/base"]);
    assert_eq!(code, 0);
    // Local edits to the dependency.
    dir.write(
        "src/ui/base.rs",
        "// base v1\npub fn base() { /* local */ }\n",
    );
    let lock_before = dir.read(".rui/lock.json");
    let original_before = dir.read(".rui/original/base/src/ui/base.rs");

    // Adding the dependent item keeps the locked dependency untouched.
    let (code, text, _) = run(dir.path(), &["add", "@test/top"]);
    assert_eq!(code, 0, "{text}");
    assert_eq!(
        dir.read("src/ui/base.rs"),
        "// base v1\npub fn base() { /* local */ }\n"
    );
    assert!(dir.join("src/ui/top.rs").is_file());
    assert!(text.contains("kept base@0.1.0"), "{text}");
    let (code, _, json) = run(dir.path(), &["add", "@test/top", "--json"]);
    assert_eq!(code, 0);
    let items = json.get("items").and_then(Json::as_array).expect("items");
    let base = items
        .iter()
        .find(|item| item.get("name").and_then(Json::as_str) == Some("base"))
        .expect("base item");
    assert_eq!(base.get("status").and_then(Json::as_str), Some("kept"));
    // The lock entry and the stored original are unchanged for base.
    let lock_after = Json::parse(&dir.read(".rui/lock.json")).expect("lock json");
    let lock_before = Json::parse(&lock_before).expect("lock json");
    assert_eq!(
        lock_after.get("items").and_then(|items| items.get("base")),
        lock_before.get("items").and_then(|items| items.get("base")),
        "base lock entry must be unchanged"
    );
    assert_eq!(
        dir.read(".rui/original/base/src/ui/base.rs"),
        original_before
    );

    // An explicitly named item still raises the conflict.
    let (code, _, json) = run(dir.path(), &["add", "@test/base", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0007"));

    // A dependency that is not in the lock file still raises it.
    let dir = project("add-kept-dep-unlocked");
    dependency_registry(
        &dir,
        r#"{"name":"base","type":"component","version":"0.1.0","files":[{"path":"base.rs","target":"src/ui/base.rs"}]}"#,
        "// base v1\npub fn base() {}\n",
    );
    dir.write("src/ui/base.rs", "// local file not from the registry\n");
    let (code, _, json) = run(dir.path(), &["add", "@test/top", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0007"));
}

#[test]
fn add_ensures_tokens_and_features_of_kept_dependency() {
    let dir = project("add-kept-dep-tokens");
    dependency_registry(
        &dir,
        r##"{"name":"base","type":"component","version":"0.1.0","features":["icons"],"files":[{"path":"base.rs","target":"src/ui/base.rs"}],"tokens":{"light":{"brand":"#112233"}}}"##,
        "// base v1\npub fn base() {}\n",
    );
    dir.write(
        "Cargo.toml",
        "[package]\nname = \"test-app\"\nversion = \"0.1.0\"\n\n[dependencies]\nrui = \"0.1\"\n",
    );
    let (code, _, _) = run(dir.path(), &["add", "@test/base"]);
    assert_eq!(code, 0);
    dir.write("src/ui/base.rs", "// base v1 local edit\n");

    // Upstream moves to 0.2.0 with a changed file, a new token, and a new
    // feature; the kept dependency still gets tokens and features ensured.
    dir.write(
        "reg/items/base.json",
        r##"{"name":"base","type":"component","version":"0.2.0","features":["icons","markdown"],"files":[{"path":"base.rs","target":"src/ui/base.rs"}],"tokens":{"light":{"brand":"#112233","highlight":"#445566"}}}"##,
    );
    dir.write("reg/items/base.rs", "// base v2\npub fn base() {}\n");
    let (code, text, _) = run(dir.path(), &["add", "@test/top"]);
    assert_eq!(code, 0, "{text}");
    // Files and lock entry of base stay at 0.1.0.
    assert_eq!(dir.read("src/ui/base.rs"), "// base v1 local edit\n");
    let lock = Json::parse(&dir.read(".rui/lock.json")).expect("lock json");
    let base = lock
        .get("items")
        .and_then(|items| items.get("base"))
        .expect("base entry");
    assert_eq!(base.get("version").and_then(Json::as_str), Some("0.1.0"));
    // The new token and feature are ensured anyway.
    assert!(dir.read("theme.toml").contains("highlight = \"#445566\""));
    assert!(dir.read("Cargo.toml").contains("\"markdown\""));
}

#[test]
fn add_rejects_path_escape() {
    let dir = project("add-escape");
    test_registry(&dir);
    add_namespace(&dir);
    let (code, _, json) = run(dir.path(), &["add", "@test/evil", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0042"));
    assert!(!dir.join("evil.rs").exists());
    assert!(
        !dir.path()
            .parent()
            .expect("parent")
            .join("evil.rs")
            .exists()
    );

    // Absolute target.
    dir.write(
        "reg/items/evil.json",
        r#"{"name":"evil","type":"component","version":"0.1.0","files":[{"path":"evil.rs","target":"/tmp/evil-abs.rs"}]}"#,
    );
    let (code, _, json) = run(dir.path(), &["add", "@test/evil", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0042"));

    // Symlink escape (unix only): a link inside the component directory
    // points outside the project.
    #[cfg(unix)]
    {
        dir.write(
            "reg/items/evil.json",
            r#"{"name":"evil","type":"component","version":"0.1.0","files":[{"path":"evil.rs","target":"link/evil.rs"}]}"#,
        );
        let outside = TempDir::new("add-escape-outside");
        std::os::unix::fs::symlink(outside.path(), dir.join("src/ui/link")).expect("symlink");
        let (code, _, json) = run(dir.path(), &["add", "@test/evil", "--json"]);
        assert_eq!(code, 1);
        assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0042"));
        assert!(!outside.join("evil.rs").exists());
    }

    // A link inside the component directory pointing elsewhere inside the
    // project is refused too: nothing outside the component dir is written.
    #[cfg(unix)]
    {
        std::fs::remove_file(dir.join("src/ui/link")).expect("remove old link");
        dir.write(
            "reg/items/evil.json",
            r#"{"name":"evil","type":"component","version":"0.1.0","files":[{"path":"evil.rs","target":"link/evil.rs"}]}"#,
        );
        std::fs::create_dir_all(dir.join("other")).expect("other dir");
        std::os::unix::fs::symlink(dir.join("other"), dir.join("src/ui/link")).expect("symlink");
        let (code, _, json) = run(dir.path(), &["add", "@test/evil", "--json"]);
        assert_eq!(code, 1);
        assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0042"));
        assert!(!dir.join("other/evil.rs").exists());
    }
}

#[test]
fn add_rejects_insecure_url() {
    let dir = project("add-insecure");
    let (code, _, json) = run(
        dir.path(),
        &["add", "http://example.com/item.json", "--json"],
    );
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0009"));
}

#[test]
fn add_rejects_oversized_registry_file() {
    let dir = project("add-large");
    dir.write(
        "reg/index.json",
        r#"{"schema":1,"items":[{"name":"big","item":"items/big.json"}]}"#,
    );
    dir.write(
        "reg/items/big.json",
        r#"{"name":"big","type":"component","files":[{"path":"big.rs","target":"src/ui/big.rs"}]}"#,
    );
    let big = "x".repeat(1024 * 1024 + 1);
    dir.write("reg/items/big.rs", &big);
    add_namespace(&dir);
    let (code, _, json) = run(dir.path(), &["add", "@test/big", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0010"));
}

#[test]
fn add_unknown_component_names_remedy() {
    let dir = project("add-unknown");
    let (code, _, json) = run(dir.path(), &["add", "nope", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0003"));
    let message = json.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(message.contains("cargo rui search"), "{message}");
}

#[test]
fn add_without_project_fails_with_rui0001() {
    let dir = TempDir::new("add-no-project");
    let (code, _, json) = run(dir.path(), &["add", "button", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0001"));
}

#[test]
fn diff_reports_upstream_changes_with_exit_3() {
    let dir = project("diff");
    test_registry(&dir);
    add_namespace(&dir);
    let (code, _, _) = run(dir.path(), &["add", "@test/dep"]);
    assert_eq!(code, 0);

    // Upstream publishes 0.2.0 with a changed line.
    dir.write(
        "reg/items/dep.rs",
        "// dep v2\npub fn dep() {}\npub fn new() {}\n",
    );
    dir.write(
        "reg/items/dep.json",
        r#"{"name":"dep","type":"component","version":"0.2.0","files":[{"path":"dep.rs","target":"src/ui/dep.rs"}]}"#,
    );
    let (code, text, json) = run(dir.path(), &["diff", "@test/dep", "--json"]);
    assert_eq!(code, 3, "{text}");
    assert_eq!(json.get("changed").and_then(Json::as_bool), Some(true));
    assert!(text.contains("-// dep v1"));
    assert!(text.contains("+// dep v2"));

    // Namespace-qualified and plain name both resolve to the lock entry.
    let (code, _, _) = run(dir.path(), &["diff", "dep"]);
    assert_eq!(code, 3);

    // Never-added component is RUI0008.
    let (code, _, json) = run(dir.path(), &["diff", "button", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0008"));
}

#[test]
fn update_merges_disjoint_changes_cleanly() {
    let dir = project("update-clean");
    test_registry(&dir);
    add_namespace(&dir);
    let (code, _, _) = run(dir.path(), &["add", "@test/dep"]);
    assert_eq!(code, 0);

    // Local edit at the top, upstream edit at the bottom.
    let copied = dir.read("src/ui/dep.rs");
    dir.write(
        "src/ui/dep.rs",
        &copied.replacen("// dep v1", "// dep v1 local", 1),
    );
    dir.write(
        "reg/items/dep.rs",
        "// dep v1\npub fn dep() {}\npub fn upstream() {}\n",
    );
    dir.write(
        "reg/items/dep.json",
        r#"{"name":"dep","type":"component","version":"0.2.0","files":[{"path":"dep.rs","target":"src/ui/dep.rs"}]}"#,
    );
    let (code, text, _) = run(dir.path(), &["update", "@test/dep"]);
    assert_eq!(code, 0, "{text}");
    let merged = dir.read("src/ui/dep.rs");
    assert!(merged.contains("// dep v1 local"));
    assert!(merged.contains("pub fn upstream() {}"));
    assert!(merged.contains("version=0.2.0"));
    // The stored original advanced to the new upstream content.
    assert!(
        dir.read(".rui/original/dep/src/ui/dep.rs")
            .contains("upstream")
    );
}

#[test]
fn update_writes_conflict_markers_and_exit_4() {
    let dir = project("update-conflict");
    test_registry(&dir);
    add_namespace(&dir);
    let (code, _, _) = run(dir.path(), &["add", "@test/dep"]);
    assert_eq!(code, 0);

    let copied = dir.read("src/ui/dep.rs");
    dir.write(
        "src/ui/dep.rs",
        &copied.replacen("pub fn dep() {}", "pub fn dep() { /* local */ }", 1),
    );
    dir.write(
        "reg/items/dep.rs",
        "// dep v1\npub fn dep() { /* upstream */ }\n",
    );
    dir.write(
        "reg/items/dep.json",
        r#"{"name":"dep","type":"component","version":"0.2.0","files":[{"path":"dep.rs","target":"src/ui/dep.rs"}]}"#,
    );
    let (code, _, json) = run(dir.path(), &["update", "@test/dep", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(json.get("conflicts").and_then(Json::as_i64), Some(1));
    let conflicted = dir.read("src/ui/dep.rs");
    assert!(conflicted.contains("<<<<<<< local"));
    assert!(conflicted.contains("======="));
    assert!(conflicted.contains(">>>>>>> registry dep@0.2.0"));

    // After resolving, the next update is clean and keeps the resolution.
    let resolved = "// dep v1\npub fn dep() { /* resolved */ }\n";
    let header_end = conflicted.find('\n').expect("header") + 1;
    dir.write(
        "src/ui/dep.rs",
        &format!("{}{}", &conflicted[..header_end], resolved),
    );
    let (code, _, _) = run(dir.path(), &["update", "@test/dep"]);
    assert_eq!(code, 0);
    assert!(dir.read("src/ui/dep.rs").contains("resolved"));
}

#[test]
fn update_dry_run_writes_nothing() {
    let dir = project("update-dry");
    test_registry(&dir);
    add_namespace(&dir);
    let (code, _, _) = run(dir.path(), &["add", "@test/dep"]);
    assert_eq!(code, 0);
    dir.write("reg/items/dep.rs", "// dep v2\npub fn dep() {}\n");
    dir.write(
        "reg/items/dep.json",
        r#"{"name":"dep","type":"component","version":"0.2.0","files":[{"path":"dep.rs","target":"src/ui/dep.rs"}]}"#,
    );
    let before = dir.read("src/ui/dep.rs");
    let (code, _, _) = run(dir.path(), &["update", "@test/dep", "--dry-run"]);
    assert_eq!(code, 0);
    assert_eq!(dir.read("src/ui/dep.rs"), before);
    assert!(dir.read(".rui/lock.json").contains("0.1.0"));
}

#[test]
fn add_accepts_unchanged_crlf_file() {
    let dir = project("add-crlf");
    test_registry(&dir);
    add_namespace(&dir);
    let (code, _, _) = run(dir.path(), &["add", "@test/dep"]);
    assert_eq!(code, 0);
    // Convert the copied file to CRLF without changing its content.
    let copied = dir.read("src/ui/dep.rs");
    let crlf = copied.replace('\n', "\r\n");
    dir.write("src/ui/dep.rs", &crlf);
    // Re-adding is a no-op, not an RUI0007 conflict.
    let (code, text, _) = run(dir.path(), &["add", "@test/dep"]);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("unchanged"), "{text}");
    assert_eq!(dir.read("src/ui/dep.rs"), crlf);
}

#[test]
fn update_merges_crlf_file_and_keeps_its_line_endings() {
    let dir = project("update-crlf");
    test_registry(&dir);
    add_namespace(&dir);
    let (code, _, _) = run(dir.path(), &["add", "@test/dep"]);
    assert_eq!(code, 0);
    // Local edit in a CRLF file.
    let local = dir
        .read("src/ui/dep.rs")
        .replace('\n', "\r\n")
        .replace("pub fn dep() {}", "pub fn dep() { /* local */ }");
    dir.write("src/ui/dep.rs", &local);
    // Upstream changes different lines (LF content).
    dir.write(
        "reg/items/dep.rs",
        "// dep v2\npub fn dep() {}\npub fn upstream() {}\n",
    );
    dir.write(
        "reg/items/dep.json",
        r#"{"name":"dep","type":"component","version":"0.2.0","files":[{"path":"dep.rs","target":"src/ui/dep.rs"}]}"#,
    );
    let (code, text, _) = run(dir.path(), &["update", "@test/dep"]);
    assert_eq!(code, 0, "{text}");
    let merged = dir.read("src/ui/dep.rs");
    assert!(merged.contains("/* local */"), "{merged}");
    assert!(merged.contains("// dep v2"), "{merged}");
    assert!(merged.contains("pub fn upstream() {}"), "{merged}");
    assert!(!merged.contains("<<<<<<<"), "{merged}");
    // The merged file keeps the CRLF line ending of the local file.
    assert!(merged.contains("\r\n"), "{merged:?}");
    assert!(!merged.replace("\r\n", "").contains('\n'), "{merged:?}");
}

/// Bumps the test registry's `dep` item to 0.2.0 with a second file.
fn bump_dep_with_extra_file(dir: &TempDir) {
    dir.write("reg/items/extra.rs", "// extra\npub fn extra() {}\n");
    dir.write(
        "reg/items/dep.json",
        r#"{"name":"dep","type":"component","version":"0.2.0","files":[{"path":"dep.rs","target":"src/ui/dep.rs"},{"path":"extra.rs","target":"src/ui/extra.rs"}]}"#,
    );
    dir.write("reg/items/dep.rs", "// dep v2\npub fn dep() {}\n");
}

#[test]
fn update_wires_mod_lines_for_new_upstream_files() {
    let dir = project("update-wire");
    test_registry(&dir);
    add_namespace(&dir);
    let (code, _, _) = run(dir.path(), &["add", "@test/dep"]);
    assert_eq!(code, 0);
    bump_dep_with_extra_file(&dir);

    let (code, text, json) = run(dir.path(), &["update", "@test/dep"]);
    assert_eq!(code, 0, "{text}");
    assert!(
        text.contains("wired src/ui/mod.rs (pub mod extra;)"),
        "{text}"
    );
    assert!(dir.join("src/ui/extra.rs").is_file());
    let module = dir.read("src/ui/mod.rs");
    assert!(module.contains("pub mod dep;"), "{module}");
    assert!(module.contains("pub mod extra;"), "{module}");
    let modules = json
        .get("modules")
        .and_then(Json::as_array)
        .expect("modules");
    assert_eq!(modules.len(), 1);
    assert_eq!(
        modules[0].get("target").and_then(Json::as_str),
        Some("src/ui/mod.rs")
    );
    let added: Vec<&str> = modules[0]
        .get("added")
        .and_then(Json::as_array)
        .expect("added")
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert_eq!(added, ["extra"]);

    // Dry-run reports the wiring without writing anything.
    let dir = project("update-wire-dry");
    test_registry(&dir);
    add_namespace(&dir);
    let (code, _, _) = run(dir.path(), &["add", "@test/dep"]);
    assert_eq!(code, 0);
    bump_dep_with_extra_file(&dir);
    let before = dir.read("src/ui/mod.rs");
    let (code, text, _) = run(dir.path(), &["update", "@test/dep", "--dry-run"]);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("would wire src/ui/mod.rs"), "{text}");
    assert_eq!(dir.read("src/ui/mod.rs"), before);
    assert!(!dir.join("src/ui/extra.rs").exists());
}

#[test]
fn update_enables_new_item_features() {
    let dir = project("update-features");
    feature_registry(&dir, &[("featured", r#"["icons"]"#)]);
    dir.write(
        "Cargo.toml",
        "[package]\nname = \"test-app\"\nversion = \"0.1.0\"\n\n[dependencies]\nrui = \"0.1\"\n",
    );
    let (code, _, _) = run(dir.path(), &["add", "@test/featured"]);
    assert_eq!(code, 0);
    assert!(dir.read("Cargo.toml").contains("\"icons\""));

    // Upstream 0.2.0 requests an additional feature.
    dir.write(
        "reg/items/featured.json",
        r#"{"name":"featured","type":"component","version":"0.2.0","features":["icons","markdown"],"files":[{"path":"featured.rs","target":"src/ui/featured.rs"}]}"#,
    );
    let (code, text, json) = run(dir.path(), &["update", "@test/featured"]);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("added features: markdown"), "{text}");
    let cargo = dir.read("Cargo.toml");
    assert!(cargo.contains("\"markdown\""), "{cargo}");
    let added: Vec<&str> = json
        .get("features")
        .and_then(|features| features.get("added"))
        .and_then(Json::as_array)
        .expect("added")
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert_eq!(added, ["markdown"]);

    // An uneditable dependency form prints the manual instruction.
    let dir = project("update-features-manual");
    feature_registry(&dir, &[("featured", r#"["icons"]"#)]);
    let manifest = "[package]\nname = \"test-app\"\nversion = \"0.1.0\"\n\n[dependencies]\nrui = { workspace = true }\n";
    dir.write("Cargo.toml", manifest);
    let (code, _, _) = run(dir.path(), &["add", "@test/featured"]);
    assert_eq!(code, 0);
    let (code, text, _) = run(dir.path(), &["update", "@test/featured"]);
    assert_eq!(code, 0, "{text}");
    assert_eq!(dir.read("Cargo.toml"), manifest);
    assert!(text.contains("Cargo.toml left unchanged"), "{text}");
    assert!(
        text.contains("rui = { workspace = true, features = [\"icons\"] }"),
        "{text}"
    );
}

#[test]
fn search_finds_embedded_and_namespace_items() {
    let dir = project("search");
    test_registry(&dir);
    add_namespace(&dir);
    let (code, text, json) = run(dir.path(), &["search", "dep", "--json"]);
    assert_eq!(code, 0, "{text}");
    let matches = json
        .get("matches")
        .and_then(Json::as_array)
        .expect("matches");
    let names: Vec<&str> = matches
        .iter()
        .filter_map(|m| m.get("name").and_then(Json::as_str))
        .collect();
    assert!(names.contains(&"dep"), "{names:?}");
    assert!(text.contains("@test"));

    // Unknown namespace is a warning, not a failure.
    dir.write(
        "rui.toml",
        &format!(
            "{}\n[registries]\nbroken = \"missing-dir\"\n",
            dir.read("rui.toml")
        ),
    );
    let (code, _, json) = run(dir.path(), &["search", "dep", "--json"]);
    assert_eq!(code, 0);
    let warnings = json
        .get("warnings")
        .and_then(Json::as_array)
        .expect("warnings");
    assert!(!warnings.is_empty());
}

#[test]
fn search_lists_the_settings_page_block() {
    let dir = project("search-settings");
    let (code, text, json) = run(dir.path(), &["search", "settings", "--json"]);
    assert_eq!(code, 0, "{text}");
    let matches = json
        .get("matches")
        .and_then(Json::as_array)
        .expect("matches");
    let block = matches
        .iter()
        .find(|m| m.get("name").and_then(Json::as_str) == Some("settings-page"))
        .unwrap_or_else(|| panic!("settings-page not listed: {text}"));
    assert_eq!(block.get("source").and_then(Json::as_str), Some("registry"));
    assert_eq!(block.get("type").and_then(Json::as_str), Some("block"));
}

#[test]
fn registry_build_produces_hostable_registry_and_roundtrips() {
    let dir = project("build");
    test_registry(&dir);
    let (code, text, _) = run(dir.path(), &["registry", "build", "reg", "--out", "dist"]);
    assert_eq!(code, 0, "{text}");
    assert!(dir.join("dist/index.json").is_file());
    assert!(dir.join("dist/registry-item.schema.json").is_file());
    let item = dir.read("dist/dep.json");
    let item = Json::parse(&item).expect("item json");
    let files = item.get("files").and_then(Json::as_array).expect("files");
    assert_eq!(
        files[0].get("content").and_then(Json::as_str),
        Some("// dep v1\npub fn dep() {}\n")
    );

    // The built registry is usable as a namespace source.
    let manifest = dir.read("rui.toml");
    dir.write(
        "rui.toml",
        &format!("{manifest}\n[registries]\nbuilt = \"dist\"\n"),
    );
    let (code, text, _) = run(dir.path(), &["add", "@built/parent"]);
    assert_eq!(code, 0, "{text}");
    assert!(dir.join("src/ui/parent.rs").is_file());
    assert!(dir.join("src/ui/dep.rs").is_file());
}

#[test]
fn registry_build_dry_run_validates_only() {
    let dir = project("build-dry");
    test_registry(&dir);
    let (code, _, _) = run(
        dir.path(),
        &["registry", "build", "reg", "--out", "dist", "--dry-run"],
    );
    assert_eq!(code, 0);
    assert!(!dir.join("dist").exists());
}

#[test]
fn theme_import_merges_css_and_keeps_existing() {
    let dir = project("theme-import");
    dir.write(
        "globals.css",
        ":root {\n  --brand: #112233;\n  --background: #ffffff;\n}\n.dark {\n  --brand: #332211;\n}\n",
    );
    let (code, text, json) = run(dir.path(), &["theme", "import", "globals.css", "--json"]);
    assert_eq!(code, 0, "{text}");
    let theme = dir.read("theme.toml");
    assert!(theme.contains("brand = \"#112233\""), "{theme}");
    assert!(theme.contains("brand = \"#332211\""), "{theme}");
    // Existing tokens are kept, not duplicated.
    assert_eq!(theme.matches("background = ").count(), 2); // light + dark from init
    let kept = json.get("kept").and_then(Json::as_array).expect("kept");
    assert!(!kept.is_empty());
}

#[test]
fn explain_rui0042_and_unknown_codes() {
    let dir = TempDir::new("explain");
    let (code, text, json) = run(dir.path(), &["explain", "RUI0042", "--json"]);
    assert_eq!(code, 0, "{text}");
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0042"));
    assert!(text.contains("target path leaves the project"));

    // Unassigned code names its range owner.
    let (code, _, json) = run(dir.path(), &["explain", "RUI2000", "--json"]);
    assert_eq!(code, 1);
    let message = json.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(message.contains("rui-core"), "{message}");

    // Malformed code.
    let (code, _, _) = run(dir.path(), &["explain", "NOPE"]);
    assert_eq!(code, 1);
}

#[test]
fn json_output_is_stable_and_parseable_for_every_command() {
    let dir = project("json-schema");
    test_registry(&dir);
    add_namespace(&dir);
    for command in [
        vec!["init", "--json", "--force"],
        vec!["add", "button", "--json"],
        vec!["diff", "--json"],
        vec!["update", "button", "--json"],
        vec!["search", "button", "--json"],
        vec!["registry", "build", "reg", "--json", "--dry-run"],
        vec!["explain", "RUI0042", "--json"],
        vec!["theme", "import", "missing.css", "--json"],
        vec!["screenshot", "--json"],
        vec!["frobnicate", "--json"],
    ] {
        let (code, text, _) = run(dir.path(), &command);
        let json = Json::parse(text.trim())
            .unwrap_or_else(|error| panic!("{command:?} produced invalid json: {error}\n{text}"));
        assert!(
            json.get("ok").is_some() || json.get("name").is_some(),
            "{command:?} lacks ok field: {text}"
        );
        if code != 0 {
            assert!(
                json.get("code").is_some(),
                "{command:?} error lacks code: {text}"
            );
        }
    }
}

#[test]
fn commands_are_repeatable() {
    let dir = project("repeat");
    test_registry(&dir);
    add_namespace(&dir);

    // add twice: second run is a no-op with identical file content.
    let (code, _, _) = run(dir.path(), &["add", "@test/parent"]);
    assert_eq!(code, 0);
    let first = dir.read("src/ui/parent.rs");
    let (code, text, _) = run(dir.path(), &["add", "@test/parent"]);
    assert_eq!(code, 0);
    assert!(text.contains("unchanged"), "{text}");
    assert_eq!(dir.read("src/ui/parent.rs"), first);

    // update twice: second run is a no-op.
    let (code, _, _) = run(dir.path(), &["update", "@test/parent"]);
    assert_eq!(code, 0);
    let (code, _, _) = run(dir.path(), &["update", "@test/parent"]);
    assert_eq!(code, 0);
    assert_eq!(dir.read("src/ui/parent.rs"), first);

    // dry-run twice produces identical output and changes nothing.
    let lock_before = dir.read(".rui/lock.json");
    let (_, first_dry, _) = run(dir.path(), &["add", "@test/tokened", "--dry-run", "--json"]);
    let (_, second_dry, _) = run(dir.path(), &["add", "@test/tokened", "--dry-run", "--json"]);
    assert_eq!(first_dry, second_dry);
    assert_eq!(dir.read(".rui/lock.json"), lock_before);
    assert!(!dir.join("src/ui/tokened.rs").exists());
}

#[test]
fn direct_path_and_url_references_work() {
    let dir = project("direct");
    test_registry(&dir);
    // Direct path to an item document.
    let (code, text, _) = run(dir.path(), &["add", "reg/items/dep.json"]);
    assert_eq!(code, 0, "{text}");
    assert!(dir.join("src/ui/dep.rs").is_file());
    let lock = dir.read(".rui/lock.json");
    assert!(lock.contains("reg/items/dep.json"), "{lock}");
}

#[test]
fn url_registry_over_localhost_works() {
    if !curl_available() {
        eprintln!("skipping url_registry_over_localhost_works: curl not available");
        return;
    }
    let dir = project("url");
    test_registry(&dir);
    // URL registries must inline file content.
    let inline = Json::object(vec![
        ("name".to_string(), Json::string("dep")),
        ("type".to_string(), Json::string("component")),
        ("version".to_string(), Json::string("0.1.0")),
        (
            "files".to_string(),
            Json::array(vec![Json::object(vec![
                ("path".to_string(), Json::string("dep.rs")),
                ("target".to_string(), Json::string("src/ui/dep.rs")),
                (
                    "content".to_string(),
                    Json::string("// dep v1\npub fn dep() {}\n"),
                ),
            ])]),
        ),
    ]);
    let index = Json::object(vec![
        ("schema".to_string(), Json::from(1_u64)),
        (
            "items".to_string(),
            Json::array(vec![Json::object(vec![
                ("name".to_string(), Json::string("dep")),
                ("item".to_string(), Json::string("items/dep.json")),
            ])]),
        ),
    ]);
    let server = TestServer::start(vec![
        ("/index.json".to_string(), index.to_string()),
        ("/items/dep.json".to_string(), inline.to_string()),
    ]);
    let manifest = dir.read("rui.toml");
    dir.write(
        "rui.toml",
        &format!(
            "{manifest}\n[registries]\nweb = \"{}/index.json\"\n",
            server.url()
        ),
    );
    let (code, text, _) = run(dir.path(), &["add", "@web/dep"]);
    assert_eq!(code, 0, "{text}");
    let copied = dir.read("src/ui/dep.rs");
    assert!(copied.starts_with("// src/ui/dep.rs — rui-registry name=dep"));
    assert!(copied.ends_with("// dep v1\npub fn dep() {}\n"));
}

#[test]
fn embedded_registry_matches_disk() {
    // The embedded copy is compiled from registry/; this guards drift.
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let on_disk = std::fs::read_to_string(manifest_dir.join("../../registry/index.json"))
        .expect("registry/index.json");
    let on_disk = Json::parse(&on_disk).expect("index json");
    let disk_names: Vec<&str> = on_disk
        .get("items")
        .and_then(Json::as_array)
        .expect("items")
        .iter()
        .filter_map(|item| item.get("name").and_then(Json::as_str))
        .collect();

    let dir = TempDir::new("embedded-drift");
    let (code, _, json) = run(dir.path(), &["search", "", "--json"]);
    assert_eq!(code, 0);
    let matches = json
        .get("matches")
        .and_then(Json::as_array)
        .expect("matches");
    let mut embedded_names: Vec<&str> = matches
        .iter()
        .filter(|m| m.get("source").and_then(Json::as_str) == Some("registry"))
        .filter_map(|m| m.get("name").and_then(Json::as_str))
        .collect();
    embedded_names.sort_unstable();
    let mut disk_names = disk_names;
    disk_names.sort_unstable();
    assert_eq!(embedded_names, disk_names);
}

#[test]
fn embedded_registry_items_pass_schema_validation() {
    // `registry build --dry-run` validates every item document of the real
    // registry/ folder against the registry-item schema and reads each
    // referenced file; a dry run writes nothing.
    let dir = project("schema-check");
    let registry = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../registry")
        .canonicalize()
        .expect("registry dir");
    let source = registry.display().to_string();
    let (code, text, json) = run(
        dir.path(),
        &["registry", "build", &source, "--dry-run", "--json"],
    );
    assert_eq!(code, 0, "{text}");
    let items = json.get("items").and_then(Json::as_array).expect("items");
    let names: Vec<&str> = items.iter().filter_map(Json::as_str).collect();
    let expected = registry_index_names();
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_eq!(names, expected);
    assert!(
        !registry.join("dist").exists(),
        "a dry run must not write into the registry folder"
    );
}

#[test]
fn usage_errors_exit_2() {
    let dir = TempDir::new("usage");
    for command in [
        vec!["add"],
        vec!["update"],
        vec!["search"],
        vec!["explain"],
        vec!["registry"],
        vec!["registry", "build"],
        vec!["theme"],
        vec!["frobnicate"],
    ] {
        let (code, _, json) = run(dir.path(), &command);
        assert_eq!(code, 2, "{command:?}");
        assert_eq!(json.get("code").and_then(Json::as_str), Some("USAGE"));
    }
}

#[test]
fn dev_without_a_cargo_project_answers_rui0032() {
    let dir = TempDir::new("dev-empty");
    let (code, _, json) = run(dir.path(), &["dev", "--json", "--dry-run"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0032"));
}

#[test]
fn theme_import_warnings_go_to_stderr_and_do_not_fail() {
    let dir = project("theme-warn");
    dir.write(
        "globals.css",
        "@theme {\n  --color-broken: nope;\n  --color-ok: #112233;\n}\n",
    );
    // Library level: warnings ride on CommandOutput.stderr, exit code 0.
    let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
    full.extend(args(&["theme", "import", "globals.css"]));
    let output = cargo_rui::execute(&full);
    assert_eq!(output.exit_code, 0, "{}", output.text);
    assert!(
        output.stderr.contains("--color-broken"),
        "{}",
        output.stderr
    );
    assert!(!output.text.contains("warning:"), "{}", output.text);
    let warnings = output
        .json
        .get("warnings")
        .and_then(Json::as_array)
        .expect("warnings");
    assert_eq!(warnings.len(), 1);
    assert!(dir.read("theme.toml").contains("ok = \"#112233\""));

    // Binary level: warnings are printed on stderr, result on stdout.
    let binary = env!("CARGO_BIN_EXE_cargo-rui");
    let result = std::process::Command::new(binary)
        .args([
            "--dir",
            &dir.path().display().to_string(),
            "theme",
            "import",
            "globals.css",
        ])
        .output()
        .expect("run binary");
    assert!(result.status.success());
    let stderr = String::from_utf8_lossy(&result.stderr);
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(stderr.contains("--color-broken"), "{stderr}");
    assert!(!stdout.contains("warning:"), "{stdout}");
    assert!(stdout.contains("added"), "{stdout}");
}

#[test]
fn add_refusal_shows_the_local_diff() {
    let dir = project("add-diff");
    let (code, _, _) = run(dir.path(), &["add", "button"]);
    assert_eq!(code, 0);
    let copied = dir.read("src/ui/button.rs");
    let header_end = copied.find('\n').expect("header") + 1;
    dir.write(
        "src/ui/button.rs",
        &format!(
            "{}// local edit\n{}",
            &copied[..header_end],
            &copied[header_end..]
        ),
    );
    let (code, _, json) = run(dir.path(), &["add", "button", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0007"));
    let message = json.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(
        message.contains("--- a/src/ui/button.rs (local)"),
        "{message}"
    );
    assert!(
        message.contains("+++ b/src/ui/button.rs (registry button@0.1.0)"),
        "{message}"
    );
    assert!(message.contains("-// local edit"), "{message}");
    assert!(message.contains("cargo rui update"), "{message}");
    // The local file is untouched.
    assert!(dir.read("src/ui/button.rs").contains("// local edit"));
}

#[test]
fn add_failure_leaves_no_half_installed_component() {
    let dir = project("add-atomic");
    // Two files: the first is writable, the second targets a path whose
    // parent exists as a regular file, so staging it must fail.
    dir.write(
        "reg/index.json",
        r#"{"schema":1,"items":[{"name":"pair","item":"items/pair.json"}]}"#,
    );
    dir.write(
        "reg/items/pair.json",
        r#"{"name":"pair","type":"component","version":"0.1.0","files":[{"path":"a.rs","target":"src/ui/a.rs"},{"path":"b.rs","target":"src/ui/blocked/b.rs"}]}"#,
    );
    dir.write("reg/items/a.rs", "// a\n");
    dir.write("reg/items/b.rs", "// b\n");
    dir.write("src/ui/blocked", "i am a file, not a directory\n");
    add_namespace(&dir);

    let (code, _, json) = run(dir.path(), &["add", "@test/pair", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0016"));
    // Nothing was committed: no component file, no original, no lock entry.
    assert!(!dir.join("src/ui/a.rs").exists());
    assert!(!dir.join(".rui/original/pair/src/ui/a.rs").exists());
    assert!(!dir.join(".rui/lock.json").exists());
    // No staged temporary files were left behind.
    for entry in std::fs::read_dir(dir.join("src/ui")).expect("ui dir") {
        let name = entry
            .expect("entry")
            .file_name()
            .to_string_lossy()
            .into_owned();
        assert!(!name.contains(".rui-tmp-"), "leftover temp file {name}");
    }
}

#[test]
fn add_confines_writes_to_the_component_directory() {
    let dir = project("add-uidir");
    test_registry(&dir);
    // Custom component directory.
    let manifest = dir
        .read("rui.toml")
        .replace("dir = \"src/ui\"", "dir = \"ui\"");
    dir.write("rui.toml", &manifest);
    add_namespace(&dir);

    // The default target location is rebased onto the custom ui dir.
    let (code, text, _) = run(dir.path(), &["add", "@test/dep"]);
    assert_eq!(code, 0, "{text}");
    assert!(dir.join("ui/dep.rs").is_file());
    assert!(!dir.join("src/ui/dep.rs").exists());

    // A plain target is relative to the component directory.
    dir.write(
        "reg/items/dep.json",
        r#"{"name":"dep","type":"component","version":"0.1.0","files":[{"path":"dep.rs","target":"plain.rs"}]}"#,
    );
    let (code, _, _) = run(dir.path(), &["add", "@test/dep", "--force"]);
    assert_eq!(code, 0);
    assert!(dir.join("ui/plain.rs").is_file());

    // A target cannot escape the component directory lexically.
    dir.write(
        "reg/items/dep.json",
        r#"{"name":"dep","type":"component","version":"0.1.0","files":[{"path":"dep.rs","target":"../escape.rs"}]}"#,
    );
    let (code, _, json) = run(dir.path(), &["add", "@test/dep", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0042"));
    assert!(!dir.join("escape.rs").exists());
}

#[test]
fn unreachable_url_gives_a_clear_error() {
    if !curl_available() {
        eprintln!("skipping unreachable_url_gives_a_clear_error: curl not available");
        return;
    }
    let dir = project("url-down");
    // Bind a port and release it so nothing listens there.
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.local_addr().expect("addr").port()
    };
    let manifest = dir.read("rui.toml");
    dir.write(
        "rui.toml",
        &format!("{manifest}\n[registries]\ndown = \"http://127.0.0.1:{port}/index.json\"\n"),
    );
    let (code, _, json) = run(dir.path(), &["add", "@down/dep", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0004"));
    let message = json.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(message.contains("fetching"), "{message}");
    assert!(message.contains(&port.to_string()), "{message}");
}

#[test]
fn dependency_cycle_errors_clearly() {
    let dir = project("cycle");
    dir.write(
        "reg/index.json",
        r#"{"schema":1,"items":[{"name":"a","item":"items/a.json"},{"name":"b","item":"items/b.json"}]}"#,
    );
    dir.write(
        "reg/items/a.json",
        r#"{"name":"a","type":"component","registry_dependencies":["b"],"files":[{"path":"a.rs","target":"src/ui/a.rs"}]}"#,
    );
    dir.write(
        "reg/items/b.json",
        r#"{"name":"b","type":"component","registry_dependencies":["a"],"files":[{"path":"b.rs","target":"src/ui/b.rs"}]}"#,
    );
    dir.write("reg/items/a.rs", "// a\n");
    dir.write("reg/items/b.rs", "// b\n");
    add_namespace(&dir);
    let (code, _, json) = run(dir.path(), &["add", "@test/a", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0012"));
    let message = json.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(message.contains("cycle"), "{message}");
    assert!(!dir.join("src/ui/a.rs").exists());
    assert!(!dir.join("src/ui/b.rs").exists());
}

#[test]
fn dependency_order_is_deterministic() {
    let dir = project("order");
    dir.write(
        "reg/index.json",
        r#"{"schema":1,"items":[
            {"name":"base","item":"items/base.json"},
            {"name":"left","item":"items/left.json"},
            {"name":"right","item":"items/right.json"},
            {"name":"top","item":"items/top.json"}
        ]}"#,
    );
    for (name, deps) in [
        ("base", ""),
        ("left", r#","registry_dependencies":["base"]"#),
        ("right", r#","registry_dependencies":["base"]"#),
        ("top", r#","registry_dependencies":["left","right"]"#),
    ] {
        dir.write(
            &format!("reg/items/{name}.json"),
            &format!(
                r#"{{"name":"{name}","type":"component"{deps},"files":[{{"path":"{name}.rs","target":"src/ui/{name}.rs"}}]}}"#
            ),
        );
        dir.write(&format!("reg/items/{name}.rs"), &format!("// {name}\n"));
    }
    add_namespace(&dir);

    let expected = vec!["base", "left", "right", "top"];
    for _ in 0..2 {
        let (code, _, json) = run(dir.path(), &["add", "@test/top", "--json", "--force"]);
        assert_eq!(code, 0);
        let names: Vec<&str> = json
            .get("items")
            .and_then(Json::as_array)
            .expect("items")
            .iter()
            .filter_map(|item| item.get("name").and_then(Json::as_str))
            .collect();
        assert_eq!(names, expected);
    }
}

#[test]
fn user_input_never_panics() {
    let dir = project("panic-battery");
    // Malformed and hostile inputs must produce errors, never panics.
    // A panic in any of these fails the test run.
    let long_name = "x".repeat(10_000);
    let batteries: Vec<Vec<&str>> = vec![
        vec!["add", ""],
        vec!["add", "@"],
        vec!["add", "@/"],
        vec!["add", "@ns/"],
        vec!["add", "../../etc/passwd"],
        vec!["add", "https://"],
        vec!["add", "http://"],
        vec!["add", "https://exa mple.com/x.json"],
        vec!["add", "\u{0000}"],
        vec!["add", long_name.as_str()],
        vec!["diff", "../../etc"],
        vec!["update", "@unknown/x"],
        vec!["search", "\u{0000}"],
        vec!["explain", ""],
        vec!["explain", "RUI"],
        vec!["explain", "RUI99999999999999999999"],
        vec!["explain", "rui0042"],
        vec!["registry", "build", "/nonexistent/dir"],
        vec!["registry", "build", ""],
        vec!["theme", "import", "/nonexistent.css"],
        vec!["theme", "import", ""],
        vec!["--dir"],
        vec!["registry", "build", "reg", "--out"],
    ];
    for battery in batteries {
        let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
        full.extend(args(&battery));
        let output = cargo_rui::execute(&full);
        // Search may legitimately succeed with zero matches; a lowercase
        // explain code is normalized and succeeds.
        let may_succeed =
            battery[0] == "search" || (battery[0] == "explain" && battery[1] == "rui0042");
        assert!(
            output.exit_code != 0 || may_succeed,
            "{battery:?} unexpectedly succeeded: {}",
            output.text
        );
    }
    // Lowercase codes are accepted (normalized to uppercase).
    let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
    full.extend(args(&["explain", "rui0042"]));
    assert_eq!(cargo_rui::execute(&full).exit_code, 0);

    // A corrupt lock file is an error, not a panic.
    dir.write(".rui/lock.json", "{not json");
    let (code, _, json) = run(dir.path(), &["diff", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0006"));

    // A corrupt rui.toml is an error, not a panic.
    dir.write("rui.toml", "not = [valid");
    let (code, _, json) = run(dir.path(), &["add", "button", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0001"));
}

#[test]
fn add_rejects_injected_crate_version() {
    // Review A.1: a crate version must not be able to smuggle TOML syntax
    // into Cargo.toml.
    let dir = project("add-inject");
    dir.write(
        "reg/index.json",
        r#"{"schema":1,"items":[{"name":"inject","item":"items/inject.json"}]}"#,
    );
    dir.write(
        "reg/items/inject.json",
        r#"{"name":"inject","type":"component","version":"0.1.0","crates":["rui-primitives@0.1\"\nevil = \"1"],"files":[{"path":"inject.rs","target":"src/ui/inject.rs"}]}"#,
    );
    dir.write("reg/items/inject.rs", "// inject\n");
    add_namespace(&dir);
    let cargo_before = dir.read("Cargo.toml");
    let (code, _, json) = run(dir.path(), &["add", "@test/inject", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0005"));
    assert_eq!(dir.read("Cargo.toml"), cargo_before);
    assert!(!dir.read("Cargo.toml").contains("evil"));
    assert!(!dir.join("src/ui/inject.rs").exists());
}

#[test]
fn add_refuses_unknown_rui_prefixed_crate() {
    // Review A.2: a `rui-*` prefix alone is not enough; only the fixed
    // workspace crate list is allowed.
    let dir = project("add-impostor");
    dir.write(
        "reg/index.json",
        r#"{"schema":1,"items":[{"name":"impostor","item":"items/impostor.json"}]}"#,
    );
    dir.write(
        "reg/items/impostor.json",
        r#"{"name":"impostor","type":"component","version":"0.1.0","crates":["rui-impostor@0.1"],"files":[{"path":"impostor.rs","target":"src/ui/impostor.rs"}]}"#,
    );
    dir.write("reg/items/impostor.rs", "// impostor\n");
    add_namespace(&dir);
    let (code, _, json) = run(dir.path(), &["add", "@test/impostor", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0013"));
    assert!(!dir.read("Cargo.toml").contains("impostor"));
    assert!(!dir.join("src/ui/impostor.rs").exists());
}

#[test]
fn add_rejects_token_names_with_control_characters() {
    // Review A.3: token names are restricted to the bare-key charset.
    let dir = project("add-tokenname");
    dir.write(
        "reg/index.json",
        r#"{"schema":1,"items":[{"name":"badtoken","item":"items/badtoken.json"}]}"#,
    );
    dir.write(
        "reg/items/badtoken.json",
        "{\"name\":\"badtoken\",\"type\":\"component\",\"version\":\"0.1.0\",\"files\":[{\"path\":\"b.rs\",\"target\":\"src/ui/b.rs\"}],\"tokens\":{\"light\":{\"bad\\nname\":\"#112233\"}}}",
    );
    dir.write("reg/items/b.rs", "// b\n");
    add_namespace(&dir);
    let theme_before = dir.read("theme.toml");
    let (code, _, json) = run(dir.path(), &["add", "@test/badtoken", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0011"));
    assert_eq!(dir.read("theme.toml"), theme_before);
    assert!(!dir.join("src/ui/b.rs").exists());
}

#[test]
fn url_redirect_to_remote_http_is_refused() {
    // Review A.4: a loopback http registry must not redirect to a remote
    // http host.
    if !curl_available() {
        eprintln!("skipping url_redirect_to_remote_http_is_refused: curl not available");
        return;
    }
    let dir = project("url-redirect-evil");
    let server = TestServer::start_routes(vec![Route::redirect(
        "/index.json",
        "http://192.0.2.1/index.json",
    )]);
    let manifest = dir.read("rui.toml");
    dir.write(
        "rui.toml",
        &format!(
            "{manifest}\n[registries]\nweb = \"{}/index.json\"\n",
            server.url()
        ),
    );
    let (code, _, json) = run(dir.path(), &["add", "@web/dep", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0009"));
    assert!(!dir.join("src/ui/dep.rs").exists());
}

#[test]
fn url_redirect_within_loopback_is_followed() {
    // Review A.4: redirects that stay within the policy are followed.
    if !curl_available() {
        eprintln!("skipping url_redirect_within_loopback_is_followed: curl not available");
        return;
    }
    let dir = project("url-redirect-ok");
    let index = Json::object(vec![
        ("schema".to_string(), Json::from(1_u64)),
        (
            "items".to_string(),
            Json::array(vec![Json::object(vec![
                ("name".to_string(), Json::string("dep")),
                ("item".to_string(), Json::string("items/dep.json")),
            ])]),
        ),
    ]);
    let inline = Json::object(vec![
        ("name".to_string(), Json::string("dep")),
        ("type".to_string(), Json::string("component")),
        ("version".to_string(), Json::string("0.1.0")),
        (
            "files".to_string(),
            Json::array(vec![Json::object(vec![
                ("path".to_string(), Json::string("dep.rs")),
                ("target".to_string(), Json::string("src/ui/dep.rs")),
                (
                    "content".to_string(),
                    Json::string("// dep v1\npub fn dep() {}\n"),
                ),
            ])]),
        ),
    ]);
    let server = TestServer::start_routes(vec![
        Route::redirect("/index.json", "/real/index.json"),
        Route::ok("/real/index.json", index.to_string()),
        Route::ok("/items/dep.json", inline.to_string()),
    ]);
    let manifest = dir.read("rui.toml");
    dir.write(
        "rui.toml",
        &format!(
            "{manifest}\n[registries]\nweb = \"{}/index.json\"\n",
            server.url()
        ),
    );
    let (code, text, _) = run(dir.path(), &["add", "@web/dep"]);
    assert_eq!(code, 0, "{text}");
    assert!(dir.read("src/ui/dep.rs").contains("pub fn dep() {}"));
}

#[test]
fn oversized_streamed_response_is_cut_off() {
    // Review A.4: the response is capped while reading, not after the whole
    // body was buffered — here without a Content-Length header.
    if !curl_available() {
        eprintln!("skipping oversized_streamed_response_is_cut_off: curl not available");
        return;
    }
    let dir = project("url-oversized");
    let big = "x".repeat(4 * 1024 * 1024 + 1);
    let server = TestServer::start_routes(vec![Route::streamed("/index.json", big)]);
    let manifest = dir.read("rui.toml");
    dir.write(
        "rui.toml",
        &format!(
            "{manifest}\n[registries]\nweb = \"{}/index.json\"\n",
            server.url()
        ),
    );
    let (code, _, json) = run(dir.path(), &["add", "@web/dep", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0010"));
}

#[test]
fn dependency_chain_beyond_the_limit_is_refused() {
    // Review A.5: resolution depth and item count are capped.
    let dir = project("add-depthlimit");
    let mut items = String::new();
    for index in 0..20 {
        if index > 0 {
            items.push(',');
        }
        items.push_str(&format!(
            "{{\"name\":\"n{index}\",\"item\":\"items/n{index}.json\"}}"
        ));
    }
    dir.write(
        "reg/index.json",
        &format!("{{\"schema\":1,\"items\":[{items}]}}"),
    );
    for index in 0..20 {
        let deps = if index < 19 {
            format!(",\"registry_dependencies\":[\"n{}\"]", index + 1)
        } else {
            String::new()
        };
        dir.write(
            &format!("reg/items/n{index}.json"),
            &format!(
                "{{\"name\":\"n{index}\",\"type\":\"component\"{deps},\"files\":[{{\"path\":\"n{index}.rs\",\"target\":\"src/ui/n{index}.rs\"}}]}}"
            ),
        );
        dir.write(&format!("reg/items/n{index}.rs"), &format!("// n{index}\n"));
    }
    add_namespace(&dir);
    let (code, _, json) = run(dir.path(), &["add", "@test/n0", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0020"));
    assert!(!dir.join("src/ui/n0.rs").exists());
}

#[test]
fn search_output_strips_terminal_escapes() {
    // Review A.7: control characters from registry text never reach the
    // terminal.
    let dir = project("search-escapes");
    dir.write(
        "reg/index.json",
        "{\"schema\":1,\"items\":[{\"name\":\"dep\",\"item\":\"items/dep.json\",\"description\":\"x\\u001b[31mred\\u001b[0m\"}]}",
    );
    dir.write(
        "reg/items/dep.json",
        r#"{"name":"dep","type":"component","files":[{"path":"dep.rs","target":"src/ui/dep.rs"}]}"#,
    );
    dir.write("reg/items/dep.rs", "// dep\n");
    add_namespace(&dir);
    let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
    full.extend(args(&["search", ""]));
    let output = cargo_rui::execute(&full);
    assert_eq!(output.exit_code, 0);
    assert!(!output.text.contains('\u{1b}'), "{:?}", output.text);
    assert!(output.text.contains("x [31mred [0m"), "{}", output.text);
    // JSON output escapes control characters instead of emitting them raw.
    let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
    full.extend(args(&["search", "", "--json"]));
    let output = cargo_rui::execute(&full);
    assert!(!output.text.contains('\u{1b}'), "{:?}", output.text);
}

#[test]
fn add_stores_qualified_source_and_update_reloads_from_it() {
    // Review B.8: a dependency resolved against `@acme` must be stored as
    // `@acme/button`, so diff/update reload from acme, not from the
    // embedded registry that also has a `button`.
    let dir = project("add-qualified");
    dir.write(
        "acme-reg/index.json",
        r#"{"schema":1,"items":[
            {"name":"button","item":"items/button.json"},
            {"name":"card","item":"items/card.json"}
        ]}"#,
    );
    dir.write(
        "acme-reg/items/button.json",
        r#"{"name":"button","type":"component","version":"0.1.0","files":[{"path":"button.rs","target":"src/ui/button.rs"}]}"#,
    );
    dir.write("acme-reg/items/button.rs", "// acme button v1\n");
    dir.write(
        "acme-reg/items/card.json",
        r#"{"name":"card","type":"component","version":"0.1.0","registry_dependencies":["button"],"files":[{"path":"card.rs","target":"src/ui/card.rs"}]}"#,
    );
    dir.write("acme-reg/items/card.rs", "// acme card\n");
    let manifest = dir.read("rui.toml");
    dir.write(
        "rui.toml",
        &format!("{manifest}\n[registries]\nacme = \"acme-reg\"\n"),
    );

    let (code, text, _) = run(dir.path(), &["add", "@acme/card"]);
    assert_eq!(code, 0, "{text}");
    // The dependency came from acme, not from the embedded registry.
    assert!(dir.read("src/ui/button.rs").contains("acme button v1"));
    assert!(!dir.read("src/ui/button.rs").contains("variants!"));
    let lock = dir.read(".rui/lock.json");
    let lock = Json::parse(&lock).expect("lock json");
    let button = lock
        .get("items")
        .and_then(|items| items.get("button"))
        .expect("button entry");
    assert_eq!(
        button.get("source").and_then(Json::as_str),
        Some("@acme/button"),
        "{lock}"
    );

    // Upstream acme publishes v2; update must merge acme's version.
    dir.write("acme-reg/items/button.rs", "// acme button v2\n");
    dir.write(
        "acme-reg/items/button.json",
        r#"{"name":"button","type":"component","version":"0.2.0","files":[{"path":"button.rs","target":"src/ui/button.rs"}]}"#,
    );
    let (code, text, _) = run(dir.path(), &["update", "button"]);
    assert_eq!(code, 0, "{text}");
    let updated = dir.read("src/ui/button.rs");
    assert!(updated.contains("acme button v2"), "{updated}");
    assert!(!updated.contains("variants!"), "{updated}");
}

#[test]
fn direct_path_item_with_unqualified_dependency_is_refused() {
    // Review B.9: items loaded from a direct path need fully qualified
    // registry_dependencies.
    let dir = project("add-direct-dep");
    test_registry(&dir);
    dir.write(
        "reg/items/needsdep.json",
        r#"{"name":"needsdep","type":"component","version":"0.1.0","registry_dependencies":["dep"],"files":[{"path":"needsdep.rs","target":"src/ui/needsdep.rs"}]}"#,
    );
    dir.write("reg/items/needsdep.rs", "// needsdep\n");
    let (code, _, json) = run(dir.path(), &["add", "reg/items/needsdep.json", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0019"));
    let message = json.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(message.contains("fully qualified"), "{message}");
    assert!(!dir.join("src/ui/needsdep.rs").exists());

    // A fully qualified (project-relative) path dependency works.
    dir.write(
        "reg/items/needsdep.json",
        r#"{"name":"needsdep","type":"component","version":"0.1.0","registry_dependencies":["reg/items/dep.json"],"files":[{"path":"needsdep.rs","target":"src/ui/needsdep.rs"}]}"#,
    );
    let (code, text, _) = run(dir.path(), &["add", "reg/items/needsdep.json"]);
    assert_eq!(code, 0, "{text}");
    assert!(dir.join("src/ui/needsdep.rs").is_file());
    assert!(dir.join("src/ui/dep.rs").is_file());
}

#[test]
fn add_refuses_same_item_name_from_two_sources() {
    // Review B.10: the lock file is keyed by item name, so two sources may
    // not provide the same name — against the lock and within one run.
    let dir = project("add-nameconflict");
    dir.write(
        "acme-reg/index.json",
        r#"{"schema":1,"items":[{"name":"button","item":"items/button.json"}]}"#,
    );
    dir.write(
        "acme-reg/items/button.json",
        r#"{"name":"button","type":"component","version":"0.1.0","files":[{"path":"button.rs","target":"src/ui/button.rs"}]}"#,
    );
    dir.write("acme-reg/items/button.rs", "// acme button\n");
    let manifest = dir.read("rui.toml");
    dir.write(
        "rui.toml",
        &format!("{manifest}\n[registries]\nacme = \"acme-reg\"\n"),
    );

    let (code, _, _) = run(dir.path(), &["add", "@acme/button"]);
    assert_eq!(code, 0);
    // Against the lock: the embedded `button` is refused.
    let (code, _, json) = run(dir.path(), &["add", "button", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0021"));
    assert!(dir.read("src/ui/button.rs").contains("acme button"));

    // Within one run: both sources at once are refused.
    let dir = project("add-nameconflict-run");
    dir.write(
        "acme-reg/index.json",
        r#"{"schema":1,"items":[{"name":"button","item":"items/button.json"}]}"#,
    );
    dir.write(
        "acme-reg/items/button.json",
        r#"{"name":"button","type":"component","version":"0.1.0","files":[{"path":"button.rs","target":"src/ui/button.rs"}]}"#,
    );
    dir.write("acme-reg/items/button.rs", "// acme button\n");
    let manifest = dir.read("rui.toml");
    dir.write(
        "rui.toml",
        &format!("{manifest}\n[registries]\nacme = \"acme-reg\"\n"),
    );
    let (code, _, json) = run(dir.path(), &["add", "@acme/button", "button", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0021"));
    assert!(!dir.join("src/ui/button.rs").exists());
}

#[test]
fn add_refuses_two_items_sharing_a_target_file() {
    // Review B.10: two items may not target the same file.
    let dir = project("add-targetconflict");
    dir.write(
        "reg/index.json",
        r#"{"schema":1,"items":[{"name":"one","item":"items/one.json"},{"name":"two","item":"items/two.json"}]}"#,
    );
    for name in ["one", "two"] {
        dir.write(
            &format!("reg/items/{name}.json"),
            &format!(
                "{{\"name\":\"{name}\",\"type\":\"component\",\"version\":\"0.1.0\",\"files\":[{{\"path\":\"{name}.rs\",\"target\":\"src/ui/shared.rs\"}}]}}"
            ),
        );
        dir.write(&format!("reg/items/{name}.rs"), &format!("// {name}\n"));
    }
    add_namespace(&dir);
    let (code, _, json) = run(dir.path(), &["add", "@test/one", "@test/two", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0021"));
    assert!(!dir.join("src/ui/shared.rs").exists());
}

#[test]
fn add_allowed_workspace_crate_adds_dependency_in_crlf_manifest() {
    // Review C.11: CRLF files stay CRLF and `[dependencies] # comment`
    // is recognized as the existing table. The reference components no longer
    // request crates because `rui` re-exports the primitives, so this uses a
    // test item to keep the crates mechanism covered.
    let dir = project("add-crlf");
    dir.write(
        "reg/index.json",
        r#"{"schema":1,"items":[{"name":"crated","type":"component","description":"uses a workspace crate","version":"0.1.0","item":"items/crated.json"}]}"#,
    );
    dir.write(
        "reg/items/crated.json",
        r#"{"name":"crated","type":"component","version":"0.1.0","crates":["rui-primitives@0.1"],"files":[{"path":"crated.rs","target":"src/ui/crated.rs"}]}"#,
    );
    dir.write("reg/items/crated.rs", "// crated\n");
    add_namespace(&dir);
    dir.write(
        "Cargo.toml",
        "[package]\r\nname = \"test-app\"\r\nversion = \"0.1.0\"\r\n\r\n[dependencies] # keep me\r\n",
    );
    let (code, text, _) = run(dir.path(), &["add", "@test/crated"]);
    assert_eq!(code, 0, "{text}");
    let cargo = dir.read("Cargo.toml");
    assert!(cargo.contains("# keep me"), "{cargo:?}");
    assert_eq!(cargo.matches("[dependencies]").count(), 1, "{cargo:?}");
    assert!(cargo.contains("rui-primitives = \"0.1\"\r\n"), "{cargo:?}");
    assert!(
        !cargo.replace("\r\n", "").contains('\n'),
        "bare LF leaked into CRLF file: {cargo:?}"
    );
}

#[test]
fn add_refuses_ambiguous_toml_edit_without_writing() {
    // Review C.11: an insertion point inside a multi-line string is
    // detected by parser verification and nothing is written.
    let dir = project("add-tomltrap");
    test_registry(&dir);
    add_namespace(&dir);
    dir.write(
        "theme.toml",
        "[color]\nbackground = \"#ffffff\"\nnote = \"\"\"\n[color.dark]\n\"\"\"\n",
    );
    let theme_before = dir.read("theme.toml");
    let (code, _, json) = run(dir.path(), &["add", "@test/tokened", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0022"));
    assert_eq!(dir.read("theme.toml"), theme_before);
    assert!(!dir.join("src/ui/tokened.rs").exists());
}

#[test]
fn update_refuses_unresolved_conflict_markers() {
    // Review D.13: a file that still carries conflict markers is refused
    // by name, before the up-to-date shortcut can hide it.
    let dir = project("update-unresolved");
    test_registry(&dir);
    add_namespace(&dir);
    let (code, _, _) = run(dir.path(), &["add", "@test/dep"]);
    assert_eq!(code, 0);

    // Produce a conflict.
    let copied = dir.read("src/ui/dep.rs");
    dir.write(
        "src/ui/dep.rs",
        &copied.replacen("pub fn dep() {}", "pub fn dep() { /* local */ }", 1),
    );
    dir.write(
        "reg/items/dep.rs",
        "// dep v1\npub fn dep() { /* upstream */ }\n",
    );
    dir.write(
        "reg/items/dep.json",
        r#"{"name":"dep","type":"component","version":"0.2.0","files":[{"path":"dep.rs","target":"src/ui/dep.rs"}]}"#,
    );
    let (code, _, _) = run(dir.path(), &["update", "@test/dep"]);
    assert_eq!(code, 4);
    assert!(dir.read("src/ui/dep.rs").contains("<<<<<<< local"));

    // The next update refuses instead of reporting up-to-date.
    let (code, _, json) = run(dir.path(), &["update", "@test/dep", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0023"));
    let message = json.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(message.contains("src/ui/dep.rs"), "{message}");
    assert!(dir.read("src/ui/dep.rs").contains("<<<<<<< local"));

    // After resolving the markers, update runs cleanly again.
    let conflicted = dir.read("src/ui/dep.rs");
    let header_end = conflicted.find('\n').expect("header") + 1;
    dir.write(
        "src/ui/dep.rs",
        &format!(
            "{}// dep v1\npub fn dep() {{ /* resolved */ }}\n",
            &conflicted[..header_end]
        ),
    );
    let (code, _, _) = run(dir.path(), &["update", "@test/dep"]);
    assert_eq!(code, 0);
    assert!(dir.read("src/ui/dep.rs").contains("resolved"));
}

#[test]
fn search_warnings_go_to_stderr_and_stay_in_json() {
    // Review E: search load warnings belong on stderr and in the JSON.
    let dir = project("search-warn");
    let manifest = dir.read("rui.toml");
    dir.write(
        "rui.toml",
        &format!("{manifest}\n[registries]\nbroken = \"missing-dir\"\n"),
    );
    let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
    full.extend(args(&["search", "button"]));
    let output = cargo_rui::execute(&full);
    assert_eq!(output.exit_code, 0, "{}", output.text);
    assert!(output.stderr.contains("warning:"), "{}", output.stderr);
    assert!(output.stderr.contains("broken"), "{}", output.stderr);
    assert!(!output.text.contains("warning:"), "{}", output.text);
    let warnings = output
        .json
        .get("warnings")
        .and_then(Json::as_array)
        .expect("warnings");
    assert!(!warnings.is_empty());
}

#[test]
fn lock_paths_are_project_relative_and_survive_a_move() {
    // Review round 3, point 3: path references are stored project-relative,
    // equivalent spellings agree, and diff/update keep working after the
    // project folder moves.
    let dir = project("lock-relative");
    dir.write(
        "items/card.json",
        r#"{"name":"card","type":"component","version":"0.1.0","files":[{"path":"card.rs","target":"src/ui/card.rs","content":"// card v1\n"}]}"#,
    );
    let (code, text, _) = run(dir.path(), &["add", "./items/card.json"]);
    assert_eq!(code, 0, "{text}");

    // The lock file and the file header do not contain the project root.
    let root_string = dir.path().display().to_string();
    let lock = dir.read(".rui/lock.json");
    assert!(!lock.contains(&root_string), "lock leaks the root: {lock}");
    assert!(lock.contains("\"./items/card.json\""), "{lock}");
    let copied = dir.read("src/ui/card.rs");
    assert!(
        copied.contains("source=./items/card.json"),
        "header leaks the root: {copied}"
    );
    assert!(!copied.contains(&root_string), "{copied}");

    // Equivalent spellings are the same reference: no RUI0021 conflict.
    let (code, _, json) = run(dir.path(), &["add", "items/card.json", "--json"]);
    assert_eq!(code, 0, "{json}");
    let absolute = dir.join("items/card.json");
    let (code, _, json) = run(
        dir.path(),
        &["add", &absolute.display().to_string(), "--json"],
    );
    assert_eq!(code, 0, "{json}");

    // Move the whole project folder: diff and update still work.
    let moved = dir.path().parent().expect("parent").join(format!(
        "{}-moved",
        dir.path().file_name().expect("name").to_string_lossy()
    ));
    std::fs::rename(dir.path(), &moved).expect("move project");
    let (code, text, _) = run(&moved, &["diff", "card"]);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("up to date"), "{text}");
    let (code, text, _) = run(&moved, &["update", "card"]);
    assert_eq!(code, 0, "{text}");
    let lock = std::fs::read_to_string(moved.join(".rui/lock.json")).expect("lock");
    assert!(
        !lock.contains(&moved.display().to_string()),
        "lock leaks the moved root: {lock}"
    );
    std::fs::remove_dir_all(&moved).expect("cleanup moved project");
}

fn curl_available() -> bool {
    std::process::Command::new("curl")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

/// One served route: status, extra headers, body, and whether a
/// Content-Length header is sent (streamed responses omit it).
struct Route {
    path: String,
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
    content_length: bool,
}

impl Route {
    fn ok(path: &str, body: String) -> Self {
        Self {
            path: path.to_string(),
            status: 200,
            headers: Vec::new(),
            body,
            content_length: true,
        }
    }

    fn redirect(path: &str, location: &str) -> Self {
        Self {
            path: path.to_string(),
            status: 302,
            headers: vec![("Location".to_string(), location.to_string())],
            body: String::new(),
            content_length: true,
        }
    }

    fn streamed(path: &str, body: String) -> Self {
        Self {
            path: path.to_string(),
            status: 200,
            headers: Vec::new(),
            body,
            content_length: false,
        }
    }
}

/// A minimal loopback HTTP server serving fixed responses.
struct TestServer {
    url: String,
    shutdown: std::sync::Arc<std::sync::atomic::AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl TestServer {
    fn start(routes: Vec<(String, String)>) -> Self {
        Self::start_routes(
            routes
                .into_iter()
                .map(|(path, body)| Route::ok(&path, body))
                .collect(),
        )
    }

    fn start_routes(routes: Vec<Route>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let shutdown = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = shutdown.clone();
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if flag.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(mut stream) = stream else { continue };
                let mut buffer = [0_u8; 4096];
                let Ok(read) = stream.read(&mut buffer) else {
                    continue;
                };
                let request = String::from_utf8_lossy(&buffer[..read]);
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
                let Some(route) = routes.iter().find(|route| route.path == path) else {
                    let response =
                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(response.as_bytes());
                    continue;
                };
                let reason = match route.status {
                    200 => "OK",
                    302 => "Found",
                    _ => "Status",
                };
                let mut response = format!("HTTP/1.1 {} {reason}\r\n", route.status);
                for (name, value) in &route.headers {
                    response.push_str(&format!("{name}: {value}\r\n"));
                }
                if route.content_length {
                    response.push_str(&format!("Content-Length: {}\r\n", route.body.len()));
                }
                response.push_str("Connection: close\r\n\r\n");
                response.push_str(&route.body);
                let _ = stream.write_all(response.as_bytes());
            }
        });
        Self {
            url: format!("http://127.0.0.1:{port}"),
            shutdown,
            handle: Some(handle),
        }
    }

    fn url(&self) -> &str {
        &self.url
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        // Unblock the accept loop.
        let _ = std::net::TcpStream::connect(self.url.replace("http://", ""));
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[test]
fn added_components_compile_in_an_offline_library_project() {
    let dir = TempDir::new("e2e-check");
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root");
    let rui_path = workspace
        .join("crates/rui")
        .display()
        .to_string()
        .replace('\\', "/");
    dir.write(
        "Cargo.toml",
        &format!(
            "[package]\nname = \"e2e-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nrui = {{ path = \"{rui_path}\" }}\n"
        ),
    );
    let (code, text, _) = run(dir.path(), &["init"]);
    assert_eq!(code, 0, "init failed: {text}");
    let (code, text, _) = run(
        dir.path(),
        &["add", "button", "card", "input", "switch", "tabs"],
    );
    assert_eq!(code, 0, "add failed: {text}");
    assert!(
        !dir.read("Cargo.toml").contains("rui-primitives"),
        "registry components must build on the rui facade alone"
    );
    // `add` wires every copied file into src/ui/mod.rs; only the crate
    // root module stays the project's job.
    let module = dir.read("src/ui/mod.rs");
    for name in ["button", "card", "input", "switch", "tabs"] {
        assert!(
            module.contains(&format!("pub mod {name};")),
            "missing pub mod {name}; in {module}"
        );
    }
    dir.write("src/lib.rs", "pub mod ui;\n");
    // Reuse one target directory across runs under the workspace target so the
    // dependency build is paid once.
    let target_dir = workspace.join("target/e2e-registry-target");
    let started = std::time::Instant::now();
    let output =
        std::process::Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .current_dir(dir.path())
            .args(["check", "--offline", "--lib"])
            .env("CARGO_TARGET_DIR", &target_dir)
            .output()
            .expect("run cargo check");
    let elapsed = started.elapsed();
    assert!(
        output.status.success(),
        "cargo check --offline failed after {:.1}s:\nstdout:\n{}\nstderr:\n{}",
        elapsed.as_secs_f32(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    eprintln!(
        "cargo check --offline for the five added components took {:.1}s",
        elapsed.as_secs_f32()
    );
}

#[test]
fn add_icon_enables_the_facade_feature_and_compiles_offline() {
    let dir = TempDir::new("e2e-icon");
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root");
    let rui_path = workspace
        .join("crates/rui")
        .display()
        .to_string()
        .replace('\\', "/");
    dir.write(
        "Cargo.toml",
        &format!(
            "[package]\nname = \"e2e-icon-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nrui = {{ path = \"{rui_path}\" }}\n"
        ),
    );
    let (code, text, _) = run(dir.path(), &["init"]);
    assert_eq!(code, 0, "init failed: {text}");
    let (code, text, _) = run(dir.path(), &["add", "icon"]);
    assert_eq!(code, 0, "add failed: {text}");
    let manifest = dir.read("Cargo.toml");
    assert!(
        manifest.contains("features = [\"icons\"]") && !manifest.contains("rui-icons"),
        "the facade feature must be the only change: {manifest}"
    );
    dir.write("src/lib.rs", "pub mod ui;\n");
    let output =
        std::process::Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .current_dir(dir.path())
            .args(["check", "--offline", "--lib"])
            .env(
                "CARGO_TARGET_DIR",
                workspace.join("target/e2e-registry-target"),
            )
            .output()
            .expect("run cargo check");
    assert!(
        output.status.success(),
        "cargo check --offline failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn add_settings_page_block_copies_dependencies_and_compiles_offline() {
    let dir = TempDir::new("e2e-settings-page");
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root");
    let rui_path = workspace
        .join("crates/rui")
        .display()
        .to_string()
        .replace('\\', "/");
    dir.write(
        "Cargo.toml",
        &format!(
            "[package]\nname = \"e2e-settings-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nrui = {{ path = \"{rui_path}\" }}\n"
        ),
    );
    let (code, text, _) = run(dir.path(), &["init"]);
    assert_eq!(code, 0, "init failed: {text}");
    // Adding only the block must pull in its five registry dependencies.
    let (code, text, _) = run(dir.path(), &["add", "settings-page"]);
    assert_eq!(code, 0, "add failed: {text}");
    for name in ["settings_page", "button", "card", "input", "switch", "tabs"] {
        assert!(
            dir.join(&format!("src/ui/{name}.rs")).is_file(),
            "missing copied file for {name}"
        );
    }
    let copied = dir.read("src/ui/settings_page.rs");
    assert!(
        copied.starts_with(
            "// src/ui/settings_page.rs — rui-registry name=settings-page version=0.1.0 sha256="
        ),
        "{copied}"
    );
    assert!(
        !dir.read("Cargo.toml").contains("rui-primitives"),
        "registry components must build on the rui facade alone"
    );
    let theme = dir.read("theme.toml");
    assert_eq!(
        theme.matches("destructive-text = ").count(),
        2,
        "destructive-text must land in [color] and [color.dark]:\n{theme}"
    );
    // `add` wires the block and its dependencies into src/ui/mod.rs.
    let module = dir.read("src/ui/mod.rs");
    for name in ["settings_page", "button", "card", "input", "switch", "tabs"] {
        assert!(
            module.contains(&format!("pub mod {name};")),
            "missing pub mod {name}; in {module}"
        );
    }
    dir.write("src/lib.rs", "pub mod ui;\n");
    // Reuse the shared target directory so the dependency build is paid once.
    let target_dir = workspace.join("target/e2e-registry-target");
    let output =
        std::process::Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .current_dir(dir.path())
            .args(["check", "--offline", "--lib"])
            .env("CARGO_TARGET_DIR", &target_dir)
            .output()
            .expect("run cargo check");
    assert!(
        output.status.success(),
        "cargo check --offline failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn add_app_shell_block_copies_dependencies_tokens_and_compiles_offline() {
    let dir = TempDir::new("e2e-app-shell");
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root");
    let rui_path = workspace
        .join("crates/rui")
        .display()
        .to_string()
        .replace('\\', "/");
    dir.write(
        "Cargo.toml",
        &format!(
            "[package]\nname = \"e2e-shell-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nrui = {{ path = \"{rui_path}\" }}\n"
        ),
    );
    let (code, text, _) = run(dir.path(), &["init"]);
    assert_eq!(code, 0, "init failed: {text}");
    // Adding only the block must pull in its seven registry dependencies.
    let (code, text, _) = run(dir.path(), &["add", "app-shell"]);
    assert_eq!(code, 0, "add failed: {text}");
    for name in [
        "app_shell",
        "button",
        "dialog",
        "dropdown_menu",
        "input",
        "select",
        "toast",
        "tooltip",
    ] {
        assert!(
            dir.join(&format!("src/ui/{name}.rs")).is_file(),
            "missing copied file for {name}"
        );
        let module = dir.read("src/ui/mod.rs");
        assert!(
            module.contains(&format!("pub mod {name};")),
            "missing pub mod {name}; in {module}"
        );
    }
    let copied = dir.read("src/ui/app_shell.rs");
    assert!(
        copied.starts_with(
            "// src/ui/app_shell.rs — rui-registry name=app-shell version=0.1.0 sha256="
        ),
        "{copied}"
    );
    assert!(
        !dir.read("Cargo.toml").contains("rui-primitives"),
        "registry components must build on the rui facade alone"
    );
    // The block and its dependencies bring their tokens in both themes.
    let theme = dir.read("theme.toml");
    for token in ["popover", "popover-foreground", "overlay", "destructive"] {
        assert_eq!(
            theme.matches(&format!("{token} = ")).count(),
            2,
            "{token} must land in [color] and [color.dark]:\n{theme}"
        );
    }
    dir.write("src/lib.rs", "pub mod ui;\n");
    // Reuse the shared target directory so the dependency build is paid once.
    let target_dir = workspace.join("target/e2e-registry-target");
    let output =
        std::process::Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .current_dir(dir.path())
            .args(["check", "--offline", "--lib"])
            .env("CARGO_TARGET_DIR", &target_dir)
            .output()
            .expect("run cargo check");
    assert!(
        output.status.success(),
        "cargo check --offline failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn add_all_registry_items_compile_and_screenshot_offline() {
    let dir = TempDir::new("e2e-all-items");
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root");
    let rui_path = workspace
        .join("crates/rui")
        .display()
        .to_string()
        .replace('\\', "/");
    let target = workspace
        .join("target")
        .display()
        .to_string()
        .replace('\\', "/");
    dir.write(
        "Cargo.toml",
        &format!(
            "[package]\nname = \"e2e-all-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nrui = {{ path = \"{rui_path}\" }}\n"
        ),
    );
    // Keep every build offline and in the shared target directory, so the
    // check and the screenshot runner reuse the already built dependencies.
    dir.write(
        ".cargo/config.toml",
        &format!("[net]\noffline = true\n\n[build]\ntarget-dir = \"{target}\"\n"),
    );
    let (code, text, _) = run(dir.path(), &["init"]);
    assert_eq!(code, 0, "init failed: {text}");
    // All registry items in one project.
    let item_names = registry_index_names();
    let mut add_args = vec!["add"];
    add_args.extend(item_names.iter().map(String::as_str));
    let (code, text, _) = run(dir.path(), &add_args);
    assert_eq!(code, 0, "add failed: {text}");
    let module = dir.read("src/ui/mod.rs");
    for name in registry_module_names() {
        assert!(
            dir.join(&format!("src/ui/{name}.rs")).is_file(),
            "missing copied file for {name}"
        );
        assert!(
            module.contains(&format!("pub mod {name};")),
            "missing pub mod {name}; in {module}"
        );
    }
    assert!(
        !dir.read("Cargo.toml").contains("rui-primitives"),
        "registry components must build on the rui facade alone"
    );
    dir.write("src/lib.rs", "pub mod ui;\n");
    let output =
        std::process::Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .current_dir(dir.path())
            .args(["check", "--offline", "--lib"])
            .output()
            .expect("run cargo check");
    assert!(
        output.status.success(),
        "cargo check --offline failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    // Render one copied component headless through its registry stories.
    let (code, text, json) = run(dir.path(), &["screenshot", "button", "--json"]);
    let results = json
        .get("results")
        .and_then(Json::as_array)
        .unwrap_or_else(|| panic!("screenshot returned no results (exit {code}): {text}"));
    assert!(!results.is_empty(), "no button stories found: {text}");
    let rendered: Vec<&Json> = results
        .iter()
        .filter(|result| result.get("status").and_then(Json::as_str) == Some("rendered"))
        .collect();
    if rendered.is_empty() {
        let no_gpu = results
            .iter()
            .all(|result| result.get("code").and_then(Json::as_str) == Some("RUI0027"));
        if no_gpu
            && std::env::var_os("CI").is_none()
            && std::env::var_os("RUI_REQUIRE_GPU").is_none()
        {
            eprintln!("skipping screenshot render step: no wgpu adapter available");
            return;
        }
        panic!("screenshot rendered nothing (exit {code}): {text}");
    }
    let path = rendered[0]
        .get("path")
        .and_then(Json::as_str)
        .expect("rendered story path");
    assert!(Path::new(path).is_file(), "missing screenshot {path}");
}
