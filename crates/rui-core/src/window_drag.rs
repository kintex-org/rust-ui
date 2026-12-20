//! Window drag region hit testing.
//!
//! Elements marked with [`DRAG_REGION_ATTRIBUTE`] move the window on a primary
//! press and toggle maximize on a double click. Interactive descendants keep
//! their own clicks.

use rui_style::UserSelect;

use crate::access::AccessRole;
use crate::events::Event;
use crate::tree::{Node, NodeId, NodeKind, UiTree};

/// Attribute that marks an element as a window drag region.
///
/// The attribute is declarative: a bare attribute or `true` enables the drag
/// region, `false` or `0` disables it. Interactive descendants (buttons, text
/// inputs, links, focusable controls, elements with click handlers, and
/// selectable text) keep their own clicks and do not start a window drag.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::div;
/// use rui_core::window_drag::DRAG_REGION_ATTRIBUTE;
///
/// let mut tree = UiTree::new();
/// let titlebar = div().attr(DRAG_REGION_ATTRIBUTE, true);
/// let root = tree.mount_view(div().child(div().child(titlebar)));
/// assert!(tree.node(root).is_some());
/// ```
pub const DRAG_REGION_ATTRIBUTE: &str = "data-rui-drag-region";

/// Returns the drag region that owns `hit`, unless an interactive node lies
/// between it and the region.
pub(crate) fn drag_region_for(tree: &UiTree, hit: NodeId) -> Option<NodeId> {
    let mut current = Some(hit);
    let mut guard = 0_usize;
    while let Some(id) = current {
        guard += 1;
        if guard > tree.nodes.len() + 1 {
            break;
        }
        let node = tree.node(id)?;
        match node.attribute(DRAG_REGION_ATTRIBUTE).as_deref() {
            Some("false") | Some("0") => return None,
            Some(_) => return Some(id),
            None => {}
        }
        if is_interactive(node) {
            return None;
        }
        current = node.parent;
    }
    None
}

fn is_interactive(node: &Node) -> bool {
    if node.editor.is_some() {
        return true;
    }
    if matches!(
        node.resolved_role(),
        AccessRole::Button
            | AccessRole::Checkbox
            | AccessRole::Radio
            | AccessRole::Switch
            | AccessRole::Slider
            | AccessRole::TextInput
            | AccessRole::MultilineTextInput
            | AccessRole::Link
            | AccessRole::MenuItem
            | AccessRole::MenuItemCheckbox
            | AccessRole::MenuItemRadio
            | AccessRole::Tab
            | AccessRole::ComboBox
            | AccessRole::Option
            | AccessRole::ScrollBar
            | AccessRole::TreeItem
            | AccessRole::Separator
            | AccessRole::Splitter
    ) {
        return true;
    }
    if node.attribute("tabindex").is_some() || node.attribute("contenteditable").is_some() {
        return true;
    }
    let clicks = |list: &[(Event, crate::events::EventHandler)]| {
        list.iter().any(|(event, _)| {
            matches!(
                event,
                Event::Press
                    | Event::Release
                    | Event::Click
                    | Event::DoubleClick
                    | Event::TripleClick
                    | Event::KeyDown
                    | Event::TextInput
                    | Event::DragStart
                    | Event::Drag
                    | Event::DragEnd
            )
        })
    };
    if clicks(&node.handlers) || clicks(&node.capture_handlers) {
        return true;
    }
    let style = &node.computed_style;
    matches!(style.user_select, UserSelect::Text | UserSelect::All)
        && (style.has_own_user_select
            || matches!(node.kind, NodeKind::Text { .. } | NodeKind::RichText))
}
