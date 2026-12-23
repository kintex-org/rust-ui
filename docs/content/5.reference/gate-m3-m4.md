---
title: "Gate report M3/M4"
order: 11
---

# Gate report M3/M4

> Historical record; paths and commands name the locations of that time. Since
> then, `hello`, `cube` and `registry-fixture` moved to `fixtures/`, and
> `agent-desktop` was reduced to the streaming chat in `bench/chat` (package
> `chat`), without its sidebar, command palette and settings. Later,
> `editor-shell` and `notes-api` were removed; the apps that took their place
> are `git-client`, `notes` and `system-monitor` in `apps/`.

Integration gate for the milestones M3 (primitives, overlays) and M4 (cargo-rui,
reference registry, hot reload, inspect server). Status: branch `agent/swift-willow`,
updated 2026-12-18 (Fixed 3: hot reload revert).

## What was checked and how

### 1. Cross-feature integration tests (`crates/rui/tests/gate_m3_m4.rs`, new)

- **Registry components together:** dialog, dropdown-menu, select, tooltip, toast
  and the app-shell block (along with its dependencies button and input) are
  included verbatim from `registry/items/` — the same pattern as
  `apps/registry-fixture` — and rendered together in a HeadlessApp.
  Asserts: no panic, screenshot via the real render pipeline, all
  components findable via semantic queries (name/text/role).
  So that the sources compile in the rui test crate, the new
  `crates/rui/theme.toml` only creates the missing color tokens (`overlay`, `popover`,
  `popover-foreground`, light/dark) over the defaults; all other tokens
  keep their default values, existing tests are unchanged.
- **Agent flow only via MCP:** inspect backend for a HeadlessApp, login
  with the session token like a real client (loopback HTTP, bearer token,
  401 without token). The complete flow runs exclusively via
  JSON-RPC `tools/call`: tree → query (button by role and label) → click →
  type into a text field → open dialog via its trigger → screenshot →
  logs. The resulting UI state is asserted via inspect queries
  (counter read "1", input field holds the typed text, dialog is
  findable per role `dialog`, screenshot delivers a PNG, logs deliver an
  entries page). This covers the acceptance criterion "An agent completes a
  UI task only via the MCP server".
- **Hot reload + inspect:** A class patch via the hot reload path
  (`patches_for` + `HotUpdate::apply`, the same route as `cargo rui dev`)
  must be visible in the inspect tree — patched classes and texts appear,
  baseline values have disappeared.
- **cargo-rui end to end** (`cli/cargo-rui/tests/cli.rs`, extended instead of
  duplicated): `init`, then `add` of all 10 components and both blocks in
  one project, `cargo check --offline` against the local workspace path,
  then `screenshot button` via the registry stories. GPU-dependent parts
  skip without an adapter (error with `CI`/`RUI_REQUIRE_GPU`); no test
  needs the network, no `#[ignore]` necessary.

### 2. Live run with a real window (macOS)

**Inspect flow** (commands and outputs verbatim):

```
$ cargo build -p agent-desktop --features rui/inspect
$ RUI_INSPECT=1 RUI_INSPECT_FILE=/tmp/rui-gate-inspect.txt ./target/debug/agent-desktop
rust-ui: inspect server on http://127.0.0.1:49950 (session token in /tmp/rui-gate-inspect.txt)
$ ls -l /tmp/rui-gate-inspect.txt
-rw------- 1 user wheel 98 … /tmp/rui-gate-inspect.txt     # mode 0600
$ python3 scripts/inspect_live_flow.py /tmp/rui-gate-inspect.txt /tmp/rui-gate-live.png
initialize: rui-inspect 2025-06-18
tree: 269 nodes, 3 thread rows
query thread-row-2: 1 hits
click thread-row-2: thread title from 'Renderer-Setup' to 'Snapshot-Toleranzen'
type: composer content 'Hello from the gate test'
send: 1 hits for the sent message
screenshot: 2160x1440 PNG written to /tmp/rui-gate-live.png
logs: 0 entries
FLOW OK
```

The script `scripts/inspect_live_flow.py` (new, Python stdlib only) reads
URL and token from the connection file and drives tree, query, click on a
sidebar thread, writing and sending a message, screenshot, and logs from a
separate process. The screenshot is a valid PNG (2160×1440 = 1080×720
logical at scale 2). The process was terminated via process control
(SIGTERM); an `osascript` quit does not reach the winit event loop. There
were no panics in the log. Without `RUI_SMOKE_FRAMES`, as required.

**Hot reload in the running window** under `cargo rui dev` (with
temporarily added default feature `inspect = ["rui/inspect"]` in
`apps/agent-desktop/Cargo.toml`, reverted afterwards so that the dev build
also contains inspect):

```
$ cd apps/agent-desktop
$ RUI_INSPECT=1 RUI_INSPECT_FILE=/tmp/rui-gate-dev-inspect.txt ../../target/debug/cargo-rui dev --poll 300
cargo rui dev: building `agent-desktop` with feature rui/hot-reload …
cargo rui dev: app started
rust-ui: inspect server on http://127.0.0.1:50186 (session token in /tmp/rui-gate-dev-inspect.txt)
```

Baseline via inspect: `thread-row-1` with class `flex h-8 …`, height
32 px. Edit in `src/sidebar.rs` (`THREAD_ROW`: `h-8` → `h-10`), after ~3 s
via inspect with **unchanged URL** (no restart): class `flex h-10 …`,
height 40 px. Dev log exactly once:
`apps/agent-desktop/src/sidebar.rs: 1 patch(es) applied`; app log:
`hot reload …: 1 applied, 0 without target, 0 unsupported`. Afterwards
the edit was reverted and the session ended; `apps/` is again pristine
(`git diff` empty).

### 3. Doc fixes (`/reference/architecture`)

- `apps/*` status line now lists hello, cube, agent-desktop, editor-shell
  and perf instead of only hello and cube.
- "Parallel start" added: with active inspect, `poll_inspect` joins the
  renderer initialization already at the first tool call.
- Further outdated M3/M4 lines: the smoke window bullet now also names
  agent-desktop and editor-shell; the registry line describes the
  reference registry (10 components, 2 blocks); the forward-looking
  M4 wording about the CLI ("From M4 …") is now in the present tense.

## Found bugs

**Fixed 1 — Window inspect delivered a completely hidden tree.**
The first live run showed: `tree` delivered 269 nodes, all with
`hidden=true`, every query 0 hits. Cause: the window backend collected
accessibility nodes only from frames that its own pump drove. The app had
already consumed the initial tree in its own `redraw`; its incremental
updates never reached the inspect map. Also frames driven by the app
itself (timers, real inputs) left the map stale. Fix
(`crates/rui/src/inspect/backend.rs`, `crates/rui/src/app.rs`): the first
pump marks all nodes access-dirty, so that the first frame outputs the
whole tree again; additionally the app runner merges every redraw update
into the inspect map (`WindowInspect::merge_access_update`). Two
regression tests (`window_poll_sees_the_tree_after_the_app_framed_it`,
`merged_app_frames_keep_the_window_map_current`) — both provably red
without the fix, green with the fix; the live run above is the proof on a
real window.

**Fixed 2 — `cargo rui dev` sent the same content again at every poll.**
Since the build baseline never advanced, the session sent the same diff
again at every poll period and the app applied the same patches
repeatedly (log spam every 300 ms, inflated final statistics). Fix
(`cli/cargo-rui/src/dev.rs`): the session remembers the last sent content
per file and skips repetitions. Regression test
`identical_content_is_not_sent_again` (provably red without the fix);
verified live: exactly one patch line instead of continuous spam.

**Fixed 3 — Hot reload revert was not propagated.** If a file was reset
to the build baseline, the app never learned of it:
`watch::Baseline::diff` filtered out baseline-equal files, the app side
did not enqueue `Unchanged` updates and never emptied the override table
(value patches mutate node bindings destructively). Observed live: after
revert to `h-8`, the app continued to show `h-10` (height 40) until
restart. Fix in three parts:

- **rui-core** (`crates/rui-core/src/hot_patch.rs`): new method
  `UiTree::replace_hot_overrides_for_file(file, patches)` with replace
  semantics per file — the value patches recorded for the file are first
  applied inversely (nodes return to baseline values) and removed from
  the table, afterwards the new patches are applied and recorded. An
  empty patch set restores the baseline state without restart, identical
  patches are a no-op, overrides of other files remain untouched.
  Replace instead of incremental is necessary because every update
  checks the file content against the build baseline and thus also
  correctly maps partial reversals of multiple changes to the same file.
- **App transport** (`crates/rui/src/hot_reload/dev.rs`):
  `serve_connection` now also enqueues `Unchanged` updates (only
  `SyntaxError` keeps the last state); `poll` calls
  `replace_hot_overrides_for_file` with separator-resolved file name and
  only passes on non-empty reports.
- **CLI** (`cli/cargo-rui/src/dev/watch.rs`, `cli/cargo-rui/src/dev.rs`):
  `Baseline::diff` takes the session's `sent` map and reports a file
  that has returned to the baseline state exactly once with identical
  sides — the app answers `Unchanged` and takes back the overrides.

Regression tests: 3 unit tests in `hot_patch.rs` (baseline restoration
while preserving other files, partial reversal, no-op with identical
patches), 1 loopback integration test
`source_back_at_baseline_reverts_the_overrides` in
`crates/rui/tests/hot_reload_dev.rs` (provably red without both fix
halves), 1 GPU test `revert_restores_the_baseline_render` in
`crates/rui/tests/hot_reload.rs` (revert delivers a pixel-equal baseline
capture), 1 watch test `diff_reports_a_file_back_at_baseline_once`, 2 CLI
session tests (`revert_to_baseline_is_sent_once`,
`partial_revert_sends_the_remaining_content`).

**Verified live** (agent-desktop under `cargo rui dev --poll 300` with
inspect, RUI_INSPECT=1, row heights queried via MCP): baseline
`project-row-1`/`thread-row-1` = 28/32 px → both edits (`PROJECT_ROW`
h-7→h-9, `THREAD_ROW` h-8→h-10) = 36/40 px → partial revert (only
`PROJECT_ROW` back to h-7) = 28/40 px (thread remains patched) → full
revert (`THREAD_ROW` back to h-8) = **28/32 px, baseline classes, same
URL, no restart, 0 log entries**. Dev log exactly three sends for three
changes (`2 patch(es) applied`, `1 patch(es) applied`,
`no template change`) — no endless sends. `apps/` afterwards again
pristine.

## Test counts

- New tests: 3 in `crates/rui/tests/gate_m3_m4.rs`, 1 E2E in
  `cli/cargo-rui/tests/cli.rs`, 2 regression tests in
  `crates/rui/src/inspect/backend.rs`, 1 regression test in
  `cli/cargo-rui/src/dev.rs` — all green, the bug tests provably red
  without the respective fix.
- For fixed 3 (hot reload revert): 3 unit tests in
  `crates/rui-core/src/hot_patch.rs`, 1 loopback test in
  `crates/rui/tests/hot_reload_dev.rs` (provably red without both fix
  halves), 1 GPU test in `crates/rui/tests/hot_reload.rs` (pixel-equal
  baseline capture after revert), 1 watch test in
  `cli/cargo-rui/src/dev/watch.rs`, 2 session tests in
  `cli/cargo-rui/src/dev.rs` — all green.
- `RUI_REQUIRE_GPU=1 cargo test --workspace`: **135 suites, 4354 passed,
  0 failed, 14 ignored** (exit 0; state 7a4c98c plus revert fix,
  contains the tests of the merged sibling branch).
- `cargo test -p rui --features inspect`, `--features hot-reload`,
  `--features "inspect hot-reload"`: all exit 0 (each 468 passed,
  0 failed; due to dev-dependency feature unification the integration
  tests run in all variants with both features).

## Check suite (all green)

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | OK |
| `cargo clippy --workspace --all-targets -- -D warnings` | OK |
| `cargo clippy -p rui --all-targets` with `inspect`, `hot-reload`, both | OK |
| `RUI_REQUIRE_GPU=1 cargo test --workspace` | 4354 passed, 0 failed |
| `cargo test -p rui` with the three feature combinations | OK |
| `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` (+ 3 feature variants) | OK |
| `cargo build --workspace` | OK |
| `python3 scripts/check-dependencies.py` | OK (423/460 transitive packages) |
| `cargo deny --all-features --locked check` | advisories/bans/licenses/sources ok |
| `RUI_SMOKE_FRAMES=5` agent-desktop and editor-shell | both exit 0 |

## Merge

`agent/lucky-harbor` (7a4c98c) already contained all previous commits of
`agent/swift-willow`; `git merge agent/lucky-harbor` ran as fast-forward
onto 7a4c98c — no conflicts, no merge commit necessary.

## Known limits

- `set_class` (inspect) patches all nodes with the same source location
  and parses against `Theme::default()` — project-own tokens are thus
  not patchable.
- `state` only lists signals of the tree owner; signals in component
  child owners or signals created before the mount do not appear.
- Windows and Linux are unverified (only macOS ran); screen readers
  (Orca, VoiceOver, Narrator) and real IME input (fcitx5, ibus, TSF,
  Pinyin) are unverified.
- A dev update replaces the overrides of its file (intended semantics):
  it also takes back `set_class` overrides that inspect has set on nodes
  of this file. `ClassText` patches act globally via the literal text;
  the reversal is symmetric.
- Terminating a window process from outside (SIGTERM) does not clean up
  the token file (drop does not run) — on regular window closing it is
  removed.
- The live runs ran on a GPU Mac; CI without an adapter skips the GPU
  tests as intended (resp. aborts with `RUI_REQUIRE_GPU`).
