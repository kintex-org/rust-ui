//! GPU-free behavior tests for toast kinds, actions, and replacing by id.

mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use rui_core::access::AccessRole;
use rui_core::events::{NamedKey, PointerPhase};
use rui_core::geom::{Point, Size};
use rui_core::tree::NodeKind;
use rui_core::view::{Children, text};
use rui_primitives::toast::{
    Provider, ProviderProps, Queue, ToastAction, ToastData, ToastKind, Viewport, ViewportProps,
};
use support::class;
use support::tree::TreeHarness;

const SIZE: Size = Size::new(640.0, 480.0);
const DURATION: Duration = Duration::from_millis(1000);

/// Mounts a viewport whose toasts hide after [`DURATION`].
fn host(queue: &Queue) -> TreeHarness {
    TreeHarness::new(Provider(
        ProviderProps::builder()
            .queue(queue.clone())
            .duration(DURATION)
            .children(
                Children::new().child(Viewport(
                    ViewportProps::builder()
                        .class(class("w-[300px] h-[200px]"))
                        .item_class(class("w-[240px] h-[60px]"))
                        .close_class(class("w-[24px] h-[20px]"))
                        .action_class(class("w-[60px] h-[20px]"))
                        .cancel_class(class("w-[60px] h-[20px]"))
                        .icon(|kind| text(format!("icon-{}", kind.as_str())))
                        .build(),
                )),
            )
            .build(),
    ))
}

/// Lets the tree settle without moving the clock.
fn settle(harness: &mut TreeHarness) {
    for _ in 0..3 {
        harness.frame_at_now(SIZE);
    }
}

/// Moves the clock and settles.
fn wait(harness: &mut TreeHarness, millis: u64) {
    harness.advance(Duration::from_millis(millis));
    settle(harness);
}

/// Every text below the node, in document order.
fn texts(harness: &TreeHarness, test_id: &str) -> Vec<String> {
    fn walk(harness: &TreeHarness, id: rui_core::NodeId, out: &mut Vec<String>) {
        let node = harness.tree.node(id).expect("node");
        if let NodeKind::Text { content } = node.kind() {
            out.push(content.get());
        }
        for child in node.children() {
            walk(harness, *child, out);
        }
    }
    let mut out = Vec::new();
    walk(harness, harness.find(test_id).expect("toast"), &mut out);
    out
}

#[test]
fn every_kind_has_its_role_and_data_kind() {
    for (toast, kind, role) in [
        (ToastData::info("t"), "info", AccessRole::Status),
        (ToastData::success("t"), "success", AccessRole::Status),
        (ToastData::warning("t"), "warning", AccessRole::Status),
        (ToastData::loading("t"), "loading", AccessRole::Status),
        (ToastData::error("t"), "error", AccessRole::Alert),
    ] {
        let queue = Queue::new();
        let mut harness = host(&queue);
        queue.push(toast.id(1));
        settle(&mut harness);
        let node = harness.find("toast-1").expect("toast");
        assert_eq!(harness.attr(node, "data-kind").as_deref(), Some(kind));
        assert_eq!(harness.a11y("toast-1").expect("access").role, role);
        assert_eq!(texts(&harness, "toast-1")[0], format!("icon-{kind}"));
    }
}

#[test]
fn loading_never_times_out_even_with_a_duration() {
    let queue = Queue::new();
    let mut harness = host(&queue);
    queue.push(ToastData::loading("Uploading").id(1).duration(DURATION));
    settle(&mut harness);
    assert!(harness.frame_at_now(SIZE).next_wakeup.is_none());
    wait(&mut harness, 3_600_000);
    assert_eq!(queue.len(), 1);

    // Hovering and leaving must not start a timer either.
    let center = bounds_center(&harness, "toast-1");
    harness.pointer(PointerPhase::Enter, center, false);
    harness.pointer(PointerPhase::Leave, center, false);
    wait(&mut harness, 3_600_000);
    assert_eq!(queue.len(), 1);
}

fn bounds_center(harness: &TreeHarness, test_id: &str) -> Point {
    let id = harness.find(test_id).expect("node");
    harness.tree.node(id).expect("node").bounds().center()
}

#[test]
fn push_with_a_queued_id_replaces_in_place() {
    let queue = Queue::new();
    let mut harness = host(&queue);
    queue.push(ToastData::loading("Uploading").id(1));
    queue.push(ToastData::info("Other").id(2));
    settle(&mut harness);
    let node = harness.find("toast-1").expect("toast");

    queue.push(
        ToastData::error("Upload failed")
            .id(1)
            .description("No connection."),
    );
    settle(&mut harness);
    let ids: Vec<u64> = queue.signal().get().iter().map(|toast| toast.id).collect();
    assert_eq!(ids, [1, 2], "no duplicate, same position");
    assert_eq!(harness.find("toast-1"), Some(node), "same element");
    assert_eq!(harness.attr(node, "data-kind").as_deref(), Some("error"));
    assert_eq!(
        harness.a11y("toast-1").expect("access").role,
        AccessRole::Alert
    );
    assert_eq!(
        texts(&harness, "toast-1"),
        ["icon-error", "Upload failed", "No connection.", "×"]
    );

    queue.push(ToastData::success("Uploaded").id(1));
    settle(&mut harness);
    assert_eq!(
        texts(&harness, "toast-1"),
        ["icon-success", "Uploaded", "×"]
    );
}

#[test]
fn update_reports_whether_the_toast_was_queued() {
    let queue = Queue::new();
    assert!(!queue.update(1, ToastData::success("Uploaded")));
    assert!(queue.is_empty(), "a dismissed toast does not come back");
    queue.push(ToastData::loading("Uploading").id(1));
    assert!(queue.update(1, ToastData::success("Uploaded").id(99)));
    let items = queue.signal().get();
    assert_eq!(items.len(), 1);
    assert_eq!((items[0].id, items[0].kind), (1, ToastKind::Success));
}

#[test]
fn replacing_restarts_the_timer_with_the_new_duration() {
    let queue = Queue::new();
    let mut harness = host(&queue);
    queue.push(ToastData::loading("Uploading").id(1));
    settle(&mut harness);

    // The window was idle for a minute: the timer counts from now on, not
    // from the last frame.
    harness.advance(Duration::from_secs(60));
    queue.push(
        ToastData::success("Uploaded")
            .id(1)
            .duration(Duration::from_millis(300)),
    );
    settle(&mut harness);
    wait(&mut harness, 299);
    assert_eq!(queue.len(), 1);
    wait(&mut harness, 1);
    assert_eq!(queue.len(), 0);
}

#[test]
fn replacing_discards_the_old_deadline_even_with_equal_content() {
    let queue = Queue::new();
    let mut harness = host(&queue);
    let toast = ToastData::info("Copied").id(1);
    queue.push(toast.clone());
    settle(&mut harness);
    wait(&mut harness, 900);

    // The old deadline is due in the same frame that shows the replacement.
    queue.push(toast.clone());
    assert_eq!(queue.signal().get(), [toast]);
    wait(&mut harness, 100);
    assert_eq!(queue.len(), 1, "the old timer does not hide the new toast");
    wait(&mut harness, 999);
    assert_eq!(queue.len(), 1);
    wait(&mut harness, 1);
    assert_eq!(queue.len(), 0);
}

#[test]
fn replacing_a_timed_toast_with_loading_stops_the_timer() {
    let queue = Queue::new();
    let mut harness = host(&queue);
    queue.push(ToastData::error("Failed").id(1));
    settle(&mut harness);
    queue.push(ToastData::loading("Retrying").id(1));
    settle(&mut harness);
    wait(&mut harness, 60_000);
    assert_eq!(queue.len(), 1);
}

#[test]
fn a_hovered_toast_stays_paused_when_it_is_replaced() {
    let queue = Queue::new();
    let mut harness = host(&queue);
    queue.push(ToastData::info("One").id(1));
    settle(&mut harness);
    let center = bounds_center(&harness, "toast-1");
    harness.pointer(PointerPhase::Enter, center, false);
    queue.push(
        ToastData::success("Two")
            .id(1)
            .duration(Duration::from_millis(400)),
    );
    settle(&mut harness);
    wait(&mut harness, 60_000);
    assert_eq!(queue.len(), 1, "still hovered");

    harness.pointer(PointerPhase::Leave, center, false);
    wait(&mut harness, 300);
    assert_eq!(queue.len(), 1, "the new duration starts on leave");
    wait(&mut harness, 100);
    assert_eq!(queue.len(), 0);
}

#[test]
fn focus_keeps_the_toast_paused_after_the_pointer_left() {
    let queue = Queue::new();
    let mut harness = host(&queue);
    queue.push(ToastData::info("One").id(1));
    settle(&mut harness);
    harness.key(NamedKey::Tab);
    assert_eq!(harness.focused(), harness.find("toast-1-close"));
    let center = bounds_center(&harness, "toast-1");
    harness.pointer(PointerPhase::Enter, center, false);
    harness.pointer(PointerPhase::Leave, center, false);
    wait(&mut harness, 60_000);
    assert_eq!(queue.len(), 1);
}

#[test]
fn actions_are_named_buttons_in_tab_order() {
    let queue = Queue::new();
    let mut harness = host(&queue);
    queue.push(
        ToastData::info("Archived")
            .id(1)
            .action("Undo", |_| {})
            .cancel("Keep", |_| {}),
    );
    settle(&mut harness);
    for (test_id, label) in [
        ("toast-1-cancel", "Keep"),
        ("toast-1-action", "Undo"),
        ("toast-1-close", "Dismiss"),
    ] {
        let access = harness.a11y(test_id).expect("button");
        assert_eq!(access.role, AccessRole::Button);
        assert_eq!(access.label.as_deref(), Some(label));
        harness.key(NamedKey::Tab);
        assert_eq!(harness.focused(), harness.find(test_id), "{test_id}");
    }
    wait(&mut harness, 60_000);
    assert_eq!(queue.len(), 1, "moving the focus inside keeps the pause");
}

#[test]
fn activating_runs_the_callback_once_and_dismisses() {
    for input in ["click", "enter", "space"] {
        let queue = Queue::new();
        let mut harness = host(&queue);
        let calls = Rc::new(RefCell::new(Vec::new()));
        let log = calls.clone();
        queue.push(
            ToastData::info("Archived")
                .id(7)
                .action("Undo", move |event| log.borrow_mut().push(event.toast_id())),
        );
        settle(&mut harness);
        match input {
            "click" => harness.click(harness.find("toast-7-action").expect("action")),
            key => {
                harness.key(NamedKey::Tab);
                harness.key(if key == "enter" {
                    NamedKey::Enter
                } else {
                    NamedKey::Space
                });
            }
        }
        settle(&mut harness);
        assert_eq!(*calls.borrow(), [7], "{input}");
        assert!(queue.is_empty(), "{input}");
        assert!(harness.find("toast-7").is_none(), "{input}");
    }
}

#[test]
fn the_callback_can_keep_or_replace_the_toast() {
    let queue = Queue::new();
    let mut harness = host(&queue);
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    let retry = queue.clone();
    queue.push(
        ToastData::error("Upload failed")
            .id(1)
            .cancel("Details", move |event| {
                count.set(count.get() + 1);
                event.prevent_dismiss();
            })
            .action("Retry", move |event| {
                retry.push(ToastData::loading("Uploading").id(event.toast_id()));
            }),
    );
    settle(&mut harness);
    let details = harness.find("toast-1-cancel").expect("details");
    harness.click(details);
    harness.click(details);
    assert_eq!((calls.get(), queue.len()), (2, 1), "prevented");

    harness.click(harness.find("toast-1-action").expect("retry"));
    settle(&mut harness);
    assert_eq!(queue.len(), 1, "the replacement stays");
    assert_eq!(queue.signal().get()[0].kind, ToastKind::Loading);
}

#[test]
fn replacing_keeps_the_focus() {
    let queue = Queue::new();
    let mut harness = host(&queue);
    queue.push(ToastData::loading("Uploading").id(1).action("Hide", |_| {}));
    settle(&mut harness);
    harness.key(NamedKey::Tab);
    let action = harness.find("toast-1-action").expect("action");
    assert_eq!(harness.focused(), Some(action));

    // The same slot keeps its element, with the new label and callback.
    let opened = Rc::new(Cell::new(false));
    let flag = opened.clone();
    queue.push(
        ToastData::success("Uploaded")
            .id(1)
            .action("Open", move |event| {
                flag.set(true);
                event.prevent_dismiss();
            }),
    );
    settle(&mut harness);
    assert_eq!(harness.focused(), Some(action));
    assert_eq!(
        harness.a11y("toast-1-action").unwrap().label.as_deref(),
        Some("Open")
    );
    harness.key(NamedKey::Enter);
    assert!(opened.get());

    // Without the button the focus moves to the close button and still pauses.
    queue.push(ToastData::success("Done").id(1));
    settle(&mut harness);
    assert!(harness.find("toast-1-action").is_none());
    assert_eq!(harness.focused(), harness.find("toast-1-close"));
    wait(&mut harness, 60_000);
    assert_eq!(queue.len(), 1);
}

#[test]
fn equality_compares_content_and_callback_identity() {
    let undo = ToastAction::new("Undo", |_| {});
    let mut first = ToastData::info("Archived").id(1);
    first.action = Some(undo.clone());
    assert_eq!(first, first.clone());
    let mut second = ToastData::info("Archived").id(1);
    assert_ne!(first, second);
    second.action = Some(undo);
    assert_eq!(first, second);
    second.action = Some(ToastAction::new("Undo", |_| {}));
    assert_ne!(first, second);
}
