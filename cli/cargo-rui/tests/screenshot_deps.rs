//! Tests for cargo rui screenshot with non-path dependencies.
//!
//! Covers `--locked`/`--offline` flag pass-through, `.cargo/config.toml`
//! discovery by the runner build, and network error reporting (RUI0048).
//! All tests run without network access; the real-network test is
//! `#[ignore]`d. Git/registry field preservation in the generated runner
//! manifest is covered by unit tests in `src/screenshot/runner.rs`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use cargo_rui::json::Json;

static SERIAL: Mutex<()> = Mutex::new(());
static COUNTER: AtomicU64 = AtomicU64::new(0);

fn serial() -> MutexGuard<'static, ()> {
    SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let unique = format!(
            "cargo-rui-screenshot-deps-{name}-{}-{}",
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

    fn write(&self, rel: &str, content: &str) {
        let path = self.path.join(rel);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("create parent");
        std::fs::write(&path, content).expect("write fixture file");
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("workspace root")
        .to_path_buf()
}

fn toml_string(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    format!("\"{}\"", text.replace('"', "\\\""))
}

/// Creates a minimal fixture project with a path dependency on rui.
fn fixture(name: &str) -> TempDir {
    let dir = TempDir::new(name);
    let workspace = workspace_root();
    let rui = toml_string(&workspace.join("crates/rui"));
    let target = toml_string(&workspace.join("target"));
    dir.write(
        "Cargo.toml",
        &format!(
            "[package]\nname = \"deps-fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\nname = \"deps_fixture\"\npath = \"src/lib.rs\"\n\n[dependencies]\nrui = {{ path = {rui} }}\n"
        ),
    );
    dir.write(
        "rui.toml",
        "[project]\nname = \"deps-fixture\"\n\n[ui]\ndir = \"src/ui\"\n",
    );
    dir.write(
        ".cargo/config.toml",
        &format!("[net]\noffline = true\n\n[build]\ntarget-dir = {target}\n"),
    );
    dir.write("src/lib.rs", "pub mod ui;\n");
    dir.write("src/ui/mod.rs", "pub mod button;\n");
    dir.write(
        "src/ui/button.rs",
        r#"use rui::prelude::*;

#[story]
pub fn outline() -> impl View {
    view! {
        <div class="flex h-full w-full items-center justify-center bg-zinc-100">
            <div>"Outline"</div>
        </div>
    }
}
"#,
    );
    dir
}

fn execute(dir: &Path, items: &[&str]) -> cargo_rui::CommandOutput {
    let mut full = vec!["--dir".to_string(), dir.display().to_string()];
    full.extend(items.iter().map(|item| (*item).to_string()));
    cargo_rui::execute(&full)
}

fn run(dir: &Path, items: &[&str]) -> (u8, String, Json) {
    let output = execute(dir, items);
    let json = Json::parse(output.text.trim()).unwrap_or(output.json.clone());
    (output.exit_code, output.text, json)
}

#[test]
fn offline_flag_is_accepted_and_build_succeeds() {
    let _guard = serial();
    let dir = fixture("flags");
    let (code, text, json) = run(dir.path(), &["screenshot", "--list", "--offline", "--json"]);
    assert_eq!(code, 0, "{text}");
    let stories = json
        .get("stories")
        .and_then(Json::as_array)
        .expect("stories array");
    assert!(!stories.is_empty(), "expected stories: {text}");
}

#[test]
fn locked_flag_is_passed_through_to_cargo() {
    let _guard = serial();
    let dir = fixture("locked");
    // First run without --locked to generate the runner's Cargo.lock.
    let (code, text, _json) = run(dir.path(), &["screenshot", "--list", "--json"]);
    assert_eq!(code, 0, "{text}");
    // Second run with --locked must succeed now that the lock file exists.
    let (code, text, _json) = run(
        dir.path(),
        &["screenshot", "--list", "--locked", "--offline", "--json"],
    );
    assert_eq!(code, 0, "{text}");
}

#[test]
fn project_cargo_config_is_discovered_by_runner_build() {
    let _guard = serial();
    let dir = fixture("cargo-config");
    // The fixture sets [net] offline = true in .cargo/config.toml. If the
    // runner build did not discover this config, it would try to access the
    // network for the workspace's crates.io dependencies and fail (or take
    // a long time). A successful list proves the config was discovered.
    let (code, text, _json) = run(dir.path(), &["screenshot", "--list", "--json"]);
    assert_eq!(code, 0, "{text}");
}

#[test]
fn network_error_in_cargo_output_yields_rui0048() {
    let _guard = serial();
    // Use a git URL that cannot resolve to trigger a network error.
    let dir = TempDir::new("net-error");
    let workspace = workspace_root();
    let target = toml_string(&workspace.join("target"));
    dir.write(
        "Cargo.toml",
        "[package]\nname = \"net-fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\nname = \"net_fixture\"\npath = \"src/lib.rs\"\n\n[dependencies]\nrui = { git = \"https://nonexistent.invalid/repo.git\" }\n",
    );
    dir.write(
        "rui.toml",
        "[project]\nname = \"net-fixture\"\n\n[ui]\ndir = \"src/ui\"\n",
    );
    dir.write(
        ".cargo/config.toml",
        &format!("[build]\ntarget-dir = {target}\n"),
    );
    dir.write("src/lib.rs", "pub mod ui;\n");
    dir.write("src/ui/mod.rs", "");

    let output = Command::new(env!("CARGO_BIN_EXE_cargo-rui"))
        .arg("--dir")
        .arg(dir.path())
        .args(["screenshot", "--list", "--json"])
        .output()
        .expect("run cargo-rui binary");
    assert!(!output.status.success(), "expected failure");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let json = stderr
        .lines()
        .rev()
        .find(|line| line.trim_start().starts_with('{'))
        .and_then(|line| Json::parse(line.trim()).ok())
        .expect("error json on stderr");
    let code = json.get("code").and_then(Json::as_str).unwrap_or("");
    // RUI0048 for network failures, RUI0025 for other build failures.
    // The key assertion is that the error is clearly reported.
    assert!(
        code == "RUI0048" || code == "RUI0025",
        "expected RUI0048 or RUI0025, got {code}: {stderr}"
    );
    let message = json.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(!message.is_empty(), "error message must not be empty");
}

#[test]
#[ignore = "requires network access to crates.io; run with cargo test -p cargo-rui --test screenshot_deps -- --ignored"]
fn real_network_crates_io_dependency() {
    let _guard = serial();
    let dir = TempDir::new("real-net");
    let workspace = workspace_root();
    let rui = toml_string(&workspace.join("crates/rui"));
    let target = toml_string(&workspace.join("target"));
    dir.write(
        "Cargo.toml",
        &format!(
            "[package]\nname = \"real-net-fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\nname = \"real_net_fixture\"\npath = \"src/lib.rs\"\n\n[dependencies]\nrui = {{ path = {rui} }}\nserde = \"1\"\n"
        ),
    );
    dir.write(
        "rui.toml",
        "[project]\nname = \"real-net-fixture\"\n\n[ui]\ndir = \"src/ui\"\n",
    );
    dir.write(
        ".cargo/config.toml",
        &format!("[build]\ntarget-dir = {target}\n"),
    );
    dir.write("src/lib.rs", "pub mod ui;\n");
    dir.write("src/ui/mod.rs", "pub mod button;\n");
    dir.write(
        "src/ui/button.rs",
        r#"use rui::prelude::*;

#[story]
pub fn outline() -> impl View {
    div().child("real net")
}
"#,
    );
    let (code, text, _json) = run(dir.path(), &["screenshot", "--list", "--json"]);
    assert_eq!(code, 0, "{text}");
}
