# Reference Apps

This folder holds the reference apps for the acceptance of v0.1. The root
`Cargo.toml` includes `apps/*` as workspace members; `registry/` remains
outside the workspace via `exclude`.

## Planned Apps

1. **Agent-Desktop** — slim app with project list and threads in the sidebar,
   chat view, input field, command palette and settings. Checks lists, text,
   overlays and keyboard operation.
2. **Editor-Shell** — prototype for the editor of engine with menu bar,
   dockable panels, `Viewport` with wgpu 3D scene and inspector with sliders
   and input fields. Checks viewport, context menus and performance.

## Existing Apps

### showcase

`cargo run -p showcase` opens the component catalog. The search finds examples
by name or category. "Reset" rebuilds the selected example and keeps search
and theme.

`cargo test -p showcase` checks the coverage of `registry/items/` and builds
all examples without GPU. With `RUI_REQUIRE_GPU=1 cargo test -p showcase` an
adapter is required for the render, interaction and snapshot tests. The tests
render each preview in both themes and compare the start page with the
reference images in `apps/showcase/tests/snapshots/`.

Register new registry entries in `apps/showcase/src/items.rs` and add them in
the catalog in `apps/showcase/src/main.rs` under the file name without
extension.

### agent-desktop

The first reference app lives in `apps/agent-desktop` (package
`agent-desktop`, start with `cargo run -p agent-desktop`). It uses exclusively
the facade `rui` and own small components:

- Sidebar with virtualized project list and virtualized thread list; the
  project "Stress test" carries 10,000 deterministically generated threads for
  the performance test. Threads have a context menu (Rename, Delete).
- Chat view with multi-line messages, code blocks in monospace, scrolling and
  automatic scrolling to the end.
- Input field (`TextArea`), Ctrl+Enter (Cmd+Enter on macOS) sends; a simulated
  agent answers character by character via timers on the tree clock (no
  network, no LLM).
- Command palette (Ctrl+K/Cmd+K) as modal dialog with filtering combobox.
- Settings dialog with Switch, Select and Tabs, including theme light/dark.
- Toasts after actions, tooltips on the icon buttons, continuous keyboard
  operation with roles and labels.

State is held in signals (`AppState`), the pure logic is unit-tested without
window and GPU. Tests under `apps/agent-desktop/tests/`: HeadlessApp
interaction tests, snapshot tests (light and dark, goldens under
`tests/snapshots/agent-desktop/`), and a test that scrolls the 10,000-row list
and checks that only visible rows are mounted. Update goldens with
`RUI_UPDATE_SNAPSHOTS=1 cargo test -p agent-desktop`; a real window smoke runs
with `RUI_SMOKE_FRAMES=5 cargo run -p agent-desktop`.

Note on the theme: the facade offers apps no runtime access to the dark flag
of the tree (which follows the system theme). The app therefore controls its
theme via its own signal and light/dark class pairs instead of `dark:`
variants; the settings switch really toggles this way.

## Acceptance

- Snapshot tests of both apps pass on Linux, macOS and Windows with the same
  tolerance.
- Scrolling through a list with 10,000 rows holds 120 fps on a 120 Hz display.
- 0 % CPU when idle, cold start under 200 ms.
- Orca, VoiceOver and Narrator operate the main flows.
- Japanese input via fcitx5 and ibus works in both apps.
- An agent completes a given UI task only via the MCP server, including
  verification per screenshot.

## notes-api

`apps/notes-api` is the example app for the asynchronous pattern: a note
client against a small JSON REST API (package `notes-api`, start with
`cargo run -p notes-api`). By default the app starts a local `MockServer` on
`127.0.0.1` with a random port and talks to it via the real `HttpApi` client
(HTTP/1.1 over `TcpStream`, only `http://`, TLS is out of scope for the
example); `NOTES_API_PORT` instead sets a fixed port for the local server (if
unset or empty the port remains random; an invalid or occupied port aborts
with a message), `NOTES_API_URL` points to an external server and takes
precedence.

- List view with search field (debounce 250 ms on the tree clock), paginated
  list that automatically loads the next page when scrolling to the end of the
  list ("Load more" in the footer remains as manual alternative), loading
  skeleton, empty and error state with retry.
- Detail view of the selected note, loaded via `resource`; blocking calls run
  on worker threads and come back to the UI thread via `SignalSender` or a
  oneshot channel (`src/worker.rs`).
- Generation counter discards outdated list responses; creating runs
  optimistically with rollback and toast, whereby the optimistic row respects
  the active search filter (same predicate as the server), deleting via an
  `AlertDialog`.
- Status bar with request counter, last latency and offline indicator;
  keyboard: Ctrl/Cmd+N (new), Ctrl/Cmd+F (focus search), Del (delete after
  confirmation).
- The API layer sits behind an `Api` trait: `HttpApi`, `MockServer`
  (deterministic data, configurable latency and error injection) and `FakeApi`
  for tests. Because of the dependency rules the app uses no `serde`, but a
  small own JSON reader/writer.

Tests: `cargo test -p notes-api` (unit tests for HTTP parser and JSON,
integration tests `MockServer`+`HttpApi` via loopback, HeadlessApp interaction
tests with `FakeApi` and collected jobs, snapshot tests light and dark).
Regenerate goldens: `RUI_UPDATE_SNAPSHOTS=1 cargo test -p notes-api --test
snapshot`. Window smoke: `RUI_SMOKE_FRAMES=5 cargo run -p notes-api`. The guide
[Loading data from an API](../docs/content/2.guide/data-fetching.md) explains the
pattern.

## Editor-Shell

`apps/editor-shell` is the prototype of a 3D editor: menu bar with submenus
and keyboard shortcuts (plus native platform menus via `App::on_menu`),
dockable panels (hierarchy left, inspector right, console/assets bottom) with
draggable splitters, tabs and show/hide, a central `Viewport` with wgpu 3D
scene (orbit camera by dragging/scrolling, selection via hierarchy or click)
and an inspector with sliders, number fields, switch and select, which are
bidirectionally bound to the selected object. Context menus offer Duplicate,
Delete, Rename and "Move to…" for panels; actions acknowledge with toasts,
help buttons carry tooltips.

Start: `cargo run -p editor-shell`
Tests: `cargo test -p editor-shell` (HeadlessApp interaction tests and
snapshot tests; GPU tests skip without adapter, `RUI_REQUIRE_GPU=1` forces
them)
Regenerate goldens: `RUI_UPDATE_SNAPSHOTS=1 cargo test -p editor-shell --test snapshot`
Window smoke: `RUI_SMOKE_FRAMES=5 cargo run -p editor-shell`

The scene logic (`src/scene.rs`) is separate from the UI and unit-tested; the
app depends only on the facade `rui`.

### window-story

`cargo run -p window-story` opens the window foundations story: a custom title
bar that is a drag region with a title and one normal button, text in the
bundled JetBrains Mono font (`Story Mono`, license in
`crates/rui-text/assets/JetBrainsMono-OFL.txt`) next to the default font, a
link-like button that opens `https://example.com`, and a scroll area with a
`sticky top-0` header. On macOS the window hides the title and positions the
native traffic lights, keeping the title bar content clear of them; Linux and
Windows disable decorations and render the registry `window-controls` item
plus resize edges that issue `WindowCommand::Resize`. The optional
`--traffic-light-y <px>` argument sets the macOS traffic light offset for
manual checks (default 10). Tests under `apps/window-story/tests/` render the
view headless and check the custom font, drag region, window commands, link,
sticky header, and frameless resize edges; regenerate docs with `cargo test -p
window-story`.

## Status

Available are `showcase` as component catalog, `hello` and `cube` as gate
apps, `agent-desktop` and `editor-shell` as reference apps and `perf` for the
performance measurements (see above). The acceptance runs at the end of v0.1.
