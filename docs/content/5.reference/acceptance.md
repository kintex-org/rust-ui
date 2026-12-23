---
title: "Acceptance v0.1 (M5) — status, evidence, manual remaining checks"
order: 12
---

# Acceptance v0.1 (M5) — status, evidence, manual remaining checks

> Historical record; paths and commands name the locations of that time. Since
> then, `perf` moved to `bench/perf` and `bench-rui` to `bench/bench-rui`,
> `hello`, `cube` and `registry-fixture` moved to `fixtures/`, and
> `agent-desktop` was reduced to the streaming chat in `bench/chat` (package
> `chat`). Later, `editor-shell` and `notes-api` were removed; the apps that
> took their place are `git-client`, `notes` and `system-monitor` in `apps/`.

Status: 2026-12-18, integrated on `454a102` plus the changes made in this
acceptance run (notes-api: automatic reloading at the list end and
search filter with optimistic saving; MSRV fix of the workspace manifests;
link additions in README/llms.txt). Measured and checked on a
MacBook Pro (Mac18,1, Apple M6, macOS 27.3, Liquid Retina XDR with 120 Hz).
**Only macOS was actually executed.** Linux and Windows are not
passed, but open — see the manual instructions below.

v0.1 is accepted when both reference apps (`agent-desktop` and `editor-shell`)
meet these criteria on Linux, macOS, and Windows:

- Snapshot tests of both apps pass on all three systems with the same tolerance
- Scrolling through a list with 10,000 rows holds 120 fps on a 120 Hz display
- 0 % CPU when idle, cold start under 200 ms
- Orca, VoiceOver, and Narrator can operate the main flows
- Japanese input via fcitx5 and ibus works in both apps
- An agent completes a given UI task only via the MCP server, including verification per screenshot

"Met" means here: really executed on the named system and
with evidence. Everything else is "open".

## 1. Snapshot tests of both apps on all three systems

**Status: partially met (macOS yes, Linux/Windows open).**

- Evidence macOS: `cargo test --workspace` (debug) lets the snapshot suites
  of both reference apps run green — `apps/agent-desktop/tests/snapshot.rs`
  (2 tests, light/dark) and `apps/editor-shell/tests/snapshot.rs`
  (3 tests), each against the checked-in goldens with the shared
  tolerance from `rui::test::compare_images`. The same applies to `hello`
  and `notes-api`. Overall: 4497 tests passed, 0 failed.
- Open: the same run on a Linux device (Wayland and X11) and a
  Windows device. Instructions:

  ```bash
  # On the Linux resp. Windows device, in the repo root:
  cargo test -p agent-desktop --test snapshot
  cargo test -p editor-shell --test snapshot
  # Force GPU tests (instead of skipping), as in CI:
  RUI_REQUIRE_GPU=1 cargo test -p agent-desktop -p editor-shell
  ```

  The goldens must not be regenerated (`RUI_UPDATE_SNAPSHOTS=1` only
  after technical review of a deviation); a green run without
  the update environment variable is the evidence.

## 2. Scrolling through 10,000 rows holds 120 fps (120 Hz display)

**Status: met on macOS (ProMotion, 120 Hz); other systems open.**

- Measurement method: `apps/perf` in release windowed mode scrolls
  programmatically one row per frame through the virtualized list with
  10,000 rows (row height 32 px, overscan 3) and reports per frame
  `interval` (wall time incl. VSync waiting time) and `work` via
  `App::on_frame_stats`.
  Command: `./target/release/perf scroll 600`, 3 runs on 2026-12-18.
- Evidence (interval in ms, 599 frames per run):

  | Run | mean | p95 | p99 | max |
  | --- | --- | --- | --- | --- |
  | 1 | 8.335 | 9.278 | 9.556 | 13.138 |
  | 2 | 8.334 | 9.181 | 9.370 | 11.728 |
  | 3 | 8.334 | 9.128 | 9.321 | 11.479 |

  Mean 8.334 ms corresponds to 120.0 fps — the app holds the display
  cadence. p95/p99 lie about one interval above (occasionally suspended
  VSync), the max values (11.5–13.1 ms) are individual hiccups, not
  systematic dropouts. The display-independent pipeline work is shown
  by the headless release run
  (`cargo test --release -p perf --test perf -- --ignored --nocapture`):
  mean 322.5 µs, p95 440.3 µs, max 518.6 µs per scroll step — roughly
  one order of magnitude under the 8.33 ms budget. The bottleneck is
  the presentation (VSync), not the UI pipeline.
- Additional contract tests (run in `cargo test --workspace` with):
  `scrolling_mounts_only_the_visible_window` (with 10,000 rows,
  max. 40 rows remain mounted) and
  `scroll_frame_work_is_independent_of_list_length`.
- Open: repetition on Linux (Wayland/X11, various GPUs) and
  Windows. Instructions: release build `cargo build --release -p perf`,
  then `./target/release/perf scroll 600` on a 120 Hz display;
  considered evidenced is a mean interval ≤ 8.34 ms over at least
  600 frames.

## 3. 0 % CPU when idle, cold start under 200 ms

**Status: met on macOS; other systems open.**

- Idle, measurement method: `./target/release/perf idle 5` waits after
  3 s settle phase (Window Server lifecycle events) 5 s without input
  and counts frames and wakeups; the CPU time is sampled externally via
  `ps -p <PID> -o time=` at two points in time in the idle window (std
  has no portable CPU time API, no new dependency).
- Evidence (2 runs on 2026-12-18): `frames_during_idle: 0`,
  `wakeups_total: 4` (start and end timer); CPU time 0:00.12 → 0:00.13
  resp. 0:00.11 → 0:00.12, thus a difference of 10 ms over 3.5 s —
  exactly one resolution step of `ps`, thus ≤ 0.3 % CPU and within the
  measurement accuracy of "0 %". The strict contract (no frame, no
  wakeup with unchanged tree) is additionally tested headless
  (`idle_tree_renders_no_frames_and_reports_no_wakeup`).
- Cold start, measurement method: `./target/release/perf startup`
  measures process start to first rendered frame, 5 runs on 2026-12-18
  (quiet machine, load average ≈ 2.7, warm caches):

  | Run | 1 | 2 | 3 | 4 | 5 |
  | --- | --- | --- | --- | --- | --- |
  | startup_ms | 90.5 | 80.6 | 80.6 | 81.6 | 81.1 |

  All runs under the 200 ms budget; the first frame itself costs
  ≈ 7.9 ms. Honest limitation: under load and with cold caches the
  values can be significantly higher (earlier series: 166–227 ms quiet,
  216–312 ms under load, 405 ms very first run after a fresh build) —
  see `/reference/performance`.
- Open: repetition on Linux and Windows (same command).

## 4. Orca, VoiceOver, and Narrator operate the main flows

**Status: open (not executed).** The accessibility wiring is
automatically checked (AccessKit tree in the headless harness,
role/name/focus tests in `crates/rui/tests/` and the app tests), but
operation with real screen readers was not performed in this acceptance
run. Instructions per system:

- **macOS (VoiceOver):** `cargo run -p agent-desktop`, start VoiceOver
  with Cmd+F5, navigate through sidebar, chat, and input field with
  VO+arrow keys; expected: roles and labels (e.g. "New note", thread
  rows with title) are announced, buttons can be triggered with
  VO+space, focus follows keyboard operation. The same with
  `editor-shell` (menu bar, panels, inspector slider).
- **Linux (Orca):** under GNOME with `cargo run -p agent-desktop` resp.
  `editor-shell`; start Orca with Super+Alt+S, navigate with
  Orca+arrows; cross-check the AT-SPI tree via `accerciser`.
- **Windows (Narrator):** `cargo run -p agent-desktop` resp.
  `editor-shell`; start Narrator with Win+Ctrl+Enter, navigate with
  Caps+arrows; optionally check the UIA tree with Accessibility
  Insights.

## 5. Japanese input via fcitx5 and ibus in both apps

**Status: open (not executed; fcitx5/ibus are Linux IMEs and not
available on the measurement system).** The logic is automatically
checked (simulated Japanese/Chinese IME sequences, dead keys, and emoji
in `rui-text/tests/editor.rs` and `crates/rui/tests/text_input.rs`, all
green in the workspace run). The matrix on a real window is in
`/reference/ime-matrix` — every point is deliberately marked there
as not executed. Instructions: on a Linux device (GNOME or KDE, Wayland
and X11) install fcitx5 and ibus with Japanese input (Mozc/Anthy), start
both reference apps, and work through the points of the matrix
(preedit, commit, abort, undo grouping, password field, focus change,
IME release follows focus).

## 6. Agent task only via the MCP server, incl. screenshot verification

**Status: met on macOS (live evidence); other systems open.**

- Evidence (2026-12-18, agent-desktop, debug build with `rui/inspect`,
  real window): app started with
  `RUI_INSPECT=1 RUI_INSPECT_FILE=/tmp/m5-inspect-conn.txt
  ./target/debug/agent-desktop` (server on `127.0.0.1`, connection file
  with mode 0600), then controlled from a separate process exclusively
  via the MCP API:

  ```
  $ python3 scripts/inspect_live_flow.py /tmp/m5-inspect-conn.txt /tmp/m5-inspect-live.png
  initialize: rui-inspect 2025-06-18
  tree: 269 nodes, 3 thread rows
  query thread-row-2: 1 hits
  click thread-row-2: thread title from 'Renderer-Setup' to 'Snapshot-Toleranzen'
  type: composer content 'Hello from the gate test'
  send: 1 hits for the sent message
  screenshot: 2160x1440 PNG written to /tmp/m5-inspect-live.png
  logs: 0 entries
  FLOW OK
  ```

  The screenshot is a valid PNG (2160×1440 = 1080×720 logical at
  scale 2). The flow covers tree, query, click, type, send, screenshot,
  and logs — a given UI task (switch thread, write and send a message)
  completely via MCP. Additionally checked live: a request without a
  token is rejected with 401, a request with a wrong host header with
  403.
- The same flow is automated as a headless gate test
  (`crates/rui/tests/gate_m3_m4.rs`, "agent flow only via MCP") and runs
  in every `cargo test --workspace` with.
- Open: repetition on Linux and Windows (same commands).

## 7. Streaming-chat acceptance (milestone)

**Status: partially met — offscreen benchmark and headless contracts executed
on macOS; visible-window 120 Hz, Linux/Windows, input and assistive checks
open.**

Implemented in the existing `agent-desktop` app (no parallel chat app):

- Chat messages render through the registry Markdown item
  (`registry/items/markdown.rs`) with its sibling `code_block` and `table`
  modules included verbatim and only the existing `rui` features `markdown`,
  `code`, `code-all` and `icons` enabled. The app also mirrors its dark signal
  into the tree color scheme so semantic tokens in Markdown/code blocks follow
  the settings switch.
- The plain message `For`/anchor path was replaced by `VirtualList::reactive`
  with stable `Message.id` keys, `RowHeightMode::Measured`, `follow_end` tied
  to the auto-scroll setting and a `VirtualListHandle`. Growing answers stay
  at the end, upward scrolling releases following without a jump on later
  chunks, returning to the end resumes it, and the accessible follow status
  plus "Jump to latest" action call `scroll_to_end`. Text selection and the
  composer stay wired to the same state.
- Deterministic scenario in `apps/agent-desktop/src/scenario.rs`: 1,000
  messages with stable ids and a streamed Markdown answer of 6,149 words (long
  variant; short 584 words) with fenced code blocks, fixed seed, explicit chunk
  boundaries, and `append`/`finish`/`reset` operations driven by the demo
  (`--scenario` / `RUI_SCENARIO=1`), tests and benchmark.
- Headless contract tests in `apps/agent-desktop/tests/streaming_chat.rs`
  cover scenario size/determinism, bounded mounted rows and tree size, stable
  row and Markdown block node ids, append/finish/reset, follow_end growth,
  scroll-up release without jumps, scroll-to-end resume and Jump to latest,
  accessible follow/at_end status, Markdown/fenced-code rendering, text
  selection, composer send, and virtual-clock cancellation of `schedule_demo`
  callbacks after reset/finish. State tests cover streaming plain-text copies
  matching the displayed source prefix and ordinary composer reply prefixes.
  Existing interaction, virtual-list, sidebar, palette, toast and snapshot
  tests remain green; light/dark goldens were regenerated for the intentional
  Markdown/status UI change and inspected.
- Offscreen benchmark `cargo run --release -p agent-desktop --bin bench_chat`
  (Taffy/Parley/wgpu, 1200×800 scale 2; `render_us` includes render submission
  plus `device.poll(wait_indefinitely)`) emitted JSON with scenario size, chunk
  index, word/message counts, mounted rows/nodes, frame/work timings and
  follow/offset observations. Final summary (current host, no visible window):
  short early `frame_us_mean` 5156.3 / late 3959.7 (ratio 0.77); long early
  3027.0 / late 10295.4 (ratio 3.40), late `tree_us_mean` 7366.4,
  `render_us_mean` 2622.5, `frame_us_p95` 18612.2, mounted rows 4–9. The run
  exposed and fixed an O(blocks × document) clone in registry Markdown
  (late `event_us` dropped from ~15.5–16.7 ms to ~0.45–0.71 ms). The reactive
  path still scans the block list per block (`ids` O(B) plus per-block O(B)
  lookups), so it remains superlinear in block count; details are in
  [performance](/reference/performance).
- Open/not met: no visible-window 120 Hz measurement was run, and the late
  long-answer append frame in the offscreen release run is ~15.9–17.4 ms
  (`frame_us_p95` 18.6 ms), above one 8.33 ms frame, because registry Markdown
  relies on the engine's documented root layout rebuild (no block-local
  layout/paint invalidation) and the reactive block lookups are not yet
  indexed incrementally. Real Linux/Windows, physical keyboard/layouts, screen
  readers, IME and real GPU/window checks were not run in this milestone.

## Supplementary M5 checks (mandatory program from AGENTS.md)

All actually executed on the measurement system (macOS), state after the
changes of this acceptance run:

| Check | Command | Result |
| --- | --- | --- |
| Format | `cargo fmt --all -- --check` | ok |
| Clippy | `cargo clippy --workspace --all-targets -- -D warnings` | ok, 0 warnings |
| Tests | `cargo test --workspace` | 4497 passed, 0 failed, 14 ignored, 0 GPU skips |
| Tests with GPU requirement | `RUI_REQUIRE_GPU=1 cargo test --workspace` | 4497 passed, 0 failed, identical |
| Docs | `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` | ok, 0 warnings |
| Build | `cargo build --workspace` and `--release` | ok |
| Dependencies (script) | `python3 scripts/check-dependencies.py` | ok (423/460 transitive, budget kept) |
| Dependencies (deny) | `cargo deny --all-features --locked check` | ok (advisories, bans, licenses, sources) |
| MSRV 1.98 | `cargo +1.98.0 check --workspace --all-targets --locked` | ok (after manifest fix, see below) |
| Features combined | `cargo test -p rui --all-features` (inspect + hot-reload) | 29 suites ok |
| Inspect in release | `cargo test --release -p rui` (complete) and `--test inspect_release` | complete run green (450 passed, 0 failed, incl. doctests); `release_build_has_no_inspect_server` ok — no server code in release |
| Inspect crate in release | `cargo test --release -p rui-inspect` | green (99 passed, 0 failed; before 20 failed server tests), incl. positive disabled-stub tests |
| Profile matrix of the inspect doctests | `CARGO_PROFILE_DEV_DEBUG=0 cargo test -p rui --doc` / `CARGO_PROFILE_RELEASE_DEBUG=1 cargo test --release -p rui` | Dev without debug info: 160 doctests passed (debug API without debug info intact); release with debug info: 450 passed, 0 failed |
| Window smoke tests | `RUI_SMOKE_FRAMES=5 ./target/debug/<app>` | hello, agent-desktop, editor-shell, notes-api, bench-rui, cube: all exit 0 |
| Hot reload revert | contained in the workspace run | `revert_restores_the_baseline_render`, `source_back_at_baseline_reverts_the_overrides`, `partial_revert_*` among others ok |

### Cross-checks for Windows and Linux (no runtime evidence)

In addition to the host runs (macOS), cross-checks were executed on
2026-12-18. **`cargo check` only compiles, it links and starts nothing —
these runs are compile evidence for the target code, no runtime
tests.** Installed targets: `aarch64-apple-darwin` (host),
`x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu` (rustup 1.100.1).
No system packages were installed.

**Windows (`x86_64-pc-windows-msvc`):**
`cargo check --workspace --all-targets --locked --target x86_64-pc-windows-msvc`
→ **Exit 0**. All 21 workspace members checked (evidence via the
368 `.rmeta` artifacts under `target/x86_64-pc-windows-msvc/`,
including facade `rui` and `rui-template`; the display "Compiling"
instead of "Checking" with `rui` came from the package's intermediate
build script). 0 errors. Initially 4 warnings, the two named ones
pre-existing and only in the test code of `cargo-rui` on the Windows
target: unused import `std::process::Command`
(`cli/cargo-rui/tests/bundle_targets.rs:8`, usage lies in
`#[cfg(unix)]` blocks) and unused function `valid_png_1x1`
(`cli/cargo-rui/tests/bundle.rs:66`, only usage in the
`#[cfg(target_os = "macos")]` function `prepare_hello_config`). Both
fixed with matching cfg gates (`#[cfg(unix)]` on the import,
`#[cfg(target_os = "macos")]` on the function); the repeated
cross-check has since been **warning-free** (exit 0, 0 warnings). For
`cargo check` no MSVC linker is needed (no linking), the
Windows-specific paths in `rui-platform` (`native.rs`) were thus
compiled for the first time — without findings.

**Linux (`x86_64-unknown-linux-gnu`):**
`cargo check --workspace --all-targets --locked --target x86_64-unknown-linux-gnu`
→ **Exit 101**, with exactly one native cause: the build script of
`yeslogic-fontconfig-sys 6.0.2` aborts because pkg-config is not
configured for cross-compilation (missing sysroot,
`PKG_CONFIG_SYSROOT_DIR`/`PKG_CONFIG_PATH`). The chain is `rui-text` →
`fontique 0.14` (default feature `system`, Linux system font backend) →
`yeslogic-fontconfig-sys` → C library fontconfig. Installing the
sysroot afterwards was not commissioned and has not happened here.

Green-checked pure-Rust subset (each `--all-targets --locked`, exit 0):
`rui-core`, `rui-style`, `rui-template`, `rui-macros`, `rui-layout`,
`rui-inspect`, `cargo-rui`, `rui-render` (wgpu/ash), `rui-platform`
(winit, muda without default features, tray-icon/ksni, arboard,
accesskit_unix, smithay-client-toolkit, zbus — all pure Rust) as well as
`rui-primitives` in the lib-only check. `rui-primitives` fails in the
`--all-targets` run only via its **dev dependency** `rui-test`
(harness tests) on the same fontconfig cause; the production graph is
clean (lib-only check: exit 0).

Blocked (all with the same single cause, no code error): `rui-text`
(production dependency fontique) and transitively `rui-test`, `rui`,
`hello`, `cube`, `agent-desktop`, `editor-shell`, `notes-api`, `perf`,
`bench-rui`, `registry-fixture`. Their target-side code could not be
compile-checked on this machine; the evidence remains reserved for the
real Linux devices (sections 1–3).

### Fixed finding: MSRV manifests

`cargo +1.98.0 check --workspace` initially failed: member manifests set
`default-features = false` on workspace dependencies whose root
declaration did not contain that (`rui-template` in `rui-macros`,
`muda`/`tray-icon`/`objc2-app-kit`/`objc2-foundation`/
`smithay-client-toolkit` in `rui-platform`) — Cargo 1.98 rejects this
override form, newer Cargo versions accept it. Fixed at the cause:
`default-features = false` now stands in the root declarations
(`Cargo.toml`), the members inherit resp. unlock needed features
additively (`features = ["source-scan"]` in `rui` and `hello`). The
resolved feature matrix is functionally unchanged (no code keys on
`cfg(feature = "default")`; only `source-scan` gates code), `Cargo.lock`
is unchanged, and both toolchains (1.98 and current stable) build the
workspace green.

### Fixed finding: release doctests of the debug-only inspect API

`cargo test --release -p rui` initially failed on 14 doctests of the
debug-only inspect API (`HeadlessInspect` among others in
`crates/rui/src/inspect/backend.rs`, one block each in
`/guide/inspect` and `.agents/skills/use-inspect/SKILL.md`).
Cause: Cargo compiles doctests also under `--release` with activated
debug assertions (rustdoc default, verified per probe doctest and flag
comparison of the rustdoc invocations in dev and release — the
invocations are identical, only the linked rlib differs). A
`#[cfg(debug_assertions)]` protection in the examples can therefore not
work; the doctest session sees the cfg in both modes as true.

A first fix via a build script cfg (`rui_debug_api`, coupled to the
build script environment variable `DEBUG`) was discarded in review:
`DEBUG` mirrors in Cargo the **debug info** of the profile, not the
debug assertions — with `CARGO_PROFILE_DEV_DEBUG=0` the fix would have
silently taken the debug doctests out of the collection, with
`CARGO_PROFILE_RELEASE_DEBUG=1` it would have compiled them in release
against an API-less rlib. (Empirically checked: Cargo does set for build
scripts `CARGO_CFG_DEBUG_ASSERTIONS` with the actual cfg, but every
build script solution requires additional production gates that change
the original API.)

**Final solution — on the example side, without production gates:** The
gates in `crates/rui/src/inspect.rs` and `crates/rui/src/app.rs` are
again exactly the original ones (`#[cfg(debug_assertions)]` resp.
`#[cfg(all(debug_assertions, feature = "inspect"))]`), the build script
is removed. Instead, the 14 debug-only examples enclose their code with
`rui::debug_doctest! { … }`, a `#[doc(hidden)]` macro from
`crates/rui/src/inspect.rs`, whose **expansion in the linked rlib** is
chosen per `cfg(debug_assertions)`: debug rlibs pass the tokens through
(example compiles against the real API), release rlibs expand to an
empty `main`. The doctest session does not see the difference — the rlib
does. No `ignore`, no unlocking of inspect in release, original API
unchanged.

Effect (all runs actually executed):

- **Dev:** unchanged — 160 doctests passed, all 14 debug examples
  compile against the real API.
- **Release:** 450 passed, 0 failed (before 14 errors); the 12 backend
  doctests continue to be collected and compile per macro as an empty
  `main`, the two markdown blocks likewise.
- **Profile matrix:** `CARGO_PROFILE_DEV_DEBUG=0` (dev without debug
  info, debug assertions on): 160 doctests passed — the debug API
  continues to exist without debug info. `CARGO_PROFILE_RELEASE_DEBUG=1`
  (release with debug info, debug assertions off): 450 passed,
  0 failed — exactly the configuration at which the discarded `DEBUG`
  fix would have failed.
- **`cargo doc`:** unchanged — `cargo doc -p rui --features inspect`
  documents `HeadlessInspect`/`HeadlessInspectServer` as before; the
  macro is `#[doc(hidden)]`.

### Fixed finding: rui-inspect server tests in release

`cargo test --release -p rui-inspect` failed on 20 integration tests in
`crates/rui-inspect/tests/server.rs` that want to start a real server —
in release the stub delivers `InspectError::Disabled` by design. Fixed
with the crate-wide gate `#![cfg(all(debug_assertions,
feature = "server"))]` in `tests/server.rs` (pattern like
`crates/rui/tests/inspect.rs`) and a new positive test
`crates/rui-inspect/tests/disabled_stub.rs`, gated on
`not(all(debug_assertions, feature = "server"))`: it runs exactly in the
configurations in which the stub is active (release, or builds without
the `server` feature), and checks `InspectServer::start` →
`Err(InspectError::Disabled)` as well as code `RUI9011` and message
text. Result: `cargo test --release -p rui-inspect` green (99 passed,
0 failed; before 20 failed), `cargo test -p rui-inspect` in dev
continues green (21 server tests run), and
`cargo test -p rui-inspect --no-default-features` green (stub doctests
and the new stub tests run there).

## Security review (M5, point 3)

Checked on the code, state of this run — no findings that required a
change:

- **Inspect server** (`crates/rui-inspect`, `crates/rui/src/inspect/`):
  binds firmly to `127.0.0.1`; host and origin headers are checked
  against the local address (protection against DNS rebinding); bearer
  token from 32 random bytes (`getrandom`), comparison in constant time,
  minimum length enforced; token redacted in `Debug` outputs,
  connection file with 0600, token does not appear in logs; resource
  limits (header/body size, connections, timeouts); transport only under
  `#[cfg(all(debug_assertions, feature = "server"))]` — release builds
  link a stub that delivers `InspectError::Disabled` (tested by
  `inspect_release.rs`, see above). Live cross-checked: 401 without
  token, 403 with wrong host.
- **Registry download** (`cli/cargo-rui/src/fetch.rs`): only `https`
  (plus `http` on loopback), userinfo/whitespace tricks rejected;
  redirects validated hop-wise (no https→http downgrade, no redirect
  from remote to loopback — SSRF protection, max. 5 hops); `curl` with
  `-q` (no curlrc), `--globoff`, protocol allowlist, `--max-filesize`
  and size-limited pipe read (4 MiB).
- **Path handling** (`cli/cargo-rui/src/paths.rs`): double checking —
  syntactically (no absolute paths, no `..`, no drive letters,
  backslashes, or control characters) and on the filesystem side
  (canonicalized lowest existing ancestor must remain in the project
  root — symlink escape tested).
- **Dev server (hot reload)** (`cli/cargo-rui/src/dev/`): binds to
  `127.0.0.1:0`, token authentication, length-limited frames.
- **unsafe**: workspace lint `unsafe_code = "deny"`; only two isolated
  modules with documented exception — `rui-platform/src/native.rs`
  (OS glue, every block with SAFETY comment about
  handle/thread/lifetime) and `rui-test/src/story_section.rs` (linker
  section access, contract in `/reference/architecture`); plus the from
  edition 2024 required `unsafe(link_section)` attributes in the macros.

## What was changed in the code in this acceptance run

1. **notes-api: automatic reloading at the list end**
   (`apps/notes-api/src/widgets.rs`, `list_panel.rs`): new wrapper
   `LoadMoreOnScrollEnd` subscribes to the reactive scroll metrics of
   the list container and calls `AppState::load_more()` when the user
   scrolls close to the content end. "Load more" remains as a manual
   alternative; `load_more()` catches running requests and the list end
   itself (no duplicate requests), appending under the viewport leaves
   the scroll offset unchanged (no position jump). Regression test
   `scrolling_to_the_list_end_loads_the_next_page` in
   `apps/notes-api/tests/interaction.rs` (with negative evidence:
   without the wrapper it fails).
2. **notes-api: search filter with optimistic saving**
   (`apps/notes-api/src/state.rs`): `AppState::matches_query` replicates
   the server predicate; the optimistic row only appears on filter
   match, a saved note that no longer matches the filter leaves the
   list. Three unit tests in `state.rs`.
3. **MSRV fix of the workspace manifests** (see above).
4. **Docs/links**: `README.md` and `llms.txt` now link `notes-api`,
   `bench-rui` as well as the guides `data-fetching` and `navigation`;
   `apps/README.md` and `/guide/data-fetching` describe the
   automatic reloading and the search filter.
