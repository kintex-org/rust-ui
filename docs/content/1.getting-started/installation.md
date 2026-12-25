---
title: Installation
description: Install the cargo-rui CLI and create your first native rust-ui application.
order: 2
---

rust-ui is distributed via GitHub releases and Git dependencies (`publish = false`). Crates are not published on crates.io.

## Prerequisites

- Rust with Edition 2024 and MSRV **1.98** (`rust-version` in root `Cargo.toml`).
- A `wgpu`-capable GPU adapter (Linux software Vulkan via Mesa `lavapipe` works for headless tests).

<!-- x-release-please-start-version -->

::steps
  ::step{title="Install the CLI"}
  Download a prebuilt binary for Linux (`x86_64`, `aarch64`), macOS (universal), or Windows (`x86_64`) from [GitHub Releases](https://github.com/kintex-org/rust-ui/releases), or install from Git:

  ```bash
  cargo install --git https://github.com/kintex-org/rust-ui --tag 0.4.2 --locked cargo-rui
  ```
  ::

  ::step{title="Add rui to Cargo.toml"}
  Add `rui` as a Git dependency pinned to a release tag (or as a local path dependency):

  ```toml
  [dependencies]
  rui = { git = "https://github.com/kintex-org/rust-ui", tag = "0.4.2" }
  ```
  ::

  ::step{title="Initialize project files"}
  Run `init` in your crate root to generate `rui.toml`, `theme.toml`, `AGENTS.md`, `src/ui/mod.rs`, and `.rui/`:

  :cli-command{command="init"}
  ::

  ::step{title="Add your first component"}
  Copy a component directly into `src/ui/`:

  :cli-command{command="add button"}
  ::
::

<!-- x-release-please-end -->

## Minimal Window App

```rust
use rui::prelude::*;

fn main() -> Result<(), rui::PlatformError> {
    rui::app::App::window("Demo", rui::Size::new(640.0, 480.0)).run(|| {
        view! {
            <div class="flex items-center justify-center bg-zinc-100">
                <button class="rounded-lg bg-zinc-900 px-4 py-2 text-zinc-50">"Click me"</button>
            </div>
        }
    })
}
```
