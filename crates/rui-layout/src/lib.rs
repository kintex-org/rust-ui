//! taffy-backed layout engine implementing [`rui_core::traits::LayoutEngine`].
//!
//! # Mapping and approximations
//!
//! [`rui_style::ComputedStyle`] values are translated to taffy styles inside this
//! crate; taffy types never appear in the public API.
//!
//! - `display: block` uses taffy block layout, `flex` and `grid` use taffy's flexbox
//!   and grid algorithms. `inline-flex`, `inline-grid`, `inline-block` and `inline`
//!   are approximations: taffy has no inline formatting context, so they are laid out
//!   as their block-level counterparts (`flex`, `grid`, `block`) without inline
//!   shrink-to-fit behaviour. Place them in a flex container or give them an explicit
//!   width when shrink-wrapping is needed.
//! - `display: none` hides the subtree and contributes zero size. `position: absolute`
//!   resolves against the nearest positioned ancestor, `position: fixed` resolves
//!   against the window (the root of `compute`), even when nested in a positioned node.
//! - `aspect-ratio`, `min-*`/`max-*`, padding, border, margin, `gap`, percentage
//!   lengths and `rem` lengths are mapped to taffy's equivalents. `Rem` values that
//!   were not resolved by the style system use a root size of 16 logical pixels.
//!   `overflow: auto` is mapped to taffy's scroll-container overflow (taffy has no
//!   `auto`; with a zero scrollbar width it behaves like `hidden` for layout).
//!   `min-width`, `max-width`, `min-height` and `max-height` with `MinContent`,
//!   `MaxContent` or `FitContent` are treated as `auto`: taffy 0.17 stores these
//!   constraints as `LengthPercentageAuto`, which cannot express intrinsic
//!   keywords. Intrinsic keywords remain available for `width`, `height`,
//!   `flex-basis` and grid track sizing.
//! - `space-x` and `space-y` add an extra margin to `margin-left` or `margin-top`
//!   of every in-flow child except the first one in the caller's logical child
//!   order. `display: none` children and `position: absolute`/`fixed` children
//!   neither count as the first in-flow child nor receive the extra margin. The
//!   extra is added to the child's own margin; only concrete lengths add, `Rem` is
//!   resolved at 16 px, a zero margin adopts the extra's unit, an `Auto` or
//!   intrinsic own margin stays unchanged and suppresses the extra, and for mixed
//!   units (for example `Px` plus `Percent`) the child's own margin wins. In flex
//!   and grid containers the extra margin adds to `gap` as in CSS; in block layout
//!   vertical margins collapse with neighbouring margins following CSS rules.
//!   Spacing is recalculated when the parent's style, a child's style or the
//!   child list changes.
//! - For flex and grid containers (including the inline approximations) the
//!   children handed to taffy are stably sorted by their `order` value. Logical
//!   child order, `LayoutId`s and `space-x`/`space-y` placement stay as supplied by
//!   the caller; block containers ignore `order`. `z-index` is a paint concern
//!   and does not affect layout here.
//! - Nodes marked with [`LayoutEngine::mark_measured`] (text, images) are leaves whose
//!   intrinsic size is requested through the `measure` callback during `compute`.
//!   Nodes that have children are always laid out as containers.
//! - Layout output is rounded to device pixels for the given `scale`. Every edge is
//!   snapped from its unrounded cumulative position, so nested fractional offsets add
//!   up consistently without drift: snapping a chain of nested boxes is stable.
//!   Positions of out-of-flow boxes are reported relative to their tree parent (so
//!   accumulating parent offsets gives window coordinates), while their insets resolve
//!   against their containing block.
//! - `NodeLayout::content_size` is the scrollable content size in the node's content
//!   box: the content box of the node, enlarged to the union of overflowing children
//!   and, for scroll containers, end padding. Scroll containers can use it directly
//!   with `rui_core::scroll::ScrollState`.

mod style;

use rui_core::geom::{Insets, Rect, Size};
use rui_core::hash::{FastMap, FastSet};
use rui_core::traits::{
    AvailableSpace, LayoutEngine, LayoutId, LayoutOutput, MeasureInput, NodeLayout,
};
use rui_style::{ComputedStyle, Display as StyleDisplay, Length, Position as StylePosition};
use taffy::{AvailableSpace as TaffyAvailableSpace, NodeId, TaffyTree, TraversePartialTree};

/// Layout engine backed by [`taffy::TaffyTree`].
///
/// # Example
///
/// ```rust
/// use rui_layout::TaffyLayoutEngine;
///
/// let engine = TaffyLayoutEngine::new();
/// assert_eq!(engine.node_count(), 0);
/// ```
pub struct TaffyLayoutEngine {
    tree: TaffyTree<()>,
    nodes: FastMap<LayoutId, NodeInfo>,
    layout_ids: FastMap<u64, LayoutId>,
    measured: FastSet<u64>,
    replaced: FastSet<u64>,
    next_id: u64,
}

struct NodeInfo {
    node: NodeId,
    style: ComputedStyle,
    parent: Option<LayoutId>,
    children: Vec<LayoutId>,
    extra_left: Length,
    extra_top: Length,
}

impl TaffyLayoutEngine {
    /// Creates an empty layout engine.
    ///
    /// ```rust
    /// use rui_layout::TaffyLayoutEngine;
    ///
    /// let _engine = TaffyLayoutEngine::new();
    /// ```
    pub fn new() -> Self {
        let mut tree = TaffyTree::new();
        // Rounding is done in `compute` so it can honour the device scale factor and
        // snap cumulative edges, which keeps nested boxes stable.
        tree.disable_rounding();
        Self {
            tree,
            nodes: FastMap::default(),
            layout_ids: FastMap::default(),
            measured: FastSet::default(),
            replaced: FastSet::default(),
            next_id: 1,
        }
    }

    /// Number of nodes currently stored in the layout engine.
    ///
    /// ```rust
    /// use rui_layout::TaffyLayoutEngine;
    ///
    /// let engine = TaffyLayoutEngine::new();
    /// assert_eq!(engine.node_count(), 0);
    /// ```
    pub fn node_count(&self) -> usize {
        self.tree.total_node_count()
    }
}

impl Default for TaffyLayoutEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TaffyLayoutEngine {
    /// Writes the node's effective style (own style plus extra spacing margins) to
    /// taffy, but only when the mapped style changed so untouched nodes keep their
    /// layout cache.
    fn apply_style(&mut self, id: LayoutId) {
        let Some(info) = self.nodes.get(&id) else {
            return;
        };
        let node = info.node;
        let raw = u64::from(node);
        let mut mapped = style::map_style(&info.style, info.extra_left, info.extra_top);
        if self.replaced.contains(&raw) {
            // Replaced elements resolve their own inline size from the measure
            // callback instead of stretching to the containing block, matching
            // CSS block layout. An explicit justify-self still wins.
            mapped.item_is_replaced = true;
            if mapped.justify_self.is_none() {
                mapped.justify_self = Some(taffy::AlignSelf::NORMAL);
            }
        }
        if self
            .tree
            .style(node)
            .is_ok_and(|current| current == &mapped)
        {
            return;
        }
        let _ = self.tree.set_style(node, mapped);
    }

    /// Passes the children to taffy in the order required by the parent's display.
    /// Flex and grid containers receive a stable sort by `order`; block containers
    /// keep the logical order. The caller's logical child list is not modified.
    fn refresh_order(&mut self, parent: LayoutId) {
        let Some(info) = self.nodes.get(&parent) else {
            return;
        };
        let parent_node = info.node;
        let applies = matches!(
            info.style.display,
            StyleDisplay::Flex
                | StyleDisplay::InlineFlex
                | StyleDisplay::Grid
                | StyleDisplay::InlineGrid
        );
        let mut logical = info.children.clone();
        if applies {
            logical.sort_by_key(|child| self.nodes.get(child).map_or(0, |info| info.style.order));
        }
        let desired: Vec<NodeId> = logical
            .iter()
            .filter_map(|child| self.nodes.get(child).map(|info| info.node))
            .collect();
        let same = self.tree.child_count(parent_node) == desired.len()
            && (0..desired.len())
                .all(|index| self.tree.get_child_id(parent_node, index) == desired[index]);
        if !same {
            let _ = self.tree.set_children(parent_node, &desired);
        }
    }

    /// Recomputes the extra `space-x`/`space-y` margins for the logical children.
    /// Only in-flow children after the first in-flow child receive the extra; the
    /// child's effective style is only rewritten when its margin actually changes.
    fn refresh_space(&mut self, parent: LayoutId) {
        let Some(parent_info) = self.nodes.get(&parent) else {
            return;
        };
        let space_x = parent_info.style.space_x;
        let space_y = parent_info.style.space_y;
        let child_count = parent_info.children.len();
        let mut seen_in_flow = false;
        let mut changed = Vec::new();
        for index in 0..child_count {
            let Some(child) = self
                .nodes
                .get(&parent)
                .and_then(|info| info.children.get(index).copied())
            else {
                continue;
            };
            let Some(child_info) = self.nodes.get(&child) else {
                continue;
            };
            let in_flow = child_info.style.display != StyleDisplay::None
                && !matches!(
                    child_info.style.position,
                    StylePosition::Absolute | StylePosition::Fixed
                );
            let (extra_left, extra_top) = if in_flow {
                if seen_in_flow {
                    (space_x, space_y)
                } else {
                    seen_in_flow = true;
                    (Length::Auto, Length::Auto)
                }
            } else {
                (Length::Auto, Length::Auto)
            };
            let Some(info) = self.nodes.get_mut(&child) else {
                continue;
            };
            if info.extra_left != extra_left || info.extra_top != extra_top {
                info.extra_left = extra_left;
                info.extra_top = extra_top;
                changed.push(child);
            }
        }
        for child in changed {
            self.apply_style(child);
        }
    }
}

/// # Example
///
/// ```rust
/// use rui_core::geom::Size;
/// use rui_core::traits::LayoutEngine;
/// use rui_layout::TaffyLayoutEngine;
/// use rui_style::ComputedStyle;
///
/// let mut engine = TaffyLayoutEngine::new();
/// let root = engine.create_node(&ComputedStyle::default());
/// let output = engine.compute(root, Size::new(800.0, 600.0), 1.0, &mut |_| Size::ZERO);
/// assert_eq!(output.root_size, Size::new(800.0, 0.0));
/// ```
impl LayoutEngine for TaffyLayoutEngine {
    fn create_node(&mut self, style: &ComputedStyle) -> LayoutId {
        let node = self
            .tree
            .new_leaf(style::map_style(style, Length::Auto, Length::Auto))
            .expect("creating a taffy leaf node cannot fail");
        let id = LayoutId(self.next_id);
        self.next_id += 1;
        self.nodes.insert(
            id,
            NodeInfo {
                node,
                style: style.clone(),
                parent: None,
                children: Vec::new(),
                extra_left: Length::Auto,
                extra_top: Length::Auto,
            },
        );
        self.layout_ids.insert(u64::from(node), id);
        id
    }

    fn update_node(&mut self, id: LayoutId, style: &ComputedStyle) {
        let Some(info) = self.nodes.get(&id) else {
            return;
        };
        if info.style == *style {
            return;
        }
        let old_display = info.style.display;
        let old_position = info.style.position;
        let old_order = info.style.order;
        let old_space_x = info.style.space_x;
        let old_space_y = info.style.space_y;
        let parent = info.parent;
        if let Some(info) = self.nodes.get_mut(&id) {
            info.style = style.clone();
        }

        let display_changed = old_display != style.display;
        let position_changed = old_position != style.position;
        let order_changed = old_order != style.order;
        let space_changed = old_space_x != style.space_x || old_space_y != style.space_y;

        self.apply_style(id);

        if let Some(parent) = parent {
            if order_changed {
                self.refresh_order(parent);
            }
            if display_changed || position_changed {
                self.refresh_space(parent);
            }
        }
        if display_changed {
            self.refresh_order(id);
        }
        if space_changed {
            self.refresh_space(id);
        }
    }

    fn remove_node(&mut self, id: LayoutId) {
        let Some(info) = self.nodes.get(&id) else {
            return;
        };
        let node = info.node;
        let parent = info.parent;
        let children = info.children.clone();
        self.nodes.remove(&id);
        let raw = u64::from(node);
        self.layout_ids.remove(&raw);
        self.measured.remove(&raw);
        self.replaced.remove(&raw);
        let _ = self.tree.remove(node);

        if let Some(parent) = parent {
            if let Some(parent_info) = self.nodes.get_mut(&parent) {
                parent_info.children.retain(|child| *child != id);
            }
            self.refresh_order(parent);
            self.refresh_space(parent);
        }

        for child in children {
            let mut needs_update = false;
            if let Some(child_info) = self.nodes.get_mut(&child) {
                if child_info.parent == Some(id) {
                    child_info.parent = None;
                }
                if child_info.extra_left != Length::Auto || child_info.extra_top != Length::Auto {
                    child_info.extra_left = Length::Auto;
                    child_info.extra_top = Length::Auto;
                    needs_update = true;
                }
            }
            if needs_update {
                self.apply_style(child);
            }
        }
    }

    fn set_children(&mut self, parent: LayoutId, children: &[LayoutId]) {
        let Some(parent_info) = self.nodes.get(&parent) else {
            return;
        };
        let old_children = parent_info.children.clone();
        let new_children: Vec<LayoutId> = children
            .iter()
            .copied()
            .filter(|child| *child != parent && self.nodes.contains_key(child))
            .collect();
        if old_children == new_children {
            return;
        }

        let new_set: FastSet<LayoutId> = new_children.iter().copied().collect();
        let removed: Vec<LayoutId> = old_children
            .iter()
            .copied()
            .filter(|child| !new_set.contains(child))
            .collect();

        let mut affected_old_parents: Vec<LayoutId> = Vec::new();
        for &child in &new_children {
            let old_parent = self.nodes.get(&child).and_then(|info| info.parent);
            if let Some(old_parent) = old_parent
                && old_parent != parent
            {
                if let Some(old_parent_info) = self.nodes.get_mut(&old_parent) {
                    old_parent_info.children.retain(|ch| *ch != child);
                }
                if !affected_old_parents.contains(&old_parent) {
                    affected_old_parents.push(old_parent);
                }
            }
            if let Some(child_info) = self.nodes.get_mut(&child) {
                child_info.parent = Some(parent);
            }
        }
        if let Some(parent_info) = self.nodes.get_mut(&parent) {
            parent_info.children = new_children;
        }

        let mut style_updates = Vec::new();
        for child in removed {
            let mut changed = false;
            if let Some(child_info) = self.nodes.get_mut(&child) {
                if child_info.parent == Some(parent) {
                    child_info.parent = None;
                }
                if child_info.extra_left != Length::Auto || child_info.extra_top != Length::Auto {
                    child_info.extra_left = Length::Auto;
                    child_info.extra_top = Length::Auto;
                    changed = true;
                }
            }
            if changed {
                style_updates.push(child);
            }
        }

        for old_parent in affected_old_parents {
            if old_parent != parent {
                self.refresh_order(old_parent);
                self.refresh_space(old_parent);
            }
        }
        self.refresh_order(parent);
        self.refresh_space(parent);
        for child in style_updates {
            self.apply_style(child);
        }
    }

    fn mark_dirty(&mut self, id: LayoutId) {
        if let Some(node) = self.nodes.get(&id).map(|info| info.node) {
            let _ = self.tree.mark_dirty(node);
        }
    }

    fn mark_measured(&mut self, id: LayoutId, measured: bool) {
        let Some(node) = self.nodes.get(&id).map(|info| info.node) else {
            return;
        };
        let raw = u64::from(node);
        let changed = if measured {
            self.measured.insert(raw)
        } else {
            self.measured.remove(&raw)
        };
        if changed {
            let _ = self.tree.mark_dirty(node);
        }
    }

    fn mark_replaced(&mut self, id: LayoutId, replaced: bool) {
        let Some(node) = self.nodes.get(&id).map(|info| info.node) else {
            return;
        };
        let raw = u64::from(node);
        let changed = if replaced {
            self.replaced.insert(raw)
        } else {
            self.replaced.remove(&raw)
        };
        if changed {
            self.apply_style(id);
            let _ = self.tree.mark_dirty(node);
        }
    }

    fn compute(
        &mut self,
        root: LayoutId,
        available: Size,
        scale: f32,
        measure: &mut dyn FnMut(MeasureInput) -> Size,
    ) -> LayoutOutput {
        let Some(root_node) = self.nodes.get(&root).map(|info| info.node) else {
            return LayoutOutput::default();
        };
        let available_space = taffy::Size {
            width: TaffyAvailableSpace::Definite(available.width.max(0.0)),
            height: TaffyAvailableSpace::Definite(available.height.max(0.0)),
        };
        let tree = &mut self.tree;
        let layout_ids = &self.layout_ids;
        let measured = &self.measured;
        let result = tree.compute_layout_with_measure(
            root_node,
            available_space,
            |inputs, node_id, _context, style| {
                let raw = u64::from(node_id);
                if measured.contains(&raw) {
                    let layout_id = layout_ids.get(&raw).copied().unwrap_or(LayoutId(0));
                    taffy::compute_leaf_layout(
                        inputs,
                        style,
                        |_, _| 0.0,
                        |_, space| {
                            let input = MeasureInput {
                                node: layout_id,
                                available_width: map_available_space(space.width),
                                available_height: map_available_space(space.height),
                            };
                            let size = measure(input);
                            taffy::Size {
                                width: size.width.max(0.0),
                                height: size.height.max(0.0),
                            }
                        },
                    )
                } else {
                    taffy::compute_leaf_layout(inputs, style, |_, _| 0.0, |_, _| taffy::Size::ZERO)
                }
            },
        );
        if result.is_err() {
            return LayoutOutput::default();
        }
        collect_output(&self.tree, root_node, scale, &self.layout_ids)
    }
}

fn map_available_space(space: TaffyAvailableSpace) -> AvailableSpace {
    match space {
        // Taffy can pass negative definite sizes, for example a content box
        // whose padding exceeds the box width. Measured nodes reject negative
        // widths, so clamp them to zero.
        TaffyAvailableSpace::Definite(value) => AvailableSpace::Definite(value.max(0.0)),
        TaffyAvailableSpace::MinContent => AvailableSpace::MinContent,
        TaffyAvailableSpace::MaxContent => AvailableSpace::MaxContent,
    }
}

fn round_to_scale(value: f32, scale: f32) -> f32 {
    let rounded = (value * scale).round() / scale;
    if rounded == 0.0 { 0.0 } else { rounded }
}

fn is_out_of_flow(tree: &TaffyTree<()>, node: NodeId) -> bool {
    tree.style(node)
        .is_ok_and(|style| style.position.is_out_of_flow() && style.display != taffy::Display::None)
}

fn collect_output(
    tree: &TaffyTree<()>,
    root: NodeId,
    scale: f32,
    layout_ids: &FastMap<u64, LayoutId>,
) -> LayoutOutput {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };

    // First pass: walk the layout tree (in-flow children plus hoisted out-of-flow
    // boxes) and record each node's unrounded cumulative position relative to root.
    let mut positions: FastMap<u64, (f32, f32)> = FastMap::default();
    let mut order: Vec<u64> = Vec::new();
    let mut stack: Vec<(NodeId, f32, f32)> = vec![(root, 0.0, 0.0)];
    while let Some((node, parent_x, parent_y)) = stack.pop() {
        let raw = u64::from(node);
        if positions.contains_key(&raw) {
            continue;
        }
        // Taffy keeps no back-reference from a node's hoisted-child list, so
        // an out-of-flow node removed by `remove_node` can still be linked
        // there after its slot was freed. Skip keys the engine no longer
        // knows instead of indexing a freed slot.
        if !layout_ids.contains_key(&raw) {
            continue;
        }
        let layout = tree.unrounded_layout(node);
        let x = parent_x + layout.location.x;
        let y = parent_y + layout.location.y;
        positions.insert(raw, (x, y));
        order.push(raw);

        if let Ok(hoisted) = tree.hoisted_children(node) {
            for &child in hoisted {
                stack.push((child, x, y));
            }
        }
        let child_count = tree.child_count(node);
        for index in 0..child_count {
            let child = tree.get_child_id(node, index);
            if !is_out_of_flow(tree, child) {
                stack.push((child, x, y));
            }
        }
    }

    let root_raw = u64::from(root);
    let mut output = LayoutOutput::new(Size::ZERO);
    for raw in order {
        let node = NodeId::from(raw);
        let layout = *tree.unrounded_layout(node);
        let Some(&(x, y)) = positions.get(&raw) else {
            continue;
        };
        let Some(&layout_id) = layout_ids.get(&raw) else {
            continue;
        };

        let (parent_x, parent_y) = tree
            .parent(node)
            .and_then(|parent| positions.get(&u64::from(parent)).copied())
            .unwrap_or((0.0, 0.0));

        let left = round_to_scale(x, scale);
        let top = round_to_scale(y, scale);
        let right = round_to_scale(x + layout.size.width, scale);
        let bottom = round_to_scale(y + layout.size.height, scale);
        let rect = Rect::new(
            left - round_to_scale(parent_x, scale),
            top - round_to_scale(parent_y, scale),
            right - left,
            bottom - top,
        );

        let padding = Insets::new(
            (round_to_scale(y + layout.padding.top, scale) - top).max(0.0),
            (right - round_to_scale(x + layout.size.width - layout.padding.right, scale)).max(0.0),
            (bottom - round_to_scale(y + layout.size.height - layout.padding.bottom, scale))
                .max(0.0),
            (round_to_scale(x + layout.padding.left, scale) - left).max(0.0),
        );
        let border = Insets::new(
            (round_to_scale(y + layout.border.top, scale) - top).max(0.0),
            (right - round_to_scale(x + layout.size.width - layout.border.right, scale)).max(0.0),
            (bottom - round_to_scale(y + layout.size.height - layout.border.bottom, scale))
                .max(0.0),
            (round_to_scale(x + layout.border.left, scale) - left).max(0.0),
        );

        let content_width = (rect.size.width - padding.horizontal() - border.horizontal()).max(0.0);
        let content_height = (rect.size.height - padding.vertical() - border.vertical()).max(0.0);

        let overflow = layout.scrollable_overflow_rect.rect();
        let client_x = x + layout.border.left;
        let client_y = y + layout.border.top;
        let content_origin_x = client_x + layout.padding.left;
        let content_origin_y = client_y + layout.padding.top;
        let scroll_width = (round_to_scale(client_x + overflow.right, scale)
            - round_to_scale(content_origin_x, scale))
        .max(0.0);
        let scroll_height = (round_to_scale(client_y + overflow.bottom, scale)
            - round_to_scale(content_origin_y, scale))
        .max(0.0);
        let content_size = Size::new(
            content_width.max(scroll_width),
            content_height.max(scroll_height),
        );

        if raw == root_raw {
            output.root_size = rect.size;
        }
        output.insert(
            layout_id,
            NodeLayout::with_parts(rect, content_size, padding, border),
        );
    }
    output
}
