//! Platform-neutral accessibility tree types.
//!
//! The frame pipeline produces an [`AccessUpdate`] that the platform adapter maps to
//! AccessKit nodes. Both types are owned by `rui-core` so tests can inspect them
//! without linking a platform backend.

use crate::geom::Rect;
use crate::traits::TextSelection;
use crate::tree::NodeId;

/// Semantic role of an accessible node.
///
/// # Example
///
/// ```rust
/// use rui_core::access::AccessRole;
///
/// assert_eq!(AccessRole::Button, AccessRole::Button);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AccessRole {
    /// Generic container with no specific semantics.
    Generic,
    /// Top-level application.
    Application,
    /// Window or dialog frame.
    Window,
    /// Push button.
    Button,
    /// Checkbox, optionally tri-state.
    Checkbox,
    /// Radio button.
    Radio,
    /// Group of radio buttons.
    RadioGroup,
    /// On/off switch.
    Switch,
    /// Range slider.
    Slider,
    /// Single-line text input.
    TextInput,
    /// Multi-line text input.
    MultilineTextInput,
    /// Hyperlink.
    Link,
    /// Image with an optional label.
    Image,
    /// Heading with a level encoded in the label or description.
    Heading,
    /// List container.
    List,
    /// List item.
    ListItem,
    /// Table grid.
    Table,
    /// Row inside a table, tree grid, or tree.
    Row,
    /// Cell inside a table row.
    Cell,
    /// Column header cell.
    ColumnHeader,
    /// Row header cell.
    RowHeader,
    /// Tree view.
    Tree,
    /// Item inside a tree view.
    TreeItem,
    /// Menu container.
    Menu,
    /// Menu bar.
    MenuBar,
    /// Menu item.
    MenuItem,
    /// Checkable menu item.
    MenuItemCheckbox,
    /// Radio menu item.
    MenuItemRadio,
    /// Modal or non-modal dialog.
    Dialog,
    /// Alert dialog.
    AlertDialog,
    /// Tooltip text.
    Tooltip,
    /// Tab list container.
    TabList,
    /// Tab control.
    Tab,
    /// Tab panel content.
    TabPanel,
    /// Combo box input.
    ComboBox,
    /// List box.
    ListBox,
    /// Option inside a list box or combo box.
    Option,
    /// Progress indicator.
    ProgressIndicator,
    /// Scroll bar.
    ScrollBar,
    /// Separator line.
    Separator,
    /// Resizable splitter between two panes.
    Splitter,
    /// Group of related controls.
    Group,
    /// Named landmark region.
    Region,
    /// Live status message.
    Status,
    /// Assertive alert message.
    Alert,
    /// Document root.
    Document,
    /// Paragraph of text.
    Paragraph,
    /// Static text run.
    StaticText,
    /// Text run within an editable text control.
    TextRun,
}

/// Position within an accessibility text run, measured in grapheme clusters.
///
/// # Example
///
/// ```rust
/// use rui_core::access::AccessTextPosition;
/// use rui_core::tree::NodeId;
///
/// let position = AccessTextPosition::new(NodeId(2), 3);
/// assert_eq!(position.character_index, 3);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AccessTextPosition {
    /// Text-run node containing the position.
    pub node: NodeId,
    /// Grapheme-cluster index within the text run.
    pub character_index: usize,
}

impl AccessTextPosition {
    /// Creates a position in a text run.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::access::AccessTextPosition;
    /// use rui_core::tree::NodeId;
    ///
    /// let position = AccessTextPosition::new(NodeId(2), 0);
    /// assert_eq!(position.node, NodeId(2));
    /// ```
    pub const fn new(node: NodeId, character_index: usize) -> Self {
        Self {
            node,
            character_index,
        }
    }
}

/// Anchor and focus of an accessibility text selection.
///
/// # Example
///
/// ```rust
/// use rui_core::access::{AccessTextPosition, AccessTextSelection};
/// use rui_core::tree::NodeId;
///
/// let caret = AccessTextPosition::new(NodeId(2), 1);
/// let selection = AccessTextSelection::new(caret, caret);
/// assert_eq!(selection.anchor, selection.focus);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AccessTextSelection {
    /// Fixed end of the selection.
    pub anchor: AccessTextPosition,
    /// Moving end of the selection.
    pub focus: AccessTextPosition,
}

impl AccessTextSelection {
    /// Creates a selection from an anchor and focus.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::access::{AccessTextPosition, AccessTextSelection};
    /// use rui_core::tree::NodeId;
    ///
    /// let anchor = AccessTextPosition::new(NodeId(2), 0);
    /// let focus = AccessTextPosition::new(NodeId(2), 2);
    /// assert_eq!(AccessTextSelection::new(anchor, focus).focus, focus);
    /// ```
    pub const fn new(anchor: AccessTextPosition, focus: AccessTextPosition) -> Self {
        Self { anchor, focus }
    }
}

/// Checked state of a checkbox, switch, or checkable menu item.
///
/// ```rust
/// use rui_core::access::AccessChecked;
///
/// assert_ne!(AccessChecked::Mixed, AccessChecked::True);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AccessChecked {
    /// Not checked.
    False,
    /// Checked.
    True,
    /// Partially checked.
    Mixed,
}

/// Orientation of an accessible control.
///
/// # Example
///
/// ```rust
/// use rui_core::access::AccessOrientation;
///
/// assert_ne!(AccessOrientation::Horizontal, AccessOrientation::Vertical);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AccessOrientation {
    /// Horizontal orientation.
    Horizontal,
    /// Vertical orientation.
    Vertical,
}

/// Priority with which updates to a live region are announced.
///
/// # Example
///
/// ```rust
/// use rui_core::access::AccessLive;
///
/// assert_ne!(AccessLive::Polite, AccessLive::Assertive);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AccessLive {
    /// Changes are not announced.
    Off,
    /// Changes are announced at the next graceful opportunity.
    Polite,
    /// Changes are announced immediately.
    Assertive,
}

/// Invalid state of a form control or editable field (ARIA `aria-invalid`).
///
/// # Example
///
/// ```rust
/// use rui_core::access::AccessInvalid;
///
/// assert_ne!(AccessInvalid::True, AccessInvalid::Spelling);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AccessInvalid {
    /// The value is invalid for any reason.
    True,
    /// The value has a grammar error.
    Grammar,
    /// The value has a spelling error.
    Spelling,
}

/// One node in the accessibility tree.
///
/// # Example
///
/// ```rust
/// use rui_core::access::{AccessNode, AccessRole};
/// use rui_core::tree::NodeId;
///
/// let node = AccessNode::new(NodeId(1), AccessRole::Button)
///     .with_label("Save");
/// assert_eq!(node.label.as_deref(), Some("Save"));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct AccessNode {
    /// Layout or element node identifier.
    pub id: NodeId,
    /// Semantic role.
    pub role: AccessRole,
    /// Accessible name.
    pub label: Option<String>,
    /// Additional description or help text.
    pub description: Option<String>,
    /// Current value for inputs and sliders.
    pub value: Option<String>,
    /// Whether an editor obscures its text, as a password field does. Platform
    /// adapters must omit the value, text selection, and character lengths.
    pub obscured: bool,
    /// Current numeric value of a range widget (ARIA `aria-valuenow`).
    pub numeric_value: Option<f64>,
    /// Minimum allowed numeric value of a range widget (ARIA `aria-valuemin`).
    pub min_numeric_value: Option<f64>,
    /// Maximum allowed numeric value of a range widget (ARIA `aria-valuemax`).
    pub max_numeric_value: Option<f64>,
    /// Amount by which the numeric value changes per step. ARIA has no step
    /// attribute; the pipeline reads the rust-ui `data-a11y-step` attribute.
    pub numeric_value_step: Option<f64>,
    /// Amount by which the numeric value changes for a large step (page
    /// up/down). Read from the rust-ui `data-a11y-big-step` attribute.
    pub numeric_value_jump: Option<f64>,
    /// Bounds in window logical pixels.
    pub bounds: Rect,
    /// Whether the node is disabled.
    pub disabled: bool,
    /// Invalid state of a form control (ARIA `aria-invalid`).
    pub invalid: Option<AccessInvalid>,
    /// Whether the node can receive focus.
    pub focusable: bool,
    /// Whether the node currently has focus.
    pub focused: bool,
    /// Expanded state for disclosure-style controls.
    pub expanded: Option<bool>,
    /// Selected state for options and tabs.
    pub selected: Option<bool>,
    /// Identifier of the active descendant for composite widgets that keep
    /// keyboard focus on the container while pointing at an inner item, such
    /// as a combobox input pointing at the highlighted option.
    pub active_descendant: Option<NodeId>,
    /// Checked state of checkable controls (ARIA `aria-checked`) and pressed
    /// state of toggle buttons (ARIA `aria-pressed`).
    pub checked: Option<AccessChecked>,
    /// Orientation of the control (ARIA `aria-orientation`).
    pub orientation: Option<AccessOrientation>,
    /// Live-region priority (ARIA `aria-live`). `None` lets the platform
    /// adapter apply the role defaults (`Status` polite, `Alert` assertive).
    pub live: Option<AccessLive>,
    /// Whether this dialog is modal (ARIA `aria-modal`).
    pub modal: bool,
    /// Identifier of the test hook, when present.
    pub test_id: Option<String>,
    /// Actions supported by this node. Data carried by an action is illustrative;
    /// assistive technology supplies the actual data with each request.
    pub actions: Vec<AccessAction>,
    /// Current selection for an editable text control, in AccessKit grapheme
    /// positions.
    pub text_selection: Option<AccessTextSelection>,
    /// Editor selection anchor and focus in UTF-8 byte offsets. `None` for
    /// non-editable nodes, during IME preedit, and while text is obscured.
    pub editor_selection: Option<TextSelection>,
    /// UTF-8 byte length of each selectable character in a text run's value. A
    /// character is the smallest unit the editor can select (a grapheme cluster
    /// for the parley editor); the lengths sum to the value's byte length.
    pub character_lengths: Vec<u8>,
    /// Character index at which each word of a text run's value starts.
    ///
    /// Sorted and capped at `u8::MAX`, because AccessKit transports word starts
    /// as single bytes. The first character always starts a word.
    pub word_starts: Vec<u8>,
    /// Horizontal position of each character of a text run's value within the
    /// run's bounds, in logical pixels.
    pub character_positions: Vec<f32>,
    /// Advance width of each character of a text run's value in logical pixels.
    pub character_widths: Vec<f32>,
    /// Child node identifiers in document order.
    pub children: Vec<NodeId>,
}

impl AccessNode {
    /// Creates a node with default state and no children.
    ///
    /// ```rust
    /// use rui_core::access::{AccessNode, AccessRole};
    /// use rui_core::tree::NodeId;
    ///
    /// let node = AccessNode::new(NodeId(2), AccessRole::Dialog);
    /// assert_eq!(node.role, AccessRole::Dialog);
    /// assert!(!node.disabled);
    /// ```
    pub fn new(id: NodeId, role: AccessRole) -> Self {
        Self {
            id,
            role,
            label: None,
            description: None,
            value: None,
            obscured: false,
            numeric_value: None,
            min_numeric_value: None,
            max_numeric_value: None,
            numeric_value_step: None,
            numeric_value_jump: None,
            bounds: Rect::ZERO,
            disabled: false,
            invalid: None,
            focusable: false,
            focused: false,
            expanded: None,
            selected: None,
            active_descendant: None,
            checked: None,
            orientation: None,
            live: None,
            modal: false,
            test_id: None,
            actions: Vec::new(),
            text_selection: None,
            editor_selection: None,
            character_lengths: Vec::new(),
            word_starts: Vec::new(),
            character_positions: Vec::new(),
            character_widths: Vec::new(),
            children: Vec::new(),
        }
    }

    /// Sets the accessible label.
    ///
    /// ```rust
    /// use rui_core::access::{AccessNode, AccessRole};
    /// use rui_core::tree::NodeId;
    ///
    /// let node = AccessNode::new(NodeId(1), AccessRole::Button).with_label("Close");
    /// assert_eq!(node.label.as_deref(), Some("Close"));
    /// ```
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Sets the accessible description.
    ///
    /// ```rust
    /// use rui_core::access::{AccessNode, AccessRole};
    /// use rui_core::tree::NodeId;
    ///
    /// let node = AccessNode::new(NodeId(1), AccessRole::Button).with_description("Closes the dialog");
    /// assert_eq!(node.description.as_deref(), Some("Closes the dialog"));
    /// ```
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
}

/// Incremental accessibility update emitted by a frame.
///
/// # Example
///
/// ```rust
/// use rui_core::access::{AccessNode, AccessRole, AccessUpdate};
/// use rui_core::tree::NodeId;
///
/// let mut update = AccessUpdate::default();
/// update.upsert(AccessNode::new(NodeId(1), AccessRole::Button));
/// assert_eq!(update.nodes.len(), 1);
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AccessUpdate {
    /// Nodes that were created or changed in this update.
    pub nodes: Vec<AccessNode>,
    /// Nodes whose only change is their position, for example inside a
    /// scrolled container. Consumers apply the bounds to their stored node
    /// instead of receiving a full copy; the core only moves nodes it
    /// published in an earlier update.
    ///
    /// Consumers apply `nodes`, then `moved`, then `removed`. When updates
    /// from several frames are merged into one, a later full node supersedes
    /// earlier moves and removals of the same id, and a later removal
    /// supersedes earlier nodes and moves.
    pub moved: Vec<(NodeId, Rect)>,
    /// Node identifiers removed since the previous update.
    pub removed: Vec<NodeId>,
    /// Identifier of the newly focused node. `None` means unchanged unless
    /// [`focus_cleared`](Self::focus_cleared) is set.
    pub focus: Option<NodeId>,
    /// Whether keyboard focus moved from a node to no node.
    pub focus_cleared: bool,
}

impl AccessUpdate {
    /// Creates an empty update.
    ///
    /// ```rust
    /// use rui_core::access::AccessUpdate;
    ///
    /// assert!(AccessUpdate::new().is_empty());
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds or replaces a node in the update.
    ///
    /// ```rust
    /// use rui_core::access::{AccessNode, AccessRole, AccessUpdate};
    /// use rui_core::tree::NodeId;
    ///
    /// let mut update = AccessUpdate::new();
    /// update.upsert(AccessNode::new(NodeId(1), AccessRole::Generic));
    /// assert_eq!(update.nodes.len(), 1);
    /// ```
    pub fn upsert(&mut self, node: AccessNode) {
        self.nodes.push(node);
    }

    /// Marks a node as removed in the update.
    ///
    /// ```rust
    /// use rui_core::access::AccessUpdate;
    /// use rui_core::tree::NodeId;
    ///
    /// let mut update = AccessUpdate::new();
    /// update.remove(NodeId(3));
    /// assert_eq!(update.removed, vec![NodeId(3)]);
    /// ```
    pub fn remove(&mut self, id: NodeId) {
        self.removed.push(id);
    }

    /// Marks keyboard focus as cleared.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::access::AccessUpdate;
    ///
    /// let mut update = AccessUpdate::new();
    /// update.clear_focus();
    /// assert!(update.focus_cleared);
    /// assert!(!update.is_empty());
    /// ```
    pub fn clear_focus(&mut self) {
        self.focus = None;
        self.focus_cleared = true;
    }

    /// Returns `true` when there are no changed, moved, or removed nodes and no
    /// focus change.
    ///
    /// ```rust
    /// use rui_core::access::AccessUpdate;
    ///
    /// assert!(AccessUpdate::default().is_empty());
    /// ```
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
            && self.moved.is_empty()
            && self.removed.is_empty()
            && self.focus.is_none()
            && !self.focus_cleared
    }
}

/// Action requested by an assistive technology on an accessible node.
///
/// Platform adapters translate AccessKit action requests into this type and pass
/// them to `AppHandler::access_action`.
///
/// # Example
///
/// ```rust
/// use rui_core::access::AccessAction;
///
/// let action = AccessAction::SetValue(String::from("42"));
/// assert!(matches!(action, AccessAction::SetValue(_)));
/// assert_ne!(AccessAction::Increment, AccessAction::Decrement);
/// ```
///
/// `Eq` is intentionally not derived: [`AccessAction::SetNumericValue`]
/// carries an `f64`, which has no total equality.
#[derive(Clone, Debug, PartialEq)]
pub enum AccessAction {
    /// Activate the element like a click.
    Click,
    /// Move keyboard focus to the element.
    Focus,
    /// Remove keyboard focus from the element.
    Blur,
    /// Toggle a checkable control.
    Toggle,
    /// Increase a slider or numeric value.
    Increment,
    /// Decrease a slider or numeric value.
    Decrement,
    /// Replace an editable value with the given text.
    SetValue(String),
    /// Replace the numeric value of a range widget with the given value.
    SetNumericValue(f64),
    /// Replace only the selected text with the given text.
    ReplaceSelectedText(String),
    /// Move the caret or text selection to the given grapheme positions.
    SetTextSelection(AccessTextSelection),
    /// Scroll the container up.
    ScrollUp,
    /// Scroll the container down.
    ScrollDown,
    /// Expand a disclosure or collapsible section.
    Expand,
    /// Collapse a disclosure or collapsible section.
    Collapse,
}
