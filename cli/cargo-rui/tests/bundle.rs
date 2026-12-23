//! Integration tests for cargo rui bundle.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use cargo_rui::json::Json;

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let unique = format!(
            "cargo-rui-bundle-test-{}-{}-{}",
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

    fn write(&self, rel: &str, content: &str) {
        let path = self.path.join(rel);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("create parent");
        std::fs::write(&path, content).expect("write file");
    }

    fn write_bytes(&self, rel: &str, content: &[u8]) {
        let path = self.path.join(rel);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("create parent");
        std::fs::write(&path, content).expect("write file");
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

fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend_from_slice(&[0, 0, 0, 13]);
    bytes.extend_from_slice(b"IHDR");
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(&[8, 4, 0, 0, 0]);
    bytes
}

#[cfg(target_os = "macos")]
fn valid_png_1x1() -> Vec<u8> {
    vec![
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4,
        0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 100, 248, 15, 0, 1, 5,
        1, 1, 39, 24, 227, 102, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ]
}

fn project(name: &str) -> TempDir {
    let dir = TempDir::new(name);
    dir.write(
        "Cargo.toml",
        "[package]\nname = \"hello\"\nversion = \"0.3.0\"\n",
    );
    dir.write("src/main.rs", "fn main() {}\n");
    dir.write_bytes("icon.png", &png_header(64, 64));
    dir.write(
        "rui.toml",
        "[project]\nname = \"hello\"\n\n[bundle]\nname = \"Hello\"\nidentifier = \"dev.rustui.hello\"\ndescription = \"Hello app\"\ncategory = \"Utility\"\ncopyright = \"Copyright 2026 rust-ui\"\nlicense = \"MIT OR Apache-2.0\"\nicon = \"icon.png\"\n",
    );
    dir
}

fn project_without_icon(name: &str) -> TempDir {
    let dir = TempDir::new(name);
    dir.write(
        "Cargo.toml",
        "[package]\nname = \"hello\"\nversion = \"0.3.0\"\n",
    );
    dir.write("src/main.rs", "fn main() {}\n");
    dir.write(
        "rui.toml",
        "[project]\nname = \"hello\"\n\n[bundle]\nname = \"Hello\"\nidentifier = \"dev.rustui.hello\"\ndescription = \"Hello app\"\ncategory = \"Utility\"\ncopyright = \"Copyright 2026 rust-ui\"\nlicense = \"MIT OR Apache-2.0\"\n",
    );
    dir
}

fn host_target() -> &'static str {
    if cfg!(target_os = "macos") {
        "app"
    } else if cfg!(target_os = "linux") {
        "appimage"
    } else {
        "msi"
    }
}

fn find_target<'a>(json: &'a Json, name: &str) -> &'a Json {
    json.get("targets")
        .and_then(Json::as_array)
        .expect("targets")
        .iter()
        .find(|target| target.get("target").and_then(Json::as_str) == Some(name))
        .unwrap_or_else(|| panic!("target {name} missing"))
}

fn command_strings(json: &Json) -> Vec<String> {
    json.get("commands")
        .and_then(Json::as_array)
        .expect("commands")
        .iter()
        .filter_map(|command| {
            command
                .get("program")
                .and_then(Json::as_str)
                .map(str::to_string)
        })
        .collect()
}

#[test]
fn dry_run_lists_planned_files_and_commands_for_every_target() {
    let dir = project("dry-run");
    let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
    full.extend(args(&["bundle", "--dry-run", "--target", "all", "--json"]));
    let output = cargo_rui::execute(&full);
    assert_eq!(output.exit_code, 0, "{}", output.text);
    assert!(!output.is_error);
    let json = Json::parse(output.text.trim()).expect("json");
    assert_eq!(json.get("ok").and_then(Json::as_bool), Some(true));
    assert_eq!(json.get("command").and_then(Json::as_str), Some("bundle"));
    assert_eq!(json.get("dry_run").and_then(Json::as_bool), Some(true));
    assert_eq!(json.get("name").and_then(Json::as_str), Some("Hello"));
    assert_eq!(
        json.get("identifier").and_then(Json::as_str),
        Some("dev.rustui.hello")
    );
    assert_eq!(json.get("version").and_then(Json::as_str), Some("0.3.0"));
    assert_eq!(json.get("binary").and_then(Json::as_str), Some("hello"));
    let targets = json
        .get("targets")
        .and_then(Json::as_array)
        .expect("targets");
    assert_eq!(targets.len(), 5);
    for entry in targets {
        for key in [
            "target",
            "status",
            "reason",
            "files",
            "artifacts",
            "commands",
            "warnings",
        ] {
            assert!(entry.get(key).is_some(), "target entry misses {key}");
        }
    }
    let host = find_target(&json, host_target());
    assert_eq!(host.get("status").and_then(Json::as_str), Some("planned"));
    assert!(
        !host
            .get("files")
            .and_then(Json::as_array)
            .expect("files")
            .is_empty()
    );
    for other in targets {
        let name = other.get("target").and_then(Json::as_str).expect("target");
        if name != host_target()
            && !(cfg!(target_os = "macos") && name == "dmg")
            && !(cfg!(target_os = "linux") && name == "flatpak")
        {
            assert_eq!(
                other.get("status").and_then(Json::as_str),
                Some("unsupported"),
                "{name}"
            );
            assert!(
                !other
                    .get("reason")
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .is_empty()
            );
            assert!(
                other
                    .get("files")
                    .and_then(Json::as_array)
                    .expect("files")
                    .is_empty()
            );
            assert!(
                other
                    .get("commands")
                    .and_then(Json::as_array)
                    .expect("commands")
                    .is_empty()
            );
        }
    }
    let commands = json
        .get("commands")
        .and_then(Json::as_array)
        .expect("commands");
    let first = &commands[0];
    assert_eq!(first.get("program").and_then(Json::as_str), Some("cargo"));
    assert_eq!(
        first
            .get("args")
            .and_then(Json::as_array)
            .map(|args| { args.iter().filter_map(Json::as_str).collect::<Vec<_>>() }),
        Some(vec![
            "build",
            "--release",
            "--message-format=json-render-diagnostics",
            "--bin",
            "hello"
        ])
    );
    let all_files: Vec<&str> = json
        .get("files")
        .and_then(Json::as_array)
        .expect("files")
        .iter()
        .filter_map(Json::as_str)
        .collect();
    if cfg!(target_os = "macos") {
        assert!(
            all_files
                .iter()
                .any(|file| file.ends_with("Contents/Info.plist"))
        );
        assert!(
            all_files
                .iter()
                .any(|file| file.ends_with("Contents/MacOS/hello"))
        );
        assert!(
            all_files
                .iter()
                .any(|file| file.ends_with("Contents/Resources/icon.icns"))
        );
        let programs = command_strings(&json);
        assert!(programs.contains(&"hdiutil".to_string()));
        assert!(!programs.contains(&"xcrun".to_string()));
    } else if cfg!(target_os = "linux") {
        assert!(
            all_files
                .iter()
                .any(|file| file.ends_with("dev.rustui.hello.desktop"))
        );
        assert!(
            all_files
                .iter()
                .any(|file| file.ends_with("dev.rustui.hello.metainfo.xml"))
        );
        assert!(
            all_files
                .iter()
                .any(|file| file.ends_with("dev.rustui.hello.json"))
        );
        assert!(
            all_files
                .iter()
                .any(|file| file.ends_with("64x64/apps/dev.rustui.hello.png"))
        );
        let programs = command_strings(&json);
        assert!(programs.contains(&"appimagetool".to_string()));
        assert!(programs.contains(&"flatpak-builder".to_string()));
        assert!(programs.contains(&"flatpak".to_string()));
    } else {
        assert!(all_files.iter().any(|file| file.ends_with(".wxs")));
        let programs = command_strings(&json);
        assert!(programs.contains(&"wix".to_string()));
    }
    assert!(!dir.path().join("target/bundle").exists());
    assert!(!dir.path().join("target/release").exists());
}

#[test]
fn dry_run_dmg_implies_app_and_notarization_needs_signature_and_profile() {
    let dir = project("dmg");
    if !cfg!(target_os = "macos") {
        return;
    }
    let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
    full.extend(args(&["bundle", "--dry-run", "--target", "dmg", "--json"]));
    let output = cargo_rui::execute(&full);
    assert_eq!(output.exit_code, 0, "{}", output.text);
    let json = Json::parse(output.text.trim()).expect("json");
    let names: Vec<&str> = json
        .get("targets")
        .and_then(Json::as_array)
        .expect("targets")
        .iter()
        .filter_map(|target| target.get("target").and_then(Json::as_str))
        .collect();
    assert_eq!(names, vec!["app", "dmg"]);
    let commands = json
        .get("commands")
        .and_then(Json::as_array)
        .expect("commands");
    assert!(
        !commands
            .iter()
            .any(|command| { command.get("program").and_then(Json::as_str) == Some("xcrun") })
    );

    // --notarize without --sign-identity is a usage error (exit 2).
    let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
    full.extend(args(&[
        "bundle",
        "--dry-run",
        "--target",
        "dmg",
        "--notarize",
        "--notarize-profile",
        "ci-profile",
        "--json",
    ]));
    let output = cargo_rui::execute(&full);
    assert_eq!(output.exit_code, 2, "{}", output.text);
    let json = Json::parse(output.text.trim()).expect("json");
    assert_eq!(json.get("code").and_then(Json::as_str), Some("USAGE"));
    assert!(
        json.get("message")
            .and_then(Json::as_str)
            .unwrap_or("")
            .contains("--sign-identity")
    );

    // Signed but without a profile fails with the config code.
    let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
    full.extend(args(&[
        "bundle",
        "--dry-run",
        "--target",
        "dmg",
        "--notarize",
        "--sign-identity",
        "-",
        "--json",
    ]));
    let output = cargo_rui::execute(&full);
    assert_eq!(output.exit_code, 1, "{}", output.text);
    let json = Json::parse(output.text.trim()).expect("json");
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0044"));
    assert!(
        json.get("message")
            .and_then(Json::as_str)
            .unwrap_or("")
            .contains("keychain profile")
    );

    // With identity and profile the dry run signs the DMG before notarytool.
    let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
    full.extend(args(&[
        "bundle",
        "--dry-run",
        "--target",
        "dmg",
        "--notarize",
        "--sign-identity",
        "-",
        "--notarize-profile",
        "ci-profile",
        "--json",
    ]));
    let output = cargo_rui::execute(&full);
    assert_eq!(output.exit_code, 0, "{}", output.text);
    let json = Json::parse(output.text.trim()).expect("json");
    let commands = json
        .get("commands")
        .and_then(Json::as_array)
        .expect("commands");
    let xcrun = commands
        .iter()
        .filter(|command| command.get("program").and_then(Json::as_str) == Some("xcrun"))
        .count();
    assert_eq!(xcrun, 2);
    assert!(output.text.contains("notarytool"));
    assert!(output.text.contains("stapler"));
    let position = |needle: &str| {
        commands
            .iter()
            .position(|command| command.get("program").and_then(Json::as_str) == Some(needle))
            .unwrap_or_else(|| panic!("{needle} missing"))
    };
    let hdiutil_pos = position("hdiutil");
    let codesign_positions: Vec<usize> = commands
        .iter()
        .enumerate()
        .filter(|(_, command)| command.get("program").and_then(Json::as_str) == Some("codesign"))
        .map(|(index, _)| index)
        .collect();
    assert_eq!(codesign_positions.len(), 2);
    assert!(codesign_positions[0] < hdiutil_pos);
    assert!(hdiutil_pos < codesign_positions[1]);
    let notary_pos = commands
        .iter()
        .position(|command| {
            command
                .get("args")
                .and_then(Json::as_array)
                .and_then(|args| args.first())
                .and_then(Json::as_str)
                == Some("notarytool")
        })
        .expect("notarytool");
    let stapler_pos = commands
        .iter()
        .position(|command| {
            command
                .get("args")
                .and_then(Json::as_array)
                .and_then(|args| args.first())
                .and_then(Json::as_str)
                == Some("stapler")
        })
        .expect("stapler");
    assert!(codesign_positions[1] < notary_pos);
    assert!(notary_pos < stapler_pos);
    for command in commands {
        if command.get("program").and_then(Json::as_str) == Some("codesign") {
            let args: Vec<&str> = command
                .get("args")
                .and_then(Json::as_array)
                .expect("args")
                .iter()
                .filter_map(Json::as_str)
                .collect();
            assert!(!args.contains(&"--deep"), "codesign used --deep");
        }
    }
    let dmg_codesign = &commands[codesign_positions[1]];
    let last = dmg_codesign
        .get("args")
        .and_then(Json::as_array)
        .and_then(|args| args.last())
        .and_then(Json::as_str)
        .expect("codesign target");
    assert!(last.ends_with("macos-dmg/Hello.dmg"), "{last}");
}

#[test]
fn invalid_config_and_usage_fail_with_stable_codes() {
    let dir = project("invalid");
    dir.write(
        "rui.toml",
        "[bundle]\nname = \"../evil\"\nidentifier = \"dev.rustui.hello\"\n",
    );
    let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
    full.extend(args(&["bundle", "--dry-run", "--target", "app", "--json"]));
    let output = cargo_rui::execute(&full);
    assert_eq!(output.exit_code, 1);
    let json = Json::parse(output.text.trim()).expect("json");
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0044"));

    let dir = project("usage");
    for battery in [
        vec!["bundle", "--bogus", "--json"],
        vec!["bundle", "--target", "nope", "--json"],
        vec!["bundle", "--target", "--json"],
        vec!["bundle", "app", "--json"],
        vec![
            "bundle",
            "--sign-identity",
            "id",
            "--target",
            "msi",
            "--json",
        ],
        vec!["bundle", "--notarize", "--target", "dmg", "--json"],
        vec!["bundle", "--bin", "../evil", "--json"],
    ] {
        let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
        full.extend(args(&battery));
        let output = cargo_rui::execute(&full);
        assert_eq!(output.exit_code, 2, "{battery:?}: {}", output.text);
        let json = Json::parse(output.text.trim()).expect("json");
        assert_eq!(json.get("code").and_then(Json::as_str), Some("USAGE"));
    }

    let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
    full.extend(args(&["bundle", "--help"]));
    let output = cargo_rui::execute(&full);
    assert_eq!(output.exit_code, 0);
    assert!(output.text.contains("--notarize"));
    assert!(output.text.contains("--bin"));
    assert!(output.text.contains("publisher"));
}

#[test]
fn hostile_metadata_is_rejected_before_any_build() {
    let dir = project("hostile");
    for (field, value) in [
        ("name", "a\\b"),
        ("name", "a/b"),
        ("name", "a\nb"),
        ("identifier", "../evil"),
        ("identifier", "dev.evil\\x"),
        ("version", "1.2.x"),
        ("category", "Utility;Exec=evil"),
        ("homepage", "javascript:alert(1)"),
        ("license", "MIT\");evil"),
    ] {
        let name_value = if field == "name" {
            format!("{value:?}")
        } else {
            "\"Hello\"".to_string()
        };
        let identifier_value = if field == "identifier" {
            format!("{value:?}")
        } else {
            "\"dev.rustui.hello\"".to_string()
        };
        let extra = if matches!(field, "name" | "identifier") {
            String::new()
        } else {
            format!("{field} = {value:?}\n")
        };
        dir.write(
            "rui.toml",
            &format!("[bundle]\nname = {name_value}\nidentifier = {identifier_value}\n{extra}"),
        );
        let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
        full.extend(args(&["bundle", "--dry-run", "--target", "app", "--json"]));
        let output = cargo_rui::execute(&full);
        assert_eq!(output.exit_code, 1, "{field}={value}: {}", output.text);
        let json = Json::parse(output.text.trim()).expect("json");
        assert_eq!(
            json.get("code").and_then(Json::as_str),
            Some("RUI0044"),
            "{field}={value:?}: {}",
            output.text
        );
    }
}

#[test]
fn existing_output_needs_force_before_building_anything() {
    let dir = project("force");
    let existing = match host_target() {
        "app" => dir.path().join("target/bundle/macos-app/Hello.app"),
        "appimage" => dir.path().join("target/bundle/linux-appimage/Hello.AppDir"),
        _ => dir.path().join("target/bundle/windows-msi"),
    };
    std::fs::create_dir_all(&existing).expect("existing output");
    let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
    full.extend(args(&["bundle", "--target", host_target(), "--json"]));
    let output = cargo_rui::execute(&full);
    assert_eq!(output.exit_code, 1, "{}", output.text);
    let json = Json::parse(output.text.trim()).expect("json");
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0007"));
    assert!(!dir.path().join("target/release").exists());
}

#[test]
fn force_never_touches_foreign_output_folder() {
    let dir = project("foreign-out");
    let foreign = TempDir::new("foreign-target");
    std::fs::create_dir_all(foreign.path().join("windows")).expect("foreign windows");
    std::fs::write(foreign.path().join("windows/keep.txt"), "keep").expect("foreign file");
    let fake_path = TempDir::new("empty-path");
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-rui"))
        .arg("--dir")
        .arg(dir.path())
        .args(["bundle", "--target", host_target(), "--out"])
        .arg(foreign.path())
        .args(["--force", "--json"])
        .env("PATH", fake_path.path())
        .output()
        .expect("run binary");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    let json = Json::parse(stderr.trim()).expect("error json on stderr");
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0007"));
    let message = json.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(message.contains("marker"), "{message}");
    assert!(message.contains("force"), "{message}");
    assert_eq!(
        std::fs::read_to_string(foreign.path().join("windows/keep.txt")).expect("kept"),
        "keep"
    );
    assert!(!foreign.path().join(".cargo-rui-bundle").exists());
    assert!(!dir.path().join("target/release").exists());
}

#[cfg(target_os = "macos")]
#[test]
fn build_failure_shows_tail_and_streams_progress_live() {
    use std::os::unix::fs::PermissionsExt;

    let dir = project_without_icon("build-fail");
    let fake_path = TempDir::new("fake-cargo-fail");
    let cargo = fake_path.path().join("cargo");
    let script = r#"#!/bin/sh
printf 'LIVE-EARLY-SENTINEL\n' >&2
i=0
while [ $i -lt 5000 ]; do printf 'e'; i=$((i+1)); done
printf '\nLIVE-LAST-ERR\n' >&2
printf 'OUT-EARLY\n'
i=0
while [ $i -lt 5000 ]; do printf 'o'; i=$((i+1)); done
printf '\nOUT-LAST\n'
exit 9
"#;
    std::fs::write(&cargo, script).expect("fake cargo");
    std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755))
        .expect("chmod fake cargo");
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-rui"))
        .arg("--dir")
        .arg(dir.path())
        .args(["bundle", "--target", "app"])
        .env("PATH", fake_path.path())
        .output()
        .expect("run binary");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("RUI0046"), "{stderr}");
    assert!(stderr.contains("LIVE-LAST-ERR"), "tail of stderr missing");
    assert!(stderr.contains("OUT-LAST"), "tail of stdout missing");
    assert!(!stderr.contains("OUT-EARLY"), "stdout was not tailed");
    let live = stderr
        .find("LIVE-EARLY-SENTINEL")
        .expect("live stderr progress must be forwarded");
    let error_start = stderr.find("RUI0046").expect("error marker");
    assert!(
        live < error_start,
        "progress must be streamed before the final error:\n{stderr}"
    );
    assert!(!dir.path().join("target/bundle").exists());
}

#[cfg(target_os = "macos")]
#[test]
fn cargo_json_output_selects_binary_and_keeps_json_stdout_valid() {
    use std::os::unix::fs::PermissionsExt;

    let dir = project_without_icon("cargo-json");
    std::fs::remove_file(dir.path().join("src/main.rs")).expect("remove main");
    dir.write(
        "Cargo.toml",
        "[package]\nname = \"hello\"\nversion = \"0.3.0\"\ndefault-run = \"second\"\n\n[[bin]]\nname = \"first\"\npath = \"src/first.rs\"\n\n[[bin]]\nname = \"second\"\npath = \"src/second.rs\"\n",
    );
    let fake_path = TempDir::new("fake-cargo-ok");
    let cargo = fake_path.path().join("cargo");
    let script = r#"#!/bin/sh
set -eu
bin=""
prev=""
for arg in "$@"; do
  if [ "$prev" = "1" ]; then bin="$arg"; prev=""; fi
  if [ "$arg" = "--bin" ]; then prev="1"; fi
done
root=$(pwd)
mkdir -p "$root/fake-target/release"
exe="$root/fake-target/release/$bin"
printf '#!/bin/sh\nexit 0\n' > "$exe"
chmod +x "$exe"
printf 'building %s\n' "$bin" >&2
printf '{"reason":"compiler-artifact","target":{"name":"%s","kind":["bin"]},"executable":"%s"}\n' "$bin" "$exe"
"#;
    std::fs::write(&cargo, script).expect("fake cargo");
    std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755))
        .expect("chmod fake cargo");
    let out = TempDir::new("cargo-json-out");
    let path_with_tools = format!("{}:/bin:/usr/bin", fake_path.path().display());
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-rui"))
        .arg("--dir")
        .arg(dir.path())
        .args(["bundle", "--target", "app", "--out"])
        .arg(out.path())
        .args(["--json"])
        .env("PATH", &path_with_tools)
        .output()
        .expect("run binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "bundle failed:\nstdout: {stdout}\nstderr: {stderr}"
    );
    let json = Json::parse(stdout.trim()).expect("stdout must stay valid json");
    assert_eq!(json.get("ok").and_then(Json::as_bool), Some(true));
    assert_eq!(json.get("binary").and_then(Json::as_str), Some("second"));
    let commands = json
        .get("commands")
        .and_then(Json::as_array)
        .expect("commands");
    let cargo_args: Vec<&str> = commands[0]
        .get("args")
        .and_then(Json::as_array)
        .expect("args")
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert!(cargo_args.contains(&"--message-format=json-render-diagnostics"));
    let bin_position = cargo_args
        .iter()
        .position(|arg| *arg == "--bin")
        .expect("--bin argument");
    assert_eq!(cargo_args[bin_position + 1], "second");
    assert!(
        !stderr.contains("building second"),
        "json mode must not stream progress to stderr: {stderr}"
    );
    let app = out.path().join("macos-app/Hello.app");
    let executable = app.join("Contents/MacOS/second");
    assert!(executable.is_file());
    assert!(
        !app.join("Contents/MacOS/hello").exists(),
        "only the selected binary is staged"
    );
    assert!(!app.join("Contents/MacOS/first").exists());
    let plist = std::fs::read_to_string(app.join("Contents/Info.plist")).expect("plist");
    assert!(plist.contains("<string>second</string>"));
    let binary_bytes = std::fs::read(&executable).expect("binary");
    assert!(!binary_bytes.is_empty());
    let target = find_target(&json, "app");
    assert_eq!(target.get("status").and_then(Json::as_str), Some("built"));
    assert!(out.path().join(".cargo-rui-bundle").is_file());
}

#[cfg(target_os = "macos")]
#[test]
fn binary_selection_ambiguity_and_overrides_are_reported() {
    let dir = project("binary-selection");
    std::fs::remove_file(dir.path().join("src/main.rs")).expect("remove main");
    dir.write(
        "Cargo.toml",
        "[package]\nname = \"hello\"\nversion = \"0.3.0\"\n\n[[bin]]\nname = \"first\"\npath = \"src/first.rs\"\n\n[[bin]]\nname = \"second\"\npath = \"src/second.rs\"\n",
    );
    let run = |extra: &[&str]| {
        let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
        full.extend(args(&["bundle", "--dry-run", "--target", "app", "--json"]));
        full.extend(args(extra));
        cargo_rui::execute(&full)
    };
    let output = run(&[]);
    assert_eq!(output.exit_code, 1, "{}", output.text);
    let json = Json::parse(output.text.trim()).expect("json");
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0044"));
    let message = json.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(message.contains("first"), "{message}");
    assert!(message.contains("second"), "{message}");
    assert!(message.contains("--bin"), "{message}");

    dir.write(
        "Cargo.toml",
        "[package]\nname = \"hello\"\nversion = \"0.3.0\"\ndefault-run = \"second\"\n\n[[bin]]\nname = \"first\"\npath = \"src/first.rs\"\n\n[[bin]]\nname = \"second\"\npath = \"src/second.rs\"\n",
    );
    let output = run(&[]);
    assert_eq!(output.exit_code, 0, "{}", output.text);
    let json = Json::parse(output.text.trim()).expect("json");
    assert_eq!(json.get("binary").and_then(Json::as_str), Some("second"));
    let commands = json
        .get("commands")
        .and_then(Json::as_array)
        .expect("commands");
    let cargo_args: Vec<&str> = commands[0]
        .get("args")
        .and_then(Json::as_array)
        .expect("args")
        .iter()
        .filter_map(Json::as_str)
        .collect();
    let bin_position = cargo_args
        .iter()
        .position(|arg| *arg == "--bin")
        .expect("--bin");
    assert_eq!(cargo_args[bin_position + 1], "second");

    let output = run(&["--bin", "first"]);
    assert_eq!(output.exit_code, 0, "{}", output.text);
    let json = Json::parse(output.text.trim()).expect("json");
    assert_eq!(json.get("binary").and_then(Json::as_str), Some("first"));

    dir.write(
        "rui.toml",
        "[project]\nname = \"hello\"\n\n[bundle]\nname = \"Hello\"\nidentifier = \"dev.rustui.hello\"\nbinary = \"first\"\nicon = \"icon.png\"\n",
    );
    let output = run(&[]);
    assert_eq!(output.exit_code, 0, "{}", output.text);
    let json = Json::parse(output.text.trim()).expect("json");
    assert_eq!(json.get("binary").and_then(Json::as_str), Some("first"));

    let output = run(&["--bin", "missing"]);
    assert_eq!(output.exit_code, 1, "{}", output.text);
    let json = Json::parse(output.text.trim()).expect("json");
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0044"));
    let message = json.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(message.contains("first, second"), "{message}");
}

#[test]
fn icon_list_and_png_dimensions_are_validated() {
    let dir = project("icons");
    dir.write_bytes("icon.icns", b"icns");
    dir.write_bytes("icon.ico", b"ico");
    dir.write_bytes("icon.png", &png_header(128, 128));
    dir.write(
        "rui.toml",
        "[bundle]\nname = \"Hello\"\nidentifier = \"dev.rustui.hello\"\nicon = [\"icon.icns\", \"icon.png\", \"icon.ico\"]\n",
    );
    let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
    full.extend(args(&["bundle", "--dry-run", "--target", "app", "--json"]));
    let output = cargo_rui::execute(&full);
    assert_eq!(output.exit_code, 0, "{}", output.text);
    if cfg!(target_os = "macos") {
        let json = Json::parse(output.text.trim()).expect("json");
        let files: Vec<&str> = json
            .get("files")
            .and_then(Json::as_array)
            .expect("files")
            .iter()
            .filter_map(Json::as_str)
            .collect();
        assert!(
            files
                .iter()
                .any(|file| file.ends_with("Contents/Resources/icon.icns"))
        );
        let app = find_target(&json, "app");
        let warnings = app
            .get("warnings")
            .and_then(Json::as_array)
            .expect("warnings");
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    dir.write_bytes("icon.png", &png_header(64, 32));
    dir.write(
        "rui.toml",
        "[bundle]\nname = \"Hello\"\nidentifier = \"dev.rustui.hello\"\nicon = \"icon.png\"\n",
    );
    let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
    full.extend(args(&["bundle", "--dry-run", "--target", "app", "--json"]));
    let output = cargo_rui::execute(&full);
    assert_eq!(output.exit_code, 1, "{}", output.text);
    let json = Json::parse(output.text.trim()).expect("json");
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0044"));
    let message = json.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(message.contains("square"), "{message}");
}

#[cfg(target_os = "macos")]
#[test]
fn missing_suitable_icon_is_a_warning_in_the_result() {
    let dir = project_without_icon("icon-warning");
    dir.write_bytes("icon.ico", b"ico");
    dir.write(
        "rui.toml",
        "[bundle]\nname = \"Hello\"\nidentifier = \"dev.rustui.hello\"\nicon = \"icon.ico\"\n",
    );
    let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
    full.extend(args(&["bundle", "--dry-run", "--target", "app", "--json"]));
    let output = cargo_rui::execute(&full);
    assert_eq!(output.exit_code, 0, "{}", output.text);
    let json = Json::parse(output.text.trim()).expect("json");
    let app = find_target(&json, "app");
    let warnings = app
        .get("warnings")
        .and_then(Json::as_array)
        .expect("warnings");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    let warning = warnings[0].as_str().unwrap_or("");
    assert!(warning.contains(".icns or .png"), "{warning}");
    let files: Vec<&str> = app
        .get("files")
        .and_then(Json::as_array)
        .expect("files")
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert!(!files.iter().any(|file| file.contains("Resources")));
}

#[test]
fn publisher_is_accepted_in_bundle_config() {
    let dir = project_without_icon("publisher");
    dir.write(
        "rui.toml",
        "[bundle]\nname = \"Hello\"\nidentifier = \"dev.rustui.hello\"\npublisher = \"Acme & Co\"\n",
    );
    let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
    full.extend(args(&["bundle", "--dry-run", "--target", "app", "--json"]));
    let output = cargo_rui::execute(&full);
    assert_eq!(output.exit_code, 0, "{}", output.text);
    let json = Json::parse(output.text.trim()).expect("json");
    assert_eq!(json.get("ok").and_then(Json::as_bool), Some(true));
}

#[test]
fn relative_project_root_is_made_absolute_before_planning() {
    let parent = TempDir::new("relative-root");
    let child = parent.path().join("relative-app");
    std::fs::create_dir_all(child.join("src")).expect("child src");
    std::fs::write(
        child.join("Cargo.toml"),
        "[package]\nname = \"hello\"\nversion = \"0.3.0\"\n",
    )
    .expect("cargo");
    std::fs::write(child.join("src/main.rs"), "fn main() {}\n").expect("main");
    std::fs::write(
        child.join("rui.toml"),
        "[project]\nname = \"hello\"\n\n[bundle]\nname = \"Hello\"\nidentifier = \"dev.rustui.hello\"\n",
    )
    .expect("rui");
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-rui"))
        .current_dir(parent.path())
        .args([
            "--dir",
            "relative-app",
            "bundle",
            "--dry-run",
            "--target",
            "app",
            "--sign-identity",
            "Developer ID Test",
            "--json",
        ])
        .output()
        .expect("run binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "bundle failed:\nstdout: {stdout}\nstderr: {stderr}"
    );
    let json = Json::parse(stdout.trim()).expect("json");
    let root = json.get("root").and_then(Json::as_str).expect("root field");
    assert!(
        Path::new(root).is_absolute(),
        "root {root:?} is not absolute"
    );
    assert_eq!(
        std::fs::canonicalize(root).expect("canonical root"),
        std::fs::canonicalize(&child).expect("canonical child")
    );
    if cfg!(target_os = "macos") {
        let commands = json
            .get("commands")
            .and_then(Json::as_array)
            .expect("commands");
        let codesign = commands
            .iter()
            .find(|command| command.get("program").and_then(Json::as_str) == Some("codesign"))
            .expect("codesign command");
        let target = codesign
            .get("args")
            .and_then(Json::as_array)
            .and_then(|args| args.last())
            .and_then(Json::as_str)
            .expect("codesign target");
        assert!(
            Path::new(target).is_absolute(),
            "target {target:?} relative"
        );
        assert!(target.ends_with("macos-app/Hello.app"), "{target}");
        assert!(
            Path::new(target).starts_with(std::fs::canonicalize(&child).expect("canon")),
            "target {target:?} escapes project root"
        );
    }
}

#[test]
fn missing_tools_use_fake_path_and_name_the_install_hint() {
    let dir = project("fake-path");
    let fake_path = TempDir::new("empty-path");
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-rui"))
        .arg("--dir")
        .arg(dir.path())
        .args(["bundle", "--target", host_target(), "--json"])
        .env("PATH", fake_path.path())
        .output()
        .expect("run binary");
    assert!(!output.status.success());
    let text = String::from_utf8_lossy(&output.stderr);
    let json = Json::parse(text.trim()).expect("error json on stderr");
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0045"));
    let message = json.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(message.contains("cargo"), "{message}");
    assert!(message.contains("rustup"), "{message}");
    assert!(!dir.path().join("target/release").exists());
    assert!(!dir.path().join("target/bundle").exists());
}

#[cfg(unix)]
#[test]
fn missing_tool_after_cargo_is_reported_without_running_build() {
    use std::os::unix::fs::PermissionsExt;

    let dir = project("missing-tool");
    let fake_path = TempDir::new("fake-cargo");
    let cargo = fake_path.path().join("cargo");
    std::fs::write(&cargo, "#!/bin/sh\nexit 0\n").expect("fake cargo");
    std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755))
        .expect("chmod fake cargo");
    if cfg!(target_os = "macos") {
        let sips = fake_path.path().join("sips");
        std::fs::write(&sips, "#!/bin/sh\nexit 0\n").expect("fake sips");
        std::fs::set_permissions(&sips, std::fs::Permissions::from_mode(0o755))
            .expect("chmod fake sips");
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_cargo-rui"));
    command
        .arg("--dir")
        .arg(dir.path())
        .args(["bundle", "--json"]);
    let expected_tool = if cfg!(target_os = "macos") {
        command.args(["--target", "app", "--sign-identity", "Developer ID Test"]);
        "codesign"
    } else if cfg!(target_os = "linux") {
        command.args(["--target", "appimage"]);
        "appimagetool"
    } else {
        command.args(["--target", "msi"]);
        "wix"
    };
    let output = command
        .env("PATH", fake_path.path())
        .output()
        .expect("run binary");
    assert!(!output.status.success());
    let text = String::from_utf8_lossy(&output.stderr);
    let json = Json::parse(text.trim()).expect("error json");
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0045"));
    let message = json.get("message").and_then(Json::as_str).unwrap_or("");
    assert!(message.contains(expected_tool), "{message}");
    assert!(message.contains("install"), "{message}");
    assert!(
        !dir.path().join("target/bundle").exists(),
        "preflight must fail before writing output"
    );
}

#[cfg(unix)]
#[test]
fn symlinked_icon_outside_the_project_is_rejected() {
    let dir = project("icon-symlink");
    std::fs::remove_file(dir.path().join("icon.png")).expect("remove icon");
    let outside = TempDir::new("icon-outside");
    let outside_icon = outside.path().join("icon.png");
    std::fs::write(&outside_icon, png_header(64, 64)).expect("outside icon");
    std::os::unix::fs::symlink(&outside_icon, dir.path().join("icon.png")).expect("symlink");
    dir.write(
        "rui.toml",
        "[bundle]\nname = \"Hello\"\nidentifier = \"dev.rustui.hello\"\nicon = \"icon.png\"\n",
    );
    let mut full = vec!["--dir".to_string(), dir.path().display().to_string()];
    full.extend(args(&["bundle", "--dry-run", "--target", "app", "--json"]));
    let output = cargo_rui::execute(&full);
    assert_eq!(output.exit_code, 1, "{}", output.text);
    let json = Json::parse(output.text.trim()).expect("json");
    assert_eq!(json.get("code").and_then(Json::as_str), Some("RUI0042"));
}

#[cfg(target_os = "macos")]
static HELLO_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(target_os = "macos")]
struct HelloFilesGuard(Vec<PathBuf>);

#[cfg(target_os = "macos")]
impl Drop for HelloFilesGuard {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(target_os = "macos")]
fn prepare_hello_config(hello: &Path) -> HelloFilesGuard {
    let config_path = hello.join("rui.toml");
    let icon_path = hello.join("icon.png");
    assert!(
        !config_path.exists(),
        "fixtures/hello/rui.toml must not exist before this test"
    );
    assert!(
        !icon_path.exists(),
        "fixtures/hello/icon.png must not exist before this test"
    );
    let guard = HelloFilesGuard(vec![config_path.clone(), icon_path.clone()]);
    let source = TempDir::new("hello-icon-source");
    let small = source.path().join("small.png");
    std::fs::write(&small, valid_png_1x1()).expect("write 1x1 png");
    let status = Command::new("sips")
        .args(["-z", "256", "256"])
        .arg(&small)
        .arg("--out")
        .arg(&icon_path)
        .status()
        .expect("run sips to prepare icon");
    assert!(status.success(), "sips resize failed");
    std::fs::write(
        &config_path,
        "[project]\nname = \"hello\"\n\n[bundle]\nname = \"Hello\"\nidentifier = \"dev.rustui.hello\"\ncategory = \"Utility\"\ncopyright = \"Copyright 2026 rust-ui\"\npublisher = \"rust-ui\"\ndescription = \"Hello World gate app\"\nlicense = \"MIT OR Apache-2.0\"\nicon = \"icon.png\"\n",
    )
    .expect("write temporary rui.toml");
    guard
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "builds fixtures/hello in release mode (slow); run with cargo test -p cargo-rui --test bundle -- --ignored"]
fn real_app_bundle_of_hello_on_macos() {
    let _lock = HELLO_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let hello = repo.join("fixtures/hello");
    let _guard = prepare_hello_config(&hello);
    let out = TempDir::new("hello-app");
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-rui"))
        .arg("--dir")
        .arg(&hello)
        .args(["bundle", "--target", "app", "--out"])
        .arg(out.path())
        .args(["--sign-identity", "-", "--force", "--json"])
        .output()
        .expect("run cargo-rui");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "bundle failed:\nstdout: {stdout}\nstderr: {stderr}"
    );
    let json = Json::parse(stdout.trim()).expect("bundle json");
    assert_eq!(json.get("ok").and_then(Json::as_bool), Some(true));
    let app = out.path().join("macos-app/Hello.app");
    let plist_path = app.join("Contents/Info.plist");
    assert!(plist_path.is_file());
    assert!(app.join("Contents/PkgInfo").is_file());
    let binary = app.join("Contents/MacOS/hello");
    assert!(binary.is_file());
    let icon = app.join("Contents/Resources/icon.icns");
    assert!(icon.is_file(), "sips must generate the .icns icon");
    assert!(!std::fs::read(&icon).expect("icon bytes").is_empty());
    let plist = std::fs::read_to_string(&plist_path).expect("plist");
    assert!(plist.contains("<string>dev.rustui.hello</string>"));
    assert!(plist.contains("<string>hello</string>"));
    // hello and cargo-rui share the workspace version.
    let version = env!("CARGO_PKG_VERSION");
    assert!(plist.contains(&format!("<string>{version}</string>")));
    assert!(plist.contains("<string>icon.icns</string>"));
    let plutil = Command::new("plutil")
        .args(["-lint"])
        .arg(&plist_path)
        .output()
        .expect("run plutil");
    assert!(
        plutil.status.success(),
        "plutil -lint failed: {}",
        String::from_utf8_lossy(&plutil.stderr)
    );
    let verify = Command::new("codesign")
        .args(["--verify", "--strict", "--verbose=2"])
        .arg(&app)
        .output()
        .expect("run codesign verify");
    assert!(
        verify.status.success(),
        "codesign verify failed: {}",
        String::from_utf8_lossy(&verify.stderr)
    );
    let binary_text = std::fs::read(&binary).expect("binary");
    assert!(!binary_text.is_empty());
    assert!(!app.join("../evil").exists());
}

#[cfg(target_os = "macos")]
struct MountGuard {
    mount: PathBuf,
    attached: bool,
}

#[cfg(target_os = "macos")]
impl Drop for MountGuard {
    fn drop(&mut self) {
        if self.attached {
            let _ = Command::new("hdiutil")
                .arg("detach")
                .arg(&self.mount)
                .arg("-quiet")
                .status();
            let _ = Command::new("hdiutil")
                .arg("detach")
                .arg(&self.mount)
                .arg("-force")
                .status();
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "builds fixtures/hello in release mode (slow); run with cargo test -p cargo-rui --test bundle -- --ignored"]
fn real_dmg_of_hello_mounts_with_app_and_applications_link() {
    let _lock = HELLO_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let hello = repo.join("fixtures/hello");
    let _guard = prepare_hello_config(&hello);
    let out = TempDir::new("hello-dmg");
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-rui"))
        .arg("--dir")
        .arg(&hello)
        .args(["bundle", "--target", "dmg", "--out"])
        .arg(out.path())
        .args(["--sign-identity", "-", "--force", "--json"])
        .output()
        .expect("run cargo-rui");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "bundle failed:\nstdout: {stdout}\nstderr: {stderr}"
    );
    let json = Json::parse(stdout.trim()).expect("bundle json");
    assert_eq!(json.get("ok").and_then(Json::as_bool), Some(true));
    let dmg = out.path().join("macos-dmg/Hello.dmg");
    assert!(dmg.is_file(), "expected DMG at {}", dmg.display());
    let verify = Command::new("codesign")
        .args(["--verify", "--strict"])
        .arg(&dmg)
        .output()
        .expect("run codesign verify on dmg");
    assert!(
        verify.status.success(),
        "codesign verify dmg failed: {}",
        String::from_utf8_lossy(&verify.stderr)
    );
    let mount = TempDir::new("hello-mount");
    let attach = Command::new("hdiutil")
        .args(["attach", "-nobrowse", "-readonly", "-mountpoint"])
        .arg(mount.path())
        .arg(&dmg)
        .output()
        .expect("run hdiutil attach");
    assert!(
        attach.status.success(),
        "hdiutil attach failed: {}",
        String::from_utf8_lossy(&attach.stderr)
    );
    let mut mount_guard = MountGuard {
        mount: mount.path().to_path_buf(),
        attached: true,
    };
    let mounted_app = mount.path().join("Hello.app");
    assert!(
        mounted_app.is_dir(),
        "DMG root must contain Hello.app, got: {:?}",
        std::fs::read_dir(mount.path())
            .map(|entries| entries
                .filter_map(Result::ok)
                .map(|entry| entry.file_name())
                .collect::<Vec<_>>())
            .unwrap_or_default()
    );
    assert!(mounted_app.join("Contents/Info.plist").is_file());
    let applications = mount.path().join("Applications");
    let metadata = std::fs::symlink_metadata(&applications).expect("Applications link");
    assert!(
        metadata.file_type().is_symlink(),
        "Applications must be a symlink"
    );
    assert_eq!(
        std::fs::read_link(&applications).expect("readlink"),
        Path::new("/Applications")
    );
    let detach = Command::new("hdiutil")
        .arg("detach")
        .arg(mount.path())
        .arg("-quiet")
        .output()
        .expect("run hdiutil detach");
    assert!(
        detach.status.success(),
        "hdiutil detach failed: {}",
        String::from_utf8_lossy(&detach.stderr)
    );
    mount_guard.attached = false;
}
