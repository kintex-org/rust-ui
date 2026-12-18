---
name: use-inspect
description: Control a running rust-ui app via the inspect server (MCP/JSON-RPC) — read the tree, click, type, check screenshots. Use when an app should be operated from the outside or verified automatically.
---

# Using Inspect

The inspect server exposes the semantic tree of a running app via MCP
(Streamable HTTP, `POST /mcp`) and plain JSON-RPC and executes inputs
through the normal event pipeline. Guide in the handbook:
[Inspect server](../../../docs/content/2.guide/inspect.md); contract:
[docs/content/5.reference/architecture.md](../../../docs/content/5.reference/architecture.md), section
"Inspect server".

## Steps

1. **Prepare the app.** Start a debug build with feature `inspect`
   (`rui = { path = "…/crates/rui", features = ["inspect"] }`) and
   `RUI_INSPECT=1` (random free port) or `RUI_INSPECT=<port>`.
   Release builds do not compile the server in.
2. **Read the connection file.** The app writes `url=` and `token=` into a
   file (0600 on Unix; `$TMPDIR/rui-inspect-<pid>.txt`, overridable
   with `RUI_INSPECT_FILE`). stdout names only URL and path, never the token.
3. **Connect.** MCP client on `http://127.0.0.1:<port>/mcp` with header
   `Authorization: Bearer <token>`; without a client an HTTP POST with
   JSON-RPC 2.0 suffices (`initialize`, `tools/list`, `tools/call`). Protocol
   version `2025-06-18`.
4. **Read the tree, resolve targets.** `tree` shows roles, names, classes,
   layout and source locations (including overlay layers); `query` filters by
   `role`, `name`, `text`, `test_id`. Targets for inputs are
   `{"kind":"query","query":{…}}` or `{"kind":"point","x":…,"y":…}`.
5. **Operate and verify.** `click`, `type`, `key`, `scroll`, `drag` act
   like real input; `screenshot` returns a PNG, `state` signal values,
   `set_class` replaces a class list live, `wait_for` waits for a
   state, `logs` reads panics and warnings. A complete flow is in
   [scripts/inspect_live_flow.py](../../../scripts/inspect_live_flow.py).
6. **Note the limits.** `set_class` patches all nodes with the same
   source location and parses against `Theme::default()`; `state` lists only
   tree-owner signals; error codes RUI8800/RUI8801 and RUI9001–RUI9012
   are in [docs/content/5.reference/error-codes.md](../../../docs/content/5.reference/error-codes.md).

## Example

Without a network, tests work directly via the backend trait on a
`HeadlessApp` (feature `inspect`, debug build). The example is `no_run`
because `HeadlessApp` needs a wgpu adapter. The hidden line
`# rui::debug_doctest! { … }` wraps the code in a doc-hidden
macro whose expansion in the linked rlib is chosen via `cfg(debug_assertions)`
(details in `crates/rui/src/inspect.rs`):

```rust,no_run
# rui::debug_doctest! {
use std::sync::Arc;
use rui::Size;
use rui::inspect::{HeadlessInspect, InspectBackend, LogBuffer, Query, TreeRequest};
use rui::test::HeadlessApp;
use rui::{div, text};

fn main() {
    let mut app = HeadlessApp::new(Size::new(320.0, 200.0), 1.0, div().child(text("Hi")))
        .expect("a wgpu adapter is available");
    let logs = Arc::new(LogBuffer::new(16));
    let mut backend = HeadlessInspect::new(&mut app, logs);
    let tree = backend.tree(&TreeRequest::default()).expect("tree");
    assert!(!tree.children.is_empty() || tree.role == "generic");
    let found = backend.query(&Query::new().text("Hi")).expect("query");
    assert_eq!(found.len(), 1);
}
# }
```

With `backend.serve(InspectConfig::new(0, generate_token()))` a real
server (`HeadlessInspectServer`) sits in front of it, which the test thread
polls — this is how the gate test `agent_completes_a_ui_task_via_mcp_only` in
`crates/rui/tests/gate_m3_m4.rs` runs the complete flow as a real
HTTP client.

## Verifying

```bash
RUI_INSPECT=1 RUI_INSPECT_FILE=/tmp/rui-inspect.txt cargo run -p <app>
python3 scripts/inspect_live_flow.py /tmp/rui-inspect.txt /tmp/rui-live.png
cargo test -p rui --features "inspect hot-reload"
```

In the rust-ui repository additionally `cargo fmt --all -- --check`,
`cargo clippy --workspace --all-targets -- -D warnings` and
`RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`. The examples
of this skill are compiled as doc tests via `crates/rui/src/guide_doctests.rs`.
