//! End-to-end tests for `Switch` screens through the real headless pipeline:
//! real Taffy layout, real Parley text editing, and the real wgpu renderer.
//! The tests skip when no wgpu adapter is available, unless `CI` or
//! `RUI_REQUIRE_GPU` is set, in which case a missing adapter fails the test.

use std::time::Duration;

use rui::core::geom::Size;
use rui::core::reactive::signal;
use rui::core::tree::NodeId;
use rui::core::view::{Switch, View, div, text};
use rui::primitives::text_input::{TextInput, TextInputProps, TextPlatform};
use rui::test::{HeadlessApp, Query};

#[derive(Clone, Copy, PartialEq)]
enum Screen {
    List,
    Form,
}

fn app(view: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(320.0, 240.0), 1.0, view) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless switch test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless switch test: {error}");
            None
        }
    }
}

fn field() -> impl View {
    TextInput(
        TextInputProps::builder()
            .class(rui::parse_class("w-[180px] h-[32px]", &rui::style::Theme::default()).unwrap())
            .test_id("field")
            .platform(TextPlatform::Linux)
            .build(),
    )
}

fn screens(keep_alive: bool, screen: rui::core::reactive::Signal<Screen>) -> impl View {
    let switch = Switch::new(screen)
        .case(Screen::List, || div().child(field()))
        .case(Screen::Form, || div().child(text("form")));
    if keep_alive {
        switch.keep_alive()
    } else {
        switch
    }
}

fn field_id(app: &mut HeadlessApp) -> NodeId {
    app.query_one(&Query::by_test_id("field"))
        .expect("field exists")
        .node_id()
}

/// Reads the editor content straight from the tree, so it also works while
/// the branch is hidden and absent from the access map.
fn editor_text(app: &HeadlessApp, id: NodeId) -> String {
    let editor = app
        .tree()
        .node(id)
        .and_then(|node| node.editor())
        .expect("field has an editor");
    editor.borrow().text().to_string()
}

fn pump(app: &mut HeadlessApp) {
    for _ in 0..4 {
        app.advance_time(Duration::from_millis(16))
            .expect("advance");
    }
}

#[test]
fn keep_alive_branch_preserves_text_input_contents_and_focus() {
    let screen = signal(Screen::List);
    let Some(mut app) = app(screens(true, screen)) else {
        return;
    };
    pump(&mut app);

    app.click(Query::by_test_id("field")).expect("click field");
    app.type_text("hello").expect("type");
    let field = field_id(&mut app);
    assert_eq!(editor_text(&app, field), "hello");

    // Switch away: the branch stays mounted with its editor content.
    screen.set(Screen::Form);
    pump(&mut app);
    assert!(app.tree().node(field).is_some(), "branch stays mounted");
    assert_eq!(editor_text(&app, field), "hello");

    // Switch back: the same subtree is re-shown, content and focus intact.
    screen.set(Screen::List);
    pump(&mut app);
    assert_eq!(
        field_id(&mut app),
        field,
        "the kept-alive branch is not rebuilt"
    );
    assert_eq!(editor_text(&app, field), "hello");
    assert_eq!(
        app.tree().focus().focused(),
        Some(field),
        "focus returns to the input that held it when the branch was hidden"
    );
}

#[test]
fn without_keep_alive_the_branch_is_rebuilt_and_loses_input_state() {
    let screen = signal(Screen::List);
    let Some(mut app) = app(screens(false, screen)) else {
        return;
    };
    pump(&mut app);

    app.click(Query::by_test_id("field")).expect("click field");
    app.type_text("hello").expect("type");
    let field = field_id(&mut app);
    assert_eq!(editor_text(&app, field), "hello");

    screen.set(Screen::Form);
    pump(&mut app);
    assert!(
        app.tree().node(field).is_none(),
        "without keep_alive the old branch is disposed"
    );

    screen.set(Screen::List);
    pump(&mut app);
    let rebuilt = field_id(&mut app);
    assert_ne!(rebuilt, field, "the branch is rebuilt from scratch");
    assert_eq!(
        editor_text(&app, rebuilt),
        "",
        "a rebuilt branch starts with its initial value"
    );
}
