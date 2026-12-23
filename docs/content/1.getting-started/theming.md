---
title: Theming
description: Configure semantic light and dark design tokens in theme.toml.
order: 3
---

Every project initialized with `cargo rui init` receives a `theme.toml` containing semantic Zinc tokens matching shadcn/ui (`oklch(...)`) for both light and dark color schemes.

## Default Tokens

```toml
[spacing]
base = "4px"

[color]
background = "oklch(1 0 0)"
foreground = "oklch(0.141 0.005 285.823)"
primary = "oklch(0.21 0.006 285.885)"
primary-foreground = "oklch(0.985 0 0)"
secondary = "oklch(0.967 0.001 286.375)"
secondary-foreground = "oklch(0.21 0.006 285.885)"
muted = "oklch(0.967 0.001 286.375)"
accent = "oklch(0.967 0.001 286.375)"
accent-foreground = "oklch(0.21 0.006 285.885)"
border = "oklch(0.92 0.004 286.32)"
input = "oklch(0.92 0.004 286.32)"
ring = "oklch(0.705 0.015 286.067)"

[color.dark]
background = "oklch(0.141 0.005 285.823)"
foreground = "oklch(0.985 0 0)"
primary = "oklch(0.92 0.004 286.32)"
primary-foreground = "oklch(0.21 0.006 285.885)"
secondary = "oklch(0.274 0.006 286.033)"
secondary-foreground = "oklch(0.985 0 0)"
muted = "oklch(0.274 0.006 286.033)"
accent = "oklch(0.274 0.006 286.033)"
accent-foreground = "oklch(0.985 0 0)"
border = "oklch(1 0 0 / 0.1)"
input = "oklch(1 0 0 / 0.15)"
ring = "oklch(0.552 0.016 285.938)"

[radius]
sm = "6px"
md = "8px"
lg = "10px"
xl = "14px"
```

## Importing a CSS Theme

You can import CSS custom properties from an existing Tailwind/shadcn theme:

:cli-command{command="theme import path/to/theme.css"}

::callout{type="tip" title="Automatic token additions"}
When `cargo rui add` copies a component that requires extra tokens (such as `card`, `popover`, `destructive`, or `overlay`), it automatically adds missing light and dark entries to `theme.toml`.
::

## Adding a theme.toml After the First Build

The macros track `theme.toml` through an `include_bytes!` dependency, but they emit it only when the file exists at compile time — a macro cannot watch a file that was missing. A `theme.toml` added after the first build therefore does not trigger a rebuild on its own, and classes keep being checked against the default theme until the crate rebuilds for another reason.

After adding the file, force one rebuild of the crate:

- touch a source file (for example `src/main.rs`), or
- run `cargo clean -p <package>` and rebuild.

From then on the dependency is tracked and every later edit to `theme.toml` rebuilds automatically.
