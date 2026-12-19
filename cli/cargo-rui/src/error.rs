//! Error type and stable RUI error codes for the CLI.

use std::fmt;

/// Error codes assigned to `cargo-rui` (range RUI0001–RUI0999).
pub(crate) mod codes {
    /// `rui.toml` is missing or unreadable; run `cargo rui init` first.
    pub(crate) const NOT_INITIALIZED: &str = "RUI0001";
    /// `cargo rui init` refuses to overwrite an existing `rui.toml`.
    pub(crate) const ALREADY_INITIALIZED: &str = "RUI0002";
    /// A component name was not found in the registry.
    pub(crate) const UNKNOWN_COMPONENT: &str = "RUI0003";
    /// Fetching a registry over the network failed.
    pub(crate) const FETCH_FAILED: &str = "RUI0004";
    /// A registry item violates the registry-item schema.
    pub(crate) const INVALID_ITEM: &str = "RUI0005";
    /// A registry `index.json` is malformed.
    pub(crate) const INVALID_INDEX: &str = "RUI0006";
    /// A target file exists with different content; overriding needs `--force`.
    pub(crate) const REFUSING_OVERWRITE: &str = "RUI0007";
    /// `diff`/`update` naming a component that `cargo rui add` never installed.
    pub(crate) const NOT_MANAGED: &str = "RUI0008";
    /// A registry URL uses a scheme or host that is not allowed.
    pub(crate) const INSECURE_URL: &str = "RUI0009";
    /// Registry content exceeded the size limit.
    pub(crate) const TOO_LARGE: &str = "RUI0010";
    /// A token value in a registry item is not a valid color.
    pub(crate) const INVALID_TOKEN: &str = "RUI0011";
    /// `registry_dependencies` contain a cycle.
    pub(crate) const DEPENDENCY_CYCLE: &str = "RUI0012";
    /// A registry requested a Cargo dependency outside the rui family or a
    /// facade feature outside the allowed list.
    pub(crate) const DEPENDENCY_REFUSED: &str = "RUI0013";
    /// `@namespace/name` without a matching `[registries]` entry in `rui.toml`.
    pub(crate) const UNKNOWN_NAMESPACE: &str = "RUI0014";
    /// A file recorded in `.rui/lock.json` no longer exists in the project.
    pub(crate) const LOCKED_FILE_MISSING: &str = "RUI0015";
    /// A project or registry file could not be read or written.
    pub(crate) const IO_FAILED: &str = "RUI0016";
    /// A CSS theme could not be imported.
    pub(crate) const THEME_IMPORT_FAILED: &str = "RUI0018";
    /// A `registry_dependencies` entry is not allowed from this source.
    pub(crate) const INVALID_DEPENDENCY: &str = "RUI0019";
    /// Too many or too deeply nested registry items were resolved.
    pub(crate) const DEPENDENCY_LIMIT: &str = "RUI0020";
    /// Two sources provide the same item name, or two items share a target.
    pub(crate) const NAME_CONFLICT: &str = "RUI0021";
    /// A project TOML file is invalid, or an edit would corrupt it.
    pub(crate) const INVALID_TOML: &str = "RUI0022";
    /// `update` refuses a file that still contains conflict markers.
    pub(crate) const UNRESOLVED_CONFLICT: &str = "RUI0023";
    /// A story or component name was unknown or ambiguous.
    pub(crate) const STORY_SELECTION: &str = "RUI0024";
    /// The generated story runner could not be prepared or built.
    pub(crate) const STORY_BUILD_FAILED: &str = "RUI0025";
    /// The story runner failed to run or produced invalid output.
    pub(crate) const STORY_RUN_FAILED: &str = "RUI0026";
    /// No GPU adapter was available or headless rendering failed.
    pub(crate) const STORY_GPU_UNAVAILABLE: &str = "RUI0027";
    /// A story panicked while being rendered.
    pub(crate) const STORY_PANICKED: &str = "RUI0028";
    /// Render options are invalid or the scaled image exceeds the size limit.
    pub(crate) const STORY_INVALID_OPTIONS: &str = "RUI0029";
    /// A story did not finish within its time limit.
    pub(crate) const STORY_TIMEOUT: &str = "RUI0030";
    /// A story terminated the runner process or exited before finishing.
    pub(crate) const STORY_ABORTED: &str = "RUI0031";
    /// A target path would leave the project directory.
    pub(crate) const PATH_ESCAPE: &str = "RUI0042";
    /// `cargo rui update` wrote merge conflict markers into a file.
    pub(crate) const MERGE_CONFLICT: &str = "RUI0043";
    /// The [bundle] configuration in rui.toml is missing or invalid.
    pub(crate) const BUNDLE_CONFIG: &str = "RUI0044";
    /// A required external packaging tool was not found on PATH.
    pub(crate) const BUNDLE_TOOL_MISSING: &str = "RUI0045";
    /// The release build or an external packaging tool failed.
    pub(crate) const BUNDLE_FAILED: &str = "RUI0046";
    /// A requested bundle target cannot be built on this host.
    pub(crate) const BUNDLE_HOST_UNSUPPORTED: &str = "RUI0047";
    /// A build failed because the network was unreachable while fetching
    /// dependencies (git, registry, or crates.io index).
    pub(crate) const NETWORK_UNAVAILABLE: &str = "RUI0048";
    /// The Rust target required for a bundle build is not installed.
    pub(crate) const BUNDLE_TARGET_MISSING: &str = "RUI0049";
    /// The linker required for a bundle target was not found on PATH.
    pub(crate) const BUNDLE_LINKER_MISSING: &str = "RUI0050";
    /// The Cargo project of the current package could not be resolved.
    pub(crate) const DEV_PROJECT_INVALID: &str = "RUI0032";
    /// No binary target, or several binaries without `--bin`.
    pub(crate) const DEV_NO_BINARY: &str = "RUI0033";
    /// The `rui` dependency is missing or renamed, so the `hot-reload`
    /// feature cannot be forwarded.
    pub(crate) const DEV_FEATURE_MISSING: &str = "RUI0034";
    /// The dev build of the application failed.
    pub(crate) const DEV_BUILD_FAILED: &str = "RUI0035";
    /// The application process could not be started or exited with an error.
    pub(crate) const DEV_APP_FAILED: &str = "RUI0036";
}

/// An error with a stable RUI code and a human-readable message.
///
/// The code is machine-readable and explained by `cargo rui explain <CODE>`;
/// the message names the remedy, following the project rule that errors
/// point at their solution.
///
/// # Example
///
/// ```
/// use cargo_rui::Error;
///
/// let error = Error::new("RUI0003", "unknown component `nope`");
/// assert_eq!(error.code, "RUI0003");
/// assert!(error.to_string().contains("RUI0003"));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    /// Stable error code, for example `RUI0003`.
    pub code: String,
    /// Human-readable explanation that names the remedy.
    pub message: String,
}

impl Error {
    /// Creates an error from a code and a message.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::Error;
    ///
    /// let error = Error::new("RUI0009", "only https URLs are allowed");
    /// assert_eq!(error.code, "RUI0009");
    /// ```
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for Error {
    /// Formats the error as `<CODE>: <message>`.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::Error;
    ///
    /// let error = Error::new("RUI0001", "run cargo rui init");
    /// assert_eq!(error.to_string(), "RUI0001: run cargo rui init");
    /// ```
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for Error {}
