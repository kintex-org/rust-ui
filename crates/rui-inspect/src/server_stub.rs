//! Stub inspect server compiled when the debug-only transport is unavailable.

use std::fmt;
use std::net::SocketAddr;

use crate::InspectError;
use crate::backend::InspectBackend;
use crate::config::{InspectConfig, InspectLimits};

/// Handle to the local inspect server when the transport is not compiled in.
///
/// The real transport is gated on `debug_assertions` and the default
/// `server` feature. In release builds (or debug builds with the feature
/// disabled) this stub keeps the public API compiling while ensuring that no
/// transport code is linked into the binary. [InspectServer::start] returns
/// [InspectError::Disabled].
///
/// # Example
///
/// ```rust
/// use rui_inspect::{InspectConfig, InspectError, InspectServer};
///
/// let error = InspectServer::start(InspectConfig::new(0, "token"), || {})
///     .expect_err("release stub has no transport");
/// assert_eq!(error, InspectError::Disabled);
/// ```
pub struct InspectServer {
    config: InspectConfig,
    local_addr: SocketAddr,
}

impl InspectServer {
    /// Returns [InspectError::Disabled] because the transport is not compiled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{InspectConfig, InspectError, InspectServer};
    ///
    /// let result = InspectServer::start(InspectConfig::new(0, "token"), || {});
    /// assert_eq!(result.err(), Some(InspectError::Disabled));
    /// ```
    pub fn start<W>(config: InspectConfig, _waker: W) -> Result<Self, InspectError>
    where
        W: Fn() + Send + Sync + 'static,
    {
        let _ = config;
        Err(InspectError::Disabled)
    }

    /// Returns [InspectError::Disabled] because the transport is not compiled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{InspectConfig, InspectError, InspectLimits, InspectServer};
    ///
    /// let result = InspectServer::start_with_limits(
    ///     InspectConfig::new(0, "token"),
    ///     InspectLimits::default(),
    ///     || {},
    /// );
    /// assert_eq!(result.err(), Some(InspectError::Disabled));
    /// ```
    pub fn start_with_limits<W>(
        config: InspectConfig,
        _limits: InspectLimits,
        _waker: W,
    ) -> Result<Self, InspectError>
    where
        W: Fn() + Send + Sync + 'static,
    {
        let _ = config;
        Err(InspectError::Disabled)
    }

    /// Returns the configuration the stub was created with.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{InspectConfig, InspectServer};
    ///
    /// fn port(server: &InspectServer) -> u16 {
    ///     server.config().port
    /// }
    /// ```
    pub fn config(&self) -> &InspectConfig {
        &self.config
    }

    /// Returns the socket address, if one had been bound.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::InspectServer;
    ///
    /// fn port(server: &InspectServer) -> u16 {
    ///     server.local_addr().port()
    /// }
    /// ```
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Returns the configured base URL.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::InspectServer;
    ///
    /// fn url(server: &InspectServer) -> String {
    ///     server.base_url()
    /// }
    /// ```
    pub fn base_url(&self) -> String {
        self.config.base_url()
    }

    /// Does nothing because no transport thread exists.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{InspectBackend, InspectServer};
    ///
    /// fn pump<B: InspectBackend>(server: &mut InspectServer, backend: &mut B) -> usize {
    ///     server.poll(backend)
    /// }
    /// ```
    pub fn poll<B: InspectBackend>(&mut self, _backend: &mut B) -> usize {
        0
    }

    /// Does nothing because no transport thread exists.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::InspectServer;
    ///
    /// fn stop(server: &mut InspectServer) {
    ///     server.shutdown();
    /// }
    /// ```
    pub fn shutdown(&mut self) {}
}

impl Drop for InspectServer {
    fn drop(&mut self) {}
}

impl fmt::Debug for InspectServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InspectServer")
            .field("config", &self.config)
            .field("local_addr", &self.local_addr)
            .finish()
    }
}
