//! GPU-free behavior tests for the overlay primitives.

mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rui_core::access::AccessRole;
use rui_core::events::NamedKey;
use rui_core::geom::Point;
use rui_core::reactive::{Signal, signal};
use rui_core::view::{Children, View, text};
use rui_primitives::dialog::{
    Close, CloseProps, Content, ContentProps, Description, DescriptionProps, Overlay, OverlayProps,
    Root, RootProps, Title, TitleProps, Trigger, TriggerProps,
};
use support::class;
use support::tree::TreeHarness;

/// Appends the requested state to a log.
fn log_state(log: &Rc<RefCell<Vec<bool>>>, state: bool) {
    log.borrow_mut().push(state);
}

/// Returns a dialog with a title, description, and close button.
fn dialog(open: Signal<bool>, log: &Rc<RefCell<Vec<bool>>>) -> impl View {
    let changes = log.clone();
    let target = open;
    Root(
        RootProps::builder()
            .open(open)
            .on_open_change(move |value| {
                log_state(&changes, value);
                target.set(value);
            })
            .test_id("root")
            .children(
                Children::new()
                    .child(Trigger(
                        TriggerProps::builder()
                            .label("Open")
                            .test_id("trigger")
                            .class(class("w-[80px] h-[30px]"))
                            .children(Children::new().child(text("Open")))
                            .build(),
                    ))
                    .child(Overlay(
                        OverlayProps::builder()
                            .test_id("overlay")
                            .class(class("w-[640px] h-[480px]"))
                            .build(),
                    ))
                    .child(Content(
                        ContentProps::builder()
                            .test_id("content")
                            .class(class("w-[300px] h-[200px]"))
                            .content(|| {
                                Children::new()
                                    .child(Title(
                                        TitleProps::builder()
                                            .test_id("title")
                                            .children(Children::new().child(text("Delete project")))
                                            .build(),
                                    ))
                                    .child(Description(
                                        DescriptionProps::builder()
                                            .test_id("description")
                                            .children(
                                                Children::new().child(text("Cannot be undone.")),
                                            )
                                            .build(),
                                    ))
                                    .child(Close(
                                        CloseProps::builder()
                                            .label("Close")
                                            .test_id("close")
                                            .class(class("w-[60px] h-[24px]"))
                                            .build(),
                                    ))
                            })
                            .build(),
                    )),
            )
            .build(),
    )
}

#[test]
fn dialog_opens_from_trigger_with_role_and_linked_labels() {
    let open = signal(false);
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(dialog(open, &log));
    assert!(harness.find("content").is_none());
    let trigger = harness.find("trigger").expect("trigger");
    assert_eq!(
        harness.attr(trigger, "aria-haspopup").as_deref(),
        Some("dialog")
    );
    assert_eq!(
        harness.attr(trigger, "aria-expanded").as_deref(),
        Some("false")
    );

    harness.click(trigger);
    harness.frame();
    assert_eq!(
        harness.attr(trigger, "aria-expanded").as_deref(),
        Some("true")
    );
    let content = harness.find("content").expect("content");
    let title = harness.find("title").expect("title");
    let description = harness.find("description").expect("description");
    assert_eq!(harness.attr(content, "data-state").as_deref(), Some("open"));
    assert_eq!(harness.attr(content, "aria-modal").as_deref(), Some("true"));
    assert_eq!(
        harness.attr(content, "aria-labelledby"),
        harness.attr(title, "id"),
        "title is linked as the label"
    );
    assert_eq!(
        harness.attr(content, "aria-describedby"),
        harness.attr(description, "id"),
        "description is linked as the description"
    );
    let access = harness.a11y("content").expect("content access node");
    assert_eq!(access.role, AccessRole::Dialog);
    assert!(access.modal);
    assert_eq!(access.label.as_deref(), Some("Delete project"));
    assert_eq!(access.description.as_deref(), Some("Cannot be undone."));
}

#[test]
fn dialog_traps_focus_and_returns_it_to_the_trigger() {
    let open = signal(false);
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(dialog(open, &log));
    let trigger = harness.find("trigger").expect("trigger");
    harness.click(trigger);
    harness.frame();
    let close = harness.find("close").expect("close");
    assert_eq!(harness.focused(), Some(close), "focus enters the content");

    harness.key(NamedKey::Tab);
    assert_eq!(harness.focused(), Some(close), "focus stays trapped");

    harness.key(NamedKey::Escape);
    for _ in 0..3 {
        harness.frame();
    }
    assert!(harness.find("content").is_none());
    assert_eq!(
        harness.focused(),
        Some(trigger),
        "focus returns to the trigger"
    );
}

#[test]
fn dialog_closes_on_outside_click_but_not_from_inside() {
    let open = signal(false);
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(dialog(open, &log));
    let trigger = harness.find("trigger").expect("trigger");
    harness.click(trigger);
    harness.frame();
    let content = harness.find("content").expect("content");
    harness.click(content);
    assert!(
        harness.find("content").is_some(),
        "a press inside keeps the dialog open"
    );

    let outside = Point::new(600.0, 460.0);
    harness.pointer(rui_core::events::PointerPhase::Down, outside, true);
    harness.pointer(rui_core::events::PointerPhase::Up, outside, false);
    for _ in 0..3 {
        harness.frame();
    }
    assert!(harness.find("content").is_none());
}

#[test]
fn dialog_close_button_closes_and_reports() {
    let open = signal(false);
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(dialog(open, &log));
    let trigger = harness.find("trigger").expect("trigger");
    harness.click(trigger);
    harness.frame();
    let close = harness.find("close").expect("close");
    harness.click(close);
    for _ in 0..3 {
        harness.frame();
    }
    assert_eq!(log.borrow().last(), Some(&false));
    assert!(harness.find("content").is_none());
}

/// Returns an outer dialog whose content hosts a second, inner dialog.
fn nested_dialog(outer: Signal<bool>, inner: Signal<bool>) -> impl View {
    Root(
        RootProps::builder()
            .open(outer)
            .on_open_change(move |value| outer.set(value))
            .children(
                Children::new()
                    .child(Trigger(
                        TriggerProps::builder()
                            .label("Open outer")
                            .test_id("outer-trigger")
                            .class(class("w-[80px] h-[30px]"))
                            .build(),
                    ))
                    .child(Overlay(
                        OverlayProps::builder()
                            .test_id("outer-overlay")
                            .class(class("w-[640px] h-[480px]"))
                            .build(),
                    ))
                    .child(Content(
                        ContentProps::builder()
                            .test_id("outer-content")
                            .class(class("w-[300px] h-[200px]"))
                            .content(move || {
                                Children::new()
                                    .child(Title(
                                        TitleProps::builder()
                                            .test_id("outer-title")
                                            .children(Children::new().child(text("Outer")))
                                            .build(),
                                    ))
                                    .child(Root(
                                        RootProps::builder()
                                            .open(inner)
                                            // The stub layout stacks children
                                            // without a height class on top of
                                            // each other; the height keeps the
                                            // outer close button clear of the
                                            // inner trigger.
                                            .class(class("w-[200px] h-[60px]"))
                                            .on_open_change(move |value| inner.set(value))
                                            .children(
                                                Children::new()
                                                    .child(Trigger(
                                                        TriggerProps::builder()
                                                            .label("Open inner")
                                                            .test_id("inner-trigger")
                                                            .class(class("w-[80px] h-[30px]"))
                                                            .build(),
                                                    ))
                                                    .child(Overlay(
                                                        OverlayProps::builder()
                                                            .test_id("inner-overlay")
                                                            .class(class("w-[640px] h-[480px]"))
                                                            .build(),
                                                    ))
                                                    .child(Content(
                                                        ContentProps::builder()
                                                            .test_id("inner-content")
                                                            .class(class("w-[200px] h-[100px]"))
                                                            .content(|| {
                                                                Children::new().child(Close(
                                                                    CloseProps::builder()
                                                                        .label("Close inner")
                                                                        .test_id("inner-close")
                                                                        .class(class(
                                                                            "w-[60px] h-[24px]",
                                                                        ))
                                                                        .build(),
                                                                ))
                                                            })
                                                            .build(),
                                                    )),
                                            )
                                            .build(),
                                    ))
                                    .child(Close(
                                        CloseProps::builder()
                                            .label("Close outer")
                                            .test_id("outer-close")
                                            .class(class("w-[60px] h-[24px]"))
                                            .build(),
                                    ))
                            })
                            .build(),
                    )),
            )
            .build(),
    )
}

#[test]
fn dialog_nested_dialogs_close_from_the_top_down() {
    let outer = signal(false);
    let inner = signal(false);
    let mut harness = TreeHarness::new(nested_dialog(outer, inner));
    let outer_trigger = harness.find("outer-trigger").expect("outer trigger");
    harness.click(outer_trigger);
    harness.frame();
    assert!(harness.find("outer-content").is_some());
    assert!(harness.find("inner-content").is_none());

    let inner_trigger = harness.find("inner-trigger").expect("inner trigger");
    harness.click(inner_trigger);
    harness.frame();
    assert!(
        harness.find("inner-content").is_some(),
        "inner dialog opens"
    );
    assert!(harness.find("outer-content").is_some(), "outer stays open");

    // Escape and outside presses act on the topmost layer only.
    harness.key(NamedKey::Escape);
    for _ in 0..3 {
        harness.frame();
    }
    assert!(harness.find("inner-content").is_none(), "inner closed");
    assert!(harness.find("outer-content").is_some(), "outer still open");
    assert_eq!(
        harness.focused(),
        Some(inner_trigger),
        "focus returns to the inner trigger"
    );

    harness.key(NamedKey::Escape);
    for _ in 0..3 {
        harness.frame();
    }
    assert!(harness.find("outer-content").is_none(), "outer closed");
    assert_eq!(
        harness.focused(),
        Some(outer_trigger),
        "focus returns to the outer trigger"
    );
}

/// Returns an alert dialog with a title, cancel, and action button.
fn alert_dialog(
    open: Signal<bool>,
    log: &Rc<RefCell<Vec<bool>>>,
    actions: &Rc<Cell<u32>>,
) -> impl View {
    let changes = log.clone();
    let actions = actions.clone();
    let target = open;
    alert_dialog_root(open, changes, actions, target)
}

fn alert_dialog_root(
    open: Signal<bool>,
    changes: Rc<RefCell<Vec<bool>>>,
    actions: Rc<Cell<u32>>,
    target: Signal<bool>,
) -> impl View {
    use rui_primitives::alert_dialog::{
        Action, ActionProps, Cancel, CancelProps, Content, ContentProps, Root, RootProps, Title,
        TitleProps, Trigger, TriggerProps,
    };
    Root(
        RootProps::builder()
            .open(open)
            .on_open_change(move |value| {
                log_state(&changes, value);
                target.set(value);
            })
            .test_id("root")
            .children(
                Children::new()
                    .child(Trigger(
                        TriggerProps::builder()
                            .label("Delete")
                            .test_id("trigger")
                            .class(class("w-[80px] h-[30px]"))
                            .build(),
                    ))
                    .child(Content(
                        ContentProps::builder()
                            .test_id("content")
                            .class(class("w-[300px] h-[200px]"))
                            .content(move || {
                                let actions = actions.clone();
                                Children::new()
                                    .child(Title(
                                        TitleProps::builder()
                                            .test_id("title")
                                            .children(Children::new().child(text("Delete?")))
                                            .build(),
                                    ))
                                    .child(Cancel(
                                        CancelProps::builder()
                                            .label("Cancel")
                                            .test_id("cancel")
                                            .class(class("w-[60px] h-[24px]"))
                                            .build(),
                                    ))
                                    .child(Action(
                                        ActionProps::builder()
                                            .label("Delete")
                                            .test_id("action")
                                            .class(class("w-[60px] h-[24px]"))
                                            .on_action(move || actions.set(actions.get() + 1))
                                            .build(),
                                    ))
                            })
                            .build(),
                    )),
            )
            .build(),
    )
}

#[test]
fn alert_dialog_focuses_cancel_and_ignores_outside_click() {
    let open = signal(false);
    let log = Rc::new(RefCell::new(Vec::new()));
    let actions = Rc::new(Cell::new(0_u32));
    let mut harness = TreeHarness::new(alert_dialog(open, &log, &actions));
    let trigger = harness.find("trigger").expect("trigger");
    assert_eq!(
        harness.attr(trigger, "aria-haspopup").as_deref(),
        Some("alertdialog")
    );
    harness.click(trigger);
    harness.frame();
    let content = harness.find("content").expect("content");
    let cancel = harness.find("cancel").expect("cancel");
    let access = harness.a11y("content").expect("content access node");
    assert_eq!(access.role, AccessRole::AlertDialog);
    assert!(access.modal);
    assert_eq!(harness.focused(), Some(cancel), "focus starts on cancel");

    let outside = Point::new(600.0, 460.0);
    harness.pointer(rui_core::events::PointerPhase::Down, outside, true);
    harness.pointer(rui_core::events::PointerPhase::Up, outside, false);
    harness.frame();
    assert_eq!(
        harness.find("content"),
        Some(content),
        "a press beside the content keeps the alert dialog open"
    );
    assert_eq!(
        log.borrow().as_slice(),
        [true],
        "only opening requested a state change"
    );

    harness.key(NamedKey::Escape);
    for _ in 0..3 {
        harness.frame();
    }
    assert!(harness.find("content").is_none());
    assert_eq!(
        harness.focused(),
        Some(trigger),
        "focus returns to the trigger"
    );
}

#[test]
fn alert_dialog_action_runs_then_closes() {
    let open = signal(false);
    let log = Rc::new(RefCell::new(Vec::new()));
    let actions = Rc::new(Cell::new(0_u32));
    let mut harness = TreeHarness::new(alert_dialog(open, &log, &actions));
    let trigger = harness.find("trigger").expect("trigger");
    harness.click(trigger);
    harness.frame();
    let action = harness.find("action").expect("action");
    harness.click(action);
    for _ in 0..3 {
        harness.frame();
    }
    assert_eq!(actions.get(), 1);
    assert_eq!(log.borrow().last(), Some(&false));
    assert!(harness.find("content").is_none());
}

/// Returns a popover with a close button and a background button before it.
fn popover(
    open: Signal<bool>,
    log: &Rc<RefCell<Vec<bool>>>,
    side: rui_primitives::popover::Side,
) -> impl View {
    use rui_primitives::popover::{
        Close, CloseProps, Content, ContentProps, Root, RootProps, Trigger, TriggerProps,
    };
    let changes = log.clone();
    let target = open;
    rui_core::view::div()
        .class(class("w-[320px] h-[240px]"))
        .child(
            rui_core::view::div()
                .role(AccessRole::Button)
                .test_id("background")
                .class(class("w-[80px] h-[30px]")),
        )
        .child(rui_core::view::div().class(class("w-[1px] h-[120px]")))
        .child(Root(
            RootProps::builder()
                .open(open)
                .on_open_change(move |value| {
                    log_state(&changes, value);
                    target.set(value);
                })
                .test_id("root")
                .children(
                    Children::new()
                        .child(Trigger(
                            TriggerProps::builder()
                                .label("Details")
                                .test_id("trigger")
                                .class(class("w-[80px] h-[30px]"))
                                .build(),
                        ))
                        .child(Content(
                            ContentProps::builder()
                                .test_id("content")
                                .class(class("w-[60px] h-[80px]"))
                                .side(side)
                                .align(rui_primitives::popover::Align::End)
                                .offset(8.0)
                                .content(|| {
                                    Children::new().child(Close(
                                        CloseProps::builder()
                                            .label("Close")
                                            .test_id("close")
                                            .class(class("w-[60px] h-[24px]"))
                                            .build(),
                                    ))
                                })
                                .build(),
                        )),
                )
                .build(),
        ))
}

#[test]
fn popover_positions_at_the_anchor_and_reports_side() {
    let open = signal(false);
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(popover(open, &log, rui_primitives::popover::Side::Top));
    let trigger = harness.find("trigger").expect("trigger");
    assert_eq!(
        harness.attr(trigger, "aria-haspopup").as_deref(),
        Some("dialog")
    );
    harness.click(trigger);
    for _ in 0..2 {
        harness.frame();
    }
    let content = harness.find("content").expect("content");
    assert_eq!(harness.attr(content, "data-state").as_deref(), Some("open"));
    assert_eq!(harness.attr(content, "data-side").as_deref(), Some("top"));
    assert_eq!(harness.attr(content, "data-align").as_deref(), Some("end"));
    let anchor = harness.tree.node(trigger).unwrap().bounds();
    let placed = harness.tree.node(content).unwrap().bounds();
    assert_eq!(
        placed.bottom(),
        anchor.top() - 8.0,
        "offset above the anchor"
    );
    assert_eq!(placed.right(), anchor.right(), "end alignment");
    let access = harness.a11y("content").expect("content access node");
    assert_eq!(access.role, AccessRole::Dialog);
    assert!(!access.modal, "the popover is not modal");
}

#[test]
fn popover_closes_on_escape_and_returns_focus() {
    let open = signal(false);
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(popover(open, &log, rui_primitives::popover::Side::Bottom));
    let trigger = harness.find("trigger").expect("trigger");
    harness.click(trigger);
    harness.frame();
    let close = harness.find("close").expect("close");
    assert_eq!(
        harness.focused(),
        Some(close),
        "focus moves into the popover"
    );
    harness.key(NamedKey::Escape);
    for _ in 0..3 {
        harness.frame();
    }
    assert!(harness.find("content").is_none());
    assert_eq!(harness.focused(), Some(trigger));
}

#[test]
fn popover_is_not_modal_and_closes_on_outside_press() {
    let open = signal(false);
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(popover(open, &log, rui_primitives::popover::Side::Bottom));
    let trigger = harness.find("trigger").expect("trigger");
    harness.click(trigger);
    harness.frame();
    let background = harness.find("background").expect("background");
    harness.click(background);
    for _ in 0..3 {
        harness.frame();
    }
    assert!(harness.find("content").is_none());
    assert_eq!(
        log.borrow().as_slice(),
        [true, false],
        "open then outside dismissal"
    );
}

#[test]
fn popover_closes_when_focus_leaves() {
    let open = signal(false);
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(popover(open, &log, rui_primitives::popover::Side::Bottom));
    let trigger = harness.find("trigger").expect("trigger");
    harness.click(trigger);
    harness.frame();
    assert!(harness.find("content").is_some());
    // The popover is not modal, so Tab leaves it; the focus-outside dismissal
    // closes it once focus lands on the background button.
    harness.key(NamedKey::Tab);
    for _ in 0..3 {
        harness.frame();
    }
    assert!(harness.find("content").is_none());
    assert_eq!(log.borrow().as_slice(), [true, false]);
    let _ = open;
}

/// Builds one tooltip with the given test ids.
fn tooltip(
    trigger_id: &str,
    content_id: &str,
    open: Signal<bool>,
    log: &Rc<RefCell<Vec<bool>>>,
) -> impl View {
    use rui_primitives::tooltip::{Content, ContentProps, Root, RootProps, Trigger, TriggerProps};
    let changes = log.clone();
    let target = open;
    let trigger_id = trigger_id.to_string();
    let content_id = content_id.to_string();
    Root(
        RootProps::builder()
            .open(open)
            .class(class("w-[200px] h-[40px]"))
            .on_open_change(move |value| {
                log_state(&changes, value);
                target.set(value);
            })
            .children(
                Children::new()
                    .child(Trigger(
                        TriggerProps::builder()
                            .label("Help")
                            .test_id(trigger_id)
                            .class(class("w-[80px] h-[30px]"))
                            .children(Children::new().child(text("Help")))
                            .build(),
                    ))
                    .child(Content(
                        ContentProps::builder()
                            .test_id(content_id)
                            .class(class("w-[80px] h-[24px]"))
                            .side(rui_primitives::tooltip::Side::Bottom)
                            .content(|| Children::new().child(text("Hint")))
                            .build(),
                    )),
            )
            .build(),
    )
}

/// Returns two tooltips inside a provider with a short delay.
fn tooltip_pair(
    first: Signal<bool>,
    second: Signal<bool>,
    first_log: &Rc<RefCell<Vec<bool>>>,
    second_log: &Rc<RefCell<Vec<bool>>>,
) -> impl View {
    use rui_primitives::tooltip::{Provider, ProviderProps};
    Provider(
        ProviderProps::builder()
            .delay(std::time::Duration::from_millis(100))
            .skip_delay(std::time::Duration::from_millis(300))
            .children(
                Children::new()
                    .child(tooltip("first-trigger", "first-content", first, first_log))
                    .child(tooltip(
                        "second-trigger",
                        "second-content",
                        second,
                        second_log,
                    )),
            )
            .build(),
    )
}

fn pointer_at(
    harness: &mut TreeHarness,
    id: rui_core::tree::NodeId,
    phase: rui_core::events::PointerPhase,
) {
    let point = harness.tree.node(id).unwrap().bounds().center();
    harness.pointer(phase, point, false);
}

#[test]
fn tooltip_opens_after_the_hover_delay() {
    use rui_core::events::PointerPhase;

    let first = signal(false);
    let second = signal(false);
    let first_log = Rc::new(RefCell::new(Vec::new()));
    let second_log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(tooltip_pair(first, second, &first_log, &second_log));
    let trigger = harness.find("first-trigger").expect("trigger");
    pointer_at(&mut harness, trigger, PointerPhase::Enter);
    assert!(
        harness.find("first-content").is_none(),
        "the hover delay has not elapsed"
    );

    harness.advance(std::time::Duration::from_millis(100));
    harness.frame_at_now(rui_core::geom::Size::new(640.0, 480.0));
    harness.frame();
    let content = harness.find("first-content").expect("content");
    assert_eq!(harness.attr(content, "data-state").as_deref(), Some("open"));
    assert_eq!(
        harness.attr(trigger, "aria-describedby"),
        harness.attr(content, "id"),
        "the trigger describes itself with the content id"
    );
    let access = harness.a11y("first-content").expect("content access node");
    assert_eq!(access.role, AccessRole::Tooltip);
    assert_eq!(first_log.borrow().as_slice(), [true]);
}

#[test]
fn tooltip_opens_immediately_on_keyboard_focus_and_escape_closes() {
    let first = signal(false);
    let second = signal(false);
    let first_log = Rc::new(RefCell::new(Vec::new()));
    let second_log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(tooltip_pair(first, second, &first_log, &second_log));
    harness.key(NamedKey::Tab);
    let trigger = harness.find("first-trigger").expect("trigger");
    assert_eq!(harness.focused(), Some(trigger), "Tab focuses the trigger");
    assert!(
        harness.find("first-content").is_some(),
        "keyboard focus opens without delay"
    );

    harness.key(NamedKey::Escape);
    for _ in 0..3 {
        harness.frame();
    }
    assert!(harness.find("first-content").is_none());
    assert_eq!(first_log.borrow().as_slice(), [true, false]);
}

#[test]
fn provider_skips_the_delay_inside_the_window() {
    use rui_core::events::PointerPhase;

    let first = signal(false);
    let second = signal(false);
    let first_log = Rc::new(RefCell::new(Vec::new()));
    let second_log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(tooltip_pair(first, second, &first_log, &second_log));
    let first_trigger = harness.find("first-trigger").expect("first trigger");
    pointer_at(&mut harness, first_trigger, PointerPhase::Enter);
    harness.advance(std::time::Duration::from_millis(100));
    harness.frame_at_now(rui_core::geom::Size::new(640.0, 480.0));
    harness.frame();
    assert!(harness.find("first-content").is_some());
    pointer_at(&mut harness, first_trigger, PointerPhase::Leave);
    for _ in 0..3 {
        harness.frame();
    }
    assert!(harness.find("first-content").is_none());
    let closed_at = harness.now();

    let second_trigger = harness.find("second-trigger").expect("second trigger");
    pointer_at(&mut harness, second_trigger, PointerPhase::Enter);
    assert!(
        harness.find("second-content").is_some(),
        "the next tooltip opens without delay after {:?}",
        harness.now().saturating_duration_since(closed_at)
    );
    assert_eq!(second_log.borrow().as_slice(), [true]);
}

#[test]
fn provider_delay_applies_again_after_the_window() {
    use rui_core::events::PointerPhase;

    let first = signal(false);
    let second = signal(false);
    let first_log = Rc::new(RefCell::new(Vec::new()));
    let second_log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(tooltip_pair(first, second, &first_log, &second_log));
    let first_trigger = harness.find("first-trigger").expect("first trigger");
    pointer_at(&mut harness, first_trigger, PointerPhase::Enter);
    harness.advance(std::time::Duration::from_millis(100));
    harness.frame_at_now(rui_core::geom::Size::new(640.0, 480.0));
    harness.frame();
    pointer_at(&mut harness, first_trigger, PointerPhase::Leave);
    harness.advance(std::time::Duration::from_millis(400));

    let second_trigger = harness.find("second-trigger").expect("second trigger");
    pointer_at(&mut harness, second_trigger, PointerPhase::Enter);
    assert!(
        harness.find("second-content").is_none(),
        "outside the skip window the delay applies again"
    );
    harness.advance(std::time::Duration::from_millis(100));
    harness.frame_at_now(rui_core::geom::Size::new(640.0, 480.0));
    harness.frame();
    assert!(harness.find("second-content").is_some());
}

/// Builds one uncontrolled tooltip whose open changes are logged.
fn logged_tooltip(prefix: &str, log: &Rc<RefCell<Vec<bool>>>) -> impl View {
    use rui_primitives::tooltip::{Content, ContentProps, Root, RootProps, Trigger, TriggerProps};
    let changes = Rc::clone(log);
    let root_id = format!("{prefix}-root");
    let trigger_id = format!("{prefix}-trigger");
    let content_id = format!("{prefix}-content");
    Root(
        RootProps::builder()
            .test_id(root_id)
            .class(class("w-[200px] h-[40px]"))
            .on_open_change(move |open| log_state(&changes, open))
            .children(
                Children::new()
                    .child(Trigger(
                        TriggerProps::builder()
                            .label("Help")
                            .test_id(trigger_id)
                            .class(class("w-[80px] h-[30px]"))
                            .build(),
                    ))
                    .child(Content(
                        ContentProps::builder()
                            .test_id(content_id)
                            .content(|| Children::new().child(text("Hint")))
                            .build(),
                    )),
            )
            .build(),
    )
}

#[test]
fn removing_a_tooltip_with_a_pending_open_timer_does_not_panic() {
    use rui_core::events::PointerPhase;

    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(logged_tooltip("tip", &log));
    let trigger = harness.find("tip-trigger").expect("trigger");
    pointer_at(&mut harness, trigger, PointerPhase::Enter);
    assert!(
        harness.find("tip-content").is_none(),
        "the open timer is pending"
    );

    harness.remove_component("tip-root");
    harness.advance(std::time::Duration::from_millis(800));
    harness.frame();
    harness.frame();
    assert!(
        log.borrow().is_empty(),
        "the pending open never fires after the removal"
    );
}

#[test]
fn removing_the_tooltip_trigger_cancels_the_pending_open() {
    use rui_core::events::PointerPhase;

    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(logged_tooltip("tip", &log));
    let trigger = harness.find("tip-trigger").expect("trigger");
    pointer_at(&mut harness, trigger, PointerPhase::Enter);
    assert!(
        harness.find("tip-content").is_none(),
        "the open timer is pending"
    );

    harness.remove_component("tip-trigger");
    harness.advance(std::time::Duration::from_millis(800));
    harness.frame();
    assert!(
        harness.find("tip-content").is_none(),
        "the pending open never fires after the trigger unmounted"
    );
    assert!(log.borrow().is_empty(), "no app callback runs");
}

#[test]
fn pressing_the_trigger_closes_the_tooltip_until_the_pointer_returns() {
    use rui_core::events::PointerPhase;

    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(logged_tooltip("tip", &log));
    let trigger = harness.find("tip-trigger").expect("trigger");
    let center = harness.tree.node(trigger).unwrap().bounds().center();

    pointer_at(&mut harness, trigger, PointerPhase::Enter);
    harness.advance(std::time::Duration::from_millis(800));
    harness.frame();
    assert!(
        harness.find("tip-content").is_some(),
        "hover opened the tooltip"
    );
    assert_eq!(log.borrow().as_slice(), [true]);

    harness.pointer(PointerPhase::Down, center, true);
    harness.pointer(PointerPhase::Up, center, false);
    assert!(
        harness.find("tip-content").is_none(),
        "the press closed the tooltip"
    );
    assert_eq!(log.borrow().as_slice(), [true, false]);

    harness.advance(std::time::Duration::from_millis(800));
    harness.frame();
    assert!(
        harness.find("tip-content").is_none(),
        "the press suppresses reopening while the pointer rests"
    );
    assert_eq!(log.borrow().as_slice(), [true, false]);

    pointer_at(&mut harness, trigger, PointerPhase::Leave);
    pointer_at(&mut harness, trigger, PointerPhase::Enter);
    harness.advance(std::time::Duration::from_millis(800));
    harness.frame();
    assert!(
        harness.find("tip-content").is_some(),
        "the tooltip reopens after the pointer leaves and returns"
    );
}

#[test]
fn pressing_the_trigger_cancels_a_pending_open() {
    use rui_core::events::PointerPhase;

    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(logged_tooltip("tip", &log));
    let trigger = harness.find("tip-trigger").expect("trigger");
    let center = harness.tree.node(trigger).unwrap().bounds().center();

    pointer_at(&mut harness, trigger, PointerPhase::Enter);
    assert!(
        harness.find("tip-content").is_none(),
        "the open timer is pending"
    );

    harness.pointer(PointerPhase::Down, center, true);
    harness.pointer(PointerPhase::Up, center, false);
    harness.advance(std::time::Duration::from_millis(800));
    harness.frame();
    assert!(
        harness.find("tip-content").is_none(),
        "the press canceled the pending open"
    );
    assert!(log.borrow().is_empty(), "no open callback runs");
}

#[test]
fn keyboard_focus_still_opens_the_tooltip_after_a_press() {
    use rui_core::events::{Modifiers, PointerPhase};

    let first_log = Rc::new(RefCell::new(Vec::new()));
    let second_log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(
        Children::new()
            .child(logged_tooltip("first", &first_log))
            .child(logged_tooltip("second", &second_log)),
    );
    let trigger = harness.find("first-trigger").expect("trigger");
    let center = harness.tree.node(trigger).unwrap().bounds().center();

    harness.pointer(PointerPhase::Down, center, true);
    harness.pointer(PointerPhase::Up, center, false);
    assert_eq!(
        harness.focused(),
        Some(trigger),
        "the press focused the trigger"
    );
    assert!(
        harness.find("first-content").is_none(),
        "the press did not open the tooltip"
    );

    // Tab to the second trigger and back: keyboard focus opens immediately,
    // even though the pointer never left the first trigger.
    let mut shift = Modifiers::NONE;
    shift.shift = true;
    harness.key(NamedKey::Tab);
    harness.key_with(NamedKey::Tab, shift);
    assert_eq!(
        harness.focused(),
        Some(trigger),
        "keyboard focus returned to the trigger"
    );
    assert!(
        harness.find("first-content").is_some(),
        "keyboard focus opens the tooltip immediately"
    );
    assert_eq!(first_log.borrow().as_slice(), [true]);
}

/// Builds a tooltip below a spacer whose height moves the trigger.
fn shifting_tooltip(shifted: Signal<bool>, log: &Rc<RefCell<Vec<bool>>>) -> impl View {
    use rui_core::view::div;
    div()
        .class(class("flex flex-col"))
        .child(div().class(move || {
            if shifted.get() {
                class("h-[200px] w-[80px] shrink-0")
            } else {
                class("h-[0px] w-[80px] shrink-0")
            }
        }))
        .child(logged_tooltip("tip", log))
}

#[test]
fn tooltip_closes_when_the_trigger_moves_away_from_a_resting_pointer() {
    use rui_core::events::PointerPhase;

    let log = Rc::new(RefCell::new(Vec::new()));
    let shifted = signal(false);
    let mut harness = TreeHarness::new(shifting_tooltip(shifted, &log));
    let trigger = harness.find("tip-trigger").expect("trigger");
    let center = harness.tree.node(trigger).unwrap().bounds().center();
    pointer_at(&mut harness, trigger, PointerPhase::Enter);
    harness.advance(std::time::Duration::from_millis(800));
    harness.frame();
    assert!(harness.find("tip-content").is_some(), "hover opened it");

    shifted.set(true);
    for _ in 0..3 {
        harness.frame();
    }
    // Moving on afterwards sends no further leave to the trigger.
    harness.pointer(
        PointerPhase::Move,
        Point::new(center.x + 1.0, center.y),
        false,
    );
    for _ in 0..3 {
        harness.frame();
    }
    assert!(
        harness.find("tip-content").is_none(),
        "the tooltip closes once the trigger is no longer under the pointer"
    );
    assert_eq!(log.borrow().as_slice(), [true, false]);
}

#[test]
fn trigger_moving_away_from_a_resting_pointer_cancels_the_pending_open() {
    use rui_core::events::PointerPhase;

    let log = Rc::new(RefCell::new(Vec::new()));
    let shifted = signal(false);
    let mut harness = TreeHarness::new(shifting_tooltip(shifted, &log));
    let trigger = harness.find("tip-trigger").expect("trigger");
    pointer_at(&mut harness, trigger, PointerPhase::Enter);

    shifted.set(true);
    for _ in 0..3 {
        harness.frame();
    }
    harness.advance(std::time::Duration::from_millis(800));
    harness.frame();
    assert!(harness.find("tip-content").is_none());
    assert!(log.borrow().is_empty(), "the pending open never fires");
}

#[test]
fn refocusing_the_window_after_a_press_keeps_the_tooltip_closed() {
    use rui_core::events::{InputEvent, PointerPhase, WindowEvent};

    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(logged_tooltip("tip", &log));
    let trigger = harness.find("tip-trigger").expect("trigger");
    let center = harness.tree.node(trigger).unwrap().bounds().center();
    harness.pointer(PointerPhase::Down, center, true);
    harness.pointer(PointerPhase::Up, center, false);
    harness.pointer(PointerPhase::Leave, center, false);

    for focused in [false, true] {
        harness.dispatch(InputEvent::Window(WindowEvent::Focused(focused)));
        harness.frame();
    }
    assert_eq!(harness.focused(), Some(trigger), "the focus is restored");
    assert!(
        harness.find("tip-content").is_none(),
        "restoring a pointer focus does not open the tooltip"
    );
    assert!(log.borrow().is_empty());
}

#[test]
fn assistive_technology_focus_opens_the_tooltip() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(logged_tooltip("tip", &log));
    let trigger = harness.find("tip-trigger").expect("trigger");
    harness.access_action(trigger, rui_core::access::AccessAction::Focus);
    harness.frame();
    assert!(harness.find("tip-content").is_some());
}

/// Returns a toast provider with a viewport and a short duration.
fn toast_host(queue: &rui_primitives::toast::Queue, max_visible: usize) -> impl View {
    use rui_primitives::toast::{Provider, ProviderProps, Viewport, ViewportProps};
    Provider(
        ProviderProps::builder()
            .queue(queue.clone())
            .duration(std::time::Duration::from_millis(160))
            .max_visible(max_visible)
            .children(
                Children::new().child(Viewport(
                    ViewportProps::builder()
                        .test_id("viewport")
                        .class(class("w-[300px] h-[200px]"))
                        .item_class(class("w-[240px] h-[40px]"))
                        .close_class(class("w-[24px] h-[24px]"))
                        .item_prefix("toast")
                        .build(),
                )),
            )
            .build(),
    )
}

fn push_toasts(queue: &rui_primitives::toast::Queue) -> (u64, u64) {
    use rui_primitives::toast::ToastData;
    let first = ToastData::info("Saved").description("All changes are on disk.");
    let first_id = first.id;
    queue.push(first);
    let second = ToastData::error("Upload failed");
    let second_id = second.id;
    queue.push(second);
    (first_id, second_id)
}

#[test]
fn toast_viewport_renders_roles_and_kinds() {
    let queue = rui_primitives::toast::Queue::new();
    queue.clear();
    let mut harness = TreeHarness::new(toast_host(&queue, 3));
    let (first, second) = push_toasts(&queue);
    harness.frame();
    harness.frame();
    let first_node = harness
        .find(&format!("toast-{first}"))
        .expect("first toast");
    let second_node = harness
        .find(&format!("toast-{second}"))
        .expect("second toast");
    assert_eq!(
        harness.attr(first_node, "data-kind").as_deref(),
        Some("info")
    );
    assert_eq!(
        harness.attr(second_node, "data-kind").as_deref(),
        Some("error")
    );
    let info = harness
        .a11y(&format!("toast-{first}"))
        .expect("info access node");
    assert_eq!(info.role, AccessRole::Status);
    // The core access tree leaves `live` unset; the platform adapter applies
    // the role defaults (Status polite, Alert assertive), so the primitive
    // only sets the role.
    assert_eq!(info.live, None);
    let error = harness
        .a11y(&format!("toast-{second}"))
        .expect("error access node");
    assert_eq!(error.role, AccessRole::Alert);
    assert_eq!(error.live, None);
    assert!(harness.find(&format!("toast-{first}-close")).is_some());
    assert!(harness.find(&format!("toast-{first}-title")).is_some());
    assert!(
        harness
            .find(&format!("toast-{first}-description"))
            .is_some()
    );
}

#[test]
fn toast_hides_after_its_duration_on_the_tree_clock() {
    let queue = rui_primitives::toast::Queue::new();
    queue.clear();
    let mut harness = TreeHarness::new(toast_host(&queue, 3));
    let (first, _second) = push_toasts(&queue);
    harness.frame();
    harness.frame();
    assert!(harness.find(&format!("toast-{first}")).is_some());
    let output = harness.frame_output();
    assert!(output.next_wakeup.is_some(), "a dismissal timer is pending");

    harness.advance(std::time::Duration::from_millis(50));
    harness.frame_at_now(rui_core::geom::Size::new(640.0, 480.0));
    assert!(
        harness.find(&format!("toast-{first}")).is_some(),
        "the duration has not elapsed"
    );

    harness.advance(std::time::Duration::from_millis(200));
    harness.frame_at_now(rui_core::geom::Size::new(640.0, 480.0));
    harness.frame();
    assert!(harness.find(&format!("toast-{first}")).is_none());
    assert_eq!(queue.len(), 0, "the timer removed the toast from the queue");
}

#[test]
fn toast_pauses_on_hover_and_resumes_on_leave() {
    use rui_core::events::PointerPhase;

    let queue = rui_primitives::toast::Queue::new();
    queue.clear();
    let mut harness = TreeHarness::new(toast_host(&queue, 3));
    let (first, _second) = push_toasts(&queue);
    harness.frame();
    harness.frame();
    let item = harness.find(&format!("toast-{first}")).expect("toast");
    let point = harness.tree.node(item).unwrap().bounds().center();
    harness.pointer(PointerPhase::Enter, point, false);
    harness.advance(std::time::Duration::from_millis(400));
    harness.frame_at_now(rui_core::geom::Size::new(640.0, 480.0));
    assert!(
        harness.find(&format!("toast-{first}")).is_some(),
        "a hovered toast does not count down"
    );

    harness.pointer(PointerPhase::Leave, point, false);
    harness.advance(std::time::Duration::from_millis(200));
    harness.frame_at_now(rui_core::geom::Size::new(640.0, 480.0));
    harness.frame();
    assert!(harness.find(&format!("toast-{first}")).is_none());
}

#[test]
fn toast_close_button_dismisses() {
    let queue = rui_primitives::toast::Queue::new();
    queue.clear();
    let mut harness = TreeHarness::new(toast_host(&queue, 3));
    let (first, _second) = push_toasts(&queue);
    harness.frame();
    harness.frame();
    let close = harness
        .find(&format!("toast-{first}-close"))
        .expect("close button");
    harness.click(close);
    harness.frame();
    harness.frame();
    assert!(harness.find(&format!("toast-{first}")).is_none());
    assert_eq!(queue.len(), 1, "only the first toast was dismissed");
}

#[test]
fn toast_viewport_limits_visible_toasts_and_queues_the_rest() {
    let queue = rui_primitives::toast::Queue::new();
    queue.clear();
    let mut harness = TreeHarness::new(toast_host(&queue, 1));
    let (first, second) = push_toasts(&queue);
    harness.frame();
    harness.frame();
    assert!(harness.find(&format!("toast-{first}")).is_some());
    assert!(
        harness.find(&format!("toast-{second}")).is_none(),
        "the second toast waits in the queue"
    );
    let close = harness
        .find(&format!("toast-{first}-close"))
        .expect("close button");
    harness.click(close);
    harness.frame();
    harness.frame();
    assert!(harness.find(&format!("toast-{second}")).is_some());
    assert_eq!(queue.len(), 1);
}
