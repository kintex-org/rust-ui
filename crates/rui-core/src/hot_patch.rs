//! Platform-neutral hot-reload patches and the per-tree override table.
//!
//! [`UiTree`] keeps an override table ([`HotOverrides`]) built from [`HotPatch`]
//! values. A patch addresses nodes by the baseline
//! [`SourceLocation`] that `view!` stores in
//! [`Node::source_location`](crate::tree::Node::source_location), so applying a
//! patch never depends on mount order or node identifiers.
//!
//! Two rules keep the tree consistent with the frame pipeline:
//!
//! 1. Patches only change node payloads (classes, attributes, label, role, text,
//!    children) and mark the affected nodes dirty. Style, layout, and
//!    accessibility are recomputed by the next frame, never in place.
//! 2. Value patches stay in the table: nodes mounted after the patch (inside
//!    `Show`, `For`, `Presence`, or a `Portal`) read them while mounting and
//!    start with the overridden values.
//!
//! `rui-core` does not know `rui-template`. [`HotPatch`] mirrors the template
//! patch data as plain `Clone + Debug + PartialEq` values, so a later transport
//! can carry them between processes.
//!
//! # Example
//!
//! ```rust
//! use rui_core::hot_patch::{HotLocation, HotPatch};
//! use rui_core::tree::UiTree;
//! use rui_core::view::{SourceLocation, div};
//!
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(div().source_location(SourceLocation::new("app.rs", 2, 5)));
//! let patch = HotPatch::Class {
//!     target: HotLocation::new("app.rs", 2, 5),
//!     old: None,
//!     new: Some(String::from("flex")),
//! };
//! let report = tree.apply_hot_patches([patch]);
//! assert_eq!(report.applied().len(), 1);
//! assert_eq!(tree.node(root).unwrap().classes().len(), 1);
//! ```

use std::borrow::Cow;
use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use rui_style::{Class, Theme, parse_class};

use crate::reactive::Prop;
use crate::scene::ImageSrc;
use crate::tree::{
    AttributeBinding, ClassBinding, DirtyFlags, Node, NodeId, NodeKind, UiTree, role_from_name,
    tag_access_role,
};
use crate::view::{AnyView, SourceLocation, div, img, rich_text, svg, text};

/// A baseline source position together with the file name it came from.
///
/// The file name is owned so patches can arrive from a dev server that reads
/// files at runtime. [`HotLocation::matches`] compares a patch address with the
/// [`SourceLocation`] that `view!` attached at compile time.
///
/// # Example
///
/// ```rust
/// use rui_core::hot_patch::HotLocation;
/// use rui_core::view::SourceLocation;
///
/// let location = HotLocation::new("app.rs", 4, 7);
/// assert_eq!(location.to_string(), "app.rs:4:7");
/// assert!(location.matches(SourceLocation::new("app.rs", 4, 7)));
/// assert!(!location.matches(SourceLocation::new("app.rs", 4, 8)));
/// ```
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HotLocation {
    /// File name as reported by `file!()` in the baseline build.
    pub file: Cow<'static, str>,
    /// One-based line number.
    pub line: u32,
    /// One-based column number in characters.
    pub column: u32,
}

impl HotLocation {
    /// Creates a patch address from a file name, line, and column.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::hot_patch::HotLocation;
    ///
    /// let location = HotLocation::new(String::from("src/main.rs"), 1, 1);
    /// assert_eq!(location.line, 1);
    /// ```
    pub fn new(file: impl Into<Cow<'static, str>>, line: u32, column: u32) -> Self {
        Self {
            file: file.into(),
            line,
            column,
        }
    }

    /// Creates a patch address from a compiled [`SourceLocation`].
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::hot_patch::HotLocation;
    /// use rui_core::view::SourceLocation;
    ///
    /// let location = HotLocation::from_source(SourceLocation::new("card.rs", 9, 3));
    /// assert_eq!(location.file, "card.rs");
    /// ```
    pub fn from_source(location: SourceLocation) -> Self {
        Self {
            file: Cow::Borrowed(location.file),
            line: location.line,
            column: location.column,
        }
    }

    /// Returns whether this address points at `location`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::hot_patch::HotLocation;
    /// use rui_core::view::SourceLocation;
    ///
    /// let address = HotLocation::new("a.rs", 2, 2);
    /// assert!(address.matches(SourceLocation::new("a.rs", 2, 2)));
    /// assert!(!address.matches(SourceLocation::new("b.rs", 2, 2)));
    /// ```
    pub fn matches(&self, location: SourceLocation) -> bool {
        self.file == location.file && self.line == location.line && self.column == location.column
    }
}

impl fmt::Display for HotLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}:{}", self.file, self.line, self.column)
    }
}

/// A static attribute value inside a patch.
///
/// # Example
///
/// ```rust
/// use rui_core::hot_patch::HotAttrValue;
///
/// assert_eq!(HotAttrValue::Bool(true).as_attribute_value().as_deref(), Some("true"));
/// assert_eq!(HotAttrValue::Bool(false).as_attribute_value(), None);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum HotAttrValue {
    /// A string or character literal converted to text.
    Text(String),
    /// A numeric literal in its decimal form.
    Number(String),
    /// A boolean literal or a bare boolean attribute.
    Bool(bool),
}

impl HotAttrValue {
    /// Returns the attribute string this value produces, or `None` when the
    /// attribute is removed.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::hot_patch::HotAttrValue;
    ///
    /// let number = HotAttrValue::Number(String::from("3"));
    /// assert_eq!(number.as_attribute_value().as_deref(), Some("3"));
    /// let text = HotAttrValue::Text(String::from("open"));
    /// assert_eq!(text.as_attribute_value().as_deref(), Some("open"));
    /// ```
    pub fn as_attribute_value(&self) -> Option<String> {
        match self {
            Self::Text(value) | Self::Number(value) => Some(value.clone()),
            Self::Bool(true) => Some(String::from("true")),
            Self::Bool(false) => None,
        }
    }
}

/// The anchor of a patched children list.
///
/// # Example
///
/// ```rust
/// use rui_core::hot_patch::{HotLocation, HotParent};
///
/// let parent = HotParent::Element {
///     location: HotLocation::new("app.rs", 3, 9),
/// };
/// assert_eq!(parent.location().line, 3);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HotParent {
    /// Children of an element or component, addressed by its baseline tag position.
    Element {
        /// Baseline tag position of the element.
        location: HotLocation,
    },
    /// The root list of a `view!` block.
    Template {
        /// Baseline position of the `view!` invocation.
        location: HotLocation,
    },
}

impl HotParent {
    /// Returns the baseline position of this anchor.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::hot_patch::{HotLocation, HotParent};
    ///
    /// let parent = HotParent::Template {
    ///     location: HotLocation::new("app.rs", 1, 15),
    /// };
    /// assert_eq!(parent.location().column, 15);
    /// ```
    pub fn location(&self) -> &HotLocation {
        match self {
            Self::Element { location } | Self::Template { location } => location,
        }
    }
}

/// Addresses one children list of a template.
///
/// `path` descends through transparent containers (fragments, `for`, and `show`).
/// Each entry is the zero-based baseline child index of the next transparent
/// container in its parent list; an empty path addresses the direct children of
/// the anchor.
///
/// # Example
///
/// ```rust
/// use rui_core::hot_patch::{HotChildList, HotLocation, HotParent};
///
/// let list = HotChildList::new(HotParent::Element {
///     location: HotLocation::new("app.rs", 3, 9),
/// });
/// assert!(list.path.is_empty());
/// ```
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HotChildList {
    /// Nearest element or template root that anchors the list.
    pub parent: HotParent,
    /// Child indices of transparent containers from the anchor to this list.
    pub path: Vec<u32>,
}

impl HotChildList {
    /// Creates a list address for the direct children of `parent`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::hot_patch::{HotChildList, HotLocation, HotParent};
    ///
    /// let list = HotChildList::new(HotParent::Template {
    ///     location: HotLocation::new("app.rs", 1, 15),
    /// });
    /// assert_eq!(list.parent.location().line, 1);
    /// ```
    pub fn new(parent: HotParent) -> Self {
        Self {
            parent,
            path: Vec::new(),
        }
    }

    /// Returns the baseline position of the anchor.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::hot_patch::{HotChildList, HotLocation, HotParent};
    ///
    /// let list = HotChildList::new(HotParent::Element {
    ///     location: HotLocation::new("app.rs", 6, 1),
    /// });
    /// assert_eq!(list.location().to_string(), "app.rs:6:1");
    /// ```
    pub fn location(&self) -> &HotLocation {
        self.parent.location()
    }
}

/// Addresses one child inside a patched children list.
///
/// # Example
///
/// ```rust
/// use rui_core::hot_patch::{HotChildAddress, HotChildList, HotLocation, HotParent};
///
/// let address = HotChildAddress {
///     parent: HotChildList::new(HotParent::Element {
///         location: HotLocation::new("app.rs", 3, 9),
///     }),
///     index: 1,
/// };
/// assert_eq!(address.index, 1);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HotChildAddress {
    /// The children list that contains the node.
    pub parent: HotChildList,
    /// Zero-based child index in that list.
    pub index: u32,
}

/// One static attribute of an inserted subtree.
///
/// # Example
///
/// ```rust
/// use rui_core::hot_patch::{HotAttrValue, HotStaticAttr};
///
/// let attr = HotStaticAttr {
///     name: String::from("label"),
///     value: HotAttrValue::Text(String::from("OK")),
/// };
/// assert_eq!(attr.name, "label");
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HotStaticAttr {
    /// Canonical attribute name, for example `test_id` or `role`.
    pub name: String,
    /// Static literal value.
    pub value: HotAttrValue,
}

/// One child of an inserted static subtree.
///
/// # Example
///
/// ```rust
/// use rui_core::hot_patch::HotStaticChild;
///
/// let content = HotStaticChild::Text(String::from("Hello"));
/// assert!(matches!(content, HotStaticChild::Text(_)));
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum HotStaticChild {
    /// A nested static element.
    Element(HotStaticElement),
    /// Static text content.
    Text(String),
}

/// Complete description of a static intrinsic subtree to build at runtime.
///
/// The subtree mounts with the same builders the baseline macro expansion
/// uses: `<text>`, `<img>` and `<svg>` become text, image and SVG nodes with
/// their content from the children or attributes, and every other tag becomes
/// a `div` node with the implicit role of its tag ([`TAG_ROLES`](crate::tree::TAG_ROLES)).
///
/// # Example
///
/// ```rust
/// use rui_core::hot_patch::{HotStaticChild, HotStaticElement};
///
/// let element = HotStaticElement {
///     tag: String::from("div"),
///     class: Some(String::from("flex")),
///     attributes: Vec::new(),
///     children: vec![HotStaticChild::Text(String::from("Hi"))],
/// };
/// assert_eq!(element.children.len(), 1);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HotStaticElement {
    /// Intrinsic tag name from the baseline.
    pub tag: String,
    /// Static `class` literal, if the element has one.
    pub class: Option<String>,
    /// Static attributes in canonical name order.
    pub attributes: Vec<HotStaticAttr>,
    /// Static children in source order.
    pub children: Vec<HotStaticChild>,
}

/// The class macro a [`HotPatch::ClassText`] patch belongs to.
///
/// # Example
///
/// ```rust
/// use rui_core::hot_patch::HotClassMacro;
///
/// assert_ne!(HotClassMacro::Tw, HotClassMacro::Variants);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HotClassMacro {
    /// A `tw!` invocation.
    Tw,
    /// A `variants!` invocation.
    Variants,
}

/// One hot-reload patch addressed to the baseline of the running build.
///
/// Every position refers to the baseline source, never to the edited file.
/// Value patches ([`HotPatch::Class`], [`HotPatch::ConditionalClass`],
/// [`HotPatch::Attribute`], text replacement with both values, and
/// [`HotPatch::ClassText`]) are recorded in [`UiTree::hot_overrides`] and also
/// apply to nodes that mount later. Structural patches
/// ([`HotPatch::InsertSubtree`], [`HotPatch::RemoveSubtree`],
/// [`HotPatch::MoveSubtree`], and text insertion or removal) change the mounted
/// tree once and are not replayed on remount, because the baseline source of a
/// later mount still contains the old structure.
///
/// # Example
///
/// ```rust
/// use rui_core::hot_patch::{HotLocation, HotPatch};
///
/// let patch = HotPatch::Class {
///     target: HotLocation::new("app.rs", 3, 9),
///     old: Some(String::from("flex")),
///     new: Some(String::from("grid")),
/// };
/// assert!(matches!(patch, HotPatch::Class { .. }));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotPatch {
    /// A static `class` literal on an element or component changed, appeared, or
    /// disappeared.
    Class {
        /// Baseline tag position of the element or component.
        target: HotLocation,
        /// Previous static class text, or `None` when the attribute was absent.
        old: Option<String>,
        /// New static class text, or `None` when the attribute was removed.
        new: Option<String>,
    },
    /// The class name of an existing `class:name=condition` entry changed.
    ///
    /// The runtime matches the entry by its conditional binding and `old`; the
    /// normalized `condition` expression only documents the source change.
    ConditionalClass {
        /// Baseline tag position of the element or component.
        target: HotLocation,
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
        target: HotChildAddress,
        /// Previous text, or `None` for an inserted text child.
        old: Option<String>,
        /// New text, or `None` for a removed text child.
        new: Option<String>,
    },
    /// A static attribute on an intrinsic element changed, appeared, or was
    /// removed.
    Attribute {
        /// Baseline tag position of the element.
        target: HotLocation,
        /// Canonical attribute name.
        name: String,
        /// Previous value, or `None` when the attribute was added.
        old: Option<HotAttrValue>,
        /// New value, or `None` when the attribute was removed.
        new: Option<HotAttrValue>,
    },
    /// A static intrinsic subtree was inserted into a children list.
    InsertSubtree {
        /// Baseline address of the target children list.
        parent: HotChildList,
        /// Zero-based insertion index in the current working list.
        index: u32,
        /// Complete description used to build the subtree.
        subtree: HotStaticElement,
    },
    /// A static intrinsic subtree was removed from a children list.
    RemoveSubtree {
        /// Address of the removed element in the working list.
        target: HotChildAddress,
    },
    /// A static intrinsic subtree was moved inside its children list.
    MoveSubtree {
        /// Baseline address of the children list.
        parent: HotChildList,
        /// Zero-based source index in the current working list.
        from_index: u32,
        /// Zero-based destination index in the shortened list.
        to_index: u32,
    },
    /// A class text literal in a `tw!` or `variants!` invocation changed.
    ///
    /// `tw!` and `variants!` results are plain [`Class`] values without a runtime
    /// location, so the tree replaces the literal text inside the class bindings
    /// of every node.
    ClassText {
        /// Macro kind that contains the literal.
        kind: HotClassMacro,
        /// Baseline invocation position of the macro.
        invocation: HotLocation,
        /// Zero-based literal index inside the macro invocation.
        literal_index: u32,
        /// Previous class text.
        old: String,
        /// New class text.
        new: String,
    },
}

impl HotPatch {
    /// Returns whether both patches write the same slot of the override table.
    fn same_target(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Class { target, .. },
                Self::Class {
                    target: other_target,
                    ..
                },
            ) => target == other_target,
            (
                Self::ConditionalClass { target, old, .. },
                Self::ConditionalClass {
                    target: other_target,
                    old: other_old,
                    ..
                },
            ) => target == other_target && old == other_old,
            (
                Self::Attribute { target, name, .. },
                Self::Attribute {
                    target: other_target,
                    name: other_name,
                    ..
                },
            ) => target == other_target && name == other_name,
            (
                Self::Text { target, .. },
                Self::Text {
                    target: other_target,
                    ..
                },
            ) => target == other_target,
            (
                Self::ClassText {
                    kind,
                    invocation,
                    literal_index,
                    ..
                },
                Self::ClassText {
                    kind: other_kind,
                    invocation: other_invocation,
                    literal_index: other_index,
                    ..
                },
            ) => {
                kind == other_kind && invocation == other_invocation && literal_index == other_index
            }
            (
                Self::InsertSubtree { parent, index, .. },
                Self::InsertSubtree {
                    parent: other_parent,
                    index: other_index,
                    ..
                },
            ) => parent == other_parent && index == other_index,
            (
                Self::RemoveSubtree { target },
                Self::RemoveSubtree {
                    target: other_target,
                },
            ) => target == other_target,
            (
                Self::MoveSubtree {
                    parent, from_index, ..
                },
                Self::MoveSubtree {
                    parent: other_parent,
                    from_index: other_from,
                    ..
                },
            ) => parent == other_parent && from_index == other_from,
            _ => false,
        }
    }

    /// Returns whether the patch survives a remount of its target.
    fn is_value_patch(&self) -> bool {
        match self {
            Self::Class { .. }
            | Self::ConditionalClass { .. }
            | Self::Attribute { .. }
            | Self::ClassText { .. } => true,
            Self::Text { old, new, .. } => old.is_some() && new.is_some(),
            Self::InsertSubtree { .. } | Self::RemoveSubtree { .. } | Self::MoveSubtree { .. } => {
                false
            }
        }
    }

    /// Returns the baseline file this patch belongs to.
    fn file(&self) -> &str {
        match self {
            Self::Class { target, .. }
            | Self::ConditionalClass { target, .. }
            | Self::Attribute { target, .. } => target.file.as_ref(),
            Self::Text { target, .. } | Self::RemoveSubtree { target } => {
                target.parent.location().file.as_ref()
            }
            Self::InsertSubtree { parent, .. } | Self::MoveSubtree { parent, .. } => {
                parent.location().file.as_ref()
            }
            Self::ClassText { invocation, .. } => invocation.file.as_ref(),
        }
    }

    /// Returns the patch that undoes this value patch on mounted nodes.
    ///
    /// Structural patches are never recorded in the override table, so they
    /// have no inverse here.
    fn inverse(&self) -> Option<Self> {
        match self {
            Self::Class { target, old, new } => Some(Self::Class {
                target: target.clone(),
                old: new.clone(),
                new: old.clone(),
            }),
            Self::ConditionalClass {
                target,
                condition,
                old,
                new,
            } => Some(Self::ConditionalClass {
                target: target.clone(),
                condition: condition.clone(),
                old: new.clone(),
                new: old.clone(),
            }),
            Self::Attribute {
                target,
                name,
                old,
                new,
            } => Some(Self::Attribute {
                target: target.clone(),
                name: name.clone(),
                old: new.clone(),
                new: old.clone(),
            }),
            Self::Text { target, old, new } => Some(Self::Text {
                target: target.clone(),
                old: new.clone(),
                new: old.clone(),
            }),
            Self::ClassText {
                kind,
                invocation,
                literal_index,
                old,
                new,
            } => Some(Self::ClassText {
                kind: *kind,
                invocation: invocation.clone(),
                literal_index: *literal_index,
                old: new.clone(),
                new: old.clone(),
            }),
            Self::InsertSubtree { .. } | Self::RemoveSubtree { .. } | Self::MoveSubtree { .. } => {
                None
            }
        }
    }
}

/// Override table with the value patches of the last applied change.
///
/// The table lives in one [`UiTree`]. Every window owns its tree and its nodes,
/// so per-tree storage keeps windows and tests independent; an app with several
/// windows installs a clone of the same table in each tree. A transport that
/// delivers patches later only needs [`HotOverrides::insert`] or
/// [`UiTree::set_hot_overrides`].
///
/// # Example
///
/// ```rust
/// use rui_core::hot_patch::{HotLocation, HotOverrides, HotPatch};
/// use rui_core::tree::UiTree;
///
/// let patch = HotPatch::Class {
///     target: HotLocation::new("app.rs", 3, 9),
///     old: None,
///     new: Some(String::from("flex")),
/// };
/// let mut overrides = HotOverrides::new();
/// overrides.insert(patch.clone());
/// overrides.insert(patch);
/// assert_eq!(overrides.len(), 1);
///
/// let mut tree = UiTree::new();
/// assert!(tree.set_hot_overrides(overrides).is_empty());
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HotOverrides {
    patches: Vec<HotPatch>,
}

impl HotOverrides {
    /// Creates an empty override table.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::hot_patch::HotOverrides;
    ///
    /// assert!(HotOverrides::new().patches().is_empty());
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns whether the table holds no patches.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::hot_patch::HotOverrides;
    ///
    /// assert!(HotOverrides::default().is_empty());
    /// ```
    pub fn is_empty(&self) -> bool {
        self.patches.is_empty()
    }

    /// Returns the number of recorded patches.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::hot_patch::HotOverrides;
    ///
    /// assert_eq!(HotOverrides::new().len(), 0);
    /// ```
    pub fn len(&self) -> usize {
        self.patches.len()
    }

    /// Returns the recorded patches in insertion order.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::hot_patch::{HotAttrValue, HotLocation, HotOverrides, HotPatch};
    ///
    /// let mut overrides = HotOverrides::new();
    /// overrides.insert(HotPatch::Attribute {
    ///     target: HotLocation::new("app.rs", 2, 5),
    ///     name: String::from("label"),
    ///     old: None,
    ///     new: Some(HotAttrValue::Text(String::from("OK"))),
    /// });
    /// assert_eq!(overrides.patches().len(), 1);
    /// ```
    pub fn patches(&self) -> &[HotPatch] {
        &self.patches
    }

    /// Records a patch, replacing an earlier patch with the same target.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::hot_patch::{HotAttrValue, HotLocation, HotOverrides, HotPatch};
    ///
    /// let target = HotLocation::new("app.rs", 2, 5);
    /// let mut overrides = HotOverrides::new();
    /// overrides.insert(HotPatch::Attribute {
    ///     target: target.clone(),
    ///     name: String::from("label"),
    ///     old: None,
    ///     new: Some(HotAttrValue::Text(String::from("A"))),
    /// });
    /// overrides.insert(HotPatch::Attribute {
    ///     target,
    ///     name: String::from("label"),
    ///     old: Some(HotAttrValue::Text(String::from("A"))),
    ///     new: Some(HotAttrValue::Text(String::from("B"))),
    /// });
    /// assert_eq!(overrides.len(), 1);
    /// ```
    pub fn insert(&mut self, patch: HotPatch) {
        if let Some(existing) = self
            .patches
            .iter_mut()
            .find(|existing| existing.same_target(&patch))
        {
            *existing = patch;
            return;
        }
        self.patches.push(patch);
    }

    /// Removes every recorded patch.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::hot_patch::HotOverrides;
    ///
    /// let mut overrides = HotOverrides::new();
    /// overrides.clear();
    /// assert!(overrides.is_empty());
    /// ```
    pub fn clear(&mut self) {
        self.patches.clear();
    }

    fn for_location(&self, location: SourceLocation) -> impl Iterator<Item = &HotPatch> {
        self.patches.iter().filter(move |patch| match patch {
            HotPatch::Class { target, .. }
            | HotPatch::ConditionalClass { target, .. }
            | HotPatch::Attribute { target, .. } => target.matches(location),
            _ => false,
        })
    }

    fn class_text(&self) -> impl Iterator<Item = &HotPatch> {
        self.patches
            .iter()
            .filter(|patch| matches!(patch, HotPatch::ClassText { .. }))
    }

    fn text_for_parent(&self, location: SourceLocation) -> impl Iterator<Item = &HotPatch> {
        self.patches.iter().filter(move |patch| match patch {
            HotPatch::Text { target, .. } => {
                target.parent.path.is_empty()
                    && matches!(
                        &target.parent.parent,
                        HotParent::Element { location: anchor } if anchor.matches(location)
                    )
            }
            _ => false,
        })
    }
}

/// One patch the tree could not apply, with the reason it gave up.
///
/// # Example
///
/// ```rust
/// use rui_core::hot_patch::{HotLocation, HotPatch, HotRejection};
///
/// let rejection = HotRejection {
///     patch: HotPatch::Class {
///         target: HotLocation::new("app.rs", 3, 9),
///         old: None,
///         new: None,
///     },
///     reason: String::from("no class text to apply"),
/// };
/// assert!(rejection.reason.contains("class"));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct HotRejection {
    /// The patch that was not applied.
    pub patch: HotPatch,
    /// Why the tree could not apply it.
    pub reason: String,
}

/// Result of applying hot-reload patches to a tree.
///
/// Each patch lands in exactly one list: it was applied, it found no target node
/// or binding, or the tree cannot express it.
///
/// # Example
///
/// ```rust
/// use rui_core::hot_patch::HotApplyReport;
///
/// let report = HotApplyReport::default();
/// assert!(report.is_empty());
/// assert!(report.is_complete());
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HotApplyReport {
    applied: Vec<HotPatch>,
    no_targets: Vec<HotPatch>,
    unsupported: Vec<HotRejection>,
}

impl HotApplyReport {
    /// Returns the patches that changed the tree or confirmed its current value.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::hot_patch::HotApplyReport;
    ///
    /// assert!(HotApplyReport::default().applied().is_empty());
    /// ```
    pub fn applied(&self) -> &[HotPatch] {
        &self.applied
    }

    /// Returns the patches whose target node, binding, or child is not mounted.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::hot_patch::HotApplyReport;
    ///
    /// assert!(HotApplyReport::default().no_targets().is_empty());
    /// ```
    pub fn no_targets(&self) -> &[HotPatch] {
        &self.no_targets
    }

    /// Returns the patches the tree cannot express, with their reasons.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::hot_patch::HotApplyReport;
    ///
    /// assert!(HotApplyReport::default().unsupported().is_empty());
    /// ```
    pub fn unsupported(&self) -> &[HotRejection] {
        &self.unsupported
    }

    /// Returns whether no patch was applied.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::hot_patch::HotApplyReport;
    ///
    /// assert!(HotApplyReport::default().is_empty());
    /// ```
    pub fn is_empty(&self) -> bool {
        self.applied.is_empty()
    }

    /// Returns whether every patch was applied.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::hot_patch::HotApplyReport;
    ///
    /// assert!(HotApplyReport::default().is_complete());
    /// ```
    pub fn is_complete(&self) -> bool {
        self.no_targets.is_empty() && self.unsupported.is_empty()
    }

    fn push_applied(&mut self, patch: HotPatch) {
        self.applied.push(patch);
    }

    fn push_no_targets(&mut self, patch: HotPatch) {
        self.no_targets.push(patch);
    }

    fn push_unsupported(&mut self, patch: HotPatch, reason: impl Into<String>) {
        self.unsupported.push(HotRejection {
            patch,
            reason: reason.into(),
        });
    }

    /// Appends the outcome lists of another report.
    fn absorb(&mut self, other: Self) {
        self.applied.extend(other.applied);
        self.no_targets.extend(other.no_targets);
        self.unsupported.extend(other.unsupported);
    }
}

/// Result of applying one patch to one target.
enum Outcome {
    /// The target holds the new value; it may already have held it.
    Applied,
    /// The target is mounted but has no matching binding, child, or text.
    Missing,
    /// The tree cannot express this change.
    Unsupported(String),
}

impl UiTree {
    /// Returns the override table of this tree.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::tree::UiTree;
    ///
    /// let tree = UiTree::new();
    /// assert!(tree.hot_overrides().is_empty());
    /// ```
    pub fn hot_overrides(&self) -> &HotOverrides {
        &self.hot_overrides
    }

    /// Replaces the override table and applies it to the mounted nodes.
    ///
    /// Use this when a transport delivers a complete patch set for the current
    /// baseline. The example installs an empty table, which leaves the tree
    /// alone.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::hot_patch::HotOverrides;
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::div;
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div());
    /// let report = tree.set_hot_overrides(HotOverrides::new());
    /// assert!(report.is_complete());
    /// assert!(tree.node(root).is_some());
    /// ```
    pub fn set_hot_overrides(&mut self, overrides: HotOverrides) -> HotApplyReport {
        self.hot_overrides = overrides;
        let patches = self.hot_overrides.patches().to_vec();
        self.apply_hot_patches(patches)
    }

    /// Applies hot-reload patches and records the surviving patches in the table.
    ///
    /// Nodes whose [`SourceLocation`] matches a patch target receive the new
    /// class, attribute, label, role, or text; the affected nodes are marked
    /// dirty so the next frame recomputes style, layout, and accessibility. The
    /// tree requests a frame, exactly like any other dirty change.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::hot_patch::{HotAttrValue, HotLocation, HotPatch};
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{SourceLocation, div};
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(div().source_location(SourceLocation::new("app.rs", 2, 5)));
    /// let report = tree.apply_hot_patches([HotPatch::Attribute {
    ///     target: HotLocation::new("app.rs", 2, 5),
    ///     name: String::from("label"),
    ///     old: None,
    ///     new: Some(HotAttrValue::Text(String::from("Panel"))),
    /// }]);
    /// assert!(report.is_complete());
    /// assert_eq!(tree.node(root).unwrap().label().as_deref(), Some("Panel"));
    /// assert!(tree.needs_frame());
    /// ```
    pub fn apply_hot_patches(
        &mut self,
        patches: impl IntoIterator<Item = HotPatch>,
    ) -> HotApplyReport {
        let mut report = HotApplyReport::default();
        for patch in patches {
            if patch.is_value_patch() {
                self.hot_overrides.insert(patch.clone());
            }
            match self.apply_hot_patch(&patch) {
                Outcome::Applied => report.push_applied(patch),
                Outcome::Missing => report.push_no_targets(patch),
                Outcome::Unsupported(reason) => report.push_unsupported(patch, reason),
            }
        }
        if !report.is_empty() {
            self.request_frame_internal();
        }
        report
    }

    /// Replaces the recorded value overrides of one source file.
    ///
    /// Every update a transport delivers for a file asserts that file's content
    /// against the build baseline. Value patches mutate mounted bindings
    /// destructively, so the overrides recorded for `file` are first applied in
    /// reverse — mounted nodes return to their baseline values — and removed
    /// from the table; the new `patches` are then applied and recorded.
    /// Overrides of other files stay untouched, and an empty `patches` restores
    /// the baseline state of the file without a restart. When the new patches
    /// equal the recorded ones, nothing changes and the report stays empty.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::hot_patch::{HotAttrValue, HotLocation, HotPatch};
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{SourceLocation, div};
    ///
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(
    ///     div()
    ///         .label("Old")
    ///         .source_location(SourceLocation::new("app.rs", 2, 5)),
    /// );
    /// let patch = HotPatch::Attribute {
    ///     target: HotLocation::new("app.rs", 2, 5),
    ///     name: String::from("label"),
    ///     old: Some(HotAttrValue::Text(String::from("Old"))),
    ///     new: Some(HotAttrValue::Text(String::from("New"))),
    /// };
    /// let report = tree.replace_hot_overrides_for_file("app.rs", vec![patch]);
    /// assert!(report.is_complete());
    /// assert_eq!(tree.node(root).unwrap().label().as_deref(), Some("New"));
    ///
    /// // An empty patch set reverts the file to its baseline state.
    /// let report = tree.replace_hot_overrides_for_file("app.rs", Vec::new());
    /// assert_eq!(tree.node(root).unwrap().label().as_deref(), Some("Old"));
    /// assert!(tree.hot_overrides().is_empty());
    /// ```
    pub fn replace_hot_overrides_for_file(
        &mut self,
        file: &str,
        patches: Vec<HotPatch>,
    ) -> HotApplyReport {
        let recorded: Vec<HotPatch> = self.hot_overrides.patches().to_vec();
        let mine: Vec<&HotPatch> = recorded
            .iter()
            .filter(|patch| patch.file() == file)
            .collect();
        if mine.len() == patches.len() && patches.iter().all(|patch| mine.contains(&patch)) {
            return HotApplyReport::default();
        }
        let mut report = HotApplyReport::default();
        let mut kept: Vec<HotPatch> = Vec::new();
        for patch in recorded {
            if patch.file() == file {
                if let Some(inverse) = patch.inverse() {
                    match self.apply_hot_patch(&inverse) {
                        Outcome::Applied => report.push_applied(inverse),
                        Outcome::Missing => report.push_no_targets(inverse),
                        Outcome::Unsupported(reason) => report.push_unsupported(inverse, reason),
                    }
                }
            } else {
                kept.push(patch);
            }
        }
        self.hot_overrides.patches = kept;
        report.absorb(self.apply_hot_patches(patches));
        if !report.is_empty() {
            self.request_frame_internal();
        }
        report
    }

    fn apply_hot_patch(&mut self, patch: &HotPatch) -> Outcome {
        match patch {
            HotPatch::Class { target, old, new } => {
                let ids = self.hot_nodes_at(target);
                if ids.is_empty() {
                    return Outcome::Missing;
                }
                self.hot_fold(ids, |tree, id| {
                    tree.hot_class(id, old.as_deref(), new.as_deref(), false)
                })
            }
            HotPatch::ConditionalClass {
                target, old, new, ..
            } => {
                let ids = self.hot_nodes_at(target);
                if ids.is_empty() {
                    return Outcome::Missing;
                }
                self.hot_fold(ids, |tree, id| {
                    tree.hot_class(id, Some(old), Some(new), true)
                })
            }
            HotPatch::Attribute {
                target, name, new, ..
            } => {
                let ids = self.hot_nodes_at(target);
                if ids.is_empty() {
                    return Outcome::Missing;
                }
                self.hot_fold(ids, |tree, id| tree.hot_attribute(id, name, new.as_ref()))
            }
            HotPatch::Text { target, old, new } => {
                let parents = self.hot_child_lists(&target.parent);
                if parents.is_empty() {
                    return Outcome::Missing;
                }
                self.hot_fold(parents, |tree, parent| {
                    tree.hot_text(parent, target.index, old.as_deref(), new.as_deref())
                })
            }
            HotPatch::InsertSubtree {
                parent,
                index,
                subtree,
            } => {
                let parents = self.hot_child_lists(parent);
                if parents.is_empty() {
                    return Outcome::Missing;
                }
                let mut applied = false;
                for parent in parents {
                    let view = match hot_static_view(subtree) {
                        Ok(view) => view,
                        Err(reason) => return Outcome::Unsupported(reason),
                    };
                    let id = self.mount_child(parent, view);
                    self.hot_reorder(parent, Some(*index), Some(id));
                    applied = true;
                }
                if applied {
                    Outcome::Applied
                } else {
                    Outcome::Missing
                }
            }
            HotPatch::RemoveSubtree { target } => {
                let parents = self.hot_child_lists(&target.parent);
                if parents.is_empty() {
                    return Outcome::Missing;
                }
                let mut applied = false;
                for parent in parents {
                    let child = self
                        .node(parent)
                        .and_then(|node| node.children.get(target.index as usize).copied());
                    if let Some(child) = child {
                        self.remove_subtree(child);
                        applied = true;
                    }
                }
                if applied {
                    Outcome::Applied
                } else {
                    Outcome::Missing
                }
            }
            HotPatch::MoveSubtree {
                parent,
                from_index,
                to_index,
            } => {
                let parents = self.hot_child_lists(parent);
                if parents.is_empty() {
                    return Outcome::Missing;
                }
                let mut applied = false;
                for parent in parents {
                    let child = self
                        .node(parent)
                        .and_then(|node| node.children.get(*from_index as usize).copied());
                    if let Some(child) = child {
                        self.hot_reorder(parent, Some(*to_index), Some(child));
                        applied = true;
                    }
                }
                if applied {
                    Outcome::Applied
                } else {
                    Outcome::Missing
                }
            }
            HotPatch::ClassText { old, new, .. } => {
                let ids: Vec<NodeId> = self.nodes().map(Node::id).collect();
                self.hot_fold(ids, |tree, id| tree.hot_class_text(id, old, new))
            }
        }
    }

    /// Runs `apply` on every target and folds the outcomes into one result.
    fn hot_fold(
        &mut self,
        ids: Vec<NodeId>,
        mut apply: impl FnMut(&mut UiTree, NodeId) -> Outcome,
    ) -> Outcome {
        let mut applied = false;
        let mut unsupported = None;
        for id in ids {
            match apply(self, id) {
                Outcome::Applied => applied = true,
                Outcome::Missing => {}
                Outcome::Unsupported(reason) => unsupported = Some(reason),
            }
        }
        match (applied, unsupported) {
            (true, _) => Outcome::Applied,
            (false, Some(reason)) => Outcome::Unsupported(reason),
            (false, None) => Outcome::Missing,
        }
    }

    /// Returns the identifiers of all mounted nodes at `location`.
    fn hot_nodes_at(&self, location: &HotLocation) -> Vec<NodeId> {
        self.nodes()
            .filter(|node| {
                node.source_location()
                    .is_some_and(|node| location.matches(node))
            })
            .map(Node::id)
            .collect()
    }

    /// Returns the parent nodes whose children list is addressed by `list`.
    fn hot_child_lists(&self, list: &HotChildList) -> Vec<NodeId> {
        let HotParent::Element { location } = &list.parent else {
            return Vec::new();
        };
        let mut ids = Vec::new();
        for anchor in self.hot_nodes_at(location) {
            let mut current = Some(anchor);
            for index in &list.path {
                current = current
                    .and_then(|id| self.node(id))
                    .and_then(|node| node.children.get(*index as usize).copied());
            }
            if let Some(id) = current {
                ids.push(id);
            }
        }
        ids
    }

    /// Replaces, adds, or removes the class binding whose source text is `old`.
    fn hot_class(
        &mut self,
        id: NodeId,
        old: Option<&str>,
        new: Option<&str>,
        conditional: bool,
    ) -> Outcome {
        let Some(node) = self.node(id) else {
            return Outcome::Missing;
        };
        let index = old.and_then(|old| {
            node.classes.iter().position(|binding| {
                binding.condition.is_some() == conditional && binding.class.get().source() == old
            })
        });
        match (index, new) {
            (Some(index), Some(text)) => {
                let class = match parse_hot_class(text) {
                    Ok(class) => class,
                    Err(reason) => return Outcome::Unsupported(reason),
                };
                if let Some(node) = self.node_mut(id) {
                    node.classes[index].class = Prop::value(class);
                }
            }
            (None, Some(text)) if old.is_none() => {
                let class = match parse_hot_class(text) {
                    Ok(class) => class,
                    Err(reason) => return Outcome::Unsupported(reason),
                };
                if let Some(node) = self.node_mut(id) {
                    node.classes.push(ClassBinding::always(Prop::value(class)));
                }
            }
            (None, Some(_)) => return Outcome::Missing,
            (Some(index), None) => {
                if let Some(node) = self.node_mut(id) {
                    node.classes.remove(index);
                }
            }
            (None, None) => {
                return Outcome::Unsupported(String::from(
                    "class patch without an old and a new text cannot be applied",
                ));
            }
        }
        self.hot_mark(
            id,
            DirtyFlags::STYLE | DirtyFlags::PAINT | DirtyFlags::ACCESS,
        );
        Outcome::Applied
    }

    fn hot_attribute(&mut self, id: NodeId, name: &str, value: Option<&HotAttrValue>) -> Outcome {
        let text = value.and_then(HotAttrValue::as_attribute_value);
        if let Some(outcome) = self.hot_kind_attribute(id, name, text.as_deref()) {
            return outcome;
        }
        match name {
            "label" => {
                let Some(node) = self.node_mut(id) else {
                    return Outcome::Missing;
                };
                node.label = text.map(Prop::value);
            }
            "test_id" => {
                let Some(node) = self.node_mut(id) else {
                    return Outcome::Missing;
                };
                node.test_id = text;
            }
            "role" => match text.as_deref().and_then(role_from_name) {
                Some(role) => {
                    let Some(node) = self.node_mut(id) else {
                        return Outcome::Missing;
                    };
                    node.role = Some(role);
                }
                None => {
                    let reason = match text {
                        Some(name) => {
                            format!("unknown accessibility role `{name}`; a rebuild is required")
                        }
                        None => String::from(
                            "removing a role needs the implicit tag role; a rebuild is required",
                        ),
                    };
                    return Outcome::Unsupported(reason);
                }
            },
            _ => {
                let Some(node) = self.node_mut(id) else {
                    return Outcome::Missing;
                };
                node.attributes
                    .retain(|binding| binding.name.as_ref() != name);
                if let Some(value) = text {
                    node.attributes.push(AttributeBinding::new(
                        name.to_string(),
                        Prop::value(Some(value)),
                    ));
                }
            }
        }
        self.hot_mark(
            id,
            DirtyFlags::STYLE | DirtyFlags::PAINT | DirtyFlags::ACCESS,
        );
        Outcome::Applied
    }

    /// Routes `src`, `alt` and `markup` patches to the node kind that consumes
    /// them, instead of adding a generic attribute that nothing reads.
    ///
    /// Returns `None` when the attribute belongs to a node kind that keeps it
    /// as a generic attribute, exactly like the baseline macro expansion.
    fn hot_kind_attribute(
        &mut self,
        id: NodeId,
        name: &str,
        text: Option<&str>,
    ) -> Option<Outcome> {
        enum KindAttr {
            ImageSrc,
            ImageAlt,
            SvgMarkup,
        }
        let target = match self.node(id).map(Node::kind) {
            Some(NodeKind::Image { .. }) if name == "src" => Some(KindAttr::ImageSrc),
            Some(NodeKind::Image { .. }) if name == "alt" => Some(KindAttr::ImageAlt),
            Some(NodeKind::Svg { .. }) if name == "src" || name == "markup" => {
                Some(KindAttr::SvgMarkup)
            }
            _ => None,
        }?;
        let Some(text) = text else {
            return Some(Outcome::Unsupported(format!(
                "removing `{name}` from the node kind cannot be expressed; a rebuild is required"
            )));
        };
        let Some(node) = self.node_mut(id) else {
            return Some(Outcome::Missing);
        };
        match (&mut node.kind, target) {
            (NodeKind::Image { src, .. }, KindAttr::ImageSrc) => {
                *src = Prop::value(ImageSrc::from(text))
            }
            (NodeKind::Image { alt, .. }, KindAttr::ImageAlt) => {
                *alt = Prop::value(String::from(text))
            }
            (NodeKind::Svg { markup }, KindAttr::SvgMarkup) => {
                *markup = Prop::value(String::from(text))
            }
            _ => return Some(Outcome::Missing),
        }
        self.hot_mark(
            id,
            DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::ACCESS,
        );
        Some(Outcome::Applied)
    }

    /// Replaces a `tw!` or `variants!` literal inside the class bindings of one node.
    ///
    /// Static bindings are replaced by the parsed value. Reactive bindings keep
    /// their binding: a wrapper substitutes the text each time the binding is
    /// evaluated, and repeated patches update the substitution list of the
    /// existing wrapper instead of growing a chain of wrappers. A patch whose
    /// exact inverse is already in the substitution list cancels the last such
    /// entry — this is how `replace_hot_overrides_for_file` reverts a recorded
    /// patch — and an emptied list restores the original binding. Every binding
    /// is checked and parsed before any of them changes.
    fn hot_class_text(&mut self, id: NodeId, old: &str, new: &str) -> Outcome {
        /// One planned change to a class binding, decided before any mutation.
        enum Plan {
            /// Drop the last substitution equal to the patch inverse.
            Cancel,
            /// Replace a static binding with the parsed class.
            Replace(Class),
            /// Push the substitution onto the binding's wrapper.
            Push,
        }
        let Some(node) = self.node(id) else {
            return Outcome::Missing;
        };
        let mut plans: Vec<(usize, Plan)> = Vec::new();
        for (index, binding) in node.classes.iter().enumerate() {
            if self.hot_class_text_cancels(id, index, old, new) {
                plans.push((index, Plan::Cancel));
                continue;
            }
            let source = binding.class.get();
            let Some(replaced) = replace_class_segment(source.source(), old, new) else {
                continue;
            };
            let class = match parse_hot_class(&replaced) {
                Ok(class) => class,
                Err(reason) => return Outcome::Unsupported(reason),
            };
            if binding.class.is_value() {
                plans.push((index, Plan::Replace(class)));
            } else {
                plans.push((index, Plan::Push));
            }
        }
        if plans.is_empty() {
            return Outcome::Missing;
        }
        for (index, plan) in plans {
            match plan {
                Plan::Cancel => self.hot_class_text_cancel(id, index, old, new),
                Plan::Replace(class) => {
                    if let Some(node) = self.node_mut(id) {
                        node.classes[index].class = Prop::value(class);
                    }
                }
                Plan::Push => self.hot_wrap_class_text(id, index, old, new),
            }
        }
        self.hot_mark(
            id,
            DirtyFlags::STYLE | DirtyFlags::PAINT | DirtyFlags::ACCESS,
        );
        Outcome::Applied
    }

    /// Returns whether the patch reverts a recorded substitution of this
    /// binding: the binding still has its wrapper and the exact inverse of the
    /// patch is in the substitution list, whatever the binding evaluates to.
    fn hot_class_text_cancels(&self, id: NodeId, index: usize, old: &str, new: &str) -> bool {
        let Some(existing) = self.hot_class_text_wraps.get(&(id, index)) else {
            return false;
        };
        let still_wrapped = match (self.node(id), &existing.wrapper) {
            (Some(node), Prop::Closure(wrapper)) => match &node.classes[index].class {
                Prop::Closure(current) => Arc::ptr_eq(current, wrapper),
                _ => false,
            },
            _ => false,
        };
        if !still_wrapped {
            return false;
        }
        existing
            .state
            .borrow()
            .substitutions
            .iter()
            .any(|(from, to)| from.as_str() == new && to.as_str() == old)
    }

    /// Removes the last substitution equal to the patch inverse from the
    /// binding's wrapper. An emptied list restores the original binding and
    /// drops the side table entry.
    fn hot_class_text_cancel(&mut self, id: NodeId, index: usize, old: &str, new: &str) {
        let Some(existing) = self.hot_class_text_wraps.get(&(id, index)) else {
            return;
        };
        let (emptied, inner) = {
            let mut state = existing.state.borrow_mut();
            let Some(position) = state
                .substitutions
                .iter()
                .rposition(|(from, to)| from.as_str() == new && to.as_str() == old)
            else {
                return;
            };
            state.substitutions.remove(position);
            (state.substitutions.is_empty(), state.inner.clone())
        };
        if emptied {
            if let Some(node) = self.node_mut(id) {
                node.classes[index].class = inner;
            }
            self.hot_class_text_wraps.remove(&(id, index));
        }
    }

    /// Installs or updates the class-text wrapper of one reactive binding.
    fn hot_wrap_class_text(&mut self, id: NodeId, index: usize, old: &str, new: &str) {
        if let Some(existing) = self.hot_class_text_wraps.get(&(id, index)) {
            let still_wrapped = match (self.node(id), &existing.wrapper) {
                (Some(node), Prop::Closure(wrapper)) => match &node.classes[index].class {
                    Prop::Closure(current) => Arc::ptr_eq(current, wrapper),
                    _ => false,
                },
                _ => false,
            };
            if still_wrapped {
                existing
                    .state
                    .borrow_mut()
                    .substitutions
                    .push((String::from(old), String::from(new)));
                return;
            }
        }
        let Some(node) = self.node(id) else {
            return;
        };
        let state = Rc::new(RefCell::new(ClassTextState {
            inner: node.classes[index].class.clone(),
            substitutions: vec![(String::from(old), String::from(new))],
        }));
        let wrapper_state = Rc::clone(&state);
        let wrapper = Prop::closure(move || {
            let state = wrapper_state.borrow();
            let class = state.inner.get();
            let mut source = String::from(class.source());
            for (old, new) in &state.substitutions {
                if let Some(replaced) = replace_class_segment(&source, old, new) {
                    source = replaced;
                }
            }
            parse_hot_class(&source).unwrap_or(class)
        });
        if let Some(node) = self.node_mut(id) {
            node.classes[index].class = wrapper.clone();
        }
        self.hot_class_text_wraps
            .insert((id, index), ClassTextWrap { state, wrapper });
    }

    fn hot_text(
        &mut self,
        parent: NodeId,
        index: u32,
        old: Option<&str>,
        new: Option<&str>,
    ) -> Outcome {
        // `<text>` and `<svg>` carry their content in the anchor node itself,
        // so the diff addresses that content as child 0 of the element.
        enum Anchor {
            Text,
            Svg,
        }
        let anchor = match self.node(parent).map(Node::kind) {
            Some(NodeKind::Text { .. }) => Some(Anchor::Text),
            Some(NodeKind::Svg { .. }) => Some(Anchor::Svg),
            _ => None,
        };
        if let Some(anchor) = anchor {
            if index != 0 {
                return Outcome::Unsupported(format!(
                    "text patch at index {index} of a text or SVG anchor cannot be applied; a rebuild is required"
                ));
            }
            let current = match self.node(parent).map(Node::kind) {
                Some(NodeKind::Text { content }) => content.get(),
                Some(NodeKind::Svg { markup }) => markup.get(),
                _ => return Outcome::Missing,
            };
            let new_text = match (old, new) {
                (Some(old), Some(new)) => {
                    if current != old && current != new {
                        return Outcome::Missing;
                    }
                    new
                }
                (None, Some(new)) => {
                    if !current.is_empty() {
                        return Outcome::Missing;
                    }
                    new
                }
                (Some(old), None) => {
                    if current != old {
                        return Outcome::Missing;
                    }
                    ""
                }
                (None, None) => {
                    return Outcome::Unsupported(String::from(
                        "text patch without an old and a new value cannot be applied",
                    ));
                }
            };
            if let Some(node) = self.node_mut(parent) {
                match (&mut node.kind, anchor) {
                    (NodeKind::Text { content }, Anchor::Text) => {
                        *content = Prop::value(String::from(new_text))
                    }
                    (NodeKind::Svg { markup }, Anchor::Svg) => {
                        *markup = Prop::value(String::from(new_text))
                    }
                    _ => return Outcome::Missing,
                }
            }
            self.hot_mark(
                parent,
                DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::ACCESS,
            );
            return Outcome::Applied;
        }
        let child = self
            .node(parent)
            .and_then(|node| node.children.get(index as usize).copied());
        match (old, new) {
            (Some(old), Some(new)) => {
                let Some(child) = child else {
                    return Outcome::Missing;
                };
                let Some(content) = text_content(self, child) else {
                    return Outcome::Missing;
                };
                if content != old && content != new {
                    return Outcome::Missing;
                }
                if let Some(node) = self.node_mut(child) {
                    node.kind = NodeKind::Text {
                        content: Prop::value(String::from(new)),
                    };
                }
                self.hot_mark(
                    child,
                    DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::ACCESS,
                );
                Outcome::Applied
            }
            (None, Some(new)) => {
                let id = self.mount_child(parent, text(String::from(new)));
                self.hot_reorder(parent, Some(index), Some(id));
                Outcome::Applied
            }
            (Some(_), None) => {
                let Some(child) = child else {
                    return Outcome::Missing;
                };
                self.remove_subtree(child);
                Outcome::Applied
            }
            (None, None) => Outcome::Unsupported(String::from(
                "text patch without an old and a new value cannot be applied",
            )),
        }
    }

    /// Moves `child` to `index` inside the children list of `parent`.
    fn hot_reorder(&mut self, parent: NodeId, index: Option<u32>, child: Option<NodeId>) {
        let Some(mut children) = self.node(parent).map(|node| node.children.clone()) else {
            return;
        };
        if let Some(child) = child {
            children.retain(|existing| *existing != child);
            let index = index.unwrap_or(0) as usize;
            let index = index.min(children.len());
            children.insert(index, child);
        }
        self.replace_children(parent, &children);
        self.hot_mark(
            parent,
            DirtyFlags::CHILDREN | DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::ACCESS,
        );
    }

    fn hot_mark(&mut self, id: NodeId, flags: DirtyFlags) {
        self.mark_node_dirty(id, flags);
    }

    /// Applies the recorded value overrides to a node that just mounted.
    pub(crate) fn apply_hot_mount_overrides(&mut self, id: NodeId) {
        if self.hot_overrides.is_empty() {
            return;
        }
        let Some(location) = self.node(id).and_then(Node::source_location) else {
            return;
        };
        let patches: Vec<HotPatch> = self.hot_overrides.for_location(location).cloned().collect();
        for patch in patches {
            let _ = match patch {
                HotPatch::Class { old, new, .. } => {
                    self.hot_class(id, old.as_deref(), new.as_deref(), false)
                }
                HotPatch::ConditionalClass { old, new, .. } => {
                    self.hot_class(id, Some(old.as_str()), Some(new.as_str()), true)
                }
                HotPatch::Attribute { name, new, .. } => {
                    self.hot_attribute(id, &name, new.as_ref())
                }
                _ => Outcome::Missing,
            };
        }
        let patches: Vec<HotPatch> = self.hot_overrides.class_text().cloned().collect();
        for patch in patches {
            if let HotPatch::ClassText { old, new, .. } = patch {
                let _ = self.hot_class_text(id, &old, &new);
            }
        }
    }

    /// Applies recorded text replacements to the children of a node that just
    /// mounted.
    pub(crate) fn apply_hot_mount_child_overrides(&mut self, id: NodeId) {
        if self.hot_overrides.is_empty() {
            return;
        }
        let Some(location) = self.node(id).and_then(Node::source_location) else {
            return;
        };
        let patches: Vec<HotPatch> = self
            .hot_overrides
            .text_for_parent(location)
            .cloned()
            .collect();
        for patch in patches {
            if let HotPatch::Text {
                target,
                old: Some(old),
                new: Some(new),
            } = patch
            {
                let _ = self.hot_text(id, target.index, Some(&old), Some(&new));
            }
        }
    }
}

/// Parses class text from a patch against the default theme.
fn parse_hot_class(source: &str) -> Result<Class, String> {
    parse_class(source, &Theme::default()).map_err(|diagnostics| {
        let mut message = format!("class `{source}` does not parse:");
        for diagnostic in diagnostics {
            message.push(' ');
            message.push_str(&diagnostic.to_string());
        }
        message
    })
}

/// Returns the text of `id` when the node is a text node.
fn text_content(tree: &UiTree, id: NodeId) -> Option<String> {
    match tree.node(id).map(Node::kind) {
        Some(NodeKind::Text { content }) => Some(content.get()),
        _ => None,
    }
}

/// Replaces the first whitespace-separated occurrence of `old` in `source`.
fn replace_class_segment(source: &str, old: &str, new: &str) -> Option<String> {
    let tokens: Vec<&str> = source.split_whitespace().collect();
    let needle: Vec<&str> = old.split_whitespace().collect();
    if needle.is_empty() || needle.len() > tokens.len() {
        return None;
    }
    for start in 0..=(tokens.len() - needle.len()) {
        if tokens[start..start + needle.len()] == needle[..] {
            let mut replaced: Vec<&str> = Vec::new();
            replaced.extend_from_slice(&tokens[..start]);
            replaced.extend(new.split_whitespace());
            replaced.extend_from_slice(&tokens[start + needle.len()..]);
            return Some(replaced.join(" "));
        }
    }
    None
}

/// One installed class-text wrapper of a reactive class binding.
///
/// The wrapper substitutes the recorded texts each time the binding is
/// evaluated; repeated patches push onto the same substitution list instead
/// of wrapping the wrapper again. The tree keeps one entry per node and
/// binding index so the wrapper can be recognized by pointer.
pub(crate) struct ClassTextWrap {
    /// Shared substitution state, also captured by the wrapper closure.
    state: Rc<RefCell<ClassTextState>>,
    /// The installed property, compared by pointer to recognize the wrapper.
    wrapper: Prop<Class>,
}

/// Substitution state captured by a class-text wrapper closure.
struct ClassTextState {
    /// The original binding before any patch.
    inner: Prop<Class>,
    /// Applied (old, new) text substitutions in application order.
    substitutions: Vec<(String, String)>,
}

/// Builds a mountable view from a static subtree description.
///
/// The element is built with the same builder the baseline macro expansion
/// uses: `<text>`, `<img>` and `<svg>` become text, image and SVG nodes, and
/// every other intrinsic tag becomes a `div` with the implicit role of its
/// tag. What the description cannot express returns an error, so the caller
/// reports the patch as unsupported and a rebuild follows.
fn hot_static_view(spec: &HotStaticElement) -> Result<AnyView, String> {
    let mut element = match spec.tag.as_str() {
        "text" => {
            let content = match spec.children.as_slice() {
                [] => String::new(),
                [HotStaticChild::Text(content)] => content.clone(),
                _ => {
                    return Err(String::from(
                        "<text> expects exactly one text child; a rebuild is required",
                    ));
                }
            };
            text(content)
        }
        "img" => {
            let mut src = None;
            let mut alt = None;
            for attr in &spec.attributes {
                match attr.name.as_str() {
                    "src" => src = attr.value.as_attribute_value(),
                    "alt" => alt = attr.value.as_attribute_value(),
                    _ => {}
                }
            }
            let (Some(src), Some(alt)) = (src, alt) else {
                return Err(String::from(
                    "<img> requires `src` and `alt` attributes; a rebuild is required",
                ));
            };
            if !spec.children.is_empty() {
                return Err(String::from(
                    "<img> does not accept children; a rebuild is required",
                ));
            }
            img(src, alt)
        }
        "svg" => {
            let mut markup = None;
            for attr in &spec.attributes {
                if attr.name == "src" || attr.name == "markup" {
                    markup = attr.value.as_attribute_value();
                }
            }
            let markup = match markup {
                Some(markup) => markup,
                None => match spec.children.as_slice() {
                    [] => String::new(),
                    [HotStaticChild::Text(content)] => content.clone(),
                    _ => {
                        return Err(String::from(
                            "<svg> expects a single markup child or `src` attribute; a rebuild is required",
                        ));
                    }
                },
            };
            svg(markup)
        }
        "rich_text" => rich_text(),
        tag => {
            let element = div();
            match tag_access_role(tag) {
                Some(role) => element.role(role),
                None => element,
            }
        }
    };
    if let Some(class) = &spec.class {
        element = element.class(parse_hot_class(class)?);
    }
    for attr in &spec.attributes {
        let consumed = match spec.tag.as_str() {
            "img" => matches!(attr.name.as_str(), "src" | "alt"),
            "svg" => matches!(attr.name.as_str(), "src" | "markup"),
            _ => false,
        };
        if consumed {
            continue;
        }
        let Some(value) = attr.value.as_attribute_value() else {
            continue;
        };
        element = match attr.name.as_str() {
            "label" => element.label(value),
            "test_id" => element.test_id(value),
            "role" => match role_from_name(&value) {
                Some(role) => element.role(role),
                None => return Err(format!("unknown accessibility role `{value}`")),
            },
            name => element.attr(name.to_string(), value),
        };
    }
    if !matches!(spec.tag.as_str(), "text" | "img" | "svg") {
        for child in &spec.children {
            element = match child {
                HotStaticChild::Text(content) => element.child(text(content.clone())),
                HotStaticChild::Element(spec) => element.child(hot_static_view(spec)?),
            };
        }
    }
    Ok(AnyView::new(element))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::AccessRole;
    use crate::view::SourceLocation;

    fn class(source: &str) -> Class {
        parse_class(source, &Theme::default())
            .unwrap_or_else(|diagnostics| panic!("`{source}` does not parse: {diagnostics:?}"))
    }

    fn class_target(location: SourceLocation) -> HotLocation {
        HotLocation::from_source(location)
    }

    fn element(location: SourceLocation, source: &str) -> crate::view::Element {
        div().class(class(source)).source_location(location)
    }

    #[test]
    fn class_patch_replaces_the_static_literal() {
        let location = SourceLocation::new("app.rs", 3, 9);
        let mut tree = UiTree::new();
        let root = tree.mount_view(element(location, "flex items-center"));
        assert_eq!(
            tree.node(root).unwrap().classes()[0].source(),
            "flex items-center"
        );

        let report = tree.apply_hot_patches([HotPatch::Class {
            target: class_target(location),
            old: Some(String::from("flex items-center")),
            new: Some(String::from("grid")),
        }]);
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(report.applied().len(), 1);
        let classes = tree.node(root).unwrap().classes();
        assert_eq!(classes.len(), 1);
        assert_eq!(classes[0].source(), "grid");
        assert!(tree.node(root).unwrap().dirty.contains(DirtyFlags::STYLE));
        assert!(tree.needs_frame());
    }

    #[test]
    fn class_patch_without_a_matching_binding_reports_no_targets() {
        let location = SourceLocation::new("app.rs", 3, 9);
        let mut tree = UiTree::new();
        tree.mount_view(element(location, "flex"));
        let report = tree.apply_hot_patches([HotPatch::Class {
            target: class_target(location),
            old: Some(String::from("grid")),
            new: Some(String::from("block")),
        }]);
        assert!(report.is_empty());
        assert_eq!(report.no_targets().len(), 1);
        assert!(report.unsupported().is_empty());
    }

    #[test]
    fn unknown_location_reports_no_targets() {
        let mut tree = UiTree::new();
        tree.mount_view(element(SourceLocation::new("app.rs", 3, 9), "flex"));
        let report = tree.apply_hot_patches([HotPatch::Class {
            target: HotLocation::new("other.rs", 1, 1),
            old: Some(String::from("flex")),
            new: Some(String::from("grid")),
        }]);
        assert_eq!(report.no_targets().len(), 1);
    }

    #[test]
    fn unparsable_class_is_unsupported() {
        let location = SourceLocation::new("app.rs", 3, 9);
        let mut tree = UiTree::new();
        tree.mount_view(element(location, "flex"));
        let report = tree.apply_hot_patches([HotPatch::Class {
            target: class_target(location),
            old: Some(String::from("flex")),
            new: Some(String::from("no-such-class-9000")),
        }]);
        assert!(report.is_empty());
        assert_eq!(report.unsupported().len(), 1);
        assert!(
            report.unsupported()[0]
                .reason
                .contains("no-such-class-9000"),
            "{}",
            report.unsupported()[0].reason
        );
    }

    #[test]
    fn conditional_class_rename_keeps_the_condition() {
        use crate::reactive::signal;

        let location = SourceLocation::new("app.rs", 4, 7);
        let active = signal(true);
        let mut tree = UiTree::new();
        let root = tree.mount_view(
            div()
                .class_if(active, class("bg-red-500"))
                .source_location(location),
        );
        let report = tree.apply_hot_patches([HotPatch::ConditionalClass {
            target: class_target(location),
            condition: String::from("active"),
            old: String::from("bg-red-500"),
            new: String::from("bg-blue-500"),
        }]);
        assert!(report.is_complete(), "{report:?}");
        let classes = tree.node(root).unwrap().classes();
        assert_eq!(classes.len(), 1);
        assert_eq!(classes[0].source(), "bg-blue-500");
        assert!(active.get());
    }

    #[test]
    fn attribute_patches_set_label_test_id_and_role() {
        let location = SourceLocation::new("app.rs", 2, 5);
        let mut tree = UiTree::new();
        let root = tree.mount_view(element(location, "flex"));
        let report = tree.apply_hot_patches([
            HotPatch::Attribute {
                target: class_target(location),
                name: String::from("label"),
                old: None,
                new: Some(HotAttrValue::Text(String::from("Save"))),
            },
            HotPatch::Attribute {
                target: class_target(location),
                name: String::from("test_id"),
                old: None,
                new: Some(HotAttrValue::Text(String::from("save"))),
            },
            HotPatch::Attribute {
                target: class_target(location),
                name: String::from("role"),
                old: Some(HotAttrValue::Text(String::from("region"))),
                new: Some(HotAttrValue::Text(String::from("button"))),
            },
            HotPatch::Attribute {
                target: class_target(location),
                name: String::from("data-state"),
                old: None,
                new: Some(HotAttrValue::Bool(true)),
            },
        ]);
        assert!(report.is_complete(), "{report:?}");
        let node = tree.node(root).unwrap();
        assert_eq!(node.label().as_deref(), Some("Save"));
        assert_eq!(node.test_id(), Some("save"));
        assert_eq!(node.role(), Some(AccessRole::Button));
        assert_eq!(
            node.attributes(),
            vec![(
                std::borrow::Cow::Borrowed("data-state"),
                std::borrow::Cow::Borrowed("true")
            )]
        );
    }

    #[test]
    fn removing_a_role_is_unsupported() {
        let location = SourceLocation::new("app.rs", 2, 5);
        let mut tree = UiTree::new();
        tree.mount_view(div().role(AccessRole::Button).source_location(location));
        let report = tree.apply_hot_patches([HotPatch::Attribute {
            target: class_target(location),
            name: String::from("role"),
            old: Some(HotAttrValue::Text(String::from("button"))),
            new: None,
        }]);
        assert_eq!(report.applied().len(), 0);
        assert_eq!(report.unsupported().len(), 1);
    }

    #[test]
    fn text_patch_replaces_the_child_text() {
        let location = SourceLocation::new("app.rs", 2, 5);
        let mut tree = UiTree::new();
        let root = tree.mount_view(element(location, "flex").child(text("Old")));
        let target = HotChildAddress {
            parent: HotChildList::new(HotParent::Element {
                location: class_target(location),
            }),
            index: 0,
        };
        let report = tree.apply_hot_patches([HotPatch::Text {
            target,
            old: Some(String::from("Old")),
            new: Some(String::from("New")),
        }]);
        assert!(report.is_complete(), "{report:?}");
        let child = tree.node(root).unwrap().children()[0];
        assert_eq!(text_content(&tree, child).as_deref(), Some("New"));
        assert!(
            tree.node(root)
                .unwrap()
                .dirty
                .intersects(DirtyFlags::LAYOUT)
        );
    }

    #[test]
    fn text_patch_applies_to_text_and_svg_anchors() {
        use crate::view::svg;

        let text_location = SourceLocation::new("app.rs", 2, 5);
        let svg_location = SourceLocation::new("app.rs", 3, 5);
        let mut tree = UiTree::new();
        let root = tree.mount_view(div());
        let text_id = tree.mount_child(root, text("Old").source_location(text_location));
        let svg_id = tree.mount_child(root, svg("<svg>old</svg>").source_location(svg_location));
        let patch = |location: SourceLocation, old: &str, new: &str| HotPatch::Text {
            target: HotChildAddress {
                parent: HotChildList::new(HotParent::Element {
                    location: class_target(location),
                }),
                index: 0,
            },
            old: Some(String::from(old)),
            new: Some(String::from(new)),
        };
        let report = tree.apply_hot_patches([
            patch(text_location, "Old", "New"),
            patch(svg_location, "<svg>old</svg>", "<svg>new</svg>"),
        ]);
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(text_content(&tree, text_id).as_deref(), Some("New"));
        match tree.node(svg_id).unwrap().kind() {
            NodeKind::Svg { markup } => assert_eq!(markup.get(), "<svg>new</svg>"),
            other => panic!("expected an SVG node, got {other:?}"),
        }
    }

    #[test]
    fn text_patch_beyond_the_anchor_content_is_unsupported() {
        let location = SourceLocation::new("app.rs", 2, 5);
        let mut tree = UiTree::new();
        tree.mount_view(text("Old").source_location(location));
        let report = tree.apply_hot_patches([HotPatch::Text {
            target: HotChildAddress {
                parent: HotChildList::new(HotParent::Element {
                    location: class_target(location),
                }),
                index: 1,
            },
            old: None,
            new: Some(String::from("Extra")),
        }]);
        assert_eq!(report.applied().len(), 0);
        assert_eq!(report.unsupported().len(), 1);
    }

    #[test]
    fn attribute_patch_routes_src_and_alt_to_the_image_kind() {
        use crate::view::img;

        let location = SourceLocation::new("app.rs", 2, 5);
        let mut tree = UiTree::new();
        let root = tree.mount_view(div());
        let image = tree.mount_child(root, img("old.png", "Old").source_location(location));
        let report = tree.apply_hot_patches([
            HotPatch::Attribute {
                target: class_target(location),
                name: String::from("src"),
                old: Some(HotAttrValue::Text(String::from("old.png"))),
                new: Some(HotAttrValue::Text(String::from("new.png"))),
            },
            HotPatch::Attribute {
                target: class_target(location),
                name: String::from("alt"),
                old: Some(HotAttrValue::Text(String::from("Old"))),
                new: Some(HotAttrValue::Text(String::from("New"))),
            },
        ]);
        assert!(report.is_complete(), "{report:?}");
        let node = tree.node(image).unwrap();
        match node.kind() {
            NodeKind::Image { src, alt } => {
                assert_eq!(src.get(), ImageSrc::from("new.png"));
                assert_eq!(alt.get(), "New");
            }
            other => panic!("expected an image node, got {other:?}"),
        }
        assert!(
            node.attributes().is_empty(),
            "no generic attribute may be added"
        );
    }

    #[test]
    fn attribute_patch_routes_src_to_the_svg_markup() {
        use crate::view::svg;

        let location = SourceLocation::new("app.rs", 2, 5);
        let mut tree = UiTree::new();
        let root = tree.mount_view(div());
        let svg_id = tree.mount_child(root, svg("<svg>old</svg>").source_location(location));
        let report = tree.apply_hot_patches([HotPatch::Attribute {
            target: class_target(location),
            name: String::from("src"),
            old: Some(HotAttrValue::Text(String::from("old.svg"))),
            new: Some(HotAttrValue::Text(String::from("<svg>new</svg>"))),
        }]);
        assert!(report.is_complete(), "{report:?}");
        match tree.node(svg_id).unwrap().kind() {
            NodeKind::Svg { markup } => assert_eq!(markup.get(), "<svg>new</svg>"),
            other => panic!("expected an SVG node, got {other:?}"),
        }
    }

    #[test]
    fn removing_src_from_an_image_is_unsupported() {
        use crate::view::img;

        let location = SourceLocation::new("app.rs", 2, 5);
        let mut tree = UiTree::new();
        tree.mount_view(img("old.png", "Old").source_location(location));
        let report = tree.apply_hot_patches([HotPatch::Attribute {
            target: class_target(location),
            name: String::from("src"),
            old: Some(HotAttrValue::Text(String::from("old.png"))),
            new: None,
        }]);
        assert_eq!(report.applied().len(), 0);
        assert_eq!(report.unsupported().len(), 1);
    }

    #[test]
    fn src_patch_on_a_plain_element_stays_a_generic_attribute() {
        let location = SourceLocation::new("app.rs", 2, 5);
        let mut tree = UiTree::new();
        let root = tree.mount_view(element(location, "flex"));
        let report = tree.apply_hot_patches([HotPatch::Attribute {
            target: class_target(location),
            name: String::from("src"),
            old: None,
            new: Some(HotAttrValue::Text(String::from("data.bin"))),
        }]);
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(
            tree.node(root).unwrap().attributes(),
            vec![(
                std::borrow::Cow::Borrowed("src"),
                std::borrow::Cow::Borrowed("data.bin")
            )]
        );
    }

    #[test]
    fn text_patch_inserts_and_removes_children() {
        let location = SourceLocation::new("app.rs", 2, 5);
        let mut tree = UiTree::new();
        let root = tree.mount_view(element(location, "flex").child(text("A")).child(text("C")));
        let list = HotChildList::new(HotParent::Element {
            location: class_target(location),
        });
        let report = tree.apply_hot_patches([HotPatch::Text {
            target: HotChildAddress {
                parent: list.clone(),
                index: 1,
            },
            old: None,
            new: Some(String::from("B")),
        }]);
        assert!(report.is_complete(), "{report:?}");
        let texts: Vec<String> = tree
            .node(root)
            .unwrap()
            .children()
            .iter()
            .filter_map(|child| text_content(&tree, *child))
            .collect();
        assert_eq!(texts, vec!["A", "B", "C"]);

        let report = tree.apply_hot_patches([HotPatch::Text {
            target: HotChildAddress {
                parent: list,
                index: 1,
            },
            old: Some(String::from("B")),
            new: None,
        }]);
        assert!(report.is_complete(), "{report:?}");
        let texts: Vec<String> = tree
            .node(root)
            .unwrap()
            .children()
            .iter()
            .filter_map(|child| text_content(&tree, *child))
            .collect();
        assert_eq!(texts, vec!["A", "C"]);
    }

    #[test]
    fn class_text_patch_rewrites_tw_literals() {
        let location = SourceLocation::new("app.rs", 2, 5);
        let mut tree = UiTree::new();
        let root = tree.mount_view(element(location, "flex p-4"));
        let report = tree.apply_hot_patches([HotPatch::ClassText {
            kind: HotClassMacro::Tw,
            invocation: HotLocation::new("app.rs", 2, 12),
            literal_index: 0,
            old: String::from("p-4"),
            new: String::from("p-8"),
        }]);
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(tree.node(root).unwrap().classes()[0].source(), "flex p-8");
    }

    #[test]
    fn class_text_patch_wraps_reactive_bindings_without_killing_reactivity() {
        use crate::reactive::signal;

        let location = SourceLocation::new("app.rs", 2, 5);
        let classes = signal(class("flex p-4"));
        let mut tree = UiTree::new();
        let root = tree.mount_view(div().class(classes).source_location(location));
        let patch = |old: &str, new: &str| HotPatch::ClassText {
            kind: HotClassMacro::Tw,
            invocation: HotLocation::new("app.rs", 2, 12),
            literal_index: 0,
            old: String::from(old),
            new: String::from(new),
        };
        let report = tree.apply_hot_patches([patch("p-4", "p-8")]);
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(tree.node(root).unwrap().classes()[0].source(), "flex p-8");

        // The binding stays reactive: a new signal value is substituted too.
        classes.set(class("grid p-4"));
        assert_eq!(tree.node(root).unwrap().classes()[0].source(), "grid p-8");

        // A repeated patch updates the same wrapper instead of chaining one.
        let report = tree.apply_hot_patches([patch("p-8", "p-2")]);
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(tree.node(root).unwrap().classes()[0].source(), "grid p-2");
        assert_eq!(
            tree.hot_class_text_wraps.len(),
            1,
            "repeated patches must not grow a chain of wrappers"
        );
        classes.set(class("flex p-4"));
        assert_eq!(tree.node(root).unwrap().classes()[0].source(), "flex p-2");
    }

    /// Builds a class-text patch for the file the replace path works on.
    fn class_text_patch(file: &str, old: &str, new: &str) -> HotPatch {
        HotPatch::ClassText {
            kind: HotClassMacro::Tw,
            invocation: HotLocation::new(String::from(file), 2, 12),
            literal_index: 0,
            old: String::from(old),
            new: String::from(new),
        }
    }

    #[test]
    fn class_text_revert_cancels_the_substitution_when_the_branch_changed() {
        use crate::reactive::signal;

        let file = "app.rs";
        let location = SourceLocation::new(file, 2, 5);
        let on = signal(true);
        let mut tree = UiTree::new();
        let root = tree.mount_view(
            div()
                .class(move || if on.get() { class("p-4") } else { class("m-2") })
                .source_location(location),
        );
        let report =
            tree.replace_hot_overrides_for_file(file, vec![class_text_patch(file, "p-4", "p-8")]);
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(tree.node(root).unwrap().classes()[0].source(), "p-8");

        // The other branch is active now; the wrapper evaluates to m-2.
        on.set(false);
        assert_eq!(tree.node(root).unwrap().classes()[0].source(), "m-2");

        // The revert applies the inverse p-8 -> p-4, which does not match m-2,
        // but it must still cancel the recorded substitution.
        let report = tree.replace_hot_overrides_for_file(file, Vec::new());
        assert!(report.is_complete(), "{report:?}");
        assert!(
            tree.hot_class_text_wraps.is_empty(),
            "a full revert drops the wrapper"
        );
        on.set(true);
        assert_eq!(
            tree.node(root).unwrap().classes()[0].source(),
            "p-4",
            "the reverted node shows the baseline text again"
        );

        // A following edit applies to the restored binding.
        let report =
            tree.replace_hot_overrides_for_file(file, vec![class_text_patch(file, "p-4", "p-6")]);
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(tree.node(root).unwrap().classes()[0].source(), "p-6");
    }

    #[test]
    fn class_text_revert_does_not_rewrite_the_other_branch() {
        use crate::reactive::signal;

        let file = "app.rs";
        let location = SourceLocation::new(file, 2, 5);
        let on = signal(true);
        let mut tree = UiTree::new();
        let root = tree.mount_view(
            div()
                .class(move || if on.get() { class("p-4") } else { class("p-8") })
                .source_location(location),
        );
        let report =
            tree.replace_hot_overrides_for_file(file, vec![class_text_patch(file, "p-4", "p-8")]);
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(tree.node(root).unwrap().classes()[0].source(), "p-8");

        let report = tree.replace_hot_overrides_for_file(file, Vec::new());
        assert!(report.is_complete(), "{report:?}");
        assert!(tree.hot_class_text_wraps.is_empty());
        assert_eq!(tree.node(root).unwrap().classes()[0].source(), "p-4");
        on.set(false);
        assert_eq!(
            tree.node(root).unwrap().classes()[0].source(),
            "p-8",
            "the other branch keeps its own baseline text"
        );
    }

    #[test]
    fn removing_a_patched_node_drops_its_class_text_wrappers() {
        use crate::reactive::signal;

        let file = "app.rs";
        let location = SourceLocation::new(file, 2, 5);
        let classes = signal(class("flex p-4"));
        let mut tree = UiTree::new();
        let root = tree.mount_view(div());
        let child = tree.mount_child(root, div().class(classes).source_location(location));
        let report = tree.apply_hot_patches([class_text_patch(file, "p-4", "p-8")]);
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(tree.hot_class_text_wraps.len(), 1);

        tree.remove_subtree(child);
        assert!(
            tree.hot_class_text_wraps.is_empty(),
            "removed nodes drop their wrappers and signals"
        );
    }

    #[test]
    fn class_text_patch_parses_all_bindings_before_changing_any() {
        let file = "app.rs";
        let location = SourceLocation::new(file, 2, 5);
        let mut tree = UiTree::new();
        let root = tree.mount_view(
            div()
                .class(class("flex p-4"))
                .class(class("p-4"))
                .source_location(location),
        );
        // Removing the literal leaves the second binding empty, which does not
        // parse; the first binding must stay untouched.
        let report = tree.apply_hot_patches([class_text_patch(file, "p-4", "")]);
        assert_eq!(report.unsupported().len(), 1, "{report:?}");
        let classes = tree.node(root).unwrap().classes();
        assert_eq!(classes[0].source(), "flex p-4", "no binding may change");
        assert_eq!(classes[1].source(), "p-4");
    }

    #[test]
    fn nodes_mounted_later_receive_the_recorded_overrides() {
        let location = SourceLocation::new("app.rs", 7, 3);
        let mut tree = UiTree::new();
        let root = tree.mount_view(div());
        let report = tree.apply_hot_patches([HotPatch::Class {
            target: class_target(location),
            old: Some(String::from("flex")),
            new: Some(String::from("grid")),
        }]);
        // The addressed element is not mounted yet, so the patch found no target
        // but stays in the override table.
        assert_eq!(report.no_targets().len(), 1);
        assert_eq!(tree.hot_overrides().len(), 1);

        let late = tree.mount_child(root, element(location, "flex"));
        assert_eq!(tree.node(late).unwrap().classes()[0].source(), "grid");
    }

    #[test]
    fn later_mounted_parents_apply_recorded_text_replacement() {
        let location = SourceLocation::new("app.rs", 7, 3);
        let mut tree = UiTree::new();
        let root = tree.mount_view(div());
        let list = HotChildList::new(HotParent::Element {
            location: class_target(location),
        });
        let report = tree.apply_hot_patches([HotPatch::Text {
            target: HotChildAddress {
                parent: list,
                index: 0,
            },
            old: Some(String::from("Old")),
            new: Some(String::from("New")),
        }]);
        assert_eq!(report.no_targets().len(), 1);

        let late = tree.mount_child(root, element(location, "flex").child(text("Old")));
        let child = tree.node(late).unwrap().children()[0];
        assert_eq!(text_content(&tree, child).as_deref(), Some("New"));
    }

    #[test]
    fn insert_and_remove_subtree_change_the_children() {
        let location = SourceLocation::new("app.rs", 2, 5);
        let mut tree = UiTree::new();
        let root = tree.mount_view(element(location, "flex").child(text("A")));
        let list = HotChildList::new(HotParent::Element {
            location: class_target(location),
        });
        let report = tree.apply_hot_patches([HotPatch::InsertSubtree {
            parent: list.clone(),
            index: 1,
            subtree: HotStaticElement {
                tag: String::from("span"),
                class: Some(String::from("text-sm")),
                attributes: vec![HotStaticAttr {
                    name: String::from("test_id"),
                    value: HotAttrValue::Text(String::from("hint")),
                }],
                children: vec![HotStaticChild::Text(String::from("Hint"))],
            },
        }]);
        assert!(report.is_complete(), "{report:?}");
        let children = tree.node(root).unwrap().children().to_vec();
        assert_eq!(children.len(), 2);
        let inserted = tree.node(children[1]).unwrap();
        assert_eq!(inserted.test_id(), Some("hint"));
        assert_eq!(inserted.classes()[0].source(), "text-sm");

        let report = tree.apply_hot_patches([HotPatch::RemoveSubtree {
            target: HotChildAddress {
                parent: list,
                index: 1,
            },
        }]);
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(tree.node(root).unwrap().children().len(), 1);
        assert!(tree.node(children[1]).is_none());
    }

    #[test]
    fn inserted_subtrees_keep_their_tag_roles_and_node_kinds() {
        let location = SourceLocation::new("app.rs", 2, 5);
        let mut tree = UiTree::new();
        let root = tree.mount_view(element(location, "flex"));
        let list = HotChildList::new(HotParent::Element {
            location: class_target(location),
        });
        let leaf = |tag: &str, attributes: Vec<HotStaticAttr>, children: Vec<HotStaticChild>| {
            HotStaticElement {
                tag: String::from(tag),
                class: None,
                attributes,
                children,
            }
        };
        let text_child = |content: &str| HotStaticChild::Text(String::from(content));
        let subtrees = vec![
            leaf("button", Vec::new(), vec![text_child("Save")]),
            leaf("h1", Vec::new(), vec![text_child("Title")]),
            leaf(
                "img",
                vec![
                    HotStaticAttr {
                        name: String::from("alt"),
                        value: HotAttrValue::Text(String::from("A")),
                    },
                    HotStaticAttr {
                        name: String::from("src"),
                        value: HotAttrValue::Text(String::from("a.png")),
                    },
                ],
                Vec::new(),
            ),
            leaf("svg", Vec::new(), vec![text_child("<svg/>")]),
            leaf("text", Vec::new(), vec![text_child("Hello")]),
        ];
        let patches: Vec<HotPatch> = subtrees
            .into_iter()
            .enumerate()
            .map(|(index, subtree)| HotPatch::InsertSubtree {
                parent: list.clone(),
                index: index as u32,
                subtree,
            })
            .collect();
        let report = tree.apply_hot_patches(patches);
        assert!(report.is_complete(), "{report:?}");
        let children = tree.node(root).unwrap().children().to_vec();
        assert_eq!(children.len(), 5);
        assert_eq!(
            tree.node(children[0]).unwrap().role(),
            Some(AccessRole::Button),
            "an inserted <button> keeps its implicit role"
        );
        assert_eq!(
            tree.node(children[1]).unwrap().role(),
            Some(AccessRole::Heading)
        );
        assert!(
            matches!(
                tree.node(children[2]).unwrap().kind(),
                NodeKind::Image { .. }
            ),
            "an inserted <img> mounts as an image node"
        );
        match tree.node(children[3]).unwrap().kind() {
            NodeKind::Svg { markup } => assert_eq!(markup.get(), "<svg/>"),
            other => panic!("expected an SVG node, got {other:?}"),
        }
        assert_eq!(text_content(&tree, children[4]).as_deref(), Some("Hello"));
    }

    #[test]
    fn inserted_img_without_src_is_unsupported() {
        let location = SourceLocation::new("app.rs", 2, 5);
        let mut tree = UiTree::new();
        let root = tree.mount_view(element(location, "flex"));
        let report = tree.apply_hot_patches([HotPatch::InsertSubtree {
            parent: HotChildList::new(HotParent::Element {
                location: class_target(location),
            }),
            index: 0,
            subtree: HotStaticElement {
                tag: String::from("img"),
                class: None,
                attributes: Vec::new(),
                children: Vec::new(),
            },
        }]);
        assert_eq!(report.applied().len(), 0);
        assert_eq!(report.unsupported().len(), 1);
        assert_eq!(tree.node(root).unwrap().children().len(), 0);
    }

    #[test]
    fn move_subtree_reorders_children() {
        let location = SourceLocation::new("app.rs", 2, 5);
        let mut tree = UiTree::new();
        let root = tree.mount_view(element(location, "flex").child(text("A")).child(text("B")));
        let report = tree.apply_hot_patches([HotPatch::MoveSubtree {
            parent: HotChildList::new(HotParent::Element {
                location: class_target(location),
            }),
            from_index: 1,
            to_index: 0,
        }]);
        assert!(report.is_complete(), "{report:?}");
        let texts: Vec<String> = tree
            .node(root)
            .unwrap()
            .children()
            .iter()
            .filter_map(|child| text_content(&tree, *child))
            .collect();
        assert_eq!(texts, vec!["B", "A"]);
    }

    #[test]
    fn template_anchors_report_no_targets() {
        let mut tree = UiTree::new();
        tree.mount_view(element(SourceLocation::new("app.rs", 2, 5), "flex"));
        let report = tree.apply_hot_patches([HotPatch::Text {
            target: HotChildAddress {
                parent: HotChildList::new(HotParent::Template {
                    location: HotLocation::new("app.rs", 1, 15),
                }),
                index: 0,
            },
            old: Some(String::from("A")),
            new: Some(String::from("B")),
        }]);
        assert_eq!(report.no_targets().len(), 1);
    }

    #[test]
    fn setting_the_table_applies_every_value_patch() {
        let first = SourceLocation::new("app.rs", 2, 5);
        let second = SourceLocation::new("app.rs", 3, 5);
        let mut tree = UiTree::new();
        let root = tree.mount_view(
            div()
                .child(element(first, "flex"))
                .child(element(second, "block")),
        );
        let mut overrides = HotOverrides::new();
        overrides.insert(HotPatch::Class {
            target: class_target(first),
            old: Some(String::from("flex")),
            new: Some(String::from("grid")),
        });
        overrides.insert(HotPatch::Class {
            target: class_target(second),
            old: Some(String::from("block")),
            new: Some(String::from("hidden")),
        });
        let report = tree.set_hot_overrides(overrides);
        assert!(report.is_complete(), "{report:?}");
        let sources: Vec<String> = tree
            .node(root)
            .unwrap()
            .children()
            .iter()
            .map(|child| tree.node(*child).unwrap().classes()[0].source().to_string())
            .collect();
        assert_eq!(sources, vec!["grid", "hidden"]);
    }

    #[test]
    fn replace_class_segment_matches_whole_tokens() {
        assert_eq!(
            replace_class_segment("flex p-4", "p-4", "p-8").as_deref(),
            Some("flex p-8")
        );
        assert_eq!(replace_class_segment("flex p-4", "p", "p-8"), None);
        assert_eq!(
            replace_class_segment("flex p-4 gap-1", "p-4 gap-1", "p-2").as_deref(),
            Some("flex p-2")
        );
    }

    #[test]
    fn display_state_after_apply_uses_only_dirty_flags() {
        let location = SourceLocation::new("app.rs", 2, 5);
        let mut tree = UiTree::new();
        let root = tree.mount_view(element(location, "flex"));
        tree.apply_hot_patches([HotPatch::Class {
            target: class_target(location),
            old: Some(String::from("flex")),
            new: Some(String::from("grid")),
        }]);
        // Style is only recomputed by a frame; the patch itself never resolves it.
        assert_eq!(
            tree.node(root).unwrap().computed_style(),
            &rui_style::ComputedStyle::default(),
            "computed style stays untouched until the next frame"
        );
    }

    fn class_patch(location: SourceLocation, old: &str, new: &str) -> HotPatch {
        HotPatch::Class {
            target: class_target(location),
            old: Some(String::from(old)),
            new: Some(String::from(new)),
        }
    }

    #[test]
    fn replace_restores_the_baseline_and_preserves_other_files() {
        let first = SourceLocation::new("a.rs", 2, 5);
        let second = SourceLocation::new("b.rs", 4, 7);
        let mut tree = UiTree::new();
        let root = tree.mount_view(element(first, "flex").child(element(second, "p-4")));
        let children = tree.node(root).unwrap().children().to_vec();
        let other = children[0];

        let report =
            tree.replace_hot_overrides_for_file("a.rs", vec![class_patch(first, "flex", "grid")]);
        assert!(report.is_complete(), "{report:?}");
        let report =
            tree.replace_hot_overrides_for_file("b.rs", vec![class_patch(second, "p-4", "p-8")]);
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(tree.hot_overrides().len(), 2);
        assert_eq!(tree.node(root).unwrap().classes()[0].source(), "grid");
        assert_eq!(tree.node(other).unwrap().classes()[0].source(), "p-8");

        // Reverting a.rs restores its node and drops only its table entries.
        let report = tree.replace_hot_overrides_for_file("a.rs", Vec::new());
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(tree.node(root).unwrap().classes()[0].source(), "flex");
        assert_eq!(
            tree.node(other).unwrap().classes()[0].source(),
            "p-8",
            "the other file keeps its override"
        );
        assert_eq!(tree.hot_overrides().len(), 1);
        assert_eq!(tree.hot_overrides().patches()[0].file(), "b.rs");

        // A node mounted later starts from the baseline, not from the reverted
        // override.
        let late = tree.mount_child(root, element(first, "flex"));
        assert_eq!(tree.node(late).unwrap().classes()[0].source(), "flex");
    }

    #[test]
    fn replace_partial_revert_keeps_the_remaining_changes() {
        let first = SourceLocation::new("a.rs", 2, 5);
        let second = SourceLocation::new("a.rs", 6, 3);
        let mut tree = UiTree::new();
        let root = tree.mount_view(element(first, "flex").child(element(second, "p-4")));
        let children = tree.node(root).unwrap().children().to_vec();
        let other = children[0];
        let both = vec![
            class_patch(first, "flex", "grid"),
            class_patch(second, "p-4", "p-8"),
        ];
        let report = tree.replace_hot_overrides_for_file("a.rs", both.clone());
        assert!(report.is_complete(), "{report:?}");

        // Only the second change stays in the source: the first is reverted.
        let report =
            tree.replace_hot_overrides_for_file("a.rs", vec![class_patch(second, "p-4", "p-8")]);
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(tree.node(root).unwrap().classes()[0].source(), "flex");
        assert_eq!(tree.node(other).unwrap().classes()[0].source(), "p-8");
        assert_eq!(tree.hot_overrides().len(), 1);
        assert_eq!(
            tree.hot_overrides().patches(),
            &both[1..],
            "the table holds exactly the remaining patch"
        );
    }

    #[test]
    fn replace_with_the_same_patches_changes_nothing() {
        let location = SourceLocation::new("app.rs", 2, 5);
        let mut tree = UiTree::new();
        let root = tree.mount_view(element(location, "flex"));
        let patches = vec![class_patch(location, "flex", "grid")];
        tree.replace_hot_overrides_for_file("app.rs", patches.clone());
        let report = tree.replace_hot_overrides_for_file("app.rs", patches);
        assert!(
            report.is_empty(),
            "an identical patch set is a no-op: {report:?}"
        );
        assert_eq!(tree.node(root).unwrap().classes()[0].source(), "grid");
        assert_eq!(tree.hot_overrides().len(), 1);
    }
}
