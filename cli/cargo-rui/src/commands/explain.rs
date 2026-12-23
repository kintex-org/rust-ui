//! `cargo rui explain <RUIxxxx>` — explains an error code with an example.

use rui_style::{
    RUI1001_UNKNOWN_CLASS, RUI1002_UNKNOWN_TOKEN, RUI1003_UNKNOWN_VARIANT, RUI1004_INVALID_VALUE,
    RUI1005_EMPTY_CLASS,
};

use crate::CommandOutput;
use crate::error::{Error, codes};
use crate::json::Json;

use super::{output, result_json};

struct Explanation {
    title: &'static str,
    description: &'static str,
    example: &'static str,
}

/// Every explained code with its explanation. A unit test compares this
/// table with `docs/content/5.reference/error-codes.md` in both directions so the two cannot
/// drift apart.
const EXPLANATIONS: &[(&str, Explanation)] = &[
    (
        codes::NOT_INITIALIZED,
        Explanation {
            title: "project not initialized",
            description: "The command needs a rust-ui project, but rui.toml is missing or unreadable in the project root.",
            example: "run `cargo rui init` in the project root, then retry the command",
        },
    ),
    (
        codes::ALREADY_INITIALIZED,
        Explanation {
            title: "project already initialized",
            description: "`cargo rui init` refuses to overwrite an existing rui.toml so local changes are never lost silently.",
            example: "edit rui.toml by hand, or pass --force to replace it",
        },
    ),
    (
        codes::UNKNOWN_COMPONENT,
        Explanation {
            title: "unknown component",
            description: "The component name is not listed in the registry index that was searched.",
            example: "`cargo rui add buttn` → run `cargo rui search buttn` to find the correct name",
        },
    ),
    (
        codes::FETCH_FAILED,
        Explanation {
            title: "registry fetch failed",
            description: "Loading a registry over the network failed: curl is missing, the host is unreachable, or the server returned an error.",
            example: "check the URL with `curl -I <url>`, or use a local path registry instead",
        },
    ),
    (
        codes::INVALID_ITEM,
        Explanation {
            title: "invalid registry item",
            description: "A registry-item.json violates the schema: missing name/type/files, a bad type, an escaping file path, or a URL item without inline content.",
            example: "validate the item against registry/registry-item.schema.json",
        },
    ),
    (
        codes::INVALID_INDEX,
        Explanation {
            title: "invalid registry index",
            description: "A registry index.json is malformed: not JSON, missing `\"schema\": 1`, or an entry without name/item.",
            example: "run `cargo rui registry build <dir>` to regenerate a valid index",
        },
    ),
    (
        codes::REFUSING_OVERWRITE,
        Explanation {
            title: "refusing to overwrite",
            description: "A target file or bundle output already exists. cargo-rui never overwrites local work without an explicit choice; bundle also refuses a non-empty output directory without its .cargo-rui-bundle marker, even with --force.",
            example: "run `cargo rui update <name>` to merge, `cargo rui add <name> --force` to replace, or use a new bundle --out directory",
        },
    ),
    (
        codes::NOT_MANAGED,
        Explanation {
            title: "component not managed",
            description: "diff/update naming a component that `cargo rui add` never installed; there is no lock entry and no stored original to compare against.",
            example: "run `cargo rui add <name>` first, then `cargo rui diff <name>`",
        },
    ),
    (
        codes::INSECURE_URL,
        Explanation {
            title: "insecure registry URL",
            description: "Registry URLs must use https; plain http is only allowed on loopback hosts (localhost, 127.0.0.1, ::1) so local registries work without TLS.",
            example: "`http://example.com/registry.json` → use `https://example.com/registry.json`",
        },
    ),
    (
        codes::TOO_LARGE,
        Explanation {
            title: "registry content too large",
            description: "A registry document or file exceeded the size limit, which protects the CLI from untrusted oversized input.",
            example: "split the item into smaller files; limits are documented in cli/cargo-rui/src/registry/mod.rs",
        },
    ),
    (
        codes::INVALID_TOKEN,
        Explanation {
            title: "invalid token",
            description: "A color token from a registry item (or theme import) has a name outside the bare-key charset (letters, digits, `-`, `_`) or a value that is not a valid color, or a dark token has no light value.",
            example: "`\"overlay\": \"half-transparent\"` → use `oklch(0 0 0 / 0.5)`, hex, rgb(), or hsl()",
        },
    ),
    (
        codes::DEPENDENCY_CYCLE,
        Explanation {
            title: "registry dependency cycle",
            description: "registry_dependencies form a cycle, so the items cannot be added in dependency order.",
            example: "a depends on b and b depends on a → remove one of the edges",
        },
    ),
    (
        codes::DEPENDENCY_REFUSED,
        Explanation {
            title: "crate dependency or facade feature refused",
            description: "A registry item requested a Cargo dependency outside the fixed list of rui workspace crates, or a facade feature outside the allowed list (icons, code, markdown). Because registry content is untrusted and the crates are unpublished, a `rui-*` prefix alone is not enough — only the known workspace crates are added automatically, and only the known facade features can be enabled.",
            example: "`rui-impostor@0.1` or `features: [\"teleport\"]` → use only the allowed items or edit Cargo.toml yourself after reviewing the component source",
        },
    ),
    (
        codes::UNKNOWN_NAMESPACE,
        Explanation {
            title: "registry namespace not configured",
            description: "A `@namespace/name` reference has no matching entry in the `[registries]` table of rui.toml.",
            example: "add `acme = \"https://registry.example.com/index.json\"` under [registries] in rui.toml",
        },
    ),
    (
        codes::LOCKED_FILE_MISSING,
        Explanation {
            title: "locked file missing",
            description: "A file recorded in .rui/lock.json no longer exists in the project, so diff/update cannot read the local side of the merge.",
            example: "restore the file, or run `cargo rui add <name> --force` to copy it again",
        },
    ),
    (
        codes::IO_FAILED,
        Explanation {
            title: "file operation failed",
            description: "Reading or writing a project or registry file failed at the filesystem level.",
            example: "check permissions and disk space; the message names the file",
        },
    ),
    (
        codes::THEME_IMPORT_FAILED,
        Explanation {
            title: "theme import failed",
            description: "The CSS file could not be parsed as a theme: structural CSS errors abort the import, while unusable entries only produce warnings.",
            example: "fix the unclosed block or invalid declaration the message names, then retry",
        },
    ),
    (
        codes::INVALID_DEPENDENCY,
        Explanation {
            title: "registry dependency not allowed",
            description: "A `registry_dependencies` entry is not allowed from this source: an item loaded from a direct URL or path named a bare dependency name (which has no index to resolve against), or an item from a remote source — a direct URL or a `@namespace` whose location is a non-loopback http(s) URL — named a local path or a loopback address. Remote registry content must not make the CLI read local files or contact local services; references to other user-configured `@namespace`s stay allowed.",
            example: "use fully qualified references (`@namespace/name`, `https://…`, project-relative paths) in registry_dependencies",
        },
    ),
    (
        codes::DEPENDENCY_LIMIT,
        Explanation {
            title: "registry dependency limit exceeded",
            description: "Resolving an item needed more than 64 distinct registry items or a dependency chain deeper than 16 levels. The limits stop a registry from keeping the CLI busy with an endless chain of new URLs.",
            example: "split the item into smaller items or flatten the dependency chain",
        },
    ),
    (
        codes::NAME_CONFLICT,
        Explanation {
            title: "item name or target conflict",
            description: "Two sources provide the same item name (in one run or against the lock file), or two items target the same file. The lock file and `.rui/original/` are keyed by item name, so cargo-rui refuses instead of silently mixing sources.",
            example: "`button` from `@acme` and from the embedded registry → keep one source per item name",
        },
    ),
    (
        codes::INVALID_TOML,
        Explanation {
            title: "invalid TOML edit",
            description: "A project file (theme.toml, Cargo.toml) is not valid TOML, a key cannot be written as a bare TOML key, or a planned edit would produce a document that differs from the original plus the planned key (for example an insertion point inside a multi-line string). Nothing is written in these cases.",
            example: "fix the TOML by hand, then retry the command",
        },
    ),
    (
        codes::UNRESOLVED_CONFLICT,
        Explanation {
            title: "unresolved conflict markers",
            description: "`cargo rui update` refuses a file that still contains `<<<<<<<` / `=======` / `>>>>>>>` conflict markers from an earlier run, before merging or reporting it as up-to-date.",
            example: "resolve the markers in the named file, then run `cargo rui update` again",
        },
    ),
    (
        codes::STORY_SELECTION,
        Explanation {
            title: "story or component selection",
            description: "The requested component or story name is unknown, matches more than one registered #[story], or is not a valid component file stem. Component names are matched against <[ui] dir>/<component>.rs first, then against source path suffixes and unique file stems.",
            example: "`cargo rui screenshot buton` → did you mean `button`? Run `cargo rui screenshot --list` to see every story",
        },
    ),
    (
        codes::STORY_BUILD_FAILED,
        Explanation {
            title: "story runner build failed",
            description: "cargo-rui generates a small Cargo package under <target_directory>/rui-runner/<project-folder> that depends on the project's library crate and the rui facade. Reading Cargo.toml, resolving the rui dependency (including git, registry, package, features, default-features and workspace inheritance), writing the generated files, or the cargo build itself failed.",
            example: "the project needs src/lib.rs or [lib], a [dependencies] rui entry, and a working cargo build",
        },
    ),
    (
        codes::STORY_RUN_FAILED,
        Explanation {
            title: "story runner failed",
            description: "The generated story runner could not be started, exited unsuccessfully, or wrote a result document that does not match the runner protocol.",
            example: "fix the error printed by the runner, then retry `cargo rui screenshot --list`",
        },
    ),
    (
        codes::STORY_GPU_UNAVAILABLE,
        Explanation {
            title: "headless rendering unavailable",
            description: "No wgpu adapter was available for HeadlessApp. Stories are rendered through the same wgpu path as rui_test::HeadlessApp, which needs a GPU adapter even without a window.",
            example: "run on a machine with a wgpu adapter (Metal, Vulkan, DX12, or a software fallback), or use --list/--dry-run for discovery without rendering",
        },
    ),
    (
        codes::STORY_PANICKED,
        Explanation {
            title: "story panicked",
            description: "A #[story] function panicked while building its view or during headless rendering. The runner catches each story's panic separately, so the other stories in the same run still finish and keep their results.",
            example: "`cargo rui screenshot button --story boom` → fix the panic in the named story",
        },
    ),
    (
        codes::STORY_INVALID_OPTIONS,
        Explanation {
            title: "invalid render options",
            description: "The requested screenshot size or scale is invalid, or the resulting physical image (width * scale by height * scale, rounded up) exceeds the limit of 16384x16384 pixels. The product is checked before the story runner starts so an oversized render never allocates memory.",
            example: "`cargo rui screenshot --size 16384x16384 --scale 4` → 65536x65536 exceeds the limit; reduce --size or --scale",
        },
    ),
    (
        codes::STORY_TIMEOUT,
        Explanation {
            title: "story timed out",
            description: "A story did not finish rendering within the per-story time limit (60 seconds by default). The runner process is terminated for that story, the story is reported as failed, and the remaining stories continue in a fresh runner process. An infinite loop or blocking call in the story causes this.",
            example: "remove the infinite loop or blocking call from the story; set RUI_STORY_TIMEOUT_MS to adjust the limit",
        },
    ),
    (
        codes::STORY_ABORTED,
        Explanation {
            title: "story terminated the runner process",
            description: "A story exited, aborted, or overflowed the stack while rendering and thereby terminated the story runner process. Results already written are kept, the story that was active is reported as failed, and the remaining stories continue in a fresh runner process.",
            example: "`cargo rui screenshot --all` → fix the story that called std::process::exit/abort or overflowed the stack; other stories still render",
        },
    ),
    (
        codes::PATH_ESCAPE,
        Explanation {
            title: "target path leaves the project",
            description: "A registry item requested a target path that would write outside the allowed directory: an absolute path, a `..` component, a drive letter or backslash, or a symlink pointing outside the project or outside the configured component directory. Registry content is untrusted, so every target is checked against the real filesystem before anything is written.",
            example: "`\"target\": \"../outside.rs\"` or a `src/ui` symlink to `/etc` → rejected; use a relative path inside the component directory",
        },
    ),
    (
        codes::MERGE_CONFLICT,
        Explanation {
            title: "merge conflict",
            description: "`cargo rui update` found changes on both sides of a three-way merge (original, your file, new registry version) in the same region and wrote conflict markers into the file.",
            example: "resolve the `<<<<<<< local` / `>>>>>>> registry` markers by hand, then run `cargo rui update` again",
        },
    ),
    (
        codes::BUNDLE_CONFIG,
        Explanation {
            title: "invalid bundle configuration",
            description: "The [bundle] section in rui.toml is missing or invalid: name, identifier, version, binary, icon list, publisher, category, copyright, homepage, license or file associations failed strict validation. PNG icons must be square with a valid IHDR header; binary selection must be unambiguous (--bin, [bundle] binary, default-run or the only binary target); appimage requires a PNG or SVG icon. Names and identifiers may not contain path traversal or control characters and all metadata is escaped when written.",
            example: "[bundle]\nname = \"Hello\"\nidentifier = \"dev.example.hello\"\nicon = [\"icon.icns\", \"icon.png\", \"icon.ico\"]",
        },
    ),
    (
        codes::BUNDLE_TOOL_MISSING,
        Explanation {
            title: "bundle tool missing",
            description: "A platform tool needed for packaging (cargo, codesign, hdiutil, sips, xcrun, appimagetool, flatpak-builder, flatpak or wix) was not found on PATH. cargo rui bundle never downloads tools automatically.",
            example: "install appimagetool, flatpak-builder or flatpak with your package manager and put it on PATH, then retry",
        },
    ),
    (
        codes::BUNDLE_FAILED,
        Explanation {
            title: "bundle build failed",
            description: "The release build or an external packaging tool exited with an error, or an expected artifact was not produced. In text mode progress is streamed live to stderr; the error message includes the tail of both stdout and stderr (cargo executable resolution also uses the JSON build output).",
            example: "read the tool output at the end of the message, fix the cause, then run cargo rui bundle again",
        },
    ),
    (
        codes::BUNDLE_HOST_UNSUPPORTED,
        Explanation {
            title: "bundle target unsupported on this host",
            description: "macOS bundles (.app, DMG) can only be built on macOS, Linux bundles (AppImage, Flatpak including the .flatpak bundle) on Linux and MSI on Windows. A requested target for another host is reported as unsupported instead of being faked; use the matching operating system for that target.",
            example: "run cargo rui bundle --target msi on Windows",
        },
    ),
    (
        codes::NETWORK_UNAVAILABLE,
        Explanation {
            title: "network unavailable during build",
            description: "A build needed to fetch dependencies over the network (a git dependency, the crates.io index, or a configured registry) but the host was unreachable. This affects the screenshot story-runner build and the bundle release build. The message includes the tail of cargo's output naming the failing dependency.",
            example: "check the network/VPN/proxy, run with --offline when the cache is warm, or vendor the sources and configure [source] replacement in .cargo/config.toml",
        },
    ),
    (
        codes::BUNDLE_TARGET_MISSING,
        Explanation {
            title: "bundle target not installed",
            description: "The Rust target triple required for a bundle build (for example x86_64-pc-windows-msvc when cross-bundling for Windows) is not installed. cargo-rui checks `rustup target list --installed` before starting the build so the failure is reported early with a remedy instead of deep inside cargo's output.",
            example: "run `rustup target add x86_64-pc-windows-msvc`, then retry cargo rui bundle",
        },
    ),
    (
        codes::BUNDLE_LINKER_MISSING,
        Explanation {
            title: "bundle linker missing",
            description: "The linker required for the bundle target was not found on PATH. Windows MSVC targets need link.exe (Visual Studio Build Tools) or lld-link; Windows GNU targets need a mingw-w64 gcc. macOS and Linux host targets use the system linker and are not affected. The check runs before the build starts.",
            example: "install Visual Studio Build Tools (MSVC) or mingw-w64 (GNU) and ensure the linker is on PATH, then retry",
        },
    ),
    (
        codes::DEV_PROJECT_INVALID,
        Explanation {
            title: "dev project cannot be resolved",
            description: "cargo rui dev could not determine the current package: Cargo.toml is missing in the project root, cargo metadata failed, or the directory is a workspace root without its own package.",
            example: "run cargo rui dev inside the package directory that contains the application's Cargo.toml",
        },
    ),
    (
        codes::DEV_NO_BINARY,
        Explanation {
            title: "no unique binary target",
            description: "The package has no binary target, or several binaries and no --bin choice. cargo rui dev runs exactly one application binary.",
            example: "run cargo rui dev --bin <name> with one of the listed binary targets",
        },
    ),
    (
        codes::DEV_FEATURE_MISSING,
        Explanation {
            title: "rui dependency missing or renamed",
            description: "cargo rui dev enables the hot-reload feature of the facade through cargo's package/feature syntax (--features rui/hot-reload), which requires a direct dependency named rui in the package's Cargo.toml. A renamed dependency (package = ...) or a missing entry breaks the forwarding.",
            example: "name the dependency rui, or add features = [\"hot-reload\"] to the rui dependency yourself",
        },
    ),
    (
        codes::DEV_BUILD_FAILED,
        Explanation {
            title: "dev build failed",
            description: "The cargo build that starts a dev session failed. The message includes the rendered compiler diagnostics and the tail of cargo's stderr; the session does not start without a successful build.",
            example: "read the diagnostics at the end of the message, fix the cause, then run cargo rui dev again",
        },
    ),
    (
        codes::DEV_APP_FAILED,
        Explanation {
            title: "dev app process failed",
            description: "The built application could not be started, or it exited with a non-zero status during the dev session. A clean exit (status 0, for example after closing the window) ends the session without this error.",
            example: "check the application output above the message, fix the panic or startup error, then run cargo rui dev again",
        },
    ),
    (
        RUI1001_UNKNOWN_CLASS,
        Explanation {
            title: "unknown class",
            description: "The class parser did not recognize a utility class. Check the spelling and the namespace against the theme.",
            example: "class=\"flx\" → did you mean \"flex\"?",
        },
    ),
    (
        RUI1002_UNKNOWN_TOKEN,
        Explanation {
            title: "unknown token",
            description: "The class references a theme token that is not defined in theme.toml.",
            example: "bg-brand is unknown until [color] brand = \"#...\" is added to theme.toml.",
        },
    ),
    (
        RUI1003_UNKNOWN_VARIANT,
        Explanation {
            title: "unknown variant",
            description: "The variant prefix is not supported. Supported variants include hover, focus, focus-visible, active, disabled, dark, group-hover, sm..2xl, motion-reduce, and data-[key=value].",
            example: "hovered:bg-primary → hover:bg-primary",
        },
    ),
    (
        RUI1004_INVALID_VALUE,
        Explanation {
            title: "invalid value",
            description: "The utility value does not match the expected syntax or range for this property.",
            example: "w-[abc] → w-[372px]",
        },
    ),
    (
        RUI1005_EMPTY_CLASS,
        Explanation {
            title: "empty class",
            description: "The class string or one of its tokens is empty. Remove the stray whitespace or pass a real class.",
            example: "class=\"  \" → class=\"flex\"",
        },
    ),
    (
        "RUI3001",
        Explanation {
            title: "view syntax error",
            description: "The view! macro could not parse the element, fragment, attribute, or child expression. Check closing tags, attribute values, and expression blocks.",
            example: "<div class=\"flex\"> without </div> → add the closing tag",
        },
    ),
    (
        "RUI3002",
        Explanation {
            title: "unknown event",
            description: "The on: attribute names an event that is not a variant of rui::events::Event. The suggestion names the nearest supported event.",
            example: "on:pres=handler → on:press=handler",
        },
    ),
    (
        "RUI3003",
        Explanation {
            title: "theme error",
            description: "The theme.toml in CARGO_MANIFEST_DIR could not be read or parsed, so class literals cannot be checked.",
            example: "[color] primary = \"not-a-color\" → use oklch(), rgb(), hsl(), or a hex color",
        },
    ),
    (
        "RUI3004",
        Explanation {
            title: "variants syntax error",
            description: "The variants! macro expected a style type with a base class list and/or named axes containing variant entries.",
            example: "ButtonStyle { base \"flex\" } → ButtonStyle { base: \"flex\" }",
        },
    ),
    (
        "RUI3005",
        Explanation {
            title: "component error",
            description: "#[component] can only be applied to a non-generic, non-async, non-unsafe, non-const function with simple identifier parameters. Calling build() without setting a required prop fails to compile with the missing prop name.",
            example: "#[component] struct Button → #[component] fn Button(label: String) -> impl View",
        },
    ),
    (
        "RUI3006",
        Explanation {
            title: "story or store error",
            description: "#[story] needs a zero-argument function; #[derive(Store)] needs a struct with named fields and only opaque or nested field options.",
            example: "#[derive(Store)] struct State(u32) → struct State { count: u32 }",
        },
    ),
    (
        "RUI3007",
        Explanation {
            title: "unknown role",
            description: "The role attribute of a view! element is a string literal that names no known accessibility role. Known literals become the explicit role; dynamic values are resolved at runtime and fall back to the implicit tag role.",
            example: "role=\"buton\" → role=\"button\"",
        },
    ),
    (
        "RUI8800",
        Explanation {
            title: "inspect set_class target has no source location",
            description: "The set_class tool changes classes through the hot-patch mechanism, which addresses nodes by their compiled source location. A node built without view! and without an explicit .source_location(...) cannot be re-classed live.",
            example: "build the target with view! or set .source_location(SourceLocation::new(...)) on the element",
        },
    ),
    (
        "RUI8801",
        Explanation {
            title: "inspect class patch rejected",
            description: "The new class text did not parse against the default theme, or no mounted node matched the patch address. The parser diagnostics are in the error message and are collected in the inspect log buffer as style warnings.",
            example: "set_class class \"flx\" -> use a valid utility class such as \"flex\"; read the diagnostic in the message",
        },
    ),
    (
        "RUI9001",
        Explanation {
            title: "inspect bind failed",
            description: "The inspect server could not bind its loopback TCP port on 127.0.0.1. The port may be in use or unavailable.",
            example: "InspectConfig::new(0, token) -> let the operating system choose a free port",
        },
    ),
    (
        "RUI9002",
        Explanation {
            title: "inspect unauthorized",
            description: "Every inspect HTTP request must present the per-session bearer token. Missing, duplicate or wrong credentials are rejected with 401 and the token is compared in constant time.",
            example: "Authorization: Bearer <token from generate_token()>",
        },
    ),
    (
        "RUI9003",
        Explanation {
            title: "inspect forbidden origin",
            description: "The Host header or optional Origin header does not match the bound 127.0.0.1 or localhost address, blocking DNS rebinding and cross-origin browser requests.",
            example: "Host: 127.0.0.1:9229 and Origin: http://127.0.0.1:9229",
        },
    ),
    (
        "RUI9004",
        Explanation {
            title: "inspect request too large",
            description: "The HTTP request headers or body exceed InspectLimits (max_header_bytes, max_body_bytes), or the header count limit was reached.",
            example: "reduce the JSON-RPC payload or raise InspectLimits for the test",
        },
    ),
    (
        "RUI9005",
        Explanation {
            title: "inspect read timeout",
            description: "The client did not deliver a complete HTTP request within the configured read_timeout_ms.",
            example: "send the full request headers and body in one connection before the deadline",
        },
    ),
    (
        "RUI9006",
        Explanation {
            title: "inspect connection limit",
            description: "The number of concurrent inspect connections reached max_connections; additional connections receive 503 Service Unavailable.",
            example: "close idle connections or raise InspectLimits::max_connections",
        },
    ),
    (
        "RUI9007",
        Explanation {
            title: "inspect protocol error",
            description: "The HTTP framing or JSON-RPC framing was invalid: malformed request line or headers, unsupported method or path, or an invalid JSON-RPC message.",
            example: "POST /mcp with HTTP/1.1 and a single JSON-RPC 2.0 object",
        },
    ),
    (
        "RUI9008",
        Explanation {
            title: "inspect backend timeout",
            description: "The UI thread did not answer a backend request within request_timeout_ms, or the request channel was closed because the server is shutting down.",
            example: "call InspectServer::poll from the UI event loop whenever the waker fires",
        },
    ),
    (
        "RUI9009",
        Explanation {
            title: "inspect backend error",
            description: "The InspectBackend implementation returned an error for a tool call; it is reported as an MCP tool result with isError true and this code.",
            example: "query test_id=save -> return an element or narrow the query",
        },
    ),
    (
        "RUI9010",
        Explanation {
            title: "inspect wait_for timeout",
            description: "The wait_for tool exceeded its timeout_ms argument while the backend kept returning WaitForOutcome::Pending.",
            example: "wait_for query { test_id: done } timeout_ms 5000",
        },
    ),
    (
        "RUI9011",
        Explanation {
            title: "inspect server disabled",
            description: "The transport code is compiled only with debug_assertions and the default server feature. Release builds compile a stub whose start method returns this error and link no socket code.",
            example: "run a debug build, or enable the server feature for debug builds only",
        },
    ),
    (
        "RUI9012",
        Explanation {
            title: "inspect invalid token",
            description: "InspectServer::start rejected an empty session token or one shorter than 16 bytes before binding any port.",
            example: "InspectConfig::new(0, generate_token())",
        },
    ),
];

fn lookup(code: &str) -> Option<&'static Explanation> {
    EXPLANATIONS
        .iter()
        .find(|(candidate, _)| *candidate == code)
        .map(|(_, explanation)| explanation)
}

fn code_range_owner(number: u32) -> Option<&'static str> {
    match number {
        0..=999 => Some("cargo-rui"),
        1000..=1999 => Some("rui-style"),
        2000..=2999 => Some("rui-core"),
        3000..=3999 => Some("rui-macros"),
        4000..=4999 => Some("rui-layout"),
        5000..=5999 => Some("rui-text"),
        6000..=6999 => Some("rui-render"),
        7000..=7999 => Some("rui-platform"),
        8000..=8799 => Some("rui-primitives"),
        8800..=8999 => Some("rui"),
        9000..=9499 => Some("rui-inspect"),
        9500..=9999 => Some("rui-test"),
        _ => None,
    }
}

/// Explains an error code like `rustc --explain`.
///
/// Known codes print title, description, and an example; unknown codes name
/// the crate that owns the number range (see `docs/content/5.reference/error-codes.md`).
///
/// # Example
///
/// ```
/// let output = cargo_rui::commands::explain("RUI0042").unwrap();
/// assert_eq!(output.exit_code, 0);
/// assert!(output.text.contains("target path leaves the project"));
/// assert!(cargo_rui::commands::explain("RUI9999").is_err());
/// ```
pub fn explain(code: &str) -> Result<CommandOutput, Error> {
    let code = code.to_ascii_uppercase();
    if let Some(explanation) = lookup(&code) {
        let text = format!(
            "{code} — {}\n\n{}\n\nExample:\n  {}\n",
            explanation.title, explanation.description, explanation.example
        );
        let json = result_json(
            "explain",
            vec![
                ("code".to_string(), Json::string(&code)),
                ("title".to_string(), Json::string(explanation.title)),
                (
                    "description".to_string(),
                    Json::string(explanation.description),
                ),
                ("example".to_string(), Json::string(explanation.example)),
            ],
        );
        return Ok(output(0, text, json));
    }
    let owner = code
        .strip_prefix("RUI")
        .and_then(|digits| digits.parse::<u32>().ok())
        .and_then(code_range_owner);
    let message = match owner {
        Some(owner) => format!(
            "{code} is not assigned yet; the RUI number range belongs to {owner} (see docs/content/5.reference/error-codes.md)"
        ),
        None => {
            format!(
                "unknown error code \"{code}\" (expected RUIxxxx, see docs/content/5.reference/error-codes.md)"
            )
        }
    };
    Err(Error::new(code, message))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Extracts the assigned codes from the tables in `docs/content/5.reference/error-codes.md`.
    ///
    /// Only table rows whose first cell is exactly one code count; range
    /// rows (`RUI0001–RUI0999`) and prose examples are skipped.
    fn documented_codes() -> Vec<String> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../docs/content/5.reference/error-codes.md"
        );
        let text =
            std::fs::read_to_string(path).expect("read docs/content/5.reference/error-codes.md");
        let mut codes = Vec::new();
        for line in text.lines() {
            let Some(rest) = line.strip_prefix("| RUI") else {
                continue;
            };
            let cell = rest.split('|').next().unwrap_or("").trim();
            if cell.len() == 4 && cell.bytes().all(|b| b.is_ascii_digit()) {
                codes.push(format!("RUI{cell}"));
            }
        }
        codes
    }

    #[test]
    fn explain_covers_every_documented_code_and_back() {
        let documented = documented_codes();
        assert!(!documented.is_empty(), "no codes parsed from docs");
        for code in &documented {
            assert!(
                lookup(code).is_some(),
                "documented code {code} has no explanation in explain.rs"
            );
        }
        for (code, _) in EXPLANATIONS {
            assert!(
                documented.iter().any(|documented| documented == code),
                "explained code {code} is not documented in docs/content/5.reference/error-codes.md"
            );
        }
    }

    #[test]
    fn every_cargo_rui_code_constant_is_explained() {
        // The codes module and the explanation table must agree as well.
        let constants = [
            codes::NOT_INITIALIZED,
            codes::ALREADY_INITIALIZED,
            codes::UNKNOWN_COMPONENT,
            codes::FETCH_FAILED,
            codes::INVALID_ITEM,
            codes::INVALID_INDEX,
            codes::REFUSING_OVERWRITE,
            codes::NOT_MANAGED,
            codes::INSECURE_URL,
            codes::TOO_LARGE,
            codes::INVALID_TOKEN,
            codes::DEPENDENCY_CYCLE,
            codes::DEPENDENCY_REFUSED,
            codes::UNKNOWN_NAMESPACE,
            codes::LOCKED_FILE_MISSING,
            codes::IO_FAILED,
            codes::THEME_IMPORT_FAILED,
            codes::INVALID_DEPENDENCY,
            codes::DEPENDENCY_LIMIT,
            codes::NAME_CONFLICT,
            codes::INVALID_TOML,
            codes::UNRESOLVED_CONFLICT,
            codes::STORY_SELECTION,
            codes::STORY_BUILD_FAILED,
            codes::STORY_RUN_FAILED,
            codes::STORY_GPU_UNAVAILABLE,
            codes::STORY_PANICKED,
            codes::STORY_INVALID_OPTIONS,
            codes::STORY_TIMEOUT,
            codes::STORY_ABORTED,
            codes::PATH_ESCAPE,
            codes::MERGE_CONFLICT,
            codes::BUNDLE_CONFIG,
            codes::BUNDLE_TOOL_MISSING,
            codes::BUNDLE_FAILED,
            codes::BUNDLE_HOST_UNSUPPORTED,
            codes::NETWORK_UNAVAILABLE,
            codes::BUNDLE_TARGET_MISSING,
            codes::BUNDLE_LINKER_MISSING,
            codes::DEV_PROJECT_INVALID,
            codes::DEV_NO_BINARY,
            codes::DEV_FEATURE_MISSING,
            codes::DEV_BUILD_FAILED,
            codes::DEV_APP_FAILED,
        ];
        for code in constants {
            assert!(lookup(code).is_some(), "code constant {code} not explained");
        }
    }
}

#[cfg(test)]
mod explain_command_tests {
    use super::*;

    #[test]
    fn known_codes_explain_and_unknown_name_the_owner() {
        let output = explain("RUI0042").expect("RUI0042 explained");
        assert_eq!(output.exit_code, 0);
        assert!(output.text.contains("RUI0042"));
        let error = explain("RUI2000").expect_err("unassigned code");
        assert!(error.message.contains("rui-core"));
        assert!(explain("NOPE").is_err());
    }
}
