//! Error type and stable error codes of the inspect server (RUI9000–RUI9499).

use std::fmt;

/// The inspect server could not bind the local loopback port.
///
/// # Example
///
/// ```rust
/// use rui_inspect::RUI9001_BIND_FAILED;
///
/// assert_eq!(RUI9001_BIND_FAILED, "RUI9001");
/// ```
pub const RUI9001_BIND_FAILED: &str = "RUI9001";

/// A request did not present the session bearer token.
///
/// # Example
///
/// ```rust
/// use rui_inspect::RUI9002_UNAUTHORIZED;
///
/// assert_eq!(RUI9002_UNAUTHORIZED, "RUI9002");
/// ```
pub const RUI9002_UNAUTHORIZED: &str = "RUI9002";

/// A request failed the Host or Origin check against DNS rebinding.
///
/// # Example
///
/// ```rust
/// use rui_inspect::RUI9003_FORBIDDEN;
///
/// assert_eq!(RUI9003_FORBIDDEN, "RUI9003");
/// ```
pub const RUI9003_FORBIDDEN: &str = "RUI9003";

/// A request exceeded the configured header or body size limit.
///
/// # Example
///
/// ```rust
/// use rui_inspect::RUI9004_TOO_LARGE;
///
/// assert_eq!(RUI9004_TOO_LARGE, "RUI9004");
/// ```
pub const RUI9004_TOO_LARGE: &str = "RUI9004";

/// Reading a request from a slow or stalled client timed out.
///
/// # Example
///
/// ```rust
/// use rui_inspect::RUI9005_READ_TIMEOUT;
///
/// assert_eq!(RUI9005_READ_TIMEOUT, "RUI9005");
/// ```
pub const RUI9005_READ_TIMEOUT: &str = "RUI9005";

/// The concurrent connection limit was reached.
///
/// # Example
///
/// ```rust
/// use rui_inspect::RUI9006_CONNECTION_LIMIT;
///
/// assert_eq!(RUI9006_CONNECTION_LIMIT, "RUI9006");
/// ```
pub const RUI9006_CONNECTION_LIMIT: &str = "RUI9006";

/// The HTTP or JSON-RPC framing of a request was malformed.
///
/// # Example
///
/// ```rust
/// use rui_inspect::RUI9007_PROTOCOL;
///
/// assert_eq!(RUI9007_PROTOCOL, "RUI9007");
/// ```
pub const RUI9007_PROTOCOL: &str = "RUI9007";

/// The UI thread or backend did not answer a request within its timeout.
///
/// # Example
///
/// ```rust
/// use rui_inspect::RUI9008_BACKEND_TIMEOUT;
///
/// assert_eq!(RUI9008_BACKEND_TIMEOUT, "RUI9008");
/// ```
pub const RUI9008_BACKEND_TIMEOUT: &str = "RUI9008";

/// The backend returned an execution error for a tool call.
///
/// # Example
///
/// ```rust
/// use rui_inspect::RUI9009_BACKEND_ERROR;
///
/// assert_eq!(RUI9009_BACKEND_ERROR, "RUI9009");
/// ```
pub const RUI9009_BACKEND_ERROR: &str = "RUI9009";

/// A `wait_for` call exceeded its timeout argument.
///
/// # Example
///
/// ```rust
/// use rui_inspect::RUI9010_WAIT_TIMEOUT;
///
/// assert_eq!(RUI9010_WAIT_TIMEOUT, "RUI9010");
/// ```
pub const RUI9010_WAIT_TIMEOUT: &str = "RUI9010";

/// The server transport is unavailable because it was compiled for release.
///
/// # Example
///
/// ```rust
/// use rui_inspect::RUI9011_DISABLED;
///
/// assert_eq!(RUI9011_DISABLED, "RUI9011");
/// ```
pub const RUI9011_DISABLED: &str = "RUI9011";

/// The configured session token is empty or shorter than 16 bytes.
///
/// # Example
///
/// ```rust
/// use rui_inspect::RUI9012_INVALID_TOKEN;
///
/// assert_eq!(RUI9012_INVALID_TOKEN, "RUI9012");
/// ```
pub const RUI9012_INVALID_TOKEN: &str = "RUI9012";

/// Inspect server failure.
///
/// # Example
///
/// ```rust
/// use rui_inspect::InspectError;
///
/// let error = InspectError::Unauthorized;
/// assert!(error.to_string().contains("token"));
/// assert_eq!(error.code(), "RUI9002");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InspectError {
    /// Binding the local port failed.
    Bind(String),
    /// The client did not present the session token.
    Unauthorized,
    /// The Host or Origin header was rejected.
    Forbidden(String),
    /// A header, body, or count limit was exceeded.
    TooLarge(String),
    /// Reading a request timed out.
    ReadTimeout,
    /// The concurrent connection limit was reached.
    ConnectionLimit,
    /// Transport or protocol error.
    Protocol(String),
    /// The UI thread or backend did not answer in time.
    Timeout(String),
    /// The backend failed while executing a tool.
    Backend(String),
    /// A `wait_for` call timed out.
    WaitTimeout(String),
    /// The server transport is not available in this build.
    Disabled,
    /// The session token is empty or shorter than 16 bytes.
    InvalidToken(String),
}

impl InspectError {
    /// Returns the stable RUI error code for this failure.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::InspectError;
    ///
    /// assert_eq!(InspectError::Bind(String::from("busy")).code(), "RUI9001");
    /// assert_eq!(InspectError::Disabled.code(), "RUI9011");
    /// ```
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Bind(_) => RUI9001_BIND_FAILED,
            Self::Unauthorized => RUI9002_UNAUTHORIZED,
            Self::Forbidden(_) => RUI9003_FORBIDDEN,
            Self::TooLarge(_) => RUI9004_TOO_LARGE,
            Self::ReadTimeout => RUI9005_READ_TIMEOUT,
            Self::ConnectionLimit => RUI9006_CONNECTION_LIMIT,
            Self::Protocol(_) => RUI9007_PROTOCOL,
            Self::Timeout(_) => RUI9008_BACKEND_TIMEOUT,
            Self::Backend(_) => RUI9009_BACKEND_ERROR,
            Self::WaitTimeout(_) => RUI9010_WAIT_TIMEOUT,
            Self::Disabled => RUI9011_DISABLED,
            Self::InvalidToken(_) => RUI9012_INVALID_TOKEN,
        }
    }
}

impl fmt::Display for InspectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bind(message) => write!(f, "failed to bind inspect server: {message}"),
            Self::Unauthorized => f.write_str("missing or invalid session token"),
            Self::Forbidden(message) => write!(f, "forbidden inspect request: {message}"),
            Self::TooLarge(message) => write!(f, "inspect request too large: {message}"),
            Self::ReadTimeout => f.write_str("timed out reading inspect request"),
            Self::ConnectionLimit => f.write_str("inspect connection limit reached"),
            Self::Protocol(message) => write!(f, "inspect protocol error: {message}"),
            Self::Timeout(message) => write!(f, "inspect backend timed out: {message}"),
            Self::Backend(message) => write!(f, "inspect backend error: {message}"),
            Self::WaitTimeout(message) => write!(f, "inspect wait_for timed out: {message}"),
            Self::Disabled => f.write_str("inspect server is disabled in release builds"),
            Self::InvalidToken(message) => write!(f, "invalid inspect session token: {message}"),
        }
    }
}

impl std::error::Error for InspectError {}
