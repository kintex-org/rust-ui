# Agent Notes

The binding rules for working in this repository are in `AGENTS.md` at the
root (commands, dependency rules, testing requirements, doc examples,
commit rules). This directory contains supplementary material for agents.

## Contents

- `skills/README.md` — overview of the skills for typical tasks.
- `skills/build-component/SKILL.md` — build a component with props, variants and a story.
- `skills/adapt-theme/SKILL.md` — adapt theme tokens and import a CSS theme.
- `skills/write-story/SKILL.md` — write `#[story]` functions.
- `skills/write-headless-test/SKILL.md` — write headless tests with `HeadlessApp`.
- `skills/build-overlay-menu/SKILL.md` — compose overlays and menus from the
  primitives.
- `skills/use-inspect/SKILL.md` — control a running app via the inspect server
  (MCP/JSON-RPC).

## Status

The six skills and the user handbook under `docs/content/2.guide/` are
available; `llms.txt` at the root lists them together with the contracts.
`cargo rui screenshot` is available (see `docs/content/5.reference/architecture.md`);
since the hot-reload dev step, `cargo rui dev` reloads classes and `view!`
templates into the running app without recompiling (guide:
`docs/content/2.guide/hot-reload.md`, contract: `docs/content/5.reference/architecture.md`, section
"Dev server and transfer").
