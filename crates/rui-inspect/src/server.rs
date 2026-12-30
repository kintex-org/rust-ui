//! Running inspect server: HTTP transport, security checks, MCP dispatch, and
//! channel hand-over to the UI thread.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io::Read;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::backend::{BackendError, InspectBackend};
use crate::config::{InspectConfig, InspectLimits};
use crate::http::{self, HttpError, HttpRequest, write_response};
use crate::logs::LogsPage;
use crate::protocol::{
    self, JsonRpcError, JsonRpcMessage, MCP_PATH, RpcFailure, SUPPORTED_PROTOCOL_VERSIONS, ToolCall,
};
use crate::token::{MIN_TOKEN_LEN, constant_time_eq};
use crate::types::{
    Element, Query, Screenshot, SetClassResult, StateSnapshot, TreeNode, WaitForOutcome, Waited,
};
use crate::{
    InspectError, RUI9002_UNAUTHORIZED, RUI9003_FORBIDDEN, RUI9004_TOO_LARGE, RUI9005_READ_TIMEOUT,
    RUI9006_CONNECTION_LIMIT, RUI9007_PROTOCOL, RUI9008_BACKEND_TIMEOUT, RUI9010_WAIT_TIMEOUT,
};

/// How long a pending `wait_for` sleeps between non-blocking backend checks.
const WAIT_FOR_RETRY_INTERVAL: Duration = Duration::from_millis(10);

/// Maximum time a rejection worker spends draining before answering 503.
const REJECT_DEADLINE: Duration = Duration::from_millis(250);

/// How long a rejection worker keeps reading after the 503, so a client that
/// is still sending receives the answer before the socket closes.
const REJECT_LINGER: Duration = Duration::from_millis(100);

/// Maximum number of rejected connections served with 503 concurrently.
const MAX_CONCURRENT_REJECTIONS: usize = 8;

/// Initial backoff when `accept` fails repeatedly.
const ACCEPT_BACKOFF_INITIAL: Duration = Duration::from_millis(10);

/// Upper bound of the accept error backoff.
const ACCEPT_BACKOFF_MAX: Duration = Duration::from_millis(250);

/// Response payload returned by the UI thread for one backend request.
enum BackendOutput {
    Tree(TreeNode),
    Query(Vec<Element>),
    Done,
    Screenshot(Screenshot),
    State(StateSnapshot),
    SetClass(SetClassResult),
    WaitFor(WaitForOutcome),
    Logs(LogsPage),
}

enum UiResponse {
    Ok(BackendOutput),
    Err(BackendError),
}

struct UiRequest {
    id: u64,
    call: ToolCall,
}

struct UiState {
    shutdown: bool,
    pending: HashSet<u64>,
    responses: HashMap<u64, UiResponse>,
}

struct Shared {
    config: InspectConfig,
    addr: SocketAddr,
    limits: InspectLimits,
    waker: Box<dyn Fn() + Send + Sync + 'static>,
    state: Mutex<UiState>,
    cv: Condvar,
    sender: Mutex<Sender<UiRequest>>,
    next_id: AtomicU64,
    next_connection: AtomicU64,
    active: Mutex<HashMap<u64, TcpStream>>,
    rejected: Mutex<HashMap<u64, TcpStream>>,
}

impl Shared {
    fn lock_state(&self) -> std::sync::MutexGuard<'_, UiState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock_sender(&self) -> std::sync::MutexGuard<'_, Sender<UiRequest>> {
        self.sender
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock_active(&self) -> std::sync::MutexGuard<'_, HashMap<u64, TcpStream>> {
        self.active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock_rejected(&self) -> std::sync::MutexGuard<'_, HashMap<u64, TcpStream>> {
        self.rejected
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn begin_shutdown(&self) {
        let mut state = self.lock_state();
        state.shutdown = true;
        state.pending.clear();
        state.responses.clear();
        self.cv.notify_all();
    }

    fn is_shutdown(&self) -> bool {
        self.lock_state().shutdown
    }

    fn is_pending(&self, id: u64) -> bool {
        let state = self.lock_state();
        !state.shutdown && state.pending.contains(&id)
    }

    fn abandon(&self, id: u64) {
        let mut state = self.lock_state();
        state.pending.remove(&id);
        state.responses.remove(&id);
    }

    fn complete(&self, id: u64, response: UiResponse) {
        let mut state = self.lock_state();
        if state.shutdown || !state.pending.contains(&id) {
            return;
        }
        state.responses.insert(id, response);
        self.cv.notify_all();
    }

    fn close_connections(&self) {
        let mut active = self.lock_active();
        for (_, stream) in active.drain() {
            let _ = stream.shutdown(Shutdown::Both);
        }
        let mut rejected = self.lock_rejected();
        for (_, stream) in rejected.drain() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    /// Waits up to `duration` or until shutdown. Returns `true` on shutdown.
    fn wait_retry(&self, duration: Duration) -> bool {
        let deadline = Instant::now() + duration;
        let mut state = self.lock_state();
        loop {
            if state.shutdown {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let (guard, _) = self
                .cv
                .wait_timeout(state, deadline.saturating_duration_since(now))
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state = guard;
        }
    }
}

enum UiCallError {
    Backend(BackendError),
    Timeout(String),
    Shutdown,
    Disconnected,
    ClientDisconnected,
}

fn client_disconnected(stream: &TcpStream) -> bool {
    let mut byte = [0u8; 1];
    match stream.peek(&mut byte) {
        Ok(0) => true,
        Ok(_) => false,
        Err(error) => matches!(
            error.kind(),
            std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::BrokenPipe
                | std::io::ErrorKind::NotConnected
        ),
    }
}

fn call_ui(
    shared: &Shared,
    call: ToolCall,
    timeout: Duration,
    disconnect: Option<&TcpStream>,
) -> Result<BackendOutput, UiCallError> {
    let id = shared.next_id.fetch_add(1, Ordering::SeqCst);
    {
        let mut state = shared.lock_state();
        if state.shutdown {
            return Err(UiCallError::Shutdown);
        }
        state.pending.insert(id);
    }
    {
        let sender = shared.lock_sender();
        if sender.send(UiRequest { id, call }).is_err() {
            shared.abandon(id);
            return Err(UiCallError::Disconnected);
        }
    }
    (shared.waker)();

    let deadline = Instant::now() + timeout;
    loop {
        if let Some(stream) = disconnect
            && client_disconnected(stream)
        {
            shared.abandon(id);
            return Err(UiCallError::ClientDisconnected);
        }
        let mut state = shared.lock_state();
        if let Some(response) = state.responses.remove(&id) {
            state.pending.remove(&id);
            return match response {
                UiResponse::Ok(output) => Ok(output),
                UiResponse::Err(error) => Err(UiCallError::Backend(error)),
            };
        }
        if state.shutdown {
            state.pending.remove(&id);
            return Err(UiCallError::Shutdown);
        }
        let now = Instant::now();
        if now >= deadline {
            state.pending.remove(&id);
            state.responses.remove(&id);
            return Err(UiCallError::Timeout(String::from(
                "UI thread did not answer the request before the timeout",
            )));
        }
        let mut wait = deadline.saturating_duration_since(now);
        if disconnect.is_some() {
            wait = wait.min(WAIT_FOR_RETRY_INTERVAL);
        }
        let (guard, _) = shared
            .cv
            .wait_timeout(state, wait)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        drop(guard);
    }
}

enum ToolFailure {
    Backend { code: &'static str, message: String },
    Rpc(JsonRpcError),
}

impl From<UiCallError> for ToolFailure {
    fn from(error: UiCallError) -> Self {
        match error {
            UiCallError::Backend(error) => Self::Backend {
                code: error.code,
                message: error.message,
            },
            UiCallError::Timeout(message) => Self::Rpc(JsonRpcError::internal_error(format!(
                "{RUI9008_BACKEND_TIMEOUT}: {message}"
            ))),
            UiCallError::Shutdown => Self::Rpc(JsonRpcError::internal_error(format!(
                "{RUI9008_BACKEND_TIMEOUT}: inspect server is shutting down"
            ))),
            UiCallError::Disconnected => Self::Rpc(JsonRpcError::internal_error(format!(
                "{RUI9008_BACKEND_TIMEOUT}: UI thread request channel is closed"
            ))),
            UiCallError::ClientDisconnected => {
                Self::Rpc(JsonRpcError::internal_error("client disconnected"))
            }
        }
    }
}

fn run_tool(shared: &Shared, call: ToolCall, stream: &mut TcpStream) -> Result<Value, ToolFailure> {
    match call {
        ToolCall::WaitFor { query, timeout_ms } => run_wait_for(shared, query, timeout_ms, stream),
        other => {
            let output = call_ui(shared, other, shared.limits.request_timeout(), None)?;
            Ok(render_output(output)?)
        }
    }
}

fn render_output(output: BackendOutput) -> Result<Value, ToolFailure> {
    match output {
        BackendOutput::Tree(tree) => Ok(protocol::tool_result(
            vec![protocol::text_content(
                serde_json::to_string(&tree).unwrap_or_else(|_| String::from("null")),
            )],
            false,
        )),
        BackendOutput::Query(elements) => Ok(protocol::tool_result(
            vec![protocol::text_content(
                json!({ "result": "query", "elements": elements }).to_string(),
            )],
            false,
        )),
        BackendOutput::Done => Ok(protocol::tool_result(
            vec![protocol::text_content(
                json!({ "result": "done" }).to_string(),
            )],
            false,
        )),
        BackendOutput::Screenshot(screenshot) => Ok(protocol::tool_result(
            vec![protocol::image_content(&screenshot)],
            false,
        )),
        BackendOutput::State(snapshot) => Ok(protocol::tool_result(
            vec![protocol::text_content(
                serde_json::to_string(&snapshot).unwrap_or_else(|_| String::from("null")),
            )],
            false,
        )),
        BackendOutput::SetClass(result) => {
            let metadata = json!({
                "result": "set_class",
                "element_id": result.element_id,
                "class": result.class,
                "width": result.screenshot.width,
                "height": result.screenshot.height
            });
            Ok(protocol::tool_result(
                vec![
                    protocol::image_content(&result.screenshot),
                    protocol::text_content(metadata.to_string()),
                ],
                false,
            ))
        }
        BackendOutput::Logs(page) => Ok(protocol::tool_result(
            vec![protocol::text_content(
                serde_json::to_string(&page).unwrap_or_else(|_| String::from("null")),
            )],
            false,
        )),
        BackendOutput::WaitFor(_) => Err(ToolFailure::Rpc(JsonRpcError::internal_error(
            "unexpected wait_for output outside wait_for",
        ))),
    }
}

fn run_wait_for(
    shared: &Shared,
    query: Query,
    timeout_ms: u64,
    stream: &mut TcpStream,
) -> Result<Value, ToolFailure> {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(1)));
    let started = Instant::now();
    let deadline = started
        .checked_add(Duration::from_millis(timeout_ms))
        .unwrap_or(started + Duration::from_secs(365 * 24 * 60 * 60));
    loop {
        if client_disconnected(stream) {
            return Err(ToolFailure::Rpc(JsonRpcError::internal_error(
                "wait_for cancelled: client disconnected",
            )));
        }
        let output = call_ui(
            shared,
            ToolCall::WaitFor {
                query: query.clone(),
                timeout_ms,
            },
            shared.limits.request_timeout(),
            Some(stream),
        )?;
        match output {
            BackendOutput::WaitFor(WaitForOutcome::Matched(element)) => {
                let elapsed = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
                let waited = Waited {
                    element,
                    elapsed_ms: elapsed,
                };
                return Ok(protocol::tool_result(
                    vec![protocol::text_content(
                        json!({
                            "result": "waited",
                            "element": waited.element,
                            "elapsed_ms": waited.elapsed_ms
                        })
                        .to_string(),
                    )],
                    false,
                ));
            }
            BackendOutput::WaitFor(WaitForOutcome::Pending) => {
                let now = Instant::now();
                if now >= deadline {
                    return Err(ToolFailure::Backend {
                        code: RUI9010_WAIT_TIMEOUT,
                        message: format!("wait_for exceeded {timeout_ms} ms for {query}"),
                    });
                }
                let wait = deadline
                    .saturating_duration_since(now)
                    .min(WAIT_FOR_RETRY_INTERVAL);
                if shared.wait_retry(wait) {
                    return Err(ToolFailure::Rpc(JsonRpcError::internal_error(format!(
                        "{RUI9008_BACKEND_TIMEOUT}: inspect server is shutting down"
                    ))));
                }
            }
            _ => {
                return Err(ToolFailure::Rpc(JsonRpcError::internal_error(
                    "unexpected backend output for wait_for",
                )));
            }
        }
    }
}

fn execute_backend<B: InspectBackend>(backend: &mut B, call: ToolCall) -> UiResponse {
    let result = match call {
        ToolCall::Tree(request) => backend.tree(&request).map(BackendOutput::Tree),
        ToolCall::Query(query) => backend.query(&query).map(BackendOutput::Query),
        ToolCall::Click(target) => backend.click(&target).map(|()| BackendOutput::Done),
        ToolCall::Type { text } => backend.type_text(&text).map(|()| BackendOutput::Done),
        ToolCall::Key { key, modifiers } => {
            backend.key(&key, modifiers).map(|()| BackendOutput::Done)
        }
        ToolCall::Scroll { target, dx, dy } => backend
            .scroll(&target, dx, dy)
            .map(|()| BackendOutput::Done),
        ToolCall::Drag { from, to, steps } => backend
            .drag(&from, &to, steps)
            .map(|()| BackendOutput::Done),
        ToolCall::Screenshot(request) => {
            backend.screenshot(&request).map(BackendOutput::Screenshot)
        }
        ToolCall::State(request) => backend.state(&request).map(BackendOutput::State),
        ToolCall::SetClass(request) => backend.set_class(&request).map(BackendOutput::SetClass),
        ToolCall::WaitFor { query, .. } => backend.wait_for(&query).map(BackendOutput::WaitFor),
        ToolCall::Logs(request) => backend.logs(&request).map(BackendOutput::Logs),
    };
    match result {
        Ok(output) => UiResponse::Ok(output),
        Err(error) => UiResponse::Err(error),
    }
}

/// Running local inspect and MCP server.
///
/// The server owns its HTTP thread. The UI tree stays on the UI thread: the
/// server sends each backend request through a channel, calls the waker
/// callback supplied to [InspectServer::start], and the application drains the
/// queue by calling [InspectServer::poll] with its backend. Requests waiting
/// for a backend response are bounded by the configured request timeout.
/// Requests whose caller timed out or shut down before [InspectServer::poll]
/// are skipped; a response arriving after its caller gave up is discarded. A
/// backend call already running when its timeout fires may finish on the UI
/// thread, but its result is not kept.
///
/// Dropping the server (or calling [InspectServer::shutdown]) stops the accept
/// loop, interrupts active connections, joins the server thread, and releases
/// the port. This implementation exists only when `debug_assertions` and the
/// default `server` feature are both enabled; release builds get a stub whose
/// [InspectServer::start] returns [InspectError::Disabled].
///
/// # Example
///
/// ```rust
/// use rui_inspect::{InspectConfig, InspectServer, generate_token};
///
/// let config = InspectConfig::new(0, generate_token());
/// if let Ok(mut server) = InspectServer::start(config, || {}) {
///     assert_ne!(server.local_addr().port(), 0);
///     assert!(server.base_url().starts_with("http://127.0.0.1:"));
///     server.shutdown();
/// }
/// ```
pub struct InspectServer {
    config: InspectConfig,
    local_addr: SocketAddr,
    shared: Arc<Shared>,
    inbox: Receiver<UiRequest>,
    thread: Option<JoinHandle<()>>,
}

impl InspectServer {
    /// Starts a server on `127.0.0.1` with the default resource limits.
    ///
    /// Binding happens synchronously so errors and the real address of port
    /// `0` are known immediately. `waker` is invoked from server threads when a
    /// request is queued for [InspectServer::poll]. The session token must be
    /// at least 16 bytes long; shorter tokens fail with
    /// [InspectError::InvalidToken] before a port is bound.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{InspectConfig, InspectServer, generate_token};
    ///
    /// let config = InspectConfig::new(0, generate_token());
    /// if let Ok(mut server) = InspectServer::start(config, || {}) {
    ///     let port = server.local_addr().port();
    ///     assert_ne!(port, 0);
    ///     server.shutdown();
    /// }
    /// ```
    pub fn start<W>(config: InspectConfig, waker: W) -> Result<Self, InspectError>
    where
        W: Fn() + Send + Sync + 'static,
    {
        Self::start_with_limits(config, InspectLimits::default(), waker)
    }

    /// Starts a server with explicit resource limits.
    ///
    /// The session token must be at least 16 bytes long; shorter tokens fail
    /// with [InspectError::InvalidToken] before a port is bound.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{InspectConfig, InspectLimits, InspectServer, generate_token};
    ///
    /// let limits = InspectLimits { max_connections: 4, ..InspectLimits::default() };
    /// let config = InspectConfig::new(0, generate_token());
    /// if let Ok(mut server) = InspectServer::start_with_limits(config, limits, || {}) {
    ///     assert_ne!(server.local_addr().port(), 0);
    ///     server.shutdown();
    /// }
    /// ```
    pub fn start_with_limits<W>(
        config: InspectConfig,
        limits: InspectLimits,
        waker: W,
    ) -> Result<Self, InspectError>
    where
        W: Fn() + Send + Sync + 'static,
    {
        if config.token.len() < MIN_TOKEN_LEN {
            return Err(InspectError::InvalidToken(format!(
                "bearer token must be at least {MIN_TOKEN_LEN} bytes"
            )));
        }
        let listener = TcpListener::bind(("127.0.0.1", config.port))
            .map_err(|error| InspectError::Bind(error.to_string()))?;
        let local_addr = listener
            .local_addr()
            .map_err(|error| InspectError::Bind(error.to_string()))?;
        let mut config = config;
        config.port = local_addr.port();
        let (sender, inbox) = mpsc::channel();
        let shared = Arc::new(Shared {
            config: config.clone(),
            addr: local_addr,
            limits,
            waker: Box::new(waker),
            state: Mutex::new(UiState {
                shutdown: false,
                pending: HashSet::new(),
                responses: HashMap::new(),
            }),
            cv: Condvar::new(),
            sender: Mutex::new(sender),
            next_id: AtomicU64::new(1),
            next_connection: AtomicU64::new(1),
            active: Mutex::new(HashMap::new()),
            rejected: Mutex::new(HashMap::new()),
        });
        let thread_shared = Arc::clone(&shared);
        let thread = thread::spawn(move || serve_loop(listener, thread_shared));
        Ok(Self {
            config,
            local_addr,
            shared,
            inbox,
            thread: Some(thread),
        })
    }

    /// Returns the configuration with the actual bound port.
    ///
    /// The token is redacted in `Debug` output.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{InspectConfig, InspectServer, generate_token};
    ///
    /// let config = InspectConfig::new(0, generate_token());
    /// if let Ok(mut server) = InspectServer::start(config, || {}) {
    ///     let port = server.config().port;
    ///     assert_eq!(port, server.local_addr().port());
    ///     assert!(!format!("{:?}", server).contains(&server.config().token));
    ///     server.shutdown();
    /// }
    /// ```
    pub fn config(&self) -> &InspectConfig {
        &self.config
    }

    /// Returns the actual socket address the server listens on.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{InspectConfig, InspectServer, generate_token};
    ///
    /// let config = InspectConfig::new(0, generate_token());
    /// if let Ok(mut server) = InspectServer::start(config, || {}) {
    ///     assert_eq!(server.local_addr().ip().to_string(), "127.0.0.1");
    ///     server.shutdown();
    /// }
    /// ```
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Returns the base URL with the actual bound port.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{InspectConfig, InspectServer, generate_token};
    ///
    /// let config = InspectConfig::new(0, generate_token());
    /// if let Ok(mut server) = InspectServer::start(config, || {}) {
    ///     assert!(server.base_url().starts_with("http://127.0.0.1:"));
    ///     server.shutdown();
    /// }
    /// ```
    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.local_addr.port())
    }

    /// Drains queued backend requests on the UI thread and returns how many
    /// were handled.
    ///
    /// Call this from the application's UI loop, typically after the waker
    /// callback signalled new work. Every drained request whose caller is still
    /// waiting is executed against `backend` and its response is returned to
    /// the HTTP worker. Requests whose caller timed out or shut down before
    /// this call are skipped.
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
    pub fn poll<B: InspectBackend>(&mut self, backend: &mut B) -> usize {
        let mut handled = 0;
        while let Ok(request) = self.inbox.try_recv() {
            if !self.shared.is_pending(request.id) {
                continue;
            }
            let response = execute_backend(backend, request.call);
            self.shared.complete(request.id, response);
            handled += 1;
        }
        handled
    }

    /// Stops the server, joins its thread, and frees the listening port.
    ///
    /// Calling this multiple times is safe; dropping the server performs the
    /// same cleanup.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{InspectConfig, InspectServer, generate_token};
    ///
    /// let config = InspectConfig::new(0, generate_token());
    /// if let Ok(mut server) = InspectServer::start(config, || {}) {
    ///     let port = server.local_addr().port();
    ///     server.shutdown();
    ///     let listener = std::net::TcpListener::bind(("127.0.0.1", port));
    ///     assert!(listener.is_ok());
    /// }
    /// ```
    pub fn shutdown(&mut self) {
        self.shutdown_inner();
    }

    fn shutdown_inner(&mut self) {
        if self.thread.is_none() {
            return;
        }
        self.shared.begin_shutdown();
        self.shared.close_connections();
        let _ = TcpStream::connect(self.local_addr);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for InspectServer {
    fn drop(&mut self) {
        self.shutdown_inner();
    }
}

impl fmt::Debug for InspectServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InspectServer")
            .field("config", &self.config)
            .field("local_addr", &self.local_addr)
            .finish()
    }
}

fn serve_loop(listener: TcpListener, shared: Arc<Shared>) {
    let mut workers: Vec<JoinHandle<()>> = Vec::new();
    let mut consecutive_errors = 0u32;
    loop {
        if shared.is_shutdown() {
            break;
        }
        match listener.accept() {
            Ok((stream, _peer)) => {
                consecutive_errors = 0;
                if shared.is_shutdown() {
                    drop(stream);
                    break;
                }
                prune_workers(&mut workers);
                let id = shared.next_connection.fetch_add(1, Ordering::SeqCst);
                let registered = {
                    let mut active = shared.lock_active();
                    if active.len() >= shared.limits.max_connections {
                        false
                    } else {
                        match stream.try_clone() {
                            Ok(clone) => {
                                active.insert(id, clone);
                                true
                            }
                            Err(_) => false,
                        }
                    }
                };
                if !registered {
                    let overflow = {
                        let mut rejected = shared.lock_rejected();
                        if rejected.len() >= MAX_CONCURRENT_REJECTIONS {
                            true
                        } else {
                            match stream.try_clone() {
                                Ok(clone) => {
                                    rejected.insert(id, clone);
                                    false
                                }
                                Err(_) => true,
                            }
                        }
                    };
                    if overflow {
                        drop(stream);
                        continue;
                    }
                    let worker_shared = Arc::clone(&shared);
                    let handle = thread::spawn(move || {
                        reject_connection(stream, &worker_shared);
                        worker_shared.lock_rejected().remove(&id);
                    });
                    workers.push(handle);
                    continue;
                }
                let worker_shared = Arc::clone(&shared);
                let handle = thread::spawn(move || {
                    let mut stream = stream;
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
                    handle_connection(&mut stream, &worker_shared);
                    worker_shared.lock_active().remove(&id);
                });
                workers.push(handle);
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => {
                if shared.is_shutdown() {
                    break;
                }
                consecutive_errors = consecutive_errors.saturating_add(1);
                if shared.wait_retry(accept_backoff(consecutive_errors)) {
                    break;
                }
            }
        }
    }
    drop(listener);
    shared.begin_shutdown();
    shared.close_connections();
    for worker in workers {
        let _ = worker.join();
    }
}

fn accept_backoff(consecutive_errors: u32) -> Duration {
    let exponent = consecutive_errors.saturating_sub(1).min(5);
    (ACCEPT_BACKOFF_INITIAL * (1u32 << exponent)).min(ACCEPT_BACKOFF_MAX)
}

fn prune_workers(workers: &mut Vec<JoinHandle<()>>) {
    let mut index = 0;
    while index < workers.len() {
        if workers[index].is_finished() {
            let handle = workers.swap_remove(index);
            let _ = handle.join();
        } else {
            index += 1;
        }
    }
}

fn reject_connection(mut stream: TcpStream, shared: &Shared) {
    // Drain the request bytes the client already sent so closing the socket
    // does not turn into a reset that discards the 503 response. The drain is
    // bounded by a total deadline and stops when shutdown closes the stream.
    let deadline = Instant::now() + REJECT_DEADLINE;
    let mut scratch = [0u8; 1024];
    let mut drained = 0usize;
    while drained < 64 * 1024 {
        if shared.is_shutdown() {
            return;
        }
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let remaining = deadline.saturating_duration_since(now);
        let read_timeout = remaining.min(Duration::from_millis(50));
        let _ = stream.set_read_timeout(Some(read_timeout.max(Duration::from_millis(1))));
        match stream.read(&mut scratch) {
            Ok(0) | Err(_) => break,
            Ok(count) => drained += count,
        }
    }
    if shared.is_shutdown() {
        return;
    }
    let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
    let body = security_body(
        RUI9006_CONNECTION_LIMIT,
        "too many concurrent inspect connections",
    );
    let _ = write_response(
        &mut stream,
        503,
        Some("application/json; charset=utf-8"),
        &[("Retry-After", "1")],
        &body,
    );
    // Closing with unread bytes sends a reset, and some systems drop the
    // answer the client has not read yet when the reset arrives. The FIN marks
    // the end of the answer; reading on until the client is done or the linger
    // ends lets the answer through.
    if stream.shutdown(Shutdown::Write).is_err() {
        return;
    }
    let deadline = Instant::now() + REJECT_LINGER;
    while !shared.is_shutdown() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        let _ = stream.set_read_timeout(Some(remaining.max(Duration::from_millis(1))));
        match stream.read(&mut scratch) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
}

fn security_body(code: &str, message: &str) -> Vec<u8> {
    json!({ "ok": false, "code": code, "message": message })
        .to_string()
        .into_bytes()
}

fn respond_security(
    stream: &mut TcpStream,
    status: u16,
    code: &str,
    message: &str,
    extra_headers: &[(&str, &str)],
) {
    let body = security_body(code, message);
    let _ = write_response(
        stream,
        status,
        Some("application/json; charset=utf-8"),
        extra_headers,
        &body,
    );
}

fn handle_connection(stream: &mut TcpStream, shared: &Shared) {
    let request = match http::read_request(stream, &shared.limits) {
        Ok(request) => request,
        Err(error) => {
            let (status, code, message) = match error {
                HttpError::HeaderTooLarge => (
                    431,
                    RUI9004_TOO_LARGE,
                    String::from("request headers exceed the configured limit"),
                ),
                HttpError::BodyTooLarge => (
                    413,
                    RUI9004_TOO_LARGE,
                    String::from("request body exceeds the configured limit"),
                ),
                HttpError::ReadTimeout => (
                    408,
                    RUI9005_READ_TIMEOUT,
                    String::from("reading the request timed out"),
                ),
                HttpError::Malformed(message) => (400, RUI9007_PROTOCOL, message),
                HttpError::Io(message) => (400, RUI9007_PROTOCOL, message),
            };
            respond_security(stream, status, code, &message, &[]);
            return;
        }
    };
    handle_request(stream, shared, &request);
}

fn handle_request(stream: &mut TcpStream, shared: &Shared, request: &HttpRequest) {
    if let Err(message) = check_host(request, shared.addr.port()) {
        respond_security(stream, 403, RUI9003_FORBIDDEN, &message, &[]);
        return;
    }
    if let Err(message) = check_origin(request, shared.addr.port()) {
        respond_security(stream, 403, RUI9003_FORBIDDEN, &message, &[]);
        return;
    }
    if let Err(message) = check_authorization(request, &shared.config.token) {
        respond_security(
            stream,
            401,
            RUI9002_UNAUTHORIZED,
            &message,
            &[("WWW-Authenticate", "Bearer")],
        );
        return;
    }
    if request.path() != MCP_PATH {
        respond_security(stream, 404, RUI9007_PROTOCOL, "unknown endpoint", &[]);
        return;
    }
    if request.method != "POST" {
        respond_security(
            stream,
            405,
            RUI9007_PROTOCOL,
            "only POST is supported on /mcp",
            &[("Allow", "POST")],
        );
        return;
    }
    let protocol_versions = request.headers("mcp-protocol-version");
    if !protocol_versions.is_empty()
        && (protocol_versions.len() != 1
            || !SUPPORTED_PROTOCOL_VERSIONS.contains(&protocol_versions[0].trim()))
    {
        let body = json!({
            "jsonrpc": "2.0",
            "id": null,
            "error": {
                "code": protocol::codes::INVALID_REQUEST,
                "message": format!("{RUI9007_PROTOCOL}: unsupported MCP-Protocol-Version")
            }
        })
        .to_string()
        .into_bytes();
        let _ = write_response(
            stream,
            400,
            Some("application/json; charset=utf-8"),
            &[],
            &body,
        );
        return;
    }
    let message = match protocol::parse_message(&request.body) {
        Ok(message) => message,
        Err(RpcFailure { id, error }) => {
            let body = protocol::error_response(id, &error)
                .to_string()
                .into_bytes();
            let _ = write_response(
                stream,
                400,
                Some("application/json; charset=utf-8"),
                &[],
                &body,
            );
            return;
        }
    };
    match message {
        JsonRpcMessage::Notification { method } => {
            // JSON-RPC notifications never produce a response body. MCP's
            // notifications/initialized and other notifications are accepted.
            let _accepted = method.starts_with("notifications/") || !method.is_empty();
            let _ = write_response(stream, 202, None, &[], b"");
        }
        JsonRpcMessage::Request { id, method, params } => {
            let body_value = handle_rpc_request(stream, shared, id, &method, params);
            let body = serde_json::to_vec(&body_value).unwrap_or_else(|_| b"{}".to_vec());
            let _ = write_response(
                stream,
                200,
                Some("application/json; charset=utf-8"),
                &[],
                &body,
            );
        }
    }
}

fn handle_rpc_request(
    stream: &mut TcpStream,
    shared: &Shared,
    id: Value,
    method: &str,
    params: Option<Value>,
) -> Value {
    match method {
        "initialize" => match protocol::initialize_result(params.as_ref()) {
            Ok(result) => protocol::response(id, result),
            Err(error) => protocol::error_response(id, &error),
        },
        "ping" => protocol::response(id, json!({})),
        "tools/list" => protocol::response(id, protocol::tools_list_result(&shared.limits)),
        "notifications/initialized" => protocol::response(id, json!({})),
        "tools/call" => match protocol::parse_tool_call(params.as_ref(), &shared.limits) {
            Err(error) => protocol::error_response(id, &error),
            Ok(call) => match run_tool(shared, call, stream) {
                Ok(result) => protocol::response(id, result),
                Err(ToolFailure::Backend { code, message }) => protocol::response(
                    id,
                    protocol::tool_result(vec![protocol::error_content(code, &message)], true),
                ),
                Err(ToolFailure::Rpc(error)) => protocol::error_response(id, &error),
            },
        },
        other => protocol::error_response(id, &JsonRpcError::method_not_found(other)),
    }
}

fn check_host(request: &HttpRequest, port: u16) -> Result<(), String> {
    let hosts = request.headers("host");
    if hosts.len() != 1 {
        return Err(String::from("missing or duplicate Host header"));
    }
    let host = hosts[0].trim().to_ascii_lowercase();
    let expected_v4 = format!("127.0.0.1:{port}");
    let expected_local = format!("localhost:{port}");
    if host == expected_v4 || host == expected_local {
        Ok(())
    } else {
        Err(format!(
            "Host header {host:?} is not the local inspect address"
        ))
    }
}

fn check_origin(request: &HttpRequest, port: u16) -> Result<(), String> {
    let origins = request.headers("origin");
    if origins.is_empty() {
        return Ok(());
    }
    if origins.len() != 1 {
        return Err(String::from("duplicate Origin headers"));
    }
    let origin = origins[0].trim().to_ascii_lowercase();
    let expected_v4 = format!("http://127.0.0.1:{port}");
    let expected_local = format!("http://localhost:{port}");
    if origin == expected_v4 || origin == expected_local {
        Ok(())
    } else {
        Err(format!("Origin header {origin:?} is not allowed"))
    }
}

fn check_authorization(request: &HttpRequest, expected_token: &str) -> Result<(), String> {
    let values = request.headers("authorization");
    if values.len() != 1 {
        return Err(String::from("missing or duplicate Authorization header"));
    }
    let value = values[0].trim();
    let Some((scheme, token)) = value.split_once(' ') else {
        return Err(String::from("Authorization header must use Bearer scheme"));
    };
    if !scheme.eq_ignore_ascii_case("bearer") || token.is_empty() {
        return Err(String::from("Authorization header must use Bearer scheme"));
    }
    if constant_time_eq(token.as_bytes(), expected_token.as_bytes()) {
        Ok(())
    } else {
        Err(String::from("invalid bearer token"))
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;
    use crate::LogsRequest;
    use crate::types::{
        ModifierState, ScreenshotRequest, SetClassRequest, StateRequest, Target, TreeRequest,
    };

    struct BlockingScreenshotBackend {
        release: Receiver<()>,
    }

    impl InspectBackend for BlockingScreenshotBackend {
        fn tree(&mut self, _: &TreeRequest) -> Result<TreeNode, BackendError> {
            unreachable!("test backend only supports screenshot")
        }

        fn query(&mut self, _: &Query) -> Result<Vec<Element>, BackendError> {
            unreachable!("test backend only supports screenshot")
        }

        fn click(&mut self, _: &Target) -> Result<(), BackendError> {
            unreachable!("test backend only supports screenshot")
        }

        fn type_text(&mut self, _: &str) -> Result<(), BackendError> {
            unreachable!("test backend only supports screenshot")
        }

        fn key(&mut self, _: &str, _: ModifierState) -> Result<(), BackendError> {
            unreachable!("test backend only supports screenshot")
        }

        fn scroll(&mut self, _: &Target, _: f32, _: f32) -> Result<(), BackendError> {
            unreachable!("test backend only supports screenshot")
        }

        fn drag(&mut self, _: &Target, _: &Target, _: u32) -> Result<(), BackendError> {
            unreachable!("test backend only supports screenshot")
        }

        fn screenshot(&mut self, _: &ScreenshotRequest) -> Result<Screenshot, BackendError> {
            self.release
                .recv_timeout(Duration::from_secs(5))
                .expect("test releases blocked screenshot");
            Ok(Screenshot {
                width: 1,
                height: 1,
                png: vec![1, 2, 3],
            })
        }

        fn state(&mut self, _: &StateRequest) -> Result<StateSnapshot, BackendError> {
            unreachable!("test backend only supports screenshot")
        }

        fn set_class(&mut self, _: &SetClassRequest) -> Result<SetClassResult, BackendError> {
            unreachable!("test backend only supports screenshot")
        }

        fn wait_for(&mut self, _: &Query) -> Result<WaitForOutcome, BackendError> {
            unreachable!("test backend only supports screenshot")
        }

        fn logs(&mut self, _: &LogsRequest) -> Result<LogsPage, BackendError> {
            unreachable!("test backend only supports screenshot")
        }
    }

    fn raw_request(addr: SocketAddr, token: &str, body: &Value) -> Vec<u8> {
        let bytes = serde_json::to_vec(body).expect("serialize body");
        let mut request = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            addr.port(),
            token,
            bytes.len()
        )
        .into_bytes();
        request.extend_from_slice(&bytes);
        request
    }

    #[test]
    fn shutdown_interrupts_paced_rejected_connections() {
        let limits = InspectLimits {
            max_connections: 0,
            read_timeout_ms: 5_000,
            request_timeout_ms: 2_000,
            ..InspectLimits::default()
        };
        let config = InspectConfig::new(0, crate::generate_token());
        let mut server = InspectServer::start_with_limits(config, limits, || {}).unwrap();
        const CLIENTS: usize = 4;
        let mut clients: Vec<_> = (0..CLIENTS)
            .map(|_| TcpStream::connect(server.local_addr()).unwrap())
            .collect();

        // A successful client write can precede accept. Wait for registration
        // while keeping the rejection workers busy with incomplete requests.
        // The server expires clients whose writer stalls on a loaded machine,
        // so replace those until all of them are registered at the same time.
        const READY_TIMEOUT: Duration = Duration::from_secs(10);
        let addr = server.local_addr();
        let shared = Arc::clone(&server.shared);
        let (ready_tx, ready_rx) = mpsc::channel();
        let writer = thread::spawn(move || {
            let mut ready = false;
            let deadline = Instant::now() + READY_TIMEOUT;
            while Instant::now() < deadline {
                clients.retain_mut(|client| client.write_all(b"X").is_ok());
                if ready && clients.is_empty() {
                    break;
                }
                if !ready {
                    while clients.len() < CLIENTS {
                        clients.push(TcpStream::connect(addr).unwrap());
                    }
                    if shared.lock_rejected().len() >= CLIENTS {
                        ready_tx.send(()).unwrap();
                        ready = true;
                    }
                }
                thread::sleep(Duration::from_millis(20));
            }
        });
        ready_rx
            .recv_timeout(READY_TIMEOUT)
            .expect("rejected clients registered");
        let started = Instant::now();
        server.shutdown();
        let elapsed = started.elapsed();
        writer.join().unwrap();
        assert!(
            elapsed < Duration::from_millis(600),
            "shutdown waited {elapsed:?} for rejected connections"
        );
    }

    #[test]
    fn response_arriving_after_timeout_is_not_stored() {
        let token = crate::generate_token();
        let limits = InspectLimits {
            request_timeout_ms: 100,
            ..InspectLimits::default()
        };
        let (wake_tx, wake_rx) = mpsc::channel();
        let mut server = InspectServer::start_with_limits(
            InspectConfig::new(0, token.clone()),
            limits,
            move || {
                let _ = wake_tx.send(());
            },
        )
        .expect("start inspect server");
        let addr = server.local_addr();
        let (release_tx, release_rx) = mpsc::channel();
        let client = thread::spawn(move || {
            let body = json!({
                "jsonrpc": "2.0",
                "id": 9,
                "method": "tools/call",
                "params": { "name": "screenshot", "arguments": {} }
            });
            let mut stream = TcpStream::connect(addr).expect("connect");
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .expect("read timeout");
            stream
                .write_all(&raw_request(addr, &token, &body))
                .expect("write");
            let mut response = Vec::new();
            stream.read_to_end(&mut response).expect("read response");
            let _ = release_tx.send(());
            String::from_utf8_lossy(&response).into_owned()
        });
        wake_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("request queued");
        let mut backend = BlockingScreenshotBackend {
            release: release_rx,
        };
        assert_eq!(server.poll(&mut backend), 1);
        let response = client.join().expect("client thread");
        assert!(
            response.contains("-32603"),
            "expected timeout response, got {response}"
        );
        let state = server.shared.lock_state();
        assert!(
            state.responses.is_empty(),
            "late response was stored in UiState.responses"
        );
        drop(state);
        server.shutdown();
    }

    #[test]
    fn accept_backoff_grows_and_is_capped() {
        assert_eq!(accept_backoff(1), ACCEPT_BACKOFF_INITIAL);
        assert_eq!(accept_backoff(2), Duration::from_millis(20));
        assert_eq!(accept_backoff(3), Duration::from_millis(40));
        assert_eq!(accept_backoff(6), ACCEPT_BACKOFF_MAX);
        assert_eq!(accept_backoff(100), ACCEPT_BACKOFF_MAX);
    }
}
