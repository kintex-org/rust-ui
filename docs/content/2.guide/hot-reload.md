---
title: "Hot Reload"
order: 15
---

# Hot reload with `cargo rui dev`

`cargo rui dev` builds and starts the app of the current package and loads
changes to classes and `view!` templates into the running window without
recompiling (hot reload stage 1). Rust logic outside the templates is not
covered by this (stage 2 subsecond is a later step).

## Prerequisites

The app depends on the facade `rui`. `cargo rui dev` enables the feature
`hot-reload` at build time via `--features rui/hot-reload`; the dependency
must carry the name `rui` for this. Anyone who prefers to set the feature
permanently in their own `Cargo.toml` can do that as well:

```toml
[dependencies]
rui = { path = "../rust-ui/crates/rui", features = ["hot-reload"] }
```

## Usage

```bash
cargo rui dev                  # in the package directory of the app
cargo rui dev --bin shell      # with multiple binary targets
cargo rui dev --poll 250       # check the sources every 250 ms (default 500)
cargo rui dev --no-rebuild     # on rebuild demand only report, do not restart
cargo rui dev --dry-run        # only show the plan (build, start, poll interval)
```

The command builds the app, remembers the source state of all `src/**/*.rs`
as a baseline (taken before the build, so edits saved during the build are
noticed) and watches the files via polling. On a change it sends
baseline and new state to the running app; the app compares itself and
applies the patches in the UI thread between two frames. Classes, texts,
static attributes and static subtrees become visible this way without a
restart.

- **Patchable:** class literals, `tw!`/`variants!` texts, static texts and
  attributes, inserted/removed/moved static subtrees.
- **Rebuild necessary:** everything else (handlers, expressions,
  component props, `for`/`show` headers, logic outside the templates). The
  app reports the reason; `cargo rui dev` then automatically rebuilds and
  restarts, except with `--no-rebuild`. The rebuild builds first and stops
  the old app only after the build succeeded (on Windows, where the running
  executable is locked, the app is stopped before the build). If the build
  fails, the error appears as a `build-failed` event, the previous app and
  its baseline keep running, and the next save retries the build — only the
  very first build ends the session on a compile error.
- **Syntax errors:** only a message with the reason; the session continues,
  the next save is checked again.
- **Revert without restart:** if a file is reset entirely or partly to the
  build state, the next update replaces the overrides of this file —
  baseline classes and texts are visible again, overrides of other files
  and the remaining UI state are preserved. Every update is sent exactly
  once.

Progress appears on stderr. With `--json` the command collects the events
(`build`, `started`, `patched`, `unchanged`, `rebuild-required`,
`rebuild`, `build-failed`, `syntax-error`, `warning`, `app-exited`) into a
machine-readable document that appears on stdout at the end of the session. A cleanly closed
app window ends the session with exit code 0; errors carry RUI codes
(RUI0032–RUI0036, see [error-codes](/reference/error-codes)).

## Limits

- Changes during a running build can produce positions that the compiled
  state no longer hits; when in doubt, restart briefly.
- Changed classes at component call sites (e.g. `<Card class="…">`) find no
  target, because the class is in the component body; the app reports
  this on stderr.
- The transport only runs on `127.0.0.1` with a random session token that
  goes to the app via environment variable and is never logged.

Details on the protocol and the architecture decision (the diff runs in the
app, not in the CLI) are in
[architecture](/reference/architecture) in the section "Dev server and
transfer".
