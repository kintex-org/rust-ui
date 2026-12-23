//! Interaction tests of the editor shell via the real headless pipeline:
//! selection, inspector binding, context menus, panels, splitters, and menu bar.

mod support;

use std::time::Duration;

use editor_shell::Dock;
use rui::events::{MouseButton, PointerKind, PointerPhase};
use rui::prelude::*;
use rui::test::Query;

/// Selection via the hierarchy shows the object's values in the inspector.
#[test]
fn selecting_an_object_shows_its_values_in_the_inspector() {
    let Some(mut fx) = support::app() else {
        return;
    };
    let second = fx.state.scene.get().objects()[1].id;
    fx.app
        .click(Query::by_test_id(format!("object-{second}")))
        .expect("click hierarchy row");
    assert_eq!(fx.state.selected_id(), Some(second));

    let name = fx
        .app
        .query_one(&Query::by_test_id("inspector-name"))
        .expect("inspector name field");
    assert_eq!(name.value.as_deref(), Some("Block"));

    let position_x = fx
        .app
        .query_one(&Query::by_test_id(format!("input-position-{second}-X")))
        .expect("position x field");
    assert_eq!(position_x.value.as_deref(), Some("-1.7"));

    // The viewport header names the selected object.
    let header = fx
        .app
        .query_one(&Query::by_test_id("viewport-selection"))
        .expect("viewport header");
    assert_eq!(header.name.as_deref(), Some("Block"));
}

/// The slider writes into the scene state on keyboard operation.
#[test]
fn slider_changes_the_scene_state() {
    let Some(mut fx) = support::app() else {
        return;
    };
    let id = fx.state.selected_id().expect("initial selection");
    let before = fx.state.scene.get().object(id).expect("object").position[0];

    fx.app
        .click(Query::by_test_id(format!("thumb-position-{id}-X")))
        .expect("click slider thumb");
    fx.app.key("ArrowRight").expect("arrow key");

    let after = fx.state.scene.get().object(id).expect("object").position[0];
    assert!(
        (after - before - 0.1).abs() < 1e-4,
        "one step of 0.1 expected, got {before} -> {after}"
    );

    // The number field follows the slider (bidirectionality).
    let field = fx
        .app
        .query_one(&Query::by_test_id(format!("input-position-{id}-X")))
        .expect("position field");
    let shown: f32 = field
        .value
        .as_deref()
        .expect("field value")
        .parse()
        .expect("numeric field value");
    assert!(
        (shown - after).abs() < 0.001,
        "field should show the scene value {after}, got {shown}"
    );
}

/// The number field adopts a typed number into the scene on Enter.
#[test]
fn number_field_adopts_typed_value_on_enter() {
    let Some(mut fx) = support::app() else {
        return;
    };
    let id = fx.state.selected_id().expect("initial selection");
    let test_id = format!("input-position-{id}-X");
    fx.app
        .click(Query::by_test_id(&test_id))
        .expect("click number field");
    fx.app.key("End").expect("move caret to end");
    for _ in 0..8 {
        fx.app.key("Backspace").expect("clear field");
    }
    fx.app.type_text("3.5").expect("type value");
    fx.app.key("Enter").expect("commit");

    let x = fx.state.scene.get().object(id).expect("object").position[0];
    assert!((x - 3.5).abs() < 1e-4, "expected 3.5, got {x}");
}

/// The hierarchy context menu duplicates the object.
#[test]
fn context_menu_duplicates_the_object() {
    let Some(mut fx) = support::app() else {
        return;
    };
    let id = fx.state.scene.get().objects()[0].id;
    let before = fx.state.scene.get().objects().len();

    let row = fx
        .app
        .query_one(&Query::by_test_id(format!("object-{id}")))
        .expect("hierarchy row");
    let center = row.center();
    fx.app
        .pointer_event(
            PointerPhase::Down,
            center,
            Some(MouseButton::Right),
            PointerKind::Mouse,
        )
        .expect("right press");
    fx.app
        .pointer_event(
            PointerPhase::Up,
            center,
            Some(MouseButton::Right),
            PointerKind::Mouse,
        )
        .expect("right release");

    fx.app
        .click(Query::by_test_id(format!("object-duplicate-{id}")))
        .expect("click duplicate item");

    let scene = fx.state.scene.get();
    assert_eq!(scene.objects().len(), before + 1);
    let copy = scene.selected().expect("copy is selected");
    assert_eq!(copy.name, "Cube copy");
}

/// Panels can be hidden and shown via the view menu.
#[test]
fn panels_hide_and_show_via_the_view_menu() {
    let Some(mut fx) = support::app() else {
        return;
    };
    assert_eq!(
        fx.app
            .query(&Query::by_test_id("dock-left"))
            .expect("query dock")
            .len(),
        1
    );

    // Open View per mouse (highlights nothing yet), Panels with arrow down,
    // submenu with arrow right, entry with Enter.
    fx.app
        .click(Query::by_test_id("menu-view"))
        .expect("open view menu");
    fx.app.key("ArrowDown").expect("highlight panels");
    fx.app.key("ArrowRight").expect("open panels submenu");
    fx.app.key("Enter").expect("toggle hierarchy panel");
    assert_eq!(
        fx.app
            .query(&Query::by_test_id("dock-left"))
            .expect("query dock")
            .len(),
        0,
        "hidden dock leaves the tree"
    );
    assert!(!fx.state.dock_visible(Dock::Left));

    // The same way shows the panel again.
    fx.app
        .click(Query::by_test_id("menu-view"))
        .expect("open view menu");
    fx.app.key("ArrowDown").expect("highlight panels");
    fx.app.key("ArrowRight").expect("open panels submenu");
    fx.app.key("Enter").expect("toggle hierarchy panel");
    assert_eq!(
        fx.app
            .query(&Query::by_test_id("dock-left"))
            .expect("query dock")
            .len(),
        1
    );
    assert!(fx.state.dock_visible(Dock::Left));
}

/// Dragging the splitter changes the width of the left dock.
#[test]
fn dragging_the_splitter_changes_the_dock_width() {
    let Some(mut fx) = support::app() else {
        return;
    };
    let before = fx
        .app
        .query_one(&Query::by_test_id("dock-left"))
        .expect("left dock")
        .bounds
        .size
        .width;
    let splitter = fx
        .app
        .query_one(&Query::by_test_id("splitter-left"))
        .expect("splitter");
    let from = splitter.center();
    let to = Point::new(from.x + 60.0, from.y);
    fx.app.drag(from, to).expect("drag splitter");

    let after = fx
        .app
        .query_one(&Query::by_test_id("dock-left"))
        .expect("left dock")
        .bounds
        .size
        .width;
    assert!(
        (after - before - 60.0).abs() < 1.0,
        "width should grow by the drag delta: {before} -> {after}"
    );
}

/// The menu bar can be operated completely per keyboard.
#[test]
fn menu_bar_opens_and_activates_per_keyboard() {
    let Some(mut fx) = support::app() else {
        return;
    };
    // Tab moves to the first menu trigger.
    let mut reached = false;
    for _ in 0..6 {
        fx.app.key("Tab").expect("tab");
        if fx
            .app
            .query_one(&Query::by_test_id("menu-file"))
            .expect("file trigger")
            .focused
        {
            reached = true;
            break;
        }
    }
    assert!(reached, "Tab should focus the File trigger");

    // Enter opens the menu, Enter activates the first entry (New).
    let before = fx.state.scene.get().objects().len();
    fx.app.key("Enter").expect("open menu");
    fx.app.key("Enter").expect("activate first item");
    assert_eq!(fx.state.scene.get().objects().len(), before + 1);

    // The toast for the action appears as a status with the message.
    let toasts = fx
        .app
        .query(&Query::by_role(AccessRole::Status))
        .expect("query toasts");
    assert!(
        !toasts.is_empty(),
        "expected a status toast after the menu action"
    );
    let message = fx
        .app
        .query(&Query::by_text("Object “New” created"))
        .expect("query toast message");
    assert!(
        !message.is_empty(),
        "toast message should be visible (toast and console log)"
    );
}

/// Panels can be moved to another dock via the tab context menu.
#[test]
fn tab_context_menu_moves_a_panel_to_another_dock() {
    let Some(mut fx) = support::app() else {
        return;
    };
    let tab = fx
        .app
        .query_one(&Query::by_test_id("tab-assets"))
        .expect("assets tab");
    let center = tab.center();
    fx.app
        .pointer_event(
            PointerPhase::Down,
            center,
            Some(MouseButton::Right),
            PointerKind::Mouse,
        )
        .expect("right press");
    fx.app
        .pointer_event(
            PointerPhase::Up,
            center,
            Some(MouseButton::Right),
            PointerKind::Mouse,
        )
        .expect("right release");

    // Open the “Move to …” submenu per keyboard and choose “Left”.
    fx.app.key("ArrowDown").expect("highlight move submenu");
    fx.app.key("ArrowRight").expect("open move submenu");
    fx.app.key("Enter").expect("move to left dock");

    assert!(
        fx.state
            .docks
            .get()
            .panels(Dock::Left)
            .contains(&editor_shell::PanelId::Assets),
        "assets panel should now live in the left dock"
    );
}

/// The console keeps showing new lines after the 200-line limit: the rows
/// are keyed by a running line number, so dropped lines free their keys
/// instead of freezing the list.
#[test]
fn console_shows_new_lines_beyond_the_limit() {
    let Some(mut fx) = support::app() else {
        return;
    };
    // Fill the console exactly to its limit (the start message plus 199).
    for index in 0..199 {
        fx.state.log(&format!("line {index}"));
    }
    fx.app.advance_time(Duration::ZERO).expect("frame");
    assert_eq!(
        fx.app
            .query(&Query::by_text("line 198"))
            .expect("query console")
            .len(),
        1,
        "the console is full"
    );

    // Five more lines push the oldest ones out; the new lines must show.
    for index in 199..204 {
        fx.state.log(&format!("line {index}"));
    }
    fx.app.advance_time(Duration::ZERO).expect("frame");
    assert_eq!(
        fx.app
            .query(&Query::by_text("line 0"))
            .expect("query console")
            .len(),
        0,
        "the oldest line fell out of the window"
    );
    assert_eq!(
        fx.app
            .query(&Query::by_text("line 4"))
            .expect("query console")
            .len(),
        1,
        "the oldest kept line shows"
    );
    assert_eq!(
        fx.app
            .query(&Query::by_text("line 203"))
            .expect("query console")
            .len(),
        1,
        "the newest line shows"
    );
}

/// A renamed object shows its new name in the search results while the row
/// keeps its node: the row reads the name reactively from the scene.
#[test]
fn search_results_follow_a_rename() {
    let Some(mut fx) = support::app() else {
        return;
    };
    let id = fx.state.scene.get().objects()[0].id;
    fx.state.set_active_by_id(Dock::Left, "search");
    fx.app.advance_time(Duration::ZERO).expect("frame");
    let row = fx
        .app
        .query_one(&Query::by_test_id(format!("search-result-{id}")))
        .expect("search row");
    let node = row.node_id();
    assert_eq!(row.name.as_deref(), Some("Cube"));

    fx.state.finish_rename(id, "Renamed");
    fx.app.advance_time(Duration::ZERO).expect("frame");
    let row = fx
        .app
        .query_one(&Query::by_test_id(format!("search-result-{id}")))
        .expect("search row after rename");
    assert_eq!(row.node_id(), node, "the row keeps its node");
    assert_eq!(
        row.name.as_deref(),
        Some("Renamed"),
        "the row shows the new name"
    );
}
