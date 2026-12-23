//! Native packaging for cargo rui bundle.
//!
//! The command builds the application in release mode, takes the executable
//! path from cargo's JSON artifact output, generates platform metadata in
//! pure functions (Info.plist, .desktop, AppStream, Flatpak manifest, WiX
//! source) and invokes the platform tools with argument lists only: codesign,
//! hdiutil, xcrun notarytool/stapler, appimagetool, flatpak-builder, flatpak
//! and wix. Missing tools fail with RUI0045 and an install hint; tools are
//! never downloaded automatically.

mod config;
mod metadata;
mod plan;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::error::{Error, codes};
use crate::json::Json;
use crate::paths;
use crate::project;

use crate::{CommandOutput, Context};

use self::config::AppMetadata;
use self::plan::{CommandSpec, PlanOptions, Target, TargetPlan, format_command};

const DEFAULT_OUT: &str = "target/bundle";

const HELP: &str = r#"cargo rui bundle [options]

Builds the app in release mode and packages it for the host platform.

TARGETS:
    app         macOS .app bundle (icon: .icns, or .png converted with sips)
    dmg         macOS DMG with /Applications link and staged .app (implies app)
    appimage    Linux AppImage with AppRun, desktop file and AppStream data
                (requires a PNG or SVG icon)
    flatpak     Linux Flatpak manifest, flatpak-builder build and installable
                .flatpak file (run it on a host whose glibc fits the runtime)
    msi         Windows MSI built from generated WiX v4 source (.ico icon)
    all         Every target (targets for other hosts are reported unsupported)

OPTIONS:
    --target <name>            Target name or comma-separated list; repeatable
    --out <dir>                Output directory (default: target/bundle)
    --bin <name>               Binary target to package (overrides [bundle] binary)
    --sign-identity <id>       macOS codesign identity (optional; use - for ad-hoc)
    --notarize                 Submit the signed DMG with xcrun notarytool and
                               staple it; requires --sign-identity
    --notarize-profile <name>  Keychain profile for notarytool
                               (fallback: RUI_NOTARIZE_PROFILE)
    --target-triple <triple>   Rust target triple for cross-compilation
                               (e.g. x86_64-pc-windows-msvc); checked before
                               the build (RUI0049/RUI0050)
    --locked                   Pass --locked to cargo build
    --offline                  Pass --offline to cargo build
    -h, --help                 Show this help

The configuration lives in rui.toml in the [bundle] section:
    name = "Hello"
    identifier = "dev.example.hello"
    version = "0.1.0"          optional, defaults to Cargo.toml
    binary = "hello"           optional, same as --bin (--bin wins)
    icon = "assets/icon.png"   optional; or a list for several platforms:
    icon = ["assets/icon.icns", "assets/icon.png", "assets/icon.ico"]
    category = "Utility"       optional
    copyright = "..."          optional
    publisher = "..."          optional; Manufacturer and developer_name
                               (fallback: app name)
    description = "..."        optional
    homepage = "https://..."   optional
    license = "MIT OR Apache-2.0"  optional
    [[bundle.file_associations]]
    extensions = ["rui"]
    mime = "application/x-rust-ui"  optional

Icons are selected per target: macOS .icns or .png, Linux .png or .svg,
Windows .ico. Missing suitable icons are reported as warnings, except for
AppImage which requires one. PNG icons must be square; the Linux hicolor
directory comes from the real PNG dimensions.

The release binary is selected from --bin, [bundle] binary, Cargo.toml
default-run, or the only binary target; ambiguity is an error. --dry-run
never builds or writes.

Only an empty or new --out directory, or one carrying the .cargo-rui-bundle
marker, is used. --force replaces outputs inside a marked bundle directory;
a non-empty foreign directory is never modified, even with --force.

Flatpak copies the host binary; build it on a host whose glibc is not newer
than the selected org.freedesktop.Platform runtime (24.08). Signing
credentials stay in the macOS keychain; nothing is uploaded unless --notarize
is passed explicitly.
"#;

#[derive(Clone, Debug)]
struct Options {
    targets: Vec<Target>,
    out: Option<String>,
    bin: Option<String>,
    sign_identity: Option<String>,
    notarize: bool,
    notarize_profile: Option<String>,
    target_triple: Option<String>,
    locked: bool,
    offline: bool,
}

struct TargetReport {
    target: Target,
    status: &'static str,
    reason: Option<&'static str>,
    files: Vec<PathBuf>,
    artifacts: Vec<PathBuf>,
    commands: Vec<CommandSpec>,
    warnings: Vec<String>,
}

/// Packages the project at ctx.root() for the requested targets.
///
/// With dry-run, planned files and commands are reported without building or
/// writing anything. Existing bundle outputs need --force and a marked output
/// directory. Targets for other operating systems are reported as unsupported
/// instead of being faked.
///
/// # Example
///
/// ```
/// let dir = std::env::temp_dir().join(format!("cargo-rui-doc-bundle-{}", std::process::id()));
/// let _ = std::fs::remove_dir_all(&dir);
/// std::fs::create_dir_all(dir.join("src")).unwrap();
/// std::fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
/// std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"hello\"\nversion = \"0.1.0\"\n").unwrap();
/// std::fs::write(dir.join("rui.toml"), "[project]\nname = \"hello\"\n\n[bundle]\nname = \"Hello\"\nidentifier = \"dev.rustui.hello\"\n").unwrap();
/// let ctx = cargo_rui::Context::new(&dir).dry_run(true);
/// let output = cargo_rui::bundle::bundle(&ctx, &["--target".to_string(), "app".to_string()]).unwrap();
/// assert_eq!(output.exit_code, 0);
/// assert_eq!(output.json.get("command").and_then(cargo_rui::json::Json::as_str), Some("bundle"));
/// std::fs::remove_dir_all(&dir).unwrap();
/// ```
pub fn bundle(ctx: &Context, args: &[String]) -> Result<CommandOutput, Error> {
    let options = match parse_args(args) {
        Ok(options) => options,
        Err(output) => return Ok(output),
    };
    if options.targets.is_empty() {
        return Err(Error::new(
            codes::BUNDLE_HOST_UNSUPPORTED,
            format!(
                "no default bundle target for host {}; pass --target <name>",
                std::env::consts::OS
            ),
        ));
    }
    let notarize_profile = if options.notarize {
        let raw = options
            .notarize_profile
            .clone()
            .or_else(|| std::env::var("RUI_NOTARIZE_PROFILE").ok());
        match raw {
            Some(profile) if valid_profile(&profile) => Some(profile),
            Some(_) => {
                return Err(Error::new(
                    codes::BUNDLE_CONFIG,
                    "notarization profile name contains forbidden characters; use a keychain profile name of letters, digits, dash, underscore or dot",
                ));
            }
            None => {
                return Err(Error::new(
                    codes::BUNDLE_CONFIG,
                    "notarization needs a keychain profile: pass --notarize-profile <name> or set RUI_NOTARIZE_PROFILE; credentials stay in the keychain",
                ));
            }
        }
    } else {
        None
    };

    let root = crate::paths::canonicalize(ctx.root()).map_err(|error| {
        Error::new(
            codes::NOT_INITIALIZED,
            format!(
                "cannot resolve project directory {}: {error}; run cargo rui init first",
                ctx.root().display()
            ),
        )
    })?;
    let mut loaded = config::load_config(&root)?;
    let selected_binary = config::select_binary(options.bin.as_deref(), &loaded.binary)?;
    loaded.meta.binary = selected_binary;
    let meta = loaded.meta;
    let icons = loaded.icons;
    let out_raw = options.out.as_deref().unwrap_or(DEFAULT_OUT);
    let out = resolve_out(&root, out_raw)?;
    let placeholder_binary = plan::release_binary_path(&root, &meta.binary);
    let plan_options = PlanOptions {
        sign_identity: options.sign_identity.clone(),
        notarize_profile: notarize_profile.clone(),
        target_triple: options.target_triple.clone(),
    };

    let mut plans = Vec::with_capacity(options.targets.len());
    for &target in &options.targets {
        if target.host_supported() {
            plans.push(plan::build_plan(
                target,
                &meta,
                &icons,
                &placeholder_binary,
                &out,
                &plan_options,
            )?);
        } else {
            plans.push(plan::unsupported_plan(target));
        }
    }
    let supported_any = plans.iter().any(|plan| plan.supported);
    if !ctx.is_dry_run() && !supported_any {
        let names: Vec<&str> = options.targets.iter().map(|target| target.key()).collect();
        return Err(Error::new(
            codes::BUNDLE_HOST_UNSUPPORTED,
            format!(
                "requested bundle target(s) {} cannot be built on this host ({}); run bundle on the matching operating system",
                names.join(", "),
                std::env::consts::OS
            ),
        ));
    }

    let cargo_command = plan::cargo_build_command(
        &meta.binary,
        options.target_triple.as_deref(),
        options.locked,
        options.offline,
    );
    if ctx.is_dry_run() {
        let reports = plans
            .iter()
            .map(|plan| planned_report(plan, &out))
            .collect::<Vec<_>>();
        let cargo = supported_any.then_some(&cargo_command);
        return Ok(render_output(&root, &out, &meta, &reports, true, cargo));
    }

    for plan in plans.iter().filter(|plan| plan.supported) {
        plan::check_conflicts(plan, &out, ctx.is_force())?;
    }
    let mut programs = vec!["cargo".to_string()];
    for plan in plans.iter().filter(|plan| plan.supported) {
        for command in &plan.commands {
            programs.push(command.program.clone());
        }
    }
    plan::check_tools(&programs)?;
    plan::check_target_and_linker(options.target_triple.as_deref())?;
    let stream = !ctx.is_json();
    let cargo_stdout = plan::run_cargo_command(&cargo_command, &root, stream)?;
    let executable = plan::executable_from_cargo_output(&cargo_stdout, &meta.binary, &root)?;

    let mut actual_plans = Vec::with_capacity(options.targets.len());
    for &target in &options.targets {
        if target.host_supported() {
            actual_plans.push(plan::build_plan(
                target,
                &meta,
                &icons,
                &executable,
                &out,
                &plan_options,
            )?);
        } else {
            actual_plans.push(plan::unsupported_plan(target));
        }
    }
    let out_canon = plan::ensure_out(&out)?;
    let mut reports = Vec::with_capacity(actual_plans.len());
    for plan in &actual_plans {
        if !plan.supported {
            reports.push(unsupported_report(plan));
            continue;
        }
        plan::clear_and_write(plan, &out_canon, ctx.is_force())?;
        for command in &plan.commands {
            plan::run_command(command, &root, stream)?;
        }
        plan::verify_artifacts(plan, &out_canon)?;
        reports.push(report_for(plan, &out, "built"));
    }
    Ok(render_output(
        &root,
        &out,
        &meta,
        &reports,
        false,
        Some(&cargo_command),
    ))
}

fn parse_args(args: &[String]) -> Result<Options, CommandOutput> {
    let mut targets = Vec::new();
    let mut out = None;
    let mut bin = None;
    let mut sign_identity = None;
    let mut notarize = false;
    let mut notarize_profile = None;
    let mut target_triple = None;
    let mut locked = false;
    let mut offline = false;
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "-h" | "--help" => {
                return Err(help_output());
            }
            "--target" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    return Err(usage_output("--target needs a target name"));
                };
                let parsed = parse_target_list(value).map_err(|message| usage_output(&message))?;
                for target in parsed {
                    if !targets.contains(&target) {
                        targets.push(target);
                    }
                }
            }
            "--out" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    return Err(usage_output("--out needs a directory"));
                };
                if value.is_empty() {
                    return Err(usage_output("--out needs a non-empty directory"));
                }
                out = Some(value.clone());
            }
            "--bin" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    return Err(usage_output("--bin needs a binary target name"));
                };
                let validated = config::validate_binary_name(value)
                    .map_err(|error| usage_output(&error.message))?;
                bin = Some(validated);
            }
            "--sign-identity" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    return Err(usage_output("--sign-identity needs an identity name"));
                };
                if value.is_empty() || value.len() > 256 || value.chars().any(char::is_control) {
                    return Err(usage_output(
                        "--sign-identity must be a non-empty single-line identity name",
                    ));
                }
                sign_identity = Some(value.clone());
            }
            "--notarize" => {
                notarize = true;
            }
            "--notarize-profile" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    return Err(usage_output(
                        "--notarize-profile needs a keychain profile name",
                    ));
                };
                if !valid_profile(value) {
                    return Err(usage_output(
                        "--notarize-profile may only contain letters, digits, dash, underscore or dot",
                    ));
                }
                notarize_profile = Some(value.clone());
            }
            "--target-triple" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    return Err(usage_output("--target-triple needs a Rust target triple"));
                };
                if value.is_empty()
                    || value.len() > 128
                    || !value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
                {
                    return Err(usage_output(
                        "--target-triple must be a valid Rust target triple (letters, digits, dash, underscore, dot)",
                    ));
                }
                target_triple = Some(value.clone());
            }
            "--locked" => {
                locked = true;
            }
            "--offline" => {
                offline = true;
            }
            other if other.starts_with('-') => {
                return Err(usage_output(&format!(
                    "unknown option {other} for cargo rui bundle"
                )));
            }
            other => {
                return Err(usage_output(&format!(
                    "unexpected argument {other}; use --target <name>"
                )));
            }
        }
        index += 1;
    }
    let targets = if targets.is_empty() {
        Target::defaults()
    } else {
        expand_targets(targets)
    };
    if notarize && !targets.contains(&Target::Dmg) {
        return Err(usage_output("--notarize requires the dmg target"));
    }
    if notarize && sign_identity.is_none() {
        return Err(usage_output(
            "--notarize requires --sign-identity; notarization needs a signed app and DMG",
        ));
    }
    if sign_identity.is_some() && !targets.contains(&Target::App) {
        return Err(usage_output(
            "--sign-identity requires the app or dmg target",
        ));
    }
    Ok(Options {
        targets,
        out,
        bin,
        sign_identity,
        notarize,
        notarize_profile,
        target_triple,
        locked,
        offline,
    })
}

fn parse_target_list(raw: &str) -> Result<Vec<Target>, String> {
    if raw.is_empty() {
        return Err("--target needs a non-empty target name".to_string());
    }
    let mut targets = Vec::new();
    for item in raw.split(',') {
        if item.is_empty() {
            return Err(format!("empty target name in {raw:?}"));
        }
        if item == "all" {
            for target in Target::all() {
                if !targets.contains(&target) {
                    targets.push(target);
                }
            }
            continue;
        }
        let Some(target) = Target::parse(item) else {
            return Err(format!(
                "unknown bundle target {item:?}; valid targets are app, dmg, appimage, flatpak, msi, all"
            ));
        };
        if !targets.contains(&target) {
            targets.push(target);
        }
    }
    Ok(targets)
}

fn expand_targets(targets: Vec<Target>) -> Vec<Target> {
    let mut expanded = Vec::new();
    for target in targets {
        if target == Target::Dmg && !expanded.contains(&Target::App) {
            expanded.push(Target::App);
        }
        if !expanded.contains(&target) {
            expanded.push(target);
        }
    }
    expanded
}

fn valid_profile(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

fn resolve_out(root: &Path, raw: &str) -> Result<PathBuf, Error> {
    if raw.chars().any(char::is_control) {
        return Err(Error::new(
            codes::PATH_ESCAPE,
            "bundle output path contains control characters",
        ));
    }
    let path = Path::new(raw);
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    let relative = paths::validate_relative(raw)?;
    paths::ensure_within_root(root, &relative)?;
    Ok(root.join(relative))
}

fn planned_report(plan: &TargetPlan, out: &Path) -> TargetReport {
    if !plan.supported {
        return unsupported_report(plan);
    }
    report_for(plan, out, "planned")
}

fn unsupported_report(plan: &TargetPlan) -> TargetReport {
    TargetReport {
        target: plan.target,
        status: "unsupported",
        reason: plan.reason,
        files: Vec::new(),
        artifacts: Vec::new(),
        commands: Vec::new(),
        warnings: Vec::new(),
    }
}

fn report_for(plan: &TargetPlan, out: &Path, status: &'static str) -> TargetReport {
    TargetReport {
        target: plan.target,
        status,
        reason: plan.reason,
        files: plan.files.iter().map(|file| out.join(&file.rel)).collect(),
        artifacts: plan
            .artifacts
            .iter()
            .map(|artifact| out.join(&artifact.rel))
            .collect(),
        commands: plan.commands.clone(),
        warnings: plan.warnings.clone(),
    }
}

fn render_output(
    root: &Path,
    out: &Path,
    meta: &AppMetadata,
    reports: &[TargetReport],
    dry_run: bool,
    cargo: Option<&CommandSpec>,
) -> CommandOutput {
    let mut all_files: Vec<PathBuf> = Vec::new();
    let mut all_artifacts: Vec<PathBuf> = Vec::new();
    let mut all_warnings: Vec<String> = Vec::new();
    for report in reports {
        for file in &report.files {
            if !all_files.contains(file) {
                all_files.push(file.clone());
            }
        }
        for artifact in &report.artifacts {
            if !all_artifacts.contains(artifact) {
                all_artifacts.push(artifact.clone());
            }
        }
        for warning in &report.warnings {
            if !all_warnings.contains(warning) {
                all_warnings.push(warning.clone());
            }
        }
    }
    let mut all_commands: Vec<CommandSpec> = Vec::new();
    if let Some(cargo) = cargo {
        all_commands.push(cargo.clone());
    }
    for report in reports {
        for command in &report.commands {
            all_commands.push(command.clone());
        }
    }

    let targets_json = reports
        .iter()
        .map(|report| {
            let entries = vec![
                ("target".to_string(), Json::string(report.target.key())),
                ("status".to_string(), Json::string(report.status)),
                (
                    "reason".to_string(),
                    Json::string(report.reason.unwrap_or("")),
                ),
                (
                    "files".to_string(),
                    Json::array(
                        report
                            .files
                            .iter()
                            .map(|path| Json::string(display_path(root, path)))
                            .collect(),
                    ),
                ),
                (
                    "artifacts".to_string(),
                    Json::array(
                        report
                            .artifacts
                            .iter()
                            .map(|path| Json::string(display_path(root, path)))
                            .collect(),
                    ),
                ),
                (
                    "commands".to_string(),
                    Json::array(report.commands.iter().map(command_json).collect()),
                ),
                (
                    "warnings".to_string(),
                    Json::array(report.warnings.iter().map(Json::string).collect()),
                ),
            ];
            Json::object(entries)
        })
        .collect();
    let json = crate::commands::result_json(
        "bundle",
        vec![
            ("dry_run".to_string(), Json::Bool(dry_run)),
            ("root".to_string(), Json::string(root.display().to_string())),
            ("out".to_string(), Json::string(display_path(root, out))),
            ("name".to_string(), Json::string(&meta.name)),
            ("identifier".to_string(), Json::string(&meta.identifier)),
            ("version".to_string(), Json::string(&meta.version)),
            ("binary".to_string(), Json::string(&meta.binary)),
            ("targets".to_string(), Json::array(targets_json)),
            (
                "files".to_string(),
                Json::array(
                    all_files
                        .iter()
                        .map(|path| Json::string(display_path(root, path)))
                        .collect(),
                ),
            ),
            (
                "artifacts".to_string(),
                Json::array(
                    all_artifacts
                        .iter()
                        .map(|path| Json::string(display_path(root, path)))
                        .collect(),
                ),
            ),
            (
                "commands".to_string(),
                Json::array(all_commands.iter().map(command_json).collect()),
            ),
            (
                "warnings".to_string(),
                Json::array(all_warnings.iter().map(Json::string).collect()),
            ),
        ],
    );

    let mut text = String::new();
    let prefix = if dry_run {
        "dry run: bundle"
    } else {
        "bundled"
    };
    let _ = writeln!(text, "{prefix} {} {}", meta.name, meta.version);
    if let Some(cargo) = cargo {
        let verb = if dry_run { "would run" } else { "ran" };
        let _ = writeln!(text, "  build: {verb} {}", format_command(cargo));
    }
    for report in reports {
        let target = report.target.key();
        if !report.artifacts.is_empty() {
            let artifacts = report
                .artifacts
                .iter()
                .map(|path| display_path(root, path))
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(text, "  {target}: {} ({artifacts})", report.status);
        } else {
            let _ = writeln!(text, "  {target}: {}", report.status);
        }
        if let Some(reason) = report.reason {
            let _ = writeln!(text, "    reason: {reason}");
        }
        for warning in &report.warnings {
            let _ = writeln!(text, "    warning: {warning}");
        }
        for file in &report.files {
            let _ = writeln!(text, "    file: {}", display_path(root, file));
        }
        for command in &report.commands {
            let _ = writeln!(text, "    command: {}", format_command(command));
        }
    }
    crate::commands::output(0, text, json)
}

fn command_json(command: &CommandSpec) -> Json {
    Json::object(vec![
        ("program".to_string(), Json::string(&command.program)),
        (
            "args".to_string(),
            Json::array(command.args.iter().map(Json::string).collect()),
        ),
    ])
}

fn display_path(root: &Path, path: &Path) -> String {
    let root_abs = crate::paths::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    if let Ok(relative) = path.strip_prefix(&root_abs) {
        let rendered = project::slash_path(relative);
        return if rendered.is_empty() {
            ".".to_string()
        } else {
            rendered
        };
    }
    if let Ok(relative) = path.strip_prefix(root) {
        let rendered = project::slash_path(relative);
        if !rendered.is_empty() {
            return rendered;
        }
    }
    path.display().to_string()
}

fn usage_output(message: &str) -> CommandOutput {
    CommandOutput {
        exit_code: 2,
        text: format!("error: {message}\n"),
        json: Json::object(vec![
            ("ok".to_string(), Json::Bool(false)),
            ("code".to_string(), Json::string("USAGE")),
            ("message".to_string(), Json::string(message)),
        ]),
        is_error: true,
        stderr: String::new(),
    }
}

fn help_output() -> CommandOutput {
    crate::commands::output(
        0,
        HELP.to_string(),
        crate::commands::result_json("bundle", vec![("help".to_string(), Json::Bool(true))]),
    )
}
