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
