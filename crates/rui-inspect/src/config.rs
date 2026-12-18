//! Inspect server configuration and resource limits.

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Configuration of the local inspect server.
///
/// The server always binds to `127.0.0.1`; only the port and the session token
/// are configurable. The `Debug` implementation redacts the token.
///
/// # Example
///
/// ```rust
/// use rui_inspect::InspectConfig;
///
/// let config = InspectConfig::new(9229, "session-token");
/// assert_eq!(config.base_url(), "http://127.0.0.1:9229");
/// assert!(!format!("{:?}", config).contains("session-token"));
/// ```
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InspectConfig {
    /// TCP port on `127.0.0.1`; `0` asks the operating system for a free port.
    pub port: u16,
    /// Per-session bearer token required on every request.
    pub token: String,
}

impl InspectConfig {
    /// Creates a configuration for the given port and session token.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::InspectConfig;
    ///
    /// let config = InspectConfig::new(9229, String::from("token"));
    /// assert_eq!(config.token, "token");
    /// ```
    pub fn new(port: u16, token: impl Into<String>) -> Self {
        Self {
            port,
            token: token.into(),
        }
    }

    /// Returns the base URL for the configured port.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::InspectConfig;
    ///
    /// assert_eq!(InspectConfig::new(0, "t").base_url(), "http://127.0.0.1:0");
    /// ```
    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
}

impl fmt::Debug for InspectConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InspectConfig")
            .field("port", &self.port)
            .field("token", &"<redacted>")
            .finish()
    }
}

/// Resource limits enforced by the inspect server transport.
///
/// Durations are given in milliseconds so the limits stay serialisable and easy
/// to configure in tests without wall-clock sleeps.
///
/// # Example
///
/// ```rust
/// use rui_inspect::InspectLimits;
///
/// let limits = InspectLimits::default();
/// assert_eq!(limits.max_connections, 32);
/// assert!(limits.read_timeout() > limits.request_timeout() / 10);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InspectLimits {
    /// Maximum size of the request line and all headers in bytes.
    pub max_header_bytes: usize,
    /// Maximum `Content-Length` of a request body in bytes.
    pub max_body_bytes: usize,
    /// Maximum number of concurrent client connections.
    pub max_connections: usize,
    /// Time budget for reading one complete HTTP request.
    pub read_timeout_ms: u64,
    /// Time budget for the UI thread to answer one backend request.
    pub request_timeout_ms: u64,
    /// Maximum accepted `timeout_ms` argument of the `wait_for` tool.
    pub max_wait_timeout_ms: u64,
}

impl Default for InspectLimits {
    fn default() -> Self {
        Self {
            max_header_bytes: 16 * 1024,
            max_body_bytes: 1024 * 1024,
            max_connections: 32,
            read_timeout_ms: 5_000,
            request_timeout_ms: 5_000,
            max_wait_timeout_ms: 60_000,
        }
    }
}

impl InspectLimits {
    /// Returns the read timeout as a `Duration`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::time::Duration;
    /// use rui_inspect::InspectLimits;
    ///
    /// let limits = InspectLimits { read_timeout_ms: 250, ..InspectLimits::default() };
    /// assert_eq!(limits.read_timeout(), Duration::from_millis(250));
    /// ```
    pub fn read_timeout(&self) -> Duration {
        Duration::from_millis(self.read_timeout_ms)
    }

    /// Returns the backend request timeout as a `Duration`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::time::Duration;
    /// use rui_inspect::InspectLimits;
    ///
    /// let limits = InspectLimits { request_timeout_ms: 400, ..InspectLimits::default() };
    /// assert_eq!(limits.request_timeout(), Duration::from_millis(400));
    /// ```
    pub fn request_timeout(&self) -> Duration {
        Duration::from_millis(self.request_timeout_ms)
    }

    /// Returns the maximum `wait_for` timeout as a `Duration`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::time::Duration;
    /// use rui_inspect::InspectLimits;
    ///
    /// let limits = InspectLimits { max_wait_timeout_ms: 1_500, ..InspectLimits::default() };
    /// assert_eq!(limits.max_wait_timeout(), Duration::from_millis(1_500));
    /// ```
    pub fn max_wait_timeout(&self) -> Duration {
        Duration::from_millis(self.max_wait_timeout_ms)
    }
}
