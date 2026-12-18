//! Small app-local building blocks shared by the views.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rui::prelude::*;
use rui::tree::{BuildCx, NodeId, TreeHandle};

use crate::state::AppState;

/// Distance in logical pixels from the content end at which the next page
/// starts loading.
const LOAD_AHEAD: f32 = 120.0;

/// A view wrapper that stores the tree handle and the root node id in the
/// given slots when it mounts and moves keyboard focus to the wrapped root.
///
/// Event handlers and timer callbacks outside the mount context use the
/// captured handle to schedule work on the tree clock (the search debounce)
/// and to restore focus after a dialog closes (the dialog primitives return
/// focus to their trigger, which controlled dialogs do not have). The initial
/// focus makes the global shortcuts (Cmd/Ctrl+N, Cmd/Ctrl+F, Delete) work
/// before the first click, because key events are dispatched to the focused
/// node.
pub struct CaptureHandle<V> {
    handle_slot: Rc<RefCell<Option<TreeHandle>>>,
    node_slot: Rc<Cell<Option<NodeId>>>,
    child: V,
}

impl<V> CaptureHandle<V> {
    /// Wraps `child` and captures the handle and root node id at mount.
    pub fn new(
        handle_slot: Rc<RefCell<Option<TreeHandle>>>,
        node_slot: Rc<Cell<Option<NodeId>>>,
        child: V,
    ) -> Self {
        Self {
            handle_slot,
            node_slot,
            child,
        }
    }
}

impl<V: View> View for CaptureHandle<V> {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let handle = cx.handle();
        *self.handle_slot.borrow_mut() = Some(handle.clone());
        let id = self.child.mount(cx);
        self.node_slot.set(Some(id));
        handle.request_focus(id, false);
        id
    }
}

/// Wraps a scroll container and loads the next page when the user scrolls
/// near its end.
///
/// The wrapper mounts its child, subscribes to the tree's reactive scroll
/// metrics for the child's node, and runs an effect that calls
/// [`AppState::load_more`] once the scroll position comes within
/// [`LOAD_AHEAD`] pixels of the content end. Two guards keep the behavior
/// calm: the effect only fires after the user actually scrolled (a list that
/// fits the viewport keeps the footer button as the way to load more), and
/// [`AppState::load_more`] itself ignores calls while a request is in flight
/// or no page is left, so scrolling cannot duplicate requests. Appending the
/// next page below the viewport leaves the scroll offset untouched, so the
/// position does not jump.
pub struct LoadMoreOnScrollEnd<V> {
    state: AppState,
    child: V,
}

impl<V> LoadMoreOnScrollEnd<V> {
    /// Wraps `child` (the scroll container) with the auto-load behavior.
    pub fn new(state: AppState, child: V) -> Self {
        Self { state, child }
    }
}

impl<V: View> View for LoadMoreOnScrollEnd<V> {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let handle = cx.handle();
        let node = self.child.mount(cx);
        let metrics = handle.scroll_metrics(node);
        let state = self.state;
        effect(move || {
            let metrics = metrics.get();
            let scrolled = metrics.offset.y > 0.0;
            let near_end = metrics.content.height > 0.0
                && metrics.offset.y + metrics.viewport.height + LOAD_AHEAD
                    >= metrics.content.height;
            if scrolled && near_end {
                state.load_more();
            }
        });
        node
    }
}
