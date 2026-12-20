//! Headless tests for the window foundations story app.

use std::time::Duration;

use rui::WindowCommand;
use rui::events::{
    InputEvent, Key, KeyEvent, KeyState, MouseButton, NamedKey, PointerKind, PointerPhase,
};
use rui::prelude::*;
use rui::scene::SceneItem;
use rui::test::{HeadlessApp, Query};
use window_story::{FONT_DATA, FONT_FAMILY, WindowChrome, story_view};

fn app(chrome: WindowChrome) -> Option<HeadlessApp> {
    match HeadlessApp::new_with_fonts(
        Size::new(760.0, 520.0),
        1.0,
        story_view(chrome),
        [(FONT_FAMILY, FONT_DATA.to_vec())],
    ) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("window-story headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless test: {error}");
            None
        }
    }
}

fn collect_font_ids(items: &[SceneItem], ids: &mut Vec<u32>) {
    for item in items {
        match item {
            SceneItem::GlyphRun(run) => ids.push(run.font.0),
            SceneItem::Layer(layer) => collect_font_ids(&layer.items, ids),
            _ => {}
        }
    }
}

fn font_ids(app: &HeadlessApp) -> Vec<u32> {
    let mut ids = Vec::new();
    for layer in app.scene().layers() {
        collect_font_ids(&layer.items, &mut ids);
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn send_key_event(
    app: &mut HeadlessApp,
    key: Key,
    state: KeyState,
    repeat: bool,
    is_composing: bool,
) {
    let mut event = KeyEvent::new(key, state);
    event.repeat = repeat;
    event.is_composing = is_composing;
    app.input(InputEvent::Key(event)).unwrap();
}

#[test]
fn custom_font_is_registered_and_shaped() {
    let Some(mut app) = app(WindowChrome::Frameless) else {
        return;
    };
    let custom = app
        .query_one(&Query::by_test_id("custom-font"))
        .expect("custom font label");
    let node = app.tree().node(custom.node_id()).expect("custom font node");
    assert_eq!(node.computed_style().font_family, FONT_FAMILY);
    let ids = font_ids(&app);
    assert!(
        ids.iter().any(|id| *id >= 5),
        "the custom family shapes a glyph run: {ids:?}"
    );
    let default = app
        .query_one(&Query::by_test_id("default-font"))
        .expect("default font label");
    let default_node = app
        .tree()
        .node(default.node_id())
        .expect("default font node");
    assert_ne!(default_node.computed_style().font_family, FONT_FAMILY);
}

#[test]
fn drag_region_starts_drag_but_the_buttons_do_not() {
    let Some(mut app) = app(WindowChrome::Frameless) else {
        return;
    };
    let bar = app.query_one(&Query::by_test_id("title-bar")).unwrap();
    let empty_point = Point::new(bar.bounds.origin.x + bar.bounds.size.width / 2.0, 20.0);
    app.pointer_event(
        PointerPhase::Down,
        empty_point,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    assert_eq!(
        app.tree_mut().take_window_commands(),
        vec![WindowCommand::StartDrag]
    );
    app.pointer_event(
        PointerPhase::Up,
        empty_point,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();

    let title_button = app
        .query_one(&Query::by_test_id("title-button"))
        .unwrap()
        .bounds
        .center();
    app.pointer_event(
        PointerPhase::Down,
        title_button,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    assert!(
        app.tree_mut().take_window_commands().is_empty(),
        "a press on the title bar button must not start a drag"
    );
    app.pointer_event(
        PointerPhase::Up,
        title_button,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    assert!(
        app.tree_mut().take_window_commands().is_empty(),
        "releasing the title bar button must not start a drag"
    );
    app.query_one(&Query::by_text("Clicked 1")).unwrap();

    let minimize = app
        .query_one(&Query::by_name("Minimize"))
        .unwrap()
        .bounds
        .center();
    app.pointer_event(
        PointerPhase::Down,
        minimize,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    assert!(
        app.tree_mut().take_window_commands().is_empty(),
        "a press on a window control must not start a drag"
    );
    app.pointer_event(
        PointerPhase::Up,
        minimize,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    assert_eq!(
        app.tree_mut().take_window_commands(),
        vec![WindowCommand::Minimize]
    );
}

#[test]
fn window_controls_emit_commands_and_follow_maximized_state() {
    let Some(mut app) = app(WindowChrome::Frameless) else {
        return;
    };
    app.click(Query::by_name("Maximize")).unwrap();
    assert_eq!(
        app.tree_mut().take_window_commands(),
        vec![WindowCommand::ToggleMaximize]
    );
    app.tree_mut().set_window_maximized(true);
    app.advance_time(Duration::ZERO).unwrap();
    app.query_one(&Query::by_name("Restore")).unwrap();
    assert!(app.query(&Query::by_name("Maximize")).unwrap().is_empty());
    app.click(Query::by_name("Restore")).unwrap();
    assert_eq!(
        app.tree_mut().take_window_commands(),
        vec![WindowCommand::ToggleMaximize]
    );
    app.click(Query::by_name("Close")).unwrap();
    assert_eq!(
        app.tree_mut().take_window_commands(),
        vec![WindowCommand::Close]
    );
}

#[test]
fn link_button_opens_the_example_url() {
    let Some(mut app) = app(WindowChrome::Frameless) else {
        return;
    };
    app.click(Query::by_test_id("open-url")).unwrap();
    assert_eq!(
        app.tree_mut().take_window_commands(),
        vec![WindowCommand::OpenUrl(String::from("https://example.com"))]
    );
}

#[test]
fn sticky_header_stays_at_the_top_of_the_scroll_area() {
    let Some(mut app) = app(WindowChrome::Frameless) else {
        return;
    };
    let scroll_id = app
        .query_one(&Query::by_test_id("scroll-area"))
        .unwrap()
        .node_id();
    let before = app
        .query_one(&Query::by_test_id("sticky-header"))
        .unwrap()
        .bounds;

    app.tree_mut()
        .set_scroll_offset(scroll_id, Point::new(0.0, 120.0));
    for _ in 0..4 {
        app.advance_time(Duration::ZERO).unwrap();
    }
    assert_eq!(app.tree().scroll_offset(scroll_id).y, 120.0);
    let header = app
        .query_one(&Query::by_test_id("sticky-header"))
        .unwrap()
        .bounds;
    assert_eq!(
        header.origin.y, before.origin.y,
        "the sticky header holds at the top of the scroll area"
    );
}

#[test]
fn frameless_resize_edges_request_resize() {
    let Some(mut app) = app(WindowChrome::Frameless) else {
        return;
    };
    for (test_id, edge) in [
        ("resize-left", rui::ResizeEdge::Left),
        ("resize-bottom-right", rui::ResizeEdge::BottomRight),
    ] {
        let point = app
            .query_one(&Query::by_test_id(test_id))
            .unwrap()
            .bounds
            .center();
        app.pointer_event(
            PointerPhase::Down,
            point,
            Some(MouseButton::Left),
            PointerKind::Mouse,
        )
        .unwrap();
        assert_eq!(
            app.tree_mut().take_window_commands(),
            vec![WindowCommand::Resize(edge)]
        );
        app.pointer_event(
            PointerPhase::Up,
            point,
            Some(MouseButton::Left),
            PointerKind::Mouse,
        )
        .unwrap();
    }
}

#[test]
fn story_buttons_support_tab_enter_and_space_once() {
    let Some(mut app) = app(WindowChrome::MacOs) else {
        return;
    };
    app.key("Tab").unwrap();
    assert!(
        app.query_one(&Query::by_test_id("title-button"))
            .unwrap()
            .focused,
        "Tab focuses the title bar button"
    );
    app.key("Enter").unwrap();
    app.query_one(&Query::by_text("Clicked 1")).unwrap();
    send_key_event(
        &mut app,
        Key::Named(NamedKey::Enter),
        KeyState::Pressed,
        true,
        false,
    );
    send_key_event(
        &mut app,
        Key::Named(NamedKey::Enter),
        KeyState::Pressed,
        false,
        true,
    );
    app.query_one(&Query::by_text("Clicked 1")).unwrap();
    assert!(
        app.tree_mut().take_window_commands().is_empty(),
        "repeat and composing Enters do not drag"
    );

    send_key_event(
        &mut app,
        Key::Named(NamedKey::Space),
        KeyState::Pressed,
        false,
        false,
    );
    app.query_one(&Query::by_text("Clicked 1")).unwrap();
    send_key_event(
        &mut app,
        Key::Named(NamedKey::Space),
        KeyState::Released,
        false,
        false,
    );
    app.query_one(&Query::by_text("Clicked 2")).unwrap();

    app.key("Tab").unwrap();
    assert!(
        app.query_one(&Query::by_test_id("open-url"))
            .unwrap()
            .focused,
        "Tab focuses the URL button"
    );
    app.key("Enter").unwrap();
    assert_eq!(
        app.tree_mut().take_window_commands(),
        vec![WindowCommand::OpenUrl(String::from("https://example.com"))]
    );
    send_key_event(
        &mut app,
        Key::Named(NamedKey::Space),
        KeyState::Pressed,
        false,
        false,
    );
    assert!(app.tree_mut().take_window_commands().is_empty());
    send_key_event(
        &mut app,
        Key::Named(NamedKey::Space),
        KeyState::Released,
        false,
        false,
    );
    assert_eq!(
        app.tree_mut().take_window_commands(),
        vec![WindowCommand::OpenUrl(String::from("https://example.com"))]
    );

    send_key_event(
        &mut app,
        Key::Named(NamedKey::Space),
        KeyState::Pressed,
        false,
        false,
    );
    app.key("Tab").unwrap();
    send_key_event(
        &mut app,
        Key::Named(NamedKey::Space),
        KeyState::Released,
        false,
        false,
    );
    assert!(
        app.tree_mut().take_window_commands().is_empty(),
        "blur cancels an armed Space press on the URL button"
    );
    app.query_one(&Query::by_text("Clicked 2")).unwrap();
}

#[test]
fn macos_chrome_pads_content_past_the_traffic_lights() {
    let Some(app) = app(WindowChrome::MacOs) else {
        return;
    };
    let mut app = app;
    let bar = app.query_one(&Query::by_test_id("title-bar")).unwrap();
    assert!(
        bar.bounds.size.height >= 44.0,
        "macOS title bar keeps the inset"
    );
    let title = app.query_one(&Query::by_test_id("title")).unwrap();
    assert!(
        title.bounds.origin.x >= 72.0,
        "title clears the traffic lights"
    );
    let scroll = app.query_one(&Query::by_test_id("scroll-area")).unwrap();
    assert!(
        scroll.bounds.origin.y >= bar.bounds.origin.y + bar.bounds.size.height,
        "content starts below the title bar"
    );
    assert!(
        app.query(&Query::by_test_id("window-controls"))
            .unwrap()
            .is_empty()
    );
    assert!(
        app.query(&Query::by_test_id("resize-left"))
            .unwrap()
            .is_empty()
    );
}
