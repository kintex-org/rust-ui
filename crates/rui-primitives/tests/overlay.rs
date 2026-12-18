//! GPU-free behavior tests for overlay infrastructure and primitives.

mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use rui_core::access::AccessRole;
use rui_core::events::{
    Event, InputEvent, Key, KeyEvent, KeyState, Modifiers, NamedKey, PointerEvent, PointerPhase,
    ScrollEvent, WindowEvent,
};
use rui_core::geom::{Point, Rect, Size};
use rui_core::overlay::{
    Align, DismissReason, OverlayContext, OverlayId, OverlayPriority, Portal, Side,
};
use rui_core::reactive::{signal, use_context};
use rui_core::tree::{BuildCx, NodeId};
use rui_core::view::{NodeRef, Presence, Show, View, div};
use rui_primitives::dismissable::{Dismissable, DismissableProps};
use rui_primitives::focus_scope::{FocusScope, FocusScopeProps};
use rui_primitives::popper::{Popper, PopperProps};
use rui_style::{Length, Position as CssPosition};
use support::class;
use support::tree::TreeHarness;

fn button(test_id: &str, presses: &Rc<Cell<u32>>) -> impl View {
    let presses = presses.clone();
    div()
        .role(AccessRole::Button)
        .test_id(test_id.to_string())
        .class(class("w-[100px] h-[30px]"))
        .on(Event::Press, move |_cx| presses.set(presses.get() + 1))
}

fn click_at(harness: &mut TreeHarness, point: Point) {
    harness.pointer(PointerPhase::Down, point, true);
    harness.pointer(PointerPhase::Up, point, false);
}

struct ContextProbe {
    seen: Rc<RefCell<Option<OverlayId>>>,
}

impl View for ContextProbe {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let context = use_context::<OverlayContext>().expect("overlay context");
        *self.seen.borrow_mut() = Some(context.id());
        div()
            .role(AccessRole::Button)
            .test_id("inside")
            .class(class("w-[100px] h-[30px]"))
            .mount(cx)
    }
}

#[test]
fn portal_mounts_on_overlay_layer_and_keeps_logical_parent() {
    let root_presses = Rc::new(Cell::new(0_u32));
    let trigger_presses = Rc::new(Cell::new(0_u32));
    let root_counter = root_presses.clone();
    let seen = Rc::new(RefCell::new(None));
    let root = div()
        .test_id("root")
        .class(class("w-[640px] h-[480px]"))
        .on(Event::Press, move |_cx| {
            root_counter.set(root_counter.get() + 1);
        })
        .child(button("trigger", &trigger_presses))
        .child(
            Portal::new()
                .anchor(Rect::new(300.0, 300.0, 20.0, 20.0))
                .test_id("layer")
                .class(class("w-[120px] h-[60px]"))
                .dismiss_on_outside_pointer(false)
                .dismiss_on_focus_outside(false)
                .child(ContextProbe { seen: seen.clone() }),
        );
    let mut harness = TreeHarness::new(root);

    let overlay_root = harness.tree.overlay_root().expect("overlay root");
    assert!(
        harness
            .tree
            .node(overlay_root)
            .is_some_and(|node| node.is_fragment())
    );
    let content = harness.find("layer").expect("portal content");
    let layer = harness.tree.node(content).unwrap().parent().unwrap();
    assert_eq!(
        harness.tree.node(layer).unwrap().parent(),
        Some(overlay_root)
    );
    assert_ne!(layer, overlay_root);

    let context_id = seen.borrow().expect("context mounted");
    let placeholder = harness
        .tree
        .node(content)
        .unwrap()
        .logical_parent()
        .unwrap();
    assert_ne!(placeholder, layer);
    assert_eq!(
        harness.tree.node(placeholder).unwrap().overlay_id(),
        Some(context_id)
    );
    assert_eq!(
        harness.tree.node(placeholder).unwrap().parent(),
        harness.find("root")
    );

    let inside = harness.find("inside").expect("inside button");
    harness.click(inside);
    assert_eq!(
        root_presses.get(),
        1,
        "press must bubble through the logical parent to the root"
    );

    let trigger = harness.find("trigger").expect("trigger");
    harness.click(trigger);
    assert_eq!(harness.focused(), Some(trigger));
    harness.key(NamedKey::Tab);
    assert_eq!(
        harness.focused(),
        Some(inside),
        "Tab must reach focusable nodes inside the portal"
    );
}

#[test]
fn portal_positions_first_frame_with_attributes_and_style() {
    let harness = TreeHarness::new(
        div().child(
            Portal::new()
                .anchor(Rect::new(100.0, 100.0, 80.0, 32.0))
                .side(Side::Bottom)
                .align(Align::Start)
                .offset(4.0)
                .test_id("pop")
                .class(class("w-[120px] h-[40px]")),
        ),
    );
    let pop = harness.find("pop").expect("popover");
    let bounds = harness.tree.node(pop).unwrap().bounds();
    assert_eq!(bounds.origin, Point::new(100.0, 136.0));
    assert_eq!(bounds.size, Size::new(120.0, 40.0));
    assert_eq!(harness.attr(pop, "data-side").as_deref(), Some("bottom"));
    assert_eq!(harness.attr(pop, "data-align").as_deref(), Some("start"));

    let style = harness.tree.node(pop).unwrap().computed_style();
    assert_eq!(style.position, CssPosition::Fixed);
    assert_eq!(style.inset_left, Length::Px(100.0));
    assert_eq!(style.inset_top, Length::Px(136.0));
    assert_eq!(style.max_width, Length::Px(640.0));
    assert_eq!(style.max_height, Length::Px(344.0));
}

#[test]
fn portal_point_anchor_and_padding_are_applied() {
    let harness = TreeHarness::new(
        div().child(
            Portal::new()
                .anchor(Point::new(200.0, 150.0))
                .side(Side::Bottom)
                .align(Align::End)
                .padding(8.0)
                .test_id("pop")
                .class(class("w-[80px] h-[40px]")),
        ),
    );
    let pop = harness.find("pop").expect("popover");
    let bounds = harness.tree.node(pop).unwrap().bounds();
    assert_eq!(bounds.origin, Point::new(120.0, 150.0));
    assert_eq!(harness.attr(pop, "data-side").as_deref(), Some("bottom"));
    assert_eq!(harness.attr(pop, "data-align").as_deref(), Some("end"));
}

#[test]
fn portal_recomputes_on_resize() {
    let mut harness = TreeHarness::new(
        div().child(
            Portal::new()
                .anchor(Rect::new(100.0, 430.0, 80.0, 32.0))
                .side(Side::Bottom)
                .test_id("pop")
                .class(class("w-[120px] h-[40px]")),
        ),
    );
    let pop = harness.find("pop").expect("popover");
    assert_eq!(harness.attr(pop, "data-side").as_deref(), Some("top"));
    assert_eq!(
        harness.tree.node(pop).unwrap().bounds().origin,
        Point::new(100.0, 390.0)
    );

    harness.frame_with(Size::new(800.0, 600.0));
    let pop = harness.find("pop").expect("popover");
    assert_eq!(harness.attr(pop, "data-side").as_deref(), Some("bottom"));
    assert_eq!(
        harness.tree.node(pop).unwrap().bounds().origin,
        Point::new(100.0, 462.0)
    );
}

#[test]
fn portal_recomputes_on_content_size_change_in_same_frame() {
    let big = signal(false);
    let mut harness = TreeHarness::new(
        div().child(
            Portal::new()
                .anchor(Rect::new(100.0, 420.0, 80.0, 32.0))
                .side(Side::Bottom)
                .test_id("pop")
                .class(move || {
                    if big.get() {
                        class("w-[120px] h-[80px]")
                    } else {
                        class("w-[120px] h-[20px]")
                    }
                })
                .child(div().test_id("body").class(class("w-[120px] h-[20px]"))),
        ),
    );
    let pop = harness.find("pop").expect("popover");
    assert_eq!(harness.attr(pop, "data-side").as_deref(), Some("bottom"));
    assert_eq!(harness.tree.node(pop).unwrap().bounds().size.height, 20.0);
    assert_eq!(
        harness.tree.node(pop).unwrap().bounds().origin,
        Point::new(100.0, 452.0)
    );

    big.set(true);
    harness.frame();
    let pop = harness.find("pop").expect("popover");
    assert_eq!(harness.attr(pop, "data-side").as_deref(), Some("top"));
    assert_eq!(harness.tree.node(pop).unwrap().bounds().size.height, 80.0);
    assert_eq!(
        harness.tree.node(pop).unwrap().bounds().origin,
        Point::new(100.0, 340.0)
    );
}

#[test]
fn portal_follows_anchor_scroll_recalculation() {
    let anchor_ref = NodeRef::new();
    let root = div()
        .child(
            div()
                .test_id("scroll")
                .class(class("w-[200px] h-[100px] overflow-y-auto"))
                .child(
                    div()
                        .test_id("anchor")
                        .class(class("w-[80px] h-[40px]"))
                        .node_ref(anchor_ref.clone()),
                )
                .child(div().test_id("spacer").class(class("w-[80px] h-[300px]"))),
        )
        .child(
            Portal::new()
                .anchor(anchor_ref)
                .side(Side::Bottom)
                .test_id("pop")
                .class(class("w-[100px] h-[30px]")),
        );
    let mut harness = TreeHarness::new(root);
    let pop = harness.find("pop").expect("popover");
    assert_eq!(
        harness.tree.node(pop).unwrap().bounds().origin,
        Point::new(0.0, 40.0)
    );

    let scroll = harness.find("scroll").expect("scroll container");
    harness
        .tree
        .set_scroll_offset(scroll, Point::new(0.0, 20.0));
    harness.frame();
    let pop = harness.find("pop").expect("popover");
    let bounds = harness.tree.node(pop).unwrap().bounds();
    assert_eq!(bounds.origin, Point::new(0.0, 20.0));
    assert_eq!(harness.attr(pop, "data-side").as_deref(), Some("bottom"));
}

#[test]
fn popper_renders_arrow_positioned_on_content_edge() {
    let harness = TreeHarness::new(
        div().child(Popper(
            PopperProps::builder()
                .anchor(Rect::new(100.0, 100.0, 80.0, 32.0))
                .side(Side::Bottom)
                .align(Align::Start)
                .offset(4.0)
                .arrow(Size::new(10.0, 6.0))
                .test_id("pop")
                .class(class("w-[120px] h-[40px]"))
                .child(div().test_id("body").class(class("w-[80px] h-[20px]")))
                .build(),
        )),
    );
    let pop = harness.find("pop").expect("popper");
    assert_eq!(
        harness.tree.node(pop).unwrap().bounds().origin,
        Point::new(100.0, 136.0)
    );
    assert_eq!(harness.attr(pop, "data-side").as_deref(), Some("bottom"));
    assert_eq!(harness.attr(pop, "data-align").as_deref(), Some("start"));

    let arrow = harness
        .tree
        .nodes()
        .find(|node| {
            node.attributes()
                .iter()
                .any(|(key, value)| key.as_ref() == "data-popper-arrow" && value.as_ref() == "true")
        })
        .expect("arrow element");
    let style = arrow.computed_style();
    assert_eq!(style.position, CssPosition::Fixed);
    assert_eq!(style.inset_left, Length::Px(135.0));
    assert_eq!(style.inset_top, Length::Px(136.0));
    assert_eq!(style.width, Length::Px(10.0));
    assert_eq!(style.height, Length::Px(6.0));
}

#[test]
fn three_nested_layers_dismiss_topmost_only() {
    let anchor = Rect::new(300.0, 300.0, 20.0, 20.0);
    let root = div()
        .test_id("root")
        .class(class("w-[640px] h-[480px]"))
        .child(
            Portal::new()
                .anchor(anchor)
                .test_id("layer-a")
                .class(class("w-[100px] h-[50px]"))
                .child(
                    div()
                        .test_id("a-body")
                        .class(class("w-[90px] h-[40px]"))
                        .child(
                            Portal::new()
                                .anchor(anchor)
                                .test_id("layer-b")
                                .class(class("w-[100px] h-[50px]"))
                                .child(
                                    div()
                                        .test_id("b-body")
                                        .class(class("w-[90px] h-[40px]"))
                                        .child(
                                            Portal::new()
                                                .anchor(anchor)
                                                .test_id("layer-c")
                                                .class(class("w-[100px] h-[50px]"))
                                                .child(
                                                    div()
                                                        .test_id("c-body")
                                                        .class(class("w-[90px] h-[40px]")),
                                                ),
                                        ),
                                ),
                        ),
                ),
        );
    let mut harness = TreeHarness::new(root);
    assert!(harness.find("layer-a").is_some());
    assert!(harness.find("layer-b").is_some());
    assert!(harness.find("layer-c").is_some());

    click_at(&mut harness, Point::new(350.0, 345.0));
    assert!(
        harness.find("layer-c").is_some(),
        "inside click keeps layers"
    );

    harness.key(NamedKey::Escape);
    assert!(harness.find("layer-c").is_none(), "Escape closes top layer");
    assert!(harness.find("layer-b").is_some());
    assert!(harness.find("layer-a").is_some());

    click_at(&mut harness, Point::new(100.0, 100.0));
    assert!(
        harness.find("layer-b").is_none(),
        "outside pointer closes next top layer"
    );
    assert!(harness.find("layer-a").is_some());

    harness.key(NamedKey::Escape);
    assert!(harness.find("layer-a").is_none());
    let overlay_root = harness.tree.overlay_root().expect("overlay root");
    assert!(
        harness
            .tree
            .node(overlay_root)
            .is_some_and(|node| node.children().is_empty())
    );
}

#[test]
fn nested_layer_callbacks_only_receive_top_dismissals() {
    let log: Rc<RefCell<Vec<(&'static str, DismissReason)>>> = Rc::new(RefCell::new(Vec::new()));
    let make_logger =
        |name: &'static str, log: &Rc<RefCell<Vec<(&'static str, DismissReason)>>>| {
            let log = log.clone();
            move |reason: DismissReason| log.borrow_mut().push((name, reason))
        };
    let outside_presses = Rc::new(Cell::new(0_u32));
    let root = div()
        .class(class("w-[640px] h-[480px]"))
        .child(button("outside", &outside_presses))
        .child(
            Portal::new()
                .anchor(Rect::new(300.0, 300.0, 20.0, 20.0))
                .test_id("layer-a")
                .class(class("w-[100px] h-[50px]"))
                .on_dismiss(make_logger("a", &log))
                .child(
                    Portal::new()
                        .anchor(Rect::new(300.0, 300.0, 20.0, 20.0))
                        .test_id("layer-b")
                        .class(class("w-[100px] h-[50px]"))
                        .on_dismiss(make_logger("b", &log))
                        .child(
                            Portal::new()
                                .anchor(Rect::new(300.0, 300.0, 20.0, 20.0))
                                .test_id("layer-c")
                                .class(class("w-[100px] h-[50px]"))
                                .dismiss_on_outside_pointer(false)
                                .on_dismiss(make_logger("c", &log))
                                .child(
                                    div()
                                        .role(AccessRole::Button)
                                        .test_id("c-btn")
                                        .class(class("w-[80px] h-[30px]")),
                                ),
                        ),
                ),
        );
    let mut harness = TreeHarness::new(root);
    let c_btn = harness.find("c-btn").expect("button in top layer");
    harness.click(c_btn);
    harness.key(NamedKey::Escape);
    assert_eq!(*log.borrow(), vec![("c", DismissReason::Escape)]);

    log.borrow_mut().clear();
    let outside = harness.find("outside").expect("outside button");
    harness.click(outside);
    assert_eq!(
        *log.borrow(),
        vec![("c", DismissReason::FocusOutside)],
        "only the top layer reacts to focus moving outside"
    );

    log.borrow_mut().clear();
    harness.key(NamedKey::Escape);
    assert_eq!(*log.borrow(), vec![("c", DismissReason::Escape)]);
    assert!(harness.find("layer-a").is_some());
    assert!(harness.find("layer-b").is_some());
    assert!(harness.find("layer-c").is_some());
}

#[test]
fn top_layer_with_escape_disabled_blocks_lower_layers() {
    let log: Rc<RefCell<Vec<DismissReason>>> = Rc::new(RefCell::new(Vec::new()));
    let root = div().class(class("w-[640px] h-[480px]")).child(
        Portal::new()
            .test_id("low")
            .class(class("w-[100px] h-[50px]"))
            .on_dismiss({
                let log = log.clone();
                move |reason| log.borrow_mut().push(reason)
            })
            .child(
                Portal::new()
                    .test_id("top")
                    .class(class("w-[100px] h-[50px]"))
                    .dismiss_on_escape(false)
                    .on_dismiss({
                        let log = log.clone();
                        move |reason| log.borrow_mut().push(reason)
                    })
                    .child(div().class(class("w-[80px] h-[30px]"))),
            ),
    );
    let mut harness = TreeHarness::new(root);
    harness.key(NamedKey::Escape);
    assert!(log.borrow().is_empty());
    assert!(harness.find("top").is_some());
    assert!(harness.find("low").is_some());
}

#[test]
fn focus_outside_can_be_disabled_per_layer() {
    let log: Rc<RefCell<Vec<DismissReason>>> = Rc::new(RefCell::new(Vec::new()));
    let inside_presses = Rc::new(Cell::new(0_u32));
    let outside_presses = Rc::new(Cell::new(0_u32));
    let root = div()
        .class(class("w-[640px] h-[480px]"))
        .child(button("outside", &outside_presses))
        .child(
            Portal::new()
                .anchor(Rect::new(300.0, 300.0, 20.0, 20.0))
                .test_id("layer")
                .class(class("w-[100px] h-[50px]"))
                .dismiss_on_outside_pointer(false)
                .dismiss_on_focus_outside(false)
                .on_dismiss({
                    let log = log.clone();
                    move |reason| log.borrow_mut().push(reason)
                })
                .child(button("inside", &inside_presses)),
        );
    let mut harness = TreeHarness::new(root);
    let inside = harness.find("inside").expect("inside button");
    harness.click(inside);
    assert_eq!(harness.focused(), Some(inside));
    let outside = harness.find("outside").expect("outside button");
    harness.click(outside);
    assert!(log.borrow().is_empty());
    assert!(harness.find("layer").is_some());
}

#[test]
fn dismissable_configures_enclosing_layer_and_nests() {
    let log: Rc<RefCell<Vec<DismissReason>>> = Rc::new(RefCell::new(Vec::new()));
    let inner = Dismissable(
        DismissableProps::builder()
            .child(div().test_id("b-body").class(class("w-[80px] h-[30px]")))
            .build(),
    );
    let outer = Dismissable(
        DismissableProps::builder()
            .test_id("layer-a")
            .class(class("w-[150px] h-[60px]"))
            .on_dismiss({
                let log = log.clone();
                move |reason| log.borrow_mut().push(reason)
            })
            .child(
                div()
                    .test_id("a-body")
                    .class(class("w-[130px] h-[50px]"))
                    .child(
                        Portal::new()
                            .test_id("layer-b")
                            .class(class("w-[100px] h-[40px]"))
                            .child(inner),
                    ),
            )
            .build(),
    );
    let mut harness = TreeHarness::new(div().child(outer));
    assert!(harness.find("layer-a").is_some());
    assert!(harness.find("layer-b").is_some());

    harness.key(NamedKey::Escape);
    assert!(
        harness.find("layer-b").is_none(),
        "inner layer closes first"
    );
    assert!(harness.find("layer-a").is_some());
    assert!(log.borrow().is_empty());

    harness.key(NamedKey::Escape);
    assert_eq!(*log.borrow(), vec![DismissReason::Escape]);
    assert!(harness.find("layer-a").is_some());
}

#[test]
fn dismissable_standalone_respects_disabled_escape() {
    let log: Rc<RefCell<Vec<DismissReason>>> = Rc::new(RefCell::new(Vec::new()));
    let view = Dismissable(
        DismissableProps::builder()
            .test_id("layer")
            .class(class("w-[120px] h-[50px]"))
            .dismiss_on_escape(false)
            .dismiss_on_outside_pointer(false)
            .dismiss_on_focus_outside(false)
            .on_dismiss({
                let log = log.clone();
                move |reason| log.borrow_mut().push(reason)
            })
            .child(div().test_id("body").class(class("w-[100px] h-[40px]")))
            .build(),
    );
    let mut harness = TreeHarness::new(div().child(view));
    assert!(harness.find("layer").is_some());
    harness.key(NamedKey::Escape);
    assert!(log.borrow().is_empty());
    assert!(harness.find("layer").is_some());
}

#[test]
fn modal_blocks_background_pointer_scroll_and_accessibility() {
    let bg_presses = Rc::new(Cell::new(0_u32));
    let root = div()
        .test_id("root")
        .class(class("w-[640px] h-[480px]"))
        .child(button("background", &bg_presses))
        .child(
            div()
                .test_id("scroll")
                .class(class("w-[200px] h-[100px] overflow-y-auto"))
                .child(
                    div()
                        .test_id("scroll-content")
                        .class(class("w-[100px] h-[300px]")),
                ),
        )
        .child(
            Portal::new()
                .modal(true)
                .anchor(Rect::new(320.0, 240.0, 10.0, 10.0))
                .test_id("modal")
                .role(AccessRole::Dialog)
                .class(class("w-[200px] h-[120px]"))
                .dismiss_on_outside_pointer(false)
                .child(
                    div()
                        .role(AccessRole::Button)
                        .test_id("inside-1")
                        .class(class("w-[80px] h-[30px]")),
                )
                .child(
                    div()
                        .role(AccessRole::Button)
                        .test_id("inside-2")
                        .class(class("w-[80px] h-[30px]")),
                )
                .child(
                    div()
                        .test_id("inner-scroll")
                        .class(class("w-[100px] h-[60px] overflow-y-auto"))
                        .child(
                            div()
                                .test_id("inner-content")
                                .class(class("w-[100px] h-[200px]")),
                        ),
                ),
        );
    let mut harness = TreeHarness::new(root);
    let inside1 = harness.find("inside-1").expect("inside-1");
    let inside2 = harness.find("inside-2").expect("inside-2");
    assert_eq!(
        harness.focused(),
        Some(inside1),
        "modal auto-focuses first focusable child"
    );

    harness.key(NamedKey::Tab);
    assert_eq!(harness.focused(), Some(inside2));
    harness.key(NamedKey::Tab);
    assert_eq!(
        harness.focused(),
        Some(inside1),
        "Tab cycles inside the trapping focus scope"
    );
    harness.key_with(NamedKey::Tab, Modifiers::new(true, false, false, false));
    assert_eq!(harness.focused(), Some(inside2));

    let background = harness.find("background").expect("background");
    let bg_point = harness.tree.node(background).unwrap().bounds().center();
    click_at(&mut harness, bg_point);
    assert_eq!(
        bg_presses.get(),
        0,
        "modal layer blocks pointer events to background"
    );
    assert_eq!(
        harness.focused(),
        Some(inside2),
        "blocked click does not move focus outside the modal"
    );

    let scroll = harness.find("scroll").expect("scroll");
    let scroll_point = harness.tree.node(scroll).unwrap().bounds().center();
    harness.dispatch(InputEvent::Scroll(ScrollEvent::new(
        scroll_point,
        Point::new(0.0, 50.0),
    )));
    assert_eq!(
        harness.tree.scroll_offset(scroll),
        Point::ZERO,
        "background scroll is locked while modal is open"
    );

    let inner_scroll = harness.find("inner-scroll").expect("inner scroll");
    let inner_point = harness.tree.node(inner_scroll).unwrap().bounds().center();
    harness.dispatch(InputEvent::Scroll(ScrollEvent::new(
        inner_point,
        Point::new(0.0, 50.0),
    )));
    assert_eq!(
        harness.tree.scroll_offset(inner_scroll),
        Point::new(0.0, 50.0),
        "scrolling inside the modal content stays allowed"
    );

    assert!(harness.a11y("background").is_none());
    assert!(harness.a11y("inside-1").is_some());

    harness.key(NamedKey::Escape);
    assert!(harness.find("modal").is_none());
    harness.frame();
    assert!(harness.a11y("background").is_some());
}

#[test]
fn modal_restores_focus_when_closed() {
    let open = signal(false);
    let bg_presses = Rc::new(Cell::new(0_u32));
    let view = div()
        .test_id("root")
        .class(class("w-[640px] h-[480px]"))
        .child(button("background", &bg_presses))
        .child(Show::new(
            open,
            move || {
                Portal::new()
                    .modal(true)
                    .anchor(Rect::new(320.0, 240.0, 10.0, 10.0))
                    .test_id("modal")
                    .class(class("w-[200px] h-[120px]"))
                    .on_dismiss(move |_reason| open.set(false))
                    .child(
                        div()
                            .role(AccessRole::Button)
                            .test_id("modal-button")
                            .class(class("w-[80px] h-[30px]")),
                    )
            },
            div,
        ));
    let mut harness = TreeHarness::new(view);
    let background = harness.find("background").expect("background");
    harness.click(background);
    assert_eq!(harness.focused(), Some(background));
    assert_eq!(bg_presses.get(), 1);

    open.set(true);
    harness.frame();
    harness.frame();
    let modal_button = harness.find("modal-button").expect("modal button");
    assert_eq!(harness.focused(), Some(modal_button));

    harness.key(NamedKey::Escape);
    assert!(harness.find("modal").is_none());
    assert_eq!(
        harness.focused(),
        Some(background),
        "closing the modal restores the previous focus"
    );
    harness.frame();
    assert!(harness.a11y("background").is_some());
}

#[test]
fn focus_scope_auto_focuses_traps_and_restores() {
    let open = signal(false);
    let outside_presses = Rc::new(Cell::new(0_u32));
    let view = div()
        .test_id("root")
        .class(class("w-[640px] h-[480px]"))
        .child(button("outside", &outside_presses))
        .child(Show::new(
            open,
            || {
                FocusScope(
                    FocusScopeProps::builder()
                        .child(
                            div()
                                .role(AccessRole::Button)
                                .test_id("inside")
                                .class(class("w-[80px] h-[30px]")),
                        )
                        .build(),
                )
            },
            div,
        ));
    let mut harness = TreeHarness::new(view);
    let outside = harness.find("outside").expect("outside");
    harness.click(outside);
    assert_eq!(harness.focused(), Some(outside));

    open.set(true);
    harness.frame();
    harness.frame();
    let inside = harness.find("inside").expect("inside");
    assert_eq!(harness.focused(), Some(inside));

    harness.key(NamedKey::Tab);
    assert_eq!(
        harness.focused(),
        Some(inside),
        "trapped scope cycles focus inside its subtree"
    );

    open.set(false);
    harness.frame();
    assert!(harness.find("inside").is_none());
    assert_eq!(
        harness.focused(),
        Some(outside),
        "removing the scope restores the previous focus"
    );
}

#[test]
fn presence_keeps_exiting_layer_mounted_then_removes_it() {
    let open = signal(true);
    let view = div().child(
        div()
            .test_id("background")
            .class(class("w-[640px] h-[480px]"))
            .child(Presence::new(open, || {
                Portal::new()
                    .test_id("layer")
                    .class(class("w-[100px] h-[50px]"))
                    .child(
                        div()
                            .role(AccessRole::Button)
                            .test_id("inside")
                            .class(class("w-[80px] h-[30px]")),
                    )
            })),
    );
    let mut harness = TreeHarness::new(view);
    let inside = harness.find("inside").expect("inside");
    let point = harness.tree.node(inside).unwrap().bounds().center();
    assert_eq!(harness.tree.hit_test(point), Some(inside));

    open.set(false);
    harness.frame();
    assert!(
        harness.find("layer").is_some(),
        "exiting layer stays mounted"
    );
    assert!(
        harness.tree.hit_test(point) != Some(inside),
        "exiting layer is skipped by hit testing"
    );

    harness.frame();
    assert!(harness.find("layer").is_none());
    assert!(harness.find("inside").is_none());
    let overlay_root = harness.tree.overlay_root().expect("overlay root");
    assert!(
        harness
            .tree
            .node(overlay_root)
            .is_some_and(|node| node.children().is_empty())
    );
}

#[test]
fn outside_pointer_callback_reports_reason() {
    let log: Rc<RefCell<Vec<DismissReason>>> = Rc::new(RefCell::new(Vec::new()));
    let inside_presses = Rc::new(Cell::new(0_u32));
    let outside_presses = Rc::new(Cell::new(0_u32));
    let root = div()
        .class(class("w-[640px] h-[480px]"))
        .child(button("outside", &outside_presses))
        .child(
            Portal::new()
                .anchor(Rect::new(300.0, 300.0, 20.0, 20.0))
                .test_id("layer")
                .class(class("w-[100px] h-[50px]"))
                .dismiss_on_focus_outside(false)
                .on_dismiss({
                    let log = log.clone();
                    move |reason| log.borrow_mut().push(reason)
                })
                .child(button("inside", &inside_presses)),
        );
    let mut harness = TreeHarness::new(root);
    let inside = harness.find("inside").expect("inside");
    harness.click(inside);
    let outside = harness.find("outside").expect("outside");
    harness.click(outside);
    assert_eq!(*log.borrow(), vec![DismissReason::OutsidePointer]);
    assert!(harness.find("layer").is_some());
}

#[test]
fn presence_removes_portal_inside_overlay_content() {
    let open = signal(true);
    let anchor = Rect::new(100.0, 100.0, 20.0, 20.0);
    let view = div().child(
        Portal::new()
            .anchor(anchor)
            .test_id("outer")
            .class(class("w-[150px] h-[80px]"))
            .child(Presence::new(open, move || {
                Portal::new()
                    .anchor(anchor)
                    .test_id("inner")
                    .class(class("w-[80px] h-[40px]"))
                    .child(
                        div()
                            .test_id("inner-body")
                            .class(class("w-[70px] h-[30px]")),
                    )
            })),
    );
    let mut harness = TreeHarness::new(view);
    assert!(harness.find("outer").is_some());
    assert!(harness.find("inner").is_some());

    open.set(false);
    harness.frame();
    assert!(harness.find("inner").is_some(), "inner layer exits first");
    for _ in 0..3 {
        harness.frame();
    }
    assert!(harness.find("inner").is_none());
    assert!(harness.find("inner-body").is_none());
    assert!(harness.find("outer").is_some());
    let overlay_root = harness.tree.overlay_root().expect("overlay root");
    assert_eq!(
        harness.tree.node(overlay_root).unwrap().children().len(),
        1,
        "only the outer layer remains"
    );

    harness.frame_with(Size::new(800.0, 600.0));
    assert!(harness.find("outer").is_some());
}

// --- Review findings ---

fn subtree_ids(tree: &rui_core::tree::UiTree, id: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack = vec![id];
    while let Some(current) = stack.pop() {
        out.push(current);
        if let Some(node) = tree.node(current) {
            stack.extend(node.children().iter().copied());
        }
    }
    out
}

#[test]
fn closing_last_overlay_reports_removed_nodes_and_settles() {
    let open = signal(true);
    let view = div()
        .test_id("root")
        .class(class("w-[640px] h-[480px]"))
        .child(Show::new(
            open,
            || {
                Portal::new()
                    .test_id("layer")
                    .class(class("w-[100px] h-[50px]"))
                    .child(
                        div()
                            .role(AccessRole::Button)
                            .test_id("inside")
                            .class(class("w-[80px] h-[30px]")),
                    )
            },
            div,
        ));
    let mut harness = TreeHarness::new(view);
    let layer = harness.find("layer").expect("layer");
    let layer_node = harness.tree.node(layer).unwrap().parent().unwrap();
    let overlay_nodes = subtree_ids(&harness.tree, layer_node);
    let removed_layouts_before = harness.removed_layouts();
    assert!(overlay_nodes.len() >= 3);

    open.set(false);
    let output = harness.frame_output();
    assert!(harness.find("layer").is_none());
    for id in &overlay_nodes {
        assert!(
            output.a11y.removed.contains(id),
            "overlay node {id:?} missing from a11y.removed: {:?}",
            output.a11y.removed
        );
    }
    assert!(
        harness.removed_layouts() > removed_layouts_before,
        "layout nodes of the closed overlay were not removed"
    );
    assert!(
        !harness.tree.needs_frame(),
        "closed overlay still leaves pending frame work"
    );
}

#[test]
fn focus_moves_back_to_main_in_overlay_exit_frame() {
    let open = signal(false);
    let bg_presses = Rc::new(Cell::new(0_u32));
    let modal_presses = Rc::new(Cell::new(0_u32));
    let view = div()
        .test_id("root")
        .class(class("w-[640px] h-[480px]"))
        .child(button("background", &bg_presses))
        .child(Presence::new(open, move || {
            Portal::new()
                .modal(true)
                .test_id("modal")
                .class(class("w-[100px] h-[50px]"))
                .child(button("inside", &modal_presses))
        }));
    let mut harness = TreeHarness::new(view);
    let background = harness.find("background").expect("background");
    harness.click(background);
    assert_eq!(harness.focused(), Some(background));

    open.set(true);
    harness.frame();
    harness.frame();
    let inside = harness.find("inside").expect("inside");
    assert_eq!(harness.focused(), Some(inside));

    open.set(false);
    let output = harness.frame_output();
    assert!(
        harness.find("modal").is_some(),
        "exiting modal stays mounted"
    );
    assert_eq!(
        harness.focused(),
        Some(background),
        "focus returns immediately when the exit starts"
    );
    assert_eq!(
        output.a11y.focus,
        Some(background),
        "the frame in which the focus returns reports it"
    );
}

#[test]
fn overlay_respects_user_max_width_and_height() {
    let harness = TreeHarness::new(
        div().class(class("w-[640px] h-[480px]")).child(
            Portal::new()
                .anchor(Rect::new(100.0, 10.0, 80.0, 20.0))
                .side(Side::Bottom)
                .test_id("rem")
                .class(class("w-[120px] h-[40px] max-w-sm max-h-96")),
        ),
    );
    let rem = harness.find("rem").expect("rem popover");
    let style = harness.tree.node(rem).unwrap().computed_style();
    assert_eq!(
        style.max_width,
        Length::Px(384.0),
        "max-w-sm must cap the available width"
    );
    assert_eq!(
        style.max_height,
        Length::Px(384.0),
        "max-h-96 must cap the available height"
    );

    let percent = TreeHarness::new(
        div().class(class("w-[640px] h-[480px]")).child(
            Portal::new()
                .anchor(Rect::new(100.0, 10.0, 80.0, 20.0))
                .side(Side::Bottom)
                .test_id("percent")
                .class(class("w-[120px] h-[40px] max-w-[50%] max-h-[25%]")),
        ),
    );
    let percent_node = percent.find("percent").expect("percent popover");
    let style = percent.tree.node(percent_node).unwrap().computed_style();
    assert_eq!(style.max_width, Length::Px(320.0));
    assert_eq!(style.max_height, Length::Px(120.0));

    let constrained = TreeHarness::new(
        div().class(class("w-[640px] h-[480px]")).child(
            Portal::new()
                .anchor(Rect::new(100.0, 400.0, 80.0, 32.0))
                .side(Side::Bottom)
                .test_id("space")
                .class(class("w-[120px] h-[40px] max-w-[500px] max-h-[400px]")),
        ),
    );
    let space = constrained.find("space").expect("constrained popover");
    let style = constrained.tree.node(space).unwrap().computed_style();
    assert_eq!(
        style.max_width,
        Length::Px(500.0),
        "user limit smaller than available width wins"
    );
    assert_eq!(
        style.max_height,
        Length::Px(48.0),
        "available height below the user limit wins"
    );
}

#[test]
fn overlay_follows_transformed_anchor_during_animation() {
    let moving = signal(false);
    let anchor_ref = NodeRef::new();
    let root = div()
        .test_id("root")
        .class(class("w-[640px] h-[480px]"))
        .child(
            div()
                .test_id("mover")
                .class(move || {
                    if moving.get() {
                        class("w-[100px] h-[100px] translate-x-[40px] transition-transform duration-100 ease-linear")
                    } else {
                        class("w-[100px] h-[100px] transition-transform duration-100 ease-linear")
                    }
                })
                .child(
                    div()
                        .test_id("anchor")
                        .class(class("w-[50px] h-[30px]"))
                        .node_ref(anchor_ref.clone()),
                ),
        )
        .child(
            Portal::new()
                .anchor(anchor_ref)
                .side(Side::Bottom)
                .align(Align::Start)
                .test_id("pop")
                .class(class("w-[40px] h-[20px]")),
        );
    let mut harness = TreeHarness::new(root);
    let pop = harness.find("pop").expect("popover");
    assert_eq!(
        harness.tree.node(pop).unwrap().bounds().origin,
        Point::new(0.0, 30.0)
    );

    moving.set(true);
    harness.frame();
    harness.advance(Duration::from_millis(50));
    harness.frame_at_now(Size::new(640.0, 480.0));
    let pop = harness.find("pop").expect("popover");
    let mid = harness.tree.node(pop).unwrap().bounds().origin;
    assert!(
        (mid.x - 20.0).abs() < 0.01,
        "overlay must follow the animated anchor at 50%: {mid:?}"
    );
    assert_eq!(mid.y, 30.0);

    harness.advance(Duration::from_millis(50));
    harness.frame_at_now(Size::new(640.0, 480.0));
    harness.frame_at_now(Size::new(640.0, 480.0));
    let pop = harness.find("pop").expect("popover");
    let end = harness.tree.node(pop).unwrap().bounds().origin;
    assert!(
        (end.x - 40.0).abs() < 0.01,
        "overlay settles at the animated anchor position: {end:?}"
    );
    assert!(!harness.tree.needs_frame());
}

#[test]
fn focus_restore_fires_events_and_restores_focus_visible() {
    let open = signal(false);
    let presses = Rc::new(Cell::new(0_u32));
    let focus_events = Rc::new(Cell::new(0_u32));
    let focus_counter = focus_events.clone();
    let blur_events = Rc::new(Cell::new(0_u32));
    let blur_counter = blur_events.clone();
    let view = div()
        .test_id("root")
        .class(class("w-[640px] h-[480px]"))
        .child(
            div()
                .role(AccessRole::Button)
                .test_id("background")
                .class(class("w-[100px] h-[30px]"))
                .on(Event::Focus, move |_cx| {
                    focus_counter.set(focus_counter.get() + 1);
                })
                .on(Event::Blur, move |_cx| {
                    blur_counter.set(blur_counter.get() + 1);
                })
                .on(Event::Press, move |_cx| {
                    presses.set(presses.get() + 1);
                }),
        )
        .child(Show::new(
            open,
            move || {
                let modal_presses = Rc::new(Cell::new(0_u32));
                Portal::new()
                    .modal(true)
                    .test_id("modal")
                    .class(class("w-[100px] h-[50px]"))
                    .child(button("inside", &modal_presses))
            },
            div,
        ));
    let mut harness = TreeHarness::new(view);
    harness.key(NamedKey::Tab);
    let background = harness.find("background").expect("background");
    assert_eq!(harness.focused(), Some(background));
    assert!(harness.tree.focus().focus_visible());
    assert_eq!(focus_events.get(), 1);

    open.set(true);
    harness.frame();
    harness.frame();
    let inside = harness.find("inside").expect("inside");
    assert_eq!(harness.focused(), Some(inside));
    assert!(blur_events.get() >= 1);
    let focus_before_close = focus_events.get();

    open.set(false);
    harness.frame();
    harness.frame();
    assert_eq!(
        harness.focused(),
        Some(background),
        "closing the modal restores focus to the saved target"
    );
    assert!(
        focus_events.get() > focus_before_close,
        "restoring focus dispatches Event::Focus"
    );
    assert!(
        harness.tree.focus().focus_visible(),
        "focus-visible is restored to the value before opening"
    );
}

#[test]
fn focus_restore_clears_when_target_is_disabled_hidden_or_missing() {
    // Disabled target.
    let open = signal(false);
    let disabled = signal(false);
    let presses = Rc::new(Cell::new(0_u32));
    let view = div()
        .class(class("w-[640px] h-[480px]"))
        .child(
            div()
                .role(AccessRole::Button)
                .test_id("background")
                .class(class("w-[100px] h-[30px]"))
                .attr("disabled", disabled)
                .on(Event::Press, move |_cx| presses.set(presses.get() + 1)),
        )
        .child(Show::new(
            open,
            move || {
                let modal_presses = Rc::new(Cell::new(0_u32));
                Portal::new()
                    .modal(true)
                    .test_id("modal")
                    .class(class("w-[100px] h-[50px]"))
                    .child(button("inside", &modal_presses))
            },
            div,
        ));
    let mut harness = TreeHarness::new(view);
    let background = harness.find("background").expect("background");
    harness.click(background);
    assert_eq!(harness.focused(), Some(background));
    open.set(true);
    harness.frame();
    harness.frame();
    assert!(harness.find("inside").is_some());
    disabled.set(true);
    harness.frame();
    open.set(false);
    harness.frame();
    assert!(harness.find("modal").is_none());
    assert_eq!(
        harness.focused(),
        None,
        "disabled restore target leaves focus empty"
    );

    // Missing target.
    let open = signal(false);
    let show_background = signal(true);
    let presses = Rc::new(Cell::new(0_u32));
    let view = div()
        .class(class("w-[640px] h-[480px]"))
        .child(Show::new(
            show_background,
            {
                let presses = presses.clone();
                move || {
                    let presses = presses.clone();
                    div()
                        .role(AccessRole::Button)
                        .test_id("background")
                        .class(class("w-[100px] h-[30px]"))
                        .on(Event::Press, move |_cx| presses.set(presses.get() + 1))
                }
            },
            || div().test_id("background-gone"),
        ))
        .child(Show::new(
            open,
            move || {
                let modal_presses = Rc::new(Cell::new(0_u32));
                Portal::new()
                    .modal(true)
                    .test_id("modal")
                    .class(class("w-[100px] h-[50px]"))
                    .child(button("inside", &modal_presses))
            },
            div,
        ));
    let mut harness = TreeHarness::new(view);
    let background = harness.find("background").expect("background");
    harness.click(background);
    assert_eq!(harness.focused(), Some(background));
    open.set(true);
    harness.frame();
    harness.frame();
    show_background.set(false);
    harness.frame();
    assert!(harness.find("background").is_none());
    open.set(false);
    harness.frame();
    assert!(harness.find("modal").is_none());
    assert_eq!(
        harness.focused(),
        None,
        "removed restore target leaves focus empty"
    );

    // Hidden target.
    let open = signal(false);
    let hidden = signal(false);
    let presses = Rc::new(Cell::new(0_u32));
    let view = div()
        .class(class("w-[640px] h-[480px]"))
        .child(
            div()
                .role(AccessRole::Button)
                .test_id("background")
                .class(move || {
                    if hidden.get() {
                        class("hidden")
                    } else {
                        class("w-[100px] h-[30px]")
                    }
                })
                .on(Event::Press, move |_cx| presses.set(presses.get() + 1)),
        )
        .child(Show::new(
            open,
            move || {
                let modal_presses = Rc::new(Cell::new(0_u32));
                Portal::new()
                    .modal(true)
                    .test_id("modal")
                    .class(class("w-[100px] h-[50px]"))
                    .child(button("inside", &modal_presses))
            },
            div,
        ));
    let mut harness = TreeHarness::new(view);
    let background = harness.find("background").expect("background");
    harness.click(background);
    assert_eq!(harness.focused(), Some(background));
    open.set(true);
    harness.frame();
    harness.frame();
    hidden.set(true);
    harness.frame();
    open.set(false);
    harness.frame();
    assert!(harness.find("modal").is_none());
    assert_eq!(
        harness.focused(),
        None,
        "hidden restore target leaves focus empty"
    );
}

#[test]
fn overlay_scope_mounts_before_children_and_keeps_child_focus() {
    let presses = Rc::new(Cell::new(0_u32));
    let view = div().child(
        Portal::new()
            .modal(true)
            .test_id("outer")
            .class(class("w-[200px] h-[120px]"))
            .child(button("outer-first", &presses))
            .child(
                Portal::new()
                    .modal(true)
                    .test_id("inner")
                    .class(class("w-[120px] h-[60px]"))
                    .child(button("inner-first", &presses))
                    .child(
                        Portal::new()
                            .modal(true)
                            .test_id("innermost")
                            .class(class("w-[100px] h-[40px]"))
                            .child(button("inner-chosen", &presses)),
                    ),
            ),
    );
    let mut harness = TreeHarness::new(view);
    harness.frame();
    let inner_chosen = harness.find("inner-chosen").expect("inner chosen");
    assert_eq!(
        harness.focused(),
        Some(inner_chosen),
        "outer auto focus must keep the focus set while mounting children"
    );
    harness.key(NamedKey::Tab);
    assert_eq!(
        harness.focused(),
        Some(inner_chosen),
        "the innermost scope is on top of the outer scopes"
    );
}

#[test]
fn focus_scope_pushes_scope_before_children_and_keeps_child_focus() {
    let presses = Rc::new(Cell::new(0_u32));
    let view = div().child(FocusScope(
        FocusScopeProps::builder()
            .child(button("scope-first", &presses))
            .child(
                Portal::new()
                    .anchor(Rect::new(100.0, 100.0, 20.0, 20.0))
                    .auto_focus(true)
                    .test_id("portal")
                    .class(class("w-[80px] h-[40px]"))
                    .child(button("chosen", &presses)),
            )
            .build(),
    ));
    let harness = TreeHarness::new(view);
    let chosen = harness.find("chosen").expect("chosen");
    assert_eq!(
        harness.focused(),
        Some(chosen),
        "FocusScope auto focus must not overwrite a focus set while mounting"
    );
}

#[test]
fn modal_without_focusable_content_focuses_content_itself() {
    let open = signal(false);
    let background_presses = Rc::new(Cell::new(0_u32));
    let view = div()
        .class(class("w-[640px] h-[480px]"))
        .child(button("background", &background_presses))
        .child(Show::new(
            open,
            || {
                Portal::new()
                    .modal(true)
                    .test_id("modal")
                    .class(class("w-[120px] h-[60px]"))
                    .child(div().test_id("label").class(class("w-[80px] h-[20px]")))
            },
            div,
        ));
    let mut harness = TreeHarness::new(view);
    let background = harness.find("background").expect("background");
    harness.click(background);
    assert_eq!(background_presses.get(), 1);
    open.set(true);
    harness.frame();
    harness.frame();
    let modal = harness.find("modal").expect("modal content");
    assert_eq!(
        harness.focused(),
        Some(modal),
        "modal content itself receives focus when nothing inside is focusable"
    );
    assert_eq!(harness.attr(modal, "tabindex").as_deref(), Some("-1"));
    harness.key(NamedKey::Tab);
    assert_eq!(
        harness.focused(),
        Some(modal),
        "content-focused modal keeps focus inside"
    );
    harness.key_event(Key::Named(NamedKey::Enter), KeyState::Pressed, false);
    harness.key_event(Key::Named(NamedKey::Enter), KeyState::Released, false);
    assert_eq!(
        background_presses.get(),
        1,
        "Enter does not re-trigger the background trigger"
    );
}

#[test]
fn exiting_layer_is_skipped_by_dismiss_stack() {
    let open_b = signal(true);
    let log: Rc<RefCell<Vec<(&'static str, DismissReason)>>> = Rc::new(RefCell::new(Vec::new()));
    let log_a = log.clone();
    let log_b = log.clone();
    let view = div().child(
        Portal::new()
            .anchor(Rect::new(300.0, 300.0, 20.0, 20.0))
            .test_id("layer-a")
            .class(class("w-[100px] h-[50px]"))
            .dismiss_on_focus_outside(false)
            .on_dismiss(move |reason| log_a.borrow_mut().push(("a", reason)))
            .child(Presence::new(open_b, move || {
                let log_b = log_b.clone();
                Portal::new()
                    .anchor(Rect::new(300.0, 300.0, 20.0, 20.0))
                    .test_id("layer-b")
                    .class(class("w-[100px] h-[50px]"))
                    .dismiss_on_focus_outside(false)
                    .on_dismiss(move |reason| log_b.borrow_mut().push(("b", reason)))
            })),
    );
    let mut harness = TreeHarness::new(view);
    assert!(harness.find("layer-a").is_some());
    assert!(harness.find("layer-b").is_some());

    open_b.set(false);
    harness.frame();
    assert!(harness.find("layer-b").is_some(), "layer b is exiting");
    harness.key(NamedKey::Escape);
    assert_eq!(
        *log.borrow(),
        vec![("a", DismissReason::Escape)],
        "Escape goes to the next active layer instead of the exiting one"
    );
}

#[test]
fn exiting_modal_unlocks_background_immediately() {
    let open = signal(false);
    let bg_presses = Rc::new(Cell::new(0_u32));
    let inside_presses = Rc::new(Cell::new(0_u32));
    let view = div()
        .test_id("root")
        .class(class("w-[640px] h-[480px]"))
        .child(button("background", &bg_presses))
        .child(
            div()
                .test_id("scroll")
                .class(class("w-[200px] h-[100px] overflow-y-auto"))
                .child(
                    div()
                        .test_id("scroll-content")
                        .class(class("w-[100px] h-[300px]")),
                ),
        )
        .child(Presence::new(open, move || {
            Portal::new()
                .modal(true)
                .test_id("modal")
                .class(class("w-[200px] h-[120px]"))
                .dismiss_on_focus_outside(false)
                .child(button("inside", &inside_presses))
        }));
    let mut harness = TreeHarness::new(view);
    let background = harness.find("background").expect("background");
    harness.click(background);
    assert_eq!(harness.focused(), Some(background));
    open.set(true);
    harness.frame();
    harness.frame();
    let inside = harness.find("inside").expect("inside");
    assert_eq!(harness.focused(), Some(inside));
    assert!(harness.a11y("background").is_none());

    open.set(false);
    harness.frame_output();
    assert!(harness.find("modal").is_some(), "modal is exiting");
    let background = harness.find("background").expect("background");
    let bg_point = harness.tree.node(background).unwrap().bounds().center();
    assert_eq!(
        harness.tree.hit_test(bg_point),
        Some(background),
        "background is hit-testable during the exit"
    );
    assert!(
        harness.a11y("background").is_some(),
        "background is accessible during the exit"
    );
    assert_eq!(harness.focused(), Some(background));

    let scroll = harness.find("scroll").expect("scroll");
    let scroll_point = harness.tree.node(scroll).unwrap().bounds().center();
    harness.dispatch(InputEvent::Scroll(ScrollEvent::new(
        scroll_point,
        Point::new(0.0, 50.0),
    )));
    assert!(
        harness.tree.scroll_offset(scroll).y > 0.0,
        "background scroll is unlocked when the exit starts"
    );
}

#[test]
fn focus_clear_is_reported_when_overlay_with_focus_closes() {
    let open = signal(true);
    let presses = Rc::new(Cell::new(0_u32));
    let view = div().child(Show::new(
        open,
        move || {
            let presses = presses.clone();
            Portal::new()
                .anchor(Rect::new(100.0, 100.0, 20.0, 20.0))
                .auto_focus(true)
                .trap_focus(false)
                .restore_focus(false)
                .test_id("layer")
                .class(class("w-[100px] h-[50px]"))
                .child(button("inside", &presses))
        },
        div,
    ));
    let mut harness = TreeHarness::new(view);
    harness.frame();
    let inside = harness.find("inside").expect("inside");
    assert_eq!(harness.focused(), Some(inside));

    open.set(false);
    let output = harness.frame_output();
    assert!(harness.find("layer").is_none());
    assert_eq!(output.a11y.focus, None);
    assert!(
        output.a11y.focus_cleared,
        "closing a layer whose node had focus reports the cleared focus"
    );
}

#[test]
fn outside_ignore_trigger_toggles_layer_once() {
    let open = signal(false);
    let dismisses = Rc::new(Cell::new(0_u32));
    let trigger_ref = NodeRef::new();
    let dismiss_open = open;
    let trigger_open = open;
    let view = div()
        .test_id("root")
        .class(class("w-[640px] h-[480px]"))
        .child(
            div()
                .role(AccessRole::Button)
                .test_id("trigger")
                .class(class("w-[100px] h-[30px]"))
                .node_ref(trigger_ref.clone())
                .on(Event::Press, move |_cx| {
                    trigger_open.set(!trigger_open.get())
                }),
        )
        .child(Show::new(
            open,
            {
                let dismisses = dismisses.clone();
                move || {
                    let dismisses = dismisses.clone();
                    Portal::new()
                        .anchor(Rect::new(200.0, 200.0, 20.0, 20.0))
                        .outside_ignore(trigger_ref.clone())
                        .dismiss_on_focus_outside(false)
                        .test_id("pop")
                        .class(class("w-[100px] h-[50px]"))
                        .on_dismiss(move |_reason| {
                            dismisses.set(dismisses.get() + 1);
                            dismiss_open.set(false);
                        })
                        .child(div().test_id("body").class(class("w-[80px] h-[30px]")))
                }
            },
            div,
        ));
    let mut harness = TreeHarness::new(view);
    let trigger = harness.find("trigger").expect("trigger");
    harness.click(trigger);
    assert!(harness.find("pop").is_some(), "trigger opens the layer");
    harness.click(trigger);
    assert!(
        harness.find("pop").is_none(),
        "the ignored trigger closes the layer once instead of reopening it"
    );
    assert_eq!(dismisses.get(), 0, "ignored trigger is not outside");

    harness.click(trigger);
    assert!(harness.find("pop").is_some());
    click_at(&mut harness, Point::new(500.0, 400.0));
    assert!(harness.find("pop").is_none());
    assert_eq!(dismisses.get(), 1, "real outside click dismisses once");
}

#[test]
fn outside_ignore_accepts_multiple_targets_on_dismissable_and_popper() {
    let dismisses = Rc::new(Cell::new(0_u32));
    let first_ref = NodeRef::new();
    let second_ref = NodeRef::new();
    let view = div()
        .class(class("w-[640px] h-[480px]"))
        .child(
            div()
                .role(AccessRole::Button)
                .test_id("first")
                .class(class("w-[100px] h-[30px]"))
                .node_ref(first_ref.clone()),
        )
        .child(
            div()
                .role(AccessRole::Button)
                .test_id("second")
                .class(class("w-[100px] h-[30px]"))
                .node_ref(second_ref.clone()),
        )
        .child(Dismissable(
            DismissableProps::builder()
                .test_id("layer")
                .class(class("w-[100px] h-[40px]"))
                .outside_ignore(first_ref.clone())
                .outside_ignore(second_ref.clone())
                .dismiss_on_escape(false)
                .dismiss_on_focus_outside(false)
                .on_dismiss({
                    let dismisses = dismisses.clone();
                    move |_reason| dismisses.set(dismisses.get() + 1)
                })
                .child(
                    div()
                        .test_id("layer-body")
                        .class(class("w-[80px] h-[20px]")),
                )
                .build(),
        ));
    let mut harness = TreeHarness::new(view);
    let first = harness.find("first").expect("first");
    let second = harness.find("second").expect("second");
    harness.click(first);
    harness.click(second);
    assert_eq!(dismisses.get(), 0, "both ignored subtrees are excluded");
    assert!(harness.find("layer").is_some());
    click_at(&mut harness, Point::new(500.0, 400.0));
    assert_eq!(dismisses.get(), 1);

    let popper_dismisses = Rc::new(Cell::new(0_u32));
    let first_ref = NodeRef::new();
    let second_ref = NodeRef::new();
    let view = div()
        .class(class("w-[640px] h-[480px]"))
        .child(
            div()
                .role(AccessRole::Button)
                .test_id("first")
                .class(class("w-[100px] h-[30px]"))
                .node_ref(first_ref.clone()),
        )
        .child(
            div()
                .role(AccessRole::Button)
                .test_id("second")
                .class(class("w-[100px] h-[30px]"))
                .node_ref(second_ref.clone()),
        )
        .child(Popper(
            PopperProps::builder()
                .anchor(Rect::new(300.0, 300.0, 20.0, 20.0))
                .test_id("popper")
                .class(class("w-[100px] h-[40px]"))
                .outside_ignore(first_ref)
                .outside_ignore(second_ref)
                .dismiss_on_escape(false)
                .dismiss_on_focus_outside(false)
                .on_dismiss({
                    let popper_dismisses = popper_dismisses.clone();
                    move |_reason| popper_dismisses.set(popper_dismisses.get() + 1)
                })
                .child(
                    div()
                        .test_id("popper-body")
                        .class(class("w-[80px] h-[20px]")),
                )
                .build(),
        ));
    let mut harness = TreeHarness::new(view);
    let first = harness.find("first").expect("first");
    let second = harness.find("second").expect("second");
    harness.click(first);
    harness.click(second);
    assert_eq!(
        popper_dismisses.get(),
        0,
        "both ignored subtrees are excluded by Popper"
    );
    assert!(harness.find("popper").is_some());
    click_at(&mut harness, Point::new(500.0, 400.0));
    assert_eq!(popper_dismisses.get(), 1);
}

#[test]
fn notification_stays_above_modal_and_outside_dismiss_stack() {
    let toast_presses = Rc::new(Cell::new(0_u32));
    let dialog_presses = Rc::new(Cell::new(0_u32));
    let toast_button = {
        let toast_presses = toast_presses.clone();
        div()
            .role(AccessRole::Button)
            .test_id("toast-btn")
            .class(class("w-[80px] h-[30px]"))
            .on(Event::Press, move |_cx| {
                toast_presses.set(toast_presses.get() + 1);
            })
    };
    let toast = Portal::new()
        .priority(OverlayPriority::Notification)
        .anchor(Rect::new(100.0, 100.0, 80.0, 30.0))
        .test_id("toast")
        .class(class("w-[100px] h-[40px]"))
        .child(toast_button);
    let dialog = Portal::new()
        .modal(true)
        .anchor(Rect::new(300.0, 300.0, 10.0, 10.0))
        .test_id("dialog")
        .class(class("w-[120px] h-[80px]"))
        .child(button("dialog-btn", &dialog_presses));

    let mut harness = TreeHarness::new(
        div()
            .class(class("w-[640px] h-[480px]"))
            .child(button("background", &toast_presses))
            .child(toast)
            .child(dialog),
    );
    harness.frame();
    let toast_btn = harness.find("toast-btn").expect("toast button");
    harness.click(toast_btn);
    assert_eq!(
        toast_presses.get(),
        1,
        "the notification stays clickable above the modal layer"
    );
    assert!(
        harness.find("dialog").is_some(),
        "a click on the toast does not dismiss the dialog"
    );
    assert_eq!(harness.focused(), Some(toast_btn));
    assert!(
        harness.a11y("toast-btn").is_some(),
        "notification is visible to assistive technology"
    );
    assert!(harness.a11y("dialog-btn").is_some());
    assert!(
        harness.a11y("background").is_none(),
        "the modal still hides the main background"
    );
    harness.key(NamedKey::Escape);
    assert!(
        harness.find("dialog").is_none(),
        "Escape targets the top normal layer, not the notification"
    );
    assert!(harness.find("toast").is_some());
    assert!(
        harness.a11y("background").is_some(),
        "background is accessible after the dialog closes"
    );

    // Toast opened after the dialog must not swallow its Escape.
    let presses = Rc::new(Cell::new(0_u32));
    let toast = Portal::new()
        .priority(OverlayPriority::Notification)
        .anchor(Rect::new(100.0, 100.0, 80.0, 30.0))
        .test_id("toast")
        .class(class("w-[100px] h-[40px]"))
        .child(
            div()
                .role(AccessRole::Button)
                .test_id("toast-btn")
                .class(class("w-[80px] h-[30px]")),
        );
    let dialog = Portal::new()
        .modal(true)
        .anchor(Rect::new(300.0, 300.0, 10.0, 10.0))
        .test_id("dialog")
        .class(class("w-[120px] h-[80px]"))
        .child(button("dialog-btn", &presses));
    let mut harness = TreeHarness::new(
        div()
            .class(class("w-[640px] h-[480px]"))
            .child(dialog)
            .child(toast),
    );
    harness.frame();
    assert!(harness.find("dialog").is_some());
    assert!(harness.find("toast").is_some());
    harness.key(NamedKey::Escape);
    assert!(
        harness.find("dialog").is_none(),
        "Escape reaches the dialog below the notification"
    );
    assert!(harness.find("toast").is_some());
}

#[test]
fn focusing_outside_then_closing_keeps_the_new_focus() {
    let open = signal(false);
    let trigger_presses = Rc::new(Cell::new(0_u32));
    let outside_presses = Rc::new(Cell::new(0_u32));
    let inside_presses = Rc::new(Cell::new(0_u32));
    let view = div()
        .test_id("root")
        .class(class("w-[640px] h-[480px]"))
        .child(button("outside", &outside_presses))
        .child(button("trigger", &trigger_presses))
        .child(Show::new(
            open,
            {
                let inside_presses = inside_presses.clone();
                move || {
                    Portal::new()
                        .anchor(Rect::new(300.0, 100.0, 20.0, 20.0))
                        .test_id("pop")
                        .class(class("w-[100px] h-[50px]"))
                        .auto_focus(true)
                        .restore_focus(true)
                        .trap_focus(false)
                        .dismiss_on_outside_pointer(false)
                        .dismiss_on_focus_outside(true)
                        .on_dismiss(move |_reason| open.set(false))
                        .child(button("inside", &inside_presses))
                }
            },
            div,
        ));
    let mut harness = TreeHarness::new(view);
    let trigger = harness.find("trigger").expect("trigger");
    harness.click(trigger);
    assert_eq!(harness.focused(), Some(trigger));
    open.set(true);
    harness.frame();
    harness.frame();
    let inside = harness.find("inside").expect("inside");
    assert_eq!(harness.focused(), Some(inside));

    let outside = harness.find("outside").expect("outside");
    harness.click(outside);
    assert!(
        harness.find("pop").is_none(),
        "focus outside closes the popover"
    );
    assert_eq!(
        harness.focused(),
        Some(outside),
        "closing after focusing outside keeps the new focus"
    );
}

#[test]
fn closing_then_focusing_outside_keeps_the_new_focus() {
    let open = signal(false);
    let trigger_presses = Rc::new(Cell::new(0_u32));
    let outside_presses = Rc::new(Cell::new(0_u32));
    let inside_presses = Rc::new(Cell::new(0_u32));
    let view = div()
        .test_id("root")
        .class(class("w-[640px] h-[480px]"))
        .child(button("outside", &outside_presses))
        .child(button("trigger", &trigger_presses))
        .child(Show::new(
            open,
            {
                let inside_presses = inside_presses.clone();
                move || {
                    Portal::new()
                        .anchor(Rect::new(300.0, 100.0, 20.0, 20.0))
                        .test_id("pop")
                        .class(class("w-[100px] h-[50px]"))
                        .auto_focus(true)
                        .restore_focus(true)
                        .trap_focus(false)
                        .dismiss_on_outside_pointer(true)
                        .dismiss_on_focus_outside(false)
                        .on_dismiss(move |_reason| open.set(false))
                        .child(button("inside", &inside_presses))
                }
            },
            div,
        ));
    let mut harness = TreeHarness::new(view);
    let trigger = harness.find("trigger").expect("trigger");
    harness.click(trigger);
    assert_eq!(harness.focused(), Some(trigger));
    open.set(true);
    harness.frame();
    harness.frame();
    let inside = harness.find("inside").expect("inside");
    assert_eq!(harness.focused(), Some(inside));

    let outside = harness.find("outside").expect("outside");
    harness.click(outside);
    assert!(
        harness.find("pop").is_none(),
        "outside click closes the popover"
    );
    assert_eq!(
        harness.focused(),
        Some(outside),
        "closing before focusing outside keeps the new focus"
    );
}

#[test]
fn delayed_presence_removal_does_not_steal_focus() {
    let open = signal(false);
    let trigger_presses = Rc::new(Cell::new(0_u32));
    let outside_presses = Rc::new(Cell::new(0_u32));
    let inside_presses = Rc::new(Cell::new(0_u32));
    let view = div()
        .test_id("root")
        .class(class("w-[640px] h-[480px]"))
        .child(button("outside", &outside_presses))
        .child(button("trigger", &trigger_presses))
        .child(Presence::new(open, {
            let inside_presses = inside_presses.clone();
            move || {
                Portal::new()
                    .anchor(Rect::new(300.0, 100.0, 20.0, 20.0))
                    .test_id("pop")
                    .class(move || {
                        class(if open.get() {
                            "w-[100px] h-[50px] transition-opacity duration-100 opacity-100"
                        } else {
                            "w-[100px] h-[50px] transition-opacity duration-100 opacity-0"
                        })
                    })
                    .auto_focus(true)
                    .restore_focus(true)
                    .trap_focus(false)
                    .dismiss_on_outside_pointer(false)
                    .dismiss_on_focus_outside(false)
                    .child(button("inside", &inside_presses))
            }
        }));
    let mut harness = TreeHarness::new(view);
    let trigger = harness.find("trigger").expect("trigger");
    harness.click(trigger);
    assert_eq!(harness.focused(), Some(trigger));
    open.set(true);
    harness.frame();
    harness.frame();
    let inside = harness.find("inside").expect("inside");
    assert_eq!(harness.focused(), Some(inside));

    open.set(false);
    harness.frame();
    assert!(harness.find("pop").is_some(), "layer exits with animation");
    let outside = harness.find("outside").expect("outside");
    harness.click(outside);
    assert_eq!(harness.focused(), Some(outside));
    for _ in 0..12 {
        harness.frame();
        if harness.find("pop").is_none() {
            break;
        }
    }
    assert!(harness.find("pop").is_none(), "exiting layer is removed");
    assert_eq!(
        harness.focused(),
        Some(outside),
        "the end of the animation keeps the focus set during the fade"
    );
}

#[test]
fn nested_overlays_closing_together_restore_outermost_target() {
    let open = signal(false);
    let trigger_presses = Rc::new(Cell::new(0_u32));
    let outer_presses = Rc::new(Cell::new(0_u32));
    let inner_presses = Rc::new(Cell::new(0_u32));
    let view = div()
        .test_id("root")
        .class(class("w-[640px] h-[480px]"))
        .child(button("trigger", &trigger_presses))
        .child(Show::new(
            open,
            {
                let outer_presses = outer_presses.clone();
                let inner_presses = inner_presses.clone();
                move || {
                    Portal::new()
                        .anchor(Rect::new(200.0, 150.0, 20.0, 20.0))
                        .test_id("outer")
                        .class(class("w-[180px] h-[100px]"))
                        .auto_focus(true)
                        .restore_focus(true)
                        .trap_focus(false)
                        .dismiss_on_outside_pointer(false)
                        .dismiss_on_focus_outside(false)
                        .child(button("outer-inside", &outer_presses))
                        .child(
                            Portal::new()
                                .anchor(Rect::new(240.0, 180.0, 20.0, 20.0))
                                .test_id("inner")
                                .class(class("w-[140px] h-[60px]"))
                                .auto_focus(true)
                                .restore_focus(true)
                                .trap_focus(false)
                                .dismiss_on_outside_pointer(false)
                                .dismiss_on_focus_outside(false)
                                .child(button("inner-inside", &inner_presses)),
                        )
                }
            },
            div,
        ));
    let mut harness = TreeHarness::new(view);
    let trigger = harness.find("trigger").expect("trigger");
    harness.click(trigger);
    open.set(true);
    harness.frame();
    harness.frame();
    let inner = harness.find("inner-inside").expect("inner content");
    assert_eq!(harness.focused(), Some(inner));

    open.set(false);
    harness.frame();
    assert!(harness.find("outer").is_none());
    assert!(harness.find("inner").is_none());
    assert_eq!(
        harness.focused(),
        Some(trigger),
        "closing nested restoring scopes together restores the outermost target"
    );
}

#[test]
fn modal_blocks_keyboard_and_chained_scroll_in_background() {
    let root = div()
        .test_id("root")
        .class(class("w-[640px] h-[480px] overflow-y-auto"))
        .child(
            div()
                .test_id("outer-content")
                .class(class("w-[640px] h-[1000px]"))
                .child(
                    div()
                        .test_id("inner-scroll")
                        .class(class("w-[200px] h-[100px] overflow-y-auto"))
                        .child(
                            div()
                                .test_id("inner-content")
                                .class(class("w-[200px] h-[400px]")),
                        ),
                )
                .child(
                    div()
                        .test_id("inner-target")
                        .class(class("w-[200px] h-[60px]")),
                ),
        )
        .child(
            Portal::new()
                .modal(true)
                .anchor(Rect::new(320.0, 240.0, 10.0, 10.0))
                .test_id("modal")
                .role(AccessRole::Dialog)
                .class(class("w-[200px] h-[120px]"))
                .dismiss_on_outside_pointer(false)
                .child(
                    div()
                        .test_id("modal-body")
                        .class(class("w-[120px] h-[60px]")),
                ),
        );
    let mut harness = TreeHarness::new(root);
    let outer = harness.find("root").expect("root");
    let inner = harness.find("inner-scroll").expect("inner scroll");
    let body = harness.find("modal-body").expect("modal body");
    assert!(
        harness.focused().is_some(),
        "modal content takes focus when open"
    );

    // Pointer over the background: wheel and scroll chaining stay blocked.
    let inner_point = harness.tree.node(inner).unwrap().bounds().center();
    harness.dispatch(InputEvent::Scroll(ScrollEvent::new(
        inner_point,
        Point::new(0.0, 50.0),
    )));
    assert_eq!(harness.tree.scroll_offset(inner), Point::ZERO);
    assert_eq!(
        harness.tree.scroll_offset(outer),
        Point::ZERO,
        "overscroll chaining does not reach the background"
    );

    // Space with the pointer over the background must not scroll it.
    harness.dispatch(InputEvent::Pointer(PointerEvent::new(
        PointerPhase::Move,
        inner_point,
    )));
    harness.key(NamedKey::Space);
    assert_eq!(harness.tree.scroll_offset(inner), Point::ZERO);
    assert_eq!(harness.tree.scroll_offset(outer), Point::ZERO);

    // With no focus, the pointer-derived default scroll target must not fall
    // back to the background scroll container.
    harness.dispatch(InputEvent::Window(WindowEvent::Focused(false)));
    assert_eq!(harness.focused(), None);
    let body_point = harness.tree.node(body).unwrap().bounds().center();
    harness.dispatch(InputEvent::Pointer(PointerEvent::new(
        PointerPhase::Move,
        body_point,
    )));
    harness.key(NamedKey::Space);
    assert_eq!(harness.tree.scroll_offset(inner), Point::ZERO);
    assert_eq!(
        harness.tree.scroll_offset(outer),
        Point::ZERO,
        "Space must not use the background as default scroll target while a modal is open"
    );

    // Arrow keys at the end of a modal-internal scroll container do not chain
    // into the background either.
    harness.dispatch(InputEvent::Window(WindowEvent::Focused(true)));
    let inner_scroll_portal = harness
        .tree
        .nodes()
        .find(|node| node.test_id() == Some("modal-body"))
        .map(|node| node.id())
        .expect("body");
    let body_center = harness
        .tree
        .node(inner_scroll_portal)
        .unwrap()
        .bounds()
        .center();
    harness.dispatch(InputEvent::Pointer(PointerEvent::new(
        PointerPhase::Move,
        body_center,
    )));
    for _ in 0..10 {
        let mut event = KeyEvent::new(Key::Named(NamedKey::ArrowDown), KeyState::Pressed);
        event.repeat = false;
        harness
            .tree
            .handle_event_at(InputEvent::Key(event), harness.now());
    }
    harness.frame();
    assert_eq!(harness.tree.scroll_offset(inner), Point::ZERO);
    assert_eq!(harness.tree.scroll_offset(outer), Point::ZERO);
}

#[test]
fn non_modal_overlay_does_not_lock_list_scroll() {
    let row_presses = Rc::new(Cell::new(0_u32));
    let pop_presses = Rc::new(Cell::new(0_u32));
    let row = button("row", &row_presses);
    let root = div()
        .test_id("root")
        .class(class("w-[640px] h-[480px]"))
        .child(
            div()
                .test_id("list")
                .class(class("w-[200px] h-[100px] overflow-y-auto"))
                .child(row)
                .child(
                    div()
                        .test_id("list-content")
                        .class(class("w-[200px] h-[400px]")),
                ),
        )
        .child(
            Portal::new()
                .anchor(Rect::new(400.0, 100.0, 20.0, 20.0))
                .test_id("pop")
                .class(class("w-[120px] h-[60px]"))
                .auto_focus(false)
                .restore_focus(false)
                .trap_focus(false)
                .dismiss_on_outside_pointer(false)
                .dismiss_on_focus_outside(false)
                .child(button("pop-btn", &pop_presses)),
        );
    let mut harness = TreeHarness::new(root);
    let list = harness.find("list").expect("list");
    let row_id = harness.find("row").expect("row");
    harness.click(row_id);
    assert_eq!(harness.focused(), Some(row_id));
    harness.key(NamedKey::ArrowDown);
    assert_eq!(
        harness.tree.scroll_offset(list),
        Point::new(0.0, 40.0),
        "non-modal overlay keeps list keyboard scrolling enabled"
    );
    let list_point = harness.tree.node(list).unwrap().bounds().center();
    harness.dispatch(InputEvent::Scroll(ScrollEvent::new(
        list_point,
        Point::new(0.0, 50.0),
    )));
    assert_eq!(
        harness.tree.scroll_offset(list),
        Point::new(0.0, 90.0),
        "non-modal overlay keeps list wheel scrolling enabled"
    );
}
