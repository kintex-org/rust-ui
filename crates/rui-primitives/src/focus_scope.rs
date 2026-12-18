//! Focus scope: trapping and restoring keyboard focus.
//!
//! A focus scope mounts a transparent fragment, optionally traps keyboard
//! navigation inside its subtree, focuses the first tabbable node on mount,
//! and restores the previously focused node when the scope leaves the tree.
//!
//! # Example
//!
//! ```rust
//! use rui_core::tree::UiTree;
//! use rui_core::view::div;
//! use rui_primitives::focus_scope::{FocusScope, FocusScopeProps};
//!
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(FocusScope(
//!     FocusScopeProps::builder().child(div()).build(),
//! ));
//! assert!(tree.node(root).is_some());
//! ```

use rui_core::focus::FocusScope as FocusScopeSpec;
use rui_core::reactive::{IntoProp, Prop, untrack};
use rui_core::tree::{BuildCx, NodeId, NodeKind, UiTree};
use rui_core::view::{Children, SourceLocation, View, component};

/// Props for [FocusScope].
///
/// # Example
///
/// ```rust
/// use rui_primitives::focus_scope::FocusScopeProps;
///
/// let _props = FocusScopeProps::builder().trapped(true).restore(true).build();
/// ```
pub struct FocusScopeProps {
    pub(crate) trapped: Prop<bool>,
    pub(crate) restore: Prop<bool>,
    pub(crate) auto_focus: Prop<bool>,
    pub(crate) children: Children,
}

/// Builder for [FocusScopeProps].
///
/// # Example
///
/// ```rust
/// use rui_primitives::focus_scope::FocusScopeProps;
///
/// let _builder = FocusScopeProps::builder();
/// ```
#[derive(Default)]
pub struct FocusScopePropsBuilder {
    trapped: Option<Prop<bool>>,
    restore: Option<Prop<bool>>,
    auto_focus: Option<Prop<bool>>,
    children: Option<Children>,
}

impl FocusScopeProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::focus_scope::FocusScopeProps;
    ///
    /// let _props = FocusScopeProps::builder().build();
    /// ```
    pub fn builder() -> FocusScopePropsBuilder {
        FocusScopePropsBuilder::default()
    }
}

impl FocusScopePropsBuilder {
    /// Sets whether focus is trapped inside the scope.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::focus_scope::FocusScopeProps;
    ///
    /// let _props = FocusScopeProps::builder().trapped(true).build();
    /// ```
    pub fn trapped<M>(mut self, trapped: impl IntoProp<bool, M>) -> Self {
        self.trapped = Some(trapped.into_prop());
        self
    }

    /// Sets whether the previous focus is restored on unmount.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::focus_scope::FocusScopeProps;
    ///
    /// let _props = FocusScopeProps::builder().restore(true).build();
    /// ```
    pub fn restore<M>(mut self, restore: impl IntoProp<bool, M>) -> Self {
        self.restore = Some(restore.into_prop());
        self
    }

    /// Alias for [`Self::restore`].
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::focus_scope::FocusScopeProps;
    ///
    /// let _props = FocusScopeProps::builder().restore_focus(true).build();
    /// ```
    pub fn restore_focus<M>(mut self, restore: impl IntoProp<bool, M>) -> Self {
        self.restore = Some(restore.into_prop());
        self
    }

    /// Sets whether the first tabbable node is focused on mount.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::focus_scope::FocusScopeProps;
    ///
    /// let _props = FocusScopeProps::builder().auto_focus(true).build();
    /// ```
    pub fn auto_focus<M>(mut self, auto_focus: impl IntoProp<bool, M>) -> Self {
        self.auto_focus = Some(auto_focus.into_prop());
        self
    }

    /// Appends one child view.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::focus_scope::FocusScopeProps;
    ///
    /// let _props = FocusScopeProps::builder().child(div()).build();
    /// ```
    pub fn child(mut self, child: impl View) -> Self {
        let children = self.children.take().unwrap_or_default().child(child);
        self.children = Some(children);
        self
    }

    /// Sets the children mounted inside the scope.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::focus_scope::FocusScopeProps;
    ///
    /// let _props = FocusScopeProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Builds the props. Missing optional props use trapping, restoring, and
    /// auto focus enabled by default.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::focus_scope::FocusScopeProps;
    ///
    /// let _props = FocusScopeProps::builder().build();
    /// ```
    pub fn build(self) -> FocusScopeProps {
        FocusScopeProps {
            trapped: self.trapped.unwrap_or(Prop::Value(true)),
            restore: self.restore.unwrap_or(Prop::Value(true)),
            auto_focus: self.auto_focus.unwrap_or(Prop::Value(true)),
            children: self.children.unwrap_or_default(),
        }
    }
}

struct FocusScopeView {
    trapped: Prop<bool>,
    restore: Prop<bool>,
    auto_focus: Prop<bool>,
    children: Children,
}

fn focused_within(tree: &UiTree, root: NodeId) -> bool {
    let Some(mut current) = tree.focus().focused() else {
        return false;
    };
    let mut guard = 0_usize;
    while tree.node(current).is_some() {
        if current == root {
            return true;
        }
        guard += 1;
        if guard > 1024 {
            break;
        }
        let Some(node) = tree.node(current) else {
            break;
        };
        let Some(parent) = node.logical_parent().or_else(|| node.parent()) else {
            break;
        };
        current = parent;
    }
    false
}

impl View for FocusScopeView {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let id = cx.create_node(NodeKind::Fragment);
        let trapped = self.trapped.get();
        let restore = self.restore.get();
        let auto_focus = self.auto_focus.get();
        if trapped || restore {
            let mut scope = FocusScopeSpec::new(id.0);
            if trapped {
                scope = scope.trapping();
            }
            if restore {
                scope = scope.restoring();
            }
            // Push the scope before mounting the children so it records the
            // focus that was active before the scope existed and nested
            // scopes created by children end up above it.
            cx.tree_mut().push_focus_scope(scope, id);
        }
        let child = untrack(|| self.children.mount(cx));
        cx.set_children(id, &[child]);
        if auto_focus && !focused_within(cx.tree(), id) {
            let _ = cx.tree_mut().focus_first_in(id);
        }
        id
    }
}

/// Focus scope primitive that traps and restores keyboard focus.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::div;
/// use rui_primitives::focus_scope::{FocusScope, FocusScopeProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(FocusScope(
///     FocusScopeProps::builder()
///         .child(div().test_id("inside"))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn FocusScope(props: FocusScopeProps) -> impl View {
    component(
        "FocusScope",
        SourceLocation::new(file!(), line!(), column!()),
        move || FocusScopeView {
            trapped: props.trapped,
            restore: props.restore,
            auto_focus: props.auto_focus,
            children: props.children,
        },
    )
}
