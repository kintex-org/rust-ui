---
title: "Error Codes (RUI)"
order: 1
---

# Error Codes (RUI)

Every error in rust-ui carries a stable code in the format `RUIxxxx` and is
machine-readable. Style diagnostics additionally contain message, suggestion,
and byte span (`Diagnostic { code, message, suggestion, span }` in `rui-style`).
`cargo rui explain <CODE>` explains a code with an example; `--json` returns
the explanation machine-readable.

## Code Ranges per Crate

The ranges are reserved; codes not listed within a range are not yet assigned.
`cargo rui explain` names the range owner for such codes.

| Range | Crate | Content |
| --- | --- | --- |
| RUI0001–RUI0999 | `cargo-rui` | CLI, registry, project commands |
| RUI1000–RUI1999 | `rui-style` | Class parser, tokens, variants (assigned: RUI1001–RUI1005) |
| RUI2000–RUI2999 | `rui-core` | Element tree, reactivity, events, pipeline |
| RUI3000–RUI3999 | `rui-macros` | `view!`, `variants!`, `#[component]`, `#[story]` (assigned: RUI3001–RUI3007) |
| RUI4000–RUI4999 | `rui-layout` | Taffy backend |
| RUI5000–RUI5999 | `rui-text` | Parley/Fontique, editor, IME |
| RUI6000–RUI6999 | `rui-render` | wgpu renderer, glyph atlas, capture |
| RUI7000–RUI7999 | `rui-platform` | Windowing, clipboard, dialogs, menus |
| RUI8000–RUI8799 | `rui-primitives` | Behavior and accessibility of the primitives |
| RUI8800–RUI8999 | `rui` | Facade and wiring (assigned: RUI8800–RUI8801) |
| RUI9000–RUI9499 | `rui-inspect` | Inspect/MCP server (assigned: RUI9001–RUI9012) |
| RUI9500–RUI9999 | `rui-test` | Harness and snapshot comparison |

## Assigned Codes: cargo-rui

The constants live in `cli/cargo-rui/src/error.rs` (`codes` module). CLI errors
appear with `--json` as `{"ok":false,"code":"RUI…","message":"…"}`; usage
errors (exit 2) carry the code `USAGE`.

| Code | Meaning | Suggestion |
| --- | --- | --- |
| RUI0001 | `rui.toml` missing or invalid | run `cargo rui init` |
| RUI0002 | `init` does not overwrite an existing `rui.toml` | edit by hand or `--force` |
| RUI0003 | Component unknown in the registry | `cargo rui search <name>` |
| RUI0004 | Registry fetch over the network failed | check URL with `curl -I` or use a local path |
| RUI0005 | Registry item violates the schema | check against `registry/registry-item.schema.json` |
| RUI0006 | Registry `index.json` faulty | `cargo rui registry build <dir>` |
| RUI0007 | Overwriting an existing file or output directory refused; `cargo rui bundle` also refuses a non-empty foreign output directory without the `.cargo-rui-bundle` marker even with `--force` | use `cargo rui update` (merge), `--force` for your own bundle output directory, or a new `--out` directory |
| RUI0008 | `diff`/`update` for a never-added component | first `cargo rui add <name>` |
| RUI0009 | Insecure registry URL | only https, http only on localhost |
| RUI0010 | Registry content above the size limit | split item into smaller files |
| RUI0011 | Invalid token name (only letters, digits, `-`, `_`) or value (color), or dark token without light value | use oklch/hex/rgb/hsl |
| RUI0012 | Cycle in `registry_dependencies` | remove an edge |
| RUI0013 | Cargo dependency outside the fixed list of rui workspace crates or facade feature outside the allowed list (`icons`, `code`, `code-all`, `markdown`) | enter the crate or feature yourself in Cargo.toml or use another item |
| RUI0014 | `@namespace` not configured in `[registries]` | add entry in `rui.toml` |
| RUI0015 | File recorded in `.rui/lock.json` missing | restore or re-add with `--force` |
| RUI0016 | File access failed | check permissions/disk space; the message names the file |
| RUI0018 | CSS theme import failed | check CSS structure |
| RUI0019 | `registry_dependencies` entry not allowed from this source (bare name with direct URL/path source; local path or loopback address from a remote source — direct URL or `@namespace` with non-loopback http(s) location) | use fully qualified references (`@namespace/name`, `https://…`, project-relative path) |
| RUI0020 | More than 64 items or dependency depth over 16 levels when resolving | split item or flatten dependencies |
| RUI0021 | Same item name from two sources (in the same run or against the lock) or two items with the same target file | use one source name per item |
| RUI0022 | Project TOML invalid or planned change would produce invalid/deviating TOML (e.g. insertion point in a multi-line string, unusable key) | correct TOML by hand; nothing is written |
| RUI0023 | `update` refuses a file with conflict markers still present | resolve markers in the named file, then run `update` again |
| RUI0024 | Story or component selection is unknown, ambiguous, or invalid | run `cargo rui screenshot --list` and specify component or `--story` |
| RUI0025 | Story runner could not be prepared or built (missing library, cargo error, invalid manifest) | check library (`src/lib.rs`/`[lib]`), `Cargo.toml`, and `rui` dependency; fix cargo diagnosis in the message |
| RUI0026 | Story runner could not be started or returned invalid output | check message, rebuild project, and run again |
| RUI0027 | No GPU adapter available or headless rendering failed | check GPU adapter/driver or run on a machine with a wgpu adapter |
| RUI0028 | Story panicked while rendering | fix panic cause in the story; the remaining story results are preserved |
| RUI0029 | Render options invalid or scaled image size (width × scale times height × scale, rounded up) over 16384×16384 | reduce size or scale; the product is checked before the runner starts |
| RUI0030 | Story exceeded the time limit per story (default 60 s); the runner process was terminated | fix infinite loop or blocking call in the story; `RUI_STORY_TIMEOUT_MS` sets the limit |
| RUI0031 | Story terminated the runner process (abort, exit, stack overflow); the remaining stories continue in a new process | repair the named story; already-written results are preserved |
| RUI0042 | Target path leaves the project or the component directory (absolute, `..`, drive letter, backslash, control characters, symlink) | use a relative path within `[ui] dir` |
| RUI0043 | Merge conflict in `update` | resolve markers, then run `update` again |
| RUI0044 | `[bundle]` configuration in `rui.toml` missing or invalid (name, identifier, version, `binary`, icon list incl. square PNG with IHDR, `publisher`, category, copyright, homepage, license, file mappings) or the binary selection is ambiguous; AppImage requires a PNG or SVG icon | provide `[bundle]` with safe `name` and `identifier`; with multiple binaries set `--bin` or `[bundle] binary`; specify icons per platform as a list; no path separators, `..`, or control characters |
| RUI0045 | External tool required for packaging not found in `PATH` (`cargo`, `codesign`, `hdiutil`, `sips`, `xcrun`, `appimagetool`, `flatpak-builder`, `flatpak`, `wix`) | install tool and put it in `PATH` (hint in the message); `cargo rui bundle` never downloads anything automatically |
| RUI0046 | Release build or external packaging tool failed, expected artifact missing, or cargo reported no `executable` for the chosen binary; the message shows the end of stdout and stderr | check the end of the tool output in the message, fix the cause, bundle again |
| RUI0047 | Requested bundle target cannot be built on this host (macOS targets only on macOS, Linux targets incl. `.flatpak` only on Linux, MSI only on Windows) | run `cargo rui bundle` on the matching operating system |
| RUI0048 | Network access during build failed (git dependency, crates.io index, or registry unreachable); occurs with `screenshot` runner build and `bundle` release build | check network/VPN/proxy, use `--offline` with existing cache or vendored sources |
| RUI0049 | The Rust target required for the bundle build is not installed (`rustup target list --installed` does not contain it) | run `rustup target add <triple>` |
| RUI0050 | The linker required for the bundle target was not found (MSVC: `link.exe`/`lld-link`; GNU: `gcc`/`mingw`) | install linker (Visual Studio Build Tools or mingw-w64) and put it in `PATH` |
| RUI0032 | `cargo rui dev` cannot determine the current package (Cargo.toml missing, `cargo metadata` failed, root directory is a workspace without its own package) | run in the package directory with the app's Cargo.toml |
| RUI0033 | `cargo rui dev` finds no binary target or multiple without `--bin` | run `cargo rui dev --bin <name>` with one of the named targets |
| RUI0034 | The package's `rui` dependency is missing or renamed; feature forwarding `--features rui/hot-reload` is thus not possible | name dependency `rui` or enter `features = ["hot-reload"]` yourself |
| RUI0035 | The app build for a dev session failed; the message contains the compiler diagnostics and the stderr tail | read diagnostics at the end of the message, fix the cause, run again |
| RUI0036 | The built app could not be started or was terminated during the dev session with a status other than 0 (clean exit with status 0 is not an error) | check app output above the message, fix panic or start error, run again |

## Assigned Codes: rui-style

The constants live in `rui-style::diagnostic` and are re-exported at the crate
root.

| Code | Constant | Meaning | Suggestion |
| --- | --- | --- | --- |
| RUI1001 | `RUI1001_UNKNOWN_CLASS` | Unknown utility class | nearest class, e.g. `flex` instead of `flx` |
| RUI1002 | `RUI1002_UNKNOWN_TOKEN` | Theme token missing in `theme.toml` | token name or creation in the theme |
| RUI1003 | `RUI1003_UNKNOWN_VARIANT` | Unknown variant prefix | nearest variant, e.g. `hover:` |
| RUI1004 | `RUI1004_INVALID_VALUE` | Value does not fit the utility | valid value form or range |
| RUI1005 | `RUI1005_EMPTY_CLASS` | Empty class or empty token | remove or specify a real class |

## Assigned Codes: rui-macros

The macros report compile errors as `compile_error!` with code and, where
possible, suggestion. Class literals in `view!`, `tw!`, and `variants!` thereby
adopt the style parser's diagnostics (`RUI1001`–`RUI1005`).

| Code | Constant | Meaning | Suggestion |
| --- | --- | --- | --- |
| RUI3001 | `RUI3001_VIEW_SYNTAX` | Syntax error in `view!` or invalid `tw!` argument | add closing tag, attribute value, or expression block |
| RUI3002 | `RUI3002_UNKNOWN_EVENT` | Unknown `on:` event | nearest event, e.g. `on:press` instead of `on:pres` |
| RUI3003 | `RUI3003_THEME_ERROR` | `theme.toml` in `CARGO_MANIFEST_DIR` is unreadable or invalid | fix theme file |
| RUI3004 | `RUI3004_VARIANTS_SYNTAX` | Syntax error in the `variants!` DSL | use `name: "…"` entries and axis blocks |
| RUI3005 | `RUI3005_COMPONENT_ERROR` | Invalid use of `#[component]`, unsupported signature, or missing required prop | use function with simple parameters; set required props before `build()` |
| RUI3006 | `RUI3006_STORY_STORE_ERROR` | Invalid use of `#[story]` or `#[derive(Store)]` | fix arguments or field form |
| RUI3007 | `RUI3007_UNKNOWN_ROLE` | Unknown `role` string literal in `view!` | use a known role name, e.g. `role="button"`, or pass a dynamic value |

## Assigned Codes: rui

The constants live in `rui::inspect` (`RUI8800_NO_SOURCE_LOCATION`,
`RUI8801_CLASS_PATCH_REJECTED`) and are returned by the facade's
`InspectBackend` implementations; they appear in the text content of an MCP
tool result with `isError: true`.

| Code | Constant | Meaning | Suggestion |
| --- | --- | --- | --- |
| RUI8800 | `RUI8800_NO_SOURCE_LOCATION` | `set_class` target node has no source location; class patches address via the compiled source position | build node with `view!` or set `.source_location(...)` |
| RUI8801 | `RUI8801_CLASS_PATCH_REJECTED` | Class text does not parse against `Theme::default()` or no mounted node matched the patch address; parser diagnostics are in the message and as a style warning in the log buffer | use valid utility classes; fix diagnosis in the message |

## Assigned Codes: rui-inspect

The constants live in `rui-inspect::error` and are re-exported at the crate
root. Transport errors carry the code in the JSON error object (`code`),
backend errors in the text content of an MCP tool result with `isError: true`.

| Code | Constant | Meaning | Suggestion |
| --- | --- | --- | --- |
| RUI9001 | `RUI9001_BIND_FAILED` | Binding to `127.0.0.1` failed | free the port or use `0` for a free port |
| RUI9002 | `RUI9002_UNAUTHORIZED` | Bearer token missing or wrong | send the per-session generated token in the `Authorization: Bearer` header |
| RUI9003 | `RUI9003_FORBIDDEN` | `Host` or `Origin` header does not match the loopback address | use `127.0.0.1:<port>` or `localhost:<port>` |
| RUI9004 | `RUI9004_TOO_LARGE` | Header or body size limit exceeded | shrink request or adjust `InspectLimits` |
| RUI9005 | `RUI9005_READ_TIMEOUT` | Request was not transferred within the read time limit | send complete request; slow client was disconnected |
| RUI9006 | `RUI9006_CONNECTION_LIMIT` | Maximum concurrent connections reached | close earlier connections or raise the limit |
| RUI9007 | `RUI9007_PROTOCOL` | HTTP or JSON-RPC frame faulty | send HTTP/1.1 `POST /mcp` with a valid JSON-RPC 2.0 object |
| RUI9008 | `RUI9008_BACKEND_TIMEOUT` | UI thread/backend did not answer in time | call `InspectServer::poll` in the UI loop and check timeout |
| RUI9009 | `RUI9009_BACKEND_ERROR` | Backend execution of a tool failed | check tool arguments, query, and app state |
| RUI9010 | `RUI9010_WAIT_TIMEOUT` | `wait_for` exceeded its time limit | wait longer, establish state, or check query |
| RUI9011 | `RUI9011_DISABLED` | Server transport is not included in this build | use debug build with feature `server`; release intentionally does not contain it |
| RUI9012 | `RUI9012_INVALID_TOKEN` | Session token is empty or shorter than 16 bytes | use `generate_token()` or pass at least 16 bytes |

## Diagnostics

`Diagnostic` has the fields `code: &'static str`, `message: String`,
`suggestion: Option<String>`, and `span: Range<usize>` (byte span in the
parsed class string). `Display` outputs code, message, byte span, and, if
present, the suggestion. `parse_class` collects multiple diagnostics per call;
spans point to the utility token, for RUI1003 to the variant prefix including
`:`. `cargo rui explain RUI1001 --json` responds for example:

```json
{"ok":true,"code":"RUI1001","title":"unknown class","description":"…","example":"…"}
```

Unknown or not-yet-assigned codes yield exit code 1 and:

```json
{"ok":false,"error":"unknown_code","code":"RUI2000","range_owner":"rui-core"}
```

## Exit Codes of `cargo rui`

The exit codes are stable and part of the CLI interface (also documented in
`--help` and the crate docs of `cargo_rui`):

| Code | Meaning |
| --- | --- |
| 0 | Success (with `search` also: no matches) |
| 1 | Domain error; the RUI code is in the message and with `--json` in the `code` field |
| 2 | Usage error (missing or invalid arguments); `--json` code is `USAGE` |
| 3 | `diff` found changes (not an error) |
| 4 | `update` wrote conflict markers (not an error; file contains markers) |

Warnings (e.g. skipped CSS entries on `theme import`) go to stderr and leave
the exit code 0. User input never leads to a panic; this is secured by fuzz
tests (`fuzz_merge_and_diff_never_panic`, `fuzz_parse_never_panics`) and the
input series in `user_input_never_panics`.
