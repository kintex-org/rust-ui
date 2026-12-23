//! Strict configuration loading and validation for cargo rui bundle.
//!
//! Everything that ends up in a plist, desktop file, manifest or WiX source
//! is validated here first. Values that could traverse paths or inject XML,
//! desktop entries, JSON or WiX markup are rejected; escape functions in
//! metadata.rs are a second layer.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::error::{Error, codes};
use crate::paths;

/// Fully validated application metadata used by every generator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct AppMetadata {
    pub(super) name: String,
    pub(super) identifier: String,
    pub(super) version: String,
    pub(super) binary: String,
    pub(super) description: String,
    pub(super) category: String,
    pub(super) copyright: Option<String>,
    pub(super) publisher: Option<String>,
    pub(super) homepage: Option<String>,
    pub(super) license: String,
    pub(super) associations: Vec<Association>,
}

/// One validated file association.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Association {
    pub(super) extensions: Vec<String>,
    pub(super) mime: Option<String>,
    pub(super) description: Option<String>,
}

/// Supported icon formats, with the real PNG dimensions when available.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum IconFormat {
    Png { width: u32, height: u32 },
    Svg,
    Icns,
    Ico,
}

impl IconFormat {
    pub(super) fn extension(&self) -> &'static str {
        match self {
            IconFormat::Png { .. } => "png",
            IconFormat::Svg => "svg",
            IconFormat::Icns => "icns",
            IconFormat::Ico => "ico",
        }
    }

    /// hicolor directory name for Linux icon themes.
    pub(super) fn hicolor_dir(&self) -> Option<String> {
        match self {
            IconFormat::Png { width, height } => Some(format!("{width}x{height}")),
            IconFormat::Svg => Some("scalable".to_string()),
            IconFormat::Icns | IconFormat::Ico => None,
        }
    }
}

/// One validated icon file from the [bundle] icon setting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct IconSource {
    pub(super) path: PathBuf,
    pub(super) format: IconFormat,
}

/// Binary target information from Cargo.toml used to select one binary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BinaryConfig {
    /// Explicit [bundle] binary value, if configured.
    pub(super) configured: Option<String>,
    /// package.default-run, if configured.
    pub(super) default_run: Option<String>,
    /// All binary targets of the package, sorted and deduplicated.
    pub(super) bins: Vec<String>,
}

/// Metadata plus resolved icon sources and Cargo binary targets.
pub(super) struct LoadedConfig {
    pub(super) meta: AppMetadata,
    pub(super) icons: Vec<IconSource>,
    pub(super) binary: BinaryConfig,
}

#[derive(Debug, Deserialize)]
struct ManifestToml {
    #[serde(default)]
    project: ProjectToml,
    bundle: Option<BundleToml>,
}

#[derive(Debug, Default, Deserialize)]
struct ProjectToml {
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum IconToml {
    One(String),
    Many(Vec<String>),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BundleToml {
    name: String,
    identifier: String,
    version: Option<String>,
    binary: Option<String>,
    icon: Option<IconToml>,
    category: Option<String>,
    copyright: Option<String>,
    publisher: Option<String>,
    description: Option<String>,
    homepage: Option<String>,
    license: Option<String>,
    #[serde(default)]
    file_associations: Vec<AssociationToml>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AssociationToml {
    extensions: Vec<String>,
    mime: Option<String>,
    description: Option<String>,
}

struct CargoPackage {
    name: String,
    version: String,
    license: Option<String>,
    default_run: Option<String>,
    bins: Vec<String>,
}

fn config_error(message: impl Into<String>) -> Error {
    Error::new(codes::BUNDLE_CONFIG, message)
}

/// Loads rui.toml and Cargo.toml in root and validates the [bundle] section.
pub(super) fn load_config(root: &Path) -> Result<LoadedConfig, Error> {
    let manifest_path = root.join("rui.toml");
    let text = std::fs::read_to_string(&manifest_path).map_err(|_| {
        Error::new(
            codes::NOT_INITIALIZED,
            format!(
                "no rui.toml in {}; run cargo rui init first",
                root.display()
            ),
        )
    })?;
    toml::from_str::<toml::Value>(&text).map_err(|error| {
        Error::new(
            codes::NOT_INITIALIZED,
            format!("{} is invalid: {error}", manifest_path.display()),
        )
    })?;
    let manifest: ManifestToml = toml::from_str(&text)
        .map_err(|error| config_error(format!("invalid [bundle] section in rui.toml: {error}")))?;
    let Some(bundle) = manifest.bundle else {
        return Err(config_error(
            "rui.toml has no [bundle] section; add [bundle] with name and identifier",
        ));
    };
    let project_name = manifest.project.name;

    let name = validate_name(&bundle.name)?;
    let identifier = bundle.identifier.clone();
    validate_identifier(&identifier)?;
    let cargo = read_cargo_package(root)?;
    let version = match &bundle.version {
        Some(version) => {
            validate_version(version)?;
            version.clone()
        }
        None => {
            validate_version(&cargo.version).map_err(|error| {
                config_error(format!(
                    "{}; set [bundle] version explicitly",
                    error.message
                ))
            })?;
            cargo.version
        }
    };
    let category = match &bundle.category {
        Some(category) => {
            validate_category(category)?;
            category.clone()
        }
        None => "Utility".to_string(),
    };
    let copyright = match &bundle.copyright {
        Some(value) => {
            validate_text("copyright", value, 512)?;
            Some(value.clone())
        }
        None => None,
    };
    let publisher = match &bundle.publisher {
        Some(value) => {
            validate_text("publisher", value, 512)?;
            Some(value.clone())
        }
        None => None,
    };
    let description = match &bundle.description {
        Some(value) => {
            validate_text("description", value, 1024)?;
            value.clone()
        }
        None => {
            let candidate = project_name.unwrap_or_else(|| name.clone());
            validate_text("description", &candidate, 1024)?;
            candidate
        }
    };
    let homepage = match &bundle.homepage {
        Some(value) => {
            validate_homepage(value)?;
            Some(value.clone())
        }
        None => None,
    };
    let license = match &bundle.license {
        Some(value) => {
            validate_license(value)?;
            value.clone()
        }
        None => match &cargo.license {
            Some(value) => {
                validate_license(value)?;
                value.clone()
            }
            None => "LicenseRef-proprietary".to_string(),
        },
    };
    let configured_binary = bundle
        .binary
        .as_deref()
        .map(validate_binary_name)
        .transpose()?;
    let icons = match &bundle.icon {
        Some(IconToml::One(raw)) => vec![validate_icon(root, raw)?],
        Some(IconToml::Many(items)) => validate_icon_list(root, items)?,
        None => Vec::new(),
    };
    let associations = validate_associations(&bundle.file_associations)?;

    Ok(LoadedConfig {
        meta: AppMetadata {
            name,
            identifier,
            version,
            binary: cargo.name,
            description,
            category,
            copyright,
            publisher,
            homepage,
            license,
            associations,
        },
        icons,
        binary: BinaryConfig {
            configured: configured_binary,
            default_run: cargo.default_run,
            bins: cargo.bins,
        },
    })
}

/// Validates a Cargo binary target name (used by --bin and [bundle] binary).
pub(super) fn validate_binary_name(value: &str) -> Result<String, Error> {
    if value.is_empty() || value.len() > 64 {
        return Err(config_error(
            "binary name must be one to 64 ASCII characters",
        ));
    }
    if value == "." || value == ".." || value.starts_with('.') {
        return Err(config_error(format!(
            "binary name {value:?} must not contain path traversal segments"
        )));
    }
    if !value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return Err(config_error(format!(
            "binary name {value:?} may only contain ASCII letters, digits, dash, underscore or dot"
        )));
    }
    Ok(value.to_string())
}

/// Selects the one binary to package: --bin/[bundle] binary, then
/// default-run, then the only binary target. Ambiguity is an error.
pub(super) fn select_binary(cli_bin: Option<&str>, config: &BinaryConfig) -> Result<String, Error> {
    let cli_validated = cli_bin.map(validate_binary_name).transpose()?;
    let explicit = cli_validated.as_deref().or(config.configured.as_deref());
    if let Some(name) = explicit {
        return ensure_binary_exists(name, config);
    }
    if let Some(name) = &config.default_run {
        return ensure_binary_exists(name, config);
    }
    match config.bins.as_slice() {
        [] => Err(config_error(
            "Cargo.toml declares no binary target; add src/main.rs or a [[bin]] entry",
        )),
        [only] => Ok(only.clone()),
        many => Err(config_error(format!(
            "Cargo.toml has multiple binary targets ({}); choose one with --bin <name> or [bundle] binary",
            many.join(", ")
        ))),
    }
}

fn ensure_binary_exists(name: &str, config: &BinaryConfig) -> Result<String, Error> {
    if config.bins.iter().any(|bin| bin == name) {
        return Ok(name.to_string());
    }
    let available = if config.bins.is_empty() {
        "none".to_string()
    } else {
        config.bins.join(", ")
    };
    Err(config_error(format!(
        "binary target {name:?} was not found in Cargo.toml; available binary targets: {available}"
    )))
}

fn validate_name(value: &str) -> Result<String, Error> {
    if value.is_empty() {
        return Err(config_error("[bundle] name must not be empty"));
    }
    if value.len() > 128 {
        return Err(config_error("[bundle] name is longer than 128 bytes"));
    }
    if value.trim() != value {
        return Err(config_error(
            "[bundle] name must not start or end with whitespace",
        ));
    }
    if value == "." || value == ".." || value.contains("..") || value.starts_with('.') {
        return Err(config_error(
            "[bundle] name must not contain path traversal segments",
        ));
    }
    for ch in value.chars() {
        if ch.is_control() {
            return Err(config_error("[bundle] name contains control characters"));
        }
        if matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            return Err(config_error(format!(
                "[bundle] name contains forbidden character {ch:?}"
            )));
        }
    }
    Ok(value.to_string())
}

fn validate_identifier(value: &str) -> Result<(), Error> {
    if value.is_empty() || value.len() > 155 {
        return Err(config_error(
            "[bundle] identifier must be a non-empty reverse-DNS id of at most 155 characters",
        ));
    }
    if !value.contains('.') {
        return Err(config_error(
            "[bundle] identifier must be a reverse-DNS id with at least one dot, for example dev.example.app",
        ));
    }
    for segment in value.split('.') {
        if segment.is_empty() || segment.len() > 63 {
            return Err(config_error(
                "[bundle] identifier has an empty or overlong segment",
            ));
        }
        let mut chars = segment.chars();
        let Some(first) = chars.next() else {
            return Err(config_error("[bundle] identifier has an empty segment"));
        };
        if !first.is_ascii_alphabetic() {
            return Err(config_error(format!(
                "[bundle] identifier segment {segment:?} must start with an ASCII letter"
            )));
        }
        if !chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_')) {
            return Err(config_error(format!(
                "[bundle] identifier segment {segment:?} contains forbidden characters"
            )));
        }
    }
    Ok(())
}

fn validate_version(value: &str) -> Result<(), Error> {
    if value.len() > 32 {
        return Err(config_error("[bundle] version is too long"));
    }
    let parts: Vec<&str> = value.split('.').collect();
    if parts.len() != 3 {
        return Err(config_error(format!(
            "[bundle] version {value:?} must have three numeric parts (major.minor.patch)"
        )));
    }
    let numbers: Vec<u32> = parts
        .iter()
        .enumerate()
        .map(|(index, part)| {
            if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(config_error(format!(
                    "[bundle] version {value:?} has a non-numeric part"
                )));
            }
            if part.len() > 1 && part.starts_with('0') {
                return Err(config_error(format!(
                    "[bundle] version {value:?} has a leading zero"
                )));
            }
            let number = part.parse::<u32>().map_err(|_| {
                config_error(format!("[bundle] version {value:?} has an oversized part"))
            })?;
            let limit = if index < 2 { 255 } else { 65535 };
            if number > limit {
                return Err(config_error(format!(
                    "[bundle] version {value:?} is outside the MSI-compatible range"
                )));
            }
            Ok(number)
        })
        .collect::<Result<Vec<_>, Error>>()?;
    if numbers.iter().all(|number| *number == 0) {
        return Err(config_error("[bundle] version must not be 0.0.0"));
    }
    Ok(())
}

fn validate_category(value: &str) -> Result<(), Error> {
    if value.is_empty() || value.len() > 32 {
        return Err(config_error(
            "[bundle] category must be one to 32 ASCII letters or digits",
        ));
    }
    if !value.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return Err(config_error(format!(
            "[bundle] category {value:?} must contain only ASCII letters and digits"
        )));
    }
    Ok(())
}

fn validate_text(field: &str, value: &str, max_len: usize) -> Result<(), Error> {
    if value.is_empty() {
        return Err(config_error(format!("[bundle] {field} must not be empty")));
    }
    if value.len() > max_len {
        return Err(config_error(format!(
            "[bundle] {field} is longer than {max_len} bytes"
        )));
    }
    if value.chars().any(char::is_control) {
        return Err(config_error(format!(
            "[bundle] {field} contains control characters"
        )));
    }
    Ok(())
}

fn validate_homepage(value: &str) -> Result<(), Error> {
    if value.is_empty() || value.len() > 512 {
        return Err(config_error(
            "[bundle] homepage must be a URL of at most 512 characters",
        ));
    }
    if !(value.starts_with("https://") || value.starts_with("http://")) {
        return Err(config_error(
            "[bundle] homepage must start with https:// or http://",
        ));
    }
    if value
        .chars()
        .any(|ch| ch.is_control() || ch.is_whitespace() || matches!(ch, '"' | '<' | '>' | '\''))
    {
        return Err(config_error(
            "[bundle] homepage contains forbidden characters",
        ));
    }
    let rest = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))
        .unwrap_or("");
    if rest.is_empty() {
        return Err(config_error("[bundle] homepage has no host"));
    }
    Ok(())
}

fn validate_license(value: &str) -> Result<(), Error> {
    if value.is_empty() || value.len() > 64 {
        return Err(config_error(
            "[bundle] license must be one to 64 characters",
        ));
    }
    if !value.bytes().all(|byte| {
        byte.is_ascii_alphanumeric() || matches!(byte, b' ' | b'-' | b'.' | b'+' | b'(' | b')')
    }) {
        return Err(config_error(format!(
            "[bundle] license {value:?} contains forbidden characters"
        )));
    }
    Ok(())
}

fn validate_icon_list(root: &Path, items: &[String]) -> Result<Vec<IconSource>, Error> {
    if items.is_empty() {
        return Err(config_error("[bundle] icon list must not be empty"));
    }
    if items.len() > 32 {
        return Err(config_error("[bundle] at most 32 icon files are supported"));
    }
    let mut seen = HashSet::new();
    let mut icons = Vec::with_capacity(items.len());
    for item in items {
        let icon = validate_icon(root, item)?;
        if !seen.insert(icon.path.clone()) {
            return Err(config_error(format!(
                "[bundle] icon {} is listed more than once",
                icon.path.display()
            )));
        }
        icons.push(icon);
    }
    Ok(icons)
}

fn validate_icon(root: &Path, raw: &str) -> Result<IconSource, Error> {
    if raw.is_empty() {
        return Err(config_error("[bundle] icon path must not be empty"));
    }
    let relative = paths::validate_relative(raw)?;
    let absolute = paths::ensure_within_root(root, &relative)?;
    if !absolute.is_file() {
        return Err(config_error(format!(
            "[bundle] icon {} does not exist or is not a file",
            absolute.display()
        )));
    }
    let extension = absolute
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| {
            config_error("[bundle] icon needs one of the extensions png, svg, icns or ico")
        })?;
    let format = match extension.as_str() {
        "png" => {
            let (width, height) = read_png_size(&absolute)?;
            IconFormat::Png { width, height }
        }
        "svg" => IconFormat::Svg,
        "icns" => IconFormat::Icns,
        "ico" => IconFormat::Ico,
        other => {
            return Err(config_error(format!(
                "[bundle] icon extension .{other} is not supported; use png, svg, icns or ico"
            )));
        }
    };
    Ok(IconSource {
        path: absolute,
        format,
    })
}

fn read_png_size(path: &Path) -> Result<(u32, u32), Error> {
    let bytes = std::fs::read(path).map_err(|error| {
        config_error(format!("cannot read PNG icon {}: {error}", path.display()))
    })?;
    if bytes.len() < 24 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" || &bytes[12..16] != b"IHDR" {
        return Err(config_error(format!(
            "[bundle] icon {} is not a PNG file with an IHDR header",
            path.display()
        )));
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    if width == 0 || height == 0 {
        return Err(config_error(format!(
            "[bundle] PNG icon {} has zero width or height",
            path.display()
        )));
    }
    if width != height {
        return Err(config_error(format!(
            "[bundle] PNG icon {} must be square, got {width}x{height}",
            path.display()
        )));
    }
    Ok((width, height))
}

fn validate_associations(items: &[AssociationToml]) -> Result<Vec<Association>, Error> {
    if items.len() > 32 {
        return Err(config_error(
            "[bundle] at most 32 file associations are supported",
        ));
    }
    let mut seen_extensions = HashSet::new();
    let mut associations = Vec::with_capacity(items.len());
    for item in items {
        if item.extensions.is_empty() || item.extensions.len() > 16 {
            return Err(config_error(
                "[bundle] each file association needs 1 to 16 extensions",
            ));
        }
        let mut extensions = Vec::with_capacity(item.extensions.len());
        for extension in &item.extensions {
            if extension.is_empty()
                || extension.len() > 16
                || !extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
            {
                return Err(config_error(format!(
                    "[bundle] file extension {extension:?} must be 1 to 16 ASCII letters or digits without a dot"
                )));
            }
            if !seen_extensions.insert(extension.to_ascii_lowercase()) {
                return Err(config_error(format!(
                    "[bundle] duplicate file association extension {extension:?}"
                )));
            }
            extensions.push(extension.clone());
        }
        if let Some(mime) = &item.mime {
            validate_mime(mime)?;
        }
        if let Some(description) = &item.description {
            validate_text("file association description", description, 512)?;
        }
        associations.push(Association {
            extensions,
            mime: item.mime.clone(),
            description: item.description.clone(),
        });
    }
    Ok(associations)
}

fn validate_mime(value: &str) -> Result<(), Error> {
    if value.is_empty() || value.len() > 127 {
        return Err(config_error(
            "[bundle] file association mime must be at most 127 characters",
        ));
    }
    let Some((kind, subtype)) = value.split_once('/') else {
        return Err(config_error(format!(
            "[bundle] mime {value:?} must look like type/subtype"
        )));
    };
    if kind.is_empty()
        || subtype.is_empty()
        || subtype.contains('/')
        || !value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'+' | b'-' | b'_' | b'/')
        })
    {
        return Err(config_error(format!(
            "[bundle] mime {value:?} contains forbidden characters"
        )));
    }
    Ok(())
}

fn read_cargo_package(root: &Path) -> Result<CargoPackage, Error> {
    let path = root.join("Cargo.toml");
    let text = std::fs::read_to_string(&path).map_err(|error| {
        config_error(format!(
            "cannot read {} for the release build: {error}",
            path.display()
        ))
    })?;
    let value: toml::Value = toml::from_str(&text)
        .map_err(|error| config_error(format!("{} is invalid: {error}", path.display())))?;
    let package = value
        .get("package")
        .ok_or_else(|| config_error(format!("{} has no [package] section", path.display())))?;
    let name = package
        .get("name")
        .and_then(toml::Value::as_str)
        .ok_or_else(|| config_error(format!("{} has no package name", path.display())))?;
    if name.is_empty()
        || name.len() > 64
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return Err(config_error(format!(
            "Cargo package name {name:?} is not a safe binary name"
        )));
    }
    let version = match package.get("version") {
        Some(toml::Value::String(version)) => version.clone(),
        Some(toml::Value::Table(table))
            if table.get("workspace").and_then(toml::Value::as_bool) == Some(true) =>
        {
            workspace_package_field(root, "version").ok_or_else(|| {
                config_error("Cargo package version inherits from a workspace without a version")
            })?
        }
        _ => {
            return Err(config_error("Cargo.toml has no usable [package] version"));
        }
    };
    let license = match package.get("license") {
        Some(toml::Value::String(license)) => Some(license.clone()),
        Some(toml::Value::Table(table))
            if table.get("workspace").and_then(toml::Value::as_bool) == Some(true) =>
        {
            workspace_package_field(root, "license")
        }
        _ => None,
    };
    let default_run = match package.get("default-run").and_then(toml::Value::as_str) {
        Some(name) => Some(validate_binary_name(name)?),
        None => None,
    };
    let mut bins = Vec::new();
    // Paths claimed by an explicit [[bin]] entry; auto-discovered targets
    // at these paths are skipped so a binary is never counted twice.
    let mut claimed_paths: Vec<PathBuf> = Vec::new();
    if let Some(entries) = value.get("bin").and_then(toml::Value::as_array) {
        for entry in entries {
            let Some(bin_name) = entry.get("name").and_then(toml::Value::as_str) else {
                return Err(config_error(
                    "Cargo.toml has a [[bin]] entry without a name",
                ));
            };
            bins.push(validate_binary_name(bin_name)?);
            if let Some(path) = entry.get("path").and_then(toml::Value::as_str) {
                claimed_paths.push(normalize_join(root, path));
            }
        }
    }
    let autobins = package
        .get("autobins")
        .and_then(toml::Value::as_bool)
        .unwrap_or(true);
    if autobins {
        bins.extend(discover_auto_bins(root, name, &claimed_paths));
    }
    bins.sort();
    bins.dedup();
    Ok(CargoPackage {
        name: name.to_string(),
        version,
        license,
        default_run,
        bins,
    })
}

/// Normalizes a path lexically (resolving `.` and `..` without touching
/// the filesystem), so an explicit `[[bin]] path` can be compared with an
/// auto-discovered path.
fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Joins `root` with `raw` and normalizes the result.
fn normalize_join(root: &Path, raw: &str) -> PathBuf {
    let path = Path::new(raw);
    normalize_path(&if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    })
}

fn discover_auto_bins(root: &Path, package_name: &str, claimed_paths: &[PathBuf]) -> Vec<String> {
    let mut bins = Vec::new();
    if root.join("src/main.rs").is_file()
        && !claimed_paths.contains(&normalize_join(root, "src/main.rs"))
    {
        bins.push(package_name.to_string());
    }
    let bin_dir = root.join("src/bin");
    let Ok(entries) = std::fs::read_dir(&bin_dir) else {
        return bins;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            if claimed_paths.contains(&normalize_path(&path)) {
                continue;
            }
            if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
                bins.push(stem.to_string());
            }
        } else if path.is_dir() && path.join("main.rs").is_file() {
            if claimed_paths.contains(&normalize_path(&path.join("main.rs"))) {
                continue;
            }
            if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
                bins.push(name.to_string());
            }
        }
    }
    bins
}

fn workspace_package_field(root: &Path, field: &str) -> Option<String> {
    let start = crate::paths::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    for directory in start.ancestors() {
        let manifest = directory.join("Cargo.toml");
        let Ok(text) = std::fs::read_to_string(&manifest) else {
            continue;
        };
        let Ok(value) = toml::from_str::<toml::Value>(&text) else {
            continue;
        };
        let Some(package) = value
            .get("workspace")
            .and_then(|workspace| workspace.get("package"))
        else {
            continue;
        };
        if let Some(found) = package.get(field).and_then(toml::Value::as_str) {
            return Some(found.to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_project(rui_toml: &str, cargo_toml: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "cargo-rui-bundle-config-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("temp dir");
        std::fs::write(path.join("rui.toml"), rui_toml).expect("rui.toml");
        std::fs::write(path.join("Cargo.toml"), cargo_toml).expect("Cargo.toml");
        path
    }

    fn base_rui() -> String {
        "[project]\nname = \"hello\"\n\n[bundle]\nname = \"Hello\"\nidentifier = \"dev.rustui.hello\"\n".to_string()
    }

    fn base_cargo() -> &'static str {
        "[package]\nname = \"hello\"\nversion = \"0.4.0\"\n"
    }

    fn png_header(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend_from_slice(&[0, 0, 0, 13]);
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
        bytes
    }

    #[test]
    fn loads_defaults_and_workspace_version() {
        let root = temp_project(&base_rui(), base_cargo());
        let loaded = load_config(&root).expect("valid config");
        assert_eq!(loaded.meta.name, "Hello");
        assert_eq!(loaded.meta.version, "0.4.0");
        assert_eq!(loaded.meta.category, "Utility");
        assert_eq!(loaded.meta.description, "hello");
        assert_eq!(loaded.meta.license, "LicenseRef-proprietary");
        assert_eq!(loaded.meta.binary, "hello");
        assert_eq!(loaded.binary.configured, None);
        assert!(loaded.icons.is_empty());
        std::fs::remove_dir_all(root).expect("cleanup");

        let workspace = temp_project(
            &base_rui(),
            "[package]\nname = \"hello\"\nversion.workspace = true\n",
        );
        let nested = workspace.join("apps/hello");
        std::fs::create_dir_all(&nested).expect("nested");
        std::fs::write(
            workspace.join("Cargo.toml"),
            "[workspace]\nmembers = [\"apps/hello\"]\n\n[workspace.package]\nversion = \"0.9.1\"\nlicense = \"MIT OR Apache-2.0\"\n",
        )
        .expect("root manifest");
        std::fs::write(nested.join("rui.toml"), base_rui()).expect("nested rui");
        std::fs::write(
            nested.join("Cargo.toml"),
            "[package]\nname = \"hello\"\nversion.workspace = true\nlicense.workspace = true\n",
        )
        .expect("nested cargo");
        let loaded = load_config(&nested).expect("workspace config");
        assert_eq!(loaded.meta.version, "0.9.1");
        assert_eq!(loaded.meta.license, "MIT OR Apache-2.0");
        std::fs::remove_dir_all(workspace).expect("cleanup");
    }

    #[test]
    fn rejects_missing_bundle_and_unknown_fields() {
        let root = temp_project("[project]\nname = \"x\"\n", base_cargo());
        let error = load_config(&root).err().expect("missing bundle");
        assert_eq!(error.code, codes::BUNDLE_CONFIG);
        assert!(error.message.contains("[bundle]"));
        std::fs::remove_dir_all(&root).expect("cleanup");

        let root = temp_project(&format!("{}extra = 1\n", base_rui()), base_cargo());
        let error = load_config(&root).err().expect("unknown field");
        assert_eq!(error.code, codes::BUNDLE_CONFIG);
        std::fs::remove_dir_all(&root).expect("cleanup");
    }

    #[test]
    fn rejects_hostile_names_and_identifiers() {
        for name in [
            "../evil",
            "a/b",
            "a\\b",
            "evil\nname",
            "..",
            ".",
            ".hidden",
            "a:b",
            "a<b>",
            "",
            " trailing",
        ] {
            let root = temp_project(
                &format!(
                    "[bundle]\nname = {:?}\nidentifier = \"dev.rustui.hello\"\n",
                    name
                ),
                base_cargo(),
            );
            let error = load_config(&root).err().expect("unsafe name");
            assert_eq!(error.code, codes::BUNDLE_CONFIG, "name {name:?}");
            std::fs::remove_dir_all(root).expect("cleanup");
        }
        for identifier in [
            "",
            "nodot",
            "dev..hello",
            "dev.hello/evil",
            "dev.9hello",
            "-dev.hello",
            "dev.hello\n",
            "dev.h\"ello",
        ] {
            let root = temp_project(
                &format!(
                    "[bundle]\nname = \"Hello\"\nidentifier = {:?}\n",
                    identifier
                ),
                base_cargo(),
            );
            let error = load_config(&root).err().expect("unsafe identifier");
            assert_eq!(
                error.code,
                codes::BUNDLE_CONFIG,
                "identifier {identifier:?}"
            );
            std::fs::remove_dir_all(&root).expect("cleanup");
        }
    }

    #[test]
    fn rejects_bad_versions_icons_and_associations() {
        for version in [
            "",
            "1",
            "1.2",
            "1.2.x",
            "1.2.3-beta",
            "256.0.0",
            "1.0.65536",
            "01.2.3",
            "0.0.0",
        ] {
            let root = temp_project(
                &format!(
                    "[bundle]\nname = \"Hello\"\nidentifier = \"dev.rustui.hello\"\nversion = {:?}\n",
                    version
                ),
                base_cargo(),
            );
            let error = load_config(&root).err().expect("bad version");
            assert_eq!(error.code, codes::BUNDLE_CONFIG, "version {version:?}");
            std::fs::remove_dir_all(root).expect("cleanup");
        }

        let root = temp_project(
            &format!("{}icon = \"../outside.png\"\n", base_rui()),
            base_cargo(),
        );
        let error = load_config(&root).err().expect("icon escape");
        assert_eq!(error.code, codes::PATH_ESCAPE);
        std::fs::remove_dir_all(&root).expect("cleanup");

        let root = temp_project(&base_rui(), base_cargo());
        std::fs::write(root.join("icon.txt"), "x").expect("icon");
        std::fs::write(
            root.join("rui.toml"),
            format!("{}icon = \"icon.txt\"\n", base_rui()),
        )
        .expect("rui");
        let error = load_config(&root).err().expect("bad icon ext");
        assert_eq!(error.code, codes::BUNDLE_CONFIG);
        std::fs::remove_dir_all(&root).expect("cleanup");

        let root = temp_project(&base_rui(), base_cargo());
        std::fs::write(root.join("icon.png"), "not a png").expect("icon");
        std::fs::write(
            root.join("rui.toml"),
            format!("{}icon = \"icon.png\"\n", base_rui()),
        )
        .expect("rui");
        let error = load_config(&root).err().expect("invalid png");
        assert_eq!(error.code, codes::BUNDLE_CONFIG);
        std::fs::write(root.join("icon.png"), png_header(64, 32)).expect("icon");
        let error = load_config(&root).err().expect("non-square png");
        assert_eq!(error.code, codes::BUNDLE_CONFIG);
        assert!(error.message.contains("square"), "{}", error.message);
        std::fs::remove_dir_all(&root).expect("cleanup");

        let root = temp_project(
            &format!(
                "{}[[bundle.file_associations]]\nextensions = [\"rui\", \"../x\"]\n",
                base_rui()
            ),
            base_cargo(),
        );
        let error = load_config(&root).err().expect("bad extension");
        assert_eq!(error.code, codes::BUNDLE_CONFIG);
        std::fs::remove_dir_all(&root).expect("cleanup");

        let root = temp_project(
            &format!(
                "{}[[bundle.file_associations]]\nextensions = [\"rui\"]\nmime = \"not a mime\"\n",
                base_rui()
            ),
            base_cargo(),
        );
        let error = load_config(&root).err().expect("bad mime");
        assert_eq!(error.code, codes::BUNDLE_CONFIG);
        std::fs::remove_dir_all(&root).expect("cleanup");
    }

    #[test]
    fn accepts_metadata_with_special_characters_for_escaping() {
        let rui = format!(
            "{}copyright = \"Copyright \u{00a9} 2026 A & B\"\npublisher = \"A & B <devs>\"\ndescription = \"Say hi & go\"\nhomepage = \"https://example.com/?a=1&b=2\"\ncategory = \"Development\"\nlicense = \"MIT OR Apache-2.0\"\nicon = \"icon.png\"\n[[bundle.file_associations]]\nextensions = [\"rui\", \"ruix\"]\nmime = \"application/x-rust-ui\"\ndescription = \"Rust UI document\"\n",
            base_rui()
        );
        let root = temp_project(&rui, base_cargo());
        std::fs::write(root.join("icon.png"), png_header(128, 128)).expect("icon");
        let loaded = load_config(&root).expect("valid metadata");
        assert_eq!(loaded.meta.publisher.as_deref(), Some("A & B <devs>"));
        assert_eq!(loaded.icons.len(), 1);
        assert_eq!(
            loaded.icons[0].format,
            IconFormat::Png {
                width: 128,
                height: 128
            }
        );
        assert_eq!(loaded.icons[0].path, root.join("icon.png"));
        assert_eq!(loaded.meta.associations.len(), 1);
        assert_eq!(loaded.meta.associations[0].extensions, vec!["rui", "ruix"]);
        std::fs::remove_dir_all(&root).expect("cleanup");
    }

    #[test]
    fn accepts_icon_as_string_or_list_and_rejects_bad_lists() {
        let root = temp_project(
            &format!(
                "{}icon = [\"icon.icns\", \"icon.png\", \"icon.ico\"]\n",
                base_rui()
            ),
            base_cargo(),
        );
        std::fs::write(root.join("icon.icns"), b"icns").expect("icns");
        std::fs::write(root.join("icon.png"), png_header(64, 64)).expect("png");
        std::fs::write(root.join("icon.ico"), b"ico").expect("ico");
        let loaded = load_config(&root).expect("icon list");
        assert_eq!(loaded.icons.len(), 3);
        assert_eq!(loaded.icons[0].format, IconFormat::Icns);
        assert_eq!(
            loaded.icons[1].format.hicolor_dir().as_deref(),
            Some("64x64")
        );
        assert_eq!(loaded.icons[2].format, IconFormat::Ico);
        std::fs::remove_dir_all(&root).expect("cleanup");

        for value in ["icon = []", "icon = [\"icon.png\", \"icon.png\"]"] {
            let root = temp_project(&format!("{}{value}\n", base_rui()), base_cargo());
            std::fs::write(root.join("icon.png"), png_header(64, 64)).expect("png");
            let error = load_config(&root).err().expect("bad icon list");
            assert_eq!(error.code, codes::BUNDLE_CONFIG);
            std::fs::remove_dir_all(&root).expect("cleanup");
        }
    }

    #[test]
    fn selects_binary_by_option_default_run_or_single_target() {
        let single = BinaryConfig {
            configured: None,
            default_run: None,
            bins: vec!["hello".to_string()],
        };
        assert_eq!(select_binary(None, &single).expect("single"), "hello");

        let multiple = BinaryConfig {
            configured: None,
            default_run: None,
            bins: vec!["first".to_string(), "second".to_string()],
        };
        let error = select_binary(None, &multiple).expect_err("ambiguous");
        assert_eq!(error.code, codes::BUNDLE_CONFIG);
        assert!(error.message.contains("first, second"), "{}", error.message);
        assert!(error.message.contains("--bin"), "{}", error.message);

        let with_default = BinaryConfig {
            configured: None,
            default_run: Some("second".to_string()),
            bins: vec!["first".to_string(), "second".to_string()],
        };
        assert_eq!(
            select_binary(None, &with_default).expect("default-run"),
            "second"
        );

        let configured = BinaryConfig {
            configured: Some("first".to_string()),
            default_run: Some("second".to_string()),
            bins: vec!["first".to_string(), "second".to_string()],
        };
        assert_eq!(
            select_binary(None, &configured).expect("configured"),
            "first"
        );
        assert_eq!(
            select_binary(Some("second"), &configured).expect("cli overrides"),
            "second"
        );

        let error = select_binary(Some("missing"), &multiple).expect_err("unknown bin");
        assert_eq!(error.code, codes::BUNDLE_CONFIG);
        assert!(error.message.contains("first, second"), "{}", error.message);

        let empty = BinaryConfig {
            configured: None,
            default_run: None,
            bins: Vec::new(),
        };
        let error = select_binary(None, &empty).expect_err("no bin");
        assert_eq!(error.code, codes::BUNDLE_CONFIG);
    }

    #[test]
    fn explicit_bin_paths_are_not_auto_discovered_again() {
        // A [[bin]] with its own name and path src/main.rs must not be
        // counted twice (once explicit, once auto-discovered).
        let cargo = "[package]\nname = \"hello\"\nversion = \"0.4.0\"\n\n[[bin]]\nname = \"tool\"\npath = \"src/main.rs\"\n";
        let root = temp_project(&base_rui(), cargo);
        std::fs::create_dir_all(root.join("src")).expect("src dir");
        std::fs::write(root.join("src/main.rs"), "fn main() {}\n").expect("main");
        let loaded = load_config(&root).expect("valid bins");
        assert_eq!(loaded.binary.bins, vec!["tool".to_string()]);
        std::fs::remove_dir_all(&root).expect("cleanup");

        // The same with a path that needs normalization.
        let cargo = "[package]\nname = \"hello\"\nversion = \"0.4.0\"\n\n[[bin]]\nname = \"tool\"\npath = \"./src/../src/main.rs\"\n";
        let root = temp_project(&base_rui(), cargo);
        std::fs::create_dir_all(root.join("src")).expect("src dir");
        std::fs::write(root.join("src/main.rs"), "fn main() {}\n").expect("main");
        let loaded = load_config(&root).expect("valid bins");
        assert_eq!(loaded.binary.bins, vec!["tool".to_string()]);
        std::fs::remove_dir_all(&root).expect("cleanup");

        // src/bin/*.rs claimed by an explicit [[bin]] path is skipped,
        // unclaimed files are still discovered.
        let cargo = "[package]\nname = \"hello\"\nversion = \"0.4.0\"\n\n[[bin]]\nname = \"tool\"\npath = \"src/bin/tool.rs\"\n";
        let root = temp_project(&base_rui(), cargo);
        std::fs::create_dir_all(root.join("src/bin")).expect("bin dir");
        std::fs::write(root.join("src/bin/tool.rs"), "fn main() {}\n").expect("tool");
        std::fs::write(root.join("src/bin/other.rs"), "fn main() {}\n").expect("other");
        let loaded = load_config(&root).expect("valid bins");
        assert_eq!(
            loaded.binary.bins,
            vec!["other".to_string(), "tool".to_string()]
        );
        std::fs::remove_dir_all(&root).expect("cleanup");

        // A src/bin/<name>/main.rs directory claimed by an explicit path.
        let cargo = "[package]\nname = \"hello\"\nversion = \"0.4.0\"\n\n[[bin]]\nname = \"tool\"\npath = \"src/bin/extra/main.rs\"\n";
        let root = temp_project(&base_rui(), cargo);
        std::fs::create_dir_all(root.join("src/bin/extra")).expect("bin dir");
        std::fs::write(root.join("src/bin/extra/main.rs"), "fn main() {}\n").expect("extra");
        let loaded = load_config(&root).expect("valid bins");
        assert_eq!(loaded.binary.bins, vec!["tool".to_string()]);
        std::fs::remove_dir_all(&root).expect("cleanup");
    }

    #[test]
    fn autobins_false_disables_auto_discovery() {
        let cargo = "[package]\nname = \"hello\"\nversion = \"0.4.0\"\nautobins = false\n";
        let root = temp_project(&base_rui(), cargo);
        std::fs::create_dir_all(root.join("src/bin")).expect("bin dir");
        std::fs::write(root.join("src/main.rs"), "fn main() {}\n").expect("main");
        std::fs::write(root.join("src/bin/tool.rs"), "fn main() {}\n").expect("tool");
        let loaded = load_config(&root).expect("valid config");
        assert!(loaded.binary.bins.is_empty());
        std::fs::remove_dir_all(&root).expect("cleanup");
    }

    #[test]
    fn reads_binary_targets_default_run_and_autobins() {
        let cargo = "[package]\nname = \"hello\"\nversion = \"0.4.0\"\ndefault-run = \"second\"\n\n[[bin]]\nname = \"first\"\npath = \"src/first.rs\"\n\n[[bin]]\nname = \"second\"\npath = \"src/second.rs\"\n";
        let root = temp_project(&base_rui(), cargo);
        let loaded = load_config(&root).expect("valid bins");
        assert_eq!(
            loaded.binary.bins,
            vec!["first".to_string(), "second".to_string()]
        );
        assert_eq!(loaded.binary.default_run.as_deref(), Some("second"));
        std::fs::remove_dir_all(&root).expect("cleanup");

        let root = temp_project(&base_rui(), base_cargo());
        std::fs::create_dir_all(root.join("src/bin")).expect("bin dir");
        std::fs::write(root.join("src/main.rs"), "fn main() {}\n").expect("main");
        std::fs::write(root.join("src/bin/tool.rs"), "fn main() {}\n").expect("tool");
        std::fs::create_dir_all(root.join("src/bin/extra")).expect("extra dir");
        std::fs::write(root.join("src/bin/extra/main.rs"), "fn main() {}\n").expect("extra");
        let loaded = load_config(&root).expect("autobins");
        assert_eq!(
            loaded.binary.bins,
            vec!["extra".to_string(), "hello".to_string(), "tool".to_string()]
        );
        std::fs::remove_dir_all(&root).expect("cleanup");
    }
}
