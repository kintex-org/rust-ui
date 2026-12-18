//! Backend boundary between the inspect protocol and the UI tree.

use std::fmt;

use crate::logs::{LogsPage, LogsRequest};
use crate::types::{
    Element, ModifierState, Query, Screenshot, ScreenshotRequest, SetClassRequest, SetClassResult,
    StateRequest, StateSnapshot, Target, TreeNode, TreeRequest, WaitForOutcome,
};

/// Execution failure returned by an [InspectBackend] implementation.
///
/// The code is one of the RUI error codes; the default for an unspecified tool
/// failure is [crate::RUI9009_BACKEND_ERROR]. Messages never contain the
/// session token.
///
/// # Example
///
/// ```rust
/// use rui_inspect::{BackendError, RUI9009_BACKEND_ERROR};
///
/// let error = BackendError::new("no element matches test_id=save");
/// assert_eq!(error.code, RUI9009_BACKEND_ERROR);
/// assert!(error.to_string().contains("test_id=save"));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackendError {
    /// Stable RUI code describing the failure class.
    pub code: &'static str,
    /// Human-readable failure description.
    pub message: String,
}

impl BackendError {
    /// Creates a tool execution error with the default backend error code.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::BackendError;
    ///
    /// let error = BackendError::new("query matched two elements");
    /// assert_eq!(error.code, "RUI9009");
    /// ```
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            code: crate::RUI9009_BACKEND_ERROR,
            message: message.into(),
        }
    }

    /// Creates a tool execution error with an explicit code.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{BackendError, RUI9010_WAIT_TIMEOUT};
    ///
    /// let error = BackendError::with_code(RUI9010_WAIT_TIMEOUT, "timed out");
    /// assert_eq!(error.code, "RUI9010");
    /// ```
    pub fn with_code(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for BackendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for BackendError {}

/// Boundary the application implements on its UI thread for the inspect server.
///
/// The UI tree is not `Send`, so the server never calls this trait from its own
/// threads. Instead the server enqueues requests; the application calls
/// [crate::InspectServer::poll] on the UI thread, which invokes these methods
/// and sends the responses back. The server thread stays responsible for HTTP,
/// authentication, JSON-RPC, and timeouts.
///
/// All methods execute synchronously on the UI thread. The only method that
/// may be called repeatedly for one tool call is [InspectBackend::wait_for],
/// which must inspect the current state and return immediately; the server
/// retries it later and keeps the UI thread free.
///
/// Field names and semantics match the serialisable command vocabulary of
/// `rui-test`, with these inspect extensions: `tree`, `state`, `set_class`,
/// `logs`, and an optional element query for `screenshot`.
///
/// # Example
///
/// ```rust
/// use rui_inspect::{InspectBackend, Query};
///
/// fn count_elements<B: InspectBackend>(backend: &mut B) -> usize {
///     backend.query(&Query::new()).map(|elements| elements.len()).unwrap_or(0)
/// }
/// let _ = count_elements::<DummyBackend>;
/// # struct DummyBackend;
/// # impl InspectBackend for DummyBackend {
/// #     fn tree(&mut self, _: &rui_inspect::TreeRequest) -> Result<rui_inspect::TreeNode, rui_inspect::BackendError> { unimplemented!() }
/// #     fn query(&mut self, _: &Query) -> Result<Vec<rui_inspect::Element>, rui_inspect::BackendError> { Ok(Vec::new()) }
/// #     fn click(&mut self, _: &rui_inspect::Target) -> Result<(), rui_inspect::BackendError> { unimplemented!() }
/// #     fn type_text(&mut self, _: &str) -> Result<(), rui_inspect::BackendError> { unimplemented!() }
/// #     fn key(&mut self, _: &str, _: rui_inspect::ModifierState) -> Result<(), rui_inspect::BackendError> { unimplemented!() }
/// #     fn scroll(&mut self, _: &rui_inspect::Target, _: f32, _: f32) -> Result<(), rui_inspect::BackendError> { unimplemented!() }
/// #     fn drag(&mut self, _: &rui_inspect::Target, _: &rui_inspect::Target, _: u32) -> Result<(), rui_inspect::BackendError> { unimplemented!() }
/// #     fn screenshot(&mut self, _: &rui_inspect::ScreenshotRequest) -> Result<rui_inspect::Screenshot, rui_inspect::BackendError> { unimplemented!() }
/// #     fn state(&mut self, _: &rui_inspect::StateRequest) -> Result<rui_inspect::StateSnapshot, rui_inspect::BackendError> { unimplemented!() }
/// #     fn set_class(&mut self, _: &rui_inspect::SetClassRequest) -> Result<rui_inspect::SetClassResult, rui_inspect::BackendError> { unimplemented!() }
/// #     fn wait_for(&mut self, _: &Query) -> Result<rui_inspect::WaitForOutcome, rui_inspect::BackendError> { unimplemented!() }
/// #     fn logs(&mut self, _: &rui_inspect::LogsRequest) -> Result<rui_inspect::LogsPage, rui_inspect::BackendError> { unimplemented!() }
/// # }
/// ```
pub trait InspectBackend {
    /// Returns the semantic tree with roles, state, classes, layout, and source
    /// locations.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{BackendError, InspectBackend, TreeRequest, TreeNode};
    ///
    /// fn depth<B: InspectBackend>(backend: &mut B, max_depth: Option<u32>) -> Result<TreeNode, BackendError> {
    ///     backend.tree(&TreeRequest { max_depth })
    /// }
    /// # let _ = depth::<DummyBackend>;
    /// # struct DummyBackend;
    /// # impl InspectBackend for DummyBackend {
    /// #     fn tree(&mut self, _: &TreeRequest) -> Result<TreeNode, BackendError> { unimplemented!() }
    /// #     fn query(&mut self, _: &rui_inspect::Query) -> Result<Vec<rui_inspect::Element>, BackendError> { unimplemented!() }
    /// #     fn click(&mut self, _: &rui_inspect::Target) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn type_text(&mut self, _: &str) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn key(&mut self, _: &str, _: rui_inspect::ModifierState) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn scroll(&mut self, _: &rui_inspect::Target, _: f32, _: f32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn drag(&mut self, _: &rui_inspect::Target, _: &rui_inspect::Target, _: u32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn screenshot(&mut self, _: &rui_inspect::ScreenshotRequest) -> Result<rui_inspect::Screenshot, BackendError> { unimplemented!() }
    /// #     fn state(&mut self, _: &rui_inspect::StateRequest) -> Result<rui_inspect::StateSnapshot, BackendError> { unimplemented!() }
    /// #     fn set_class(&mut self, _: &rui_inspect::SetClassRequest) -> Result<rui_inspect::SetClassResult, BackendError> { unimplemented!() }
    /// #     fn wait_for(&mut self, _: &rui_inspect::Query) -> Result<rui_inspect::WaitForOutcome, BackendError> { unimplemented!() }
    /// #     fn logs(&mut self, _: &rui_inspect::LogsRequest) -> Result<rui_inspect::LogsPage, BackendError> { unimplemented!() }
    /// # }
    /// ```
    fn tree(&mut self, request: &TreeRequest) -> Result<TreeNode, BackendError>;

    /// Returns every visible element matching the query in document order.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{BackendError, Element, InspectBackend, Query};
    ///
    /// fn count<B: InspectBackend>(backend: &mut B, query: &Query) -> Result<usize, BackendError> {
    ///     backend.query(query).map(|elements: Vec<Element>| elements.len())
    /// }
    /// # let _ = count::<DummyBackend>;
    /// # struct DummyBackend;
    /// # impl InspectBackend for DummyBackend {
    /// #     fn tree(&mut self, _: &rui_inspect::TreeRequest) -> Result<rui_inspect::TreeNode, BackendError> { unimplemented!() }
    /// #     fn query(&mut self, _: &Query) -> Result<Vec<Element>, BackendError> { unimplemented!() }
    /// #     fn click(&mut self, _: &rui_inspect::Target) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn type_text(&mut self, _: &str) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn key(&mut self, _: &str, _: rui_inspect::ModifierState) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn scroll(&mut self, _: &rui_inspect::Target, _: f32, _: f32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn drag(&mut self, _: &rui_inspect::Target, _: &rui_inspect::Target, _: u32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn screenshot(&mut self, _: &rui_inspect::ScreenshotRequest) -> Result<rui_inspect::Screenshot, BackendError> { unimplemented!() }
    /// #     fn state(&mut self, _: &rui_inspect::StateRequest) -> Result<rui_inspect::StateSnapshot, BackendError> { unimplemented!() }
    /// #     fn set_class(&mut self, _: &rui_inspect::SetClassRequest) -> Result<rui_inspect::SetClassResult, BackendError> { unimplemented!() }
    /// #     fn wait_for(&mut self, _: &Query) -> Result<rui_inspect::WaitForOutcome, BackendError> { unimplemented!() }
    /// #     fn logs(&mut self, _: &rui_inspect::LogsRequest) -> Result<rui_inspect::LogsPage, BackendError> { unimplemented!() }
    /// # }
    /// ```
    fn query(&mut self, query: &Query) -> Result<Vec<Element>, BackendError>;

    /// Clicks the center of the target through the normal pointer pipeline.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{BackendError, InspectBackend, Query, Target};
    ///
    /// fn click_save<B: InspectBackend>(backend: &mut B) -> Result<(), BackendError> {
    ///     backend.click(&Target::Query { query: Query::new().test_id("save") })
    /// }
    /// # let _ = click_save::<DummyBackend>;
    /// # struct DummyBackend;
    /// # impl InspectBackend for DummyBackend {
    /// #     fn tree(&mut self, _: &rui_inspect::TreeRequest) -> Result<rui_inspect::TreeNode, BackendError> { unimplemented!() }
    /// #     fn query(&mut self, _: &Query) -> Result<Vec<rui_inspect::Element>, BackendError> { unimplemented!() }
    /// #     fn click(&mut self, _: &Target) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn type_text(&mut self, _: &str) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn key(&mut self, _: &str, _: rui_inspect::ModifierState) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn scroll(&mut self, _: &Target, _: f32, _: f32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn drag(&mut self, _: &Target, _: &Target, _: u32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn screenshot(&mut self, _: &rui_inspect::ScreenshotRequest) -> Result<rui_inspect::Screenshot, BackendError> { unimplemented!() }
    /// #     fn state(&mut self, _: &rui_inspect::StateRequest) -> Result<rui_inspect::StateSnapshot, BackendError> { unimplemented!() }
    /// #     fn set_class(&mut self, _: &rui_inspect::SetClassRequest) -> Result<rui_inspect::SetClassResult, BackendError> { unimplemented!() }
    /// #     fn wait_for(&mut self, _: &Query) -> Result<rui_inspect::WaitForOutcome, BackendError> { unimplemented!() }
    /// #     fn logs(&mut self, _: &rui_inspect::LogsRequest) -> Result<rui_inspect::LogsPage, BackendError> { unimplemented!() }
    /// # }
    /// ```
    fn click(&mut self, target: &Target) -> Result<(), BackendError>;

    /// Types text as a sequence of character key events.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{BackendError, InspectBackend};
    ///
    /// fn type_hello<B: InspectBackend>(backend: &mut B) -> Result<(), BackendError> {
    ///     backend.type_text("hello")
    /// }
    /// # let _ = type_hello::<DummyBackend>;
    /// # struct DummyBackend;
    /// # impl InspectBackend for DummyBackend {
    /// #     fn tree(&mut self, _: &rui_inspect::TreeRequest) -> Result<rui_inspect::TreeNode, BackendError> { unimplemented!() }
    /// #     fn query(&mut self, _: &rui_inspect::Query) -> Result<Vec<rui_inspect::Element>, BackendError> { unimplemented!() }
    /// #     fn click(&mut self, _: &rui_inspect::Target) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn type_text(&mut self, _: &str) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn key(&mut self, _: &str, _: rui_inspect::ModifierState) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn scroll(&mut self, _: &rui_inspect::Target, _: f32, _: f32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn drag(&mut self, _: &rui_inspect::Target, _: &rui_inspect::Target, _: u32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn screenshot(&mut self, _: &rui_inspect::ScreenshotRequest) -> Result<rui_inspect::Screenshot, BackendError> { unimplemented!() }
    /// #     fn state(&mut self, _: &rui_inspect::StateRequest) -> Result<rui_inspect::StateSnapshot, BackendError> { unimplemented!() }
    /// #     fn set_class(&mut self, _: &rui_inspect::SetClassRequest) -> Result<rui_inspect::SetClassResult, BackendError> { unimplemented!() }
    /// #     fn wait_for(&mut self, _: &rui_inspect::Query) -> Result<rui_inspect::WaitForOutcome, BackendError> { unimplemented!() }
    /// #     fn logs(&mut self, _: &rui_inspect::LogsRequest) -> Result<rui_inspect::LogsPage, BackendError> { unimplemented!() }
    /// # }
    /// ```
    fn type_text(&mut self, text: &str) -> Result<(), BackendError>;

    /// Presses and releases one key with held modifiers.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{BackendError, InspectBackend, ModifierState};
    ///
    /// fn press_enter<B: InspectBackend>(backend: &mut B) -> Result<(), BackendError> {
    ///     backend.key("Enter", ModifierState::default())
    /// }
    /// # let _ = press_enter::<DummyBackend>;
    /// # struct DummyBackend;
    /// # impl InspectBackend for DummyBackend {
    /// #     fn tree(&mut self, _: &rui_inspect::TreeRequest) -> Result<rui_inspect::TreeNode, BackendError> { unimplemented!() }
    /// #     fn query(&mut self, _: &rui_inspect::Query) -> Result<Vec<rui_inspect::Element>, BackendError> { unimplemented!() }
    /// #     fn click(&mut self, _: &rui_inspect::Target) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn type_text(&mut self, _: &str) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn key(&mut self, _: &str, _: ModifierState) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn scroll(&mut self, _: &rui_inspect::Target, _: f32, _: f32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn drag(&mut self, _: &rui_inspect::Target, _: &rui_inspect::Target, _: u32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn screenshot(&mut self, _: &rui_inspect::ScreenshotRequest) -> Result<rui_inspect::Screenshot, BackendError> { unimplemented!() }
    /// #     fn state(&mut self, _: &rui_inspect::StateRequest) -> Result<rui_inspect::StateSnapshot, BackendError> { unimplemented!() }
    /// #     fn set_class(&mut self, _: &rui_inspect::SetClassRequest) -> Result<rui_inspect::SetClassResult, BackendError> { unimplemented!() }
    /// #     fn wait_for(&mut self, _: &rui_inspect::Query) -> Result<rui_inspect::WaitForOutcome, BackendError> { unimplemented!() }
    /// #     fn logs(&mut self, _: &rui_inspect::LogsRequest) -> Result<rui_inspect::LogsPage, BackendError> { unimplemented!() }
    /// # }
    /// ```
    fn key(&mut self, key: &str, modifiers: ModifierState) -> Result<(), BackendError>;

    /// Scrolls at the target by the given logical-pixel delta.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{BackendError, InspectBackend, Target};
    ///
    /// fn scroll_down<B: InspectBackend>(backend: &mut B) -> Result<(), BackendError> {
    ///     backend.scroll(&Target::Point { x: 10.0, y: 10.0 }, 0.0, 40.0)
    /// }
    /// # let _ = scroll_down::<DummyBackend>;
    /// # struct DummyBackend;
    /// # impl InspectBackend for DummyBackend {
    /// #     fn tree(&mut self, _: &rui_inspect::TreeRequest) -> Result<rui_inspect::TreeNode, BackendError> { unimplemented!() }
    /// #     fn query(&mut self, _: &rui_inspect::Query) -> Result<Vec<rui_inspect::Element>, BackendError> { unimplemented!() }
    /// #     fn click(&mut self, _: &rui_inspect::Target) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn type_text(&mut self, _: &str) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn key(&mut self, _: &str, _: rui_inspect::ModifierState) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn scroll(&mut self, _: &Target, _: f32, _: f32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn drag(&mut self, _: &Target, _: &Target, _: u32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn screenshot(&mut self, _: &rui_inspect::ScreenshotRequest) -> Result<rui_inspect::Screenshot, BackendError> { unimplemented!() }
    /// #     fn state(&mut self, _: &rui_inspect::StateRequest) -> Result<rui_inspect::StateSnapshot, BackendError> { unimplemented!() }
    /// #     fn set_class(&mut self, _: &rui_inspect::SetClassRequest) -> Result<rui_inspect::SetClassResult, BackendError> { unimplemented!() }
    /// #     fn wait_for(&mut self, _: &rui_inspect::Query) -> Result<rui_inspect::WaitForOutcome, BackendError> { unimplemented!() }
    /// #     fn logs(&mut self, _: &rui_inspect::LogsRequest) -> Result<rui_inspect::LogsPage, BackendError> { unimplemented!() }
    /// # }
    /// ```
    fn scroll(&mut self, target: &Target, dx: f32, dy: f32) -> Result<(), BackendError>;

    /// Presses at one target, moves in steps, and releases at another.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{BackendError, InspectBackend, Target};
    ///
    /// fn drag_slider<B: InspectBackend>(backend: &mut B) -> Result<(), BackendError> {
    ///     let from = Target::Point { x: 10.0, y: 10.0 };
    ///     let to = Target::Point { x: 60.0, y: 10.0 };
    ///     backend.drag(&from, &to, 4)
    /// }
    /// # let _ = drag_slider::<DummyBackend>;
    /// # struct DummyBackend;
    /// # impl InspectBackend for DummyBackend {
    /// #     fn tree(&mut self, _: &rui_inspect::TreeRequest) -> Result<rui_inspect::TreeNode, BackendError> { unimplemented!() }
    /// #     fn query(&mut self, _: &rui_inspect::Query) -> Result<Vec<rui_inspect::Element>, BackendError> { unimplemented!() }
    /// #     fn click(&mut self, _: &rui_inspect::Target) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn type_text(&mut self, _: &str) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn key(&mut self, _: &str, _: rui_inspect::ModifierState) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn scroll(&mut self, _: &rui_inspect::Target, _: f32, _: f32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn drag(&mut self, _: &Target, _: &Target, _: u32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn screenshot(&mut self, _: &rui_inspect::ScreenshotRequest) -> Result<rui_inspect::Screenshot, BackendError> { unimplemented!() }
    /// #     fn state(&mut self, _: &rui_inspect::StateRequest) -> Result<rui_inspect::StateSnapshot, BackendError> { unimplemented!() }
    /// #     fn set_class(&mut self, _: &rui_inspect::SetClassRequest) -> Result<rui_inspect::SetClassResult, BackendError> { unimplemented!() }
    /// #     fn wait_for(&mut self, _: &rui_inspect::Query) -> Result<rui_inspect::WaitForOutcome, BackendError> { unimplemented!() }
    /// #     fn logs(&mut self, _: &rui_inspect::LogsRequest) -> Result<rui_inspect::LogsPage, BackendError> { unimplemented!() }
    /// # }
    /// ```
    fn drag(&mut self, from: &Target, to: &Target, steps: u32) -> Result<(), BackendError>;

    /// Captures the whole window or one element as PNG bytes.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{BackendError, InspectBackend, Screenshot, ScreenshotRequest};
    ///
    /// fn capture<B: InspectBackend>(backend: &mut B) -> Result<Screenshot, BackendError> {
    ///     backend.screenshot(&ScreenshotRequest::default())
    /// }
    /// # let _ = capture::<DummyBackend>;
    /// # struct DummyBackend;
    /// # impl InspectBackend for DummyBackend {
    /// #     fn tree(&mut self, _: &rui_inspect::TreeRequest) -> Result<rui_inspect::TreeNode, BackendError> { unimplemented!() }
    /// #     fn query(&mut self, _: &rui_inspect::Query) -> Result<Vec<rui_inspect::Element>, BackendError> { unimplemented!() }
    /// #     fn click(&mut self, _: &rui_inspect::Target) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn type_text(&mut self, _: &str) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn key(&mut self, _: &str, _: rui_inspect::ModifierState) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn scroll(&mut self, _: &rui_inspect::Target, _: f32, _: f32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn drag(&mut self, _: &rui_inspect::Target, _: &rui_inspect::Target, _: u32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn screenshot(&mut self, _: &ScreenshotRequest) -> Result<Screenshot, BackendError> { unimplemented!() }
    /// #     fn state(&mut self, _: &rui_inspect::StateRequest) -> Result<rui_inspect::StateSnapshot, BackendError> { unimplemented!() }
    /// #     fn set_class(&mut self, _: &rui_inspect::SetClassRequest) -> Result<rui_inspect::SetClassResult, BackendError> { unimplemented!() }
    /// #     fn wait_for(&mut self, _: &rui_inspect::Query) -> Result<rui_inspect::WaitForOutcome, BackendError> { unimplemented!() }
    /// #     fn logs(&mut self, _: &rui_inspect::LogsRequest) -> Result<rui_inspect::LogsPage, BackendError> { unimplemented!() }
    /// # }
    /// ```
    fn screenshot(&mut self, request: &ScreenshotRequest) -> Result<Screenshot, BackendError>;

    /// Reads reactive signal values of a component.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{BackendError, InspectBackend, StateRequest, StateSnapshot};
    ///
    /// fn read<B: InspectBackend>(backend: &mut B) -> Result<StateSnapshot, BackendError> {
    ///     backend.state(&StateRequest::default())
    /// }
    /// # let _ = read::<DummyBackend>;
    /// # struct DummyBackend;
    /// # impl InspectBackend for DummyBackend {
    /// #     fn tree(&mut self, _: &rui_inspect::TreeRequest) -> Result<rui_inspect::TreeNode, BackendError> { unimplemented!() }
    /// #     fn query(&mut self, _: &rui_inspect::Query) -> Result<Vec<rui_inspect::Element>, BackendError> { unimplemented!() }
    /// #     fn click(&mut self, _: &rui_inspect::Target) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn type_text(&mut self, _: &str) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn key(&mut self, _: &str, _: rui_inspect::ModifierState) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn scroll(&mut self, _: &rui_inspect::Target, _: f32, _: f32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn drag(&mut self, _: &rui_inspect::Target, _: &rui_inspect::Target, _: u32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn screenshot(&mut self, _: &rui_inspect::ScreenshotRequest) -> Result<rui_inspect::Screenshot, BackendError> { unimplemented!() }
    /// #     fn state(&mut self, _: &StateRequest) -> Result<StateSnapshot, BackendError> { unimplemented!() }
    /// #     fn set_class(&mut self, _: &rui_inspect::SetClassRequest) -> Result<rui_inspect::SetClassResult, BackendError> { unimplemented!() }
    /// #     fn wait_for(&mut self, _: &rui_inspect::Query) -> Result<rui_inspect::WaitForOutcome, BackendError> { unimplemented!() }
    /// #     fn logs(&mut self, _: &rui_inspect::LogsRequest) -> Result<rui_inspect::LogsPage, BackendError> { unimplemented!() }
    /// # }
    /// ```
    fn state(&mut self, request: &StateRequest) -> Result<StateSnapshot, BackendError>;

    /// Replaces the utility classes of one element and returns a fresh
    /// screenshot.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{BackendError, InspectBackend, Query, SetClassRequest, SetClassResult};
    ///
    /// fn recolor<B: InspectBackend>(backend: &mut B) -> Result<SetClassResult, BackendError> {
    ///     let request = SetClassRequest {
    ///         target: Query::new().test_id("card"),
    ///         class: String::from("bg-red-500"),
    ///     };
    ///     backend.set_class(&request)
    /// }
    /// # let _ = recolor::<DummyBackend>;
    /// # struct DummyBackend;
    /// # impl InspectBackend for DummyBackend {
    /// #     fn tree(&mut self, _: &rui_inspect::TreeRequest) -> Result<rui_inspect::TreeNode, BackendError> { unimplemented!() }
    /// #     fn query(&mut self, _: &rui_inspect::Query) -> Result<Vec<rui_inspect::Element>, BackendError> { unimplemented!() }
    /// #     fn click(&mut self, _: &rui_inspect::Target) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn type_text(&mut self, _: &str) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn key(&mut self, _: &str, _: rui_inspect::ModifierState) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn scroll(&mut self, _: &rui_inspect::Target, _: f32, _: f32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn drag(&mut self, _: &rui_inspect::Target, _: &rui_inspect::Target, _: u32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn screenshot(&mut self, _: &rui_inspect::ScreenshotRequest) -> Result<rui_inspect::Screenshot, BackendError> { unimplemented!() }
    /// #     fn state(&mut self, _: &rui_inspect::StateRequest) -> Result<rui_inspect::StateSnapshot, BackendError> { unimplemented!() }
    /// #     fn set_class(&mut self, _: &SetClassRequest) -> Result<SetClassResult, BackendError> { unimplemented!() }
    /// #     fn wait_for(&mut self, _: &rui_inspect::Query) -> Result<rui_inspect::WaitForOutcome, BackendError> { unimplemented!() }
    /// #     fn logs(&mut self, _: &rui_inspect::LogsRequest) -> Result<rui_inspect::LogsPage, BackendError> { unimplemented!() }
    /// # }
    /// ```
    fn set_class(&mut self, request: &SetClassRequest) -> Result<SetClassResult, BackendError>;

    /// Checks once whether the query matches exactly one element.
    ///
    /// This method must return immediately and never block the UI thread. The
    /// server keeps the tool call pending on its own thread and calls this
    /// method again on later polls until it returns [WaitForOutcome::Matched]
    /// or the timeout expires.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{BackendError, InspectBackend, Query, WaitForOutcome};
    ///
    /// fn ready<B: InspectBackend>(backend: &mut B) -> Result<WaitForOutcome, BackendError> {
    ///     backend.wait_for(&Query::new().test_id("done"))
    /// }
    /// # let _ = ready::<DummyBackend>;
    /// # struct DummyBackend;
    /// # impl InspectBackend for DummyBackend {
    /// #     fn tree(&mut self, _: &rui_inspect::TreeRequest) -> Result<rui_inspect::TreeNode, BackendError> { unimplemented!() }
    /// #     fn query(&mut self, _: &rui_inspect::Query) -> Result<Vec<rui_inspect::Element>, BackendError> { unimplemented!() }
    /// #     fn click(&mut self, _: &rui_inspect::Target) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn type_text(&mut self, _: &str) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn key(&mut self, _: &str, _: rui_inspect::ModifierState) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn scroll(&mut self, _: &rui_inspect::Target, _: f32, _: f32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn drag(&mut self, _: &rui_inspect::Target, _: &rui_inspect::Target, _: u32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn screenshot(&mut self, _: &rui_inspect::ScreenshotRequest) -> Result<rui_inspect::Screenshot, BackendError> { unimplemented!() }
    /// #     fn state(&mut self, _: &rui_inspect::StateRequest) -> Result<rui_inspect::StateSnapshot, BackendError> { unimplemented!() }
    /// #     fn set_class(&mut self, _: &rui_inspect::SetClassRequest) -> Result<rui_inspect::SetClassResult, BackendError> { unimplemented!() }
    /// #     fn wait_for(&mut self, _: &Query) -> Result<WaitForOutcome, BackendError> { unimplemented!() }
    /// #     fn logs(&mut self, _: &rui_inspect::LogsRequest) -> Result<rui_inspect::LogsPage, BackendError> { unimplemented!() }
    /// # }
    /// ```
    fn wait_for(&mut self, query: &Query) -> Result<WaitForOutcome, BackendError>;

    /// Reads panics, style warnings, and accessibility warnings from the log
    /// buffer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{BackendError, InspectBackend, LogsPage, LogsRequest};
    ///
    /// fn new_logs<B: InspectBackend>(backend: &mut B) -> Result<LogsPage, BackendError> {
    ///     backend.logs(&LogsRequest::default())
    /// }
    /// # let _ = new_logs::<DummyBackend>;
    /// # struct DummyBackend;
    /// # impl InspectBackend for DummyBackend {
    /// #     fn tree(&mut self, _: &rui_inspect::TreeRequest) -> Result<rui_inspect::TreeNode, BackendError> { unimplemented!() }
    /// #     fn query(&mut self, _: &rui_inspect::Query) -> Result<Vec<rui_inspect::Element>, BackendError> { unimplemented!() }
    /// #     fn click(&mut self, _: &rui_inspect::Target) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn type_text(&mut self, _: &str) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn key(&mut self, _: &str, _: rui_inspect::ModifierState) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn scroll(&mut self, _: &rui_inspect::Target, _: f32, _: f32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn drag(&mut self, _: &rui_inspect::Target, _: &rui_inspect::Target, _: u32) -> Result<(), BackendError> { unimplemented!() }
    /// #     fn screenshot(&mut self, _: &rui_inspect::ScreenshotRequest) -> Result<rui_inspect::Screenshot, BackendError> { unimplemented!() }
    /// #     fn state(&mut self, _: &rui_inspect::StateRequest) -> Result<rui_inspect::StateSnapshot, BackendError> { unimplemented!() }
    /// #     fn set_class(&mut self, _: &rui_inspect::SetClassRequest) -> Result<rui_inspect::SetClassResult, BackendError> { unimplemented!() }
    /// #     fn wait_for(&mut self, _: &rui_inspect::Query) -> Result<rui_inspect::WaitForOutcome, BackendError> { unimplemented!() }
    /// #     fn logs(&mut self, _: &rui_inspect::LogsRequest) -> Result<LogsPage, BackendError> { unimplemented!() }
    /// # }
    /// ```
    fn logs(&mut self, request: &LogsRequest) -> Result<LogsPage, BackendError>;
}
