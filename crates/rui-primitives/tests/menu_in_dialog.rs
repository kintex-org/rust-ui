//! GPU-free behavior tests for a menu opened inside a dialog: layer stacking
//! order, Escape dismissal from the top down, item activation without closing
//! the dialog, and focus return to the trigger inside the dialog.

mod support;

use std::cell::RefCell;
use std::rc::Rc;

use rui_core::events::NamedKey;
use rui_core::geom::{Point, Rect};
use rui_core::reactive::{Signal, signal};
use rui_core::tree::NodeId;
use rui_core::view::{Children, View};
use rui_primitives::dialog::{
    Content as DialogContent, ContentProps as DialogContentProps, Overlay as DialogOverlay,
    OverlayProps as DialogOverlayProps, Root as DialogRoot, RootProps as DialogRootProps,
    Trigger as DialogTrigger, TriggerProps as DialogTriggerProps,
};
use rui_primitives::menu::{
    Content, ContentProps, Item, ItemProps, Root, RootProps, Trigger, TriggerProps,
};
use rui_style::Display;
use support::class;
use support::tree::TreeHarness;

/// Builds one menu item that logs its value on selection.
fn item(test_id: &str, value: &str, label: &str, log: &Rc<RefCell<Vec<String>>>) -> ItemProps {
    let log = Rc::clone(log);
    ItemProps::builder()
        .value(value)
        .label(label.to_string())
        .test_id(test_id)
        .class(class("w-[160px] h-[28px]"))
        .on_select(move |value: String| log.borrow_mut().push(value))
        .build()
}

/// Returns a dialog whose content hosts a menu with two items.
fn dialog_with_menu(open: Signal<bool>, log: &Rc<RefCell<Vec<String>>>) -> impl View {
    let target = open;
    let content_log = Rc::clone(log);
    DialogRoot(
        DialogRootProps::builder()
            .open(open)
            .on_open_change(move |value| target.set(value))
            .test_id("dialog-root")
            .children(
                Children::new()
                    .child(DialogTrigger(
                        DialogTriggerProps::builder()
                            .label("Open dialog")
                            .test_id("dialog-trigger")
                            .class(class("w-[100px] h-[30px]"))
                            .build(),
                    ))
                    .child(DialogOverlay(
                        DialogOverlayProps::builder()
                            .test_id("dialog-overlay")
                            .class(class("w-[640px] h-[480px]"))
                            .build(),
                    ))
                    .child(DialogContent(
                        DialogContentProps::builder()
                            .test_id("dialog-content")
                            .class(class("w-[300px] h-[200px]"))
                            .content(move || {
                                let log = Rc::clone(&content_log);
                                Children::new().child(Root(
                                    RootProps::builder()
                                        .test_id("menu-root")
                                        // The stub layout stacks children
                                        // vertically; the height keeps the
                                        // trigger clear of the panel anchor.
                                        .class(class("w-[200px] h-[60px]"))
                                        .child(Trigger(
                                            TriggerProps::builder()
                                                .label("Actions")
                                                .test_id("menu-trigger")
                                                .class(class("w-[120px] h-[32px]"))
                                                .build(),
                                        ))
                                        .child(Content(
                                            ContentProps::builder()
                                                .test_id("menu")
                                                .class(class("w-[160px] h-[120px]"))
                                                .children(
                                                    Children::new()
                                                        .child(Item(item(
                                                            "cut", "cut", "Cut", &log,
                                                        )))
                                                        .child(Item(item(
                                                            "copy", "copy", "Copy", &log,
                                                        ))),
                                                )
                                                .build(),
                                        ))
                                        .build(),
                                ))
                            })
                            .build(),
                    )),
            )
            .build(),
    )
}

/// Opens the dialog and then the menu inside it, returning the menu trigger.
fn open_menu_in_dialog(harness: &mut TreeHarness) -> NodeId {
    let dialog_trigger = harness.find("dialog-trigger").expect("dialog trigger");
    harness.click(dialog_trigger);
    harness.frame();
    let menu_trigger = harness.find("menu-trigger").expect("menu trigger");
    harness.click(menu_trigger);
    harness.frame();
    menu_trigger
}

/// Returns whether a node and all its ancestors are laid out, which is how a
/// closed menu reports its state: mounted but `display: none`.
fn visible(harness: &TreeHarness, test_id: &str) -> bool {
    let Some(id) = harness.find(test_id) else {
        return false;
    };
    let mut current = Some(id);
    while let Some(id) = current {
        let Some(node) = harness.tree.node(id) else {
            return false;
        };
        if node.computed_style().display == Display::None {
            return false;
        }
        current = node.parent();
    }
    true
}

/// Returns the overlay layer node that physically contains `id`.
fn layer_of(harness: &TreeHarness, id: NodeId) -> NodeId {
    let overlay_root = harness.tree.overlay_root().expect("overlay root");
    let mut current = id;
    loop {
        let parent = harness
            .tree
            .node(current)
            .and_then(|node| node.parent())
            .expect("node inside the overlay root");
        if parent == overlay_root {
            return current;
        }
        current = parent;
    }
}

/// Returns whether `id` sits physically inside the subtree of `ancestor`.
fn is_within(harness: &TreeHarness, id: NodeId, ancestor: NodeId) -> bool {
    let mut current = Some(id);
    while let Some(node_id) = current {
        if node_id == ancestor {
            return true;
        }
        current = harness.tree.node(node_id).and_then(|node| node.parent());
    }
    false
}

#[test]
fn menu_layer_stacks_above_the_dialog() {
    let open = signal(false);
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(dialog_with_menu(open, &log));
    open_menu_in_dialog(&mut harness);
    assert!(visible(&harness, "menu"));

    let overlay_root = harness.tree.overlay_root().expect("overlay root");
    let layers = harness
        .tree
        .node(overlay_root)
        .expect("overlay root node")
        .children();
    let dialog_content = harness.find("dialog-content").expect("dialog content");
    let menu = harness.find("menu").expect("menu panel");
    let dialog_layer = layer_of(&harness, dialog_content);
    let menu_layer = layer_of(&harness, menu);
    let dialog_index = layers
        .iter()
        .position(|id| *id == dialog_layer)
        .expect("dialog layer in the overlay root");
    let menu_index = layers
        .iter()
        .position(|id| *id == menu_layer)
        .expect("menu layer in the overlay root");
    assert!(
        menu_index > dialog_index,
        "the menu layer must stack above the dialog layer"
    );

    // A point covered by both the dialog content and the menu panel must hit
    // the menu, because its layer is on top.
    let dialog_bounds = harness
        .tree
        .node(dialog_content)
        .expect("dialog content node")
        .bounds();
    let menu_bounds = harness.tree.node(menu).expect("menu panel node").bounds();
    let overlap = Rect::from_min_max(
        Point::new(
            dialog_bounds.left().max(menu_bounds.left()),
            dialog_bounds.top().max(menu_bounds.top()),
        ),
        Point::new(
            dialog_bounds.right().min(menu_bounds.right()),
            dialog_bounds.bottom().min(menu_bounds.bottom()),
        ),
    );
    assert!(
        overlap.size.width > 0.0 && overlap.size.height > 0.0,
        "the menu panel must overlap the dialog content for the hit test"
    );
    let hit = harness
        .tree
        .hit_test(overlap.center())
        .expect("hit inside the overlap");
    assert!(
        is_within(&harness, hit, menu_layer),
        "the topmost node at the overlap must belong to the menu layer"
    );
}

#[test]
fn escape_closes_the_menu_first_then_the_dialog() {
    let open = signal(false);
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(dialog_with_menu(open, &log));
    let menu_trigger = open_menu_in_dialog(&mut harness);
    let dialog_content = harness.find("dialog-content").expect("dialog content");
    assert!(visible(&harness, "menu"));

    harness.key(NamedKey::Escape);
    assert!(!visible(&harness, "menu"), "Escape closes the menu first");
    assert!(
        harness.find("dialog-content").is_some(),
        "the dialog stays open while the menu closes"
    );
    assert_eq!(
        harness.attr(dialog_content, "data-state").as_deref(),
        Some("open")
    );
    assert_eq!(
        harness.focused(),
        Some(menu_trigger),
        "focus returns to the menu trigger inside the dialog"
    );

    harness.key(NamedKey::Escape);
    for _ in 0..3 {
        harness.frame();
    }
    assert!(
        harness.find("dialog-content").is_none(),
        "the second Escape closes the dialog"
    );
    let dialog_trigger = harness.find("dialog-trigger").expect("dialog trigger");
    assert_eq!(
        harness.focused(),
        Some(dialog_trigger),
        "closing the dialog returns focus to the dialog trigger"
    );
}

#[test]
fn clicking_a_menu_item_works_and_keeps_the_dialog_open() {
    let open = signal(false);
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(dialog_with_menu(open, &log));
    let menu_trigger = open_menu_in_dialog(&mut harness);
    let copy = harness.find("copy").expect("copy item");
    harness.click(copy);
    assert_eq!(log.borrow().as_slice(), ["copy"]);
    harness.frame();
    assert!(
        !visible(&harness, "menu"),
        "activating the item closes the menu"
    );
    assert!(
        harness.find("dialog-content").is_some(),
        "the dialog stays open after the item click"
    );
    assert_eq!(
        harness
            .attr(
                harness.find("dialog-content").expect("dialog content"),
                "data-state"
            )
            .as_deref(),
        Some("open")
    );
    assert_eq!(
        harness.focused(),
        Some(menu_trigger),
        "focus returns to the menu trigger inside the dialog"
    );
}

#[test]
fn focus_returns_to_the_trigger_inside_the_dialog() {
    let open = signal(false);
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(dialog_with_menu(open, &log));
    let menu_trigger = open_menu_in_dialog(&mut harness);
    let dialog_content = harness.find("dialog-content").expect("dialog content");
    assert!(
        is_within(&harness, menu_trigger, dialog_content),
        "the menu trigger sits inside the dialog content"
    );
    let menu = harness.find("menu").expect("menu content");
    assert_eq!(
        harness.focused(),
        Some(menu),
        "opening the menu moves the focus into it"
    );

    harness.key(NamedKey::Escape);
    assert_eq!(
        harness.focused(),
        Some(menu_trigger),
        "Escape returns focus to the trigger inside the dialog"
    );
    assert!(
        harness.find("dialog-content").is_some(),
        "the dialog stays open"
    );

    // Reopen the menu and close it through an item click: focus returns to
    // the trigger inside the dialog again.
    harness.click(menu_trigger);
    harness.frame();
    assert!(visible(&harness, "menu"), "the menu reopens");
    let copy = harness.find("copy").expect("copy item");
    harness.click(copy);
    assert_eq!(
        harness.focused(),
        Some(menu_trigger),
        "an item click also returns focus to the trigger"
    );
    assert!(
        harness.find("dialog-content").is_some(),
        "the dialog stays open after the item click"
    );
}
