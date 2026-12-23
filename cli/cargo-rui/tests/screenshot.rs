//! End-to-end tests for cargo rui screenshot against a small fixture project.
//!
//! The fixture lives in a temporary directory and uses path dependencies only;
//! .cargo/config.toml turns Cargo offline and points the build directory at the
//! workspace target so dependencies already compiled by the workspace are
//! reused. Tests are serialized because they share that Cargo target directory
//! and one test reads the RUI_STORY_TIMEOUT_MS environment of its child process.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use cargo_rui::CommandOutput;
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
            "cargo-rui-screenshot-{name}-{}-{}",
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

fn fixture(name: &str) -> TempDir {
    let dir = TempDir::new(name);
    let workspace = workspace_root();
    let rui = toml_string(&workspace.join("crates/rui"));
    let target = toml_string(&workspace.join("target"));
    dir.write(
        "Cargo.toml",
        &format!(
            "[package]\nname = \"story-fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\nname = \"story_fixture\"\npath = \"src/lib.rs\"\n\n[dependencies]\nrui = {{ path = {rui} }}\nfixture-dep = {{ path = \"dep\" }}\n"
        ),
    );
    dir.write(
        "rui.toml",
        "[project]\nname = \"story-fixture\"\n\n[ui]\ndir = \"src/ui\"\n",
    );
    dir.write(
        ".cargo/config.toml",
        &format!("[net]\noffline = true\n\n[build]\ntarget-dir = {target}\n"),
    );
    dir.write(
        "dep/Cargo.toml",
        &format!(
            "[package]\nname = \"fixture-dep\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nrui = {{ path = {rui} }}\n"
        ),
    );
    dir.write(
        "dep/src/lib.rs",
        "pub mod dep_ui;\n\npub fn linked() -> u32 {\n    7\n}\n",
    );
    dir.write(
        "dep/src/dep_ui.rs",
        r#"use rui::prelude::*;

#[story]
pub fn dep_story() -> impl View {
    view! {
        <div class="flex h-full w-full items-center justify-center bg-green-100">
            <div class="rounded bg-green-700 px-3 py-1 text-white">"From dependency crate"</div>
        </div>
    }
}
"#,
    );
    dir.write(
        "src/lib.rs",
        "pub mod ui;\n\npub fn dep_answer() -> u32 {\n    fixture_dep::linked()\n}\n",
    );
    dir.write(
        "src/ui/mod.rs",
        "pub mod boom;\npub mod button;\npub mod card;\n",
    );
    dir.write(
        "src/ui/button.rs",
        r#"use rui::prelude::*;

#[story]
pub fn outline() -> impl View {
    view! {
        <div class="flex h-full w-full items-center justify-center bg-zinc-100">
            <div class="rounded-lg bg-zinc-900 px-4 py-2 text-zinc-50">"Outline"</div>
        </div>
    }
}

#[story(name = "filled")]
pub fn filled() -> impl View {
    view! {
        <div class="flex h-full w-full items-center justify-center bg-zinc-800">
            <div class="rounded-lg bg-zinc-50 px-4 py-2 text-zinc-900">"Filled"</div>
        </div>
    }
}
"#,
    );
    dir.write(
        "src/ui/card.rs",
        r#"use rui::prelude::*;

#[story]
pub fn outline() -> impl View {
    view! {
        <div class="flex h-full w-full items-center justify-center bg-blue-100">
            <div class="rounded-lg border border-blue-500 bg-white px-6 py-4 text-blue-900">"Card outline"</div>
        </div>
    }
}

#[story(name = "a/b")]
pub fn slash() -> impl View {
    div().child("slash")
}

#[story(name = "a?b")]
pub fn question() -> impl View {
    div().child("question")
}
"#,
    );
    dir.write(
        "src/ui/boom.rs",
        r#"use rui::prelude::*;

#[story]
pub fn boom() -> impl View {
    if std::hint::black_box(true) {
        panic!("boom story panicked on purpose");
    }
    div()
}

#[story(name = "../../escape")]
pub fn hostile() -> impl View {
    view! {
        <div class="flex h-full w-full items-center justify-center bg-white">
            <div>"hostile name"</div>
        </div>
    }
}
"#,
    );
    dir
}

fn fault_fixture(name: &str) -> TempDir {
    let dir = TempDir::new(name);
    let workspace = workspace_root();
    let rui = toml_string(&workspace.join("crates/rui"));
    let target = toml_string(&workspace.join("target"));
    dir.write(
        "Cargo.toml",
        &format!(
            "[package]\nname = \"fault-fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\nname = \"fault_fixture\"\npath = \"src/lib.rs\"\n\n[dependencies]\nrui = {{ path = {rui} }}\n"
        ),
    );
    dir.write(
        "rui.toml",
        "[project]\nname = \"fault-fixture\"\n\n[ui]\ndir = \"src/ui\"\n",
    );
    dir.write(
        ".cargo/config.toml",
        &format!("[net]\noffline = true\n\n[build]\ntarget-dir = {target}\n"),
    );
    dir.write("src/lib.rs", "pub mod ui;\n");
    dir.write(
        "src/ui/mod.rs",
        "pub mod abort;\npub mod good;\npub mod hang;\n",
    );
    dir.write(
        "src/ui/abort.rs",
        r#"use rui::prelude::*;

#[story]
pub fn abort() -> impl View {
    if std::hint::black_box(true) {
        std::process::abort();
    }
    div()
}
"#,
    );
    dir.write(
        "src/ui/good.rs",
        r#"use rui::prelude::*;

#[story]
pub fn good() -> impl View {
    view! {
        <div class="flex h-full w-full items-center justify-center bg-green-100">
            <div>"Good story"</div>
        </div>
    }
}
"#,
    );
    dir.write(
        "src/ui/hang.rs",
        r#"use rui::prelude::*;

#[story]
pub fn hang() -> impl View {
    if std::hint::black_box(true) {
        loop {
            std::hint::black_box(true);
        }
    }
    div()
}
"#,
    );
    dir
}

fn binary_command(dir: &Path, items: &[&str]) -> std::process::Command {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_cargo-rui"));
    command.arg("--dir").arg(dir);
    command.args(items);
    command
}

fn last_json_line(stderr: &str) -> Json {
    let line = stderr
        .lines()
        .rev()
        .find(|line| line.trim_start().starts_with('{'))
        .expect("json line on stderr");
    Json::parse(line.trim()).expect("stderr json parses")
}

fn runner_dirs() -> std::collections::BTreeSet<String> {
    let root = workspace_root().join("target").join("rui-runner");
    match std::fs::read_dir(&root) {
        Ok(entries) => entries
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false))
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect(),
        Err(_) => std::collections::BTreeSet::new(),
    }
}

fn execute(dir: &Path, items: &[&str]) -> CommandOutput {
    let mut full = vec!["--dir".to_string(), dir.display().to_string()];
    full.extend(items.iter().map(|item| (*item).to_string()));
    cargo_rui::execute(&full)
}

fn run(dir: &Path, items: &[&str]) -> (u8, String, Json) {
    let output = execute(dir, items);
    let json = Json::parse(output.text.trim()).unwrap_or(output.json.clone());
    (output.exit_code, output.text, json)
}

fn gpu_required() -> bool {
    std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some()
}

fn skip_without_gpu(message: &str) {
    if gpu_required() {
        panic!("headless screenshot test requires a wgpu adapter: {message}");
    }
    eprintln!("skipping screenshot render test: {message}");
}

fn png_dimensions(bytes: &[u8]) -> (u32, u32) {
    assert!(
        bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]),
        "expected PNG signature"
    );
    let width = u32::from_be_bytes(bytes[16..20].try_into().expect("width"));
    let height = u32::from_be_bytes(bytes[20..24].try_into().expect("height"));
    (width, height)
}

fn story_names(stories: &[Json]) -> Vec<(String, String)> {
    stories
        .iter()
        .map(|story| {
            (
                story
                    .get("component")
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .to_string(),
                story
                    .get("name")
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .to_string(),
            )
        })
        .collect()
}

#[test]
fn list_covers_modules_crates_and_stable_schema() {
    let _guard = serial();
    let dir = fixture("list");
    let (code, text, json) = run(dir.path(), &["screenshot", "--list", "--json"]);
    assert_eq!(code, 0, "{text}");
    assert_eq!(json.get("ok").and_then(Json::as_bool), Some(true));
    assert_eq!(
        json.get("command").and_then(Json::as_str),
        Some("screenshot")
    );
    assert_eq!(json.get("mode").and_then(Json::as_str), Some("list"));
    let stories = json
        .get("stories")
        .and_then(Json::as_array)
        .expect("stories array");
    assert_eq!(stories.len(), 8, "{text}");
    let names = story_names(stories);
    assert!(names.contains(&("button".to_string(), "outline".to_string())));
    assert!(names.contains(&("button".to_string(), "filled".to_string())));
    assert!(names.contains(&("card".to_string(), "outline".to_string())));
    assert!(names.contains(&("card".to_string(), "a/b".to_string())));
    assert!(names.contains(&("card".to_string(), "a?b".to_string())));
    assert!(names.contains(&("boom".to_string(), "boom".to_string())));
    assert!(names.contains(&("boom".to_string(), "../../escape".to_string())));
    assert!(names.contains(&("dep_ui".to_string(), "dep_story".to_string())));
    for story in stories {
        for key in ["name", "id", "source_file", "component"] {
            assert!(
                story.get(key).and_then(Json::as_str).is_some(),
                "missing {key}"
            );
        }
        let id = story.get("id").and_then(Json::as_str).unwrap();
        let source = story.get("source_file").and_then(Json::as_str).unwrap();
        // The id comes from `file!()`, which keeps the separators of Windows.
        assert!(
            id.replace('\\', "/").starts_with(source),
            "{id} vs {source}"
        );
        assert!(source.ends_with(".rs"), "{source}");
    }
    // Sorted by source_file, id, and name.
    let keys: Vec<(String, String, String)> = stories
        .iter()
        .map(|story| {
            (
                story
                    .get("source_file")
                    .and_then(Json::as_str)
                    .unwrap()
                    .to_string(),
                story.get("id").and_then(Json::as_str).unwrap().to_string(),
                story
                    .get("name")
                    .and_then(Json::as_str)
                    .unwrap()
                    .to_string(),
            )
        })
        .collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted);

    // Component filter lists only that file's stories.
    let (code, text, json) = run(dir.path(), &["screenshot", "button", "--list", "--json"]);
    assert_eq!(code, 0, "{text}");
    let button = json.get("stories").and_then(Json::as_array).unwrap();
    assert_eq!(button.len(), 2, "{text}");
    assert!(
        button
            .iter()
            .all(|story| story.get("component").and_then(Json::as_str) == Some("button"))
    );

    // The dependency crate component resolves by file stem.
    let (code, text, json) = run(dir.path(), &["screenshot", "dep_ui", "--list", "--json"]);
    assert_eq!(code, 0, "{text}");
    let dep = json.get("stories").and_then(Json::as_array).unwrap();
    assert_eq!(dep.len(), 1, "{text}");
    assert_eq!(dep[0].get("name").and_then(Json::as_str), Some("dep_story"));

    // Human output is line oriented and names component, story, and id.
    let output = execute(dir.path(), &["screenshot", "--list"]);
    assert_eq!(output.exit_code, 0, "{}", output.text);
    assert!(!output.is_error);
    assert!(output.text.contains("button  outline"), "{}", output.text);
    assert!(output.text.contains("dep_ui  dep_story"), "{}", output.text);

    // The binary streams cargo progress live to stderr while stdout stays
    // exactly one JSON document.
    let output = binary_command(dir.path(), &["screenshot", "--list", "--json"])
        .output()
        .expect("run cargo-rui binary");
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr: {stderr}");
    assert!(stdout.trim_start().starts_with('{'), "{stdout}");
    let json = Json::parse(stdout.trim()).expect("stdout must be exactly one JSON document");
    assert_eq!(json.get("mode").and_then(Json::as_str), Some("list"));
    assert_eq!(
        json.get("stories")
            .and_then(Json::as_array)
            .map(|stories| stories.len()),
        Some(8)
    );
    assert!(
        stderr.contains("Finished") || stderr.contains("Compiling"),
        "cargo progress expected on stderr: {stderr}"
    );
}

#[test]
fn invalid_scaled_dimensions_fail_with_own_code_before_building() {
    let _guard = serial();
    let dir = fixture("scaled-limit");
    let (code, text, json) = run(
        dir.path(),
        &[
            "screenshot",
            "--all",
            "--size",
            "16384x16384",
            "--scale",
            "4",
            "--out",
            "shots",
            "--json",
        ],
    );
    assert_eq!(code, 1, "{text}");
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0029"));
    let message = json.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(message.contains("65536x65536"), "{message}");
    assert!(message.contains("16384x16384"), "{message}");
    assert!(!dir.path().join("shots").exists());
}

#[test]
fn runner_directories_are_unique_per_project_under_metadata_target() {
    let _guard = serial();
    let before = runner_dirs();
    let first = fixture("unique-first");
    let second = fixture("unique-second");
    for dir in [first.path(), second.path()] {
        let (code, text, json) = run(dir, &["screenshot", "--list", "--json"]);
        assert_eq!(code, 0, "{text}");
        assert_eq!(
            json.get("stories")
                .and_then(Json::as_array)
                .map(|stories| stories.len()),
            Some(8),
            "{text}"
        );
    }
    let after = runner_dirs();
    // Other test runs may create folders at the same time.
    let own = [first.path(), second.path()].map(|dir| {
        // Manifests hold the path with slashes and without the Windows prefix.
        std::fs::canonicalize(dir)
            .expect("fixture path")
            .display()
            .to_string()
            .trim_start_matches(r"\\?\")
            .replace('\\', "/")
    });
    let created: Vec<&String> = after
        .difference(&before)
        .filter(|name| {
            let manifest = workspace_root()
                .join("target/rui-runner")
                .join(name)
                .join("Cargo.toml");
            std::fs::read_to_string(manifest)
                .is_ok_and(|text| own.iter().any(|path| text.contains(path.as_str())))
        })
        .collect();
    assert_eq!(
        created.len(),
        2,
        "each project needs its own runner folder: {created:?}"
    );
    assert!(
        created
            .iter()
            .all(|name| name.starts_with("story-fixture-")),
        "{created:?}"
    );
    for dir in [first.path(), second.path()] {
        assert!(
            !dir.join("target").exists(),
            "runner must not create <project>/target"
        );
    }
}

#[test]
fn cargo_env_override_is_honored() {
    let _guard = serial();
    let dir = fixture("cargo-env");
    let output = binary_command(dir.path(), &["screenshot", "--list", "--json"])
        .env("CARGO", "/nonexistent/cargo-rui-test")
        .output()
        .expect("run cargo-rui binary");
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.trim().is_empty(), "stdout: {stdout}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let json = last_json_line(&stderr);
    assert_eq!(
        json.get("code").and_then(Json::as_str),
        Some("RUI0025"),
        "{stderr}"
    );
    let message = json.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(message.contains("cannot run cargo metadata"), "{message}");
}

#[test]
fn aborts_and_hangs_are_isolated_with_short_time_limit() {
    let _guard = serial();
    let dir = fault_fixture("faults");
    let output = binary_command(
        dir.path(),
        &["screenshot", "--all", "--out", "shots", "--json"],
    )
    .env("RUI_STORY_TIMEOUT_MS", "1500")
    .output()
    .expect("run cargo-rui binary");
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stdout.trim().is_empty(),
        "failed run must not leak cargo progress to stdout: {stdout}"
    );
    assert!(
        stderr.contains("Finished") || stderr.contains("Compiling"),
        "cargo progress expected on stderr: {stderr}"
    );
    let json = last_json_line(&stderr);
    assert_eq!(
        json.get("ok").and_then(Json::as_bool),
        Some(false),
        "{stderr}"
    );
    assert_eq!(
        json.get("code").and_then(Json::as_str),
        Some("RUI0031"),
        "{stderr}"
    );
    let results = json
        .get("results")
        .and_then(Json::as_array)
        .expect("results array");
    assert_eq!(results.len(), 3, "{stderr}");
    let find = |component: &str| {
        results
            .iter()
            .find(|result| result.get("component").and_then(Json::as_str) == Some(component))
            .unwrap_or_else(|| panic!("missing story for component {component}"))
    };
    let good = find("good");
    if good.get("status").and_then(Json::as_str) != Some("rendered")
        && good.get("code").and_then(Json::as_str) == Some("RUI0027")
    {
        skip_without_gpu(
            good.get("message")
                .and_then(Json::as_str)
                .unwrap_or("RUI0027"),
        );
        return;
    }
    assert_eq!(
        good.get("status").and_then(Json::as_str),
        Some("rendered"),
        "{stderr}"
    );
    let good_path = PathBuf::from(good.get("path").and_then(Json::as_str).expect("good path"));
    assert!(good_path.is_file(), "{good_path:?}");

    let aborted = find("abort");
    assert_eq!(
        aborted.get("status").and_then(Json::as_str),
        Some("failed"),
        "{stderr}"
    );
    assert_eq!(
        aborted.get("code").and_then(Json::as_str),
        Some("RUI0031"),
        "{stderr}"
    );
    let aborted_message = aborted.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(
        aborted_message.contains("terminated the story runner process")
            || aborted_message.contains("exited"),
        "{aborted_message}"
    );

    let hanging = find("hang");
    assert_eq!(
        hanging.get("status").and_then(Json::as_str),
        Some("failed"),
        "{stderr}"
    );
    assert_eq!(
        hanging.get("code").and_then(Json::as_str),
        Some("RUI0030"),
        "{stderr}"
    );
    let hang_message = hanging.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(hang_message.contains("1500 ms"), "{hang_message}");
    assert!(
        hang_message.contains("RUI_STORY_TIMEOUT_MS"),
        "{hang_message}"
    );
}

#[test]
fn selects_story_and_reports_selection_errors_with_suggestions() {
    let _guard = serial();
    let dir = fixture("select");
    let (code, text, json) = run(
        dir.path(),
        &[
            "screenshot",
            "button",
            "--story",
            "outline",
            "--list",
            "--json",
        ],
    );
    assert_eq!(code, 0, "{text}");
    let stories = json.get("stories").and_then(Json::as_array).unwrap();
    assert_eq!(stories.len(), 1);
    assert_eq!(
        stories[0].get("name").and_then(Json::as_str),
        Some("outline")
    );

    // Unknown component: RUI0024 with did-you-mean.
    let (code, text, json) = run(dir.path(), &["screenshot", "buton", "--list", "--json"]);
    assert_eq!(code, 1, "{text}");
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0024"));
    let message = json.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(message.contains("did you mean"), "{message}");
    assert!(message.contains("button"), "{message}");

    // Hostile component name is rejected before touching the filesystem.
    for hostile in ["../secret", "a/b", "..", "button.rs"] {
        let (code, text, json) = run(dir.path(), &["screenshot", hostile, "--list", "--json"]);
        assert_eq!(code, 1, "{hostile}: {text}");
        assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0024"));
    }

    // Unknown story inside a component suggests the available names.
    let (code, text, json) = run(
        dir.path(),
        &["screenshot", "button", "--story", "outlin", "--json"],
    );
    assert_eq!(code, 1, "{text}");
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0024"));
    let message = json.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(message.contains("did you mean"), "{message}");
    assert!(message.contains("outline"), "{message}");

    // Story name present in two components must be qualified.
    let (code, text, json) = run(dir.path(), &["screenshot", "--story", "outline", "--json"]);
    assert_eq!(code, 1, "{text}");
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0024"));
    let message = json.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(message.contains("ambiguous"), "{message}");
    assert!(message.contains("button --story outline"), "{message}");
    assert!(message.contains("card --story outline"), "{message}");
}

#[test]
fn dry_run_plans_safe_predictable_paths_and_json_schema() {
    let _guard = serial();
    let dir = fixture("dry-run");
    let (code, text, json) = run(
        dir.path(),
        &[
            "screenshot",
            "--all",
            "--dry-run",
            "--size",
            "640x480",
            "--scale",
            "2",
            "--dark",
            "--out",
            "shots",
            "--json",
        ],
    );
    assert_eq!(code, 0, "{text}");
    assert_eq!(json.get("ok").and_then(Json::as_bool), Some(true));
    assert_eq!(
        json.get("command").and_then(Json::as_str),
        Some("screenshot")
    );
    assert_eq!(json.get("mode").and_then(Json::as_str), Some("render"));
    assert_eq!(json.get("dry_run").and_then(Json::as_bool), Some(true));
    assert_eq!(json.get("dark").and_then(Json::as_bool), Some(true));
    assert_eq!(json.get("scale").and_then(Json::as_f64), Some(2.0));
    let size = json.get("size").expect("size");
    assert_eq!(size.get("width").and_then(Json::as_i64), Some(640));
    assert_eq!(size.get("height").and_then(Json::as_i64), Some(480));
    let out = json.get("out").and_then(Json::as_str).expect("out");
    assert_eq!(Path::new(out), dir.path().join("shots"));
    let results = json.get("results").and_then(Json::as_array).unwrap();
    assert_eq!(results.len(), 8, "{text}");
    assert!(
        !dir.path().join("shots").exists(),
        "dry-run must not write files"
    );
    let mut paths = Vec::new();
    for result in results {
        assert_eq!(result.get("status").and_then(Json::as_str), Some("planned"));
        for key in ["name", "id", "source_file", "component", "status", "path"] {
            assert!(
                result.get(key).and_then(Json::as_str).is_some(),
                "missing {key}"
            );
        }
        assert!(result.get("width").is_none());
        assert!(result.get("code").is_none());
        let path = PathBuf::from(result.get("path").and_then(Json::as_str).unwrap());
        assert!(path.starts_with(dir.path().join("shots")), "{path:?}");
        let relative = path.strip_prefix(dir.path().join("shots")).unwrap();
        for part in relative.components() {
            let part = part.as_os_str().to_string_lossy();
            assert!(!part.contains(".."), "{path:?}");
            assert!(!part.is_empty());
        }
        paths.push(path);
    }
    let rendered_paths: std::collections::BTreeSet<PathBuf> = paths.iter().cloned().collect();
    assert_eq!(
        rendered_paths.len(),
        results.len(),
        "output paths must be unique"
    );
    let by_story: Vec<(&str, &str, &str)> = results
        .iter()
        .map(|result| {
            (
                result.get("component").and_then(Json::as_str).unwrap(),
                result.get("name").and_then(Json::as_str).unwrap(),
                result.get("path").and_then(Json::as_str).unwrap(),
            )
        })
        .collect();
    let find = |component: &str, name: &str| -> String {
        by_story
            .iter()
            .find(|(c, n, _)| *c == component && *n == name)
            .map(|(_, _, path)| (*path).to_string())
            .unwrap_or_else(|| panic!("missing story {component}/{name}: {by_story:?}"))
    };
    assert_eq!(
        Path::new(&find("button", "outline")),
        dir.path().join("shots/button/outline.png")
    );
    let slash_path = find("card", "a/b").replace('\\', "/");
    let question_path = find("card", "a?b").replace('\\', "/");
    assert_ne!(slash_path, question_path);
    assert!(slash_path.ends_with("card/a_b.png"), "{slash_path}");
    assert!(question_path.ends_with("card/a_b-2.png"), "{question_path}");
    let hostile = find("boom", "../../escape").replace('\\', "/");
    assert!(
        hostile.ends_with("boom/______escape.png"),
        "unexpected hostile path {hostile}"
    );
    assert!(!Path::new(&hostile).to_string_lossy().contains(".."));

    // Default output directory is <target_directory>/rui-screenshots from
    // cargo metadata, and the runner lives under that target directory too.
    let (code, text, json) = run(dir.path(), &["screenshot", "button", "--dry-run", "--json"]);
    assert_eq!(code, 0, "{text}");
    let out = json.get("out").and_then(Json::as_str).expect("default out");
    let target_directory = workspace_root().join("target");
    assert_eq!(Path::new(out), target_directory.join("rui-screenshots"));
    assert!(target_directory.join("rui-runner").is_dir());
    assert!(
        !dir.path().join("target").exists(),
        "metadata target_directory must be used instead of <project>/target"
    );
}

#[test]
fn usage_errors_exit_2_with_json_code() {
    let _guard = serial();
    let dir = fixture("usage");
    for base in [
        vec!["screenshot"],
        vec!["screenshot", "button", "--all"],
        vec!["screenshot", "--story", "outline", "--all"],
        vec!["screenshot", "button", "card"],
        vec!["screenshot", "--size", "wide"],
        vec!["screenshot", "--size", "0x10"],
        vec!["screenshot", "--scale", "0"],
        vec!["screenshot", "--story"],
        vec!["screenshot", "--unknown"],
    ] {
        let mut command = base.clone();
        command.push("--json");
        let (code, text, json) = run(dir.path(), &command);
        assert_eq!(code, 2, "{base:?}: {text}");
        assert_eq!(
            json.get("code").and_then(Json::as_str),
            Some("USAGE"),
            "{base:?}"
        );
    }
}

#[test]
fn project_and_build_errors_have_clear_codes() {
    // Missing rui.toml is RUI0001 once arguments are valid.
    let plain = TempDir::new("no-project");
    let (code, text, json) = run(plain.path(), &["screenshot", "button", "--json"]);
    assert_eq!(code, 1, "{text}");
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0001"));

    // Missing Cargo.toml is a runner build error RUI0025.
    let broken = TempDir::new("no-cargo");
    broken.write("rui.toml", "[project]\nname = \"broken\"\n");
    let (code, text, json) = run(broken.path(), &["screenshot", "--list", "--json"]);
    assert_eq!(code, 1, "{text}");
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0025"));
    let message = json.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(message.contains("Cargo.toml"), "{message}");

    // A package without a library target cannot host stories: RUI0025.
    let no_lib = TempDir::new("no-lib");
    no_lib.write("rui.toml", "[project]\nname = \"no-lib\"\n");
    no_lib.write(
        "Cargo.toml",
        "[package]\nname = \"no-lib\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    let (code, text, json) = run(no_lib.path(), &["screenshot", "--list", "--json"]);
    assert_eq!(code, 1, "{text}");
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0025"));
    let message = json.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(message.contains("library target"), "{message}");
}

#[test]
fn renders_all_stories_isolating_panics_and_writing_pngs() {
    let _guard = serial();
    let dir = fixture("render");
    let (code, text, json) = run(
        dir.path(),
        &["screenshot", "--all", "--out", "shots", "--json"],
    );
    let results = json
        .get("results")
        .and_then(Json::as_array)
        .expect("render results");
    assert_eq!(results.len(), 8, "{text}");
    let rendered: Vec<&Json> = results
        .iter()
        .filter(|result| result.get("status").and_then(Json::as_str) == Some("rendered"))
        .collect();
    if rendered.is_empty() {
        let gpu_message = results.iter().find_map(|result| {
            (result.get("code").and_then(Json::as_str) == Some("RUI0027")).then(|| {
                result
                    .get("message")
                    .and_then(Json::as_str)
                    .unwrap_or("RUI0027")
                    .to_string()
            })
        });
        if let Some(message) = gpu_message {
            skip_without_gpu(&message);
            return;
        }
    }
    assert_eq!(
        code, 1,
        "the panicking story must make the run exit 1: {text}"
    );
    assert_eq!(json.get("ok").and_then(Json::as_bool), Some(false));
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0028"));
    assert_eq!(
        rendered.len(),
        7,
        "one panicking story must not lose the others: {text}"
    );
    let panicked: Vec<&Json> = results
        .iter()
        .filter(|result| result.get("status").and_then(Json::as_str) == Some("panicked"))
        .collect();
    assert_eq!(panicked.len(), 1);
    assert_eq!(panicked[0].get("name").and_then(Json::as_str), Some("boom"));
    assert_eq!(
        panicked[0].get("code").and_then(Json::as_str),
        Some("RUI0028")
    );
    let message = panicked[0]
        .get("message")
        .and_then(Json::as_str)
        .unwrap_or("");
    assert!(
        message.contains("boom story panicked on purpose"),
        "{message}"
    );
    for result in &rendered {
        assert_eq!(result.get("width").and_then(Json::as_i64), Some(320));
        assert_eq!(result.get("height").and_then(Json::as_i64), Some(200));
        let path = PathBuf::from(result.get("path").and_then(Json::as_str).unwrap());
        let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("read {path:?}: {error}"));
        assert_eq!(png_dimensions(&bytes), (320, 200), "{path:?}");
    }
    let shots = dir.path().join("shots");
    assert!(shots.join("button/outline.png").is_file());
    assert!(shots.join("button/filled.png").is_file());
    assert!(shots.join("card/outline.png").is_file());
    assert!(shots.join("card/a_b.png").is_file());
    assert!(shots.join("card/a_b-2.png").is_file());
    assert!(shots.join("boom/______escape.png").is_file());
    assert!(shots.join("dep_ui/dep_story.png").is_file());
    assert!(!dir.path().join("escape.png").exists());
    assert!(!dir.path().join("shots/boom/boom.png").exists());

    // Size, scale, and dark flags flow into the rendered result.
    let (code, text, json) = run(
        dir.path(),
        &[
            "screenshot",
            "button",
            "--story",
            "filled",
            "--size",
            "160x100",
            "--scale",
            "2",
            "--dark",
            "--out",
            "shots-scaled",
            "--json",
        ],
    );
    assert_eq!(code, 0, "{text}");
    assert_eq!(json.get("ok").and_then(Json::as_bool), Some(true));
    assert_eq!(json.get("dark").and_then(Json::as_bool), Some(true));
    assert_eq!(json.get("scale").and_then(Json::as_f64), Some(2.0));
    let results = json.get("results").and_then(Json::as_array).unwrap();
    assert_eq!(results.len(), 1);
    let result = &results[0];
    assert_eq!(
        result.get("status").and_then(Json::as_str),
        Some("rendered")
    );
    assert_eq!(result.get("width").and_then(Json::as_i64), Some(320));
    assert_eq!(result.get("height").and_then(Json::as_i64), Some(200));
    let path = PathBuf::from(result.get("path").and_then(Json::as_str).unwrap());
    assert_eq!(
        png_dimensions(&std::fs::read(&path).expect("scaled png")),
        (320, 200)
    );
}

#[test]
fn library_api_lists_and_renders_with_outcomes_and_codes() {
    let _guard = serial();
    let dir = fixture("library");
    let stories = cargo_rui::screenshot::list_stories(dir.path()).expect("list_stories");
    assert_eq!(stories.len(), 8);
    let outline = stories
        .iter()
        .find(|story| story.component == "button" && story.name == "outline")
        .expect("button outline")
        .clone();
    let boom = stories
        .iter()
        .find(|story| story.component == "boom" && story.name == "boom")
        .expect("boom story")
        .clone();

    let empty = cargo_rui::screenshot::render_stories(
        dir.path(),
        &[],
        &cargo_rui::screenshot::RenderOptions::default(),
    )
    .expect("empty batch");
    assert!(empty.is_empty());

    let invalid = cargo_rui::screenshot::RenderOptions {
        width: 0,
        ..cargo_rui::screenshot::RenderOptions::default()
    };
    let error =
        cargo_rui::screenshot::render_stories(dir.path(), std::slice::from_ref(&outline), &invalid)
            .expect_err("invalid width");
    assert_eq!(error.code, "RUI0029");

    let oversized = cargo_rui::screenshot::RenderOptions {
        width: 16384,
        height: 16384,
        scale: 4.0,
        dark: false,
    };
    let error = cargo_rui::screenshot::render_stories(
        dir.path(),
        std::slice::from_ref(&outline),
        &oversized,
    )
    .expect_err("scaled size limit");
    assert_eq!(error.code, "RUI0029");
    assert!(error.message.contains("65536x65536"), "{}", error.message);

    let options = cargo_rui::screenshot::RenderOptions {
        width: 200,
        height: 120,
        scale: 1.0,
        dark: false,
    };
    let outcomes = cargo_rui::screenshot::render_stories(
        dir.path(),
        &[outline.clone(), boom.clone()],
        &options,
    )
    .expect("render batch");
    assert_eq!(outcomes.len(), 2);
    if let cargo_rui::screenshot::StoryRenderOutcome::Failed { code, message, .. } = &outcomes[0]
        && code == "RUI0027"
    {
        skip_without_gpu(message);
        return;
    }
    match &outcomes[0] {
        cargo_rui::screenshot::StoryRenderOutcome::Rendered { story, image } => {
            assert_eq!(story.id, outline.id);
            assert_eq!((image.width, image.height), (200, 120));
            assert_eq!(png_dimensions(&image.png), (200, 120));
        }
        cargo_rui::screenshot::StoryRenderOutcome::Failed { code, message, .. } => {
            panic!("outline failed with {code}: {message}");
        }
    }
    match &outcomes[1] {
        cargo_rui::screenshot::StoryRenderOutcome::Failed { code, message, .. } => {
            assert_eq!(code, "RUI0028");
            assert!(
                message.contains("boom story panicked on purpose"),
                "{message}"
            );
        }
        cargo_rui::screenshot::StoryRenderOutcome::Rendered { .. } => {
            panic!("boom story should have failed")
        }
    }

    let image = cargo_rui::screenshot::render_story(dir.path(), &outline, &options)
        .expect("render single story");
    assert_eq!(png_dimensions(&image.png), (200, 120));
    let error =
        cargo_rui::screenshot::render_story(dir.path(), &boom, &options).expect_err("boom panics");
    assert_eq!(error.code, "RUI0028");
    assert!(error.message.contains("boom story panicked on purpose"));
}
