//! Drag-region hit testing and window state without a window.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rui::events::{Event, InputEvent, MouseButton, PointerEvent, PointerPhase};
use rui::layout::TaffyLayoutEngine;
use rui::overlay::Portal;
use rui::style::{Theme, parse_class};
use rui::text_backend::ParleyTextSystem;
use rui::traits::WindowCommand;
use rui::window_drag::DRAG_REGION_ATTRIBUTE;
use rui::{AccessRole, FrameServices, NodeRef, Point, Size, UiTree, View, div, text};

fn class(source: &str) -> rui::Class {
    parse_class(source, &Theme::default())
        .unwrap_or_else(|diagnostics| panic!("parse failed for `{source}`: {diagnostics:?}"))
}

fn frame(tree: &mut UiTree, layout: &mut TaffyLayoutEngine, text: &mut ParleyTextSystem) {
    let mut services = FrameServices::new(layout, text);
    tree.frame(&mut services, Size::new(320.0, 200.0), 1.0, Instant::now());
}

fn pointer(tree: &mut UiTree, phase: PointerPhase, point: Point, now: Instant) {
    tree.handle_event_at(InputEvent::Pointer(PointerEvent::new(phase, point)), now);
}

fn click(tree: &mut UiTree, point: Point, now: Instant) {
    pointer(tree, PointerPhase::Down, point, now);
    pointer(tree, PointerPhase::Up, point, now);
}

struct Fixture {
    tree: UiTree,
    button: NodeRef,
    selectable: NodeRef,
}

fn fixture(clicked: Rc<Cell<u32>>) -> Fixture {
    let button = NodeRef::new();
    let selectable = NodeRef::new();
    let mut tree = UiTree::new();
    tree.mount_view(
        div().class(class("relative w-[320px] h-[200px]")).child(
            div()
                .class(class("absolute left-0 top-0 w-[320px] h-[40px]"))
                .attr(DRAG_REGION_ATTRIBUTE, true)
                .child(
                    div()
                        .class(class("absolute left-[80px] top-[8px] w-[40px] h-[24px]"))
                        .role(AccessRole::Button)
                        .node_ref(button.clone())
                        .on(Event::Click, move |_cx| clicked.set(clicked.get() + 1)),
                )
                .child(
                    div()
                        .class(class(
                            "absolute left-[160px] top-[8px] w-[100px] h-[24px] select-text",
                        ))
                        .node_ref(selectable.clone())
                        .child(text("Selectable")),
                ),
        ),
    );
    let mut layout = TaffyLayoutEngine::new();
    let mut text = ParleyTextSystem::without_system_fonts();
    frame(&mut tree, &mut layout, &mut text);
    Fixture {
        tree,
        button,
        selectable,
    }
}

#[test]
fn drag_region_starts_window_drag_on_single_click_and_requests_double_click_action() {
    let mut fixture = fixture(Rc::new(Cell::new(0)));
    let start = Instant::now();
    let in_region = Point::new(40.0, 20.0);

    click(&mut fixture.tree, in_region, start);
    assert_eq!(
        fixture.tree.take_window_commands(),
        vec![WindowCommand::StartDrag]
    );

    // A second press within the double-click window requests the platform
    // title bar action instead of another drag.
    pointer(
        &mut fixture.tree,
        PointerPhase::Down,
        in_region,
        start + Duration::from_millis(100),
    );
    assert_eq!(
        fixture.tree.take_window_commands(),
        vec![WindowCommand::TitleBarDoubleClick]
    );
    pointer(
        &mut fixture.tree,
        PointerPhase::Up,
        in_region,
        start + Duration::from_millis(100),
    );
    assert!(fixture.tree.take_window_commands().is_empty());

    // After the click window elapsed, a fresh click starts a drag again.
    click(&mut fixture.tree, in_region, start + Duration::from_secs(1));
    assert_eq!(
        fixture.tree.take_window_commands(),
        vec![WindowCommand::StartDrag]
    );
}

#[test]
fn interactive_children_of_a_drag_region_keep_their_own_clicks_and_drags() {
    let clicks = Rc::new(Cell::new(0));
    let mut fixture = fixture(Rc::clone(&clicks));
    let start = Instant::now();
    let button_id = fixture.button.id().expect("button bound");
    let button_bounds = fixture.tree.node(button_id).expect("button node").bounds();
    let button_point = button_bounds.center();

    click(&mut fixture.tree, button_point, start);
    click(
        &mut fixture.tree,
        button_point,
        start + Duration::from_millis(100),
    );
    assert_eq!(clicks.get(), 2, "the button receives both clicks");
    assert!(
        fixture.tree.take_window_commands().is_empty(),
        "the button never starts a window drag or title bar action"
    );

    // Pressing and moving from the button is not a window drag either.
    pointer(
        &mut fixture.tree,
        PointerPhase::Down,
        button_point,
        start + Duration::from_secs(1),
    );
    pointer(
        &mut fixture.tree,
        PointerPhase::Move,
        Point::new(button_point.x + 16.0, button_point.y + 4.0),
        start + Duration::from_secs(1),
    );
    pointer(
        &mut fixture.tree,
        PointerPhase::Up,
        Point::new(button_point.x + 16.0, button_point.y + 4.0),
        start + Duration::from_secs(1),
    );
    assert!(fixture.tree.take_window_commands().is_empty());

    let selectable_id = fixture.selectable.id().expect("selectable bound");
    let selectable_bounds = fixture
        .tree
        .node(selectable_id)
        .expect("selectable node")
        .bounds();
    let selectable_point = selectable_bounds.center();
    pointer(
        &mut fixture.tree,
        PointerPhase::Down,
        selectable_point,
        start + Duration::from_secs(2),
    );
    pointer(
        &mut fixture.tree,
        PointerPhase::Move,
        Point::new(selectable_point.x + 20.0, selectable_point.y),
        start + Duration::from_secs(2),
    );
    pointer(
        &mut fixture.tree,
        PointerPhase::Up,
        Point::new(selectable_point.x + 20.0, selectable_point.y),
        start + Duration::from_secs(2),
    );
    assert!(
        fixture.tree.take_window_commands().is_empty(),
        "selectable text keeps its drag for text selection"
    );
}

#[test]
fn maximized_state_is_readable_and_reactive() {
    let mut tree = UiTree::new();
    let maximized = tree.window_maximized();
    assert!(!maximized.get());
    tree.set_window_maximized(true);
    assert!(maximized.get());
    assert!(tree.handle().window_maximized().get());
    tree.set_window_maximized(false);
    assert!(!maximized.get());
}

#[test]
fn drag_region_press_does_not_swallow_the_next_button_click() {
    let clicks = Rc::new(Cell::new(0));
    let mut fixture = fixture(Rc::clone(&clicks));
    let start = Instant::now();
    let in_region = Point::new(40.0, 20.0);
    let button_id = fixture.button.id().expect("button bound");
    let button_point = fixture
        .tree
        .node(button_id)
        .expect("button node")
        .bounds()
        .center();

    // The OS swallows the Up after StartDrag, so no Up arrives here.
    pointer(&mut fixture.tree, PointerPhase::Down, in_region, start);
    assert_eq!(
        fixture.tree.take_window_commands(),
        vec![WindowCommand::StartDrag]
    );

    click(
        &mut fixture.tree,
        button_point,
        start + Duration::from_millis(50),
    );
    assert_eq!(clicks.get(), 1, "the next button click still arrives");
}

#[test]
fn another_mouse_button_up_does_not_consume_the_drag_region_press() {
    let releases = Rc::new(Cell::new(0));
    let mut tree = UiTree::new();
    let counter = Rc::clone(&releases);
    tree.mount_view(
        div()
            .class(class("w-[200px] h-[40px]"))
            .attr(DRAG_REGION_ATTRIBUTE, true)
            .on(Event::Release, move |_cx| counter.set(counter.get() + 1)),
    );
    let mut layout = TaffyLayoutEngine::new();
    let mut text_system = ParleyTextSystem::without_system_fonts();
    frame(&mut tree, &mut layout, &mut text_system);
    let point = Point::new(40.0, 20.0);
    let start = Instant::now();
    pointer(&mut tree, PointerPhase::Down, point, start);
    assert_eq!(tree.take_window_commands(), vec![WindowCommand::StartDrag]);

    let mut right = PointerEvent::new(PointerPhase::Up, point);
    right.button = Some(MouseButton::Right);
    tree.handle_event_at(InputEvent::Pointer(right), start);
    assert_eq!(releases.get(), 0);
    pointer(&mut tree, PointerPhase::Up, point, start);
    assert_eq!(
        releases.get(),
        0,
        "the primary Up is still consumed by the drag region press"
    );
}

#[test]
fn overlay_content_from_a_region_trigger_does_not_start_a_window_drag() {
    let mut tree = UiTree::new();
    let panel = NodeRef::new();
    tree.mount_view(
        div().class(class("relative w-[320px] h-[200px]")).child(
            div()
                .class(class("absolute left-0 top-0 w-[320px] h-[40px]"))
                .attr(DRAG_REGION_ATTRIBUTE, true)
                .child(
                    Portal::new()
                        .class(class("fixed left-[200px] top-[100px] w-[80px] h-[60px]"))
                        .child(
                            div()
                                .class(class("w-[80px] h-[60px]"))
                                .node_ref(panel.clone()),
                        ),
                ),
        ),
    );
    let mut layout = TaffyLayoutEngine::new();
    let mut text_system = ParleyTextSystem::without_system_fonts();
    frame(&mut tree, &mut layout, &mut text_system);
    let panel_id = panel.id().expect("panel bound");
    let bounds = tree.node(panel_id).expect("panel node").bounds();
    let point = bounds.center();
    assert!(
        tree.hit_test(point).is_some(),
        "the overlay panel is hittable"
    );
    pointer(&mut tree, PointerPhase::Down, point, Instant::now());
    assert!(
        tree.take_window_commands().is_empty(),
        "overlay content is physically under the overlay root, not the title bar"
    );
}

fn region_with_child(child: impl View) -> Fixture {
    let mut tree = UiTree::new();
    tree.mount_view(
        div().class(class("relative w-[200px] h-[80px]")).child(
            div()
                .class(class("absolute left-0 top-0 w-[200px] h-[40px]"))
                .attr(DRAG_REGION_ATTRIBUTE, true)
                .child(
                    div()
                        .class(class("absolute left-[20px] top-[8px] w-[100px] h-[24px]"))
                        .child(child),
                ),
        ),
    );
    let mut layout = TaffyLayoutEngine::new();
    let mut text_system = ParleyTextSystem::without_system_fonts();
    frame(&mut tree, &mut layout, &mut text_system);
    Fixture {
        tree,
        button: NodeRef::new(),
        selectable: NodeRef::new(),
    }
}

#[test]
fn drag_region_descendants_with_pointer_handlers_keep_their_drags() {
    for event in [
        Event::Press,
        Event::Release,
        Event::Click,
        Event::DoubleClick,
        Event::TripleClick,
        Event::DragStart,
        Event::Drag,
        Event::DragEnd,
    ] {
        let mut fixture =
            region_with_child(div().class(class("w-full h-full")).on(event, |_cx| {}));
        pointer(
            &mut fixture.tree,
            PointerPhase::Down,
            Point::new(40.0, 20.0),
            Instant::now(),
        );
        assert!(
            fixture.tree.take_window_commands().is_empty(),
            "handler {event:?} must keep its clicks and drags"
        );
    }
}

#[test]
fn drag_region_roles_and_handlers_on_the_region_itself() {
    for role in [
        AccessRole::TreeItem,
        AccessRole::Splitter,
        AccessRole::Separator,
    ] {
        let mut fixture = region_with_child(div().class(class("w-full h-full")).role(role));
        pointer(
            &mut fixture.tree,
            PointerPhase::Down,
            Point::new(40.0, 20.0),
            Instant::now(),
        );
        assert!(
            fixture.tree.take_window_commands().is_empty(),
            "role {role:?} must keep its clicks and drags"
        );
    }

    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(class("w-[200px] h-[40px]"))
            .attr(DRAG_REGION_ATTRIBUTE, true)
            .on(Event::Press, |_cx| {}),
    );
    let mut layout = TaffyLayoutEngine::new();
    let mut text_system = ParleyTextSystem::without_system_fonts();
    frame(&mut tree, &mut layout, &mut text_system);
    pointer(
        &mut tree,
        PointerPhase::Down,
        Point::new(40.0, 20.0),
        Instant::now(),
    );
    assert_eq!(
        tree.take_window_commands(),
        vec![WindowCommand::StartDrag],
        "handlers on the region itself do not disable dragging"
    );
}
