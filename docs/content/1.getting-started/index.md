---
title: Introduction
description: A native Rust desktop UI toolkit with Tailwind-style utilities, headless primitives, and copy-paste components.
order: 1
---

**rust-ui** brings the developer experience of Tailwind CSS and shadcn/ui to native Rust desktop apps — without a webview and without a locked-in visual theme.

## Core Principles

- **Compile-time utility styling:** Tailwind-style class strings are validated at compile time and resolved into `const`-constructible style structs with no CSS cascade.
- **Headless primitives:** Behavior, state, keyboard navigation, and accessibility (`accesskit`) live in `rui-primitives`, completely separate from pixel styling.
- **Open code registry:** `cargo rui add <component>` copies readable Rust source code directly into `src/ui/`. You own and edit the code; `diff` and `update` handle three-way merges.
- **Swappable backends:** Element tree, signals, style system, and wgpu instancing renderer live in the core. Layout (`taffy`), text (`parley`/`fontique`), windowing (`winit`), and accessibility (`accesskit`) sit behind traits.
- **Agent-ready workflow:** A debug-only inspect/MCP server, structured `RUIxxxx` error codes with suggestions, headless snapshot tests, and story screenshots via `cargo rui screenshot`.

## Workspace Crates

| Crate | Responsibility |
| --- | --- |
| `rui` | Single-dependency facade that re-exports core APIs and wires all backends |
| `rui-core` | Element tree, signals, geometry, events, focus, scene, and backend traits |
| `rui-style` | Utility classes, conditions, properties, theme loader, and diagnostics |
| `rui-macros` | `view!`, `tw!`, `variants!`, `#[component]`, `#[story]`, and `#[derive(Store)]` |
| `rui-layout` | `taffy` behind `LayoutEngine` |
| `rui-text` | `parley`/`fontique` behind `TextSystem` and `TextEditor` |
| `rui-render` | Custom `wgpu` renderer, glyph atlas, and headless capture |
| `rui-platform` | `winit`, `accesskit`, clipboard, dialogs, and native menus |
| `rui-primitives` | Headless UI primitives (one file per primitive) |
| `rui-inspect` | Local MCP/JSON-RPC inspect server (debug builds only) |
| `rui-test` | `HeadlessApp` test harness and RGBA8 snapshot comparison |
| `rui-icons` | Lucide icons as constants, optional through the feature `icons` |
| `cargo-rui` | CLI: `init`, `add`, `diff`, `update`, `search`, `screenshot`, `dev`, `bundle`, `theme`, `explain` |

## Next Steps

- [Installation](/getting-started/installation) — install `cargo-rui` and add `rui` to your project.
- [Theming](/getting-started/theming) — customize semantic light and dark tokens in `theme.toml`.
- [CLI Reference](/getting-started/cli) — overview of all `cargo rui` commands.
- [Browse Components](/components) — explore the registry components and composed blocks.
