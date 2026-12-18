# Skills

Skills for typical tasks with rust-ui. The binding rules are in
[AGENTS.md](../../AGENTS.md), the contracts in
[docs/content/5.reference/architecture.md](../../docs/content/5.reference/architecture.md).

## Available Skills

- [Building a component](build-component/SKILL.md) — `#[component]`, props,
  `variants!`, `view!` and a story for an own or copied component.
- [Adapting a theme](adapt-theme/SKILL.md) — tokens in `theme.toml`, light/dark,
  `cargo rui theme import` and checking class resolution.
- [Writing a story](write-story/SKILL.md) — `#[story]` functions with names,
  states and rendering in tests.
- [Writing a headless test](write-headless-test/SKILL.md) — `HeadlessApp`,
  queries, virtual clock, snapshots and GPU skip.
- [Building an overlay or menu](build-overlay-menu/SKILL.md) — Dialog, AlertDialog,
  Popover, Tooltip, Toast, Menu, ContextMenu, Select or Combobox composed from the
  headless primitives.
- [Using inspect](use-inspect/SKILL.md) — control a running app via the
  inspect server (MCP/JSON-RPC): read the tree, click, type,
  check screenshots.

Each skill names concrete steps, a compiled example and the commands
for verification. The Rust examples of the skills and the handbook are compiled
as doc tests via `crates/rui/src/guide_doctests.rs`.

## Status

Six skills are available and cover the typical tasks.
