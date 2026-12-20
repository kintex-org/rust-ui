//! Ownership scopes, context propagation, and cleanup callbacks.

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::{Rc, Weak};

use super::graph::{Node, NodeKind, RT};

pub(crate) struct OwnerInner {
    pub(crate) parent: Option<Weak<OwnerInner>>,
    pub(crate) child_slot: Cell<Option<usize>>,
    pub(crate) children: RefCell<Vec<Weak<OwnerInner>>>,
    pub(crate) cleanups: RefCell<Vec<Box<dyn FnOnce()>>>,
    pub(crate) contexts: RefCell<HashMap<TypeId, Box<dyn Any>>>,
    pub(crate) owned_nodes: RefCell<Vec<super::arena::EntityId>>,
    pub(crate) owned_tasks: RefCell<Vec<super::arena::EntityId>>,
    pub(crate) disposed: Cell<bool>,
}

/// Ownership scope for cleanups, context values, signals, memos, effects, and tasks.
///
/// Signals, memos, and effects created while an owner is active belong to that
/// owner and are released when it is disposed or its last handle is dropped. Child
/// owners are disposed together with their parent. Handles to released reactive
/// values can be checked with the `try_` methods or will panic with a diagnostic
/// message.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::{Owner, provide_context, use_context};
///
/// let owner = Owner::new();
/// owner.with(|| {
///     provide_context(String::from("value"));
///     assert_eq!(use_context::<String>(), Some(String::from("value")));
/// });
/// ```
#[derive(Clone)]
pub struct Owner {
    pub(crate) inner: Rc<OwnerInner>,
}

/// Weak handle to an [`Owner`] for registrations that must not keep a scope alive.
#[derive(Clone)]
pub(crate) struct WeakOwner {
    inner: Weak<OwnerInner>,
}

impl WeakOwner {
    /// Returns the owner when its scope is still alive.
    pub(crate) fn upgrade(&self) -> Option<Owner> {
        self.inner.upgrade().map(|inner| Owner { inner })
    }
}

impl fmt::Debug for Owner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Owner")
            .field("disposed", &self.inner.disposed.get())
            .finish()
    }
}

struct OwnerStackGuard;

impl Drop for OwnerStackGuard {
    fn drop(&mut self) {
        OWNER_STACK.with(|stack| {
            stack.borrow_mut().pop();
        });
    }
}

thread_local! {
    static OWNER_STACK: RefCell<Vec<Owner>> = const { RefCell::new(Vec::new()) };
    static ROOT_OWNER: RefCell<Option<Rc<OwnerInner>>> = const { RefCell::new(None) };
}

impl Owner {
    /// Creates a new owner without a parent.
    ///
    /// ```rust
    /// use rui_core::reactive::Owner;
    ///
    /// let owner = Owner::new();
    /// owner.dispose();
    /// ```
    pub fn new() -> Self {
        Self {
            inner: Rc::new(OwnerInner {
                parent: None,
                child_slot: Cell::new(None),
                children: RefCell::new(Vec::new()),
                cleanups: RefCell::new(Vec::new()),
                contexts: RefCell::new(HashMap::new()),
                owned_nodes: RefCell::new(Vec::new()),
                owned_tasks: RefCell::new(Vec::new()),
                disposed: Cell::new(false),
            }),
        }
    }

    /// Creates a child owner whose context lookup falls back to this owner.
    ///
    /// Disposing the parent disposes all live child owners.
    ///
    /// ```rust
    /// use rui_core::reactive::{Owner, provide_context, use_context};
    ///
    /// let parent = Owner::new();
    /// parent.with(|| provide_context(4_u32));
    /// let child = parent.child();
    /// child.with(|| assert_eq!(use_context::<u32>(), Some(4)));
    /// ```
    pub fn child(&self) -> Self {
        let child = Self {
            inner: Rc::new(OwnerInner {
                parent: Some(Rc::downgrade(&self.inner)),
                child_slot: Cell::new(None),
                children: RefCell::new(Vec::new()),
                cleanups: RefCell::new(Vec::new()),
                contexts: RefCell::new(HashMap::new()),
                owned_nodes: RefCell::new(Vec::new()),
                owned_tasks: RefCell::new(Vec::new()),
                disposed: Cell::new(false),
            }),
        };
        let slot = {
            let mut children = self.inner.children.borrow_mut();
            let slot = children.len();
            children.push(Rc::downgrade(&child.inner));
            slot
        };
        child.inner.child_slot.set(Some(slot));
        if self.is_disposed() {
            child.dispose();
        }
        child
    }

    /// Returns the current owner, creating an implicit thread-local root owner if
    /// none is active.
    ///
    /// ```rust
    /// use rui_core::reactive::Owner;
    ///
    /// let owner = Owner::current();
    /// assert!(!owner.is_disposed());
    /// ```
    pub fn current() -> Self {
        OWNER_STACK
            .with(|stack| stack.borrow().last().cloned())
            .unwrap_or_else(root_owner)
    }

    /// Returns the active owner when code runs inside [`Owner::with`].
    ///
    /// ```rust
    /// use rui_core::reactive::Owner;
    ///
    /// assert!(Owner::try_current().is_none());
    /// let owner = Owner::new();
    /// owner.with(|| assert!(Owner::try_current().is_some()));
    /// ```
    pub fn try_current() -> Option<Self> {
        OWNER_STACK.with(|stack| stack.borrow().last().cloned())
    }

    /// Runs a closure with this owner as the active owner.
    ///
    /// ```rust
    /// use rui_core::reactive::{Owner, provide_context};
    ///
    /// let owner = Owner::new();
    /// owner.with(|| provide_context(1_u8));
    /// ```
    pub fn with<R>(&self, f: impl FnOnce() -> R) -> R {
        OWNER_STACK.with(|stack| stack.borrow_mut().push(self.clone()));
        let _guard = OwnerStackGuard;
        f()
    }

    /// Creates a weak handle that does not keep the scope alive.
    pub(crate) fn downgrade(&self) -> WeakOwner {
        WeakOwner {
            inner: Rc::downgrade(&self.inner),
        }
    }

    /// Returns whether this owner has been disposed.
    ///
    /// ```rust
    /// use rui_core::reactive::Owner;
    ///
    /// let owner = Owner::new();
    /// owner.dispose();
    /// assert!(owner.is_disposed());
    /// ```
    pub fn is_disposed(&self) -> bool {
        self.inner.disposed.get()
    }

    /// Runs registered cleanups, disposes child owners, and releases every signal,
    /// memo, effect, and task owned by this scope.
    ///
    /// ```rust
    /// use rui_core::reactive::{Owner, on_cleanup};
    /// use std::cell::Cell;
    /// use std::rc::Rc;
    ///
    /// let owner = Owner::new();
    /// let ran = Rc::new(Cell::new(false));
    /// let flag = ran.clone();
    /// owner.with(move || on_cleanup(move || flag.set(true)));
    /// owner.dispose();
    /// assert!(ran.get());
    /// ```
    pub fn dispose(&self) {
        if self.inner.disposed.replace(true) {
            return;
        }
        if let Some(parent) = self.inner.parent.as_ref().and_then(Weak::upgrade)
            && let Some(slot) = self.inner.child_slot.take()
        {
            let mut children = parent.children.borrow_mut();
            if slot < children.len() {
                children.swap_remove(slot);
                if let Some(moved) = children.get(slot).and_then(Weak::upgrade) {
                    moved.child_slot.set(Some(slot));
                }
            }
        }
        let children: Vec<Owner> = {
            let weaks = std::mem::take(&mut *self.inner.children.borrow_mut());
            weaks
                .into_iter()
                .filter_map(|weak| weak.upgrade())
                .map(|inner| Owner { inner })
                .collect()
        };
        let owned_nodes = std::mem::take(&mut *self.inner.owned_nodes.borrow_mut());
        let owned_tasks = std::mem::take(&mut *self.inner.owned_tasks.borrow_mut());
        let cleanups = std::mem::take(&mut *self.inner.cleanups.borrow_mut());

        let (effect_run_owners, leftover_nodes, removed_nodes) = RT.with(|rt| {
            let mut rt = rt.borrow_mut();
            let mut owners = Vec::new();
            let mut leftovers = Vec::new();
            let mut removed = Vec::new();
            for id in owned_nodes {
                let kind = match rt.nodes.get(id).map(|node| &node.kind) {
                    Some(NodeKind::Signal(_)) | Some(NodeKind::Memo(_)) => 1_u8,
                    Some(NodeKind::Effect(_)) => 2_u8,
                    None => 0_u8,
                };
                match kind {
                    2 => {
                        if let Some(mut node) = rt.take_node(id) {
                            if let NodeKind::Effect(effect) = &mut node.kind
                                && let Some(owner) = effect.run_owner.take()
                            {
                                owners.push(owner);
                            }
                            removed.push(node);
                        }
                    }
                    1 => leftovers.push(id),
                    _ => {}
                }
            }
            (owners, leftovers, removed)
        });
        drop(removed_nodes);

        for child in children {
            child.dispose();
        }
        for owner in effect_run_owners {
            owner.dispose();
        }
        for cleanup in cleanups.into_iter().rev() {
            cleanup();
        }

        let task_entries = RT.with(|rt| {
            let mut rt = rt.borrow_mut();
            let mut entries = Vec::new();
            for id in owned_tasks {
                rt.deferred_task_polls.retain(|task| *task != id);
                if let Some(entry) = rt.tasks.remove(id) {
                    entries.push(entry);
                }
            }
            entries
        });
        drop(task_entries);

        let removed_nodes: Vec<Node> = RT.with(|rt| {
            let mut rt = rt.borrow_mut();
            leftover_nodes
                .into_iter()
                .filter_map(|id| rt.take_node(id))
                .collect()
        });
        drop(removed_nodes);

        self.inner.contexts.borrow_mut().clear();
    }

    fn on_cleanup(&self, f: impl FnOnce() + 'static) {
        if self.is_disposed() {
            f();
        } else {
            self.inner.cleanups.borrow_mut().push(Box::new(f));
        }
    }
}

impl Default for Owner {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        if Rc::strong_count(&self.inner) == 1 {
            if RT.try_with(|_| ()).is_ok() {
                self.dispose();
            } else {
                self.inner.disposed.set(true);
            }
        }
    }
}

pub(crate) fn root_owner() -> Owner {
    ROOT_OWNER.with(|slot| {
        let mut slot = slot.borrow_mut();
        if let Some(inner) = slot.as_ref()
            && !inner.disposed.get()
        {
            return Owner {
                inner: inner.clone(),
            };
        }
        let owner = Owner::new();
        *slot = Some(owner.inner.clone());
        owner
    })
}

pub(crate) fn current_owner() -> Owner {
    Owner::current()
}

pub(crate) fn target_owner() -> Owner {
    match Owner::try_current() {
        Some(owner) if !owner.is_disposed() => owner,
        Some(_) => root_owner(),
        None => root_owner(),
    }
}

/// Provides a context value on the current owner.
///
/// ```rust
/// use rui_core::reactive::{Owner, provide_context, use_context};
///
/// let owner = Owner::new();
/// owner.with(|| {
///     provide_context(42_u32);
///     assert_eq!(use_context::<u32>(), Some(42));
/// });
/// ```
pub fn provide_context<T: Clone + 'static>(value: T) {
    let owner = current_owner();
    owner
        .inner
        .contexts
        .borrow_mut()
        .insert(TypeId::of::<T>(), Box::new(value));
}

/// Looks up a context value in the current owner chain.
///
/// ```rust
/// use rui_core::reactive::{provide_context, use_context};
///
/// provide_context(String::from("root"));
/// assert_eq!(use_context::<String>().as_deref(), Some("root"));
/// ```
pub fn use_context<T: Clone + 'static>() -> Option<T> {
    let mut owner = Some(current_owner());
    while let Some(current) = owner {
        let found = {
            let contexts = current.inner.contexts.borrow();
            contexts
                .get(&TypeId::of::<T>())
                .and_then(|value| value.downcast_ref::<T>())
                .cloned()
        };
        if found.is_some() {
            return found;
        }
        owner = current
            .inner
            .parent
            .as_ref()
            .and_then(Weak::upgrade)
            .map(|inner| Owner { inner });
    }
    None
}

/// Registers a cleanup callback for the current effect run owner or current owner.
///
/// Inside an effect the callback belongs to the effect's child owner and runs
/// before the next execution. Outside an effect it belongs to the current
/// [`Owner`] and runs when that owner is disposed.
///
/// ```rust
/// use rui_core::reactive::{Owner, on_cleanup};
/// use std::cell::Cell;
/// use std::rc::Rc;
///
/// let owner = Owner::new();
/// let ran = Rc::new(Cell::new(false));
/// let flag = ran.clone();
/// owner.with(move || on_cleanup(move || flag.set(true)));
/// owner.dispose();
/// assert!(ran.get());
/// ```
pub fn on_cleanup(f: impl FnOnce() + 'static) {
    let owner = Owner::try_current().unwrap_or_else(root_owner);
    owner.on_cleanup(f);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reactive::{effect, signal};

    #[test]
    fn effect_reruns_do_not_grow_parent_children() {
        let owner = Owner::new();
        let source = signal(0_u32);
        let _effect = owner.with(|| {
            effect(move || {
                let _ = source.get();
            })
        });
        let initial_children = owner.inner.children.borrow().len();
        assert_eq!(initial_children, 1);

        for value in 1..=10_000 {
            source.set(value);
        }
        assert_eq!(owner.inner.children.borrow().len(), initial_children);

        owner.dispose();
        assert_eq!(owner.inner.children.borrow().len(), 0);
    }
}
