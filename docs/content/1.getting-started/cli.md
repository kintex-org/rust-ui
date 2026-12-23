---
title: CLI
description: Manage projects, copy components, render story screenshots, hot-reload views, and bundle native apps.
order: 4
---

`cargo rui` provides the project and registry workflow. Pass `--json` to any command for structured machine-readable output.

## Commands

| Command | Description |
| --- | --- |
| `cargo rui init [dir]` | Creates `rui.toml`, `theme.toml`, `AGENTS.md`, `src/ui/mod.rs`, and `.rui/` |
| `cargo rui add <name>` | Copies a component or block (plus recursive dependencies and theme tokens) into `src/ui/` |
| `cargo rui diff <name>` | Shows changes between your local component and the registry (exit code `3` when changed) |
| `cargo rui update <name>` | Three-way merges upstream registry updates into your modified files |
| `cargo rui search <query>` | Searches configured and embedded registries |
| `cargo rui registry build <dir>` | Validates items against `registry-item.schema.json` and builds a hostable registry |
| `cargo rui theme import <css>` | Imports light/dark CSS theme variables into `theme.toml` |
| `cargo rui screenshot [component]` | Renders `#[story]` functions headless to PNG (`--story`, `--all`, `--list`, `--dark`) |
| `cargo rui dev` | Hot-reloads class strings and `view!` templates in a running app without recompiling |
| `cargo rui bundle` | Builds native packages (`.app`/DMG, AppImage, Flatpak, MSI) using platform tools |
| `cargo rui explain <code>` | Prints explanation and example for a `RUIxxxx` error code |

## Add and update semantics

- `cargo rui add <name>` also copies recursive registry dependencies. A dependency that is only pulled in recursively and is already locked from the same source is reported as `kept`: its files, lock entry, and stored originals stay untouched, so local edits to it neither block the add nor are overwritten, and a later `cargo rui update <name>` still merges against the right base. Its tokens, crates, and features are still ensured. Explicitly named items with local changes still refuse to overwrite (RUI0007) unless `--force` is passed.
- `cargo rui update <name>` merges on LF-normalized text, so files with CRLF line endings merge cleanly and are written back with the local file's line ending. New upstream files are copied and wired into their directory's `mod.rs` with `pub mod` lines, and facade features the new registry version requests are added to the `rui` dependency in `Cargo.toml` — or printed as a manual instruction when the dependency form cannot be edited. Large files are diffed in linear space after stripping common regions, so a few hundred added lines never turn an update into a whole-file conflict.
