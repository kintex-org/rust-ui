//! Accessibility tree adapter (AccessKit).
//!
//! The core tree is cached while AccessKit is inactive. A screen reader's first
//! request receives a full tree synchronously; later frames send only dirty
//! nodes. Action requests return through the winit event-loop proxy so the
//! application never has to be `Send`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

use accesskit::{
    Action, ActionData, ActionRequest, Invalid, Live, Node, NodeId as AccessKitNodeId, Orientation,
    Rect, Role, TextPosition, TextSelection, Toggled, TreeId, TreeInfo, TreeUpdate,
};
use accesskit_winit::{Adapter, Event as AccessKitEvent, WindowEvent as AccessKitWindowEvent};
use rui_core::access::{
    AccessAction, AccessChecked, AccessInvalid, AccessLive, AccessNode, AccessOrientation,
    AccessRole, AccessTextSelection, AccessUpdate,
};
use rui_core::tree::NodeId;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

use crate::UserEvent;

const SYNTHETIC_ROOT: u64 = 0;

/// AccessKit adapter and the last complete core tree for one window.
pub(crate) struct AccessState {
    adapter: Adapter,
    tree: Arc<Mutex<AccessTree>>,
}

impl AccessState {
    /// Creates the adapter before the native window becomes visible.
    pub(crate) fn new(
        event_loop: &ActiveEventLoop,
        window: &Window,
        proxy: EventLoopProxy<UserEvent>,
        scale: f32,
    ) -> Self {
        let tree = Arc::new(Mutex::new(AccessTree::new(scale)));
        let activation = ActivationHandler {
            tree: Arc::clone(&tree),
            window_id: window.id(),
            proxy: proxy.clone(),
        };
        let adapter = Adapter::with_mixed_handlers(event_loop, window, activation, proxy);
        Self { adapter, tree }
    }

    fn lock(&self) -> MutexGuard<'_, AccessTree> {
        self.tree.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// Applies a core update and emits it only when a screen reader is active.
    pub(crate) fn update(&mut self, update: AccessUpdate) {
        let mut tree = self.tree.lock().unwrap_or_else(|error| error.into_inner());
        tree.apply(update);
        Self::push_pending(&mut self.adapter, &mut tree);
    }

    /// Re-emits physical bounds after a scale-factor change.
    pub(crate) fn scale_changed(&mut self, scale: f32) {
        let mut tree = self.tree.lock().unwrap_or_else(|error| error.into_inner());
        tree.set_scale(scale);
        Self::push_pending(&mut self.adapter, &mut tree);
    }

    /// Marks the next activation as requiring a full tree.
    pub(crate) fn deactivated(&mut self) {
        let mut tree = self.lock();
        tree.deactivated();
    }

    /// Marks the cache dirty so the next frame can answer an initial request.
    pub(crate) fn request_full_tree(&mut self) {
        let mut tree = self.lock();
        tree.full_pending = true;
    }

    /// Forwards a winit event before the application handles it.
    pub(crate) fn process_event(&mut self, window: &Window, event: &WindowEvent) {
        self.adapter.process_event(window, event);
    }

    fn push_pending(adapter: &mut Adapter, tree: &mut AccessTree) {
        if !tree.has_pending() {
            return;
        }
        let Some(root) = tree.root else {
            return;
        };
        adapter.update_if_active(|| tree.pending_update(root));
    }
}

struct ActivationHandler {
    tree: Arc<Mutex<AccessTree>>,
    window_id: WindowId,
    proxy: EventLoopProxy<UserEvent>,
}

impl accesskit::ActivationHandler for ActivationHandler {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        let mut tree = self.tree.lock().unwrap_or_else(|error| error.into_inner());
        tree.full_pending = true;
        tree.ensure_structure();
        let Some(root) = tree.root else {
            drop(tree);
            let event = access_event(self.window_id, AccessKitWindowEvent::InitialTreeRequested);
            let _ = self.proxy.send_event(UserEvent::AccessKit(event));
            return None;
        };
        Some(tree.full_update(root))
    }
}

/// Cached core nodes and the subset that AccessKit still needs.
///
/// `parents` and `roots` are maintained incrementally by [`AccessTree::apply`].
/// Ordinary updates therefore cost proportional to the changed nodes and edges,
/// whether or not a screen reader is active. Activation emits a full tree
/// without rescanning the structure; [`AccessTree::reconcile`] is reserved for
/// detected rootless cycles or inconsistent references.
///
/// The core producer contract is a valid forest: child IDs are unique within a
/// parent, parent claims do not conflict, and focus names a live node. Malformed
/// cyclic or contradictory input is outside that contract; only detected rootless
/// cycles and inconsistent references go through the defensive reconcile.
struct AccessTree {
    nodes: BTreeMap<NodeId, AccessNode>,
    /// Child-to-parent map, maintained incrementally by [`AccessTree::apply`].
    parents: BTreeMap<NodeId, NodeId>,
    /// Nodes without a parent, maintained incrementally by [`AccessTree::apply`].
    roots: BTreeSet<NodeId>,
    dirty: BTreeSet<NodeId>,
    root: Option<AccessKitNodeId>,
    root_children: Vec<NodeId>,
    synthetic_root: bool,
    focus: Option<NodeId>,
    focus_dirty: bool,
    scale: f32,
    full_pending: bool,
    /// Whether a full tree has been emitted and an empty tree needs a root.
    initialized: bool,
    /// Set when root membership changed and root metadata must be recomputed.
    roots_dirty: bool,
    /// Set when a cycle or dangling reference requires a full reconcile.
    needs_reconcile: bool,
    /// Node visits counted in test builds to prove incremental work.
    #[cfg(test)]
    visits: std::cell::Cell<usize>,
}

impl AccessTree {
    fn new(scale: f32) -> Self {
        Self {
            nodes: BTreeMap::new(),
            parents: BTreeMap::new(),
            roots: BTreeSet::new(),
            dirty: BTreeSet::new(),
            root: None,
            root_children: Vec::new(),
            synthetic_root: false,
            focus: None,
            focus_dirty: false,
            scale: sanitize_scale(scale),
            full_pending: true,
            initialized: false,
            roots_dirty: false,
            needs_reconcile: false,
            #[cfg(test)]
            visits: std::cell::Cell::new(0),
        }
    }

    /// Counts one visited node; only records in test builds.
    #[inline(always)]
    fn visit(&self) {
        #[cfg(test)]
        self.visits.set(self.visits.get() + 1);
    }

    fn apply(&mut self, update: AccessUpdate) {
        let mut root_touched = BTreeMap::new();
        let mut checks = BTreeSet::new();
        let mut removed_ids = BTreeSet::new();

        for mut node in update.nodes {
            let id = node.id;
            self.visit();
            let mut seen = BTreeSet::new();
            node.children.retain(|child| seen.insert(*child));
            let new_children: BTreeSet<NodeId> = node.children.iter().copied().collect();
            let mut dropped = Vec::new();
            if let Some(old) = self.nodes.get(&id) {
                for child in &old.children {
                    self.visit();
                    if !new_children.contains(child) {
                        dropped.push(*child);
                    }
                }
            }
            for child in dropped {
                if self.parents.get(&child) == Some(&id) {
                    self.parents.remove(&child);
                    if self.nodes.contains_key(&child) {
                        self.set_root_membership(child, true, &mut root_touched);
                    }
                    checks.insert(child);
                }
            }
            for child in &node.children {
                self.visit();
                if self.parents.get(child) != Some(&id) {
                    if *child == id {
                        self.needs_reconcile = true;
                    }
                    if let Some(old_parent) = self.parents.get(child).copied()
                        && old_parent != id
                    {
                        self.visit();
                        // Detach the edge from the old parent even when that
                        // parent is not part of this AccessUpdate.
                        if let Some(old_node) = self.nodes.get_mut(&old_parent) {
                            let old_len = old_node.children.len();
                            old_node.children.retain(|candidate| *candidate != *child);
                            if old_node.children.len() != old_len {
                                self.dirty.insert(old_parent);
                            }
                        }
                    }
                    self.parents.insert(*child, id);
                    self.set_root_membership(*child, false, &mut root_touched);
                    checks.insert(*child);
                }
            }

            let has_parent = self.parents.contains_key(&id);
            self.set_root_membership(id, !has_parent, &mut root_touched);
            checks.insert(id);
            self.dirty.insert(id);
            self.nodes.insert(id, node);
        }

        for id in update.removed {
            self.visit();
            removed_ids.insert(id);
            self.set_root_membership(id, false, &mut root_touched);
            if let Some(parent) = self.parents.remove(&id) {
                // Strip the removed child from the cached parent so emitted
                // updates never reference it, and re-emit the parent.
                if let Some(parent_node) = self.nodes.get_mut(&parent) {
                    parent_node.children.retain(|child| *child != id);
                }
                self.dirty.insert(parent);
            }
            if let Some(removed) = self.nodes.remove(&id) {
                for child in removed.children {
                    self.visit();
                    if self.parents.get(&child) == Some(&id) {
                        self.parents.remove(&child);
                        if self.nodes.contains_key(&child) {
                            self.set_root_membership(child, true, &mut root_touched);
                        }
                        checks.insert(child);
                    }
                }
            }
            self.dirty.remove(&id);
            if self.focus == Some(id) {
                self.focus = None;
                self.focus_dirty = true;
            }
        }

        for (id, was_root) in &root_touched {
            if *was_root != self.roots.contains(id) {
                self.roots_dirty = true;
                break;
            }
        }
        for child in checks {
            if removed_ids.contains(&child) {
                continue;
            }
            if let Some(parent) = self.parents.get(&child).copied()
                && (!self.nodes.contains_key(&child) || !self.nodes.contains_key(&parent))
            {
                self.needs_reconcile = true;
            }
        }

        for (id, bounds) in update.moved {
            self.visit();
            // A pure move changes no structure, only the stored bounds; the
            // node is re-emitted with them. The core only moves nodes it
            // published before, so a missing node is ignored.
            if let Some(node) = self.nodes.get_mut(&id) {
                node.bounds = bounds;
                self.dirty.insert(id);
            }
        }

        // A set focus wins over a clear when updates from two roots are merged.
        if update.focus_cleared {
            self.focus = None;
            self.focus_dirty = true;
        }
        if let Some(focus) = update.focus {
            self.focus = Some(focus);
            self.focus_dirty = true;
        }
        if self.focus.is_some_and(|id| !self.nodes.contains_key(&id)) {
            self.focus = None;
            self.focus_dirty = true;
        }
        self.ensure_structure();
    }

    fn set_root_membership(
        &mut self,
        id: NodeId,
        is_root: bool,
        touched: &mut BTreeMap<NodeId, bool>,
    ) {
        let was_root = self.roots.contains(&id);
        touched.entry(id).or_insert(was_root);
        if is_root {
            self.roots.insert(id);
        } else {
            self.roots.remove(&id);
        }
    }

    fn set_scale(&mut self, scale: f32) {
        let scale = sanitize_scale(scale);
        if self.scale == scale {
            return;
        }
        self.scale = scale;
        self.full_pending = true;
    }

    fn deactivated(&mut self) {
        self.full_pending = true;
    }

    fn has_pending(&self) -> bool {
        self.full_pending || self.focus_dirty || !self.dirty.is_empty()
    }

    fn pending_update(&mut self, root: AccessKitNodeId) -> TreeUpdate {
        self.ensure_structure();
        let root = self.root.unwrap_or(root);
        if self.full_pending || !self.initialized {
            self.full_update(root)
        } else {
            self.incremental_update(root)
        }
    }

    fn full_update(&mut self, root: AccessKitNodeId) -> TreeUpdate {
        self.ensure_structure();
        let root = self.root.unwrap_or(root);
        let mut nodes = Vec::with_capacity(self.nodes.len() + usize::from(self.synthetic_root));
        if self.synthetic_root {
            nodes.push((AccessKitNodeId(SYNTHETIC_ROOT), self.synthetic_node()));
        }
        for (id, node) in &self.nodes {
            self.visit();
            nodes.push((AccessKitNodeId(id.0), translate_node(node, self.scale)));
        }
        self.dirty.clear();
        self.focus_dirty = false;
        self.full_pending = false;
        self.initialized = true;
        TreeUpdate {
            nodes,
            tree: Some(TreeInfo::new(root)),
            tree_id: TreeId::ROOT,
            focus: self.focus.map_or(root, |id| AccessKitNodeId(id.0)),
        }
    }

    fn incremental_update(&mut self, root: AccessKitNodeId) -> TreeUpdate {
        self.ensure_structure();
        let root = self.root.unwrap_or(root);
        let nodes = self
            .dirty
            .iter()
            .filter_map(|id| {
                self.visit();
                self.nodes
                    .get(id)
                    .map(|node| (AccessKitNodeId(id.0), translate_node(node, self.scale)))
            })
            .collect();
        self.dirty.clear();
        self.focus_dirty = false;
        TreeUpdate {
            nodes,
            tree: None,
            tree_id: TreeId::ROOT,
            focus: self.focus.map_or(root, |id| AccessKitNodeId(id.0)),
        }
    }

    fn synthetic_node(&self) -> Node {
        let mut node = Node::new(Role::Window);
        node.set_label("rust-ui");
        node.set_children(
            self.root_children
                .iter()
                .map(|id| AccessKitNodeId(id.0))
                .collect::<Vec<_>>(),
        );
        node
    }

    /// Recomputes root metadata after root membership changes. A full
    /// reconcile runs only for detected cycles or dangling references.
    fn ensure_structure(&mut self) {
        if self.needs_reconcile {
            self.reconcile();
            return;
        }
        self.reconcile_roots();
        if self.roots.is_empty() && !self.nodes.is_empty() {
            // A parent cycle with no root is detectable without walking the
            // graph. Other cycles violate the core tree invariant.
            self.reconcile();
        }
    }

    fn reconcile_roots(&mut self) {
        if !self.roots_dirty {
            return;
        }
        self.roots_dirty = false;
        let roots: Vec<NodeId> = self.roots.iter().copied().collect();
        #[cfg(test)]
        self.visits.set(self.visits.get() + roots.len());

        let old_root = self.root;
        let old_children = self.root_children.clone();
        let old_synthetic = self.synthetic_root;
        let empty_emitted_tree = roots.is_empty() && self.nodes.is_empty() && self.initialized;
        self.synthetic_root = roots.len() > 1 || empty_emitted_tree;
        self.root_children = if self.synthetic_root {
            roots.clone()
        } else {
            Vec::new()
        };
        self.root = if self.synthetic_root {
            Some(AccessKitNodeId(SYNTHETIC_ROOT))
        } else {
            roots.first().map(|id| AccessKitNodeId(id.0))
        };
        if self.root != old_root
            || self.root_children != old_children
            || self.synthetic_root != old_synthetic
        {
            self.full_pending = true;
        }
    }

    fn reconcile(&mut self) {
        self.needs_reconcile = false;
        self.full_pending = true;

        let ids: BTreeSet<NodeId> = self.nodes.keys().copied().collect();
        let mut changed_parents = Vec::new();
        for (id, node) in &mut self.nodes {
            #[cfg(test)]
            self.visits.set(self.visits.get() + 1);
            let old_len = node.children.len();
            node.children.retain(|child| ids.contains(child));
            if node.children.len() != old_len {
                changed_parents.push(*id);
            }
        }
        self.dirty.extend(changed_parents);
        self.rebuild_parents();

        let mut roots: Vec<NodeId> = self
            .nodes
            .keys()
            .copied()
            .filter(|id| !self.parents.contains_key(id))
            .collect();
        #[cfg(test)]
        self.visits.set(self.visits.get() + self.nodes.len());
        if roots.is_empty() && !self.nodes.is_empty() {
            // Break a cycle at the lowest node ID, then discard any other
            // unreachable cyclic components below.
            let id = *self.nodes.keys().next().expect("nonempty tree");
            if let Some(parent) = self.parents.remove(&id) {
                if let Some(parent_node) = self.nodes.get_mut(&parent) {
                    parent_node.children.retain(|child| *child != id);
                }
                self.dirty.insert(parent);
            }
            roots.push(id);
        }

        let reachable = self.reachable(&roots);
        #[cfg(test)]
        let before = self.nodes.len();
        self.nodes.retain(|id, _| reachable.contains(id));
        self.dirty.retain(|id| reachable.contains(id));
        #[cfg(test)]
        self.visits.set(self.visits.get() + before);
        self.rebuild_parents();
        self.roots = self
            .nodes
            .keys()
            .copied()
            .filter(|id| !self.parents.contains_key(id))
            .collect();
        self.roots_dirty = true;
        self.focus = self.focus.filter(|id| self.nodes.contains_key(id));
        self.reconcile_roots();
    }

    fn rebuild_parents(&mut self) {
        let mut parents = BTreeMap::new();
        let ids: Vec<NodeId> = self.nodes.keys().copied().collect();
        for id in ids {
            self.visit();
            if let Some(node) = self.nodes.get(&id) {
                for child in &node.children {
                    // If invalid input names two parents, the lowest node ID
                    // wins and the other child reference is removed below.
                    parents.entry(*child).or_insert(id);
                }
            }
        }

        let mut changed_parents = Vec::new();
        for (id, node) in &mut self.nodes {
            #[cfg(test)]
            self.visits.set(self.visits.get() + 1);
            let old_len = node.children.len();
            let mut seen = BTreeSet::new();
            node.children
                .retain(|child| parents.get(child) == Some(id) && seen.insert(*child));
            if node.children.len() != old_len {
                changed_parents.push(*id);
            }
        }
        self.dirty.extend(changed_parents);
        self.parents = parents;
    }

    fn reachable(&self, roots: &[NodeId]) -> BTreeSet<NodeId> {
        let mut reachable = BTreeSet::new();
        let mut stack: Vec<NodeId> = roots.iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            self.visit();
            if !reachable.insert(id) {
                continue;
            }
            if let Some(node) = self.nodes.get(&id) {
                stack.extend(node.children.iter().rev().copied());
            }
        }
        reachable
    }
}

fn sanitize_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

fn translate_role(role: AccessRole) -> Role {
    match role {
        AccessRole::Generic => Role::GenericContainer,
        AccessRole::Application => Role::Application,
        AccessRole::Window => Role::Window,
        AccessRole::Button => Role::Button,
        AccessRole::Checkbox => Role::CheckBox,
        AccessRole::Radio => Role::RadioButton,
        AccessRole::RadioGroup => Role::RadioGroup,
        AccessRole::Switch => Role::Switch,
        AccessRole::Slider => Role::Slider,
        AccessRole::TextInput => Role::TextInput,
        AccessRole::MultilineTextInput => Role::MultilineTextInput,
        AccessRole::Link => Role::Link,
        AccessRole::Image => Role::Image,
        AccessRole::Heading => Role::Heading,
        AccessRole::List => Role::List,
        AccessRole::ListItem => Role::ListItem,
        AccessRole::Table => Role::Table,
        AccessRole::Row => Role::Row,
        AccessRole::Cell => Role::Cell,
        AccessRole::ColumnHeader => Role::ColumnHeader,
        AccessRole::RowHeader => Role::RowHeader,
        AccessRole::Tree => Role::Tree,
        AccessRole::TreeItem => Role::TreeItem,
        AccessRole::Menu => Role::Menu,
        AccessRole::MenuBar => Role::MenuBar,
        AccessRole::MenuItem => Role::MenuItem,
        AccessRole::MenuItemCheckbox => Role::MenuItemCheckBox,
        AccessRole::MenuItemRadio => Role::MenuItemRadio,
        AccessRole::Dialog => Role::Dialog,
        AccessRole::AlertDialog => Role::AlertDialog,
        AccessRole::Tooltip => Role::Tooltip,
        AccessRole::TabList => Role::TabList,
        AccessRole::Tab => Role::Tab,
        AccessRole::TabPanel => Role::TabPanel,
        AccessRole::ComboBox => Role::ComboBox,
        AccessRole::ListBox => Role::ListBox,
        AccessRole::Option => Role::ListBoxOption,
        AccessRole::ProgressIndicator => Role::ProgressIndicator,
        AccessRole::ScrollBar => Role::ScrollBar,
        // AccessKit has no separate Separator role; both map to Splitter.
        AccessRole::Separator | AccessRole::Splitter => Role::Splitter,
        AccessRole::Group => Role::Group,
        AccessRole::Region => Role::Region,
        AccessRole::Status => Role::Status,
        AccessRole::Alert => Role::Alert,
        AccessRole::Document => Role::Document,
        AccessRole::Paragraph => Role::Paragraph,
        AccessRole::StaticText => Role::Label,
        AccessRole::TextRun => Role::TextRun,
    }
}

fn translate_action(action: &AccessAction) -> Action {
    match action {
        AccessAction::Click | AccessAction::Toggle => Action::Click,
        AccessAction::Focus => Action::Focus,
        AccessAction::Blur => Action::Blur,
        AccessAction::Increment => Action::Increment,
        AccessAction::Decrement => Action::Decrement,
        AccessAction::SetValue(_) => Action::SetValue,
        AccessAction::SetNumericValue(_) => Action::SetValue,
        AccessAction::ReplaceSelectedText(_) => Action::ReplaceSelectedText,
        AccessAction::SetTextSelection(_) => Action::SetTextSelection,
        AccessAction::ScrollUp => Action::ScrollUp,
        AccessAction::ScrollDown => Action::ScrollDown,
        AccessAction::Expand => Action::Expand,
        AccessAction::Collapse => Action::Collapse,
    }
}

fn translate_node(source: &AccessNode, scale: f32) -> Node {
    let mut node = Node::new(translate_role(source.role));
    if let Some(label) = &source.label {
        node.set_label(label.as_str());
    }
    if let Some(description) = &source.description {
        node.set_description(description.as_str());
    }
    if !source.obscured
        && let Some(value) = &source.value
    {
        node.set_value(value.as_str());
    }
    if let Some(numeric_value) = source.numeric_value {
        node.set_numeric_value(numeric_value);
    }
    if let Some(min) = source.min_numeric_value {
        node.set_min_numeric_value(min);
    }
    if let Some(max) = source.max_numeric_value {
        node.set_max_numeric_value(max);
    }
    if let Some(step) = source.numeric_value_step {
        node.set_numeric_value_step(step);
    }
    if let Some(jump) = source.numeric_value_jump {
        node.set_numeric_value_jump(jump);
    }
    if let Some(orientation) = source.orientation {
        node.set_orientation(match orientation {
            AccessOrientation::Horizontal => Orientation::Horizontal,
            AccessOrientation::Vertical => Orientation::Vertical,
        });
    }
    // ARIA role defaults: `status` is polite, `alert` is assertive. AccessKit
    // getters return `None` when unset and consumers inherit `Live::Off` from
    // the parent, so the defaults must be set explicitly.
    let live = source.live.or(match source.role {
        AccessRole::Status => Some(AccessLive::Polite),
        AccessRole::Alert => Some(AccessLive::Assertive),
        _ => None,
    });
    if let Some(live) = live {
        node.set_live(match live {
            AccessLive::Off => Live::Off,
            AccessLive::Polite => Live::Polite,
            AccessLive::Assertive => Live::Assertive,
        });
    }
    if source.modal {
        node.set_modal();
    }
    let scale = f64::from(sanitize_scale(scale));
    node.set_bounds(Rect {
        x0: f64::from(source.bounds.origin.x) * scale,
        y0: f64::from(source.bounds.origin.y) * scale,
        x1: f64::from(source.bounds.origin.x + source.bounds.size.width) * scale,
        y1: f64::from(source.bounds.origin.y + source.bounds.size.height) * scale,
    });
    if source.disabled {
        node.set_disabled();
    }
    if let Some(invalid) = source.invalid {
        node.set_invalid(match invalid {
            AccessInvalid::True => Invalid::True,
            AccessInvalid::Grammar => Invalid::Grammar,
            AccessInvalid::Spelling => Invalid::Spelling,
        });
    }
    if let Some(expanded) = source.expanded {
        node.set_expanded(expanded);
    }
    if let Some(selected) = source.selected {
        node.set_selected(selected);
    }
    if let Some(checked) = source.checked {
        node.set_toggled(match checked {
            AccessChecked::False => Toggled::False,
            AccessChecked::True => Toggled::True,
            AccessChecked::Mixed => Toggled::Mixed,
        });
    }
    if let Some(test_id) = &source.test_id {
        node.set_author_id(test_id.as_str());
    }
    for action in &source.actions {
        node.add_action(translate_action(action));
    }
    if !source.obscured
        && let Some(selection) = source.text_selection
    {
        node.set_text_selection(translate_text_selection(selection));
    }
    if !source.obscured && !source.character_lengths.is_empty() {
        node.set_character_lengths(source.character_lengths.clone());
        if !source.word_starts.is_empty() {
            node.set_word_starts(source.word_starts.clone());
        }
        // Positions and widths are logical pixels like the bounds, so they
        // scale with the same factor.
        if !source.character_positions.is_empty() {
            node.set_character_positions(
                source
                    .character_positions
                    .iter()
                    .map(|position| (f64::from(*position) * scale) as f32)
                    .collect::<Vec<_>>(),
            );
        }
        if !source.character_widths.is_empty() {
            node.set_character_widths(
                source
                    .character_widths
                    .iter()
                    .map(|width| (f64::from(*width) * scale) as f32)
                    .collect::<Vec<_>>(),
            );
        }
    }
    node.set_children(
        source
            .children
            .iter()
            .map(|id| AccessKitNodeId(id.0))
            .collect::<Vec<_>>(),
    );
    node
}

fn translate_text_selection(selection: AccessTextSelection) -> TextSelection {
    fn position(position: rui_core::access::AccessTextPosition) -> TextPosition {
        TextPosition {
            node: AccessKitNodeId(position.node.0),
            character_index: position.character_index,
        }
    }
    TextSelection {
        anchor: position(selection.anchor),
        focus: position(selection.focus),
    }
}

/// Translates one AccessKit request into the core action and its original target.
pub(crate) fn translate_action_request(
    request: &ActionRequest,
    nodes: &BTreeMap<NodeId, AccessNode>,
) -> Option<(NodeId, AccessAction)> {
    if request.target_tree != TreeId::ROOT {
        return None;
    }
    let target = NodeId(request.target_node.0);
    let action = match request.action {
        Action::Click => {
            let toggle = nodes
                .get(&target)
                .is_some_and(|node| node.actions.contains(&AccessAction::Toggle));
            if toggle {
                AccessAction::Toggle
            } else {
                AccessAction::Click
            }
        }
        Action::Focus => AccessAction::Focus,
        Action::Blur => AccessAction::Blur,
        Action::Collapse => AccessAction::Collapse,
        Action::Expand => AccessAction::Expand,
        Action::Decrement => AccessAction::Decrement,
        Action::Increment => AccessAction::Increment,
        Action::ReplaceSelectedText => match request.data.as_ref()? {
            ActionData::Value(value) => AccessAction::ReplaceSelectedText(value.to_string()),
            _ => return None,
        },
        Action::ScrollDown => AccessAction::ScrollDown,
        Action::ScrollUp => AccessAction::ScrollUp,
        Action::SetTextSelection => match request.data.as_ref()? {
            ActionData::SetTextSelection(selection) => {
                AccessAction::SetTextSelection(translate_core_text_selection(selection))
            }
            _ => return None,
        },
        Action::SetValue => match request.data.as_ref()? {
            ActionData::Value(value) => AccessAction::SetValue(value.to_string()),
            ActionData::NumericValue(value) => AccessAction::SetNumericValue(*value),
            _ => return None,
        },
        _ => return None,
    };
    Some((target, action))
}

fn translate_core_text_selection(selection: &TextSelection) -> AccessTextSelection {
    fn position(position: TextPosition) -> rui_core::access::AccessTextPosition {
        rui_core::access::AccessTextPosition::new(NodeId(position.node.0), position.character_index)
    }
    AccessTextSelection::new(position(selection.anchor), position(selection.focus))
}

/// Returns the shared cache for action translation on the event-loop thread.
pub(crate) fn action_target(
    state: &AccessState,
    request: &ActionRequest,
) -> Option<(NodeId, AccessAction)> {
    let tree = state.lock();
    translate_action_request(request, &tree.nodes)
}

/// Builds an AccessKit event for the parent event loop.
pub(crate) fn access_event(window_id: WindowId, event: AccessKitWindowEvent) -> AccessKitEvent {
    AccessKitEvent {
        window_id,
        window_event: event,
    }
}

#[cfg(test)]
mod tests {
    use accesskit::{ActionData, TreeId};
    use rui_core::geom::Rect as CoreRect;

    use super::*;

    fn request(action: Action, data: Option<ActionData>) -> ActionRequest {
        ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node: AccessKitNodeId(7),
            data,
        }
    }

    #[test]
    fn table_tree_and_splitter_roles_translate_to_accesskit() {
        assert_eq!(translate_role(AccessRole::Table), Role::Table);
        assert_eq!(translate_role(AccessRole::Row), Role::Row);
        assert_eq!(translate_role(AccessRole::Cell), Role::Cell);
        assert_eq!(translate_role(AccessRole::ColumnHeader), Role::ColumnHeader);
        assert_eq!(translate_role(AccessRole::RowHeader), Role::RowHeader);
        assert_eq!(translate_role(AccessRole::Tree), Role::Tree);
        assert_eq!(translate_role(AccessRole::TreeItem), Role::TreeItem);
        assert_eq!(translate_role(AccessRole::Separator), Role::Splitter);
        assert_eq!(translate_role(AccessRole::Splitter), Role::Splitter);
    }

    #[test]
    fn roles_actions_bounds_and_text_properties_are_translated() {
        let mut source = AccessNode::new(NodeId(7), AccessRole::Checkbox)
            .with_label("Save")
            .with_description("Stores the document");
        source.value = Some(String::from("draft"));
        source.bounds = CoreRect::new(1.0, 2.0, 3.0, 4.0);
        source.disabled = true;
        source.expanded = Some(false);
        source.selected = Some(true);
        source.checked = Some(AccessChecked::Mixed);
        source.test_id = Some(String::from("save"));
        source.actions = vec![AccessAction::Toggle, AccessAction::Focus];
        source.children = vec![NodeId(8)];
        source.character_lengths = vec![1, 3];
        let caret = rui_core::access::AccessTextPosition::new(NodeId(8), 1);
        source.text_selection = Some(AccessTextSelection::new(caret, caret));

        let node = translate_node(&source, 2.0);
        assert_eq!(node.role(), Role::CheckBox);
        assert_eq!(node.label(), Some("Save"));
        assert_eq!(node.description(), Some("Stores the document"));
        assert_eq!(node.value(), Some("draft"));
        assert_eq!(
            node.bounds(),
            Some(Rect {
                x0: 2.0,
                y0: 4.0,
                x1: 8.0,
                y1: 12.0
            })
        );
        assert!(node.is_disabled());
        assert_eq!(node.is_expanded(), Some(false));
        assert_eq!(node.is_selected(), Some(true));
        assert_eq!(node.toggled(), Some(Toggled::Mixed));
        assert_eq!(node.author_id(), Some("save"));
        assert!(node.supports_action(Action::Click));
        assert!(node.supports_action(Action::Focus));
        assert_eq!(node.children(), &[AccessKitNodeId(8)]);
        assert_eq!(node.character_lengths(), &[1, 3]);
        assert_eq!(
            node.text_selection()
                .map(|selection| selection.anchor.character_index),
            Some(1)
        );
    }

    #[test]
    fn invalid_state_maps_to_accesskit_invalid() {
        for (invalid, expected) in [
            (AccessInvalid::True, Invalid::True),
            (AccessInvalid::Grammar, Invalid::Grammar),
            (AccessInvalid::Spelling, Invalid::Spelling),
        ] {
            let mut source = AccessNode::new(NodeId(7), AccessRole::TextInput);
            source.invalid = Some(invalid);
            assert_eq!(translate_node(&source, 1.0).invalid(), Some(expected));
        }
        let source = AccessNode::new(NodeId(7), AccessRole::TextInput);
        assert_eq!(translate_node(&source, 1.0).invalid(), None);

        // Incremental tree updates propagate invalid transitions to AccessKit.
        let mut tree = AccessTree::new(1.0);
        let mut root = AccessNode::new(NodeId(1), AccessRole::Window);
        root.children = vec![NodeId(7)];
        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: vec![root, AccessNode::new(NodeId(7), AccessRole::TextInput)],
            removed: Vec::new(),
            focus: None,
            focus_cleared: false,
        });
        let initial = tree.full_update(AccessKitNodeId(1));
        assert_eq!(
            initial
                .nodes
                .iter()
                .find(|(id, _)| *id == AccessKitNodeId(7))
                .expect("field node")
                .1
                .invalid(),
            None
        );

        let mut invalid_field = AccessNode::new(NodeId(7), AccessRole::TextInput);
        invalid_field.invalid = Some(AccessInvalid::True);
        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: vec![invalid_field],
            removed: Vec::new(),
            focus: None,
            focus_cleared: false,
        });
        let updated = tree.incremental_update(AccessKitNodeId(1));
        assert_eq!(
            updated
                .nodes
                .iter()
                .find(|(id, _)| *id == AccessKitNodeId(7))
                .expect("updated field node")
                .1
                .invalid(),
            Some(Invalid::True)
        );
    }

    #[test]
    fn apply_moves_updates_stored_bounds_and_reemits_the_node() {
        let mut tree = AccessTree::new(1.0);
        let mut root = AccessNode::new(NodeId(1), AccessRole::Window);
        root.children = vec![NodeId(2)];
        let mut child = AccessNode::new(NodeId(2), AccessRole::Button).with_label("Move");
        child.bounds = CoreRect::new(0.0, 0.0, 10.0, 10.0);
        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: vec![root, child],
            removed: Vec::new(),
            focus: None,
            focus_cleared: false,
        });
        let _ = tree.full_update(AccessKitNodeId(1));

        tree.apply(AccessUpdate {
            moved: vec![(NodeId(2), CoreRect::new(0.0, 40.0, 10.0, 10.0))],
            nodes: Vec::new(),
            removed: Vec::new(),
            focus: None,
            focus_cleared: false,
        });
        // The stored node keeps its data and takes the new bounds.
        let stored = tree.nodes.get(&NodeId(2)).expect("stored child");
        assert_eq!(stored.bounds, CoreRect::new(0.0, 40.0, 10.0, 10.0));
        assert_eq!(stored.label.as_deref(), Some("Move"));
        // The move re-emits the node with the new bounds.
        let updated = tree.incremental_update(AccessKitNodeId(1));
        let emitted = updated
            .nodes
            .iter()
            .find(|(id, _)| *id == AccessKitNodeId(2))
            .expect("the moved node is re-emitted");
        assert_eq!(
            emitted.1.bounds(),
            Some(Rect {
                x0: 0.0,
                y0: 40.0,
                x1: 10.0,
                y1: 50.0
            })
        );
        assert_eq!(emitted.1.label(), Some("Move"));
        // A move for a node the tree does not hold is ignored.
        tree.apply(AccessUpdate {
            moved: vec![(NodeId(9), CoreRect::new(0.0, 0.0, 1.0, 1.0))],
            nodes: Vec::new(),
            removed: Vec::new(),
            focus: None,
            focus_cleared: false,
        });
        assert!(!tree.nodes.contains_key(&NodeId(9)));
    }

    #[test]
    fn obscured_text_exposes_neither_value_nor_selection() {
        let mut source = AccessNode::new(NodeId(7), AccessRole::TextInput).with_label("Password");
        source.obscured = true;
        source.value = Some(String::from("secret"));
        source.editor_selection = Some(rui_core::traits::TextSelection::new(0, 6));
        let caret = rui_core::access::AccessTextPosition::new(NodeId(8), 0);
        source.text_selection = Some(AccessTextSelection::new(caret, caret));
        source.character_lengths = vec![6];

        let node = translate_node(&source, 1.0);
        assert_eq!(node.role(), Role::TextInput);
        assert_eq!(node.label(), Some("Password"));
        assert_eq!(node.value(), None);
        assert_eq!(node.text_selection(), None);
        assert!(node.character_lengths().is_empty());
    }

    #[test]
    fn text_runs_publish_character_metrics_and_selection() {
        // The pipeline publishes runs under a synthetic identifier: the
        // highest bit is free because tree ids pack a slot and a generation.
        let run_id = NodeId((1 << 63) | 7);
        let mut run = AccessNode::new(run_id, AccessRole::TextRun);
        run.value = Some(String::from("hello world"));
        run.character_lengths = vec![1; 11];
        run.word_starts = vec![0, 6];
        run.character_positions = (0..11).map(|index| index as f32 * 8.0).collect();
        run.character_widths = vec![8.0; 11];

        let mut field = AccessNode::new(NodeId(7), AccessRole::TextInput);
        field.value = Some(String::from("hello world"));
        field.editor_selection = Some(rui_core::traits::TextSelection::new(0, 5));
        field.text_selection = Some(AccessTextSelection::new(
            rui_core::access::AccessTextPosition::new(run_id, 0),
            rui_core::access::AccessTextPosition::new(run_id, 5),
        ));
        field.children = vec![run_id];

        let node = translate_node(&run, 1.0);
        assert_eq!(node.role(), Role::TextRun);
        assert_eq!(node.value(), Some("hello world"));
        assert_eq!(node.character_lengths(), &[1; 11]);
        assert_eq!(node.word_starts(), &[0, 6]);
        assert_eq!(node.character_widths(), Some(&[8.0; 11][..]));
        assert_eq!(node.character_positions().map(<[f32]>::len), Some(11));
        assert_eq!(node.character_positions().map(|list| list[1]), Some(8.0));

        let field_node = translate_node(&field, 1.0);
        let selection = field_node.text_selection().expect("selection");
        assert_eq!(selection.anchor.node, AccessKitNodeId(run_id.0));
        assert_eq!(selection.anchor.character_index, 0);
        assert_eq!(selection.focus.character_index, 5);
        assert_eq!(field_node.children(), &[AccessKitNodeId(run_id.0)]);

        // A full update carries the run as a child of the field.
        let mut tree = AccessTree::new(1.0);
        let mut root = AccessNode::new(NodeId(1), AccessRole::Window);
        root.children = vec![NodeId(7)];
        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: vec![root, field, run.clone()],
            ..AccessUpdate::default()
        });
        let update = tree.full_update(AccessKitNodeId(1));
        let published = update
            .nodes
            .iter()
            .find(|(id, _)| *id == AccessKitNodeId(run_id.0))
            .expect("published run")
            .1
            .clone();
        assert_eq!(published.word_starts(), &[0, 6]);

        // Obscured fields keep the metrics private.
        let mut obscured = run;
        obscured.obscured = true;
        let node = translate_node(&obscured, 1.0);
        assert!(node.character_lengths().is_empty());
        assert!(node.word_starts().is_empty());
        assert_eq!(node.character_positions(), None);
        assert_eq!(node.character_widths(), None);
    }

    #[test]
    fn character_metrics_scale_with_the_window_scale_factor() {
        let run_id = NodeId((1 << 63) | 7);
        let mut run = AccessNode::new(run_id, AccessRole::TextRun);
        run.value = Some(String::from("ab"));
        run.character_lengths = vec![1, 1];
        run.character_positions = vec![4.0, 12.0];
        run.character_widths = vec![8.0, 8.0];

        let node = translate_node(&run, 2.0);
        assert_eq!(node.character_positions().map(|list| list[0]), Some(8.0));
        assert_eq!(node.character_positions().map(|list| list[1]), Some(24.0));
        assert_eq!(node.character_widths(), Some(&[16.0, 16.0][..]));
        // Lengths and word starts are indices, not coordinates: unscaled.
        assert_eq!(node.character_lengths(), &[1, 1]);
    }

    #[test]
    fn requests_keep_their_target_and_action_data() {
        let mut nodes = BTreeMap::new();
        let mut checkbox = AccessNode::new(NodeId(7), AccessRole::Checkbox);
        checkbox.actions = vec![AccessAction::Toggle];
        nodes.insert(NodeId(7), checkbox);
        assert_eq!(
            translate_action_request(&request(Action::Click, None), &nodes),
            Some((NodeId(7), AccessAction::Toggle))
        );
        assert_eq!(
            translate_action_request(
                &request(
                    Action::SetValue,
                    Some(ActionData::Value(Box::from("hello")))
                ),
                &nodes,
            ),
            Some((NodeId(7), AccessAction::SetValue(String::from("hello"))))
        );
        assert_eq!(
            translate_action_request(
                &request(Action::SetValue, Some(ActionData::NumericValue(2.0))),
                &nodes,
            ),
            Some((NodeId(7), AccessAction::SetNumericValue(2.0)))
        );
    }

    #[test]
    fn text_selection_requests_use_grapheme_indices() {
        let selection = TextSelection {
            anchor: TextPosition {
                node: AccessKitNodeId(8),
                character_index: 2,
            },
            focus: TextPosition {
                node: AccessKitNodeId(8),
                character_index: 5,
            },
        };
        let (_, action) = translate_action_request(
            &request(
                Action::SetTextSelection,
                Some(ActionData::SetTextSelection(selection)),
            ),
            &BTreeMap::new(),
        )
        .unwrap();
        let AccessAction::SetTextSelection(selection) = action else {
            panic!("expected text selection");
        };
        assert_eq!(selection.anchor.node, NodeId(8));
        assert_eq!(selection.anchor.character_index, 2);
        assert_eq!(selection.focus.character_index, 5);
    }

    #[test]
    fn incremental_cache_reemit_parents_and_clears_focus() {
        let mut tree = AccessTree::new(1.0);
        let mut root = AccessNode::new(NodeId(1), AccessRole::Window);
        root.children = vec![NodeId(2)];
        let child = AccessNode::new(NodeId(2), AccessRole::Button);
        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: vec![root, child],
            removed: Vec::new(),
            focus: Some(NodeId(2)),
            focus_cleared: false,
        });
        let initial = tree.full_update(AccessKitNodeId(1));
        assert_eq!(initial.nodes.len(), 2);
        assert_eq!(initial.focus, AccessKitNodeId(2));

        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: Vec::new(),
            removed: vec![NodeId(2)],
            focus: None,
            focus_cleared: true,
        });
        let update = tree.incremental_update(AccessKitNodeId(1));
        assert_eq!(update.nodes.len(), 1);
        assert_eq!(update.nodes[0].0, AccessKitNodeId(1));
        assert!(update.nodes[0].1.children().is_empty());
        assert_eq!(update.focus, AccessKitNodeId(1));
    }

    #[test]
    fn merged_idle_overlay_clear_reaches_accesskit_and_set_focus_wins() {
        let mut tree = AccessTree::new(1.0);
        let mut root = AccessNode::new(NodeId(1), AccessRole::Window);
        root.children = vec![NodeId(2)];
        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: vec![root, AccessNode::new(NodeId(2), AccessRole::Button)],
            removed: Vec::new(),
            focus: Some(NodeId(2)),
            focus_cleared: false,
        });
        let _ = tree.full_update(AccessKitNodeId(1));

        // This is the merged shape when the main root clears and the overlay is idle.
        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: Vec::new(),
            removed: Vec::new(),
            focus: None,
            focus_cleared: true,
        });
        let update = tree.incremental_update(AccessKitNodeId(1));
        assert_eq!(update.focus, AccessKitNodeId(1));

        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: Vec::new(),
            removed: Vec::new(),
            focus: Some(NodeId(2)),
            focus_cleared: true,
        });
        assert_eq!(tree.focus, Some(NodeId(2)));
    }

    #[test]
    fn node_generation_bits_survive_node_and_action_mapping() {
        let id = NodeId((9_u64 << 32) | 7);
        let child = NodeId((11_u64 << 32) | 8);
        let mut source = AccessNode::new(id, AccessRole::Button);
        source.children = vec![child];
        let node = translate_node(&source, 1.0);
        assert_eq!(node.children(), &[AccessKitNodeId(child.0)]);

        let mut nodes = BTreeMap::new();
        nodes.insert(id, source);
        let mut request = request(Action::Focus, None);
        request.target_node = AccessKitNodeId(id.0);
        assert_eq!(
            translate_action_request(&request, &nodes),
            Some((id, AccessAction::Focus))
        );
    }

    #[test]
    fn late_activation_rebuilds_a_complete_current_tree() {
        let mut tree = AccessTree::new(1.0);
        let mut root = AccessNode::new(NodeId(1), AccessRole::Window);
        root.children = vec![NodeId(2), NodeId(3)];
        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: vec![
                root,
                AccessNode::new(NodeId(2), AccessRole::Button),
                AccessNode::new(NodeId(3), AccessRole::StaticText),
            ],
            removed: Vec::new(),
            focus: Some(NodeId(2)),
            focus_cleared: false,
        });
        let _ = tree.full_update(AccessKitNodeId(1));
        tree.deactivated();

        let mut root = AccessNode::new(NodeId(1), AccessRole::Window).with_label("current");
        root.children = vec![NodeId(3), NodeId(4)];
        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: vec![root, AccessNode::new(NodeId(4), AccessRole::Button)],
            removed: vec![NodeId(2)],
            focus: None,
            focus_cleared: true,
        });

        let update = tree.full_update(AccessKitNodeId(1));
        assert_eq!(update.nodes.len(), 3);
        assert!(!update.nodes.iter().any(|(id, _)| *id == AccessKitNodeId(2)));
        assert_eq!(update.focus, AccessKitNodeId(1));
        assert_eq!(update.tree.map(|tree| tree.root), Some(AccessKitNodeId(1)));
        let root = update
            .nodes
            .iter()
            .find(|(id, _)| *id == AccessKitNodeId(1))
            .map(|(_, node)| node)
            .unwrap();
        assert_eq!(root.label(), Some("current"));
        assert_eq!(root.children(), &[AccessKitNodeId(3), AccessKitNodeId(4)]);
    }

    #[test]
    fn multiple_roots_get_a_synthetic_window() {
        let mut tree = AccessTree::new(1.0);
        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: vec![
                AccessNode::new(NodeId(1), AccessRole::Document),
                AccessNode::new(NodeId(2), AccessRole::Document),
            ],
            removed: Vec::new(),
            focus: None,
            focus_cleared: false,
        });
        assert!(tree.synthetic_root);
        let update = tree.full_update(AccessKitNodeId(SYNTHETIC_ROOT));
        assert_eq!(update.nodes.len(), 3);
        assert_eq!(update.tree.map(|tree| tree.root), Some(AccessKitNodeId(0)));
        assert_eq!(
            update.nodes[0].1.children(),
            &[AccessKitNodeId(1), AccessKitNodeId(2)]
        );
    }

    #[test]
    fn static_text_uses_value_not_label() {
        // AccessKit reads the text of a Role::Label node from `value`, not
        // `label` (see the accesskit Node::label property documentation).
        let mut source = AccessNode::new(NodeId(7), AccessRole::StaticText);
        source.value = Some(String::from("Hello"));
        let node = translate_node(&source, 1.0);
        assert_eq!(node.role(), Role::Label);
        assert_eq!(node.value(), Some("Hello"));
        assert_eq!(node.label(), None, "static text must not carry a label");

        // An explicit accessible name stays on `label` next to the value.
        let mut named = AccessNode::new(NodeId(8), AccessRole::StaticText);
        named.label = Some(String::from("Greeting"));
        named.value = Some(String::from("Hello"));
        let node = translate_node(&named, 1.0);
        assert_eq!(node.role(), Role::Label);
        assert_eq!(node.label(), Some("Greeting"));
        assert_eq!(node.value(), Some("Hello"));
    }

    #[test]
    fn numeric_range_orientation_live_and_modal_are_translated() {
        let mut slider = AccessNode::new(NodeId(7), AccessRole::Slider);
        slider.value = Some(String::from("30"));
        slider.numeric_value = Some(30.0);
        slider.min_numeric_value = Some(0.0);
        slider.max_numeric_value = Some(100.0);
        slider.numeric_value_step = Some(5.0);
        slider.numeric_value_jump = Some(25.0);
        slider.orientation = Some(AccessOrientation::Horizontal);
        slider.actions = vec![AccessAction::SetNumericValue(30.0)];
        let node = translate_node(&slider, 1.0);
        assert_eq!(node.role(), Role::Slider);
        assert_eq!(node.value(), Some("30"));
        assert_eq!(node.numeric_value(), Some(30.0));
        assert_eq!(node.min_numeric_value(), Some(0.0));
        assert_eq!(node.max_numeric_value(), Some(100.0));
        assert_eq!(node.numeric_value_step(), Some(5.0));
        assert_eq!(node.numeric_value_jump(), Some(25.0));
        assert_eq!(node.orientation(), Some(Orientation::Horizontal));
        assert!(node.supports_action(Action::SetValue));

        let mut vertical = AccessNode::new(NodeId(8), AccessRole::Slider);
        vertical.orientation = Some(AccessOrientation::Vertical);
        assert_eq!(
            translate_node(&vertical, 1.0).orientation(),
            Some(Orientation::Vertical)
        );

        // ARIA role defaults for live regions, with explicit overrides.
        let status = translate_node(&AccessNode::new(NodeId(9), AccessRole::Status), 1.0);
        assert_eq!(status.live(), Some(Live::Polite));
        let alert = translate_node(&AccessNode::new(NodeId(10), AccessRole::Alert), 1.0);
        assert_eq!(alert.live(), Some(Live::Assertive));
        let mut quiet = AccessNode::new(NodeId(11), AccessRole::Status);
        quiet.live = Some(AccessLive::Off);
        assert_eq!(translate_node(&quiet, 1.0).live(), Some(Live::Off));
        let mut polite = AccessNode::new(NodeId(12), AccessRole::Alert);
        polite.live = Some(AccessLive::Polite);
        assert_eq!(translate_node(&polite, 1.0).live(), Some(Live::Polite));
        let plain = translate_node(&AccessNode::new(NodeId(13), AccessRole::Generic), 1.0);
        assert_eq!(plain.live(), None);

        // aria-modal maps to the AccessKit modal flag on dialogs.
        let mut dialog = AccessNode::new(NodeId(14), AccessRole::Dialog);
        dialog.modal = true;
        assert!(translate_node(&dialog, 1.0).is_modal());
        let plain_dialog = translate_node(&AccessNode::new(NodeId(15), AccessRole::Dialog), 1.0);
        assert!(!plain_dialog.is_modal());
    }

    #[test]
    fn apply_visits_scale_with_the_change_not_the_tree_size() {
        const N: u64 = 10_000;
        let mut tree = AccessTree::new(1.0);
        // A chain keeps every node degree at one.
        let mut nodes = Vec::with_capacity(N as usize);
        for index in 1..=N {
            let mut node = AccessNode::new(NodeId(index), AccessRole::Generic);
            if index < N {
                node.children = vec![NodeId(index + 1)];
            }
            nodes.push(node);
        }
        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes,
            removed: Vec::new(),
            focus: None,
            focus_cleared: false,
        });
        assert_eq!(tree.nodes.len(), N as usize);
        // Establish the root once, then count visits from zero.
        tree.ensure_structure();
        assert_eq!(tree.root, Some(AccessKitNodeId(1)));
        tree.visits.set(0);

        // A label change on the leaf visits only that node while no screen
        // reader is active; no full reconcile runs.
        let leaf = AccessNode::new(NodeId(N), AccessRole::Generic).with_label("leaf");
        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: vec![leaf],
            removed: Vec::new(),
            focus: None,
            focus_cleared: false,
        });
        assert!(tree.visits.get() <= 4, "visits: {}", tree.visits.get());
        assert!(!tree.roots_dirty, "a label change does not move a root");
        assert!(!tree.needs_reconcile);

        // Adding a second root updates the root metadata incrementally.
        tree.visits.set(0);
        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: vec![AccessNode::new(NodeId(N + 1), AccessRole::Generic)],
            removed: Vec::new(),
            focus: None,
            focus_cleared: false,
        });
        assert!(tree.visits.get() <= 16, "visits: {}", tree.visits.get());
        assert!(!tree.roots_dirty);
        assert!(!tree.needs_reconcile);
        assert_eq!(tree.root, Some(AccessKitNodeId(SYNTHETIC_ROOT)));
        assert!(tree.synthetic_root);

        // Removing it again stays proportional as well.
        tree.visits.set(0);
        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: Vec::new(),
            removed: vec![NodeId(N + 1)],
            focus: None,
            focus_cleared: false,
        });
        assert!(tree.visits.get() <= 32, "visits: {}", tree.visits.get());

        // Activation emits the complete current tree without a reconcile.
        tree.full_pending = true;
        tree.visits.set(0);
        let update = tree.pending_update(AccessKitNodeId(1));
        assert_eq!(update.nodes.len(), N as usize);
        assert!(
            tree.visits.get() >= N as usize,
            "full emit visits every node: {}",
            tree.visits.get()
        );
        assert!(!tree.roots_dirty);
        assert!(!tree.needs_reconcile);

        // Once active, a non-structural change still skips the reconcile.
        tree.visits.set(0);
        let leaf = AccessNode::new(NodeId(N), AccessRole::Generic).with_label("again");
        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: vec![leaf],
            removed: Vec::new(),
            focus: None,
            focus_cleared: false,
        });
        assert!(tree.visits.get() <= 4, "visits: {}", tree.visits.get());
        assert_eq!(tree.pending_update(AccessKitNodeId(1)).nodes.len(), 1);

        // Re-parent the leaf to the root without upserting its old parent.
        // Both parent lists and the emitted update stay proportional to the
        // edge change even while a screen reader is active.
        tree.visits.set(0);
        let mut root = AccessNode::new(NodeId(1), AccessRole::Generic);
        root.children = vec![NodeId(2), NodeId(N)];
        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: vec![root],
            removed: Vec::new(),
            focus: None,
            focus_cleared: false,
        });
        assert_eq!(tree.parents.get(&NodeId(N)), Some(&NodeId(1)));
        assert!(tree.nodes[&NodeId(N - 1)].children.is_empty());
        assert!(!tree.needs_reconcile);
        let update = tree.pending_update(AccessKitNodeId(1));
        assert_eq!(update.nodes.len(), 2, "only both parents are emitted");
        assert!(tree.visits.get() <= 32, "visits: {}", tree.visits.get());
    }

    #[test]
    fn reparenting_detaches_the_old_parent_without_its_upsert() {
        let mut tree = AccessTree::new(1.0);
        let node = |id, children: &[u64]| {
            let mut node = AccessNode::new(NodeId(id), AccessRole::Generic);
            node.children = children.iter().copied().map(NodeId).collect();
            node
        };
        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: vec![node(1, &[2, 4]), node(2, &[3]), node(3, &[]), node(4, &[])],
            removed: Vec::new(),
            focus: None,
            focus_cleared: false,
        });
        tree.pending_update(AccessKitNodeId(1));
        tree.visits.set(0);

        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: vec![node(4, &[3])],
            removed: Vec::new(),
            focus: None,
            focus_cleared: false,
        });

        assert_eq!(tree.parents.get(&NodeId(3)), Some(&NodeId(4)));
        assert!(tree.nodes[&NodeId(2)].children.is_empty());
        assert_eq!(tree.nodes[&NodeId(4)].children, vec![NodeId(3)]);
        assert!(tree.dirty.contains(&NodeId(2)));
        assert!(tree.dirty.contains(&NodeId(4)));
        assert!(!tree.needs_reconcile);
        assert!(tree.visits.get() <= 16, "visits: {}", tree.visits.get());

        let update = tree.pending_update(AccessKitNodeId(1));
        let emitted: BTreeSet<u64> = update.nodes.iter().map(|(id, _)| id.0).collect();
        assert_eq!(emitted, BTreeSet::from([2, 4]));
    }

    #[test]
    fn reconcile_prunes_dangling_references_and_breaks_rootless_cycles() {
        let node = |id, children: &[u64]| {
            let mut node = AccessNode::new(NodeId(id), AccessRole::Generic);
            node.children = children.iter().copied().map(NodeId).collect();
            node
        };
        let mut dangling = AccessTree::new(1.0);
        dangling.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: vec![node(1, &[2, 99]), node(2, &[])],
            removed: Vec::new(),
            focus: None,
            focus_cleared: false,
        });
        assert_eq!(dangling.nodes.len(), 2);
        assert_eq!(dangling.nodes[&NodeId(1)].children, vec![NodeId(2)]);
        assert!(!dangling.parents.contains_key(&NodeId(99)));
        assert_eq!(dangling.root, Some(AccessKitNodeId(1)));

        let mut cycle = AccessTree::new(1.0);
        cycle.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: vec![node(1, &[2]), node(2, &[1])],
            removed: Vec::new(),
            focus: None,
            focus_cleared: false,
        });
        assert_eq!(cycle.nodes.len(), 2);
        assert_eq!(cycle.root, Some(AccessKitNodeId(1)));
        assert_eq!(cycle.parents.get(&NodeId(2)), Some(&NodeId(1)));
        assert!(!cycle.parents.contains_key(&NodeId(1)));
        assert!(cycle.nodes[&NodeId(2)].children.is_empty());
        assert!(!cycle.needs_reconcile);
    }

    #[test]
    fn emitted_empty_tree_keeps_a_synthetic_root() {
        let mut tree = AccessTree::new(1.0);
        assert_eq!(tree.root, None, "an initial empty tree has no root");
        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: vec![AccessNode::new(NodeId(1), AccessRole::Generic)],
            removed: Vec::new(),
            focus: None,
            focus_cleared: false,
        });
        assert_eq!(tree.pending_update(AccessKitNodeId(1)).nodes.len(), 1);

        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: Vec::new(),
            removed: vec![NodeId(1)],
            focus: None,
            focus_cleared: false,
        });

        assert!(tree.nodes.is_empty());
        assert_eq!(tree.root, Some(AccessKitNodeId(SYNTHETIC_ROOT)));
        assert!(tree.synthetic_root);
        let update = tree.pending_update(AccessKitNodeId(1));
        assert_eq!(update.nodes.len(), 1);
        assert_eq!(update.nodes[0].0, AccessKitNodeId(SYNTHETIC_ROOT));
        assert!(update.nodes[0].1.children().is_empty());
        assert_eq!(update.tree.map(|tree| tree.root), Some(AccessKitNodeId(0)));
        assert_eq!(update.focus, AccessKitNodeId(SYNTHETIC_ROOT));
    }

    #[test]
    fn focus_never_names_a_removed_node() {
        let mut tree = AccessTree::new(1.0);
        let mut root = AccessNode::new(NodeId(1), AccessRole::Generic);
        root.children = vec![NodeId(2)];
        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: vec![root, AccessNode::new(NodeId(2), AccessRole::Generic)],
            removed: Vec::new(),
            focus: None,
            focus_cleared: false,
        });
        tree.pending_update(AccessKitNodeId(1));

        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: Vec::new(),
            removed: vec![NodeId(2)],
            focus: Some(NodeId(2)),
            focus_cleared: false,
        });

        assert_eq!(tree.focus, None);
        let update = tree.pending_update(AccessKitNodeId(1));
        assert_eq!(update.focus, AccessKitNodeId(1));
        assert!(!tree.nodes.contains_key(&NodeId(2)));
    }

    #[test]
    fn duplicate_children_are_deduplicated_incrementally() {
        let mut tree = AccessTree::new(1.0);
        let mut root = AccessNode::new(NodeId(1), AccessRole::Generic);
        root.children = vec![NodeId(2), NodeId(2)];
        tree.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: vec![root, AccessNode::new(NodeId(2), AccessRole::Generic)],
            removed: Vec::new(),
            focus: None,
            focus_cleared: false,
        });

        assert_eq!(tree.nodes[&NodeId(1)].children, vec![NodeId(2)]);
        assert_eq!(tree.parents.get(&NodeId(2)), Some(&NodeId(1)));
        assert!(!tree.needs_reconcile);
        let update = tree.pending_update(AccessKitNodeId(1));
        let root = &update
            .nodes
            .iter()
            .find(|(id, _)| *id == AccessKitNodeId(1))
            .expect("root is emitted")
            .1;
        assert_eq!(root.children(), &[AccessKitNodeId(2)]);
    }

    #[test]
    fn incremental_tree_matches_rebuild_for_fixed_seed_operations() {
        fn model_node(
            id: u64,
            alive: &[bool],
            parent: &[Option<u64>],
            labels: &[u32],
        ) -> AccessNode {
            let mut node = AccessNode::new(NodeId(id), AccessRole::Generic);
            node.label = Some(format!("n{id}v{}", labels[id as usize]));
            node.children = (1..alive.len() as u64)
                .filter(|&child| alive[child as usize] && parent[child as usize] == Some(id))
                .map(NodeId)
                .collect();
            node
        }

        const UNIVERSE: u64 = 48;
        const OPS: usize = 200;
        // Deterministic LCG, same pattern as the primitive review tests; no
        // randomness crate involved.
        let mut state = 0x9E37_79B9u64;
        let mut next = move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as usize
        };

        let mut tree = AccessTree::new(1.0);
        let mut alive = vec![false; (UNIVERSE + 1) as usize];
        let mut parent: Vec<Option<u64>> = vec![None; (UNIVERSE + 1) as usize];
        let mut labels = vec![0_u32; (UNIVERSE + 1) as usize];
        let mut model_focus: Option<u64> = None;

        for step in 0..OPS {
            let id = 1 + (next() % (UNIVERSE as usize)) as u64;
            match next() % 4 {
                0 | 1 => {
                    // Upsert with a cycle-free parent choice.
                    let mut new_parent = if next() % 4 == 0 {
                        None
                    } else {
                        let candidate = 1 + (next() % (UNIVERSE as usize)) as u64;
                        (candidate != id && alive[candidate as usize]).then_some(candidate)
                    };
                    // Walking up from the candidate must not reach `id`.
                    if let Some(candidate) = new_parent {
                        let mut current = candidate;
                        let mut cycle = current == id;
                        let mut guard = 0;
                        while !cycle && guard <= UNIVERSE {
                            match parent[current as usize] {
                                Some(up) if up == id => cycle = true,
                                Some(up) => current = up,
                                None => break,
                            }
                            guard += 1;
                        }
                        if cycle || guard > UNIVERSE {
                            new_parent = None;
                        }
                    }
                    let old_parent = parent[id as usize];
                    parent[id as usize] = new_parent;
                    alive[id as usize] = true;
                    labels[id as usize] += 1;
                    let mut affected = vec![id];
                    // A new parent announces the edge itself. The old parent
                    // is deliberately omitted on re-parenting; it is required
                    // only when an edge is dropped without a replacement.
                    let announced = match new_parent {
                        Some(parent) => Some(parent),
                        None => old_parent,
                    };
                    if let Some(candidate) = announced
                        && candidate != id
                        && alive[candidate as usize]
                    {
                        affected.push(candidate);
                    }
                    affected.sort_unstable();
                    affected.dedup();
                    let nodes = affected
                        .iter()
                        .map(|&node| model_node(node, &alive, &parent, &labels))
                        .collect();
                    tree.apply(AccessUpdate {
                        moved: Vec::new(),
                        nodes,
                        removed: Vec::new(),
                        focus: None,
                        focus_cleared: false,
                    });
                }
                2 => {
                    // Remove a whole subtree.
                    if !alive[id as usize] {
                        continue;
                    }
                    let mut subtree = vec![id];
                    let mut index = 0;
                    while index < subtree.len() {
                        let current = subtree[index];
                        for child in 1..=UNIVERSE {
                            if alive[child as usize] && parent[child as usize] == Some(current) {
                                subtree.push(child);
                            }
                        }
                        index += 1;
                    }
                    let old_parent = parent[id as usize];
                    for &node in &subtree {
                        alive[node as usize] = false;
                        parent[node as usize] = None;
                    }
                    let mut nodes = Vec::new();
                    if let Some(old_parent) = old_parent
                        && alive[old_parent as usize]
                    {
                        nodes.push(model_node(old_parent, &alive, &parent, &labels));
                    }
                    let mut focus_cleared = false;
                    if let Some(focused) = model_focus
                        && subtree.contains(&focused)
                    {
                        model_focus = None;
                        focus_cleared = true;
                    }
                    tree.apply(AccessUpdate {
                        moved: Vec::new(),
                        nodes,
                        removed: subtree.iter().map(|&node| NodeId(node)).collect(),
                        focus: None,
                        focus_cleared,
                    });
                }
                _ => {
                    // Move or clear the focus.
                    let target = if next() % 3 == 0 {
                        None
                    } else {
                        let candidate = 1 + (next() % (UNIVERSE as usize)) as u64;
                        alive[candidate as usize].then_some(candidate)
                    };
                    match target {
                        Some(target) => {
                            model_focus = Some(target);
                            tree.apply(AccessUpdate {
                                moved: Vec::new(),
                                nodes: Vec::new(),
                                removed: Vec::new(),
                                focus: Some(NodeId(target)),
                                focus_cleared: false,
                            });
                        }
                        None => {
                            model_focus = None;
                            tree.apply(AccessUpdate {
                                moved: Vec::new(),
                                nodes: Vec::new(),
                                removed: Vec::new(),
                                focus: None,
                                focus_cleared: true,
                            });
                        }
                    }
                }
            }

            // Rebuild from the model and compare the finalized state.
            let mut rebuild = AccessTree::new(1.0);
            let all = (1..=UNIVERSE)
                .filter(|&node| alive[node as usize])
                .map(|node| model_node(node, &alive, &parent, &labels))
                .collect();
            rebuild.apply(AccessUpdate {
                moved: Vec::new(),
                nodes: all,
                removed: Vec::new(),
                focus: model_focus.map(NodeId),
                focus_cleared: false,
            });
            rebuild.ensure_structure();
            assert_eq!(tree.nodes, rebuild.nodes, "nodes diverge at step {step}");
            assert_eq!(
                tree.parents, rebuild.parents,
                "parents diverge at step {step}"
            );
            assert_eq!(tree.root, rebuild.root, "root diverges at step {step}");
            assert_eq!(
                tree.root_children, rebuild.root_children,
                "root children diverge at step {step}"
            );
            assert_eq!(
                tree.synthetic_root, rebuild.synthetic_root,
                "synthetic root diverges at step {step}"
            );
            assert_eq!(tree.focus, rebuild.focus, "focus diverges at step {step}");
        }

        // A forced full emit of the incremental tree matches the rebuild.
        tree.full_pending = true;
        let incremental = tree.pending_update(tree.root.unwrap_or(AccessKitNodeId(1)));
        let mut rebuild = AccessTree::new(1.0);
        let all = (1..=UNIVERSE)
            .filter(|&node| alive[node as usize])
            .map(|node| model_node(node, &alive, &parent, &labels))
            .collect();
        rebuild.apply(AccessUpdate {
            moved: Vec::new(),
            nodes: all,
            removed: Vec::new(),
            focus: model_focus.map(NodeId),
            focus_cleared: false,
        });
        let rebuilt = rebuild.pending_update(rebuild.root.unwrap_or(AccessKitNodeId(1)));
        assert_eq!(incremental.nodes, rebuilt.nodes);
        assert_eq!(incremental.focus, rebuilt.focus);
        assert_eq!(
            incremental.tree.map(|tree| tree.root),
            rebuilt.tree.map(|tree| tree.root)
        );
    }
}
