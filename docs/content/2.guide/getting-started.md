---
title: "Getting started"
order: 1
---

# Getting started

This chapter describes the shortest path to a native window app and
what `cargo rui init` creates in the process.

## Prerequisites

- Rust with edition 2024 and MSRV 1.98 (`rust-version` in the
  root `Cargo.toml`).
- A wgpu-capable GPU adapter for window apps and headless tests.
- The crates do not appear on crates.io (`publish = false`). An app
  depends on `rui` as a git dependency with a tag from
  `https://github.com/kintex-org/rust-ui` or as a path or
  workspace dependency; in this repository `rui` is available as a
  workspace dependency (`fixtures/hello` uses `rui.workspace = true`).
<!-- x-release-please-start-version -->
- The `cargo rui ...` commands belong to the binary `cargo-rui` from
  `cli/cargo-rui`. Prebuilt binaries for Linux, macOS and Windows are available in the
  GitHub releases; alternatively you install it from the repository with
  `cargo install --git https://github.com/kintex-org/rust-ui --tag 0.4.2 --locked cargo-rui`.
  If it is on the `PATH`, `cargo rui init` works directly; in the repository you
  invoke the same via `cargo run -p cargo-rui -- init`.
<!-- x-release-please-end -->

## Creating a project

```bash
cargo rui init
# or into a new directory:
cargo rui init my-project
```

`init` creates in the project directory:

- `rui.toml` with `[project] name`, `[ui] dir = "src/ui"` and a
  commented-out `[registries]` example.
- `theme.toml` with semantic color tokens for light and dark
  (`[color]` and `[color.dark]`), `spacing.base = "4px"`.
- `AGENTS.md` with the project commands, component rules, testing and
  story guidance, inspect usage and references to the skills.
- `src/ui/`, the target directory for copied components, with its
  `mod.rs`.
- `.rui/`, the state directory of the CLI.

`init` creates **no** `Cargo.toml`, no `src/main.rs` and no dependency.
An existing `rui.toml` is rejected with `RUI0002` unless `--force` is
given; already existing `theme.toml`, `src/ui` and `.rui` are skipped
without `--force` and reported as kept in the output. `--dry-run` only
reports what would be created.

Create the Cargo project yourself and depend on `rui`; for a project
outside this workspace, for example:

```toml
# Cargo.toml
[package]
name = "demo"
version = "0.1.0"
edition = "2024"

[dependencies]
rui = { git = "https://github.com/kintex-org/rust-ui", tag = "0.4.2" } # x-release-please-version
```

Instead of the git dependency, a path dependency on a local
checkout also works (`rui = { path = "../rust-ui/crates/rui" }`).

`theme.toml` must be located in the package root directory (`CARGO_MANIFEST_DIR`),
because the macros `view!`, `tw!` and `variants!` check the class names
against it at compile time. If the file is missing, the built-in default
theme applies.

## Window app

```rust,no_run
use rui::prelude::*;

fn main() -> Result<(), rui::PlatformError> {
    App::window("Demo", Size::new(640.0, 480.0)).run(|| {
        view! {
            <div class="flex items-center justify-center bg-zinc-100">
                <button class="rounded-lg bg-zinc-900 px-4 py-2 text-zinc-50">"Click me"</button>
            </div>
        }
    })
}
```

`App::window(title, size)` opens a window and mounts the root view
from the closure. `run` returns `Result<(), PlatformError>` and runs until
the last window is closed. The builder also offers:

- `App::new(WindowOptions)` for custom window options,
- `with_system_fonts(false)`, to use only the bundled fonts (Inter,
  JetBrains Mono, Twemoji),
- `with_gpu_context(GpuContext)`, to share device and queue with your own
  rendering (see [Custom drawing](/guide/custom-drawing)),
- `on_close_requested(|| bool)`: the window closes only when the handler
  returns `true`; `false` refuses the close,
- `on_frame(|renderer, handle, elapsed| ...)` for work after every
  drawn frame.

Start with `cargo run`. For a faster, windowless check see
[Testing](/guide/testing).

## Copying components

The built-in reference registry contains components (among others
`button`, `badge`, `card`, `input`, `select`, `combobox`, `dialog`,
`dropdown-menu`, `toast`) and blocks (`settings-page`, `app-shell`);
the full list is in [registry/README.md](https://github.com/kintex-org/rust-ui/blob/main/registry/README.md).

```bash
cargo rui search button
cargo rui add button
cargo rui add card input
```

`add` copies the source files to `src/ui/` (e.g. `src/ui/button.rs`),
adds missing tokens in `theme.toml` for light and dark and enters
missing rui workspace crates named in `crates` into the `[dependencies]`
of `Cargo.toml`; it also enables missing facade features named in `features`
on the existing `rui` dependency while preserving the rest of the manifest
(and prints the exact line to add when the dependency form cannot be edited
safely). The file is
automatically included in the module: `add` adds the missing
`pub mod <name>;` line in the `mod.rs` of the target directory (which
`init` created; you enter self-written components there yourself).
Because the rui crates are not published on crates.io, the entered
version must be resolvable in your project (git, path or
workspace dependency for `rui-primitives` or similar; without a version
specification from the registry the CLI enters `"*"`). If `Cargo.toml`
is missing and the component requires crates, `add` aborts with
an error message.

The header of every copied file names origin, version and SHA-256; the
originals are located under `.rui/original/`. Later registry changes are shown by
`cargo rui diff <name>` (exit code 3 on changes), `cargo rui update`
<name>` performs a three-way merge (exit code 4 on conflict markers).
Format and rules are in [registry/README.md](https://github.com/kintex-org/rust-ui/blob/main/registry/README.md).

## Read on

- [Layout and styling](/guide/layout-styling)
- [State and reactivity](/guide/state)
- [Components and stories](/guide/components-stories)
- [Testing](/guide/testing)
