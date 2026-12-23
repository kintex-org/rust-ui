//! A search field as apps build it: a debounce on the tree clock, and editing
//! keys that stay in the field instead of reaching the app's shortcuts.
//!
//! The tests drive the real chain through [`HeadlessApp`] and are skipped when
//! no GPU adapter is available, like the other headless tests.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use rui::events::{InputEvent, KeyState, Modifiers, TimerId};
use rui::prelude::*;
use rui::primitives::text_input::{TextInput, TextInputProps};
use rui::test::{HeadlessApp, Query};
use rui::tree::TreeHandle;

const DEBOUNCE: Duration = Duration::from_millis(250);

fn app(view: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(240.0, 160.0), 1.0, view) {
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

#[test]
fn typing_restarts_the_debounce_until_the_input_pauses() {
    let tree: Rc<RefCell<Option<TreeHandle>>> = Rc::default();
    let searches: Rc<RefCell<Vec<String>>> = Rc::default();
    let handle = Rc::clone(&tree);
    let log = Rc::clone(&searches);
    let pending: Cell<Option<TimerId>> = Cell::new(None);
    let on_change = move |text: String| {
        let Some(tree) = handle.borrow().clone() else {
            return;
        };
        if let Some(timer) = pending.take() {
            tree.cancel_timer(timer);
        }
        let log = Rc::clone(&log);
        let search = move || log.borrow_mut().push(text);
        pending.set(Some(tree.schedule_at(tree.now() + DEBOUNCE, search)));
    };
    let Some(mut app) = app(view! {
        <div>
            <TextInput test_id="search" on_change={on_change} />
        </div>
    }) else {
        return;
    };
    tree.replace(Some(app.tree().handle()));
    app.click(Query::by_test_id("search")).expect("focus");

    app.type_text("ab").expect("type");
    app.advance_time(Duration::from_millis(200)).expect("wait");
    app.type_text("c").expect("type");
    app.advance_time(Duration::from_millis(200)).expect("wait");
    assert!(searches.borrow().is_empty(), "the input never paused");

    app.advance_time(Duration::from_millis(100)).expect("wait");
    assert_eq!(searches.borrow().as_slice(), ["abc"]);
}

#[test]
fn delete_in_a_field_is_marked_as_handled_for_ancestors() {
    let seen: Rc<RefCell<Vec<bool>>> = Rc::default();
    let log = Rc::clone(&seen);
    let on_key = move |cx: &mut EventCtx<'_>| {
        if let InputEvent::Key(key) = cx.input()
            && key.state == KeyState::Pressed
            && key.key == Key::Named(NamedKey::Delete)
        {
            log.borrow_mut().push(cx.is_default_prevented());
        }
    };
    let Some(mut app) = app(view! {
        <div tabindex="0" test_id="root" on:key-down={on_key}>
            <TextInput test_id="search" />
        </div>
    }) else {
        return;
    };

    app.click(Query::by_test_id("search")).expect("focus field");
    app.key("Delete").expect("delete in the field");
    app.key_with("Tab", Modifiers::new(true, false, false, false))
        .expect("leave the field");
    assert!(
        app.query_one(&Query::by_test_id("root"))
            .expect("root")
            .focused
    );
    app.key("Delete").expect("delete outside the field");

    assert_eq!(seen.borrow().as_slice(), [true, false]);
}
