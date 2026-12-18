//! Compile-fail UI tests for the procedural macros.
//!
//! Each case under `tests/ui/cases` is compiled with the workspace `rui` rlib.
//! Lines starting with `//~` list substrings that must appear in the compiler
//! stderr. A case without `//~` lines must compile successfully.
//!
//! Directives:
//! - `//@ manifest: <relative path>` sets `CARGO_MANIFEST_DIR` to that fixture
//!   directory under `tests/ui`, so a case can exercise a custom or invalid
//!   `theme.toml`.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn running_profile_dir() -> PathBuf {
    let exe = std::env::current_exe().expect("current test executable");
    for ancestor in exe.ancestors().skip(1) {
        if ancestor.file_name().and_then(|name| name.to_str()) == Some("deps")
            && let Some(parent) = ancestor.parent()
        {
            return parent.to_path_buf();
        }
    }
    for ancestor in exe.ancestors().skip(1) {
        let name = ancestor.file_name().and_then(|name| name.to_str());
        if matches!(name, Some("debug" | "release")) || ancestor.join("incremental").is_dir() {
            return ancestor.to_path_buf();
        }
    }
    let profile = std::env::var("PROFILE").unwrap_or_else(|_| String::from("debug"));
    let root = find_target_root(&workspace_root().join("target").join(&profile))
        .unwrap_or_else(|| workspace_root().join("target"));
    root.join(profile)
}

fn find_target_root(profile_dir: &Path) -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CARGO_TARGET_DIR") {
        let dir = PathBuf::from(dir);
        let candidates = if dir.is_absolute() {
            vec![dir]
        } else {
            let mut candidates = vec![workspace_root().join(&dir)];
            if let Ok(cwd) = std::env::current_dir() {
                candidates.push(cwd.join(&dir));
            }
            candidates
        };
        let profile_canon =
            fs::canonicalize(profile_dir).unwrap_or_else(|_| profile_dir.to_path_buf());
        for candidate in candidates {
            let candidate_canon =
                fs::canonicalize(&candidate).unwrap_or_else(|_| candidate.clone());
            let Ok(relative) = profile_canon.strip_prefix(&candidate_canon) else {
                continue;
            };
            let depth = relative.components().count();
            if (1..=2).contains(&depth) {
                return Some(candidate);
            }
        }
    }
    for ancestor in profile_dir.ancestors().skip(1) {
        if ancestor.join(".rustc_info.json").is_file() {
            return Some(ancestor.to_path_buf());
        }
    }
    let mut marker_root = None;
    for ancestor in profile_dir.ancestors().skip(1) {
        let depth = profile_dir
            .strip_prefix(ancestor)
            .map(|relative| relative.components().count())
            .unwrap_or(usize::MAX);
        if depth <= 2 && ancestor.join("CACHEDIR.TAG").is_file() {
            marker_root = Some(ancestor.to_path_buf());
        }
    }
    if marker_root.is_some() {
        return marker_root;
    }
    let workspace_target = workspace_root().join("target");
    if profile_dir.starts_with(&workspace_target) {
        return Some(workspace_target);
    }
    profile_dir.parent().map(Path::to_path_buf)
}

fn profile_name(profile_dir: &Path) -> String {
    profile_dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("debug")
        .to_string()
}

fn host_profile_dir(profile_dir: &Path, target_root: &Path) -> PathBuf {
    let host = target_root.join(profile_name(profile_dir));
    if host == profile_dir || !host.exists() {
        profile_dir.to_path_buf()
    } else {
        host
    }
}

fn target_triple(profile_dir: &Path, target_root: &Path) -> Option<String> {
    let relative = profile_dir
        .strip_prefix(target_root)
        .map(Path::to_path_buf)
        .or_else(|_| {
            let profile_canon =
                fs::canonicalize(profile_dir).unwrap_or_else(|_| profile_dir.to_path_buf());
            let root_canon =
                fs::canonicalize(target_root).unwrap_or_else(|_| target_root.to_path_buf());
            profile_canon
                .strip_prefix(&root_canon)
                .map(Path::to_path_buf)
        })
        .ok()?;
    let components: Vec<_> = relative.components().collect();
    if components.len() == 2 {
        components[0].as_os_str().to_str().map(str::to_string)
    } else {
        None
    }
}

fn collect_dirs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_dirs(&path, out);
        } else if path.is_file() {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            if (name.ends_with(".rlib") || name.ends_with(".dylib") || name.ends_with(".so"))
                && let Some(parent) = path.parent()
            {
                out.push(parent.to_path_buf());
            }
        }
    }
}

fn collect_library_dirs(profile_dir: &Path, out: &mut Vec<PathBuf>) {
    let deps = profile_dir.join("deps");
    if deps.is_dir() {
        out.push(deps);
    }
    let mut build_dirs = Vec::new();
    collect_dirs(&profile_dir.join("build"), &mut build_dirs);
    out.extend(build_dirs);
    let has_profile_libs = fs::read_dir(profile_dir).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.ends_with(".rlib")
                || name.ends_with(".dylib")
                || name.ends_with(".so")
                || name.ends_with(".dll")
        })
    });
    if has_profile_libs {
        out.push(profile_dir.to_path_buf());
    }
}

fn consider_rlib(best: &mut Option<(SystemTime, PathBuf)>, path: &Path, metadata: &fs::Metadata) {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    let is_rui = name == "librui.rlib" || (name.starts_with("librui-") && name.ends_with(".rlib"));
    if !is_rui {
        return;
    }
    let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    if best.as_ref().is_none_or(|(current, _)| modified > *current) {
        *best = Some((modified, path.to_path_buf()));
    }
}

fn rui_rlib_in_profile(profile_dir: &Path) -> Option<PathBuf> {
    let mut best: Option<(SystemTime, PathBuf)> = None;
    let deps = profile_dir.join("deps");
    if let Ok(entries) = fs::read_dir(&deps) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file()
                && let Ok(metadata) = entry.metadata()
            {
                consider_rlib(&mut best, &path, &metadata);
            }
        }
    }
    let build = profile_dir.join("build").join("rui");
    if let Ok(entries) = fs::read_dir(&build) {
        for entry in entries.flatten() {
            let out = entry.path().join("out");
            let Ok(files) = fs::read_dir(&out) else {
                continue;
            };
            for file in files.flatten() {
                let path = file.path();
                if path.is_file()
                    && let Ok(metadata) = file.metadata()
                {
                    consider_rlib(&mut best, &path, &metadata);
                }
            }
        }
    }
    if let Ok(entries) = fs::read_dir(profile_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file()
                && let Ok(metadata) = entry.metadata()
            {
                consider_rlib(&mut best, &path, &metadata);
            }
        }
    }
    best.map(|(_, path)| path)
}

fn rui_rlib(target_profile: &Path, host_profile: &Path) -> PathBuf {
    if let Some(path) = rui_rlib_in_profile(target_profile) {
        return path;
    }
    if host_profile != target_profile
        && let Some(path) = rui_rlib_in_profile(host_profile)
    {
        return path;
    }
    panic!(
        "librui rlib exists in {} or {}; run cargo test -p rui --test ui to build it",
        target_profile.display(),
        host_profile.display()
    )
}

fn rustc_command() -> PathBuf {
    std::env::var_os("RUSTC")
        .or_else(|| option_env!("RUSTC").map(OsString::from))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("rustc"))
}

struct BuildContext {
    rustc: PathBuf,
    rlib: PathBuf,
    search_dirs: Vec<PathBuf>,
    target: Option<String>,
    out_root: PathBuf,
}

impl BuildContext {
    fn discover() -> Self {
        let profile_dir = running_profile_dir();
        let target_root = find_target_root(&profile_dir)
            .unwrap_or_else(|| profile_dir.parent().unwrap().to_path_buf());
        let host_profile = host_profile_dir(&profile_dir, &target_root);
        let rlib = rui_rlib(&profile_dir, &host_profile);
        let mut search_dirs = Vec::new();
        collect_library_dirs(&profile_dir, &mut search_dirs);
        if host_profile != profile_dir {
            collect_library_dirs(&host_profile, &mut search_dirs);
        }
        search_dirs.sort();
        search_dirs.dedup();
        let target = target_triple(&profile_dir, &target_root);
        BuildContext {
            rustc: rustc_command(),
            rlib,
            search_dirs,
            target,
            out_root: target_root.join("tmp").join("rui-ui-tests"),
        }
    }
}

struct Case {
    name: String,
    source: String,
    expectations: Vec<String>,
    manifest: Option<PathBuf>,
}

fn parse_case(path: &Path, fixtures: &Path) -> Case {
    let source = fs::read_to_string(path).expect("read UI case");
    let mut expectations = Vec::new();
    let mut manifest = None;
    for line in source.lines() {
        let trimmed = line.trim();
        if let Some(expected) = trimmed.strip_prefix("//~") {
            expectations.push(expected.trim().to_string());
        } else if let Some(manifest_dir) = trimmed.strip_prefix("//@ manifest:") {
            manifest = Some(fixtures.join(manifest_dir.trim()));
        }
    }
    Case {
        name: path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("case")
            .to_string(),
        source,
        expectations,
        manifest,
    }
}

fn compile_case(case: &Case, context: &BuildContext) -> (bool, String) {
    let case_dir = context.out_root.join(&case.name);
    let _ = fs::remove_dir_all(&case_dir);
    fs::create_dir_all(&case_dir).expect("create UI output dir");
    let source_path = case_dir.join("case.rs");
    fs::write(&source_path, &case.source).expect("write UI case");
    let mut command = Command::new(&context.rustc);
    command
        .arg("--edition=2024")
        .arg("--crate-type=lib")
        .arg("--emit=metadata")
        .arg("--out-dir")
        .arg(&case_dir);
    if let Some(triple) = &context.target {
        command.arg("--target").arg(triple);
    }
    command
        .arg("--extern")
        .arg(format!("rui={}", context.rlib.display()))
        .arg(&source_path);
    for dir in &context.search_dirs {
        command
            .arg("-L")
            .arg(format!("dependency={}", dir.display()));
    }
    if let Some(manifest) = &case.manifest {
        command.env("CARGO_MANIFEST_DIR", manifest);
    } else {
        command.env_remove("CARGO_MANIFEST_DIR");
    }
    let output = command.output().expect("run rustc for UI test");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn macro_compile_errors_match_expected_messages() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let ui_dir = manifest_dir.join("tests").join("ui");
    let cases_dir = ui_dir.join("cases");
    let context = BuildContext::discover();

    let mut paths: Vec<PathBuf> = fs::read_dir(&cases_dir)
        .expect("UI cases directory")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "UI cases exist");

    let mut failures = Vec::new();
    for path in paths {
        let case = parse_case(&path, &ui_dir);
        let (success, stderr) = compile_case(&case, &context);
        if case.expectations.is_empty() {
            if !success {
                failures.push(format!(
                    "{} should compile but failed:\n{stderr}",
                    case.name
                ));
            }
        } else {
            if success {
                failures.push(format!(
                    "{} should fail to compile but succeeded",
                    case.name
                ));
                continue;
            }
            for expected in &case.expectations {
                if !stderr.contains(expected) {
                    failures.push(format!(
                        "{} missing expected message {:?}\nstderr:\n{stderr}",
                        case.name, expected
                    ));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "UI test failures:\n{}",
        failures.join("\n---\n")
    );
}

fn quote_rust_str(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

#[test]
fn catalog_examples_match_runtime_parse_class() {
    let catalog = rui::style::utility_catalog();
    assert!(!catalog.is_empty(), "utility catalog has examples");
    let context = BuildContext::discover();

    let case_dir = context
        .out_root
        .parent()
        .expect("target tmp dir")
        .join("rui-catalog-macros");
    let _ = fs::remove_dir_all(&case_dir);
    fs::create_dir_all(&case_dir).expect("create catalog output dir");
    let source_path = case_dir.join("catalog.rs");
    let mut source = String::from(
        "fn main() {\n    let theme = rui::Theme::default();\n    let cases: &[(&str, rui::Class)] = &[\n",
    );
    for info in catalog {
        let lit = quote_rust_str(info.example);
        source.push_str(&format!("        ({lit}, rui::tw!({lit})),\n"));
    }
    source.push_str(
        r#"    ];
    for (source, class) in cases {
        let runtime = rui::parse_class(source, &theme)
            .unwrap_or_else(|errors| panic!("catalog example `{source}` failed: {errors:?}"));
        assert_eq!(class.source(), runtime.source(), "source mismatch for {source}");
        assert_eq!(
            class.decls(),
            runtime.decls(),
            "declarations mismatch for {source}"
        );
        assert_eq!(
            class.is_group(),
            runtime.is_group(),
            "group marker mismatch for {source}"
        );
    }
    assert_eq!(cases.len(), rui::style::utility_catalog().len());
}
"#,
    );
    fs::write(&source_path, source).expect("write catalog test program");

    let binary_path = case_dir.join("catalog_bin");
    let mut command = Command::new(&context.rustc);
    command.arg("--edition=2024");
    if let Some(triple) = &context.target {
        command.arg("--target").arg(triple);
    }
    command
        .arg("--extern")
        .arg(format!("rui={}", context.rlib.display()))
        .arg("-o")
        .arg(&binary_path)
        .arg(&source_path);
    for dir in &context.search_dirs {
        command
            .arg("-L")
            .arg(format!("dependency={}", dir.display()));
    }
    command.env_remove("CARGO_MANIFEST_DIR");
    let compile = command.output().expect("run rustc for catalog test");
    assert!(
        compile.status.success(),
        "catalog macro program failed to compile:\n{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new(&binary_path)
        .output()
        .expect("run catalog macro program");
    assert!(
        run.status.success(),
        "catalog macro program failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
}

#[test]
fn build_context_finds_artifacts_in_deps_and_build_out_layouts() {
    let base = workspace_root()
        .join("target")
        .join("tmp")
        .join(format!("rui-ui-layout-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);

    let deps_profile = base.join("deps-profile");
    fs::create_dir_all(deps_profile.join("deps")).expect("create deps layout");
    fs::write(deps_profile.join("deps").join("librui-abc.rlib"), b"deps").expect("write deps rlib");
    let found = rui_rlib_in_profile(&deps_profile).expect("deps rlib found");
    assert!(found.starts_with(deps_profile.join("deps")));

    let out_profile = base.join("out-profile");
    fs::create_dir_all(
        out_profile
            .join("build")
            .join("rui")
            .join("hash")
            .join("out"),
    )
    .expect("create out layout");
    fs::write(
        out_profile
            .join("build")
            .join("rui")
            .join("hash")
            .join("out")
            .join("librui-def.rlib"),
        b"out",
    )
    .expect("write out rlib");
    let found = rui_rlib_in_profile(&out_profile).expect("out rlib found");
    assert!(found.starts_with(out_profile.join("build").join("rui")));

    assert_eq!(
        target_triple(
            Path::new("/work/target/aarch64-apple-darwin/debug"),
            Path::new("/work/target")
        ),
        Some(String::from("aarch64-apple-darwin"))
    );
    assert_eq!(
        target_triple(Path::new("/work/target/debug"), Path::new("/work/target")),
        None
    );

    let custom_root = base.join("custom-target");
    fs::create_dir_all(custom_root.join("debug")).expect("create custom target");
    fs::write(custom_root.join(".rustc_info.json"), b"{}").expect("write rustc info");
    assert_eq!(
        find_target_root(&custom_root.join("debug")),
        Some(custom_root.clone())
    );
    let triple_profile = custom_root.join("aarch64-apple-darwin").join("debug");
    fs::create_dir_all(custom_root.join("debug")).expect("create host profile");
    fs::create_dir_all(&triple_profile).expect("create triple profile");
    assert_eq!(
        host_profile_dir(&triple_profile, &custom_root),
        custom_root.join("debug")
    );
    let _ = fs::remove_dir_all(&base);
}
