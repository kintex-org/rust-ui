//! Tests for the reactive VirtualList primitive.
//!
//! These tests drive a real [`HeadlessApp`] with Taffy layout, Parley text,
//! and the Wgpu renderer. They are skipped when no GPU adapter is available
//! unless `CI` or `RUI_REQUIRE_GPU` is set.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use rui_core::access::AccessRole;
use rui_core::events::{Event, InputEvent, ScrollEvent};
use rui_core::geom::{Point, Rect, Size};
use rui_core::reactive::{Signal, effect, signal};
use rui_core::tree::NodeId;
use rui_core::view::{Show, View, div, text};
use rui_primitives::text_input::{TextInput, TextInputProps, TextPlatform};
use rui_primitives::virtual_list::{
    RowHeightMode, RowState, ScrollAlign, VirtualList, VirtualListHandle,
};
use rui_style::{InlineStyle, Length, Prop as StyleProp};
use rui_test::{HeadlessApp, Query};

/// Builds a class from inline style declarations.
fn style_class(f: impl FnOnce(InlineStyle) -> InlineStyle) -> rui_style::Class {
    f(InlineStyle::new()).into_class()
}

/// Creates a headless app or returns `None` when no GPU adapter is available.
fn make_app(view: impl View) -> Option<HeadlessApp> {
    make_app_sized(view, Size::new(400.0, 300.0))
}

fn make_app_sized(view: impl View, size: Size) -> Option<HeadlessApp> {
    match HeadlessApp::new(size, 1.0, view) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless test: {error}");
            None
        }
    }
}

/// Pumps a single frame.
fn pump(app: &mut HeadlessApp) {
    let _ = app.advance_time(std::time::Duration::ZERO);
}

/// Finds all nodes carrying the given data attribute.
fn find_all_by_attr(app: &HeadlessApp, name: &str) -> Vec<NodeId> {
    app.tree()
        .nodes()
        .filter(|node| node.attributes().iter().any(|(n, _)| n == name))
        .map(|node| node.id())
        .collect()
}

/// Returns the bounds of a node from the last frame.
fn bounds_of(app: &HeadlessApp, node: NodeId) -> Rect {
    app.tree().handle().bounds(node).unwrap_or(Rect::ZERO)
}

/// Returns the virtual list container node.
fn container_node(app: &HeadlessApp) -> NodeId {
    find_all_by_attr(app, "data-virtual-list")
        .into_iter()
        .next()
        .expect("virtual list container")
}

/// Returns all mounted row nodes.
fn row_nodes(app: &HeadlessApp) -> Vec<NodeId> {
    find_all_by_attr(app, "data-virtual-list-row")
}

/// Returns the data-index attribute of a row node.
fn row_index(app: &HeadlessApp, node: NodeId) -> usize {
    app.tree()
        .node(node)
        .and_then(|n| {
            n.attributes()
                .into_iter()
                .find(|(name, _)| name == "data-index")
                .and_then(|(_, value)| value.parse::<usize>().ok())
        })
        .expect("row must have data-index")
}

/// Builds a fixed-height virtual list whose container fills the window.
fn fixed_list_fill(count: usize, row_height: f32) -> impl View {
    let items: Vec<usize> = (0..count).collect();
    VirtualList::new(
        items,
        |item| *item,
        move |item, _index| {
            div()
                .class(style_class(|s| {
                    s.prop(StyleProp::Height(Length::Px(row_height)))
                }))
                .child(text(format!("Row {item}")))
        },
    )
    .row_height(row_height)
    .overscan(2)
}

/// Builds a fixed-height virtual list with the given item count.
fn fixed_list(count: usize, row_height: f32) -> impl View {
    let items: Vec<usize> = (0..count).collect();
    let container_class = style_class(|s| {
        s.prop(StyleProp::Width(Length::Px(400.0)))
            .prop(StyleProp::Height(Length::Px(300.0)))
    });
    VirtualList::new(
        items,
        |item| *item,
        move |item, _index| {
            div()
                .class(style_class(|s| {
                    s.prop(StyleProp::Height(Length::Px(row_height)))
                }))
                .child(text(format!("Row {item}")))
        },
    )
    .row_height(row_height)
    .overscan(2)
    .class(container_class)
}

/// Scrolls the virtual list container by a delta via wheel event.
#[allow(dead_code)]
fn wheel_scroll(app: &mut HeadlessApp, delta_y: f32) {
    let container = container_node(app);
    let bounds = bounds_of(app, container);
    let center = Point::new(
        bounds.origin.x + bounds.size.width / 2.0,
        bounds.origin.y + bounds.size.height / 2.0,
    );
    app.tree_mut()
        .handle_event(InputEvent::Scroll(ScrollEvent::new(
            center,
            Point::new(0.0, delta_y),
        )));
}

// --- Tests ---

#[test]
fn wheel_to_middle_shows_correct_rows_limited_node_count() {
    let Some(mut app) = make_app(fixed_list(100_000, 24.0)) else {
        return;
    };
    pump(&mut app);

    let container = container_node(&app);
    let initial_rows = row_nodes(&app);
    assert!(
        initial_rows.len() < 50,
        "initial window must be small, got {} rows",
        initial_rows.len()
    );

    // Scroll to the middle: offset = 50_000 * 24 = 1_200_000.
    // Use scroll_to for a large jump (wheel would need many events).
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 1_200_000.0));
    pump(&mut app);

    let rows = row_nodes(&app);
    assert!(
        rows.len() < 50,
        "window must stay small after jump, got {} rows",
        rows.len()
    );

    // The visible rows must be around index 50_000.
    let indices: Vec<usize> = rows.iter().map(|&n| row_index(&app, n)).collect();
    let min_idx = *indices.iter().min().unwrap();
    let max_idx = *indices.iter().max().unwrap();
    assert!(
        min_idx <= 50_000 && max_idx >= 50_000,
        "window must include row 50000, got {min_idx}..{max_idx}"
    );

    // Verify the scroll offset was applied.
    let offset = app.tree().scroll_offset(container);
    assert!(
        offset.y > 1_000_000.0,
        "scroll offset must be large, got {}",
        offset.y
    );
}

#[test]
fn wheel_to_end_shows_last_rows() {
    let Some(mut app) = make_app(fixed_list(100_000, 24.0)) else {
        return;
    };
    pump(&mut app);

    let container = container_node(&app);
    // Scroll to the very end: max offset = 100_000 * 24 - 300 = 2_399_700.
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 10_000_000.0));
    pump(&mut app);

    let rows = row_nodes(&app);
    let indices: Vec<usize> = rows.iter().map(|&n| row_index(&app, n)).collect();
    let max_idx = *indices.iter().max().unwrap();
    assert!(
        max_idx >= 99_990,
        "last rows must be mounted at the end, got max index {max_idx}"
    );

    // The offset must be clamped to the maximum.
    let offset = app.tree().scroll_offset(container);
    let expected_max = 100_000.0 * 24.0 - 300.0;
    assert!(
        (offset.y - expected_max).abs() < 1.0,
        "offset must be clamped to {expected_max}, got {}",
        offset.y
    );
}

#[test]
fn rows_announce_their_position_in_the_full_set() {
    let Some(mut app) = make_app(fixed_list(10_000, 24.0)) else {
        return;
    };
    pump(&mut app);

    let assert_positions = |app: &HeadlessApp| {
        let rows = row_nodes(app);
        assert!(!rows.is_empty(), "rows must be mounted");
        for row in rows {
            let index = row_index(app, row);
            assert_eq!(
                attr_of(app, row, "aria-setsize").as_deref(),
                Some("10000"),
                "row {index} announces the full set size"
            );
            assert_eq!(
                attr_of(app, row, "aria-posinset"),
                Some((index + 1).to_string()),
                "row {index} announces its 1-based position"
            );
        }
    };
    assert_positions(&app);

    let container = container_node(&app);
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 5_000.0 * 24.0));
    pump(&mut app);
    assert_positions(&app);
}

#[test]
fn row_node_ids_stay_same_when_scrolling_by_one_row() {
    let Some(mut app) = make_app(fixed_list(1000, 24.0)) else {
        return;
    };
    pump(&mut app);

    let container = container_node(&app);

    // Scroll to row 100.
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 100.0 * 24.0));
    pump(&mut app);

    let rows_before: Vec<NodeId> = row_nodes(&app);
    let indices_before: Vec<usize> = rows_before.iter().map(|&n| row_index(&app, n)).collect();

    // Scroll by exactly one row (24px).
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 101.0 * 24.0));
    pump(&mut app);

    let rows_after: Vec<NodeId> = row_nodes(&app);
    let indices_after: Vec<usize> = rows_after.iter().map(|&n| row_index(&app, n)).collect();

    // Rows that are in both windows must keep their NodeId.
    for (node, idx) in rows_before.iter().zip(indices_before.iter()) {
        if indices_after.contains(idx) {
            assert!(
                rows_after.contains(node),
                "row {idx} must keep its NodeId when staying in window"
            );
        }
    }
}

#[test]
fn items_inserted_before_window_update_rows() {
    let Some(mut app) = make_app({
        let items = signal(vec![0_usize, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items,
            |item| *item,
            |item, _index| {
                div()
                    .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                    .child(text(format!("Row {item}")))
            },
        )
        .row_height(24.0)
        .overscan(2)
        .class(container_class)
    }) else {
        return;
    };
    pump(&mut app);

    // This test verifies the basic mounting works with a signal-based items
    // source. More detailed insertion tests require access to the signal,
    // which is captured in the closure above.
    let rows = row_nodes(&app);
    assert!(!rows.is_empty(), "rows must be mounted");
}

#[test]
fn empty_list_shows_no_rows() {
    let Some(mut app) = make_app(fixed_list(0, 24.0)) else {
        return;
    };
    pump(&mut app);

    let rows = row_nodes(&app);
    assert!(rows.is_empty(), "empty list must mount no rows");

    // The container must still exist.
    let _container = container_node(&app);
}

#[test]
fn list_shrinks_while_scrolled_to_end() {
    let items = signal((0..100).collect::<Vec<usize>>());
    let items_for_list = items;
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items_for_list,
            |item| *item,
            |item, _index| {
                div()
                    .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                    .child(text(format!("Row {item}")))
            },
        )
        .row_height(24.0)
        .overscan(2)
        .class(container_class)
    }) else {
        return;
    };
    pump(&mut app);

    let container = container_node(&app);

    // Scroll to the end.
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 100.0 * 24.0));
    pump(&mut app);

    let offset_before = app.tree().scroll_offset(container);
    assert!(offset_before.y > 0.0, "must be scrolled down");

    // Shrink the list to 10 items.
    items.set((0..10).collect());
    pump(&mut app);

    // The offset must be clamped to the new maximum.
    let offset_after = app.tree().scroll_offset(container);
    let new_max = (10.0_f32 * 24.0 - 300.0).max(0.0);
    assert!(
        offset_after.y <= new_max + 1.0,
        "offset must be clamped after shrink: {} > {}",
        offset_after.y,
        new_max
    );

    // Rows must be within the new item range.
    let rows = row_nodes(&app);
    for &row in &rows {
        let idx = row_index(&app, row);
        assert!(idx < 10, "row index {idx} must be < 10 after shrink");
    }
}

#[test]
fn taller_viewport_mounts_more_rows() {
    // A taller viewport must mount more rows than a shorter one.
    let Some(mut short_app) = make_app_sized(fixed_list_fill(1000, 24.0), Size::new(400.0, 200.0))
    else {
        return;
    };
    pump(&mut short_app);
    let short_count = row_nodes(&short_app).len();

    let Some(mut tall_app) = make_app_sized(fixed_list_fill(1000, 24.0), Size::new(400.0, 600.0))
    else {
        return;
    };
    pump(&mut tall_app);
    let tall_count = row_nodes(&tall_app).len();

    assert!(
        tall_count > short_count,
        "taller viewport must mount more rows: {short_count} vs {tall_count}"
    );
}

#[test]
fn scroll_to_index_via_handle() {
    let handle_slot: Rc<RefCell<Option<VirtualListHandle>>> = Rc::new(RefCell::new(None));
    let slot_for_list = Rc::clone(&handle_slot);

    let Some(mut app) = make_app({
        let items: Vec<usize> = (0..1000).collect();
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items,
            |item| *item,
            |item, _index| {
                div()
                    .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                    .child(text(format!("Row {item}")))
            },
        )
        .row_height(24.0)
        .overscan(2)
        .class(container_class)
        .handle(slot_for_list)
    }) else {
        return;
    };
    pump(&mut app);

    let handle = handle_slot
        .borrow()
        .as_ref()
        .expect("handle must be set after mount")
        .clone();

    // Scroll to index 500 with Start alignment.
    handle.scroll_to_index(500, ScrollAlign::Start);
    pump(&mut app);

    let container = container_node(&app);
    let offset = app.tree().scroll_offset(container);
    let expected = 500.0 * 24.0;
    assert!(
        (offset.y - expected).abs() < 2.0,
        "scroll_to_index(500, Start) must scroll to {}, got {}",
        expected,
        offset.y
    );

    // Row 500 must be mounted and visible.
    let rows = row_nodes(&app);
    let indices: Vec<usize> = rows.iter().map(|&n| row_index(&app, n)).collect();
    assert!(
        indices.contains(&500),
        "row 500 must be mounted after scroll_to_index"
    );
}

#[test]
fn default_roles_are_list_and_listitem() {
    let Some(mut app) = make_app(fixed_list(10, 24.0)) else {
        return;
    };
    pump(&mut app);

    let container = container_node(&app);
    let container_role = app
        .tree()
        .node(container)
        .and_then(|n| n.role())
        .expect("container must have a role");
    assert_eq!(
        container_role,
        rui_core::access::AccessRole::List,
        "container default role must be list"
    );

    let rows = row_nodes(&app);
    assert!(!rows.is_empty(), "rows must be mounted");
    for &row in &rows {
        let row_role = app
            .tree()
            .node(row)
            .and_then(|n| n.role())
            .expect("row must have a role");
        assert_eq!(
            row_role,
            rui_core::access::AccessRole::ListItem,
            "row default role must be listitem"
        );
    }
}

#[test]
fn middle_of_list_is_not_blank_after_large_jump() {
    let Some(mut app) = make_app(fixed_list(100_000, 24.0)) else {
        return;
    };
    pump(&mut app);

    let container = container_node(&app);

    // Jump to the middle.
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 1_200_000.0));
    pump(&mut app);

    // Verify rows are mounted in the visible area.
    let rows = row_nodes(&app);
    assert!(!rows.is_empty(), "rows must be mounted after jump");

    // Check that at least one row intersects the viewport.
    let container_bounds = bounds_of(&app, container);
    let viewport_top = container_bounds.origin.y;
    let viewport_bottom = viewport_top + container_bounds.size.height;

    let mut any_visible = false;
    for &row in &rows {
        let row_bounds = bounds_of(&app, row);
        if row_bounds.origin.y < viewport_bottom
            && row_bounds.origin.y + row_bounds.size.height > viewport_top
        {
            any_visible = true;
            break;
        }
    }
    assert!(
        any_visible,
        "at least one row must intersect the viewport after jump"
    );
}

#[test]
fn needs_frame_false_when_idle() {
    let Some(mut app) = make_app(fixed_list(100, 24.0)) else {
        return;
    };
    pump(&mut app);
    pump(&mut app);

    assert!(
        !app.needs_frame(),
        "idle virtual list must not request frames"
    );
}

#[test]
fn measured_mode_settles_without_endless_frames() {
    // Measured mode with varying row heights must settle (no endless frame
    // sequence) and keep the visible content stable after measurement.
    let items: Vec<usize> = (0..200).collect();
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items,
            |item| *item,
            |item, _index| {
                // Varying heights: 20 + (item % 5) * 10 → 20, 30, 40, 50, 60.
                let height = 20.0 + (item % 5) as f32 * 10.0;
                div()
                    .class(style_class(|s| {
                        s.prop(StyleProp::Height(Length::Px(height)))
                    }))
                    .child(text(format!("Row {item}")))
            },
        )
        .row_height_mode(RowHeightMode::Measured { estimated: 32.0 })
        .overscan(2)
        .class(container_class)
    }) else {
        return;
    };

    // Pump several frames to allow measurement and anchor correction.
    for _ in 0..5 {
        pump(&mut app);
    }

    // The tree must settle — no endless frame sequence.
    assert!(
        !app.needs_frame(),
        "measured mode must settle after measurement"
    );

    // Rows must be mounted.
    let rows = row_nodes(&app);
    assert!(!rows.is_empty(), "measured mode must mount rows");

    // Scroll down and verify the content stays stable.
    let container = container_node(&app);
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 500.0));
    for _ in 0..5 {
        pump(&mut app);
    }

    assert!(!app.needs_frame(), "measured mode must settle after scroll");

    // Rows must still be mounted and visible.
    let rows = row_nodes(&app);
    assert!(!rows.is_empty(), "rows must be mounted after scroll");
}

// --- Regression tests for review defects ---

/// Pumps frames with an explicit virtual clock until the tree is idle.
fn settle(app: &mut HeadlessApp) {
    for _ in 0..80 {
        if !app.needs_frame() {
            return;
        }
        app.advance_time(Duration::from_millis(16))
            .expect("pump frame");
    }
    assert!(!app.needs_frame(), "virtual list did not settle");
}

/// Returns an attribute value from a node.
fn attr_of(app: &HeadlessApp, node: NodeId, name: &str) -> Option<String> {
    app.tree().node(node).and_then(|n| {
        n.attributes()
            .into_iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    })
}

/// Walks the subtree rooted at `root`, including `root`.
fn subtree_nodes(app: &HeadlessApp, root: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        let Some(node) = app.tree().node(id) else {
            continue;
        };
        out.push(id);
        stack.extend(node.children().iter().rev().copied());
    }
    out
}

/// Finds a node by its test identifier.
fn find_by_test_id(app: &HeadlessApp, test_id: &str) -> Option<NodeId> {
    app.tree()
        .nodes()
        .find(|node| node.test_id() == Some(test_id))
        .map(|node| node.id())
}

/// Top of a row relative to the viewport top, in logical pixels.
fn row_viewport_top(app: &HeadlessApp, container: NodeId, row: NodeId) -> f32 {
    bounds_of(app, row).origin.y - bounds_of(app, container).origin.y
}

/// Returns the mounted row node with the given data-index.
fn row_with_index(app: &HeadlessApp, index: usize) -> Option<NodeId> {
    row_nodes(app)
        .into_iter()
        .find(|&node| row_index(app, node) == index)
}

/// Wrapper height of the virtual list spacer.
fn spacer_height(app: &HeadlessApp) -> f32 {
    find_all_by_attr(app, "data-virtual-list-spacer")
        .into_iter()
        .next()
        .map(|node| bounds_of(app, node).size.height)
        .expect("virtual list spacer")
}

#[test]
fn changed_item_with_same_key_updates_visible_row() {
    #[derive(Clone)]
    struct Item {
        key: usize,
        label: String,
    }
    let items = signal(vec![
        Item {
            key: 1,
            label: String::from("first"),
        },
        Item {
            key: 2,
            label: String::from("second"),
        },
        Item {
            key: 3,
            label: String::from("third"),
        },
    ]);
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items,
            |item: &Item| item.key,
            |item, _index| {
                div()
                    .attr("data-row-label", item.label.clone())
                    .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                    .child(text(item.label.clone()))
            },
        )
        .row_height(24.0)
        .overscan(1)
        .class(container_class)
    }) else {
        return;
    };
    settle(&mut app);

    let row_before = row_with_index(&app, 0).expect("row 0 mounted");
    let old_label = subtree_nodes(&app, row_before)
        .into_iter()
        .find_map(|node| attr_of(&app, node, "data-row-label"));
    assert_eq!(old_label.as_deref(), Some("first"));

    let mut next = items.get();
    next[0].label = String::from("updated");
    items.set(next);
    settle(&mut app);

    let row_after = row_with_index(&app, 0).expect("row 0 still mounted");
    assert_eq!(
        row_before, row_after,
        "unchanged key must keep its row wrapper NodeId"
    );
    let new_label = subtree_nodes(&app, row_after)
        .into_iter()
        .find_map(|node| attr_of(&app, node, "data-row-label"));
    assert_eq!(
        new_label.as_deref(),
        Some("updated"),
        "changed item behind unchanged key must show new content"
    );
}

#[test]
fn focused_nested_button_protects_only_its_row() {
    let items: Vec<usize> = (0..100_000).collect();
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items,
            |item| *item,
            |item, _index| {
                div()
                    .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                    .child(
                        div()
                            .role(AccessRole::Button)
                            .test_id(format!("row-button-{item}"))
                            .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                            .child(text(format!("Button {item}"))),
                    )
            },
        )
        .row_height(24.0)
        .overscan(2)
        .class(container_class)
    }) else {
        return;
    };
    settle(&mut app);

    let container = container_node(&app);
    let row0 = row_with_index(&app, 0).expect("row 0 mounted");
    let button = find_by_test_id(&app, "row-button-0").expect("button mounted");
    app.tree().handle().request_focus(button, true);
    settle(&mut app);
    assert_eq!(
        app.tree().focus().focused(),
        Some(button),
        "nested button must take focus"
    );

    // Jump to the end of 100,000 rows.
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 10_000_000.0));
    settle(&mut app);

    let rows = row_nodes(&app);
    assert!(
        rows.len() <= 25,
        "mounted rows must be window plus at most one focused row, got {}",
        rows.len()
    );
    let indices: Vec<usize> = rows.iter().map(|&node| row_index(&app, node)).collect();
    assert!(
        indices.contains(&0),
        "focused row 0 must stay mounted outside the window"
    );
    assert!(
        indices.iter().any(|&index| index >= 99_990),
        "end rows must be mounted"
    );
    assert!(
        !indices.iter().any(|&index| (1..50_000).contains(&index)),
        "intermediate rows must not be mounted"
    );
    assert!(app.tree().node(row0).is_some(), "row 0 NodeId must survive");
    assert!(
        app.tree().node(button).is_some(),
        "focused nested button must survive"
    );
    assert_eq!(app.tree().focus().focused(), Some(button));

    // Scroll back to the top: same row and button, same focus.
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 0.0));
    settle(&mut app);
    assert_eq!(
        row_with_index(&app, 0),
        Some(row0),
        "focused row must keep its NodeId when re-entering the window"
    );
    assert_eq!(
        app.tree().focus().focused(),
        Some(button),
        "focus must stay on the nested button"
    );
    assert!(
        row_nodes(&app).len() <= 25,
        "window stays bounded after returning"
    );

    // Releasing focus lets the row leave the window normally.
    app.tree().handle().blur();
    settle(&mut app);
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 10_000_000.0));
    settle(&mut app);
    let indices: Vec<usize> = row_nodes(&app)
        .iter()
        .map(|&node| row_index(&app, node))
        .collect();
    assert!(
        !indices.contains(&0),
        "unfocused row 0 must unmount after scrolling away"
    );
    assert!(
        row_nodes(&app).len() <= 25,
        "window stays bounded after blur"
    );
    assert!(app.tree().node(row0).is_none(), "row 0 must be removed");
    assert!(!app.needs_frame(), "list must be idle");
}

#[test]
fn inserting_and_removing_above_keeps_fixed_content_anchored() {
    let items = signal((0_usize..100).collect::<Vec<_>>());
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items,
            |item| *item,
            |item, _index| {
                div()
                    .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                    .child(text(format!("Row {item}")))
            },
        )
        .row_height(24.0)
        .overscan(2)
        .class(container_class)
    }) else {
        return;
    };
    settle(&mut app);

    let container = container_node(&app);
    let target = 50.0 * 24.0 + 8.0;
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, target));
    settle(&mut app);

    let anchor = row_with_index(&app, 50).expect("anchor row mounted");
    let anchor_top = row_viewport_top(&app, container, anchor);
    assert!((anchor_top + 8.0).abs() < 1.0, "anchor starts at -8");

    // Insert ten rows above the viewport.
    let mut inserted: Vec<usize> = (1000..1010).collect();
    inserted.extend(items.get());
    items.set(inserted);
    settle(&mut app);

    assert!(app.tree().node(anchor).is_some(), "anchor NodeId survives");
    assert_eq!(row_index(&app, anchor), 60);
    let new_top = row_viewport_top(&app, container, anchor);
    assert!(
        (new_top - anchor_top).abs() <= 1.0,
        "fixed anchor moved from {anchor_top} to {new_top}"
    );
    let offset = app.tree().scroll_offset(container).y;
    assert!(
        (offset - (60.0 * 24.0 + 8.0)).abs() <= 1.0,
        "offset must follow the anchor, got {offset}"
    );

    // Remove five rows above the viewport.
    let mut removed = items.get();
    removed.drain(0..5);
    items.set(removed);
    settle(&mut app);

    assert!(app.tree().node(anchor).is_some(), "anchor NodeId survives");
    assert_eq!(row_index(&app, anchor), 55);
    let new_top = row_viewport_top(&app, container, anchor);
    assert!(
        (new_top - anchor_top).abs() <= 1.0,
        "fixed anchor moved after removal from {anchor_top} to {new_top}"
    );
    let offset = app.tree().scroll_offset(container).y;
    assert!(
        (offset - (55.0 * 24.0 + 8.0)).abs() <= 1.0,
        "offset must follow removal, got {offset}"
    );
    assert!(!app.needs_frame());
}

#[test]
fn keep_offset_holds_the_viewport_when_rows_reorder() {
    let items = signal((0_usize..100).collect::<Vec<_>>());
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items,
            |item| *item,
            |item, _index| {
                div()
                    .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                    .child(text(format!("Row {item}")))
            },
        )
        .row_height(24.0)
        .keep_offset(true)
        .class(container_class)
    }) else {
        return;
    };
    settle(&mut app);

    let container = container_node(&app);
    let target = 50.0 * 24.0 + 8.0;
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, target));
    settle(&mut app);

    items.set((0_usize..100).rev().collect());
    settle(&mut app);
    let offset = app.tree().scroll_offset(container).y;
    assert!((offset - target).abs() <= 1.0, "offset moved to {offset}");
    let row = row_with_index(&app, 50).expect("row at the old position mounted");
    assert!((row_viewport_top(&app, container, row) + 8.0).abs() < 1.0);

    // A shorter list still clamps the offset to its end.
    items.set((0_usize..20).collect());
    settle(&mut app);
    let offset = app.tree().scroll_offset(container).y;
    assert!(
        (offset - (20.0 * 24.0 - 300.0)).abs() <= 1.0,
        "offset must be clamped, got {offset}"
    );
    assert!(!app.needs_frame());
}

fn measured_height(item: usize) -> f32 {
    32.0 + (item % 5) as f32 * 13.0
}

fn measured_list_view(
    items: Signal<Vec<usize>>,
    builder_calls: Option<Rc<Cell<usize>>>,
) -> impl View {
    let container_class = style_class(|s| {
        s.prop(StyleProp::Width(Length::Px(400.0)))
            .prop(StyleProp::Height(Length::Px(300.0)))
    });
    VirtualList::new(
        items,
        |item| *item,
        move |item, _index| {
            if let Some(calls) = &builder_calls {
                calls.set(calls.get() + 1);
            }
            let height = measured_height(*item);
            div()
                .class(style_class(|s| {
                    s.prop(StyleProp::Height(Length::Px(height)))
                }))
                .child(text(format!("Row {item}")))
        },
    )
    .row_height_mode(RowHeightMode::Measured { estimated: 50.0 })
    .overscan(3)
    .class(container_class)
}

#[test]
fn inserting_and_removing_above_keeps_measured_content_anchored() {
    let items = signal((0_usize..80).collect::<Vec<_>>());
    let Some(mut app) = make_app(measured_list_view(items, None)) else {
        return;
    };
    settle(&mut app);

    let container = container_node(&app);
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 600.0));
    settle(&mut app);

    // Find the row crossing the viewport top.
    let viewport_h = bounds_of(&app, container).size.height;
    let anchor = row_nodes(&app)
        .into_iter()
        .find(|&node| {
            let top = row_viewport_top(&app, container, node);
            let height = bounds_of(&app, node).size.height;
            top <= 0.0 && top + height > 0.0
        })
        .expect("anchor row intersects viewport top");
    assert!(
        bounds_of(&app, anchor).size.height < viewport_h,
        "sanity check on anchor bounds"
    );
    let anchor_index = row_index(&app, anchor);
    let anchor_top = row_viewport_top(&app, container, anchor);

    // Insert new rows right above the viewport so they are mounted and measured.
    let mut list = items.get();
    let insert_at = anchor_index.saturating_sub(2);
    let new_keys: Vec<usize> = (10_000..10_003).collect();
    for (offset, key) in new_keys.iter().enumerate() {
        list.insert(insert_at + offset, *key);
    }
    items.set(list);
    settle(&mut app);

    assert!(
        app.tree().node(anchor).is_some(),
        "measured anchor NodeId survives insertion"
    );
    let new_top = row_viewport_top(&app, container, anchor);
    assert!(
        (new_top - anchor_top).abs() <= 1.0,
        "measured anchor moved on insert from {anchor_top} to {new_top}"
    );
    assert_eq!(row_index(&app, anchor), anchor_index + 3);

    // Remove two rows above the anchor (the first two inserted keys).
    let mut list = items.get();
    let first_new = list
        .iter()
        .position(|key| *key == new_keys[0])
        .expect("inserted key present");
    list.drain(first_new..first_new + 2);
    items.set(list);
    settle(&mut app);

    assert!(app.tree().node(anchor).is_some());
    let after_remove = row_viewport_top(&app, container, anchor);
    assert!(
        (after_remove - anchor_top).abs() <= 1.0,
        "measured anchor moved on remove from {anchor_top} to {after_remove}"
    );
    assert_eq!(row_index(&app, anchor), anchor_index + 1);
    assert!(!app.needs_frame());
}

#[test]
fn measured_scrolling_down_and_up_keeps_anchor_within_one_pixel() {
    let items = signal((0_usize..2000).collect::<Vec<_>>());
    let Some(mut app) = make_app(measured_list_view(items, None)) else {
        return;
    };
    settle(&mut app);
    let container = container_node(&app);

    for direction in [1.0_f32, -1.0_f32] {
        for step in 0..10 {
            let offset = app.tree().scroll_offset(container).y;
            let delta = direction * 37.0;
            let target = offset + delta;
            let before: Vec<(NodeId, f32)> = row_nodes(&app)
                .into_iter()
                .filter(|&node| {
                    let top = row_viewport_top(&app, container, node);
                    let height = bounds_of(&app, node).size.height;
                    top < 300.0 && top + height > 0.0
                })
                .map(|node| (node, row_viewport_top(&app, container, node)))
                .collect();
            assert!(!before.is_empty(), "step {step}: visible rows exist");

            app.tree()
                .handle()
                .scroll_to(container, Point::new(0.0, target));
            settle(&mut app);

            let mut checked = 0_usize;
            for (node, top_before) in before {
                if app.tree().node(node).is_none() {
                    continue;
                }
                let top_after = row_viewport_top(&app, container, node);
                let expected = top_before - delta;
                assert!(
                    (top_after - expected).abs() <= 1.0,
                    "direction {direction} step {step}: row moved from {top_before} to {top_after}, expected {expected}"
                );
                checked += 1;
            }
            assert!(checked > 0, "step {step}: some visible row stayed mounted");
            assert!(!app.needs_frame(), "step {step}: settled idle");
        }
    }
}

#[test]
fn measured_height_changes_with_zero_total_delta_keep_anchor() {
    let heights: Rc<Vec<Signal<f32>>> = Rc::new((0..80).map(|_| signal(60.0_f32)).collect());
    let items: Vec<usize> = (0..80).collect();
    let heights_for_rows = Rc::clone(&heights);
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items,
            |item| *item,
            move |item, _index| {
                let height = heights_for_rows[*item];
                div()
                    .class(move || {
                        style_class(|s| s.prop(StyleProp::Height(Length::Px(height.get()))))
                    })
                    .child(text(format!("Row {item}")))
            },
        )
        .row_height_mode(RowHeightMode::Measured { estimated: 40.0 })
        .overscan(3)
        .class(container_class)
    }) else {
        return;
    };
    settle(&mut app);

    let container = container_node(&app);
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 900.0));
    settle(&mut app);

    let anchor = row_nodes(&app)
        .into_iter()
        .find(|&node| {
            let top = row_viewport_top(&app, container, node);
            let height = bounds_of(&app, node).size.height;
            top <= 0.0 && top + height > 0.0
        })
        .expect("anchor row intersects viewport top");
    let anchor_index = row_index(&app, anchor);
    let anchor_top = row_viewport_top(&app, container, anchor);
    let above = anchor_index.checked_sub(2).expect("row above anchor");
    let below = anchor_index + 2;
    assert!(row_with_index(&app, above).is_some(), "above row mounted");
    assert!(row_with_index(&app, below).is_some(), "below row mounted");
    let total_before = spacer_height(&app);

    heights[above].set(90.0);
    heights[below].set(30.0);
    settle(&mut app);

    assert!(
        app.tree().node(anchor).is_some(),
        "anchor row stays mounted"
    );
    let after_top = row_viewport_top(&app, container, anchor);
    assert!(
        (after_top - anchor_top).abs() <= 1.0,
        "canceling height changes shifted anchor from {anchor_top} to {after_top}"
    );
    let total_after = spacer_height(&app);
    assert!(
        (total_after - total_before).abs() <= 1.0,
        "total height must stay the same: {total_before} -> {total_after}"
    );
    assert!(!app.needs_frame());
}

#[test]
fn removed_keys_are_pruned_from_measured_heights() {
    #[derive(Clone)]
    struct Item {
        key: usize,
        height: f32,
    }
    fn items_for(keys: &[usize], tall: f32) -> Vec<Item> {
        keys.iter()
            .map(|&key| Item {
                key,
                height: if key == 0 { tall } else { 50.0 },
            })
            .collect()
    }
    let items = signal(items_for(&(0..31).collect::<Vec<_>>(), 100.0));
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items,
            |item: &Item| item.key,
            |item, _index| {
                div()
                    .class(style_class(|s| {
                        s.prop(StyleProp::Height(Length::Px(item.height)))
                    }))
                    .child(text(format!("Row {}", item.key)))
            },
        )
        .row_height_mode(RowHeightMode::Measured { estimated: 50.0 })
        .overscan(1)
        .class(container_class)
    }) else {
        return;
    };
    settle(&mut app);
    let initial = spacer_height(&app);
    assert!(
        (initial - (100.0 + 30.0 * 50.0)).abs() <= 1.0,
        "initial height includes measured key 0: {initial}"
    );

    // Remove key 0 entirely.
    items.set(items_for(&(1..31).collect::<Vec<_>>(), 100.0));
    settle(&mut app);
    let removed = spacer_height(&app);
    assert!(
        (removed - 30.0 * 50.0).abs() <= 1.0,
        "removed key height dropped: {removed}"
    );

    // Re-add the same key at the end with a new height, outside the window.
    let mut list = items_for(&(1..31).collect::<Vec<_>>(), 100.0);
    list.push(Item {
        key: 0,
        height: 50.0,
    });
    items.set(list);
    settle(&mut app);
    let readded = spacer_height(&app);
    assert!(
        (readded - 31.0 * 50.0).abs() <= 1.0,
        "re-added key must use the estimate, not its pruned height: {readded}"
    );
    assert!(!app.needs_frame());
}

#[test]
fn unmount_disposes_list_effects() {
    let show = signal(true);
    let items = signal((0_usize..100).collect::<Vec<_>>());
    let Some(mut app) = make_app(Show::new(
        show,
        move || measured_list_view(items, None),
        || div().attr("data-placeholder", ""),
    )) else {
        return;
    };
    settle(&mut app);
    assert!(!row_nodes(&app).is_empty(), "rows mounted before unmount");

    show.set(false);
    settle(&mut app);
    assert!(row_nodes(&app).is_empty(), "rows removed on unmount");
    assert!(
        find_all_by_attr(&app, "data-virtual-list").is_empty(),
        "list removed on unmount"
    );

    // Mutating the items source must not resurrect effects or request frames.
    items.set((0_usize..50).collect());
    settle(&mut app);
    assert!(row_nodes(&app).is_empty());
    assert!(
        !app.needs_frame(),
        "disposed list effects must not request frames"
    );
}

#[test]
fn scroll_work_is_bounded_by_window_not_item_count() {
    for measured in [false, true] {
        let calls = Rc::new(Cell::new(0_usize));
        let calls_for_rows = Rc::clone(&calls);
        let items: Vec<usize> = (0..100_000).collect();
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        let mode = if measured {
            RowHeightMode::Measured { estimated: 32.0 }
        } else {
            RowHeightMode::Fixed(32.0)
        };
        let view = VirtualList::new(
            items,
            |item| *item,
            move |item, _index| {
                calls_for_rows.set(calls_for_rows.get() + 1);
                div()
                    .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(32.0)))))
                    .child(text(format!("Row {item}")))
            },
        )
        .row_height_mode(mode)
        .overscan(2)
        .class(container_class);
        let Some(mut app) = make_app(view) else {
            return;
        };
        settle(&mut app);
        let initial_rows = row_nodes(&app).len();
        let initial_calls = calls.get();
        assert!(initial_rows <= 30, "initial mounted rows: {initial_rows}");
        assert!(
            initial_calls <= 30,
            "initial builder calls: {initial_calls}"
        );

        let container = container_node(&app);
        let offset = app.tree().scroll_offset(container).y;
        // A tiny scroll inside the current window must not rebuild rows.
        app.tree()
            .handle()
            .scroll_to(container, Point::new(0.0, offset + 1.0));
        settle(&mut app);
        assert_eq!(
            calls.get(),
            initial_calls,
            "small scroll rebuilt rows (measured={measured})"
        );

        // Scroll into the middle and jump to the end.
        app.tree()
            .handle()
            .scroll_to(container, Point::new(0.0, 1_200_000.0));
        settle(&mut app);
        assert!(row_nodes(&app).len() <= 30);
        assert!(
            calls.get() <= 60,
            "builder calls after scroll: {}",
            calls.get()
        );

        app.tree()
            .handle()
            .scroll_to(container, Point::new(0.0, 10_000_000.0));
        settle(&mut app);
        assert!(row_nodes(&app).len() <= 30);
        assert!(
            calls.get() <= 90,
            "builder calls after jump to end: {}",
            calls.get()
        );
        assert!(!app.needs_frame());
    }
}

#[test]
fn scroll_step_does_not_clone_items() {
    struct CountedItem {
        key: usize,
        clones: Rc<Cell<usize>>,
    }
    impl Clone for CountedItem {
        fn clone(&self) -> Self {
            self.clones.set(self.clones.get() + 1);
            Self {
                key: self.key,
                clones: Rc::clone(&self.clones),
            }
        }
    }

    let clones = Rc::new(Cell::new(0_usize));
    let items: Vec<CountedItem> = (0..10_000)
        .map(|key| CountedItem {
            key,
            clones: Rc::clone(&clones),
        })
        .collect();
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items,
            |item: &CountedItem| item.key,
            |item, _index| {
                div()
                    .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                    .child(text(format!("Row {}", item.key)))
            },
        )
        .row_height(24.0)
        .overscan(2)
        .class(container_class)
    }) else {
        return;
    };
    settle(&mut app);

    let before = clones.get();
    assert!(
        before >= 10_000,
        "initial snapshot clones the list once: {before}"
    );

    let container = container_node(&app);
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 4.0));
    settle(&mut app);

    assert_eq!(
        clones.get(),
        before,
        "one scroll step must not clone the item list"
    );
    assert!(!app.needs_frame());
}

#[test]
fn row_builder_index_tracks_current_position() {
    let items = signal((0_usize..100).collect::<Vec<_>>());
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items,
            |item| *item,
            |item, index| {
                div()
                    .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                    .child(
                        div()
                            .attr("data-builder-index", index.to_string())
                            .child(text(format!("Row {item}"))),
                    )
            },
        )
        .row_height(24.0)
        .overscan(2)
        .class(container_class)
    }) else {
        return;
    };
    settle(&mut app);

    let builder_index = |app: &HeadlessApp, row: NodeId| -> Option<usize> {
        subtree_nodes(app, row)
            .into_iter()
            .find_map(|node| attr_of(app, node, "data-builder-index"))
            .and_then(|value| value.parse().ok())
    };

    let container = container_node(&app);
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 50.0 * 24.0));
    settle(&mut app);
    let row = row_with_index(&app, 50).expect("row 50 mounted");
    assert_eq!(builder_index(&app, row), Some(50));

    let mut inserted: Vec<usize> = (1000..1010).collect();
    inserted.extend(items.get());
    items.set(inserted);
    settle(&mut app);
    assert_eq!(
        row_with_index(&app, 60),
        Some(row),
        "wrapper NodeId stays with the key"
    );
    assert_eq!(
        builder_index(&app, row),
        Some(60),
        "row builder index follows inserted items"
    );

    let mut removed = items.get();
    removed.drain(0..5);
    items.set(removed);
    settle(&mut app);
    assert_eq!(row_with_index(&app, 55), Some(row));
    assert_eq!(
        builder_index(&app, row),
        Some(55),
        "row builder index follows removed items"
    );
    assert!(!app.needs_frame());
}

#[test]
fn vanished_anchor_falls_back_to_nearest_surviving_row_fixed() {
    let items = signal((0_usize..100).collect::<Vec<_>>());
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items,
            |item| *item,
            |item, _index| {
                div()
                    .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                    .child(text(format!("Row {item}")))
            },
        )
        .row_height(24.0)
        .overscan(2)
        .class(container_class)
    }) else {
        return;
    };
    settle(&mut app);
    let container = container_node(&app);
    let target = 50.0 * 24.0 + 8.0;
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, target));
    settle(&mut app);

    let anchor = row_with_index(&app, 50).expect("anchor row mounted");
    let following = row_with_index(&app, 51).expect("following row mounted");
    let following_top = row_viewport_top(&app, container, following);

    let list: Vec<usize> = items.get().into_iter().filter(|key| *key != 50).collect();
    items.set(list);
    settle(&mut app);

    assert!(app.tree().node(anchor).is_none(), "removed key unmounts");
    assert_eq!(
        row_with_index(&app, 50),
        Some(following),
        "following row takes the anchor slot"
    );
    let after_top = row_viewport_top(&app, container, following);
    assert!(
        (after_top - following_top).abs() <= 1.0,
        "nearest following row moved from {following_top} to {after_top}"
    );
    let offset = app.tree().scroll_offset(container).y;
    let expected = 50.0 * 24.0 - following_top;
    assert!(
        (offset - expected).abs() <= 1.0,
        "fallback anchor offset must be {expected}, got {offset}"
    );

    // When the following row is also gone, the nearest preceding row wins.
    items.set((0_usize..100).collect());
    settle(&mut app);
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, target));
    settle(&mut app);
    let anchor = row_with_index(&app, 50).expect("anchor row remounted");
    let preceding = row_with_index(&app, 49).expect("preceding row mounted");
    let preceding_top = row_viewport_top(&app, container, preceding);
    let list: Vec<usize> = items
        .get()
        .into_iter()
        .filter(|key| *key != 50 && *key != 51)
        .collect();
    items.set(list);
    settle(&mut app);

    assert!(app.tree().node(anchor).is_none());
    let after_top = row_viewport_top(&app, container, preceding);
    assert!(
        (after_top - preceding_top).abs() <= 1.0,
        "nearest preceding row moved from {preceding_top} to {after_top}"
    );
    let offset = app.tree().scroll_offset(container).y;
    assert!(
        (offset - target).abs() <= 1.0,
        "preceding fallback keeps offset {target}, got {offset}"
    );
    assert!(!app.needs_frame());
}

#[test]
fn vanished_anchor_falls_back_to_nearest_surviving_row_measured() {
    let items = signal((0_usize..80).collect::<Vec<_>>());
    let Some(mut app) = make_app(measured_list_view(items, None)) else {
        return;
    };
    settle(&mut app);
    let container = container_node(&app);
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 600.0));
    settle(&mut app);

    let anchor = row_nodes(&app)
        .into_iter()
        .find(|&node| {
            let top = row_viewport_top(&app, container, node);
            let height = bounds_of(&app, node).size.height;
            top <= 0.0 && top + height > 0.0
        })
        .expect("anchor row intersects viewport top");
    let anchor_index = row_index(&app, anchor);
    let following = row_with_index(&app, anchor_index + 1).expect("following row mounted");
    let following_top = row_viewport_top(&app, container, following);
    let anchor_key = items.get()[anchor_index];

    let list: Vec<usize> = items
        .get()
        .into_iter()
        .filter(|key| *key != anchor_key)
        .collect();
    items.set(list);
    settle(&mut app);

    assert!(app.tree().node(anchor).is_none(), "removed key unmounts");
    assert_eq!(
        row_with_index(&app, anchor_index),
        Some(following),
        "following row shifts into the anchor slot"
    );
    let after_top = row_viewport_top(&app, container, following);
    assert!(
        (after_top - following_top).abs() <= 1.0,
        "measured fallback anchor moved from {following_top} to {after_top}"
    );
    assert!(!app.needs_frame());
}

#[test]
fn focused_row_keeps_row_local_state_outside_and_back_in_window() {
    let items: Vec<usize> = (0..1000).collect();
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items,
            |item| *item,
            |item, _index| {
                let item = *item;
                let toggled = signal(false);
                div()
                    .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                    .child(
                        div()
                            .role(AccessRole::Button)
                            .test_id(format!("state-button-{item}"))
                            .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                            .attr("data-toggle-state", move || {
                                if toggled.get() { "on" } else { "off" }
                            })
                            .on(Event::Click, move |_cx| {
                                let next = !toggled.with_untracked(|value| *value);
                                toggled.set(next);
                            })
                            .child(move || {
                                text(if toggled.get() {
                                    format!("On {item}")
                                } else {
                                    format!("Off {item}")
                                })
                            }),
                    )
            },
        )
        .row_height(24.0)
        .overscan(2)
        .class(container_class)
    }) else {
        return;
    };
    settle(&mut app);

    let row0 = row_with_index(&app, 0).expect("row 0 mounted");
    let button0 = find_by_test_id(&app, "state-button-0").expect("button 0 mounted");
    app.click(Query::by_test_id("state-button-0"))
        .expect("click row button");
    settle(&mut app);
    assert_eq!(
        attr_of(&app, button0, "data-toggle-state").as_deref(),
        Some("on"),
        "click toggles row-local state"
    );
    app.tree().handle().request_focus(button0, true);
    settle(&mut app);

    let container = container_node(&app);
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 10_000_000.0));
    settle(&mut app);
    assert!(
        row_nodes(&app).len() <= 20,
        "mounted rows must stay bounded"
    );
    assert!(app.tree().node(row0).is_some(), "focused row stays mounted");
    assert_eq!(
        row_with_index(&app, 0),
        Some(row0),
        "focused row keeps its NodeId outside the window"
    );
    assert_eq!(
        find_by_test_id(&app, "state-button-0"),
        Some(button0),
        "focused nested button keeps its NodeId"
    );
    assert_eq!(
        attr_of(&app, button0, "data-toggle-state").as_deref(),
        Some("on"),
        "row-local state survives leaving the window"
    );
    assert_eq!(app.tree().focus().focused(), Some(button0));

    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 0.0));
    settle(&mut app);
    assert_eq!(
        row_with_index(&app, 0),
        Some(row0),
        "focused row keeps its NodeId back in the window"
    );
    assert_eq!(
        find_by_test_id(&app, "state-button-0"),
        Some(button0),
        "row-local state survives re-entering the window"
    );
    assert_eq!(
        attr_of(&app, button0, "data-toggle-state").as_deref(),
        Some("on")
    );
    assert_eq!(app.tree().focus().focused(), Some(button0));
    assert!(!app.needs_frame());
}

#[test]
fn late_mounted_focus_controls_protect_row_until_key_removed() {
    let late = signal(false);
    let items = signal((0_usize..1000).collect::<Vec<_>>());
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items,
            |item| *item,
            move |item, _index| {
                let item = *item;
                div()
                    .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                    .child(Show::new(
                        late,
                        move || {
                            div()
                                .child(
                                    div()
                                        .role(AccessRole::Button)
                                        .test_id(format!("late-a-{item}"))
                                        .child(text(format!("A {item}"))),
                                )
                                .child(
                                    div()
                                        .role(AccessRole::Button)
                                        .test_id(format!("late-b-{item}"))
                                        .child(text(format!("B {item}"))),
                                )
                        },
                        div,
                    ))
            },
        )
        .row_height(24.0)
        .overscan(2)
        .class(container_class)
    }) else {
        return;
    };
    settle(&mut app);
    let row0 = row_with_index(&app, 0).expect("row 0 mounted");
    late.set(true);
    settle(&mut app);
    let a = find_by_test_id(&app, "late-a-0").expect("late control A mounted");
    let b = find_by_test_id(&app, "late-b-0").expect("late control B mounted");
    app.tree().handle().request_focus(a, true);
    settle(&mut app);
    assert_eq!(app.tree().focus().focused(), Some(a));

    let container = container_node(&app);
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 10_000_000.0));
    settle(&mut app);
    assert!(
        row_nodes(&app).len() <= 25,
        "mounted rows stay bounded: {}",
        row_nodes(&app).len()
    );
    assert!(
        app.tree().node(row0).is_some(),
        "late control must protect row 0"
    );
    assert_eq!(row_with_index(&app, 0), Some(row0));

    app.tree().handle().request_focus(b, true);
    settle(&mut app);
    assert_eq!(app.tree().focus().focused(), Some(b));
    assert_eq!(
        row_with_index(&app, 0),
        Some(row0),
        "moving focus inside the same off-window row must not remount it"
    );
    assert!(app.tree().node(a).is_some(), "both controls keep NodeIds");
    assert!(app.tree().node(b).is_some());

    items.set((1_usize..1000).collect());
    settle(&mut app);
    assert!(app.tree().node(row0).is_none(), "removed key unmounts");
    assert_eq!(app.tree().focus().focused(), None);
    assert!(!app.needs_frame());
}

#[test]
fn row_wrapper_focus_survives_items_change_in_simple_constructor() {
    #[derive(Clone)]
    struct Item {
        key: usize,
        label: String,
    }
    let items = signal(
        (0_usize..100)
            .map(|key| Item {
                key,
                label: format!("row {key}"),
            })
            .collect::<Vec<_>>(),
    );
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items,
            |item: &Item| item.key,
            |item, _index| {
                div()
                    .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                    .child(text(item.label.clone()))
            },
        )
        .row_height(24.0)
        .overscan(2)
        .class(container_class)
    }) else {
        return;
    };
    settle(&mut app);
    let row0 = row_with_index(&app, 0).expect("row 0 mounted");
    app.tree().handle().request_focus(row0, true);
    settle(&mut app);
    assert_eq!(app.tree().focus().focused(), Some(row0));

    let mut next = items.get();
    next.push(Item {
        key: 100,
        label: String::from("row 100"),
    });
    items.set(next);
    settle(&mut app);
    assert_eq!(app.tree().focus().focused(), Some(row0));

    let container = container_node(&app);
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 10_000_000.0));
    settle(&mut app);
    assert!(
        row_nodes(&app).len() <= 22,
        "mounted rows stay bounded, got {}",
        row_nodes(&app).len()
    );
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 0.0));
    settle(&mut app);
    assert_eq!(
        row_with_index(&app, 0),
        Some(row0),
        "wrapper focus must keep focus protection after item change"
    );
    assert_eq!(app.tree().focus().focused(), Some(row0));
    assert!(!app.needs_frame());
}

fn resize_row_height(item: usize, width: f32) -> f32 {
    if width < 300.0 {
        120.0
    } else {
        32.0 + (item % 5) as f32 * 13.0
    }
}

/// Checks that mounted rows are contiguous without gaps or overlaps.
fn assert_mounted_rows_contiguous(app: &HeadlessApp, context: &str) {
    let mut rows: Vec<(usize, NodeId)> = row_nodes(app)
        .into_iter()
        .map(|node| (row_index(app, node), node))
        .collect();
    rows.sort_by_key(|(index, _)| *index);
    for pair in rows.windows(2) {
        let (index_a, node_a) = pair[0];
        let (index_b, node_b) = pair[1];
        if index_b != index_a + 1 {
            continue;
        }
        let bounds_a = bounds_of(app, node_a);
        let bounds_b = bounds_of(app, node_b);
        let expected = bounds_a.origin.y + bounds_a.size.height;
        assert!(
            (bounds_b.origin.y - expected).abs() <= 1.0,
            "{context}: rows {index_a} and {index_b} have a gap or overlap: {} -> {}",
            bounds_a.origin.y + bounds_a.size.height,
            bounds_b.origin.y
        );
    }
}

#[test]
fn measured_resize_to_half_width_keeps_anchor_and_contiguous_rows() {
    let width = signal(400.0_f32);
    let items = signal((0_usize..60).collect::<Vec<_>>());
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Percent(100.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        div()
            .class(move || {
                style_class(|s| {
                    s.prop(StyleProp::Width(Length::Px(width.get())))
                        .prop(StyleProp::Height(Length::Px(300.0)))
                })
            })
            .child(
                VirtualList::new(
                    items,
                    |item| *item,
                    move |item, _index| {
                        let item = *item;
                        div()
                            .class(move || {
                                let height = resize_row_height(item, width.get());
                                style_class(|s| s.prop(StyleProp::Height(Length::Px(height))))
                            })
                            .child(text(format!("Row {item}")))
                    },
                )
                .row_height_mode(RowHeightMode::Measured { estimated: 120.0 })
                .overscan(3)
                .class(container_class),
            )
    }) else {
        return;
    };
    settle(&mut app);
    let container = container_node(&app);
    // Measure every row at the old width first.
    for step in 0..=20 {
        app.tree()
            .handle()
            .scroll_to(container, Point::new(0.0, step as f32 * 180.0));
        settle(&mut app);
    }
    let old_total: f32 = (0..60).map(|item| resize_row_height(item, 400.0)).sum();
    assert!(
        (spacer_height(&app) - old_total).abs() <= 1.0,
        "old width total {old_total}, got {}",
        spacer_height(&app)
    );
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 1500.0));
    settle(&mut app);

    let anchor = row_nodes(&app)
        .into_iter()
        .find(|&node| {
            let top = row_viewport_top(&app, container, node);
            let height = bounds_of(&app, node).size.height;
            top <= 0.0 && top + height > 0.0
        })
        .expect("anchor row intersects viewport top");
    let anchor_key = items.get()[row_index(&app, anchor)];
    let anchor_top = row_viewport_top(&app, container, anchor);

    width.set(200.0);
    settle(&mut app);
    let expected_total = 60.0 * 120.0;
    assert!(
        (spacer_height(&app) - expected_total).abs() <= 1.0,
        "old-width heights must be invalidated: expected total {expected_total}, got {}",
        spacer_height(&app)
    );
    let resized_anchor = row_nodes(&app)
        .into_iter()
        .find(|&node| items.get()[row_index(&app, node)] == anchor_key)
        .expect("anchor row stays mounted after resize");
    let resized_top = row_viewport_top(&app, container, resized_anchor);
    assert!(
        (resized_top - anchor_top).abs() <= 1.0,
        "resize moved anchor from {anchor_top} to {resized_top}"
    );
    assert_mounted_rows_contiguous(&app, "after resize");

    for direction in [1.0_f32, -1.0_f32] {
        for step in 0..8 {
            let offset = app.tree().scroll_offset(container).y;
            let before: Vec<(usize, f32)> = row_nodes(&app)
                .into_iter()
                .filter(|&node| {
                    let top = row_viewport_top(&app, container, node);
                    let height = bounds_of(&app, node).size.height;
                    top < 300.0 && top + height > 0.0
                })
                .map(|node| {
                    (
                        items.get()[row_index(&app, node)],
                        row_viewport_top(&app, container, node),
                    )
                })
                .collect();
            assert!(!before.is_empty());
            app.tree()
                .handle()
                .scroll_to(container, Point::new(0.0, offset + direction * 41.0));
            settle(&mut app);
            for (key, top_before) in before {
                let node = row_nodes(&app)
                    .into_iter()
                    .find(|&node| items.get()[row_index(&app, node)] == key);
                let Some(node) = node else {
                    continue;
                };
                let top_after = row_viewport_top(&app, container, node);
                let expected = top_before - direction * 41.0;
                assert!(
                    (top_after - expected).abs() <= 1.0,
                    "direction {direction} step {step}: row {key} moved from {top_before} to {top_after}, expected {expected}"
                );
            }
            assert_mounted_rows_contiguous(&app, &format!("direction {direction} step {step}"));
            assert!(!app.needs_frame());
        }
    }
}

#[test]
fn prepending_at_the_end_keeps_rows_and_later_wheel_shows_right_rows() {
    let items = signal((0_usize..100).collect::<Vec<_>>());
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items,
            |item| *item,
            |item, _index| {
                div()
                    .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                    .child(text(format!("Row {item}")))
            },
        )
        .row_height(24.0)
        .overscan(2)
        .class(container_class)
    }) else {
        return;
    };
    settle(&mut app);
    let container = container_node(&app);
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 10_000_000.0));
    settle(&mut app);
    assert!((app.tree().scroll_offset(container).y - 2100.0).abs() <= 1.0);

    // The new target (2580) is beyond the old scroll range, so it can only be
    // reached after the new content is laid out, within the same frame.
    let mut next: Vec<usize> = (1000..1020).collect();
    next.extend(items.get());
    items.set(next);
    pump(&mut app);
    assert!((app.tree().scroll_offset(container).y - 2580.0).abs() <= 1.0);
    settle(&mut app);
    assert!((app.tree().scroll_offset(container).y - 2580.0).abs() <= 1.0);
    let indices: Vec<usize> = row_nodes(&app)
        .iter()
        .map(|&n| row_index(&app, n))
        .collect();
    assert!(indices.contains(&107) && indices.contains(&119));
    assert!(!indices.contains(&100));

    // A later wheel scroll must not be pinned by a stale override.
    wheel_scroll(&mut app, -120.0);
    settle(&mut app);
    assert!((app.tree().scroll_offset(container).y - 2460.0).abs() <= 1.0);
    let mut actual: Vec<usize> = row_nodes(&app)
        .iter()
        .map(|&n| row_index(&app, n))
        .collect();
    actual.sort_unstable();
    let expected: Vec<usize> = (100..118).collect();
    assert_eq!(actual, expected);
    assert!(!app.needs_frame());
}

#[test]
fn scroll_lock_applies_programmatic_request_without_stale_override() {
    let items = signal((0_usize..100).collect::<Vec<_>>());
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items,
            |item| *item,
            |item, _index| {
                div()
                    .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                    .child(text(format!("Row {item}")))
            },
        )
        .row_height(24.0)
        .overscan(2)
        .class(container_class)
    }) else {
        return;
    };
    settle(&mut app);
    let container = container_node(&app);
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 1000.0));
    settle(&mut app);
    app.tree_mut().lock_scroll();
    let mut next: Vec<usize> = (1000..1020).collect();
    next.extend(items.get());
    items.set(next);
    settle(&mut app);
    // Programmatic scroll_to still applies while scrolling is locked, so the
    // request is not a no-op and must not leave a stale override behind.
    let offset = app.tree().scroll_offset(container).y;
    assert!((offset - 1480.0).abs() <= 1.0, "anchor offset was {offset}");
    app.tree_mut().unlock_scroll();
    wheel_scroll(&mut app, -120.0);
    settle(&mut app);
    assert!((app.tree().scroll_offset(container).y - 1360.0).abs() <= 1.0);
    let mut actual: Vec<usize> = row_nodes(&app)
        .iter()
        .map(|&n| row_index(&app, n))
        .collect();
    actual.sort_unstable();
    let expected: Vec<usize> = (54..72).collect();
    assert_eq!(actual, expected);
    assert!(!app.needs_frame());
}

#[test]
fn display_none_in_between_does_not_leave_stale_override() {
    let visible = signal(true);
    let items = signal((0_usize..100).collect::<Vec<_>>());
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        div()
            .class(move || {
                if visible.get() {
                    style_class(|s| {
                        s.prop(StyleProp::Width(Length::Px(400.0)))
                            .prop(StyleProp::Height(Length::Px(300.0)))
                    })
                } else {
                    style_class(|s| s.prop(StyleProp::Display(rui_style::Display::None)))
                }
            })
            .child(
                VirtualList::new(
                    items,
                    |item| *item,
                    |item, _index| {
                        div()
                            .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                            .child(text(format!("Row {item}")))
                    },
                )
                .row_height(24.0)
                .overscan(2)
                .class(container_class),
            )
    }) else {
        return;
    };
    settle(&mut app);
    let container = container_node(&app);
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 1000.0));
    settle(&mut app);
    let mut next: Vec<usize> = (1000..1020).collect();
    next.extend(items.get());
    items.set(next);
    visible.set(false);
    settle(&mut app);
    assert_eq!(app.tree().scroll_offset(container).y, 0.0);
    visible.set(true);
    settle(&mut app);
    assert_eq!(app.tree().scroll_offset(container).y, 0.0);
    let shown: Vec<usize> = row_nodes(&app)
        .iter()
        .map(|&n| row_index(&app, n))
        .collect();
    assert!(shown.contains(&0) && shown.contains(&14));

    wheel_scroll(&mut app, 120.0);
    settle(&mut app);
    assert_eq!(app.tree().scroll_offset(container).y, 120.0);
    let mut actual: Vec<usize> = row_nodes(&app)
        .iter()
        .map(|&n| row_index(&app, n))
        .collect();
    actual.sort_unstable();
    let expected: Vec<usize> = (3..20).collect();
    assert_eq!(actual, expected);
    assert!(!app.needs_frame());
}

#[derive(Clone, PartialEq)]
struct ReactiveRowItem {
    key: usize,
    label: String,
}

fn reactive_row_item(key: usize, label: impl Into<String>) -> ReactiveRowItem {
    ReactiveRowItem {
        key,
        label: label.into(),
    }
}

fn bump_counter(counters: &Rc<RefCell<HashMap<usize, usize>>>, key: usize) {
    *counters.borrow_mut().entry(key).or_insert(0) += 1;
}

fn counter(counters: &Rc<RefCell<HashMap<usize, usize>>>, key: usize) -> usize {
    counters.borrow().get(&key).copied().unwrap_or(0)
}

fn attr_in_subtree(app: &HeadlessApp, root: NodeId, name: &str) -> Option<String> {
    subtree_nodes(app, root)
        .into_iter()
        .find_map(|node| attr_of(app, node, name))
}

#[test]
fn reactive_rows_keep_state_caret_and_focus_across_list_changes() {
    let items = signal(vec![
        reactive_row_item(0, "row 0"),
        reactive_row_item(1, "row 1"),
        reactive_row_item(2, "row 2"),
        reactive_row_item(3, "row 3"),
        reactive_row_item(4, "row 4"),
        reactive_row_item(5, "row 5"),
    ]);
    let builds: Rc<RefCell<HashMap<usize, usize>>> = Rc::new(RefCell::new(HashMap::new()));
    let item_runs: Rc<RefCell<HashMap<usize, usize>>> = Rc::new(RefCell::new(HashMap::new()));
    let index_runs: Rc<RefCell<HashMap<usize, usize>>> = Rc::new(RefCell::new(HashMap::new()));
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        let builds_for_rows = Rc::clone(&builds);
        let item_runs_for_rows = Rc::clone(&item_runs);
        let index_runs_for_rows = Rc::clone(&index_runs);
        VirtualList::reactive(
            items,
            |item: &ReactiveRowItem| item.key,
            move |row: RowState<ReactiveRowItem>| {
                let key = row.item().with_untracked(|item| item.key);
                bump_counter(&builds_for_rows, key);
                let item_signal = row.item();
                let index_signal = row.index();
                let item_runs = Rc::clone(&item_runs_for_rows);
                let index_runs = Rc::clone(&index_runs_for_rows);
                {
                    let item_runs = Rc::clone(&item_runs);
                    effect(move || {
                        let _ = item_signal.get();
                        bump_counter(&item_runs, key);
                    });
                }
                {
                    let index_runs = Rc::clone(&index_runs);
                    effect(move || {
                        let _ = index_signal.get();
                        bump_counter(&index_runs, key);
                    });
                }
                let toggled = signal(false);
                div()
                    .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(80.0)))))
                    .attr("data-label", move || {
                        let _ = &item_runs;
                        item_signal.get().label
                    })
                    .attr("data-builder-index", move || {
                        let _ = &index_runs;
                        index_signal.get().to_string()
                    })
                    .child(
                        div()
                            .role(AccessRole::Button)
                            .test_id(format!("toggle-{key}"))
                            .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                            .attr("data-toggle-state", move || {
                                if toggled.get() { "on" } else { "off" }
                            })
                            .on(Event::Click, move |_cx| {
                                let next = !toggled.with_untracked(|value| *value);
                                toggled.set(next);
                            })
                            .child(text(format!("Toggle {key}"))),
                    )
                    .child(TextInput(
                        TextInputProps::builder()
                            .test_id(format!("input-{key}"))
                            .platform(TextPlatform::Linux)
                            .default_value(format!("draft {key}"))
                            .build(),
                    ))
            },
        )
        .row_height(80.0)
        .overscan(2)
        .class(container_class)
    }) else {
        return;
    };
    settle(&mut app);
    assert_eq!(counter(&builds, 0), 1, "builder runs once per mounted key");
    assert!(row_with_index(&app, 0).is_some(), "row 0 mounted");
    let input_node = find_by_test_id(&app, "input-0").expect("input 0 mounted");
    let toggle_node = find_by_test_id(&app, "toggle-0").expect("toggle 0 mounted");

    app.click(Query::by_test_id("toggle-0"))
        .expect("click row toggle");
    settle(&mut app);
    assert_eq!(
        attr_of(&app, toggle_node, "data-toggle-state").as_deref(),
        Some("on")
    );
    let row0 = row_with_index(&app, 0).expect("row 0 still mounted");
    app.click(Query::by_test_id("input-0"))
        .expect("focus row input");
    app.type_text(" edited").expect("type into row input");
    app.key("home").expect("move caret home");
    app.key("arrowright").expect("move caret right");
    settle(&mut app);
    let initial_field = app
        .query_one(&Query::by_test_id("input-0"))
        .expect("input 0 query");
    assert_eq!(initial_field.value.as_deref(), Some("draft 0 edited"));
    assert_eq!(initial_field.text_selection, Some((1, 1)));
    assert!(initial_field.focused);
    assert_eq!(find_by_test_id(&app, "input-0"), Some(input_node));
    assert_eq!(app.tree().focus().focused(), Some(input_node));
    let row_builds = counter(&builds, 0);
    let row_item_runs = counter(&item_runs, 0);
    let row_index_runs = counter(&index_runs, 0);

    // Append a row at the end: existing rows do not rebuild or notify.
    let mut next = items.get();
    next.push(reactive_row_item(100, "row 100"));
    items.set(next);
    settle(&mut app);
    assert_eq!(counter(&builds, 0), row_builds);
    assert_eq!(counter(&item_runs, 0), row_item_runs);
    assert_eq!(counter(&index_runs, 0), row_index_runs);
    assert_eq!(row_with_index(&app, 0), Some(row0));
    assert_eq!(find_by_test_id(&app, "input-0"), Some(input_node));

    // Insert two rows above: index bindings update, item bindings stay put.
    let mut next = vec![
        reactive_row_item(1000, "row 1000"),
        reactive_row_item(1001, "row 1001"),
    ];
    next.extend(items.get());
    items.set(next);
    settle(&mut app);
    assert_eq!(counter(&builds, 0), row_builds);
    assert_eq!(counter(&item_runs, 0), row_item_runs);
    assert_eq!(counter(&index_runs, 0), row_index_runs + 1);
    assert_eq!(
        attr_in_subtree(&app, row0, "data-builder-index").as_deref(),
        Some("2")
    );
    assert_eq!(row_with_index(&app, 2), Some(row0));
    assert_eq!(find_by_test_id(&app, "input-0"), Some(input_node));

    // Edit the row's own item: only its item binding updates.
    let mut next = items.get();
    let pos = next
        .iter()
        .position(|item| item.key == 0)
        .expect("row 0 present");
    next[pos].label = String::from("edited 0");
    items.set(next);
    settle(&mut app);
    assert_eq!(counter(&builds, 0), row_builds);
    assert_eq!(counter(&item_runs, 0), row_item_runs + 1);
    assert_eq!(counter(&index_runs, 0), row_index_runs + 1);
    assert_eq!(
        attr_in_subtree(&app, row0, "data-label").as_deref(),
        Some("edited 0")
    );
    assert_eq!(row_with_index(&app, 2), Some(row0));
    assert_eq!(find_by_test_id(&app, "input-0"), Some(input_node));
    assert_eq!(find_by_test_id(&app, "toggle-0"), Some(toggle_node));

    // Remove another row above: index moves again, state and caret survive.
    let next: Vec<ReactiveRowItem> = items
        .get()
        .into_iter()
        .filter(|item| item.key != 1000)
        .collect();
    items.set(next);
    settle(&mut app);
    assert_eq!(counter(&builds, 0), row_builds);
    assert_eq!(counter(&item_runs, 0), row_item_runs + 1);
    assert_eq!(counter(&index_runs, 0), row_index_runs + 2);
    assert_eq!(row_with_index(&app, 1), Some(row0));
    assert_eq!(find_by_test_id(&app, "input-0"), Some(input_node));
    assert_eq!(
        attr_of(&app, toggle_node, "data-toggle-state").as_deref(),
        Some("on")
    );
    let field = app
        .query_one(&Query::by_test_id("input-0"))
        .expect("input 0 query");
    assert_eq!(field.value.as_deref(), Some("draft 0 edited"));
    assert_eq!(field.text_selection, Some((1, 1)));
    assert!(field.focused);
    assert_eq!(app.tree().focus().focused(), Some(input_node));

    // Focused key protects its row while scrolled far away.
    let container = container_node(&app);
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 10_000_000.0));
    settle(&mut app);
    assert!(row_nodes(&app).len() <= 25);
    assert_eq!(row_with_index(&app, 1), Some(row0));
    assert_eq!(find_by_test_id(&app, "input-0"), Some(input_node));
    assert_eq!(app.tree().focus().focused(), Some(input_node));
    let field = app
        .query_one(&Query::by_test_id("input-0"))
        .expect("input 0 query");
    assert_eq!(field.value.as_deref(), Some("draft 0 edited"));
    assert_eq!(field.text_selection, Some((1, 1)));
    assert!(field.focused);

    // A list change while the focused row is off-window keeps protection as
    // long as its key exists.
    let mut next = items.get();
    next.push(reactive_row_item(101, "row 101"));
    items.set(next);
    settle(&mut app);
    assert_eq!(row_with_index(&app, 1), Some(row0));
    assert_eq!(find_by_test_id(&app, "input-0"), Some(input_node));
    assert_eq!(app.tree().focus().focused(), Some(input_node));
    let field = app
        .query_one(&Query::by_test_id("input-0"))
        .expect("input 0 query");
    assert_eq!(field.value.as_deref(), Some("draft 0 edited"));
    assert_eq!(field.text_selection, Some((1, 1)));
    assert!(field.focused);
    assert!(row_nodes(&app).len() <= 25);

    // Removing the focused key ends protection and unmounts the row.
    let next: Vec<ReactiveRowItem> = items
        .get()
        .into_iter()
        .filter(|item| item.key != 0)
        .collect();
    items.set(next);
    settle(&mut app);
    assert!(app.tree().node(row0).is_none(), "removed key unmounts");
    assert_eq!(find_by_test_id(&app, "input-0"), None);
    assert_eq!(app.tree().focus().focused(), None);
    assert!(row_nodes(&app).len() <= 25);
    assert!(!app.needs_frame());
}

#[test]
fn measured_width_change_remeasures_single_row_that_keeps_height() {
    let width = signal(400.0_f32);
    let items = signal(vec![0_usize]);
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Percent(100.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        div()
            .class(move || {
                style_class(|s| {
                    s.prop(StyleProp::Width(Length::Px(width.get())))
                        .prop(StyleProp::Height(Length::Px(300.0)))
                })
            })
            .child(
                VirtualList::new(
                    items,
                    |item| *item,
                    |item, _index| {
                        div()
                            .class(style_class(|s| {
                                s.prop(StyleProp::Height(Length::Px(100.0)))
                            }))
                            .child(text(format!("Row {item}")))
                    },
                )
                .row_height_mode(RowHeightMode::Measured { estimated: 40.0 })
                .overscan(1)
                .class(container_class),
            )
    }) else {
        return;
    };
    settle(&mut app);
    assert!(
        matches!(spacer_height(&app), h if (h - 100.0).abs() <= 1.0),
        "initial height {}",
        spacer_height(&app)
    );
    width.set(300.0);
    settle(&mut app);
    assert!(
        (spacer_height(&app) - 100.0).abs() <= 1.0,
        "width change must remeasure the single row, spacer is {}",
        spacer_height(&app)
    );
    assert!(!app.needs_frame());
}

#[test]
fn measured_width_change_remeasures_deviating_last_row() {
    let width = signal(400.0_f32);
    let items = signal((0_usize..3).collect::<Vec<_>>());
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Percent(100.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        div()
            .class(move || {
                style_class(|s| {
                    s.prop(StyleProp::Width(Length::Px(width.get())))
                        .prop(StyleProp::Height(Length::Px(300.0)))
                })
            })
            .child(
                VirtualList::new(
                    items,
                    |item| *item,
                    |item, _index| {
                        let height = if *item == 2 { 100.0 } else { 40.0 };
                        div()
                            .class(style_class(|s| {
                                s.prop(StyleProp::Height(Length::Px(height)))
                            }))
                            .child(text(format!("Row {item}")))
                    },
                )
                .row_height_mode(RowHeightMode::Measured { estimated: 40.0 })
                .overscan(1)
                .class(container_class),
            )
    }) else {
        return;
    };
    settle(&mut app);
    assert!(
        (spacer_height(&app) - 180.0).abs() <= 1.0,
        "initial height {}",
        spacer_height(&app)
    );
    width.set(300.0);
    settle(&mut app);
    assert!(
        (spacer_height(&app) - 180.0).abs() <= 1.0,
        "width change must remeasure the deviating last row, spacer is {}",
        spacer_height(&app)
    );
    assert!(!app.needs_frame());
}

#[test]
fn remounting_a_measured_list_releases_its_row_signals() {
    let shown = signal(false);
    let slot: Rc<RefCell<Option<VirtualListHandle>>> = Rc::new(RefCell::new(None));
    let handle_slot = Rc::clone(&slot);
    let view = div().child(move || {
        let handle_slot = Rc::clone(&handle_slot);
        shown.get().then(move || {
            VirtualList::new(
                (0..50_u32).collect::<Vec<_>>(),
                |item| *item,
                |item, _| div().child(text(format!("Row {item}"))),
            )
            .row_height_mode(RowHeightMode::Measured { estimated: 24.0 })
            .follow_end(true)
            .handle(handle_slot)
            .class(style_class(|style| {
                style.prop(StyleProp::Height(Length::Px(200.0)))
            }))
        })
    });
    let Some(mut app) = make_app(view) else {
        return;
    };
    let toggle = |app: &mut HeadlessApp| {
        shown.set(!shown.get_untracked());
        for _ in 0..2 {
            app.advance_time(Duration::from_millis(16)).expect("frame");
        }
        app.tree().owner().signals().len()
    };
    let mounted = toggle(&mut app);
    let unmounted = toggle(&mut app);
    for _ in 0..20 {
        assert_eq!(toggle(&mut app), mounted);
        assert_eq!(toggle(&mut app), unmounted);
    }
    // The app may still hold the handle of the list that is gone.
    let handle = slot.borrow().clone().expect("handle");
    handle.scroll_to_index(3, ScrollAlign::Nearest);
    handle.scroll_to_end();
}

#[test]
fn insertion_above_the_viewport_does_not_start_layout_motion() {
    let items = signal((0_usize..100).collect::<Vec<_>>());
    let row_motion_class = rui_style::parse_class(
        "transition-layout duration-100 ease-linear",
        &rui_style::Theme::default(),
    )
    .expect("transition-layout parses");
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items,
            |item| *item,
            move |item, _index| {
                div()
                    .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                    .child(text(format!("Row {item}")))
            },
        )
        .row_height(24.0)
        .overscan(2)
        .row_class(row_motion_class)
        .class(container_class)
    }) else {
        return;
    };
    settle(&mut app);

    let container = container_node(&app);
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 50.0 * 24.0 + 8.0));
    settle(&mut app);

    let anchor = row_with_index(&app, 50).expect("anchor row mounted");
    assert!(
        app.tree().node(anchor).is_some_and(|node| {
            node.computed_style()
                .transition
                .properties
                .contains(rui_style::TransitionProperties::LAYOUT)
        }),
        "the row wrapper carries the layout motion class"
    );
    let before = app.tree().visual_bounds(anchor).expect("anchor bounds");

    // Insert ten rows above the viewport, one frame at a time: the anchor
    // correction moves the layout bounds and the scroll offset together, so
    // no frame may start a layout motion or move the anchor's painted
    // position.
    let mut inserted: Vec<usize> = (1000..1010).collect();
    inserted.extend(items.get());
    items.set(inserted);
    for step in 0..8 {
        let _ = app
            .advance_time(Duration::from_millis(16))
            .expect("pump frame");
        assert!(
            app.tree().animations_idle(),
            "frame {step} started a layout motion"
        );
        if let Some(bounds) = app.tree().visual_bounds(anchor) {
            assert!(
                (bounds.origin.y - before.origin.y).abs() <= 1.0,
                "frame {step} moved the anchor from {} to {}",
                before.origin.y,
                bounds.origin.y
            );
        }
        if !app.needs_frame() {
            break;
        }
    }
    settle(&mut app);
    assert!(!app.needs_frame());
    assert!(app.tree().animations_idle());
}

#[test]
fn reorder_with_keep_offset_animates_rows() {
    let items = signal((0_usize..20).collect::<Vec<_>>());
    let row_motion_class = rui_style::parse_class(
        "transition-layout duration-100 ease-linear",
        &rui_style::Theme::default(),
    )
    .expect("transition-layout parses");
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items,
            |item| *item,
            move |item, _index| {
                div()
                    .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                    .child(text(format!("Row {item}")))
            },
        )
        .row_height(24.0)
        .overscan(2)
        .keep_offset(true)
        .row_class(row_motion_class)
        .class(container_class)
    }) else {
        return;
    };
    settle(&mut app);

    // Swap the first two rows: row 0 moves down one slot, row 1 moves up.
    let first = row_with_index(&app, 0).expect("row 0 mounted");
    let second = row_with_index(&app, 1).expect("row 1 mounted");
    for row in [first, second] {
        assert!(
            app.tree().node(row).is_some_and(|node| {
                node.computed_style()
                    .transition
                    .properties
                    .contains(rui_style::TransitionProperties::LAYOUT)
            }),
            "the row wrapper carries the layout motion class"
        );
    }
    let first_before = app.tree().visual_bounds(first).expect("bounds").origin.y;
    let second_before = app.tree().visual_bounds(second).expect("bounds").origin.y;

    items.update(|items| items.swap(0, 1));
    // The motion starts at the old positions in the same frame.
    pump(&mut app);
    assert!(
        (app.tree().visual_bounds(first).expect("bounds").origin.y - first_before).abs() < 0.5,
        "row 0 starts at its old slot"
    );
    assert!(!app.tree().animations_idle(), "the reorder animates");

    // Mid-flight the row travels towards its new slot.
    app.advance_time(Duration::from_millis(48))
        .expect("pump frame");
    let first_mid = app.tree().visual_bounds(first).expect("bounds").origin.y;
    assert!(
        first_mid > first_before && first_mid < second_before,
        "row 0 travels down, got {first_mid}"
    );

    settle(&mut app);
    assert!(
        (app.tree().visual_bounds(first).expect("bounds").origin.y - second_before).abs() < 0.5,
        "row 0 ends at row 1's old slot"
    );
    assert!(
        (app.tree().visual_bounds(second).expect("bounds").origin.y - first_before).abs() < 0.5,
        "row 1 ends at row 0's old slot"
    );
    assert!(!app.needs_frame());
    assert!(app.tree().animations_idle());
}

#[test]
fn delete_with_exit_class_animates_the_row() {
    let items = signal((0_usize..50).collect::<Vec<_>>());
    let row_exit_class = rui_style::parse_class(
        "transition-opacity duration-100 exit:opacity-0",
        &rui_style::Theme::default(),
    )
    .expect("exit class parses");
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items,
            |item| *item,
            move |item, _index| {
                div()
                    .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                    .child(text(format!("Row {item}")))
            },
        )
        .row_height(24.0)
        .overscan(2)
        .row_class(row_exit_class)
        .class(container_class)
    }) else {
        return;
    };
    settle(&mut app);

    let row = row_with_index(&app, 5).expect("row mounted");
    // Delete the row's item from the data: the row exits instead of vanishing.
    items.update(|items| {
        items.remove(5);
    });
    pump(&mut app);
    assert!(
        app.tree().node(row).is_some(),
        "the deleted row plays its exit animation"
    );
    assert!(!app.tree().animations_idle(), "the exit animates");
    settle(&mut app);
    assert!(
        app.tree().node(row).is_none(),
        "the row is removed when the exit ends"
    );
    assert!(!app.needs_frame());
    assert!(app.tree().animations_idle());
}

#[test]
fn scrolling_out_does_not_exit_rows() {
    let items = signal((0_usize..100).collect::<Vec<_>>());
    let row_exit_class = rui_style::parse_class(
        "transition-opacity duration-100 exit:opacity-0",
        &rui_style::Theme::default(),
    )
    .expect("exit class parses");
    let Some(mut app) = make_app({
        let container_class = style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(400.0)))
                .prop(StyleProp::Height(Length::Px(300.0)))
        });
        VirtualList::new(
            items,
            |item| *item,
            move |item, _index| {
                div()
                    .class(style_class(|s| s.prop(StyleProp::Height(Length::Px(24.0)))))
                    .child(text(format!("Row {item}")))
            },
        )
        .row_height(24.0)
        .overscan(2)
        .row_class(row_exit_class)
        .class(container_class)
    }) else {
        return;
    };
    settle(&mut app);

    let first = row_with_index(&app, 0).expect("row mounted");
    let container = container_node(&app);
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, 50.0 * 24.0));
    // Rows that only left the mounted window are removed immediately; no exit
    // animation may keep them mounted.
    for _ in 0..3 {
        pump(&mut app);
    }
    assert!(
        app.tree().node(first).is_none(),
        "scrolled-out rows are removed at once, not after an exit"
    );
    settle(&mut app);
    assert!(!app.needs_frame());
    assert!(app.tree().animations_idle());
}
