//! Local inspect and MCP server for rust-ui debug builds.
//!
//! The server exposes the same semantic tree the app uses: roles, names, state,
//! classes, computed layout, and source locations, plus tools to trigger input
//! through the normal event pipeline and to capture screenshots. It binds to
//! `127.0.0.1` only, requires a per-session bearer token on every request, and
//! is compiled only in debug builds.
//!
//! # Protocol and transport
//!
//! The inspect server implements MCP over the spec's **Streamable HTTP**
//! transport (single `POST /mcp` endpoint, one JSON-RPC 2.0 message per HTTP
//! request, `202 Accepted` without a body for notifications, `405 Method Not
//! Allowed` for `GET`/`DELETE` because no SSE stream is offered, and no
//! `Mcp-Session-Id` because the endpoint is stateless). The supported protocol
//! version is [PROTOCOL_VERSION] (`"2025-06-18"`); `2025-03-26` and
//! `2025-11-25` are also accepted during version negotiation and in the
//! optional `MCP-Protocol-Version` header. Supported MCP methods are
//! `initialize`, `notifications/initialized`, `ping`, `tools/list`, and
//! `tools/call`. Tool failures are reported as MCP tool results with
//! `isError: true`; JSON-RPC protocol errors use the standard codes (`-32700`
//! parse error, `-32600` invalid request, `-32601` method not found, `-32602`
//! invalid params, `-32603` internal error).
//!
//! # Backend and threading
//!
//! The UI tree is not `Send`. The server runs its own HTTP thread and hands
//! requests through a channel to the UI thread, which drains them with
//! [InspectServer::poll] and a [InspectBackend] implementation. A waker callback
//! supplied to [InspectServer::start] wakes the UI event loop. Every backend
//! request has a timeout. Requests whose caller timed out or shut down before
//! `poll` are skipped, and a response that arrives after its caller stopped
//! waiting is discarded; a request already executing on the UI thread when the
//! timeout fires may finish, but its result is dropped. [InspectBackend::wait_for]
//! is polled repeatedly without blocking the UI thread, is bounded by
//! [InspectLimits::max_wait_timeout_ms] (the tool schema advertises that maximum
//! and larger `timeout_ms` values are rejected with invalid params), and stops
//! when the client closes the connection.
//!
//! # Security
//!
//! Every request must present `Authorization: Bearer <token>`; tokens are
//! compared in constant time (including the full length) and generated from OS
//! randomness with [generate_token]. Startup rejects empty or short tokens
//! (under 16 bytes) with [InspectError::InvalidToken]. `Host` and optional
//! `Origin` headers must match the bound loopback address to block DNS
//! rebinding. Header size, body size, concurrent connections, and read time
//! are bounded by [InspectLimits]; rejected connections get a bounded 503
//! drain and a short linger after the answer, concurrent rejections are
//! capped, and repeated accept errors back off in a shutdown-interruptible
//! wait. Tokens never appear in `Debug`
//! output or error messages. Dropping or shutting down the server joins the
//! server thread and frees the port.
//!
//! # Debug-only build gate
//!
//! The transport modules are compiled only under
//! `#[cfg(all(debug_assertions, feature = "server"))]`, with `server` enabled
//! by default. Release builds (and debug builds with `--no-default-features`)
//! compile a small stub instead: [InspectServer::start] returns
//! [InspectError::Disabled] and no HTTP, protocol, or socket code is linked into
//! the binary. The facade must re-export this crate and call
//! [InspectServer::start] only behind `#[cfg(debug_assertions)]` (and its own
//! debug/inspect feature), and must not enable or call the server in release
//! builds.
//!
//! # Example
//!
//! ```rust
//! use rui_inspect::{InspectConfig, LogBuffer, LogKind, generate_token};
//!
//! let token = generate_token();
//! let config = InspectConfig::new(0, token);
//! assert_eq!(config.port, 0);
//! assert!(!format!("{:?}", config).contains(&config.token));
//!
//! let logs = LogBuffer::new(8);
//! let cursor = logs.cursor();
//! logs.push(LogKind::StyleWarning, "unknown class flx");
//! assert_eq!(logs.read_since(cursor, None).entries.len(), 1);
//! ```

mod backend;
mod config;
mod error;
mod logs;
mod token;
mod types;

#[cfg(all(debug_assertions, feature = "server"))]
mod http;
#[cfg(all(debug_assertions, feature = "server"))]
mod protocol;
#[cfg(all(debug_assertions, feature = "server"))]
mod util;

#[cfg(all(debug_assertions, feature = "server"))]
#[path = "server.rs"]
mod server;
#[cfg(not(all(debug_assertions, feature = "server")))]
#[path = "server_stub.rs"]
mod server;

// Linked so the M0 dependency graph is validated; the backend wiring reads the
// tree from the facade later.
use rui_core as _;

pub use backend::{BackendError, InspectBackend};
pub use config::{InspectConfig, InspectLimits};
pub use error::{
    InspectError, RUI9001_BIND_FAILED, RUI9002_UNAUTHORIZED, RUI9003_FORBIDDEN, RUI9004_TOO_LARGE,
    RUI9005_READ_TIMEOUT, RUI9006_CONNECTION_LIMIT, RUI9007_PROTOCOL, RUI9008_BACKEND_TIMEOUT,
    RUI9009_BACKEND_ERROR, RUI9010_WAIT_TIMEOUT, RUI9011_DISABLED, RUI9012_INVALID_TOKEN,
};
pub use logs::{LogBuffer, LogCursor, LogEntry, LogKind, LogLocation, LogsPage, LogsRequest};
pub use server::InspectServer;
pub use token::{constant_time_eq, generate_token};
pub use types::{
    Element, ModifierState, Point, Query, Rect, Screenshot, ScreenshotRequest, SetClassRequest,
    SetClassResult, SignalValue, SourceLocation, StateRequest, StateSnapshot, Target, TreeNode,
    TreeRequest, WaitForOutcome, Waited,
};

/// MCP protocol version supported by the inspect server.
///
/// # Example
///
/// ```rust
/// use rui_inspect::PROTOCOL_VERSION;
///
/// assert_eq!(PROTOCOL_VERSION, "2025-06-18");
/// ```
pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// HTTP path of the single MCP endpoint.
///
/// # Example
///
/// ```rust
/// use rui_inspect::MCP_PATH;
///
/// assert_eq!(MCP_PATH, "/mcp");
/// ```
pub const MCP_PATH: &str = "/mcp";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_reports_local_url_and_redacts_token() {
        let config = InspectConfig::new(9229, "secret");
        assert_eq!(config.base_url(), "http://127.0.0.1:9229");
        assert_eq!(config.token, "secret");
        let debug = format!("{config:?}");
        assert!(!debug.contains("secret"));
        assert!(debug.contains("redacted"));
    }

    #[test]
    fn errors_are_descriptive_and_carry_codes() {
        let unauthorized = InspectError::Unauthorized;
        assert!(unauthorized.to_string().contains("token"));
        assert_eq!(unauthorized.code(), RUI9002_UNAUTHORIZED);
        assert_eq!(
            InspectError::Bind(String::from("in use")).code(),
            RUI9001_BIND_FAILED
        );
        assert!(
            InspectError::Bind(String::from("in use"))
                .to_string()
                .contains("in use")
        );
        assert!(
            InspectError::Protocol(String::from("bad frame"))
                .to_string()
                .contains("bad frame")
        );
        assert_eq!(InspectError::Disabled.code(), RUI9011_DISABLED);
    }

    #[test]
    fn token_is_random_hex_and_compares_constant_time() {
        let token = generate_token();
        assert_eq!(token.len(), 64);
        assert!(token.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_ne!(token, generate_token());
        assert!(constant_time_eq(token.as_bytes(), token.as_bytes()));
        assert!(!constant_time_eq(token.as_bytes(), b"wrong"));
    }
}
