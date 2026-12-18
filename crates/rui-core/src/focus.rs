//! Focus tracking and focus scopes.

use crate::tree::NodeId;

/// A scope that can trap focus, for example a modal dialog.
///
/// # Example
///
/// ```rust
/// use rui_core::focus::FocusScope;
///
/// let scope = FocusScope::new(1).trapping();
/// assert!(scope.trapped);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FocusScope {
    /// Scope identifier chosen by the primitive or overlay stack.
    pub id: u64,
    /// Whether focus may leave the scope while it is active.
    pub trapped: bool,
    /// Whether the previously focused node is restored when the scope is popped.
    pub restore_on_exit: bool,
}

impl FocusScope {
    /// Creates a non-trapping scope.
    ///
    /// ```rust
    /// use rui_core::focus::FocusScope;
    ///
    /// let scope = FocusScope::new(2);
    /// assert!(!scope.trapped);
    /// ```
    pub const fn new(id: u64) -> Self {
        Self {
            id,
            trapped: false,
            restore_on_exit: false,
        }
    }

    /// Marks the scope as trapping focus.
    ///
    /// ```rust
    /// use rui_core::focus::FocusScope;
    ///
    /// assert!(FocusScope::new(1).trapping().trapped);
    /// ```
    pub const fn trapping(mut self) -> Self {
        self.trapped = true;
        self
    }

    /// Restores the previous focus when the scope is popped.
    ///
    /// ```rust
    /// use rui_core::focus::FocusScope;
    ///
    /// assert!(FocusScope::new(1).restoring().restore_on_exit);
    /// ```
    pub const fn restoring(mut self) -> Self {
        self.restore_on_exit = true;
        self
    }
}

/// Tracks the focused node, `focus-visible` state, and nested focus scopes.
///
/// # Example
///
/// ```rust
/// use rui_core::focus::FocusManager;
/// use rui_core::tree::NodeId;
///
/// let mut focus = FocusManager::new();
/// focus.focus(NodeId(1), false);
/// assert_eq!(focus.focused(), Some(NodeId(1)));
/// assert!(!focus.focus_visible());
/// ```
#[derive(Clone, Debug, Default)]
pub struct FocusManager {
    focused: Option<NodeId>,
    focus_visible: bool,
    scopes: Vec<FocusScope>,
    saved_focus: Vec<Option<NodeId>>,
    saved_focus_visible: Vec<bool>,
    scope_roots: Vec<Option<NodeId>>,
}

/// Focus state saved by a restoring scope when it is removed from the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FocusRestore {
    pub(crate) target: Option<NodeId>,
    pub(crate) focus_visible: bool,
    pub(crate) scope_root: Option<NodeId>,
}

impl FocusManager {
    /// Creates a focus manager with no focused node and no scopes.
    ///
    /// ```rust
    /// use rui_core::focus::FocusManager;
    ///
    /// assert_eq!(FocusManager::new().focused(), None);
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the currently focused node.
    ///
    /// ```rust
    /// use rui_core::focus::FocusManager;
    ///
    /// assert!(FocusManager::default().focused().is_none());
    /// ```
    pub fn focused(&self) -> Option<NodeId> {
        self.focused
    }

    /// Returns whether focus should match the `focus-visible` variant.
    ///
    /// ```rust
    /// use rui_core::focus::FocusManager;
    ///
    /// assert!(!FocusManager::new().focus_visible());
    /// ```
    pub fn focus_visible(&self) -> bool {
        self.focus_visible
    }

    /// Returns whether `id` is focused.
    ///
    /// ```rust
    /// use rui_core::focus::FocusManager;
    /// use rui_core::tree::NodeId;
    ///
    /// let mut focus = FocusManager::new();
    /// focus.focus(NodeId(1), true);
    /// assert!(focus.is_focused(NodeId(1)));
    /// ```
    pub fn is_focused(&self, id: NodeId) -> bool {
        self.focused == Some(id)
    }

    /// Focuses `id` and returns the previously focused node.
    ///
    /// `via_keyboard` controls the `focus-visible` state.
    ///
    /// ```rust
    /// use rui_core::focus::FocusManager;
    /// use rui_core::tree::NodeId;
    ///
    /// let mut focus = FocusManager::new();
    /// let previous = focus.focus(NodeId(7), true);
    /// assert_eq!(previous, None);
    /// assert!(focus.focus_visible());
    /// ```
    pub fn focus(&mut self, id: NodeId, via_keyboard: bool) -> Option<NodeId> {
        let previous = self.focused.replace(id);
        self.focus_visible = via_keyboard;
        previous
    }

    /// Clears the focused node and returns it.
    ///
    /// ```rust
    /// use rui_core::focus::FocusManager;
    /// use rui_core::tree::NodeId;
    ///
    /// let mut focus = FocusManager::new();
    /// focus.focus(NodeId(1), false);
    /// assert_eq!(focus.blur(), Some(NodeId(1)));
    /// ```
    pub fn blur(&mut self) -> Option<NodeId> {
        self.focus_visible = false;
        self.focused.take()
    }

    /// Pushes a focus scope, restoring focus into it when it was trapped.
    ///
    /// ```rust
    /// use rui_core::focus::FocusManager;
    /// use rui_core::focus::FocusScope;
    ///
    /// let mut focus = FocusManager::new();
    /// focus.push_scope(FocusScope::new(1).trapping());
    /// assert!(focus.top_scope().is_some());
    /// ```
    pub fn push_scope(&mut self, scope: FocusScope) {
        self.saved_focus.push(self.focused);
        self.saved_focus_visible.push(self.focus_visible);
        self.scopes.push(scope);
        self.scope_roots.push(None);
    }

    /// Pushes a focus scope rooted at a specific node subtree.
    ///
    /// While the scope is active, keyboard traversal stays inside the subtree
    /// rooted at `root`. When the scope was created with [`FocusScope::restoring`]
    /// popping it restores the focus that was active before the push.
    ///
    /// ```rust
    /// use rui_core::focus::{FocusManager, FocusScope};
    /// use rui_core::tree::NodeId;
    ///
    /// let mut focus = FocusManager::new();
    /// focus.push_scope_for(FocusScope::new(1).trapping(), NodeId(4));
    /// assert_eq!(focus.top_scope_root(), Some(NodeId(4)));
    /// ```
    pub fn push_scope_for(&mut self, scope: FocusScope, root: NodeId) {
        self.saved_focus.push(self.focused);
        self.saved_focus_visible.push(self.focus_visible);
        self.scopes.push(scope);
        self.scope_roots.push(Some(root));
    }

    /// Returns the subtree root of the active focus scope, if one was recorded.
    ///
    /// ```rust
    /// use rui_core::focus::FocusManager;
    ///
    /// assert_eq!(FocusManager::new().top_scope_root(), None);
    /// ```
    pub fn top_scope_root(&self) -> Option<NodeId> {
        self.scope_roots.last().copied().flatten()
    }

    /// Pops the top focus scope and optionally restores the previous focus.
    ///
    /// ```rust
    /// use rui_core::focus::FocusManager;
    /// use rui_core::focus::FocusScope;
    /// use rui_core::tree::NodeId;
    ///
    /// let mut focus = FocusManager::new();
    /// focus.focus(NodeId(1), false);
    /// focus.push_scope(FocusScope::new(1).restoring());
    /// let scope = focus.pop_scope();
    /// assert_eq!(scope.map(|s| s.id), Some(1));
    /// assert_eq!(focus.focused(), Some(NodeId(1)));
    /// ```
    pub fn pop_scope(&mut self) -> Option<FocusScope> {
        let scope = self.scopes.pop()?;
        self.scope_roots.pop();
        let saved = self.saved_focus.pop().flatten();
        let visible = self.saved_focus_visible.pop().unwrap_or(false);
        if scope.restore_on_exit {
            self.focused = saved;
            self.focus_visible = visible;
        }
        Some(scope)
    }

    pub(crate) fn trapping_scope_root(&self) -> Option<NodeId> {
        for index in (0..self.scopes.len()).rev() {
            if self.scopes[index].trapped {
                if let Some(root) = self.scope_roots[index] {
                    return Some(root);
                }
                let fallback = NodeId(self.scopes[index].id);
                if fallback.0 != 0 {
                    return Some(fallback);
                }
                return None;
            }
        }
        None
    }

    pub(crate) fn remove_scope_by_id(
        &mut self,
        id: u64,
    ) -> Option<(FocusScope, Option<FocusRestore>)> {
        let index = self.scopes.iter().rposition(|scope| scope.id == id)?;
        let scope = self.scopes.remove(index);
        let saved = self.saved_focus.remove(index);
        let visible = self.saved_focus_visible.remove(index);
        let root = self.scope_roots.remove(index);
        let restore = if scope.restore_on_exit {
            Some(FocusRestore {
                target: saved,
                focus_visible: visible,
                scope_root: root,
            })
        } else {
            None
        };
        Some((scope, restore))
    }

    pub(crate) fn remove_scopes_where(
        &mut self,
        mut predicate: impl FnMut(FocusScope, Option<NodeId>) -> bool,
    ) -> (Vec<FocusScope>, Option<FocusRestore>) {
        let mut removed = Vec::new();
        let mut restore = None;
        let mut index = self.scopes.len();
        while index > 0 {
            index -= 1;
            if predicate(self.scopes[index], self.scope_roots[index]) {
                let scope = self.scopes.remove(index);
                let saved = self.saved_focus.remove(index);
                let visible = self.saved_focus_visible.remove(index);
                let root = self.scope_roots.remove(index);
                if scope.restore_on_exit {
                    // The loop walks from the innermost to the outermost
                    // scope; the outermost removed restoring scope wins.
                    restore = Some(FocusRestore {
                        target: saved,
                        focus_visible: visible,
                        scope_root: root,
                    });
                }
                removed.push(scope);
            }
        }
        (removed, restore)
    }

    /// Updates `focus-visible` without changing the focused node.
    ///
    /// ```rust
    /// use rui_core::focus::FocusManager;
    /// use rui_core::tree::NodeId;
    ///
    /// let mut focus = FocusManager::new();
    /// focus.focus(NodeId(1), true);
    /// focus.set_focus_visible(false);
    /// assert!(!focus.focus_visible());
    /// ```
    pub fn set_focus_visible(&mut self, visible: bool) {
        self.focus_visible = visible;
    }

    /// Returns the top focus scope.
    ///
    /// ```rust
    /// use rui_core::focus::FocusManager;
    /// use rui_core::focus::FocusScope;
    ///
    /// let mut focus = FocusManager::new();
    /// focus.push_scope(FocusScope::new(4));
    /// assert_eq!(focus.top_scope().map(|s| s.id), Some(4));
    /// ```
    pub fn top_scope(&self) -> Option<&FocusScope> {
        self.scopes.last()
    }

    /// Returns whether the active scope traps focus.
    ///
    /// ```rust
    /// use rui_core::focus::{FocusManager, FocusScope};
    ///
    /// let mut focus = FocusManager::new();
    /// assert!(!focus.is_trapped());
    /// focus.push_scope(FocusScope::new(1).trapping());
    /// assert!(focus.is_trapped());
    /// ```
    pub fn is_trapped(&self) -> bool {
        self.scopes.last().is_some_and(|scope| scope.trapped)
    }
}
