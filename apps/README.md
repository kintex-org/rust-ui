# Apps

Four apps built on rust-ui, all members of the workspace.

All of them were tried in a real window on macOS only. On Windows they are
compiled and nothing more: their behavior there is untested.

## showcase

A catalog of the components in [`registry/`](../registry/README.md). Search by
name or category; "Reset" rebuilds the selected example and keeps the search and
the theme.

```bash
cargo run -p showcase
```

Tests: `cargo test -p showcase` checks that every entry of `registry/items/`
is in the catalog and builds all examples. With a GPU adapter it also renders
every preview in both themes, operates some of them and compares the start page
and selected components with the goldens in `showcase/tests/snapshots/`.
`RUI_REQUIRE_GPU=1` or `CI` turns a missing adapter into a failure.

Limits: a new registry entry has to be added by hand, in
`showcase/src/items.rs` and in the catalog in `showcase/src/main.rs`.

## git-client

A Git client for real repositories. It runs the installed `git`.

```bash
cargo run --release -p git-client -- /path/to/repo
```

Without a path it starts on a welcome screen: open a folder there or drop one on
the window.

- Stage, unstage and discard whole files or single hunks. Discarding asks first.
- Read highlighted diffs, commit and amend.
- Browse and search the history.
- Switch, create and delete branches.
- Fetch, pull with `--ff-only`, and push.
- Keys: Cmd/Ctrl+K opens the command palette, Cmd/Ctrl+1 and 2 switch between
  changes and history, Cmd/Ctrl+Enter commits.

Tests: `cargo test -p git-client` runs the git layer against temporary
repositories (needs `git`), the window against a fake backend, and light and
dark snapshots in `git-client/tests/snapshots/`. The window tests are skipped
without a GPU adapter; `RUI_REQUIRE_GPU=1` or `CI` turns that into a failure. A
load test with a large diff and a long history runs separately:

```bash
cargo test --release -p git-client --test load -- --ignored --nocapture
```

Limits: no conflict resolution, interactive rebase, commit graph or credential
management. Text in diffs cannot be selected.

## notes

Markdown notes that live as `.md` files in a folder you choose. The app works on
those files directly.

```bash
cargo run --release -p notes -- <folder>
```

Without a folder it opens the one used last.

- Tabs, a split preview, task lists, and `[[wikilinks]]` with backlinks.
- Cmd/Ctrl+P opens a note, Cmd/Ctrl+Shift+F searches all notes, Cmd/Ctrl+K
  lists the commands.
- Changes are saved automatically. If a file changed on disk in the meantime,
  the app asks which version to keep.
- Deleted notes are moved to `.trash/` inside the folder.

Tests: `cargo test -p notes` covers the folder operations, the window and light
and dark snapshots in `notes/tests/snapshots/`; the window tests need a GPU
adapter. A load test on a generated folder:

```bash
cargo run --release -p notes --example load -- 5000
```

Limits: the text area is not virtualized, so notes over 64 KiB are read-only and
the split preview stops at 24 KiB. Renaming a note does not update the
wikilinks that point to it. Open tabs are not restored.

## system-monitor

CPU, memory, load and processes of the machine it runs on.

```bash
cargo run --release -p system-monitor
```

- Charts of the last five minutes.
- A process table with sorting, search, a tree view and a details panel.
- Quit and force quit after a confirmation. Before a signal is sent, the app
  checks that the PID still belongs to the process with the same start time.
- Sampling every 1, 2, 5 or 10 seconds, or paused.
- Keys: Cmd/Ctrl+F searches, +T switches between tree and list, +P pauses,
  +Backspace quits the selected process, +/ lists all shortcuts.

Tests: `cargo test -p system-monitor` parses recorded output of Linux, macOS
and Windows, drives the window with fixed data, compares light and dark
snapshots in `system-monitor/tests/snapshots/system-monitor/`, and on Unix
sends signals to child processes it started itself. The window tests are skipped
without a GPU adapter; `RUI_REQUIRE_GPU=1` or `CI` turns that into a failure.

Limits: macOS does not list `kernel_task`. Windows reports no load average, and
the app shows no process owners there.

## More

Benchmark packages are described in [bench/README.md](../bench/README.md), gate
and test packages in [fixtures/README.md](../fixtures/README.md). The guide
[Loading data in the background](../docs/content/2.guide/data-fetching.md)
walks through how git-client talks to git.

To regenerate goldens after an intended visual change, run the tests of the app
with `RUI_UPDATE_SNAPSHOTS=1`.
