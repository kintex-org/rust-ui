---
title: "Packaging"
order: 16
---

# Packaging with `cargo rui bundle`

`cargo rui bundle` builds the app in release mode and packages it for the
target operating system. The bundler is intentionally thin: it
produces all metadata itself (Info.plist, .desktop, AppStream, Flatpak
manifest, WiX source) and calls the system tools only with argument lists,
never via a shell. Missing tools are never downloaded; they yield `RUI0045`
with an installation hint.

## Configuration in rui.toml

The configuration lives under `[bundle]` in `rui.toml` (requires that
`cargo rui init` has run). Required fields are `name` and `identifier`.
Optional fields: `version` (default from `Cargo.toml`), `binary`, `icon`
(path as string or list for several platforms), `category`, `copyright`,
`publisher` (also `Manufacturer`/AppStream `developer_name`, fallback:
app name), `description`, `homepage`, `license` as well as
`[[bundle.file_associations]]` with `extensions` and optional `mime`.

```toml
[project]
name = "hello"

[ui]
dir = "src/ui"

[bundle]
name = "Hello"
identifier = "dev.rustui.hello"
version = "0.1.0"
binary = "hello"
icon = ["assets/icon.icns", "assets/icon.png", "assets/icon.ico"]
category = "Utility"
publisher = "rust-ui"
description = "Hello World"
homepage = "https://example.com/hello"
license = "MIT OR Apache-2.0"
copyright = "Copyright 2026 rust-ui"

[[bundle.file_associations]]
extensions = ["rui"]
mime = "application/x-rust-ui"
```

`binary` selects the release binary; `--bin` wins over `[bundle] binary`.
Without both, `default-run` from `Cargo.toml` applies, otherwise the only
binary; ambiguity is an error. Binary targets come from explicit `[[bin]]`
entries and, unless `autobins = false`, the auto-discovered `src/main.rs`
and `src/bin` files; a path that an explicit `[[bin]]` claims is not
counted again. Invalid `[bundle]` values report `RUI0044`.
Icons are chosen per target: macOS `.icns` or `.png`, Linux `.png` or
`.svg`, Windows `.ico`. Missing fitting icons appear as a warning in the
result; AppImage aborts before the tool call with a clear message. PNG
icons must be square; the hicolor folder under Linux comes from the real
PNG dimensions (IHDR).

## Invocation and targets

```bash
cargo rui bundle --target app --dry-run
cargo rui bundle --target app
cargo rui bundle --target dmg --sign-identity - --out dist
cargo rui bundle --target all
```

Targets:

- `app`: macOS `.app` bundle with `Contents/Resources/icon.icns`
  (existing `.icns` or conversion of a square PNG with `sips`),
  optional `codesign` without `--deep`.
- `dmg`: macOS DMG with staged `.app` and `/Applications` link via
  `hdiutil`; includes `app` and schedules it automatically.
- `appimage`: Linux AppImage directory with `AppRun`, desktop file and
  AppStream data via `appimagetool`; requires a PNG or SVG icon.
- `flatpak`: Flatpak manifest, build via `flatpak-builder` and
  installable `.flatpak` via `flatpak build-bundle`. The host binary is
  copied and must match the glibc of the runtime `org.freedesktop.Platform`
  24.08; a newer host can be unfitting.
- `msi`: staged release binary, generated WiX v4 source and `wix build`;
  the architecture follows the build target (`x64`, `arm64`, `x86`), and
  the generated install folder matches it (`Program Files` for x64 and
  arm64, `Program Files (x86)` for x86).
- `all`: all targets; targets of other hosts appear as `unsupported`.

Without `--target` the bundler chooses the targets of the host: macOS
`app` and `dmg`, Linux `appimage` and `flatpak`, Windows `msi`. Targets
that cannot be built on the current host are reported by the result as
`unsupported`; if no requested target is buildable, the run fails with
`RUI0047` (in `--dry-run` the plan is output with `unsupported`).
`--target` accepts a name or a comma-separated list and is repeatable.

Options:

- `--out <directory>`: output directory, default `target/bundle`.
- `--bin <name>`: binary target.
- `--sign-identity <id>`: macOS codesign identity (optional, `-` for ad
  hoc).
- `--notarize`: submits the signed DMG with `xcrun notarytool` and
  staples it with `xcrun stapler`; requires `--sign-identity` and the
  target `dmg`. A keychain profile is mandatory and comes from
  `--notarize-profile <name>` or `RUI_NOTARIZE_PROFILE`; if it is
  missing, the run aborts. Without `--notarize` nothing is uploaded;
  signing secrets remain in the macOS keychain or in the environment and
  do not appear in output, JSON or logs.
- `--target-triple <triple>`: Rust target triple for cross compilation
  (e.g. `x86_64-pc-windows-msvc`). Before the build the bundler checks
  via `rustup target list --installed` whether the target is installed
  (RUI0049) and whether a fitting linker is on the `PATH` (RUI0050:
  MSVC → `link.exe`/`lld-link`, GNU → `gcc`/mingw-w64). Without
  `--target-triple` the pre-checks are omitted. The WiX architecture
  (`-arch`) follows the triple, not the host.
- `--locked`: passes `--locked` through to `cargo build`.
- `--offline`: passes `--offline` through to `cargo build`.
- Global options of the CLI: `--dry-run` builds and writes nothing,
  `--json` yields a stable JSON document, `--force` allows overwriting in
  an own, marked bundle output directory, `--dir <path>` sets the project
  directory.

If the build fails because of unreachable dependencies (git URL,
crates.io index, own registry), the bundler reports `RUI0048` with the
end of the cargo output; check network/VPN/proxy, use `--offline` with a
warm cache or vendor the sources.

The output directory carries the marker file `.cargo-rui-bundle`; every
target writes into its own subfolder (`macos-app`, `macos-dmg`,
`linux-appimage`, `linux-flatpak`, `windows-msi`). Only a new, empty or
marked directory is used; a non-empty foreign directory without marker
remains untouched even with `--force` (`RUI0007`). `--force` deletes and
overwrites only within a marked directory.

Required tools must be installed on the build host: `cargo`, `codesign`,
`hdiutil`, `sips`, `xcrun`, `appimagetool`, `flatpak-builder`, `flatpak`,
`wix` as well as `/bin/cp` for the DMG stage. Missing tools yield
`RUI0045`; a failed release build or tool call yields `RUI0046` with the
end of stdout and stderr.

## What was really built and what not

The decision in the bundler design records that all
metadata is checked platform-independently via golden text tests and the
file and command lists of AppImage, Flatpak and MSI via unit tests.
Additionally there are slow, by default skipped integration tests for
real macOS `.app` and DMG runs against `fixtures/hello` (with `plutil -lint`,
ad hoc `codesign --verify --strict` and `hdiutil attach`). These slow
tests do not run in the normal test suite.

The following targets were **never built for real** and only checked via
metadata, dry-run plans and tests with replacement tools:

- AppImage (`appimage`),
- Flatpak (`flatpak`),
- MSI (`msi`),
- Notarization (`--notarize`).

For a real run on the fitting operating system you need the respective
tools and (on macOS) a valid signing certificate. First it is worth
trying `cargo rui bundle --dry-run`, which checks the configuration and
shows the planned files and commands.
