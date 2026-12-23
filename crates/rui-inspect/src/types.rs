//! Serializable vocabulary shared by the inspect protocol and backends.
//!
//! Field names and JSON shapes mirror `rui_test::Query`, `Target`, `Element`,
//! `ModifierState`, and the corresponding `Command` payloads so an agent talking
//! to the inspect server speaks the same language as a snapshot or interaction
//! test. `rui-inspect` cannot depend on `rui-test`, so the types are defined
//! here with the same names and serialized representation.

use std::fmt;

use serde::{Deserialize, Serialize};

/// A point in window logical pixels.
///
/// # Example
///
/// ```rust
/// use rui_inspect::Point;
///
/// let point = Point { x: 12.0, y: 8.0 };
/// assert_eq!(point.x, 12.0);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    /// Horizontal coordinate in logical pixels.
    pub x: f32,
    /// Vertical coordinate in logical pixels.
    pub y: f32,
}

/// A rectangle in window logical pixels.
///
/// # Example
///
/// ```rust
/// use rui_inspect::Rect;
///
/// let rect = Rect { x: 0.0, y: 0.0, width: 40.0, height: 20.0 };
/// assert_eq!(rect.width, 40.0);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

impl Rect {
    /// Creates a rectangle from an origin and size.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::Rect;
    ///
    /// assert_eq!(Rect::new(1.0, 2.0, 3.0, 4.0).width, 3.0);
    /// ```
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// Names of all accessibility roles in snake_case, aligned with
/// `rui_test::role_name`.
#[cfg(all(debug_assertions, feature = "server"))]
pub(crate) const ROLE_NAMES: &[&str] = &[
    "generic",
    "application",
    "window",
    "button",
    "checkbox",
    "radio",
    "radio_group",
    "switch",
    "slider",
    "text_input",
    "multiline_text_input",
    "link",
    "image",
    "heading",
    "list",
    "list_item",
    "table",
    "row",
    "cell",
    "column_header",
    "row_header",
    "tree",
    "tree_item",
    "menu",
    "menu_bar",
    "menu_item",
    "menu_item_checkbox",
    "menu_item_radio",
    "dialog",
    "alert_dialog",
    "tooltip",
    "tab_list",
    "tab",
    "tab_panel",
    "combo_box",
    "list_box",
    "option",
    "progress_indicator",
    "scroll_bar",
    "separator",
    "splitter",
    "group",
    "region",
    "status",
    "alert",
    "document",
    "paragraph",
    "static_text",
];

/// Returns whether `role` is one of the serialized accessibility role names.
#[cfg(all(debug_assertions, feature = "server"))]
pub(crate) fn is_known_role(role: &str) -> bool {
    ROLE_NAMES.contains(&role)
}

/// Semantic query over the rendered element tree.
///
/// All set filters must match. Without filters the query matches every visible
/// element. Names match the accessible label, text matches text-node content,
/// and test identifiers match `test_id` exactly.
///
/// # Example
///
/// ```rust
/// use rui_inspect::Query;
///
/// let query = Query::new().role("button").test_id("increment");
/// assert_eq!(query.role.as_deref(), Some("button"));
/// assert_eq!(query.test_id.as_deref(), Some("increment"));
/// ```
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    /// Required accessibility role in snake_case, for example `"button"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// Required accessible name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Required text-node content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Required test identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_id: Option<String>,
}

impl Query {
    /// Creates an empty query that matches every visible element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::Query;
    ///
    /// assert_eq!(Query::new(), Query::default());
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a role filter.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::Query;
    ///
    /// assert_eq!(Query::new().role("button").role.as_deref(), Some("button"));
    /// ```
    pub fn role(mut self, role: impl Into<String>) -> Self {
        self.role = Some(role.into());
        self
    }

    /// Adds an accessible-name filter.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::Query;
    ///
    /// assert_eq!(Query::new().name("Save").name.as_deref(), Some("Save"));
    /// ```
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Adds a text-content filter.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::Query;
    ///
    /// assert_eq!(Query::new().text("0").text.as_deref(), Some("0"));
    /// ```
    pub fn text(mut self, text: impl Into<String>) -> Self {
        self.text = Some(text.into());
        self
    }

    /// Adds a test-identifier filter.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::Query;
    ///
    /// assert_eq!(Query::new().test_id("card").test_id.as_deref(), Some("card"));
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }
}

impl fmt::Display for Query {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = Vec::new();
        if let Some(role) = &self.role {
            parts.push(format!("role={role}"));
        }
        if let Some(name) = &self.name {
            parts.push(format!("name={name:?}"));
        }
        if let Some(text) = &self.text {
            parts.push(format!("text={text:?}"));
        }
        if let Some(test_id) = &self.test_id {
            parts.push(format!("test_id={test_id:?}"));
        }
        if parts.is_empty() {
            f.write_str("any element")
        } else {
            f.write_str(&parts.join(" "))
        }
    }
}

/// Target of pointer input: either a query resolved to a unique element or an
/// absolute point in window logical pixels.
///
/// # Example
///
/// ```rust
/// use rui_inspect::{Query, Target};
///
/// let by_id = Target::Query { query: Query::new().test_id("save") };
/// let by_point = Target::Point { x: 12.0, y: 8.0 };
/// assert!(matches!(by_id, Target::Query { .. }));
/// assert!(matches!(by_point, Target::Point { .. }));
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[serde(deny_unknown_fields)]
pub enum Target {
    /// Resolves to the bounds center of the single matching element.
    Query {
        /// Query selecting exactly one element.
        query: Query,
    },
    /// Uses the point directly.
    Point {
        /// Horizontal coordinate in logical pixels.
        x: f32,
        /// Vertical coordinate in logical pixels.
        y: f32,
    },
}

/// Modifier keys carried by the `key` tool.
///
/// # Example
///
/// ```rust
/// use rui_inspect::ModifierState;
///
/// let state = ModifierState { shift: true, ..ModifierState::default() };
/// assert!(state.shift);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[serde(deny_unknown_fields)]
pub struct ModifierState {
    /// Shift key is held.
    pub shift: bool,
    /// Control key is held.
    pub control: bool,
    /// Alt or Option key is held.
    pub alt: bool,
    /// Meta or Command key is held.
    pub meta: bool,
    /// Caps Lock is active.
    pub caps_lock: bool,
}

/// One rendered element as returned by `query`.
///
/// # Example
///
/// ```rust
/// use rui_inspect::{Element, Rect};
///
/// let element = Element {
///     id: 7,
///     role: String::from("button"),
///     name: Some(String::from("Increment")),
///     text: None,
///     value: None,
///     text_selection: None,
///     test_id: Some(String::from("increment")),
///     bounds: Rect::new(10.0, 20.0, 120.0, 32.0),
///     focused: false,
///     disabled: false,
/// };
/// assert_eq!(element.test_id.as_deref(), Some("increment"));
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Element {
    /// Raw node identifier.
    pub id: u64,
    /// Accessibility role in snake_case.
    pub role: String,
    /// Accessible name, if any.
    pub name: Option<String>,
    /// Text-node content, if the element is a text node.
    pub text: Option<String>,
    /// Current value reported through `value` or `aria-valuenow`.
    pub value: Option<String>,
    /// Text selection anchor and focus in UTF-8 byte offsets, if any.
    pub text_selection: Option<(usize, usize)>,
    /// Test identifier set through `test_id`.
    pub test_id: Option<String>,
    /// Bounds in window logical pixels.
    pub bounds: Rect,
    /// Whether the element currently has keyboard focus.
    pub focused: bool,
    /// Whether the element is disabled.
    pub disabled: bool,
}

/// Source location of a node in application code.
///
/// # Example
///
/// ```rust
/// use rui_inspect::SourceLocation;
///
/// let source = SourceLocation { file: String::from("src/ui.rs"), line: 42, column: Some(9) };
/// assert_eq!(source.line, 42);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceLocation {
    /// Path of the file that constructed the node.
    pub file: String,
    /// One-based line number.
    pub line: u32,
    /// Optional one-based column number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<u32>,
}

/// One semantic tree node returned by `tree`.
///
/// # Example
///
/// ```rust
/// use rui_inspect::{Rect, TreeNode};
///
/// let root = TreeNode {
///     id: 1,
///     role: String::from("generic"),
///     name: None,
///     text: None,
///     value: None,
///     test_id: None,
///     classes: vec![String::from("flex")],
///     bounds: Rect::new(0.0, 0.0, 320.0, 200.0),
///     focused: false,
///     disabled: false,
///     hidden: false,
///     source: None,
///     children: Vec::new(),
/// };
/// assert_eq!(root.classes, ["flex"]);
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TreeNode {
    /// Raw node identifier.
    pub id: u64,
    /// Accessibility role in snake_case.
    pub role: String,
    /// Accessible name, if any.
    pub name: Option<String>,
    /// Text-node content, if any.
    pub text: Option<String>,
    /// Current value reported through `value`, if any.
    pub value: Option<String>,
    /// Test identifier set through `test_id`.
    pub test_id: Option<String>,
    /// Utility classes attached to the node.
    pub classes: Vec<String>,
    /// Computed layout bounds in window logical pixels.
    pub bounds: Rect,
    /// Whether the node currently has keyboard focus.
    pub focused: bool,
    /// Whether the node is marked disabled.
    pub disabled: bool,
    /// Whether the node is hidden from accessibility and layout output.
    pub hidden: bool,
    /// Source location the node was built from, if recorded.
    pub source: Option<SourceLocation>,
    /// Child nodes in document order.
    pub children: Vec<TreeNode>,
}

/// Arguments of the `tree` tool.
///
/// # Example
///
/// ```rust
/// use rui_inspect::TreeRequest;
///
/// assert_eq!(TreeRequest::default().max_depth, None);
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TreeRequest {
    /// Maximum nesting depth to include; `None` means the whole tree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_depth: Option<u32>,
}

/// Arguments of the `screenshot` tool.
///
/// The whole window is captured when `element` is `None`; otherwise the query
/// must match exactly one element and only its bounds are captured.
///
/// # Example
///
/// ```rust
/// use rui_inspect::{Query, ScreenshotRequest};
///
/// let request = ScreenshotRequest { element: Some(Query::new().test_id("card")) };
/// assert!(request.element.is_some());
/// ```
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenshotRequest {
    /// Optional query selecting one element to capture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element: Option<Query>,
}

/// PNG screenshot returned by `screenshot` and `set_class`.
///
/// # Example
///
/// ```rust
/// use rui_inspect::Screenshot;
///
/// let shot = Screenshot { width: 1, height: 1, png: vec![137, 80, 78, 71] };
/// assert_eq!(shot.width, 1);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Screenshot {
    /// Physical width in pixels.
    pub width: u32,
    /// Physical height in pixels.
    pub height: u32,
    /// Encoded PNG data.
    pub png: Vec<u8>,
}

/// Arguments of the `state` tool.
///
/// # Example
///
/// ```rust
/// use rui_inspect::StateRequest;
///
/// let request = StateRequest { path: Some(String::from("Counter.count")) };
/// assert!(request.path.is_some());
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateRequest {
    /// Optional component or signal path filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// One signal value read by the `state` tool.
///
/// # Example
///
/// ```rust
/// use rui_inspect::SignalValue;
/// use serde_json::json;
///
/// let signal = SignalValue { path: String::from("Counter.count"), value: json!(3) };
/// assert_eq!(signal.value, json!(3));
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SignalValue {
    /// Stable component or signal path.
    pub path: String,
    /// JSON representation of the signal value.
    pub value: serde_json::Value,
}

impl SignalValue {
    /// Creates a signal value from a debug-formatted value.
    ///
    /// The debug text is parsed as JSON when possible (numbers, booleans,
    /// strings, arrays, and objects print as valid JSON); anything else is
    /// stored as a JSON string. Backends that read signals through the
    /// `Debug` formatter of `rui-core` use this to fill [`SignalValue::value`]
    /// without depending on `serde_json` themselves.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::SignalValue;
    /// use serde_json::json;
    ///
    /// let count = SignalValue::from_debug("Counter.count", "3");
    /// assert_eq!(count.value, json!(3));
    /// let label = SignalValue::from_debug("Counter.label", "\"hi\"");
    /// assert_eq!(label.value, json!("hi"));
    /// let opaque = SignalValue::from_debug("Counter.raw", "<opaque>");
    /// assert_eq!(opaque.value, json!("<opaque>"));
    /// ```
    pub fn from_debug(path: impl Into<String>, debug: &str) -> Self {
        let value = serde_json::from_str(debug)
            .unwrap_or_else(|_| serde_json::Value::String(debug.to_string()));
        Self {
            path: path.into(),
            value,
        }
    }
}

/// Signals returned by the `state` tool.
///
/// # Example
///
/// ```rust
/// use rui_inspect::StateSnapshot;
///
/// let snapshot = StateSnapshot { signals: Vec::new() };
/// assert!(snapshot.signals.is_empty());
/// ```
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StateSnapshot {
    /// Readable signals in deterministic order.
    pub signals: Vec<SignalValue>,
}

/// Arguments of the `set_class` tool.
///
/// # Example
///
/// ```rust
/// use rui_inspect::{Query, SetClassRequest};
///
/// let request = SetClassRequest {
///     target: Query::new().test_id("card"),
///     class: String::from("flex bg-zinc-100"),
/// };
/// assert_eq!(request.class, "flex bg-zinc-100");
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetClassRequest {
    /// Query selecting exactly one element whose class list changes.
    pub target: Query,
    /// Complete replacement class string.
    pub class: String,
}

/// Result of the `set_class` tool: the updated node and its screenshot.
///
/// # Example
///
/// ```rust
/// use rui_inspect::{Screenshot, SetClassResult};
///
/// let result = SetClassResult {
///     element_id: 3,
///     class: String::from("p-4"),
///     screenshot: Screenshot { width: 10, height: 10, png: Vec::new() },
/// };
/// assert_eq!(result.element_id, 3);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetClassResult {
    /// Node identifier of the changed element.
    pub element_id: u64,
    /// Class string now applied to the element.
    pub class: String,
    /// Screenshot captured after applying the class change.
    pub screenshot: Screenshot,
}

/// Outcome of one non-blocking `wait_for` check performed on the UI thread.
///
/// A backend must return from `wait_for` immediately. Returning `Pending` lets
/// the server retry on a later poll without blocking the UI event loop.
///
/// # Example
///
/// ```rust
/// use rui_inspect::WaitForOutcome;
///
/// let outcome = WaitForOutcome::Pending;
/// assert!(matches!(outcome, WaitForOutcome::Pending));
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum WaitForOutcome {
    /// The element did not match exactly one element yet.
    Pending,
    /// The query now matches exactly one element.
    Matched(Element),
}

/// Result of the `wait_for` tool.
///
/// # Example
///
/// ```rust
/// use rui_inspect::Waited;
/// use rui_inspect::{Element, Rect};
///
/// let waited = Waited {
///     element: Element {
///         id: 1,
///         role: String::from("button"),
///         name: None,
///         text: None,
///         value: None,
///         text_selection: None,
///         test_id: None,
///         bounds: Rect::new(0.0, 0.0, 10.0, 10.0),
///         focused: false,
///         disabled: false,
///     },
///     elapsed_ms: 12,
/// };
/// assert_eq!(waited.elapsed_ms, 12);
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Waited {
    /// The matched element.
    pub element: Element,
    /// Elapsed milliseconds measured by the server until the match.
    pub elapsed_ms: u64,
}
