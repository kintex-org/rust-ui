//! Integration tests for the M0 core contracts: reactivity, tree, events, lists, overlays, scroll.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rui_core::events::{Event, ImeEvent, InputEvent, Modifiers, WindowEvent};
use rui_core::geom::{Insets, Point, Rect, Size};
use rui_core::list::{ListKey, reconcile_keys};
use rui_core::overlay::{OverlayOptions, OverlayStack, Placement, Side, position_overlay};
use rui_core::reactive::{
    Owner, batch, effect, memo, provide_context, signal, untrack, use_context,
};
use rui_core::scroll::ScrollState;
use rui_core::tree::UiTree;
use rui_core::view::{Children, div, text};

#[test]
fn batch_coalesces_effect_runs() {
    let count = signal(0_i32);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let _effect = effect(move || {
        log.borrow_mut().push(count.get());
    });
    assert_eq!(&*seen.borrow(), &[0]);
    batch(|| {
        count.set(1);
        count.set(2);
    });
    assert_eq!(&*seen.borrow(), &[0, 2]);
}

#[test]
fn memo_recomputes_only_after_source_changes() {
    let base = signal(2_i32);
    let doubled = memo(move || base.get() * 2);
    assert_eq!(doubled.get(), 4);
    base.set(5);
    assert_eq!(doubled.get(), 10);
    assert_eq!(untrack(|| base.get()), 5);
}

#[test]
fn owner_provides_and_scopes_context() {
    let owner = Owner::new();
    let found = owner.with(|| {
        provide_context(41_u32);
        use_context::<u32>()
    });
    assert_eq!(found, Some(41));
    assert_eq!(use_context::<u32>(), None);
}

#[test]
fn tree_focuses_and_dispatches_text_input() {
    let mut tree = UiTree::new();
    let received = Rc::new(Cell::new(0_u32));
    let counter = received.clone();
    let root = tree.mount_view(
        div()
            .on(Event::TextInput, move |_ctx| {
                counter.set(counter.get() + 1);
            })
            .child(text("Hello")),
    );
    assert_eq!(tree.root(), Some(root));
    assert_eq!(tree.node(root).expect("root node").children().len(), 1);

    tree.focus_mut().focus(root, true);
    assert_eq!(tree.focus().focused(), Some(root));
    assert!(tree.handle_event(InputEvent::Ime(ImeEvent::Commit(String::from("Hi")))));
    assert_eq!(received.get(), 1);

    let modifiers = Modifiers::new(true, false, false, false);
    assert!(tree.handle_event(InputEvent::ModifiersChanged(modifiers)));
    assert!(!tree.handle_event(InputEvent::ModifiersChanged(modifiers)));

    assert!(tree.handle_event(InputEvent::Window(WindowEvent::Focused(false))));
    assert_eq!(tree.focus().focused(), None);
    assert!(!tree.handle_event(InputEvent::Ime(ImeEvent::Commit(String::from("Hi")))));
}

#[test]
fn children_mount_as_traversable_fragment() {
    let mut tree = UiTree::new();
    let children = Children::new().child(div()).child(text("x"));
    let root = tree.mount_view(children);
    let node = tree.node(root).expect("fragment");
    assert!(node.is_fragment());
    assert_eq!(node.children().len(), 2);
}

#[test]
fn geometry_rect_inset_and_hit_test() {
    let rect = Rect::new(10.0, 20.0, 100.0, 40.0);
    assert!(rect.contains(Point::new(50.0, 30.0)));
    assert!(!rect.contains(Point::new(0.0, 0.0)));
    let inner = rect.inset(Insets::all(4.0));
    assert_eq!(inner.size, Size::new(92.0, 32.0));
}

#[test]
fn keyed_reconciliation_reports_kept_moved_removed_inserted() {
    let prev = [ListKey::from(1_u64), ListKey::from(2_u64)];
    let next = [ListKey::from(2_u64), ListKey::from(3_u64)];
    let diff = reconcile_keys(&prev, &next);
    assert_eq!(diff.kept, vec![(1, 0)]);
    assert_eq!(diff.moved, vec![(1, 0)]);
    assert_eq!(diff.removed, vec![0]);
    assert_eq!(diff.inserted, vec![1]);
}

#[test]
fn scroll_state_clamps_offsets() {
    let mut scroll = ScrollState::new(Size::new(100.0, 100.0), Size::new(100.0, 250.0));
    scroll.scroll_by(Point::new(0.0, -20.0));
    assert_eq!(scroll.offset, Point::ZERO);
    scroll.scroll_by(Point::new(0.0, 500.0));
    assert_eq!(scroll.offset.y, 150.0);
    assert_eq!(scroll.max_offset(), Point::new(0.0, 150.0));
    scroll.set_metrics(Size::new(100.0, 100.0), Size::new(100.0, 80.0));
    assert_eq!(scroll.offset, Point::ZERO);
}

#[test]
fn overlay_stack_orders_and_positions_layers() {
    let mut stack = OverlayStack::new();
    let popover = stack.open(None, OverlayOptions::default());
    let modal = stack.open(
        None,
        OverlayOptions {
            modal: true,
            ..OverlayOptions::default()
        },
    );
    assert_eq!(stack.len(), 2);
    assert_eq!(stack.top().map(|overlay| overlay.id), Some(modal));
    assert_eq!(stack.top_modal().map(|overlay| overlay.id), Some(modal));
    assert!(stack.remove(modal).is_some());
    assert!(stack.top_modal().is_none());
    assert_eq!(stack.top().map(|overlay| overlay.id), Some(popover));

    let anchor = Rect::new(100.0, 100.0, 80.0, 32.0);
    let placement = Placement {
        side: Side::Bottom,
        ..Placement::default()
    };
    let placed = position_overlay(
        anchor,
        Size::new(120.0, 40.0),
        placement,
        Size::new(800.0, 600.0),
    );
    assert_eq!(placed.origin.y, 132.0);
}
