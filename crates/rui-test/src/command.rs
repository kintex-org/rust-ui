//! Serializable command and query types shared by the test harness and the
//! inspect server.
//!
//! Every interaction a test performs is expressed as a [`Command`] and executed
//! by [`crate::HeadlessApp::execute`]. The typed convenience methods on the app
//! build the same commands, so an agent talking to the inspect server later runs
//! the exact same code path as a snapshot or interaction test.

use std::fmt;

use rui_core::access::AccessRole;
use rui_core::events::{Key, Modifiers, NamedKey};
use rui_core::geom::{Point, Rect};
use rui_core::tree::NodeId;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Name of the crate's environment variable that switches snapshot assertions
/// into update mode.
///
/// # Example
///
/// ```rust
/// use rui_test::UPDATE_SNAPSHOTS_ENV;
///
/// assert_eq!(UPDATE_SNAPSHOTS_ENV, "RUI_UPDATE_SNAPSHOTS");
/// ```
pub const UPDATE_SNAPSHOTS_ENV: &str = "RUI_UPDATE_SNAPSHOTS";

/// Name of the environment variable overriding the snapshot directory.
///
/// # Example
///
/// ```rust
/// use rui_test::SNAPSHOT_DIR_ENV;
///
/// assert_eq!(SNAPSHOT_DIR_ENV, "RUI_SNAPSHOT_DIR");
/// ```
pub const SNAPSHOT_DIR_ENV: &str = "RUI_SNAPSHOT_DIR";

/// Returns the canonical snake_case name of an accessibility role.
///
/// # Example
///
/// ```rust
/// use rui_core::access::AccessRole;
/// use rui_test::role_name;
///
/// assert_eq!(role_name(AccessRole::Button), "button");
/// ```
pub fn role_name(role: AccessRole) -> &'static str {
    match role {
        AccessRole::Generic => "generic",
        AccessRole::Application => "application",
        AccessRole::Window => "window",
        AccessRole::Button => "button",
        AccessRole::Checkbox => "checkbox",
        AccessRole::Radio => "radio",
        AccessRole::RadioGroup => "radio_group",
        AccessRole::Switch => "switch",
        AccessRole::Slider => "slider",
        AccessRole::TextInput => "text_input",
        AccessRole::MultilineTextInput => "multiline_text_input",
        AccessRole::Link => "link",
        AccessRole::Image => "image",
        AccessRole::Heading => "heading",
        AccessRole::List => "list",
        AccessRole::ListItem => "list_item",
        AccessRole::Table => "table",
        AccessRole::Row => "row",
        AccessRole::Cell => "cell",
        AccessRole::ColumnHeader => "column_header",
        AccessRole::RowHeader => "row_header",
        AccessRole::Tree => "tree",
        AccessRole::TreeItem => "tree_item",
        AccessRole::Menu => "menu",
        AccessRole::MenuBar => "menu_bar",
        AccessRole::MenuItem => "menu_item",
        AccessRole::MenuItemCheckbox => "menu_item_checkbox",
        AccessRole::MenuItemRadio => "menu_item_radio",
        AccessRole::Dialog => "dialog",
        AccessRole::AlertDialog => "alert_dialog",
        AccessRole::Tooltip => "tooltip",
        AccessRole::TabList => "tab_list",
        AccessRole::Tab => "tab",
        AccessRole::TabPanel => "tab_panel",
        AccessRole::ComboBox => "combo_box",
        AccessRole::ListBox => "list_box",
        AccessRole::Option => "option",
        AccessRole::ProgressIndicator => "progress_indicator",
        AccessRole::ScrollBar => "scroll_bar",
        AccessRole::Separator => "separator",
        AccessRole::Splitter => "splitter",
        AccessRole::Group => "group",
        AccessRole::Region => "region",
        AccessRole::Status => "status",
        AccessRole::Alert => "alert",
        AccessRole::Document => "document",
        AccessRole::Paragraph => "paragraph",
        AccessRole::StaticText => "static_text",
        AccessRole::TextRun => "text_run",
    }
}

/// Parses a role name as produced by [`role_name`].
///
/// # Example
///
/// ```rust
/// use rui_core::access::AccessRole;
/// use rui_test::parse_role_name;
///
/// assert_eq!(parse_role_name("test_id"), None);
/// assert_eq!(parse_role_name("button"), Some(AccessRole::Button));
/// ```
pub fn parse_role_name(name: &str) -> Option<AccessRole> {
    let role = match name {
        "generic" => AccessRole::Generic,
        "application" => AccessRole::Application,
        "window" => AccessRole::Window,
        "button" => AccessRole::Button,
        "checkbox" => AccessRole::Checkbox,
        "radio" => AccessRole::Radio,
        "radio_group" => AccessRole::RadioGroup,
        "switch" => AccessRole::Switch,
        "slider" => AccessRole::Slider,
        "text_input" => AccessRole::TextInput,
        "multiline_text_input" => AccessRole::MultilineTextInput,
        "link" => AccessRole::Link,
        "image" => AccessRole::Image,
        "heading" => AccessRole::Heading,
        "list" => AccessRole::List,
        "list_item" => AccessRole::ListItem,
        "table" => AccessRole::Table,
        "row" => AccessRole::Row,
        "cell" => AccessRole::Cell,
        "column_header" => AccessRole::ColumnHeader,
        "row_header" => AccessRole::RowHeader,
        "tree" => AccessRole::Tree,
        "tree_item" => AccessRole::TreeItem,
        "menu" => AccessRole::Menu,
        "menu_bar" => AccessRole::MenuBar,
        "menu_item" => AccessRole::MenuItem,
        "menu_item_checkbox" => AccessRole::MenuItemCheckbox,
        "menu_item_radio" => AccessRole::MenuItemRadio,
        "dialog" => AccessRole::Dialog,
        "alert_dialog" => AccessRole::AlertDialog,
        "tooltip" => AccessRole::Tooltip,
        "tab_list" => AccessRole::TabList,
        "tab" => AccessRole::Tab,
        "tab_panel" => AccessRole::TabPanel,
        "combo_box" => AccessRole::ComboBox,
        "list_box" => AccessRole::ListBox,
        "option" => AccessRole::Option,
        "progress_indicator" => AccessRole::ProgressIndicator,
        "scroll_bar" => AccessRole::ScrollBar,
        "separator" => AccessRole::Separator,
        "splitter" => AccessRole::Splitter,
        "group" => AccessRole::Group,
        "region" => AccessRole::Region,
        "status" => AccessRole::Status,
        "alert" => AccessRole::Alert,
        "document" => AccessRole::Document,
        "paragraph" => AccessRole::Paragraph,
        "static_text" => AccessRole::StaticText,
        "text_run" => AccessRole::TextRun,
        _ => return None,
    };
    Some(role)
}

/// Semantic query over the rendered element tree.
///
/// A query combines optional filters; all set filters must match. Without
/// filters it returns every visible element. Names match the accessible label,
/// text matches the content of a text node, and test identifiers match the
/// `test_id` builder value exactly.
///
/// # Example
///
/// ```rust
/// use rui_core::access::AccessRole;
/// use rui_test::Query;
///
/// let query = Query::new().role(AccessRole::Button).test_id("increment");
/// assert_eq!(query.role, Some(AccessRole::Button));
/// assert_eq!(query.test_id.as_deref(), Some("increment"));
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    /// Required accessibility role.
    pub role: Option<AccessRole>,
    /// Required accessible name.
    pub name: Option<String>,
    /// Required text-node content.
    pub text: Option<String>,
    /// Required test identifier.
    pub test_id: Option<String>,
}

impl Query {
    /// Creates an empty query that matches every visible element.
    ///
    /// ```rust
    /// use rui_test::Query;
    ///
    /// assert_eq!(Query::new(), Query::default());
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a query matching a role.
    ///
    /// ```rust
    /// use rui_core::access::AccessRole;
    /// use rui_test::Query;
    ///
    /// assert_eq!(Query::by_role(AccessRole::Button).role, Some(AccessRole::Button));
    /// ```
    pub fn by_role(role: AccessRole) -> Self {
        Self::new().role(role)
    }

    /// Creates a query matching an accessible name.
    ///
    /// ```rust
    /// use rui_test::Query;
    ///
    /// assert_eq!(Query::by_name("Save").name.as_deref(), Some("Save"));
    /// ```
    pub fn by_name(name: impl Into<String>) -> Self {
        Self::new().name(name)
    }

    /// Creates a query matching text-node content.
    ///
    /// ```rust
    /// use rui_test::Query;
    ///
    /// assert_eq!(Query::by_text("Count: 1").text.as_deref(), Some("Count: 1"));
    /// ```
    pub fn by_text(text: impl Into<String>) -> Self {
        Self::new().text(text)
    }

    /// Creates a query matching a test identifier.
    ///
    /// ```rust
    /// use rui_test::Query;
    ///
    /// assert_eq!(Query::by_test_id("increment").test_id.as_deref(), Some("increment"));
    /// ```
    pub fn by_test_id(test_id: impl Into<String>) -> Self {
        Self::new().test_id(test_id)
    }

    /// Adds a role filter.
    ///
    /// ```rust
    /// use rui_core::access::AccessRole;
    /// use rui_test::Query;
    ///
    /// let query = Query::new().role(AccessRole::StaticText);
    /// assert_eq!(query.role, Some(AccessRole::StaticText));
    /// ```
    pub fn role(mut self, role: AccessRole) -> Self {
        self.role = Some(role);
        self
    }

    /// Adds a name filter.
    ///
    /// ```rust
    /// use rui_test::Query;
    ///
    /// assert_eq!(Query::new().name("Increment").name.as_deref(), Some("Increment"));
    /// ```
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Adds a text filter.
    ///
    /// ```rust
    /// use rui_test::Query;
    ///
    /// assert_eq!(Query::new().text("0").text.as_deref(), Some("0"));
    /// ```
    pub fn text(mut self, text: impl Into<String>) -> Self {
        self.text = Some(text.into());
        self
    }

    /// Adds a test identifier filter.
    ///
    /// ```rust
    /// use rui_test::Query;
    ///
    /// assert_eq!(Query::new().test_id("card").test_id.as_deref(), Some("card"));
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Returns whether `element` satisfies every filter of this query.
    ///
    /// ```rust
    /// use rui_core::access::AccessRole;
    /// use rui_test::{Element, Query};
    /// use rui_core::geom::Rect;
    ///
    /// let element = Element {
    ///     id: 1,
    ///     role: AccessRole::Button,
    ///     name: Some(String::from("Increment")),
    ///     text: None,
    ///     value: None,
    ///     text_selection: None,
    ///     test_id: Some(String::from("increment")),
    ///     bounds: Rect::new(0.0, 0.0, 40.0, 20.0),
    ///     focused: false,
    ///     disabled: false,
    /// };
    /// assert!(Query::by_test_id("increment").matches(&element));
    /// assert!(!Query::by_role(AccessRole::Link).matches(&element));
    /// ```
    pub fn matches(&self, element: &Element) -> bool {
        self.role.is_none_or(|role| element.role == role)
            && self
                .name
                .as_ref()
                .is_none_or(|name| element.name.as_deref() == Some(name.as_str()))
            && self
                .text
                .as_ref()
                .is_none_or(|text| element.text.as_deref() == Some(text.as_str()))
            && self
                .test_id
                .as_ref()
                .is_none_or(|id| element.test_id.as_deref() == Some(id.as_str()))
    }
}

impl fmt::Display for Query {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = Vec::new();
        if let Some(role) = self.role {
            parts.push(format!("role={}", role_name(role)));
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

impl Serialize for Query {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        QueryRepr {
            role: self.role.map(|role| role_name(role).to_string()),
            name: self.name.clone(),
            text: self.text.clone(),
            test_id: self.test_id.clone(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Query {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let repr = QueryRepr::deserialize(deserializer)?;
        let role = match repr.role {
            Some(name) => Some(parse_role_name(&name).ok_or_else(|| {
                serde::de::Error::custom(format!("unknown accessibility role {name:?}"))
            })?),
            None => None,
        };
        Ok(Self {
            role,
            name: repr.name,
            text: repr.text,
            test_id: repr.test_id,
        })
    }
}

#[derive(Serialize, Deserialize)]
struct QueryRepr {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    test_id: Option<String>,
}

/// One rendered element as returned by a query.
///
/// # Example
///
/// ```rust
/// use rui_core::access::AccessRole;
/// use rui_core::geom::Rect;
/// use rui_test::Element;
///
/// let element = Element {
///     id: 7,
///     role: AccessRole::Button,
///     name: Some(String::from("Increment")),
///     text: None,
///     value: None,
///     text_selection: None,
///     test_id: Some(String::from("increment")),
///     bounds: Rect::new(10.0, 20.0, 120.0, 32.0),
///     focused: false,
///     disabled: false,
/// };
/// assert_eq!(element.role, AccessRole::Button);
/// assert_eq!(element.bounds.size.width, 120.0);
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Element {
    /// Raw node identifier; rebuild with [`Element::node_id`].
    pub id: u64,
    /// Accessibility role of the node.
    #[serde(with = "role_serde")]
    pub role: AccessRole,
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
    /// Painted bounds in window logical pixels: scroll and sticky offsets plus
    /// the transforms of the node and its ancestors, as an axis-aligned
    /// bounding box for rotations.
    #[serde(with = "rect_serde")]
    pub bounds: Rect,
    /// Whether the element currently has keyboard focus.
    pub focused: bool,
    /// Whether the element is disabled.
    pub disabled: bool,
}

impl Element {
    /// Returns the tree node identifier of this element.
    ///
    /// ```rust
    /// use rui_core::access::AccessRole;
    /// use rui_core::geom::Rect;
    /// use rui_core::tree::NodeId;
    /// use rui_test::Element;
    ///
    /// let element = Element {
    ///     id: 42,
    ///     role: AccessRole::Generic,
    ///     name: None,
    ///     text: None,
    ///     value: None,
    ///     text_selection: None,
    ///     test_id: None,
    ///     bounds: Rect::ZERO,
    ///     focused: false,
    ///     disabled: false,
    /// };
    /// assert_eq!(element.node_id(), NodeId(42));
    /// ```
    pub fn node_id(&self) -> NodeId {
        NodeId(self.id)
    }

    /// Returns the center of the element's bounds.
    ///
    /// ```rust
    /// use rui_core::access::AccessRole;
    /// use rui_core::geom::{Point, Rect};
    /// use rui_test::Element;
    ///
    /// let element = Element {
    ///     id: 1,
    ///     role: AccessRole::Button,
    ///     name: None,
    ///     text: None,
    ///     value: None,
    ///     text_selection: None,
    ///     test_id: None,
    ///     bounds: Rect::new(10.0, 20.0, 40.0, 20.0),
    ///     focused: false,
    ///     disabled: false,
    /// };
    /// assert_eq!(element.center(), Point::new(30.0, 30.0));
    /// ```
    pub fn center(&self) -> Point {
        Point::new(
            self.bounds.origin.x + self.bounds.size.width / 2.0,
            self.bounds.origin.y + self.bounds.size.height / 2.0,
        )
    }
}

/// Target of pointer input: either a query resolved to a unique element or an
/// absolute point in window logical pixels.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::Point;
/// use rui_test::{Query, Target};
///
/// let by_id: Target = Query::by_test_id("save").into();
/// let by_point: Target = Point::new(12.0, 8.0).into();
/// assert!(matches!(by_id, Target::Query(_)));
/// assert!(matches!(by_point, Target::Point(_)));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Resolves to the bounds center of the single matching element.
    Query(Query),
    /// Uses the point directly.
    Point(Point),
}

impl From<Query> for Target {
    fn from(query: Query) -> Self {
        Self::Query(query)
    }
}

impl From<Point> for Target {
    fn from(point: Point) -> Self {
        Self::Point(point)
    }
}

impl Serialize for Target {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Query(query) => TargetRepr::Query {
                query: query.clone(),
            }
            .serialize(serializer),
            Self::Point(point) => TargetRepr::Point {
                x: point.x,
                y: point.y,
            }
            .serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for Target {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match TargetRepr::deserialize(deserializer)? {
            TargetRepr::Query { query } => Ok(Self::Query(query)),
            TargetRepr::Point { x, y } => Ok(Self::Point(Point::new(x, y))),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum TargetRepr {
    Query { query: Query },
    Point { x: f32, y: f32 },
}

/// Modifier keys carried by a serialized key command.
///
/// # Example
///
/// ```rust
/// use rui_core::events::Modifiers;
/// use rui_test::ModifierState;
///
/// let state = ModifierState::from(Modifiers::new(true, false, false, false));
/// assert!(state.shift);
/// let back: Modifiers = state.into();
/// assert!(back.shift);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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

impl From<Modifiers> for ModifierState {
    fn from(modifiers: Modifiers) -> Self {
        Self {
            shift: modifiers.shift,
            control: modifiers.control,
            alt: modifiers.alt,
            meta: modifiers.meta,
            caps_lock: modifiers.caps_lock,
        }
    }
}

impl From<ModifierState> for Modifiers {
    fn from(state: ModifierState) -> Self {
        Modifiers {
            shift: state.shift,
            control: state.control,
            alt: state.alt,
            meta: state.meta,
            caps_lock: state.caps_lock,
        }
    }
}

/// A serializable interaction or inspection command.
///
/// Commands are the shared language between tests and the inspect server. Each
/// variant maps to one typed method on [`crate::HeadlessApp`].
///
/// # Example
///
/// ```rust
/// use rui_test::{Command, Query};
///
/// let command = Command::Click {
///     target: Query::by_test_id("increment").into(),
/// };
/// assert!(matches!(command, Command::Click { .. }));
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum Command {
    /// Returns every visible element matching the query.
    Query {
        /// Filters selecting the elements.
        query: Query,
    },
    /// Clicks the center of the target with a pointer press and release.
    Click {
        /// Element or point to click.
        target: Target,
    },
    /// Types text as a sequence of character key events.
    TypeText {
        /// Text to insert.
        text: String,
    },
    /// Presses and releases one key by name, for example `"Enter"` or `"a"`.
    Key {
        /// Key name; named keys are matched case-insensitively.
        key: String,
        /// Modifier keys held while pressing the key.
        #[serde(default)]
        modifiers: ModifierState,
    },
    /// Scrolls at the center of the target by the given delta.
    Scroll {
        /// Element or point whose hit-tested ancestor receives the scroll.
        target: Target,
        /// Horizontal delta in logical pixels.
        dx: f32,
        /// Vertical delta in logical pixels.
        dy: f32,
    },
    /// Presses at one target, moves to another, and releases.
    Drag {
        /// Start point or element center.
        from: Target,
        /// End point or element center.
        to: Target,
        /// Number of intermediate pointer moves.
        #[serde(default = "default_drag_steps")]
        steps: u32,
    },
    /// Moves the pointer over a target without pressing, triggering hover
    /// state.
    Hover {
        /// Element or point to hover.
        target: Target,
    },
    /// Captures the current frame as a PNG screenshot.
    Screenshot,
    /// Pumps frames and advances virtual time until the query matches exactly
    /// one element or the timeout expires.
    WaitFor {
        /// Filters selecting the expected element.
        query: Query,
        /// Maximum virtual time to wait in milliseconds.
        timeout_ms: u64,
    },
    /// Advances the virtual clock and renders a frame when work is pending.
    AdvanceTime {
        /// Milliseconds to advance.
        ms: u64,
    },
    /// Switches the tree between light and dark mode.
    SetDarkMode {
        /// `true` selects dark mode.
        dark: bool,
    },
}

fn default_drag_steps() -> u32 {
    4
}

/// Result of executing one [`Command`].
///
/// # Example
///
/// ```rust
/// use rui_test::CommandResult;
///
/// let result = CommandResult::Done;
/// assert_eq!(result, CommandResult::Done);
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum CommandResult {
    /// Elements returned by a query, in document order.
    Query {
        /// Matching elements.
        elements: Vec<Element>,
    },
    /// The command completed without a payload.
    Done,
    /// PNG bytes of a screenshot.
    Screenshot {
        /// Physical width in pixels.
        width: u32,
        /// Physical height in pixels.
        height: u32,
        /// Encoded PNG data.
        png: Vec<u8>,
    },
    /// The waited-for element and the virtual time spent.
    Waited {
        /// The matched element.
        element: Element,
        /// Virtual milliseconds spent waiting.
        elapsed_ms: u64,
    },
    /// New virtual clock value and number of frames rendered.
    TimeAdvanced {
        /// Total virtual clock time in milliseconds.
        elapsed_ms: u64,
        /// Frames rendered while advancing.
        frames: u32,
    },
}

/// Resolves a key name into a logical key and optional text for a key press.
///
/// Named keys are matched case-insensitively (`"Enter"`, `"escape"`, `"Tab"`,
/// `"ArrowUp"`, `"PageDown"`, `"Space"`, modifier names, and common aliases);
/// a single character resolves to [`Key::Character`] with itself as text.
/// Anything else is an error naming the unknown key.
///
/// # Example
///
/// ```rust
/// use rui_core::events::{Key, NamedKey};
/// use rui_test::parse_key_name;
///
/// let (key, text) = parse_key_name("Enter").expect("named key");
/// assert_eq!(key, Key::Named(NamedKey::Enter));
/// assert_eq!(text, None);
/// let (key, text) = parse_key_name("a").expect("character key");
/// assert_eq!(key, Key::Character(String::from("a")));
/// assert_eq!(text.as_deref(), Some("a"));
/// assert!(parse_key_name("NotAKey").is_err());
/// ```
pub fn parse_key_name(name: &str) -> Result<(Key, Option<String>), String> {
    let normalized = name.to_ascii_lowercase();
    let named = match normalized.as_str() {
        "enter" | "return" => Some(NamedKey::Enter),
        "escape" | "esc" => Some(NamedKey::Escape),
        "tab" => Some(NamedKey::Tab),
        "backspace" => Some(NamedKey::Backspace),
        "delete" => Some(NamedKey::Delete),
        "insert" => Some(NamedKey::Insert),
        "home" => Some(NamedKey::Home),
        "end" => Some(NamedKey::End),
        "pageup" | "page_up" => Some(NamedKey::PageUp),
        "pagedown" | "page_down" => Some(NamedKey::PageDown),
        "arrowup" | "up" => Some(NamedKey::ArrowUp),
        "arrowdown" | "down" => Some(NamedKey::ArrowDown),
        "arrowleft" | "left" => Some(NamedKey::ArrowLeft),
        "arrowright" | "right" => Some(NamedKey::ArrowRight),
        "space" => Some(NamedKey::Space),
        "shift" => Some(NamedKey::Shift),
        "control" | "ctrl" => Some(NamedKey::Control),
        "alt" | "option" => Some(NamedKey::Alt),
        "meta" | "command" | "cmd" | "super" => Some(NamedKey::Meta),
        "capslock" | "caps_lock" => Some(NamedKey::CapsLock),
        _ => None,
    };
    if let Some(named) = named {
        let text = if matches!(named, NamedKey::Space) {
            Some(String::from(" "))
        } else {
            None
        };
        return Ok((Key::Named(named), text));
    }
    if name.chars().count() == 1 {
        let key = Key::Character(name.to_string());
        return Ok((key, Some(name.to_string())));
    }
    Err(format!("unknown key name {name:?}"))
}

mod role_serde {
    use rui_core::access::AccessRole;
    use serde::{Deserialize, Deserializer, Serializer};

    use super::{parse_role_name, role_name};

    pub fn serialize<S: Serializer>(role: &AccessRole, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(role_name(*role))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<AccessRole, D::Error> {
        let name = String::deserialize(deserializer)?;
        parse_role_name(&name)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown accessibility role {name:?}")))
    }
}

mod rect_serde {
    use rui_core::geom::Rect;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    struct RectRepr {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    }

    pub fn serialize<S: Serializer>(rect: &Rect, serializer: S) -> Result<S::Ok, S::Error> {
        RectRepr {
            x: rect.origin.x,
            y: rect.origin.y,
            width: rect.size.width,
            height: rect.size.height,
        }
        .serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Rect, D::Error> {
        let repr = RectRepr::deserialize(deserializer)?;
        Ok(Rect::new(repr.x, repr.y, repr.width, repr.height))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_serde<T: Serialize + for<'de> Deserialize<'de>>() {}

    #[test]
    fn command_types_are_serializable_and_cloneable() {
        assert_serde::<Query>();
        assert_serde::<Target>();
        assert_serde::<Element>();
        assert_serde::<ModifierState>();
        assert_serde::<Command>();
        assert_serde::<CommandResult>();
    }

    #[test]
    fn role_names_round_trip() {
        let roles = [
            AccessRole::Generic,
            AccessRole::Button,
            AccessRole::StaticText,
            AccessRole::Dialog,
            AccessRole::AlertDialog,
            AccessRole::ProgressIndicator,
            AccessRole::ScrollBar,
            AccessRole::TextInput,
            AccessRole::MultilineTextInput,
            AccessRole::ComboBox,
            AccessRole::MenuItemCheckbox,
            AccessRole::MenuItemRadio,
            AccessRole::Table,
            AccessRole::Row,
            AccessRole::Cell,
            AccessRole::ColumnHeader,
            AccessRole::RowHeader,
            AccessRole::Tree,
            AccessRole::TreeItem,
            AccessRole::Separator,
            AccessRole::Splitter,
        ];
        for role in roles {
            let name = role_name(role);
            assert_eq!(parse_role_name(name), Some(role), "{name}");
        }
    }

    #[test]
    fn key_names_map_to_core_keys() {
        assert_eq!(
            parse_key_name("Enter").unwrap(),
            (Key::Named(NamedKey::Enter), None)
        );
        assert_eq!(
            parse_key_name("a").unwrap(),
            (Key::Character(String::from("a")), Some(String::from("a")))
        );
        assert!(parse_key_name("not-a-key").is_err());
    }
}
