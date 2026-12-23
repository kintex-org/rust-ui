# Reference Apps

This folder holds the reference apps for the acceptance of v0.1. The root
`Cargo.toml` includes `apps/*` as workspace members; `registry/` remains
outside the workspace via `exclude`.

## Planned Apps

1. **Editor-Shell** — prototype for the editor of engine with menu bar,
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

## Status

Available are `showcase` as component catalog, and `editor-shell` and
`notes-api` as reference apps. Benchmark packages are described in
[bench/README.md](../bench/README.md), gate and test packages in
[fixtures/README.md](../fixtures/README.md). The acceptance runs at the end of
v0.1.
