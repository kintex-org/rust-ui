//! Bundle target planning, file writing, path confinement and tool calls.
//!
//! External tools are always invoked with argument lists through
//! std::process::Command; no shell is involved anywhere. Bundle output lives
//! in uniquely named target directories and carries a marker file; recursive
//! deletion is only allowed inside an output directory with that marker.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::error::{Error, codes};
use crate::json::Json;
use crate::paths;
use crate::project::{self, write_atomic};

use super::config::{AppMetadata, IconFormat, IconSource};
use super::metadata::{
    FlatpakIconSpec, render_app_run, render_appstream, render_desktop_entry,
    render_flatpak_manifest, render_info_plist, render_wix_source,
};

/// Marker file written into every output directory created by bundle.
pub(super) const MARKER_FILE: &str = ".cargo-rui-bundle";

/// Packaging targets supported by cargo rui bundle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    App,
    Dmg,
    AppImage,
    Flatpak,
    Msi,
}

impl Target {
    pub(super) fn key(self) -> &'static str {
        match self {
            Target::App => "app",
            Target::Dmg => "dmg",
            Target::AppImage => "appimage",
            Target::Flatpak => "flatpak",
            Target::Msi => "msi",
        }
    }

    pub(super) fn parse(value: &str) -> Option<Self> {
        match value {
            "app" => Some(Target::App),
            "dmg" => Some(Target::Dmg),
            "appimage" => Some(Target::AppImage),
            "flatpak" => Some(Target::Flatpak),
            "msi" => Some(Target::Msi),
            _ => None,
        }
    }

    pub(super) fn all() -> Vec<Self> {
        vec![
            Target::App,
            Target::Dmg,
            Target::AppImage,
            Target::Flatpak,
            Target::Msi,
        ]
    }

    pub(super) fn defaults() -> Vec<Self> {
        if cfg!(target_os = "macos") {
            vec![Target::App, Target::Dmg]
        } else if cfg!(target_os = "linux") {
            vec![Target::AppImage, Target::Flatpak]
        } else if cfg!(target_os = "windows") {
            vec![Target::Msi]
        } else {
            Vec::new()
        }
    }

    pub(super) fn host_supported(self) -> bool {
        match self {
            Target::App | Target::Dmg => cfg!(target_os = "macos"),
            Target::AppImage | Target::Flatpak => cfg!(target_os = "linux"),
            Target::Msi => cfg!(target_os = "windows"),
        }
    }

    pub(super) fn unsupported_reason(self) -> &'static str {
        match self {
            Target::App | Target::Dmg => "macOS bundles can only be built on macOS",
            Target::AppImage | Target::Flatpak => "Linux bundles can only be built on Linux",
            Target::Msi => "MSI installers can only be built on Windows",
        }
    }
}

/// Options that influence signing, notarization, and cross-compilation.
pub(super) struct PlanOptions {
    pub(super) sign_identity: Option<String>,
    pub(super) notarize_profile: Option<String>,
    pub(super) target_triple: Option<String>,
}

/// One external command, stored as an argument list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CommandSpec {
    pub(super) program: String,
    pub(super) args: Vec<String>,
}

impl CommandSpec {
    pub(super) fn new(program: &str, args: Vec<String>) -> Self {
        Self {
            program: program.to_string(),
            args,
        }
    }
}

/// File content to write into the output directory.
pub(super) enum FileContent {
    Text {
        text: String,
        executable: bool,
    },
    Copy {
        source: PathBuf,
        executable: bool,
    },
    Symlink {
        target: PathBuf,
    },
    /// Produced by a planned command; only the parent directory is prepared.
    Generated,
}

/// One file the bundle target generates or copies.
pub(super) struct PlannedFile {
    pub(super) rel: PathBuf,
    pub(super) content: FileContent,
}

/// One final artifact relative to the output directory.
pub(super) struct Artifact {
    pub(super) rel: PathBuf,
    pub(super) dir: bool,
}

/// Everything one target plans and executes.
pub(super) struct TargetPlan {
    pub(super) target: Target,
    pub(super) supported: bool,
    pub(super) reason: Option<&'static str>,
    pub(super) files: Vec<PlannedFile>,
    pub(super) artifacts: Vec<Artifact>,
    pub(super) commands: Vec<CommandSpec>,
    pub(super) remove: Vec<PathBuf>,
    pub(super) warnings: Vec<String>,
}

impl TargetPlan {
    fn unsupported(target: Target) -> Self {
        Self {
            target,
            supported: false,
            reason: Some(target.unsupported_reason()),
            files: Vec::new(),
            artifacts: Vec::new(),
            commands: Vec::new(),
            remove: Vec::new(),
            warnings: Vec::new(),
        }
    }
}

fn text_file(rel: impl Into<PathBuf>, text: String, executable: bool) -> PlannedFile {
    PlannedFile {
        rel: rel.into(),
        content: FileContent::Text { text, executable },
    }
}

fn copy_file(rel: impl Into<PathBuf>, source: &Path, executable: bool) -> PlannedFile {
    PlannedFile {
        rel: rel.into(),
        content: FileContent::Copy {
            source: source.to_path_buf(),
            executable,
        },
    }
}

fn abs_string(path: &Path) -> String {
    path.display().to_string()
}

fn macos_icon(icons: &[IconSource]) -> Option<&IconSource> {
    icons
        .iter()
        .find(|icon| matches!(icon.format, IconFormat::Icns))
        .or_else(|| {
            icons
                .iter()
                .find(|icon| matches!(icon.format, IconFormat::Png { .. }))
        })
}

fn linux_icon(icons: &[IconSource]) -> Option<&IconSource> {
    icons
        .iter()
        .find(|icon| matches!(icon.format, IconFormat::Png { .. }))
        .or_else(|| {
            icons
                .iter()
                .find(|icon| matches!(icon.format, IconFormat::Svg))
        })
}

fn windows_icon(icons: &[IconSource]) -> Option<&IconSource> {
    icons
        .iter()
        .find(|icon| matches!(icon.format, IconFormat::Ico))
}

/// Builds the plan for one target; host support is checked by the caller.
pub(super) fn build_plan(
    target: Target,
    meta: &AppMetadata,
    icons: &[IconSource],
    binary_path: &Path,
    out: &Path,
    options: &PlanOptions,
) -> Result<TargetPlan, Error> {
    if !target.host_supported() {
        return Ok(TargetPlan::unsupported(target));
    }
    match target {
        Target::App => plan_app(meta, icons, binary_path, out, options),
        Target::Dmg => plan_dmg(meta, out, options),
        Target::AppImage => plan_appimage(meta, icons, binary_path, out),
        Target::Flatpak => plan_flatpak(meta, icons, binary_path, out),
        Target::Msi => plan_msi(meta, icons, binary_path, out, options),
    }
}

fn plan_app(
    meta: &AppMetadata,
    icons: &[IconSource],
    binary_path: &Path,
    out: &Path,
    options: &PlanOptions,
) -> Result<TargetPlan, Error> {
    let app_rel = PathBuf::from(format!("macos-app/{}.app", meta.name));
    let app_abs = out.join(&app_rel);
    let mut commands = Vec::new();
    let mut warnings = Vec::new();
    let icon = macos_icon(icons);
    let mut plist_icon = None;
    let mut icon_file = None;
    if let Some(icon) = icon {
        let resources_rel = app_rel.join("Contents/Resources");
        match icon.format {
            IconFormat::Icns => {
                icon_file = Some(copy_file(
                    resources_rel.join("icon.icns"),
                    &icon.path,
                    false,
                ));
                plist_icon = Some("icon.icns");
            }
            IconFormat::Png { .. } => {
                let icns_rel = resources_rel.join("icon.icns");
                let icns_abs = out.join(&icns_rel);
                icon_file = Some(PlannedFile {
                    rel: icns_rel,
                    content: FileContent::Generated,
                });
                plist_icon = Some("icon.icns");
                commands.push(CommandSpec::new(
                    "sips",
                    vec![
                        "-s".to_string(),
                        "format".to_string(),
                        "icns".to_string(),
                        abs_string(&icon.path),
                        "--out".to_string(),
                        abs_string(&icns_abs),
                    ],
                ));
            }
            IconFormat::Svg | IconFormat::Ico => {}
        }
    } else {
        warnings.push(missing_icon_warning(
            "macOS",
            ".icns or .png",
            ".icns or .png",
        ));
    }
    let mut files = vec![
        text_file(
            app_rel.join("Contents/Info.plist"),
            render_info_plist(meta, plist_icon),
            false,
        ),
        text_file(
            app_rel.join("Contents/PkgInfo"),
            "APPL????".to_string(),
            false,
        ),
        copy_file(
            app_rel.join("Contents/MacOS").join(&meta.binary),
            binary_path,
            true,
        ),
    ];
    if let Some(icon_file) = icon_file {
        files.push(icon_file);
    }
    if let Some(identity) = &options.sign_identity {
        let mut args = vec![
            "--force".to_string(),
            "--sign".to_string(),
            identity.clone(),
        ];
        if options.notarize_profile.is_some() {
            args.push("--options".to_string());
            args.push("runtime".to_string());
            args.push("--timestamp".to_string());
        }
        args.push(abs_string(&app_abs));
        commands.push(CommandSpec::new("codesign", args));
    }
    Ok(TargetPlan {
        target: Target::App,
        supported: true,
        reason: None,
        files,
        artifacts: vec![Artifact {
            rel: app_rel,
            dir: true,
        }],
        commands,
        remove: vec![PathBuf::from("macos-app")],
        warnings,
    })
}

fn plan_dmg(meta: &AppMetadata, out: &Path, options: &PlanOptions) -> Result<TargetPlan, Error> {
    let app_rel = PathBuf::from(format!("macos-app/{}.app", meta.name));
    let dmg_root = PathBuf::from("macos-dmg");
    let dmg_rel = dmg_root.join(format!("{}.dmg", meta.name));
    let stage_rel = dmg_root.join("stage");
    let app_abs = out.join(&app_rel);
    let dmg_abs = out.join(&dmg_rel);
    let stage_abs = out.join(&stage_rel);
    let staged_app_abs = stage_abs.join(format!("{}.app", meta.name));
    let files = vec![PlannedFile {
        rel: stage_rel.join("Applications"),
        content: FileContent::Symlink {
            target: PathBuf::from("/Applications"),
        },
    }];
    let mut commands = vec![
        CommandSpec::new(
            "/bin/cp",
            vec![
                "-R".to_string(),
                abs_string(&app_abs),
                abs_string(&staged_app_abs),
            ],
        ),
        CommandSpec::new(
            "hdiutil",
            vec![
                "create".to_string(),
                "-volname".to_string(),
                meta.name.clone(),
                "-srcfolder".to_string(),
                abs_string(&stage_abs),
                "-ov".to_string(),
                "-format".to_string(),
                "UDZO".to_string(),
                abs_string(&dmg_abs),
            ],
        ),
    ];
    if let Some(identity) = &options.sign_identity {
        let mut args = vec![
            "--force".to_string(),
            "--sign".to_string(),
            identity.clone(),
        ];
        if options.notarize_profile.is_some() {
            args.push("--options".to_string());
            args.push("runtime".to_string());
            args.push("--timestamp".to_string());
        }
        args.push(abs_string(&dmg_abs));
        commands.push(CommandSpec::new("codesign", args));
    }
    if let Some(profile) = &options.notarize_profile {
        commands.push(CommandSpec::new(
            "xcrun",
            vec![
                "notarytool".to_string(),
                "submit".to_string(),
                abs_string(&dmg_abs),
                "--keychain-profile".to_string(),
                profile.clone(),
                "--wait".to_string(),
            ],
        ));
        commands.push(CommandSpec::new(
            "xcrun",
            vec![
                "stapler".to_string(),
                "staple".to_string(),
                abs_string(&dmg_abs),
            ],
        ));
    }
    Ok(TargetPlan {
        target: Target::Dmg,
        supported: true,
        reason: None,
        files,
        artifacts: vec![Artifact {
            rel: dmg_rel,
            dir: false,
        }],
        commands,
        remove: vec![dmg_root],
        warnings: Vec::new(),
    })
}

fn plan_appimage(
    meta: &AppMetadata,
    icons: &[IconSource],
    binary_path: &Path,
    out: &Path,
) -> Result<TargetPlan, Error> {
    let linux_root = PathBuf::from("linux-appimage");
    let appdir_rel = linux_root.join(format!("{}.AppDir", meta.name));
    let image_rel = linux_root.join(format!("{}.AppImage", meta.name));
    let Some(icon) = linux_icon(icons) else {
        return Err(Error::new(
            codes::BUNDLE_CONFIG,
            "the appimage target requires a PNG or SVG icon; set [bundle] icon to a .png or .svg file (appimagetool fails when the desktop file names a missing icon)",
        ));
    };
    let extension = icon.format.extension();
    let hicolor_dir = icon
        .format
        .hicolor_dir()
        .expect("PNG and SVG icons have a hicolor directory");
    let icon_name = format!("{}.{extension}", meta.identifier);
    let desktop = render_desktop_entry(meta);
    let appstream = render_appstream(meta);
    let files = vec![
        text_file(
            appdir_rel.join("AppRun"),
            render_app_run(&meta.binary),
            true,
        ),
        copy_file(
            appdir_rel.join("usr/bin").join(&meta.binary),
            binary_path,
            true,
        ),
        text_file(
            appdir_rel
                .join("usr/share/applications")
                .join(format!("{}.desktop", meta.identifier)),
            desktop.clone(),
            false,
        ),
        text_file(
            appdir_rel
                .join("usr/share/metainfo")
                .join(format!("{}.metainfo.xml", meta.identifier)),
            appstream,
            false,
        ),
        text_file(
            appdir_rel.join(format!("{}.desktop", meta.identifier)),
            desktop,
            false,
        ),
        copy_file(
            appdir_rel
                .join("usr/share/icons/hicolor")
                .join(&hicolor_dir)
                .join("apps")
                .join(&icon_name),
            &icon.path,
            false,
        ),
        copy_file(appdir_rel.join(&icon_name), &icon.path, false),
    ];
    let appdir_abs = out.join(&appdir_rel);
    let image_abs = out.join(&image_rel);
    Ok(TargetPlan {
        target: Target::AppImage,
        supported: true,
        reason: None,
        files,
        artifacts: vec![Artifact {
            rel: image_rel,
            dir: false,
        }],
        commands: vec![CommandSpec::new(
            "appimagetool",
            vec![abs_string(&appdir_abs), abs_string(&image_abs)],
        )],
        remove: vec![linux_root],
        warnings: Vec::new(),
    })
}

fn plan_flatpak(
    meta: &AppMetadata,
    icons: &[IconSource],
    binary_path: &Path,
    out: &Path,
) -> Result<TargetPlan, Error> {
    let flatpak_root = PathBuf::from("linux-flatpak");
    let desktop_name = format!("{}.desktop", meta.identifier);
    let metainfo_name = format!("{}.metainfo.xml", meta.identifier);
    let manifest_name = format!("{}.json", meta.identifier);
    let bundle_rel = flatpak_root.join(format!("{}.flatpak", meta.name));
    let icon = linux_icon(icons);
    let mut warnings = Vec::new();
    let mut icon_files = Vec::new();
    let manifest = if let Some(icon) = icon {
        let extension = icon.format.extension();
        let hicolor_dir = icon
            .format
            .hicolor_dir()
            .expect("PNG and SVG icons have a hicolor directory");
        let file_name = format!("icon.{extension}");
        let spec = FlatpakIconSpec {
            file_name: &file_name,
            hicolor_dir: &hicolor_dir,
            extension,
        };
        let rendered = render_flatpak_manifest(meta, Some(&spec));
        icon_files.push(copy_file(flatpak_root.join(&file_name), &icon.path, false));
        rendered
    } else {
        warnings.push(missing_icon_warning("Linux", "PNG or SVG", ".png or .svg"));
        render_flatpak_manifest(meta, None)
    };
    let mut files = vec![
        text_file(flatpak_root.join(&manifest_name), manifest, false),
        copy_file(flatpak_root.join(&meta.binary), binary_path, true),
        text_file(
            flatpak_root.join(&desktop_name),
            render_desktop_entry(meta),
            false,
        ),
        text_file(
            flatpak_root.join(&metainfo_name),
            render_appstream(meta),
            false,
        ),
    ];
    files.extend(icon_files);
    let flatpak_abs = out.join(&flatpak_root);
    let repo_abs = flatpak_abs.join("repo");
    let build_abs = flatpak_abs.join("build");
    let manifest_abs = flatpak_abs.join(&manifest_name);
    let bundle_abs = out.join(&bundle_rel);
    Ok(TargetPlan {
        target: Target::Flatpak,
        supported: true,
        reason: None,
        files,
        artifacts: vec![
            Artifact {
                rel: bundle_rel,
                dir: false,
            },
            Artifact {
                rel: flatpak_root.join("repo"),
                dir: true,
            },
        ],
        commands: vec![
            CommandSpec::new(
                "flatpak-builder",
                vec![
                    "--force-clean".to_string(),
                    "--default-branch=stable".to_string(),
                    format!("--repo={}", abs_string(&repo_abs)),
                    abs_string(&build_abs),
                    abs_string(&manifest_abs),
                ],
            ),
            CommandSpec::new(
                "flatpak",
                vec![
                    "build-bundle".to_string(),
                    abs_string(&repo_abs),
                    abs_string(&bundle_abs),
                    meta.identifier.clone(),
                    "stable".to_string(),
                ],
            ),
        ],
        remove: vec![flatpak_root],
        warnings,
    })
}

fn plan_msi(
    meta: &AppMetadata,
    icons: &[IconSource],
    binary_path: &Path,
    out: &Path,
    options: &PlanOptions,
) -> Result<TargetPlan, Error> {
    let arch = match options.target_triple.as_deref() {
        Some(triple) => wix_arch_from_triple(triple)?,
        None => wix_arch(std::env::consts::ARCH)?,
    };
    let windows_root = PathBuf::from("windows-msi");
    let exe_name = format!("{}.exe", meta.binary);
    let exe_rel = windows_root.join(&exe_name);
    let wxs_rel = windows_root.join(format!("{}.wxs", meta.identifier));
    let msi_rel = windows_root.join(format!("{}.msi", meta.name));
    let mut files = Vec::new();
    let mut warnings = Vec::new();
    let mut icon_source = None;
    if let Some(icon) = windows_icon(icons) {
        let icon_rel = windows_root.join("icon.ico");
        icon_source = Some(abs_string(&out.join(&icon_rel)));
        files.push(copy_file(icon_rel, &icon.path, false));
    } else {
        warnings.push(missing_icon_warning("Windows", ".ico", ".ico"));
    }
    let exe_abs = out.join(&exe_rel);
    files.push(copy_file(exe_rel, binary_path, false));
    files.push(text_file(
        wxs_rel.clone(),
        render_wix_source(meta, &abs_string(&exe_abs), icon_source.as_deref(), arch),
        false,
    ));
    let wxs_abs = out.join(&wxs_rel);
    let msi_abs = out.join(&msi_rel);
    Ok(TargetPlan {
        target: Target::Msi,
        supported: true,
        reason: None,
        files,
        artifacts: vec![Artifact {
            rel: msi_rel,
            dir: false,
        }],
        commands: vec![CommandSpec::new(
            "wix",
            vec![
                "build".to_string(),
                abs_string(&wxs_abs),
                "-o".to_string(),
                abs_string(&msi_abs),
                "-arch".to_string(),
                arch.to_string(),
            ],
        )],
        remove: vec![windows_root],
        warnings,
    })
}

fn missing_icon_warning(platform: &str, wanted: &str, configured: &str) -> String {
    format!(
        "no {wanted} icon available for {platform}; install has no application icon (set [bundle] icon to a {configured} file)"
    )
}

/// Maps a Rust target triple to the WiX -arch value.
pub(super) fn wix_arch_from_triple(triple: &str) -> Result<&'static str, Error> {
    let arch = triple.split('-').next().unwrap_or(triple);
    wix_arch(arch)
}

/// Maps a Rust target architecture to the WiX -arch value.
pub(super) fn wix_arch(arch: &str) -> Result<&'static str, Error> {
    match arch {
        "x86_64" | "x64" | "amd64" => Ok("x64"),
        "aarch64" | "arm64" => Ok("arm64"),
        "x86" | "i686" | "i386" => Ok("x86"),
        other => Err(Error::new(
            codes::BUNDLE_CONFIG,
            format!(
                "cannot map target architecture {other} to a WiX architecture; supported are x86, x64 and arm64"
            ),
        )),
    }
}

/// Builds a plan entry for a target that cannot run on this host.
pub(super) fn unsupported_plan(target: Target) -> TargetPlan {
    TargetPlan::unsupported(target)
}

/// Builds the cargo command that compiles one binary and reports JSON artifacts.
pub(super) fn cargo_build_command(
    binary: &str,
    target_triple: Option<&str>,
    locked: bool,
    offline: bool,
) -> CommandSpec {
    let mut args = vec![
        "build".to_string(),
        "--release".to_string(),
        "--message-format=json-render-diagnostics".to_string(),
        "--bin".to_string(),
        binary.to_string(),
    ];
    if let Some(triple) = target_triple {
        args.push("--target".to_string());
        args.push(triple.to_string());
    }
    if locked {
        args.push("--locked".to_string());
    }
    if offline {
        args.push("--offline".to_string());
    }
    CommandSpec::new("cargo", args)
}

/// Parses `rustup target list --installed` output and checks whether the
/// given target triple is present.
pub(super) fn target_installed_in_rustup_output(output: &str, triple: &str) -> bool {
    output.lines().any(|line| line.trim() == triple)
}

/// Checks whether the given Rust target triple is installed via rustup.
pub(super) fn is_target_installed(triple: &str) -> Result<bool, Error> {
    let output = std::process::Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
        .map_err(|error| {
            Error::new(
                codes::BUNDLE_TARGET_MISSING,
                format!("cannot run rustup to check installed targets: {error}; install rustup from https://rustup.rs"),
            )
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(Error::new(
            codes::BUNDLE_TARGET_MISSING,
            format!(
                "rustup target list --installed failed: {}; check the rustup installation",
                excerpt_stderr(&stderr)
            ),
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(target_installed_in_rustup_output(&stdout, triple))
}

/// Maps a target triple to the linker program names that could satisfy it.
///
/// Returns the candidate linker names in priority order. For MSVC targets
/// these are `link.exe` and `lld-link`; for GNU targets `gcc` and the
/// mingw-w64 cross gcc. Non-Windows targets return an empty list (the system
/// linker is always present).
pub(super) fn linker_candidates_for_triple(triple: &str) -> Vec<&'static str> {
    if triple.contains("windows") {
        if triple.contains("msvc") {
            vec!["link.exe", "lld-link"]
        } else if triple.contains("gnu") {
            vec![
                "gcc",
                "x86_64-w64-mingw32-gcc",
                "aarch64-w64-mingw32-gcc",
                "clang",
            ]
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    }
}

/// Checks that the Rust target and linker for a bundle build are available.
///
/// The check only runs when `target_triple` is explicitly provided (cross-
/// compilation); for host builds the target and linker are assumed to be
/// present and cargo reports any issue itself. For Windows targets, both
/// the rustup target installation and the presence of a suitable linker on
/// PATH are verified before the build starts, so a missing prerequisite
/// fails fast with a clear code and remedy instead of deep inside cargo's
/// output.
pub(super) fn check_target_and_linker(target_triple: Option<&str>) -> Result<(), Error> {
    let Some(triple) = target_triple else {
        return Ok(());
    };
    // Only run the rustup check when rustup is available; a non-rustup
    // toolchain (e.g. a system package) manages targets differently.
    if tool_exists_in_path("rustup") && !is_target_installed(triple)? {
        return Err(Error::new(
            codes::BUNDLE_TARGET_MISSING,
            format!(
                "Rust target {triple} is not installed; run `rustup target add {triple}` and retry"
            ),
        ));
    }
    let candidates = linker_candidates_for_triple(triple);
    if !candidates.is_empty() && !candidates.iter().any(|tool| tool_exists_in_path(tool)) {
        return Err(Error::new(
            codes::BUNDLE_LINKER_MISSING,
            format!(
                "no linker for target {triple} found on PATH (looked for {}); install {}",
                candidates.join(", "),
                if triple.contains("msvc") {
                    "Visual Studio Build Tools (link.exe) or LLVM (lld-link)"
                } else {
                    "mingw-w64 (gcc) and put it on PATH"
                }
            ),
        ));
    }
    Ok(())
}

fn excerpt_stderr(stderr: &str) -> String {
    let trimmed = stderr.trim();
    if trimmed.chars().count() <= 500 {
        trimmed.to_string()
    } else {
        let tail: String = trimmed
            .chars()
            .rev()
            .take(500)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        format!("…{tail}")
    }
}

/// Placeholder release binary path used only for dry-run planning.
pub(super) fn release_binary_path(root: &Path, binary: &str) -> PathBuf {
    let target_dir = match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) if !dir.is_empty() => {
            let path = PathBuf::from(dir);
            if path.is_absolute() {
                path
            } else {
                root.join(path)
            }
        }
        _ => workspace_root(root).join("target"),
    };
    let file_name = if cfg!(target_os = "windows") {
        format!("{binary}.exe")
    } else {
        binary.to_string()
    };
    target_dir.join("release").join(file_name)
}

fn workspace_root(root: &Path) -> PathBuf {
    let start = crate::paths::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    for directory in start.ancestors() {
        let manifest = directory.join("Cargo.toml");
        let Ok(text) = std::fs::read_to_string(&manifest) else {
            continue;
        };
        let Ok(value) = toml::from_str::<toml::Value>(&text) else {
            continue;
        };
        if value.get("workspace").is_some() {
            return directory.to_path_buf();
        }
    }
    start
}

/// Extracts the executable path reported by cargo for one binary target.
pub(super) fn executable_from_cargo_output(
    output: &[u8],
    binary: &str,
    root: &Path,
) -> Result<PathBuf, Error> {
    let text = String::from_utf8_lossy(output);
    let mut found: Option<PathBuf> = None;
    for line in text.lines() {
        let line = line.trim();
        if !line.starts_with('{') {
            continue;
        }
        let Ok(message) = Json::parse(line) else {
            continue;
        };
        if message.get("reason").and_then(Json::as_str) != Some("compiler-artifact") {
            continue;
        }
        let Some(target) = message.get("target") else {
            continue;
        };
        if target.get("name").and_then(Json::as_str) != Some(binary) {
            continue;
        }
        let is_bin = target
            .get("kind")
            .and_then(Json::as_array)
            .is_some_and(|kinds| kinds.iter().any(|kind| kind.as_str() == Some("bin")));
        if !is_bin {
            continue;
        }
        let Some(executable) = message.get("executable").and_then(Json::as_str) else {
            continue;
        };
        if executable.is_empty() {
            continue;
        }
        let path = PathBuf::from(executable);
        let path = if path.is_absolute() {
            path
        } else {
            root.join(path)
        };
        found = Some(path);
    }
    let Some(path) = found else {
        return Err(Error::new(
            codes::BUNDLE_FAILED,
            format!(
                "cargo build --release did not report an executable for binary {binary}; check [[bin]] targets in Cargo.toml"
            ),
        ));
    };
    if !path.is_file() {
        return Err(Error::new(
            codes::BUNDLE_FAILED,
            format!(
                "release binary {} reported by cargo was not found",
                path.display()
            ),
        ));
    }
    crate::paths::canonicalize(&path).map_err(|error| {
        Error::new(
            codes::IO_FAILED,
            format!("cannot resolve release binary {}: {error}", path.display()),
        )
    })
}

/// Checks that every program needed before running the release build exists.
pub(super) fn check_tools(programs: &[String]) -> Result<(), Error> {
    let mut seen = Vec::new();
    for program in programs {
        if seen.contains(program) {
            continue;
        }
        seen.push(program.clone());
        if !tool_exists_in_path(program) {
            return Err(Error::new(
                codes::BUNDLE_TOOL_MISSING,
                missing_tool_message(program),
            ));
        }
    }
    Ok(())
}

fn tool_exists_in_path(program: &str) -> bool {
    if program.contains('/') || program.contains('\\') {
        return is_executable_file(Path::new(program));
    }
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    for directory in std::env::split_paths(&path_var) {
        let candidate = directory.join(program);
        if is_executable_file(&candidate) {
            return true;
        }
        #[cfg(windows)]
        {
            let with_exe = directory.join(format!("{program}.exe"));
            if is_executable_file(&with_exe) {
                return true;
            }
        }
    }
    false
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

pub(super) fn missing_tool_message(program: &str) -> String {
    let hint = match program {
        "cargo" => "install Rust via rustup (https://rustup.rs) and put cargo on PATH",
        "codesign" | "hdiutil" => {
            "install the Xcode Command Line Tools with xcode-select --install"
        }
        "sips" => {
            "sips is part of macOS; install the Xcode Command Line Tools with xcode-select --install and put /usr/bin on PATH"
        }
        "xcrun" => {
            "install the Xcode Command Line Tools with xcode-select --install; notarization uses xcrun notarytool with a keychain profile created by xcrun notarytool store-credentials"
        }
        "appimagetool" => {
            "install appimagetool from your distribution or https://github.com/AppImage/appimagetool/releases and put it on PATH; cargo rui bundle never downloads tools automatically"
        }
        "flatpak-builder" => {
            "install flatpak-builder with your package manager (for example apt install flatpak-builder or dnf install flatpak-builder)"
        }
        "flatpak" => {
            "install flatpak with your package manager (for example apt install flatpak or dnf install flatpak); flatpak build-bundle creates the installable .flatpak file"
        }
        "wix" => {
            "install the WiX Toolset v4 or newer (for example dotnet tool install --global wix) and put wix on PATH"
        }
        _ => "install it and put it on PATH",
    };
    format!("required tool {program} was not found on PATH; {hint}")
}

/// Formats a command as text without ever quoting it for a shell.
pub(super) fn format_command(spec: &CommandSpec) -> String {
    let mut text = spec.program.clone();
    for arg in &spec.args {
        text.push(' ');
        if arg.is_empty() || arg.chars().any(|ch| ch.is_whitespace()) {
            text.push_str(&format!("{arg:?}"));
        } else {
            text.push_str(arg);
        }
    }
    text
}

/// Runs one external tool with an argument list, streaming output to stderr
/// in text mode and returning the captured stdout.
pub(super) fn run_command(spec: &CommandSpec, cwd: &Path, stream: bool) -> Result<(), Error> {
    run_command_capture(spec, cwd, stream, true).map(|_| ())
}

/// Runs cargo build, keeping machine-readable stdout out of the live stream.
pub(super) fn run_cargo_command(
    spec: &CommandSpec,
    cwd: &Path,
    stream: bool,
) -> Result<Vec<u8>, Error> {
    run_command_capture(spec, cwd, stream, false)
}

fn run_command_capture(
    spec: &CommandSpec,
    cwd: &Path,
    stream: bool,
    echo_stdout: bool,
) -> Result<Vec<u8>, Error> {
    use std::process::{Command, Stdio};

    let mut command = Command::new(&spec.program);
    command
        .args(&spec.args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            Error::new(
                codes::BUNDLE_TOOL_MISSING,
                missing_tool_message(&spec.program),
            )
        } else {
            Error::new(
                codes::BUNDLE_FAILED,
                format!("cannot start {}: {error}", spec.program),
            )
        }
    })?;
    let stdout_pipe = child.stdout.take().ok_or_else(|| {
        Error::new(
            codes::BUNDLE_FAILED,
            format!("cannot capture stdout of {}", spec.program),
        )
    })?;
    let stderr_pipe = child.stderr.take().ok_or_else(|| {
        Error::new(
            codes::BUNDLE_FAILED,
            format!("cannot capture stderr of {}", spec.program),
        )
    })?;
    let lock = Arc::new(Mutex::new(()));
    let spawn_reader = |mut pipe: Box<dyn Read + Send>, forward: bool, lock: Arc<Mutex<()>>| {
        std::thread::spawn(move || {
            let mut collected = Vec::new();
            let mut buffer = [0_u8; 8192];
            loop {
                match pipe.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(n) => {
                        collected.extend_from_slice(&buffer[..n]);
                        if forward && let Ok(_guard) = lock.lock() {
                            let mut stderr = std::io::stderr().lock();
                            let _ = stderr.write_all(&buffer[..n]);
                            let _ = stderr.flush();
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            collected
        })
    };
    let stdout_handle = spawn_reader(
        Box::new(stdout_pipe),
        stream && echo_stdout,
        Arc::clone(&lock),
    );
    let stderr_handle = spawn_reader(Box::new(stderr_pipe), stream, Arc::clone(&lock));
    let status = child.wait().map_err(|error| {
        Error::new(
            codes::BUNDLE_FAILED,
            format!("cannot wait for {}: {error}", spec.program),
        )
    });
    let stdout = stdout_handle.join().unwrap_or_default();
    let stderr = stderr_handle.join().unwrap_or_default();
    let status = status?;
    if !status.success() {
        return Err(command_failure_error(spec, status, &stdout, &stderr));
    }
    Ok(stdout)
}

fn command_failure_error(
    spec: &CommandSpec,
    status: std::process::ExitStatus,
    stdout: &[u8],
    stderr: &[u8],
) -> Error {
    let mut message = format!("{} failed with {status}", format_command(spec));
    let err_tail = tail_text(stderr, 4000);
    let out_tail = tail_text(stdout, 4000);
    if !err_tail.is_empty() {
        message.push_str("\n--- stderr (tail) ---\n");
        message.push_str(&err_tail);
    }
    if !out_tail.is_empty() {
        message.push_str("\n--- stdout (tail) ---\n");
        message.push_str(&out_tail);
    }
    let combined = format!("{err_tail}\n{out_tail}");
    if crate::project::is_network_error(&combined) {
        return Error::new(
            codes::NETWORK_UNAVAILABLE,
            format!(
                "{message}\nnetwork was unreachable while fetching dependencies; check the network/VPN/proxy, use --offline with a warm cache, or vendor the sources"
            ),
        );
    }
    Error::new(codes::BUNDLE_FAILED, message)
}

fn tail_text(bytes: &[u8], max_chars: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let trimmed = text.trim_end();
    let count = trimmed.chars().count();
    if count <= max_chars {
        trimmed.to_string()
    } else {
        let skipped: String = trimmed.chars().skip(count - max_chars).collect();
        format!("...{skipped}")
    }
}

fn marker_is_valid(out: &Path) -> bool {
    match std::fs::symlink_metadata(out.join(MARKER_FILE)) {
        Ok(metadata) => metadata.is_file() && !metadata.file_type().is_symlink(),
        Err(_) => false,
    }
}

/// Refuses to touch a non-empty output directory that bundle did not create.
pub(super) fn check_output_ownership(out: &Path) -> Result<(), Error> {
    let metadata = match std::fs::symlink_metadata(out) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(Error::new(
                codes::IO_FAILED,
                format!("cannot inspect output directory {}: {error}", out.display()),
            ));
        }
    };
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(Error::new(
            codes::REFUSING_OVERWRITE,
            format!(
                "bundle output {} exists and is not a directory; choose another --out path",
                out.display()
            ),
        ));
    }
    let mut entries = std::fs::read_dir(out).map_err(|error| {
        Error::new(
            codes::IO_FAILED,
            format!("cannot read output directory {}: {error}", out.display()),
        )
    })?;
    if entries.next().is_some() && !marker_is_valid(out) {
        return Err(Error::new(
            codes::REFUSING_OVERWRITE,
            format!(
                "output directory {} is not empty and has no cargo rui bundle marker; refusing to modify it even with --force",
                out.display()
            ),
        ));
    }
    Ok(())
}

/// Checks existing output paths before the release build runs.
pub(super) fn check_conflicts(plan: &TargetPlan, out: &Path, force: bool) -> Result<(), Error> {
    check_output_ownership(out)?;
    if !out.exists() {
        return Ok(());
    }
    let out_canon = crate::paths::canonicalize(out).map_err(|error| {
        Error::new(
            codes::IO_FAILED,
            format!("cannot resolve output directory {}: {error}", out.display()),
        )
    })?;
    for rel in plan
        .remove
        .iter()
        .chain(plan.files.iter().map(|file| &file.rel))
    {
        let target = confine_output(&out_canon, rel)?;
        if !force && std::fs::symlink_metadata(&target).is_ok() {
            return Err(overwrite_error(&target));
        }
    }
    Ok(())
}

fn overwrite_error(target: &Path) -> Error {
    Error::new(
        codes::REFUSING_OVERWRITE,
        format!(
            "{} already exists; pass --force to replace bundle output",
            target.display()
        ),
    )
}

/// Creates the output directory, writes the ownership marker and returns the
/// canonical output path.
pub(super) fn ensure_out(out: &Path) -> Result<PathBuf, Error> {
    std::fs::create_dir_all(out).map_err(|error| {
        Error::new(
            codes::IO_FAILED,
            format!("cannot create output directory {}: {error}", out.display()),
        )
    })?;
    let out_canon = crate::paths::canonicalize(out).map_err(|error| {
        Error::new(
            codes::IO_FAILED,
            format!("cannot resolve output directory {}: {error}", out.display()),
        )
    })?;
    let marker = out_canon.join(MARKER_FILE);
    match std::fs::symlink_metadata(&marker) {
        Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => {}
        Ok(_) => {
            return Err(Error::new(
                codes::REFUSING_OVERWRITE,
                format!(
                    "bundle marker {} is not a regular file; refusing to use {}",
                    marker.display(),
                    out_canon.display()
                ),
            ));
        }
        Err(_) => {
            write_atomic(&marker, "{\"schema\":1,\"tool\":\"cargo-rui bundle\"}\n")?;
        }
    }
    Ok(out_canon)
}

/// Removes old outputs when forced, then writes every planned file atomically.
pub(super) fn clear_and_write(
    plan: &TargetPlan,
    out_canon: &Path,
    force: bool,
) -> Result<(), Error> {
    if !marker_is_valid(out_canon) {
        return Err(Error::new(
            codes::REFUSING_OVERWRITE,
            format!(
                "{} has no cargo rui bundle marker; refusing to delete or overwrite anything",
                out_canon.display()
            ),
        ));
    }
    for rel in &plan.remove {
        let target = confine_output(out_canon, rel)?;
        match std::fs::symlink_metadata(&target) {
            Ok(metadata) => {
                if !force {
                    return Err(overwrite_error(&target));
                }
                remove_owned_path(&target, metadata)?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(Error::new(
                    codes::IO_FAILED,
                    format!("cannot inspect {}: {error}", target.display()),
                ));
            }
        }
    }
    for file in &plan.files {
        write_planned_file(out_canon, file, force)?;
    }
    Ok(())
}

fn remove_owned_path(path: &Path, metadata: std::fs::Metadata) -> Result<(), Error> {
    let result = if metadata.file_type().is_symlink() {
        std::fs::remove_file(path)
    } else if metadata.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    };
    result.map_err(|error| {
        Error::new(
            codes::IO_FAILED,
            format!("cannot remove {}: {error}", path.display()),
        )
    })
}

fn write_planned_file(out_canon: &Path, file: &PlannedFile, force: bool) -> Result<(), Error> {
    let target = confine_output(out_canon, &file.rel)?;
    if !force && std::fs::symlink_metadata(&target).is_ok() {
        return Err(overwrite_error(&target));
    }
    let parent = target.parent().ok_or_else(|| {
        Error::new(
            codes::IO_FAILED,
            format!("{} has no parent directory", target.display()),
        )
    })?;
    std::fs::create_dir_all(parent).map_err(|error| {
        Error::new(
            codes::IO_FAILED,
            format!("cannot create {}: {error}", parent.display()),
        )
    })?;
    let parent_canon = crate::paths::canonicalize(parent).map_err(|error| {
        Error::new(
            codes::IO_FAILED,
            format!("cannot resolve {}: {error}", parent.display()),
        )
    })?;
    if !parent_canon.starts_with(out_canon) {
        return Err(Error::new(
            codes::PATH_ESCAPE,
            format!(
                "bundle target {} leaves the output directory",
                target.display()
            ),
        ));
    }
    match &file.content {
        FileContent::Text { text, executable } => {
            write_atomic(&target, text)?;
            if *executable {
                set_mode(&target, true)?;
            }
        }
        FileContent::Copy { source, executable } => {
            copy_file_atomic(source, &target, *executable)?;
        }
        FileContent::Generated => {
            if let Ok(metadata) = std::fs::symlink_metadata(&target) {
                if !force {
                    return Err(overwrite_error(&target));
                }
                remove_owned_path(&target, metadata)?;
            }
        }
        FileContent::Symlink {
            target: link_target,
        } => {
            if let Ok(metadata) = std::fs::symlink_metadata(&target) {
                if !force {
                    return Err(overwrite_error(&target));
                }
                remove_owned_path(&target, metadata)?;
            }
            create_symlink(link_target, &target)?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn create_symlink(target: &Path, link: &Path) -> Result<(), Error> {
    std::os::unix::fs::symlink(target, link).map_err(|error| {
        Error::new(
            codes::IO_FAILED,
            format!("cannot create symlink {}: {error}", link.display()),
        )
    })
}

#[cfg(not(unix))]
fn create_symlink(target: &Path, link: &Path) -> Result<(), Error> {
    let _ = (target, link);
    Err(Error::new(
        codes::BUNDLE_FAILED,
        "bundle symlinks are only supported on Unix hosts",
    ))
}

fn confine_output(out_canon: &Path, rel: &Path) -> Result<PathBuf, Error> {
    let relative = paths::validate_relative(&project::slash_path(rel))?;
    let candidate = out_canon.join(&relative);
    let mut ancestor = candidate.as_path();
    loop {
        if std::fs::symlink_metadata(ancestor).is_ok() {
            break;
        }
        ancestor = ancestor.parent().ok_or_else(|| {
            Error::new(
                codes::PATH_ESCAPE,
                format!("cannot resolve any ancestor of {}", candidate.display()),
            )
        })?;
    }
    let resolved = crate::paths::canonicalize(ancestor).map_err(|error| {
        Error::new(
            codes::IO_FAILED,
            format!("cannot resolve {}: {error}", ancestor.display()),
        )
    })?;
    if !resolved.starts_with(out_canon) {
        return Err(Error::new(
            codes::PATH_ESCAPE,
            format!(
                "bundle path {} leaves the output directory (resolves to {})",
                relative.display(),
                resolved.display()
            ),
        ));
    }
    Ok(candidate)
}

static COPY_COUNTER: AtomicU64 = AtomicU64::new(0);

fn copy_file_atomic(source: &Path, target: &Path, executable: bool) -> Result<(), Error> {
    let parent = target.parent().ok_or_else(|| {
        Error::new(
            codes::IO_FAILED,
            format!("{} has no parent directory", target.display()),
        )
    })?;
    let file_name = target
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let temp = parent.join(format!(
        ".{file_name}.rui-bundle-tmp-{}-{}",
        std::process::id(),
        COPY_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::copy(source, &temp).map_err(|error| {
        Error::new(
            codes::IO_FAILED,
            format!(
                "cannot copy {} to {}: {error}",
                source.display(),
                target.display()
            ),
        )
    })?;
    let result = set_mode(&temp, executable).and_then(|()| {
        std::fs::rename(&temp, target).map_err(|error| {
            Error::new(
                codes::IO_FAILED,
                format!(
                    "cannot rename {} to {}: {error}",
                    temp.display(),
                    target.display()
                ),
            )
        })
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

fn set_mode(path: &Path, executable: bool) -> Result<(), Error> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if executable { 0o755 } else { 0o644 };
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).map_err(|error| {
            Error::new(
                codes::IO_FAILED,
                format!("cannot set permissions on {}: {error}", path.display()),
            )
        })?;
    }
    #[cfg(not(unix))]
    {
        let _ = (path, executable);
    }
    Ok(())
}

/// Verifies that the commands really produced the target artifacts.
pub(super) fn verify_artifacts(plan: &TargetPlan, out_canon: &Path) -> Result<(), Error> {
    for artifact in &plan.artifacts {
        let path = confine_output(out_canon, &artifact.rel)?;
        let exists = if artifact.dir {
            path.is_dir()
        } else {
            path.is_file()
        };
        if !exists {
            return Err(Error::new(
                codes::BUNDLE_FAILED,
                format!(
                    "bundle target {} did not produce the expected artifact {}",
                    plan.target.key(),
                    path.display()
                ),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundle::config::Association;

    fn temp_base(name: &str) -> PathBuf {
        let unique = format!(
            "cargo-rui-bundle-{name}-{}-{}",
            std::process::id(),
            COPY_COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let base = std::env::temp_dir().join(unique);
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).expect("temp base");
        base
    }

    fn sample_meta() -> AppMetadata {
        AppMetadata {
            name: "Hello".to_string(),
            identifier: "dev.rustui.hello".to_string(),
            version: "1.2.3".to_string(),
            binary: "hello".to_string(),
            description: "Hello app".to_string(),
            category: "Utility".to_string(),
            copyright: Some("Copyright 2026 rust-ui".to_string()),
            publisher: Some("Rust UI".to_string()),
            homepage: Some("https://example.com".to_string()),
            license: "MIT OR Apache-2.0".to_string(),
            associations: vec![Association {
                extensions: vec!["rui".to_string()],
                mime: Some("application/x-rust-ui".to_string()),
                description: Some("Rust UI document".to_string()),
            }],
        }
    }

    fn icon_source(base: &Path, name: &str, format: IconFormat) -> IconSource {
        let path = base.join(name);
        IconSource { path, format }
    }

    fn plain_options() -> PlanOptions {
        PlanOptions {
            sign_identity: None,
            notarize_profile: None,
            target_triple: None,
        }
    }

    /// Joined paths mix both separators on Windows; the tools accept either.
    fn slashed(command: &CommandSpec) -> CommandSpec {
        CommandSpec {
            program: command.program.clone(),
            args: command
                .args
                .iter()
                .map(|arg| arg.replace('\\', "/"))
                .collect(),
        }
    }

    fn slashed_commands(commands: &[CommandSpec]) -> Vec<CommandSpec> {
        commands.iter().map(slashed).collect()
    }

    fn slash_string(path: &Path) -> String {
        path.display().to_string().replace('\\', "/")
    }

    fn file_rel(plan: &TargetPlan) -> Vec<String> {
        plan.files
            .iter()
            .map(|file| project::slash_path(&file.rel))
            .collect()
    }

    #[test]
    fn targets_have_stable_keys_and_parse_roundtrip() {
        for target in Target::all() {
            assert_eq!(Target::parse(target.key()), Some(target));
        }
        assert_eq!(Target::parse("bogus"), None);
    }

    #[test]
    fn confine_output_rejects_escape_and_symlink() {
        let base = temp_base("confine");
        let out = base.join("out");
        let outside = base.join("outside");
        std::fs::create_dir_all(&out).expect("out");
        std::fs::create_dir_all(&outside).expect("outside");
        let out_canon = crate::paths::canonicalize(&out).expect("canon");
        assert!(confine_output(&out_canon, Path::new("a/b.txt")).is_ok());
        assert!(confine_output(&out_canon, Path::new("../escape.txt")).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, out.join("link")).expect("symlink");
            let error =
                confine_output(&out_canon, Path::new("link/file.txt")).expect_err("symlink escape");
            assert_eq!(error.code, codes::PATH_ESCAPE);
        }
        std::fs::remove_dir_all(base).expect("cleanup");
    }

    #[test]
    fn clear_and_write_needs_force_and_replaces_files() {
        let base = temp_base("write");
        let out = base.join("out");
        std::fs::create_dir_all(&out).expect("out");
        let out_canon = ensure_out(&out).expect("ensure out");
        let make_plan = |text: &str| TargetPlan {
            target: Target::App,
            supported: true,
            reason: None,
            files: vec![text_file("a/b.txt", text.to_string(), false)],
            artifacts: Vec::new(),
            commands: Vec::new(),
            remove: Vec::new(),
            warnings: Vec::new(),
        };
        clear_and_write(&make_plan("first"), &out_canon, false).expect("first write");
        assert_eq!(
            std::fs::read_to_string(out.join("a/b.txt")).expect("read"),
            "first"
        );
        let error = clear_and_write(&make_plan("second"), &out_canon, false)
            .expect_err("second write needs force");
        assert_eq!(error.code, codes::REFUSING_OVERWRITE);
        assert_eq!(
            std::fs::read_to_string(out.join("a/b.txt")).expect("read"),
            "first"
        );
        clear_and_write(&make_plan("second"), &out_canon, true).expect("forced write");
        assert_eq!(
            std::fs::read_to_string(out.join("a/b.txt")).expect("read"),
            "second"
        );
        std::fs::remove_dir_all(base).expect("cleanup");
    }

    #[test]
    fn foreign_output_folder_survives_force_and_owned_output_is_replaced() {
        let base = temp_base("ownership");
        let foreign = base.join("foreign");
        std::fs::create_dir_all(foreign.join("windows")).expect("foreign dir");
        std::fs::write(foreign.join("windows/keep.txt"), "keep").expect("foreign file");
        let plan = TargetPlan {
            target: Target::Msi,
            supported: true,
            reason: None,
            files: vec![text_file("windows-msi/hello.msi", "new".to_string(), false)],
            artifacts: Vec::new(),
            commands: Vec::new(),
            remove: vec![PathBuf::from("windows-msi")],
            warnings: Vec::new(),
        };
        let error = check_conflicts(&plan, &foreign, true).expect_err("foreign output");
        assert_eq!(error.code, codes::REFUSING_OVERWRITE);
        assert!(error.message.contains("marker"), "{}", error.message);
        assert_eq!(
            std::fs::read_to_string(foreign.join("windows/keep.txt")).expect("kept"),
            "keep"
        );
        assert!(std::fs::symlink_metadata(foreign.join(MARKER_FILE)).is_err());
        let foreign_canon = crate::paths::canonicalize(&foreign).expect("canon");
        let error = clear_and_write(&plan, &foreign_canon, true).expect_err("no marker deletion");
        assert_eq!(error.code, codes::REFUSING_OVERWRITE);
        assert_eq!(
            std::fs::read_to_string(foreign.join("windows/keep.txt")).expect("kept"),
            "keep"
        );

        let owned = base.join("owned");
        std::fs::create_dir_all(owned.join("windows-msi")).expect("owned target");
        std::fs::write(owned.join("windows-msi/old.txt"), "old").expect("old");
        std::fs::create_dir_all(owned.join("windows")).expect("foreign sibling");
        std::fs::write(owned.join("windows/keep.txt"), "keep").expect("keep");
        let out_canon = ensure_out(&owned).expect("marker");
        check_conflicts(&plan, &owned, true).expect("owned conflict check");
        clear_and_write(&plan, &out_canon, true).expect("forced replace");
        assert!(!owned.join("windows-msi/old.txt").exists());
        assert_eq!(
            std::fs::read_to_string(owned.join("windows-msi/hello.msi")).expect("new file"),
            "new"
        );
        assert_eq!(
            std::fs::read_to_string(owned.join("windows/keep.txt")).expect("foreign survives"),
            "keep"
        );
        assert!(marker_is_valid(&out_canon));
        std::fs::remove_dir_all(base).expect("cleanup");
    }

    #[test]
    fn missing_tool_message_names_tool_and_hint() {
        let message = missing_tool_message("appimagetool");
        assert!(message.contains("appimagetool"));
        assert!(message.contains("never downloads tools automatically"));
        let message = missing_tool_message("wix");
        assert!(message.contains("WiX Toolset"));
        assert!(message.contains("dotnet tool install --global wix"));
        let message = missing_tool_message("flatpak");
        assert!(message.contains("build-bundle"));
        let message = missing_tool_message("sips");
        assert!(message.contains("macOS"));
    }

    #[test]
    fn wix_architecture_maps_common_targets() {
        assert_eq!(wix_arch("x86_64").expect("x64"), "x64");
        assert_eq!(wix_arch("aarch64").expect("arm64"), "arm64");
        assert_eq!(wix_arch("x86").expect("x86"), "x86");
        let error = wix_arch("sparc").expect_err("unsupported");
        assert_eq!(error.code, codes::BUNDLE_CONFIG);
    }

    #[test]
    fn plan_appimage_files_commands_and_missing_icon_error() {
        let base = temp_base("appimage");
        let out = base.join("out");
        let binary = base.join("hello-bin");
        std::fs::write(&binary, "bin").expect("binary");
        let meta = sample_meta();
        let png = icon_source(
            &base,
            "icon.png",
            IconFormat::Png {
                width: 64,
                height: 64,
            },
        );
        let plan =
            plan_appimage(&meta, std::slice::from_ref(&png), &binary, &out).expect("plan appimage");
        assert_eq!(plan.target, Target::AppImage);
        assert_eq!(
            file_rel(&plan),
            vec![
                "linux-appimage/Hello.AppDir/AppRun",
                "linux-appimage/Hello.AppDir/usr/bin/hello",
                "linux-appimage/Hello.AppDir/usr/share/applications/dev.rustui.hello.desktop",
                "linux-appimage/Hello.AppDir/usr/share/metainfo/dev.rustui.hello.metainfo.xml",
                "linux-appimage/Hello.AppDir/dev.rustui.hello.desktop",
                "linux-appimage/Hello.AppDir/usr/share/icons/hicolor/64x64/apps/dev.rustui.hello.png",
                "linux-appimage/Hello.AppDir/dev.rustui.hello.png",
            ]
        );
        let appdir = out.join("linux-appimage/Hello.AppDir");
        let image = out.join("linux-appimage/Hello.AppImage");
        assert_eq!(
            slashed_commands(&plan.commands),
            vec![CommandSpec::new(
                "appimagetool",
                vec![slash_string(&appdir), slash_string(&image)],
            )]
        );
        assert_eq!(
            plan.artifacts
                .iter()
                .map(|artifact| project::slash_path(&artifact.rel))
                .collect::<Vec<_>>(),
            vec!["linux-appimage/Hello.AppImage"]
        );
        assert_eq!(plan.remove, vec![PathBuf::from("linux-appimage")]);
        assert!(plan.warnings.is_empty());
        match &plan.files[5].content {
            FileContent::Copy { source, executable } => {
                assert_eq!(source, &png.path);
                assert!(!executable);
            }
            _ => panic!("expected copied icon"),
        }

        let svg = icon_source(&base, "icon.svg", IconFormat::Svg);
        let plan = plan_appimage(&meta, &[svg], &binary, &out).expect("plan svg");
        assert!(file_rel(&plan)
            .contains(&"linux-appimage/Hello.AppDir/usr/share/icons/hicolor/scalable/apps/dev.rustui.hello.svg".to_string()));

        let error = plan_appimage(&meta, &[], &binary, &out)
            .err()
            .expect("missing icon");
        assert_eq!(error.code, codes::BUNDLE_CONFIG);
        assert!(error.message.contains("PNG or SVG"), "{}", error.message);
        std::fs::remove_dir_all(base).expect("cleanup");
    }

    #[test]
    fn plan_flatpak_files_commands_and_optional_icon() {
        let base = temp_base("flatpak");
        let out = base.join("out");
        let binary = base.join("hello-bin");
        std::fs::write(&binary, "bin").expect("binary");
        let meta = sample_meta();
        let png = icon_source(
            &base,
            "icon.png",
            IconFormat::Png {
                width: 128,
                height: 128,
            },
        );
        let plan = plan_flatpak(&meta, &[png], &binary, &out).expect("plan flatpak");
        assert_eq!(plan.target, Target::Flatpak);
        assert_eq!(
            file_rel(&plan),
            vec![
                "linux-flatpak/dev.rustui.hello.json",
                "linux-flatpak/hello",
                "linux-flatpak/dev.rustui.hello.desktop",
                "linux-flatpak/dev.rustui.hello.metainfo.xml",
                "linux-flatpak/icon.png",
            ]
        );
        let manifest_text = match &plan.files[0].content {
            FileContent::Text { text, .. } => text,
            _ => panic!("manifest is text"),
        };
        assert!(manifest_text.contains("128x128"));
        let manifest = Json::parse(manifest_text.trim()).expect("manifest json");
        assert_eq!(
            manifest.get("command").and_then(Json::as_str),
            Some("hello")
        );
        let repo = out.join("linux-flatpak/repo");
        let build = out.join("linux-flatpak/build");
        let manifest_abs = out.join("linux-flatpak/dev.rustui.hello.json");
        let bundle = out.join("linux-flatpak/Hello.flatpak");
        assert_eq!(
            slashed_commands(&plan.commands),
            vec![
                CommandSpec::new(
                    "flatpak-builder",
                    vec![
                        "--force-clean".to_string(),
                        "--default-branch=stable".to_string(),
                        format!("--repo={}", slash_string(&repo)),
                        slash_string(&build),
                        slash_string(&manifest_abs),
                    ],
                ),
                CommandSpec::new(
                    "flatpak",
                    vec![
                        "build-bundle".to_string(),
                        slash_string(&repo),
                        slash_string(&bundle),
                        "dev.rustui.hello".to_string(),
                        "stable".to_string(),
                    ],
                ),
            ]
        );
        assert_eq!(
            plan.artifacts
                .iter()
                .map(|artifact| (project::slash_path(&artifact.rel), artifact.dir))
                .collect::<Vec<_>>(),
            vec![
                ("linux-flatpak/Hello.flatpak".to_string(), false),
                ("linux-flatpak/repo".to_string(), true),
            ]
        );
        assert!(plan.warnings.is_empty());

        let plan = plan_flatpak(&meta, &[], &binary, &out).expect("plan without icon");
        assert_eq!(plan.warnings.len(), 1);
        assert!(plan.warnings[0].contains("PNG or SVG"));
        assert!(!file_rel(&plan).iter().any(|rel| rel.contains("icon")));
        std::fs::remove_dir_all(base).expect("cleanup");
    }

    #[test]
    fn plan_msi_files_commands_and_architecture() {
        let base = temp_base("msi");
        let out = base.join("out");
        let binary = base.join("hello-bin");
        std::fs::write(&binary, "bin").expect("binary");
        let meta = sample_meta();
        let ico = icon_source(&base, "icon.ico", IconFormat::Ico);
        let png = icon_source(
            &base,
            "icon.png",
            IconFormat::Png {
                width: 64,
                height: 64,
            },
        );
        let plan = plan_msi(
            &meta,
            &[png.clone(), ico.clone()],
            &binary,
            &out,
            &plain_options(),
        )
        .expect("plan msi");
        assert_eq!(plan.target, Target::Msi);
        assert_eq!(
            file_rel(&plan),
            vec![
                "windows-msi/icon.ico",
                "windows-msi/hello.exe",
                "windows-msi/dev.rustui.hello.wxs",
            ]
        );
        let wxs = match &plan.files[2].content {
            FileContent::Text { text, .. } => text,
            _ => panic!("wxs is text"),
        };
        assert!(wxs.contains("Manufacturer=\"Rust UI\""));
        assert!(wxs.contains("<RemoveFolder Id=\"RemoveProgramMenuDir\" On=\"uninstall\" />"));
        let expected_arch = wix_arch(std::env::consts::ARCH).expect("arch");
        let wxs_abs = out.join("windows-msi/dev.rustui.hello.wxs");
        let msi_abs = out.join("windows-msi/Hello.msi");
        assert_eq!(
            slashed_commands(&plan.commands),
            vec![CommandSpec::new(
                "wix",
                vec![
                    "build".to_string(),
                    slash_string(&wxs_abs),
                    "-o".to_string(),
                    slash_string(&msi_abs),
                    "-arch".to_string(),
                    expected_arch.to_string(),
                ],
            )]
        );
        assert_eq!(
            plan.artifacts
                .iter()
                .map(|artifact| project::slash_path(&artifact.rel))
                .collect::<Vec<_>>(),
            vec!["windows-msi/Hello.msi"]
        );
        assert_eq!(plan.remove, vec![PathBuf::from("windows-msi")]);
        assert!(plan.warnings.is_empty());

        let plan =
            plan_msi(&meta, &[png], &binary, &out, &plain_options()).expect("plan msi without ico");
        assert_eq!(plan.warnings.len(), 1);
        assert!(plan.warnings[0].contains(".ico"));
        assert_eq!(
            file_rel(&plan),
            vec!["windows-msi/hello.exe", "windows-msi/dev.rustui.hello.wxs"]
        );
        std::fs::remove_dir_all(base).expect("cleanup");
    }

    #[test]
    fn plan_app_selects_macos_icon_converts_png_and_drops_deep() {
        let base = temp_base("app");
        let out = base.join("out");
        let binary = base.join("hello-bin");
        std::fs::write(&binary, "bin").expect("binary");
        let meta = sample_meta();
        let png = icon_source(
            &base,
            "icon.png",
            IconFormat::Png {
                width: 256,
                height: 256,
            },
        );
        let ico = icon_source(&base, "icon.ico", IconFormat::Ico);
        let options = PlanOptions {
            sign_identity: Some("-".to_string()),
            notarize_profile: None,
            target_triple: None,
        };
        let plan = plan_app(&meta, &[ico.clone(), png.clone()], &binary, &out, &options)
            .expect("plan app");
        assert_eq!(plan.target, Target::App);
        assert_eq!(
            file_rel(&plan),
            vec![
                "macos-app/Hello.app/Contents/Info.plist",
                "macos-app/Hello.app/Contents/PkgInfo",
                "macos-app/Hello.app/Contents/MacOS/hello",
                "macos-app/Hello.app/Contents/Resources/icon.icns",
            ]
        );
        let plist = match &plan.files[0].content {
            FileContent::Text { text, .. } => text,
            _ => panic!("plist text"),
        };
        assert!(plist.contains("<string>icon.icns</string>"));
        let icns_abs = out.join("macos-app/Hello.app/Contents/Resources/icon.icns");
        assert_eq!(
            slashed(&plan.commands[0]),
            CommandSpec::new(
                "sips",
                vec![
                    "-s".to_string(),
                    "format".to_string(),
                    "icns".to_string(),
                    slash_string(&png.path),
                    "--out".to_string(),
                    slash_string(&icns_abs),
                ],
            )
        );
        let codesign = slashed(&plan.commands[1]);
        assert_eq!(codesign.program, "codesign");
        assert!(!codesign.args.iter().any(|arg| arg == "--deep"));
        assert!(codesign.args.contains(&"--sign".to_string()));
        assert!(codesign.args.contains(&"-".to_string()));
        assert_eq!(
            codesign.args.last().map(String::as_str),
            Some(slash_string(&out.join("macos-app/Hello.app")).as_str())
        );

        let icns = icon_source(&base, "icon.icns", IconFormat::Icns);
        let plan = plan_app(&meta, &[png, icns.clone()], &binary, &out, &plain_options())
            .expect("plan with icns");
        assert_eq!(plan.commands.len(), 0);
        match &plan.files[3].content {
            FileContent::Copy { source, .. } => assert_eq!(source, &icns.path),
            _ => panic!("icns copy"),
        }

        let plan = plan_app(&meta, &[ico], &binary, &out, &plain_options())
            .expect("plan without suitable icon");
        assert_eq!(plan.warnings.len(), 1);
        assert!(plan.warnings[0].contains(".icns or .png"));
        assert_eq!(file_rel(&plan).len(), 3);
        std::fs::remove_dir_all(base).expect("cleanup");
    }

    #[test]
    fn plan_dmg_stages_applications_link_and_signs_before_notary() {
        let base = temp_base("dmg");
        let out = base.join("out");
        let meta = sample_meta();
        let options = PlanOptions {
            sign_identity: Some("-".to_string()),
            notarize_profile: Some("ci-profile".to_string()),
            target_triple: None,
        };
        let plan = plan_dmg(&meta, &out, &options).expect("plan dmg");
        assert_eq!(file_rel(&plan), vec!["macos-dmg/stage/Applications"]);
        match &plan.files[0].content {
            FileContent::Symlink { target } => assert_eq!(target, Path::new("/Applications")),
            _ => panic!("applications symlink"),
        }
        let programs: Vec<&str> = plan
            .commands
            .iter()
            .map(|command| command.program.as_str())
            .collect();
        assert_eq!(
            programs,
            vec!["/bin/cp", "hdiutil", "codesign", "xcrun", "xcrun"]
        );
        let hdiutil = slashed(&plan.commands[1]);
        assert!(hdiutil.args.contains(&"-srcfolder".to_string()));
        let stage = out.join("macos-dmg/stage");
        assert!(hdiutil.args.contains(&slash_string(&stage)));
        assert!(
            hdiutil
                .args
                .contains(&slash_string(&out.join("macos-dmg/Hello.dmg")))
        );
        let codesign = slashed(&plan.commands[2]);
        assert_eq!(codesign.program, "codesign");
        assert!(!codesign.args.iter().any(|arg| arg == "--deep"));
        assert!(codesign.args.contains(&"--options".to_string()));
        assert!(codesign.args.contains(&"--timestamp".to_string()));
        assert_eq!(
            codesign.args.last().map(String::as_str),
            Some(slash_string(&out.join("macos-dmg/Hello.dmg")).as_str())
        );
        assert_eq!(plan.commands[3].args[0..2], ["notarytool", "submit"]);
        assert_eq!(plan.remove, vec![PathBuf::from("macos-dmg")]);
        std::fs::remove_dir_all(base).expect("cleanup");
    }

    #[test]
    fn cargo_output_selects_executable_and_reports_tail() {
        let base = temp_base("cargo-json");
        let root = base.join("project");
        std::fs::create_dir_all(&root).expect("root");
        let exe = root.join("custom-target/release/second");
        std::fs::create_dir_all(exe.parent().expect("parent")).expect("exe dir");
        std::fs::write(&exe, "bin").expect("exe");
        let json = format!(
            "warning: unrelated\n{{\"reason\":\"compiler-artifact\",\"target\":{{\"name\":\"first\",\"kind\":[\"bin\"]}},\"executable\":\"{}\"}}\n{{\"reason\":\"compiler-artifact\",\"target\":{{\"name\":\"second\",\"kind\":[\"bin\"]}},\"executable\":\"{}\"}}\n",
            slash_string(&root.join("first")),
            slash_string(&exe)
        );
        let found =
            executable_from_cargo_output(json.as_bytes(), "second", &root).expect("executable");
        assert_eq!(found, crate::paths::canonicalize(&exe).expect("canon"));
        let error = executable_from_cargo_output(json.as_bytes(), "missing", &root)
            .expect_err("missing executable");
        assert_eq!(error.code, codes::BUNDLE_FAILED);
        std::fs::remove_dir_all(base).expect("cleanup");
    }

    #[cfg(unix)]
    #[test]
    fn failing_command_message_keeps_the_tail_of_stdout_and_stderr() {
        use std::os::unix::fs::PermissionsExt;
        let base = temp_base("command-fail");
        let script = base.join("fail.sh");
        std::fs::write(
            &script,
            "#!/bin/sh\nprintf 'HEAD-OUT\\n'\ni=0\nwhile [ $i -lt 5000 ]; do printf 'o'; i=$((i+1)); done\nprintf '\\nTAIL-OUT\\n'\nprintf 'HEAD-ERR\\n' >&2\ni=0\nwhile [ $i -lt 5000 ]; do printf 'e'; i=$((i+1)); done >&2\nprintf '\\nTAIL-ERR\\n' >&2\nexit 7\n",
        )
        .expect("script");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("chmod script");
        let spec = CommandSpec::new(&script.display().to_string(), Vec::new());
        let error = run_command(&spec, &base, false).expect_err("failing command");
        assert_eq!(error.code, codes::BUNDLE_FAILED);
        assert!(error.message.contains("TAIL-OUT"), "{}", error.message);
        assert!(error.message.contains("TAIL-ERR"), "{}", error.message);
        assert!(!error.message.contains("HEAD-OUT"), "{}", error.message);
        assert!(!error.message.contains("HEAD-ERR"), "{}", error.message);
        assert!(error.message.contains("stdout (tail)"));
        assert!(error.message.contains("stderr (tail)"));
        std::fs::remove_dir_all(base).expect("cleanup");
    }
}
