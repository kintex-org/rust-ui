//! Plain data types for source positions, patches, and comparison outcomes.
//!
//! None of these types depend on `syn` or `proc_macro2`, so callers can serialize
//! them later without exposing compiler types.

use std::fmt;

/// A one-based source position matching `line!()` and `column!()`.
///
/// Columns count Unicode scalar values from one, just like `column!()`, so an
/// umlaut before a tag still yields the same column as the macro expansion.
/// For elements this is the position of the first character of the tag name,
/// which matches the `SourceLocation` attached by `view!`.
///
/// # Example
///
/// ```
/// use rui_template::SourcePosition;
/// assert_eq!(SourcePosition::new(4, 7).to_string(), "4:7");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourcePosition {
    /// One-based line number.
    pub line: u32,
    /// One-based column number in characters.
    pub column: u32,
}

impl SourcePosition {
    /// Creates a source position from one-based line and column values.
    ///
    /// # Example
    ///
    /// ```
    /// use rui_template::SourcePosition;
    /// let position = SourcePosition::new(12, 5);
    /// assert_eq!((position.line, position.column), (12, 5));
    /// ```
    pub const fn new(line: u32, column: u32) -> Self {
        Self { line, column }
    }
}

impl fmt::Display for SourcePosition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.column)
    }
}

/// A source position together with the file name supplied by the caller.
///
/// # Example
///
/// ```
/// use rui_template::SourceLocation;
/// let location = SourceLocation::new("src/main.rs", 3, 9);
/// assert_eq!(location.to_string(), "src/main.rs:3:9");
/// ```
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceLocation {
    /// File name exactly as supplied by the caller.
    pub file: String,
    /// One-based line number.
    pub line: u32,
    /// One-based column number in characters.
    pub column: u32,
}

impl SourceLocation {
    /// Creates a source location with the caller-provided file name.
    ///
    /// # Example
    ///
    /// ```
    /// use rui_template::SourceLocation;
    /// let location = SourceLocation::new("app.rs", 1, 1);
    /// assert_eq!(location.file, "app.rs");
    /// ```
    pub fn new(file: impl Into<String>, line: u32, column: u32) -> Self {
        Self {
            file: file.into(),
            line,
            column,
        }
    }

    /// Returns the position without the file name.
    ///
    /// # Example
    ///
    /// ```
    /// use rui_template::{SourceLocation, SourcePosition};
    /// let location = SourceLocation::new("app.rs", 8, 2);
    /// assert_eq!(location.position(), SourcePosition::new(8, 2));
    /// ```
    pub fn position(&self) -> SourcePosition {
        SourcePosition::new(self.line, self.column)
    }
}

impl fmt::Display for SourceLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}:{}", self.file, self.line, self.column)
    }
}

/// The nearest anchored parent of a children list.
///
/// Patch addresses always use baseline positions. A `Template` anchor is used
/// when no enclosing element exists, for example for the root text of a
/// `view!` block or children of a root fragment or root control element.
///
/// # Example
///
/// ```
/// use rui_template::{ParentAnchor, SourcePosition};
/// let anchor = ParentAnchor::Element { baseline: SourcePosition::new(3, 9) };
/// assert!(matches!(anchor, ParentAnchor::Element { .. }));
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ParentAnchor {
    /// Children of an element or component tag, addressed by its baseline tag position.
    Element {
        /// Baseline position of the element tag.
        baseline: SourcePosition,
    },
    /// The root list of a `view!` invocation, addressed by its baseline position.
    Template {
        /// Baseline position of the `view!` macro invocation.
        baseline: SourcePosition,
    },
}

/// Addresses one children list inside a template.
///
/// `path` descends through transparent containers (fragments, `<For>`, and
/// `<Show>`). Each entry is the zero-based baseline child index of the next
/// transparent container in its parent list. An empty path addresses the direct
/// children list of an anchor element, the children of a root fragment, or the
/// root-level text list. For a root `<For>` or `<Show>`, path `[0]` addresses
/// its children because the control element is the single node at index 0 of
/// the transparent template root list. A root element addresses its children
/// through [`ParentAnchor::Element`] with an empty path. All indices are
/// baseline indices, never positions in the edited file.
///
/// # Example
///
/// ```
/// use rui_template::{ChildList, ParentAnchor, SourcePosition};
/// let list = ChildList {
///     anchor: ParentAnchor::Element { baseline: SourcePosition::new(2, 5) },
///     path: Vec::new(),
/// };
/// assert!(list.path.is_empty());
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ChildList {
    /// Nearest element or template root that anchors the list.
    pub anchor: ParentAnchor,
    /// Child indices of transparent containers from the anchor to this list.
    pub path: Vec<u32>,
}

/// A child node inside a children list.
///
/// Static text is addressed by the parent element position and child index; if
/// no element encloses the text, the template root rule in [`ChildList`]
/// applies.
///
/// # Example
///
/// ```
/// use rui_template::{ChildAddress, ChildList, ParentAnchor, SourcePosition};
/// let target = ChildAddress {
///     parent: ChildList {
///         anchor: ParentAnchor::Element { baseline: SourcePosition::new(2, 5) },
///         path: Vec::new(),
///     },
///     child_index: 1,
/// };
/// assert_eq!(target.child_index, 1);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ChildAddress {
    /// The children list that contains the node.
    pub parent: ChildList,
    /// Zero-based child index in that list.
    pub child_index: u32,
}

/// A static attribute value that can be patched without recompiling.
///
/// # Example
///
/// ```
/// use rui_template::StaticAttrValue;
/// assert_eq!(StaticAttrValue::Bool(true), StaticAttrValue::Bool(true));
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum StaticAttrValue {
    /// A string literal or character literal converted to text.
    String(String),
    /// A numeric literal represented by its decimal digits.
    Number(String),
    /// A boolean literal or a bare boolean attribute.
    Bool(bool),
}

/// A static, patchable attribute.
///
/// # Example
///
/// ```
/// use rui_template::{StaticAttr, StaticAttrValue};
/// let attr = StaticAttr { name: "label".into(), value: StaticAttrValue::String("OK".into()) };
/// assert_eq!(attr.name, "label");
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StaticAttr {
    /// Canonical attribute name, for example `test_id` or `role`.
    pub name: String,
    /// Static literal value.
    pub value: StaticAttrValue,
}

/// Complete description of a static intrinsic subtree to build at runtime.
///
/// Static subtrees contain only intrinsic elements, static attributes, static
/// class literals, and text; they never contain expressions, handlers,
/// conditional classes, components, `<For>`, or `<Show>`.
///
/// # Example
///
/// ```
/// use rui_template::{StaticChildSpec, StaticElementSpec};
/// let element = StaticElementSpec {
///     tag: "div".into(),
///     class: Some("flex".into()),
///     attributes: Vec::new(),
///     children: vec![StaticChildSpec::Text("Hi".into())],
/// };
/// assert_eq!(element.tag, "div");
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StaticElementSpec {
    /// Intrinsic tag name.
    pub tag: String,
    /// Static `class` literal, if present.
    pub class: Option<String>,
    /// Static attributes in canonical name order.
    pub attributes: Vec<StaticAttr>,
    /// Static children in source order.
    pub children: Vec<StaticChildSpec>,
}

/// One child of a [`StaticElementSpec`].
///
/// # Example
///
/// ```
/// use rui_template::StaticChildSpec;
/// let text = StaticChildSpec::Text("Hello".into());
/// assert!(matches!(text, StaticChildSpec::Text(_)));
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum StaticChildSpec {
    /// A nested static intrinsic element.
    Element(StaticElementSpec),
    /// A static text literal.
    Text(String),
}

/// The kind of a scanned macro invocation.
///
/// # Example
///
/// ```
/// use rui_template::MacroKind;
/// assert_ne!(MacroKind::View, MacroKind::Tw);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MacroKind {
    /// A `view!` invocation.
    View,
    /// A `tw!` invocation.
    Tw,
    /// A `variants!` invocation.
    Variants,
}

/// The kind of a class-text macro.
///
/// # Example
///
/// ```
/// use rui_template::ClassMacroKind;
/// assert_ne!(ClassMacroKind::Tw, ClassMacroKind::Variants);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClassMacroKind {
    /// A `tw!` invocation.
    Tw,
    /// A `variants!` invocation.
    Variants,
}

/// One class string literal inside a `tw!` or `variants!` invocation.
///
/// # Example
///
/// ```
/// use rui_template::{ClassLiteral, SourcePosition};
/// let literal = ClassLiteral {
///     key: "arg0".into(),
///     index: 0,
///     location: SourcePosition::new(4, 12),
///     value: "flex".into(),
/// };
/// assert_eq!(literal.value, "flex");
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ClassLiteral {
    /// Semantic key such as `arg0` or `ButtonStyle.variant.outline`.
    pub key: String,
    /// Zero-based literal index inside the macro invocation.
    pub index: u32,
    /// One-based source position of the string literal.
    pub location: SourcePosition,
    /// Class text content without quotes.
    pub value: String,
}

/// Parsed form of a `tw!` or `variants!` invocation.
///
/// # Example
///
/// ```
/// use rui_template::{ClassMacroKind, ClassMacroModel, SourcePosition};
/// let model = ClassMacroModel {
///     kind: ClassMacroKind::Tw,
///     invocation: SourcePosition::new(1, 15),
///     literals: Vec::new(),
///     signature: "\"<str>\"".into(),
/// };
/// assert_eq!(model.kind, ClassMacroKind::Tw);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassMacroModel {
    /// The macro kind.
    pub kind: ClassMacroKind,
    /// Baseline invocation position of the macro name.
    pub invocation: SourcePosition,
    /// Class string literals in source order.
    pub literals: Vec<ClassLiteral>,
    /// Normalized token signature with class string contents masked.
    pub signature: String,
}

/// One hot-reload patch.
///
/// Every source position in a patch refers to the baseline of the last build,
/// never to the edited file. Value patches (`Class`, `ConditionalClass`,
/// `Text` with two values, `Attribute`, `ClassText`) are emitted before
/// structural patches and address baseline positions. Structural patch indices
/// are zero-based positions in the working children list after earlier
/// structural patches for the same list have been applied; structural patches
/// are emitted depth-first, so patches inside a child come before patches that
/// move or insert it in an enclosing list. A `MoveSubtree` removes the child at
/// `from_index` and inserts it again at `to_index` (its final index in the
/// shortened list). `Text` with `old: Some(_), new: None` removes and
/// `old: None, new: Some(_)` inserts a text child; inserted static subtrees
/// have no baseline location. Undoing an edit back to the baseline yields
/// [`DiffOutcome::Unchanged`] and restores the original state.
///
/// # Example
///
/// ```
/// use rui_template::{Patch, SourcePosition};
/// let patch = Patch::Class {
///     target: SourcePosition::new(3, 9),
///     old: Some("flex".into()),
///     new: Some("grid".into()),
/// };
/// assert!(matches!(patch, Patch::Class { .. }));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Patch {
    /// A static `class` literal on an element or component was changed, added, or removed.
    Class {
        /// Baseline tag position of the element or component.
        target: SourcePosition,
        /// Previous static class text, or `None` when the attribute was absent.
        old: Option<String>,
        /// New static class text, or `None` when the attribute was removed.
        new: Option<String>,
    },
    /// The class name of an existing `class:name=condition` entry changed.
    ConditionalClass {
        /// Baseline tag position of the element or component.
        target: SourcePosition,
        /// Normalized condition expression that stayed the same.
        condition: String,
        /// Previous class name.
        old: String,
        /// New class name.
        new: String,
    },
    /// Static text content changed, was inserted, or was removed.
    Text {
        /// Address of the text child relative to its baseline parent.
        target: ChildAddress,
        /// Previous text, or `None` for an inserted text child.
        old: Option<String>,
        /// New text, or `None` for a removed text child.
        new: Option<String>,
    },
    /// A static attribute on an intrinsic element changed, was added, or removed.
    Attribute {
        /// Baseline tag position of the element.
        target: SourcePosition,
        /// Canonical attribute name.
        name: String,
        /// Previous value, or `None` when the attribute was added.
        old: Option<StaticAttrValue>,
        /// New value, or `None` when the attribute was removed.
        new: Option<StaticAttrValue>,
    },
    /// A static intrinsic subtree was inserted into a children list.
    InsertSubtree {
        /// Baseline address of the target children list.
        parent: ChildList,
        /// Zero-based insertion index in the current working list.
        index: u32,
        /// Complete description used to build the subtree.
        subtree: StaticElementSpec,
    },
    /// A static intrinsic subtree was removed from a children list.
    RemoveSubtree {
        /// Address of the removed static element in the working list.
        target: ChildAddress,
        /// Baseline tag position of the removed element.
        baseline: SourcePosition,
    },
    /// A static intrinsic subtree was moved inside its children list.
    MoveSubtree {
        /// Baseline address of the children list.
        parent: ChildList,
        /// Baseline tag position of the moved element.
        baseline: SourcePosition,
        /// Zero-based source index in the current working list.
        from_index: u32,
        /// Zero-based destination index in the shortened list after the child
        /// was removed at `from_index`.
        to_index: u32,
    },
    /// A class text literal in a `tw!` or `variants!` invocation changed.
    ClassText {
        /// Macro kind that contains the literal.
        kind: ClassMacroKind,
        /// Baseline invocation position of the macro.
        invocation: SourcePosition,
        /// Zero-based literal index inside the macro invocation.
        literal_index: u32,
        /// Semantic key of the literal, for example `ButtonStyle.base`.
        key: String,
        /// Previous class text.
        old: String,
        /// New class text.
        new: String,
    },
}

/// Why a comparison could not produce patches for the whole file.
///
/// # Example
///
/// ```
/// use rui_template::RebuildReason;
/// let reason = RebuildReason {
///     message: "handler changed".into(),
///     location: rui_template::SourcePosition::new(3, 9),
/// };
/// assert!(reason.message.contains("handler"));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RebuildReason {
    /// Human-readable reason for the rebuild.
    pub message: String,
    /// Source position of the offending change (current file if present, otherwise baseline).
    pub location: SourcePosition,
}

/// A syntax error in the baseline or edited file.
///
/// # Example
///
/// ```
/// use rui_template::SyntaxError;
/// let error = SyntaxError { message: "RUI3001: expected ...".into(), location: None };
/// assert!(error.message.contains("RUI3001"));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxError {
    /// Error message including a RUI code where one exists.
    pub message: String,
    /// Position of the syntax error, if the parser could attribute one.
    pub location: Option<SourcePosition>,
}

/// Result of comparing baseline and current source texts.
///
/// # Example
///
/// ```
/// use rui_template::DiffOutcome;
/// let outcome = DiffOutcome::Unchanged;
/// assert!(matches!(outcome, DiffOutcome::Unchanged));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffOutcome {
    /// No semantic change; formatting, comments, and moved lines are ignored.
    Unchanged,
    /// All changes are covered by patches.
    Patches(Vec<Patch>),
    /// A rebuild is required; `patches` lists changes that would work immediately.
    RebuildRequired {
        /// Reason for the required rebuild.
        reason: RebuildReason,
        /// Patches that are still valid in isolation.
        patches: Vec<Patch>,
    },
    /// The baseline or edited file has a syntax error and cannot be compared.
    SyntaxError(SyntaxError),
}

/// Implicit accessibility roles of intrinsic tags as (tag, role variant) pairs.
///
/// `view!` gives an intrinsic element without an explicit `role` attribute the
/// role of its tag, and the hot-reload runtime applies the same table to
/// inserted subtrees. `rui-core` mirrors this table (it cannot depend on
/// `rui-template`); a test in the `rui` facade compares both tables.
///
/// # Example
///
/// ```
/// use rui_template::TAG_ROLES;
/// assert!(TAG_ROLES.contains(&("button", "Button")));
/// assert!(!TAG_ROLES.iter().any(|(tag, _)| *tag == "div"));
/// ```
pub const TAG_ROLES: &[(&str, &str)] = &[
    ("button", "Button"),
    ("a", "Link"),
    ("h1", "Heading"),
    ("h2", "Heading"),
    ("h3", "Heading"),
    ("h4", "Heading"),
    ("h5", "Heading"),
    ("h6", "Heading"),
    ("p", "Paragraph"),
    ("nav", "Region"),
    ("main", "Region"),
    ("section", "Region"),
    ("article", "Region"),
    ("header", "Region"),
    ("footer", "Region"),
    ("aside", "Region"),
    ("form", "Region"),
    ("ul", "List"),
    ("ol", "List"),
    ("li", "ListItem"),
    ("table", "Table"),
    ("tr", "Row"),
    ("td", "Cell"),
    ("th", "ColumnHeader"),
    ("input", "TextInput"),
    ("textarea", "MultilineTextInput"),
    ("select", "ComboBox"),
    ("dialog", "Dialog"),
    ("progress", "ProgressIndicator"),
    ("hr", "Separator"),
    ("output", "Status"),
];

/// Returns the implicit accessibility role variant of an intrinsic tag.
///
/// # Example
///
/// ```
/// use rui_template::tag_role;
/// assert_eq!(tag_role("button"), Some("Button"));
/// assert_eq!(tag_role("h1"), Some("Heading"));
/// assert_eq!(tag_role("div"), None);
/// ```
pub fn tag_role(tag: &str) -> Option<&'static str> {
    TAG_ROLES
        .iter()
        .find(|(candidate, _)| *candidate == tag)
        .map(|(_, role)| *role)
}
