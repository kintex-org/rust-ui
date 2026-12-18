---
title: "Inspect server"
order: 14
---

# Inspect server

The inspect server makes a running rust-ui app controllable for agents: it
exposes the semantic element tree (roles, names, states, classes,
computed layout, source locations) via MCP and JSON-RPC and executes
inputs through the same event pipeline that a real mouse and keyboard
use. Tests and agents thus speak the same language (`rui::test`
mirrors the tools as a `Command` API).

Contract and architecture are in
[architecture](/reference/architecture) in the section "Inspect server
(`rui-inspect`)"; the error codes in
[error-codes](/reference/error-codes) (RUI8800–RUI8801, RUI9001–RUI9012).

## Enabling

Three conditions must come together:

1. **Debug build.** Release builds do not compile the server in; the
   transport is then a stub that reports `RUI9011` (`Disabled`).
2. **Feature `inspect`.** The app activates it in its `Cargo.toml`:

   ```toml
   [dependencies]
   rui = { path = "../rust-ui/crates/rui", features = ["inspect"] }
   ```

3. **Environment variable `RUI_INSPECT`.** The app starts the server at
   window start only if the variable is set:

   | Value | Meaning |
   | --- | --- |
   | not set, empty, `0`, `false`, `off`, `no` | server off |
   | `1`, `true`, `on`, `yes` | free random port |
   | a port number (e.g. `9229`) | fixed port |

   ```bash
   RUI_INSPECT=1 cargo run -p my-app
   ```

   An invalid value is reported on stderr and ignored.

## Connection file and token

At start the app creates a session token (64 hex characters from 32 bytes
of OS randomness) and writes URL and token exactly once into a
**connection file**:

- Path: `RUI_INSPECT_FILE`, otherwise `$TMPDIR/rui-inspect-<pid>.txt`,
- Format: lines `url=…` and `token=…`,
- under Unix with mode **0600** (only the owner may read).

stdout names only URL and file path, never the token. If writing the file
fails, the server does not start rather than giving away the token. When
the window is closed regularly the file is deleted; a process killed from
outside (e.g. SIGTERM) does not clean it up.

## Security model

- **Loopback only:** the server binds exclusively to `127.0.0.1`.
- **Token mandatory:** every request needs `Authorization: Bearer <token>`;
  the comparison runs in constant time. A missing or wrong token is
  answered with HTTP 401 (`RUI9002`).
- **DNS rebinding protection:** `Host` must be `127.0.0.1:<port>` or
  `localhost:<port>`, a present `Origin` header matching accordingly,
  otherwise HTTP 403 (`RUI9003`).
- **Limits:** header and body size, concurrent connections, read time
  and backend wait time are limited via `InspectLimits` (RUI9004–RUI9006,
  RUI9008).
- **Release builds it out:** without `debug_assertions` there is no socket-,
  HTTP- or protocol code in the binary.
- The token never appears in `Debug` outputs, logs or error messages.

## Connecting: MCP and plain JSON-RPC

The server speaks **MCP over streamable HTTP** with a single endpoint
`POST /mcp`: one JSON-RPC 2.0 message per HTTP request, no batch. The
protocol version is `2025-06-18`; `2025-03-26` and `2025-11-25` are
accepted during negotiation as well. The endpoint is stateless (no
`Mcp-Session-Id`): it answers notifications with `202 Accepted` without
body, `GET`/`DELETE` with `405`. Supported methods: `initialize`,
`notifications/initialized`, `ping`, `tools/list`, `tools/call`.

An MCP client enters URL and token as headers, for example:

```json
{
  "mcpServers": {
    "rui-inspect": {
      "url": "http://127.0.0.1:49950/mcp",
      "headers": {
        "Authorization": "Bearer <token-from-the-connection-file>"
      }
    }
  }
}
```

Without an MCP client, plain JSON-RPC over HTTP suffices — the same
endpoint, the same methods:

```bash
TOKEN=$(grep '^token=' /tmp/rui-inspect.txt | cut -d= -f2)
curl -s http://127.0.0.1:49950/mcp \
  -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"tree","arguments":{}}}'
```

Tool errors come back as an MCP tool result with `isError: true` and
`{code, message}` in the text content; protocol errors use the
JSON-RPC standard codes (`-32700`, `-32600`, `-32601`, `-32602`, `-32603`).

## Tools

`tools/list` yields JSON schemata for all twelve tools:

| Tool | Arguments | Effect |
| --- | --- | --- |
| `tree` | `max_depth` (optional) | Semantic tree with roles, names, classes, layout and source locations; overlay layers (dialogs, menus, toasts) appear as a second root branch under a wrapper node (id 0, role `window`). |
| `query` | `role`, `name`, `text`, `test_id` | Visible elements in document order, filtered by accessibility role, name, text or test ID. |
| `click` | `target` | Click on the center of an element resolved by query or an absolute point, through the normal event pipeline. |
| `type` | `text` | Types text as character keyboard events into the focused element. |
| `key` | `key`, `modifiers` (optional) | Presses and releases a key (names like `Enter`, `Escape`, `Tab`), optionally with Shift/Ctrl/Alt/Meta/CapsLock. |
| `scroll` | `target`, `dx`, `dy` | Scrolls at an element or point by a delta in logical pixels. |
| `drag` | `from`, `to`, `steps` (default 4) | Presses at `from`, moves in steps and releases at `to`. |
| `screenshot` | `element` (optional) | PNG of the window or of an element resolved by query, as an MCP `image` block (Base64, `image/png`). |
| `state` | `path` (optional) | Reactive signal values, optionally filtered by path (see limits below). |
| `set_class` | `target`, `class` | Replaces the complete class list of an element and yields screenshot plus metadata (see limits below). |
| `wait_for` | `query`, `timeout_ms` | Waits until the query hits exactly one element; maximum is `InspectLimits::max_wait_timeout_ms` (default 60,000 ms), larger values are rejected with `-32602`, timeout with `RUI9010`. Does not block the UI thread. |
| `logs` | `cursor`, `limit` (optional) | Reads panics, style warnings and accessibility warnings from a ring buffer; `next_cursor` for reading on, overwritten entries are reported in `dropped`. |

`target` is either `{"kind":"query","query":{…}}` or
`{"kind":"point","x":…,"y":…}`.

## Example flow

The script [scripts/inspect_live_flow.py](https://github.com/kintex-org/rust-ui/blob/main/scripts/inspect_live_flow.py)
(only Python stdlib) drives a running app exactly like this — against
`apps/agent-desktop` with `RUI_INSPECT=1`:

```bash
RUI_INSPECT=1 RUI_INSPECT_FILE=/tmp/rui-inspect.txt cargo run -p agent-desktop
python3 scripts/inspect_live_flow.py /tmp/rui-inspect.txt /tmp/rui-live.png
```

The flow that script and gate test
([crates/rui/tests/gate_m3_m4.rs](https://github.com/kintex-org/rust-ui/blob/main/crates/rui/tests/gate_m3_m4.rs),
test `agent_completes_a_ui_task_via_mcp_only`) drive together:

1. `initialize` with `protocolVersion: "2025-06-18"` — yields
   `serverInfo` and the negotiated version.
2. `tools/call` `tree` — the tree lists the app; the script counts the
   thread rows of the sidebar (`test_id` from `thread-row-`).
3. `tools/call` `query` with `{"test_id":"thread-row-2"}` — exactly one hit.
4. `tools/call` `click` with target query on the same row — the thread title
   changes; the script checks before/after via a repeated `tree`.
5. `tools/call` `click` on the composer, then `type` with
   `{"text":"Hello from the gate test"}` — `query` on the composer shows
   the typed text as `value`.
6. `tools/call` `click` on send — `query` with `{"text":"Hello from the
   gate test"}` finds the sent message in the chat.
7. `tools/call` `screenshot` — PNG block, the script decodes it and checks
   the dimensions.
8. `tools/call` `logs` — entries page of the ring buffer.

The gate test drives the same flow as a real HTTP client against a
`HeadlessInspectServer` and additionally checks that a request **without**
token is rejected with HTTP 401.

## Inspect in tests with `HeadlessApp`

`HeadlessInspect` (feature `inspect`, debug build) wraps a
`&mut HeadlessApp` and implements `InspectBackend` without network: inputs
run as the same pointer/key events as in `rui-test`, the app pumps frames
itself. `serve(config)` puts a real server in front
(`HeadlessInspectServer`); the test thread polls, a client thread speaks
HTTP. The example is `no_run`, because `HeadlessApp` needs a wgpu adapter.
The hidden line `# rui::debug_doctest! { … }` encloses the code with a
doc-hidden macro whose expansion in the linked rlib is chosen via
`cfg(debug_assertions)` (details in `crates/rui/src/inspect.rs`):
in debug builds the example compiles against the real backend API, in
release runs the macro expands to an empty `main`:

```rust,no_run
# rui::debug_doctest! {
use std::sync::Arc;
use rui::Size;
use rui::inspect::{HeadlessInspect, InspectConfig, LogBuffer, generate_token};
use rui::test::HeadlessApp;
use rui::{div, text};

fn main() {
    let mut app = HeadlessApp::new(Size::new(320.0, 200.0), 1.0, div().child(text("Hi")))
        .expect("a wgpu adapter is available");
    let logs = Arc::new(LogBuffer::new(16));
    let backend = HeadlessInspect::new(&mut app, logs);
    let mut server = backend
        .serve(InspectConfig::new(0, generate_token()))
        .expect("inspect server");
    server.poll();
    assert!(server.base_url().starts_with("http://127.0.0.1:"));
    server.shutdown();
}
# }
```

Without a server you work directly via the trait `InspectBackend`
(`tree`, `query`, `click`, …) on the `HeadlessInspect` value. Token
generation and configuration can also be checked without GPU:

```rust
use rui::inspect::{InspectConfig, generate_token};

fn main() {
    let token = generate_token();
    assert_eq!(token.len(), 64);
    let config = InspectConfig::new(0, token);
    assert_eq!(config.base_url(), "http://127.0.0.1:0");
    assert!(!format!("{config:?}").contains(&config.token));
}
```

## Combination with `cargo rui dev`

Inspect and hot reload complement each other in the same window:
`cargo rui dev` enables the feature `hot-reload` at build time; with
additionally activated `inspect` and set `RUI_INSPECT` the app starts the
inspect server along under `cargo rui dev`. Class changes that the dev
server reloads are immediately visible in the `tree` tool — at
**unchanged URL**, without restart. If you reset a file to the build state
(entirely or only partly), the next update replaces the overrides of this
file: classes and texts return to the baseline state without restart,
overrides of other files and the remaining UI state are preserved.
Conversely, `set_class` patches via the same hot reload mechanics that
`cargo rui dev` uses. Guide to `cargo rui dev`: [Hot reload](/guide/hot-reload).

## Known limits

- **`set_class` patches all nodes with the same source location.** Class
  patches address via the compiled source position; list elements from one
  `view!` site are therefore recolored together. The new class text parses
  against `Theme::default()` — project-owned tokens from `theme.toml`
  are thus not patchable.
- **`state` only lists tree-owner signals.** Signals in component child
  owners or signals created before the mount are not enumerable via the
  public core API and do not appear in the snapshot.
- **A dev update replaces the overrides of its file.** The file content is
  authoritative under `cargo rui dev`: an update for file F also takes
  back `set_class` overrides that inspect set on nodes from F.
- **Error codes:** `RUI8800` if the `set_class` target lacks a source
  location (build nodes with `view!` or set `.source_location(...)`);
  `RUI8801` if the class text does not parse or no mounted node hits the
  patch address — parser diagnoses are in the message and as a style
  warning in the log buffer.
- **`hover`, `advance_time` and `set_dark_mode`** from `rui::test` are not
  exposed as inspect tools; the virtual clock only controls tests.
