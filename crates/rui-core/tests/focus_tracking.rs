//! Focus tracking signal tests for `TreeHandle::focused_node` and
//! `TreeHandle::is_focused_within`.

use rui_core::events::{InputEvent, Modifiers, WindowEvent};
use rui_core::geom::Rect;
use rui_core::overlay::Portal;
use rui_core::reactive::{effect, signal};
use rui_core::tree::{NodeId, UiTree};
use rui_core::view::{NodeRef, div};

fn flush(tree: &mut UiTree) {
    tree.handle_event(InputEvent::ModifiersChanged(Modifiers::NONE));
}

#[test]
fn focused_node_signal_tracks_descendants_and_removal() {
    let mut tree = UiTree::new();
    let parent_ref = NodeRef::new();
    let first_ref = NodeRef::new();
    let second_ref = NodeRef::new();
    let outside_ref = NodeRef::new();
    let root = tree.mount_view(
        div()
            .child(
                div()
                    .node_ref(parent_ref.clone())
                    .child(div().node_ref(first_ref.clone()))
                    .child(div().node_ref(second_ref.clone())),
            )
            .child(div().node_ref(outside_ref.clone())),
    );
    let parent = parent_ref.id().expect("parent bound");
    let first = first_ref.id().expect("first bound");
    let second = second_ref.id().expect("second bound");
    let outside = outside_ref.id().expect("outside bound");
    let focused = tree.handle().focused_node();
    assert_eq!(focused.get(), None);
    assert!(!tree.handle().is_focused_within(parent));
    assert!(!tree.handle().is_focused_within(root));

    let seen = signal(Vec::<Option<NodeId>>::new());
    let _effect = effect(move || {
        seen.update(|values| values.push(focused.get()));
    });

    tree.handle().request_focus(first, true);
    flush(&mut tree);
    assert_eq!(focused.get(), Some(first));
    assert!(tree.handle().is_focused_within(parent));
    assert!(tree.handle().is_focused_within(root));
    assert!(!tree.handle().is_focused_within(outside));

    // Moving focus between two descendants keeps the parent protected.
    tree.handle().request_focus(second, true);
    flush(&mut tree);
    assert_eq!(focused.get(), Some(second));
    assert!(tree.handle().is_focused_within(parent));

    tree.handle().request_focus(outside, true);
    flush(&mut tree);
    assert_eq!(focused.get(), Some(outside));
    assert!(!tree.handle().is_focused_within(parent));

    // Removing the focused subtree clears focus and the snapshot.
    tree.handle().request_focus(first, true);
    flush(&mut tree);
    tree.remove_subtree(first);
    assert_eq!(focused.get(), None);
    assert!(!tree.handle().is_focused_within(parent));
    assert_eq!(
        seen.get(),
        vec![
            None,
            Some(first),
            Some(second),
            Some(outside),
            Some(first),
            None
        ]
    );

    // A fresh root resets the focus signal.
    tree.handle().request_focus(second, true);
    flush(&mut tree);
    assert_eq!(focused.get(), Some(second));
    tree.mount_view(div());
    assert_eq!(focused.get(), None);
    assert!(!tree.handle().is_focused_within(parent));
}

#[test]
fn portal_content_counts_as_focused_within_its_logical_trigger_environment() {
    let mut tree = UiTree::new();
    let trigger_area = NodeRef::new();
    let portal_inside = NodeRef::new();
    let outside_ref = NodeRef::new();
    let root = tree.mount_view(
        div()
            .node_ref(trigger_area.clone())
            .child(
                Portal::new()
                    .anchor(Rect::new(10.0, 10.0, 10.0, 10.0))
                    .child(div().node_ref(portal_inside.clone())),
            )
            .child(div().node_ref(outside_ref.clone())),
    );
    let trigger = trigger_area.id().expect("trigger area bound");
    let inside = portal_inside.id().expect("portal content bound");
    let outside = outside_ref.id().expect("outside bound");
    let focused = tree.handle().focused_node();

    tree.handle().request_focus(inside, true);
    flush(&mut tree);
    assert_eq!(focused.get(), Some(inside));
    assert!(
        tree.handle().is_focused_within(trigger),
        "portal content is logically within its trigger environment"
    );
    assert!(tree.handle().is_focused_within(root));
    assert!(!tree.handle().is_focused_within(outside));
}

#[test]
fn window_focus_is_reported_without_a_focused_node() {
    let mut tree = UiTree::new();
    tree.mount_view(div());
    let focused = tree.handle().window_focused();
    let seen = signal(Vec::new());
    effect(move || {
        let now = focused.get();
        rui_core::reactive::untrack(|| seen.update(|values| values.push(now)));
    });

    for value in [false, false, true] {
        tree.handle_event(InputEvent::Window(WindowEvent::Focused(value)));
    }

    assert_eq!(seen.get_untracked(), [true, false, true]);
    assert_eq!(tree.handle().focused_node().get(), None);
}

#[test]
fn window_focus_read_late_starts_with_the_last_report() {
    let mut tree = UiTree::new();
    tree.handle_event(InputEvent::Window(WindowEvent::Focused(false)));
    assert!(!tree.handle().window_focused().get());
}
