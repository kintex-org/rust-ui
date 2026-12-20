//! Behavior tests for the command primitive.

mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use rui_core::access::{AccessLive, AccessRole};
use rui_core::events::{ImeEvent, InputEvent, Key, KeyEvent, KeyState, NamedKey};
use rui_core::reactive::{Signal, signal};
use rui_core::tree::BuildCx;
use rui_core::view::{Children, For, NodeRef, View, div, text};
use rui_primitives::command;
use rui_primitives::command::default_filter;
use rui_primitives::dialog;
use rui_test::{HeadlessApp, Query};
use support::tree::TreeHarness;
use support::{app_with, attr, class};

fn item(
    log: &Rc<RefCell<Vec<String>>>,
    value: &'static str,
    test_id: &'static str,
    disabled: bool,
) -> impl View {
    let log = Rc::clone(log);
    command::Item(
        command::ItemProps::builder()
            .value(value)
            .test_id(test_id)
            .class(class("w-[320px] h-[28px]"))
            .disabled(disabled)
            .on_select(move |value: String| log.borrow_mut().push(value))
            .build(),
    )
}

fn input() -> impl View {
    command::Input(
        command::InputProps::builder()
            .label("Search")
            .placeholder("Type a command")
            .test_id("input")
            .class(class("w-[320px] h-[32px]"))
            .build(),
    )
}

fn sample_command(log: &Rc<RefCell<Vec<String>>>) -> impl View {
    command::Root(
        command::RootProps::builder()
            .test_id("command")
            .class(class("flex flex-col w-[360px]"))
            .children(
                Children::new().child(input()).child(command::List(
                    command::ListProps::builder()
                        .label("Commands")
                        .test_id("list")
                        .class(class("flex flex-col w-[320px]"))
                        .children(
                            Children::new()
                                .child(command::Group(
                                    command::GroupProps::builder()
                                        .heading("Fruit")
                                        .test_id("group-fruit")
                                        .class(class("flex flex-col w-[320px]"))
                                        .children(
                                            Children::new()
                                                .child(item(log, "apple", "item-apple", false))
                                                .child(item(log, "banana", "item-banana", true))
                                                .child(item(log, "cherry", "item-cherry", false)),
                                        )
                                        .build(),
                                ))
                                .child(command::Separator(
                                    command::PartProps::builder().test_id("separator").build(),
                                ))
                                .child(command::Group(
                                    command::GroupProps::builder()
                                        .heading("Drinks")
                                        .test_id("group-drinks")
                                        .class(class("flex flex-col w-[320px]"))
                                        .children(
                                            Children::new()
                                                .child(item(log, "coffee", "item-coffee", false))
                                                .child(item(log, "tea", "item-tea", false)),
                                        )
                                        .build(),
                                ))
                                .child(command::Empty(
                                    command::PartProps::builder()
                                        .test_id("empty")
                                        .children(Children::new().child(text("No results.")))
                                        .build(),
                                ))
                                .child(command::Loading(
                                    command::PartProps::builder()
                                        .test_id("loading")
                                        .children(Children::new().child(text("Loading…")))
                                        .build(),
                                )),
                        )
                        .build(),
                )),
            )
            .build(),
    )
}

fn options(app: &mut HeadlessApp) -> Vec<String> {
    app.advance_time(Duration::from_millis(16)).expect("frame");
    app.query(&Query::by_role(AccessRole::Option))
        .expect("options")
        .into_iter()
        .filter_map(|option| option.name)
        .collect()
}

fn highlighted(app: &mut HeadlessApp) -> Option<String> {
    let options = app
        .query(&Query::by_role(AccessRole::Option))
        .expect("options");
    let selected: Vec<_> = options
        .into_iter()
        .filter(|option| attr(app, option.node_id(), "data-selected").as_deref() == Some("true"))
        .collect();
    assert!(selected.len() <= 1, "at most one highlighted option");
    selected.first().and_then(|option| option.name.clone())
}

fn focus_input(app: &mut HeadlessApp) {
    app.click(Query::by_test_id("input")).expect("focus input");
    let input = app
        .query_one(&Query::by_role(AccessRole::ComboBox))
        .expect("combobox input");
    assert!(input.focused, "the input has focus");
}

#[test]
fn default_filter_ranks_matches_and_handles_unicode() {
    let exact = default_filter("apple", "apple", &[]);
    let prefix = default_filter("apple", "app", &[]);
    let word = default_filter("red apple", "apple", &[]);
    let contiguous = default_filter("pineapple", "apple", &[]);
    let scattered = default_filter("a_p_p_l_e", "apple", &[]);
    assert!(exact > prefix, "exact ranks above prefix");
    assert!(prefix > word, "prefix ranks above word start");
    assert!(word > contiguous, "word start ranks above contiguous");
    assert!(contiguous > scattered, "contiguous ranks above scattered");
    assert!(scattered > 0.0, "scattered letters still match");
    assert_eq!(default_filter("banana", "zzz", &[]), 0.0);

    assert!(default_filter("Ångström", "ång", &[]) > 0.0);
    assert!(default_filter("über", "ÜB", &[]) > 0.0);
    let keywords = vec![String::from("clipboard")];
    assert!(default_filter("copy", "clip", &keywords) > 0.0);
    assert_eq!(default_filter("copy", "zzz", &keywords), 0.0);
}

#[test]
fn filtering_hides_items_groups_and_separators() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let Some(mut app) = app_with(sample_command(&log)) else {
        return;
    };
    focus_input(&mut app);
    assert_eq!(
        options(&mut app),
        ["apple", "banana", "cherry", "coffee", "tea"]
    );
    assert_eq!(highlighted(&mut app).as_deref(), Some("apple"));
    assert!(app.query_one(&Query::by_test_id("separator")).is_ok());

    app.type_text("an").expect("type");
    assert_eq!(options(&mut app), ["banana"]);
    assert!(
        app.query(&Query::by_test_id("group-drinks"))
            .unwrap()
            .is_empty()
    );
    assert!(
        app.query(&Query::by_test_id("separator"))
            .unwrap()
            .is_empty()
    );
    assert!(app.query(&Query::by_test_id("empty")).unwrap().is_empty());
    assert!(app.query_one(&Query::by_test_id("group-fruit")).is_ok());

    app.type_text("zzz").expect("type without match");
    assert!(options(&mut app).is_empty());
    assert!(
        app.query(&Query::by_test_id("group-fruit"))
            .unwrap()
            .is_empty()
    );
    assert!(
        app.query(&Query::by_test_id("separator"))
            .unwrap()
            .is_empty()
    );
    assert!(app.query_one(&Query::by_text("No results.")).is_ok());
}

#[test]
fn group_heading_uses_its_own_class_and_hides_with_the_group() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let view = command::Root(
        command::RootProps::builder()
            .class(class("flex flex-col w-[360px]"))
            .children(
                Children::new().child(input()).child(command::List(
                    command::ListProps::builder()
                        .class(class("flex flex-col w-[320px]"))
                        .children(
                            Children::new()
                                .child(command::Group(
                                    command::GroupProps::builder()
                                        .heading("Fruit")
                                        .heading_class(class("text-xs text-muted-foreground"))
                                        .class(class("flex flex-col w-[320px]"))
                                        .children(
                                            Children::new()
                                                .child(item(&log, "apple", "apple", false)),
                                        )
                                        .build(),
                                ))
                                .child(command::Empty(
                                    command::PartProps::builder().test_id("empty").build(),
                                )),
                        )
                        .build(),
                )),
            )
            .build(),
    );
    let Some(mut app) = app_with(view) else {
        return;
    };
    focus_input(&mut app);
    let heading = app
        .query_one(&Query::by_role(AccessRole::Heading).name("Fruit"))
        .expect("heading");
    let node = app.tree().node(heading.node_id()).expect("heading node");
    assert!(
        node.classes()
            .iter()
            .any(|class| class.source().contains("text-muted-foreground")),
        "the heading carries its own class"
    );

    app.type_text("zzz").expect("hide all items");
    assert!(app.query(&Query::by_text("Fruit")).unwrap().is_empty());
    assert!(app.query_one(&Query::by_test_id("empty")).is_ok());
}

#[test]
fn force_mount_keeps_item_and_group_visible() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let view = command::Root(
        command::RootProps::builder()
            .class(class("flex flex-col w-[360px]"))
            .children(
                Children::new().child(input()).child(command::List(
                    command::ListProps::builder()
                        .class(class("flex flex-col w-[320px]"))
                        .children(
                            Children::new()
                                .child(command::Group(
                                    command::GroupProps::builder()
                                        .heading("Fruit")
                                        .class(class("flex flex-col w-[320px]"))
                                        .children(
                                            Children::new()
                                                .child(item(&log, "apple", "apple", false))
                                                .child(command::Item(
                                                    command::ItemProps::builder()
                                                        .value("pinned")
                                                        .test_id("pinned")
                                                        .force_mount(true)
                                                        .class(class("w-[320px] h-[28px]"))
                                                        .build(),
                                                )),
                                        )
                                        .build(),
                                ))
                                .child(command::Group(
                                    command::GroupProps::builder()
                                        .heading("Pinned")
                                        .test_id("group-pinned")
                                        .force_mount(true)
                                        .class(class("flex flex-col w-[320px]"))
                                        .children(
                                            Children::new()
                                                .child(item(&log, "hidden", "hidden", false)),
                                        )
                                        .build(),
                                ))
                                .child(command::Empty(
                                    command::PartProps::builder().test_id("empty").build(),
                                )),
                        )
                        .build(),
                )),
            )
            .build(),
    );
    let Some(mut app) = app_with(view) else {
        return;
    };
    focus_input(&mut app);
    app.type_text("zzz").expect("type");
    assert_eq!(options(&mut app), ["pinned"]);
    assert!(app.query_one(&Query::by_text("Pinned")).is_ok());
    assert!(app.query_one(&Query::by_test_id("group-pinned")).is_ok());
    assert!(app.query(&Query::by_test_id("empty")).unwrap().is_empty());
}

#[test]
fn custom_filter_and_disabled_filtering_work() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let view = command::Root(
        command::RootProps::builder()
            .filter(|value: &str, search: &str, _keywords: &[String]| {
                if search.is_empty() || search == "special" && value == "tea" {
                    1.0
                } else {
                    0.0
                }
            })
            .class(class("flex flex-col w-[360px]"))
            .children(
                Children::new().child(input()).child(command::List(
                    command::ListProps::builder()
                        .class(class("flex flex-col w-[320px]"))
                        .children(
                            Children::new()
                                .child(item(&log, "apple", "apple", false))
                                .child(item(&log, "tea", "tea", false)),
                        )
                        .build(),
                )),
            )
            .build(),
    );
    let Some(mut app) = app_with(view) else {
        return;
    };
    focus_input(&mut app);
    assert_eq!(options(&mut app), ["apple", "tea"]);
    app.type_text("special").expect("type");
    assert_eq!(options(&mut app), ["tea"]);

    let log = Rc::new(RefCell::new(Vec::new()));
    let view = command::Root(
        command::RootProps::builder()
            .filtering(false)
            .class(class("flex flex-col w-[360px]"))
            .children(
                Children::new().child(input()).child(command::List(
                    command::ListProps::builder()
                        .class(class("flex flex-col w-[320px]"))
                        .children(
                            Children::new()
                                .child(item(&log, "apple", "apple", false))
                                .child(item(&log, "tea", "tea", false)),
                        )
                        .build(),
                )),
            )
            .build(),
    );
    let Some(mut app) = app_with(view) else {
        return;
    };
    focus_input(&mut app);
    app.type_text("zzz").expect("type");
    assert_eq!(options(&mut app), ["apple", "tea"]);
    assert_eq!(highlighted(&mut app).as_deref(), Some("apple"));
}

#[test]
fn arrow_keys_skip_disabled_items_and_enter_selects() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let Some(mut app) = app_with(sample_command(&log)) else {
        return;
    };
    focus_input(&mut app);
    assert_eq!(highlighted(&mut app).as_deref(), Some("apple"));

    app.key("ArrowDown").expect("down");
    assert_eq!(
        highlighted(&mut app).as_deref(),
        Some("cherry"),
        "disabled banana is skipped"
    );
    app.key("ArrowDown").expect("down");
    assert_eq!(highlighted(&mut app).as_deref(), Some("coffee"));
    app.key("End").expect("end");
    assert_eq!(highlighted(&mut app).as_deref(), Some("tea"));
    app.key("ArrowDown").expect("down at edge");
    assert_eq!(
        highlighted(&mut app).as_deref(),
        Some("tea"),
        "without looping the edge keeps the highlight"
    );
    app.key("Home").expect("home");
    assert_eq!(highlighted(&mut app).as_deref(), Some("apple"));
    app.key("ArrowUp").expect("up at edge");
    assert_eq!(highlighted(&mut app).as_deref(), Some("apple"));

    app.key("ArrowDown").expect("down to cherry");
    app.key("Enter").expect("select");
    assert_eq!(log.borrow().as_slice(), ["cherry"]);
    let input = app
        .query_one(&Query::by_role(AccessRole::ComboBox))
        .expect("input");
    assert!(input.focused, "focus stays in the input");
}

#[test]
fn looping_wraps_around_visible_items() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let view = command::Root(
        command::RootProps::builder()
            .loops(true)
            .class(class("flex flex-col w-[360px]"))
            .children(
                Children::new().child(input()).child(command::List(
                    command::ListProps::builder()
                        .class(class("flex flex-col w-[320px]"))
                        .children(
                            Children::new()
                                .child(item(&log, "apple", "apple", false))
                                .child(item(&log, "cherry", "cherry", false)),
                        )
                        .build(),
                )),
            )
            .build(),
    );
    let Some(mut app) = app_with(view) else {
        return;
    };
    focus_input(&mut app);
    app.key("End").expect("end");
    assert_eq!(highlighted(&mut app).as_deref(), Some("cherry"));
    app.key("ArrowDown").expect("wrap down");
    assert_eq!(highlighted(&mut app).as_deref(), Some("apple"));
    app.key("Home").expect("home");
    app.key("ArrowUp").expect("wrap up");
    assert_eq!(highlighted(&mut app).as_deref(), Some("cherry"));
}

#[test]
fn search_change_highlights_best_match_then_navigation_follows_document_order() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let view = command::Root(
        command::RootProps::builder()
            .class(class("flex flex-col w-[360px]"))
            .children(
                Children::new().child(input()).child(command::List(
                    command::ListProps::builder()
                        .class(class("flex flex-col w-[320px]"))
                        .children(
                            Children::new()
                                .child(item(&log, "pineapple", "pineapple", false))
                                .child(item(&log, "red apple", "word", false))
                                .child(item(&log, "apple", "apple", false)),
                        )
                        .build(),
                )),
            )
            .build(),
    );
    let Some(mut app) = app_with(view) else {
        return;
    };
    focus_input(&mut app);
    assert_eq!(highlighted(&mut app).as_deref(), Some("pineapple"));

    app.type_text("apple").expect("type");
    assert_eq!(
        highlighted(&mut app).as_deref(),
        Some("apple"),
        "a new search highlights the best ranked match"
    );
    app.key("ArrowUp").expect("up to the next row above");
    assert_eq!(highlighted(&mut app).as_deref(), Some("red apple"));
    app.key("ArrowUp").expect("up to the first row");
    assert_eq!(highlighted(&mut app).as_deref(), Some("pineapple"));
    app.key("ArrowDown").expect("down to the middle row");
    assert_eq!(highlighted(&mut app).as_deref(), Some("red apple"));
    app.key("ArrowDown").expect("down to the last row");
    assert_eq!(highlighted(&mut app).as_deref(), Some("apple"));
    app.key("ArrowDown").expect("down at the edge");
    assert_eq!(
        highlighted(&mut app).as_deref(),
        Some("apple"),
        "navigation stops at the last document row without looping"
    );
    app.key("ArrowUp").expect("move back up");
    app.type_text(" ").expect("change search again");
    assert_eq!(
        highlighted(&mut app).as_deref(),
        Some("apple"),
        "a changed search highlights the best match again"
    );
}

#[test]
fn search_ties_highlight_the_first_match_in_document_order() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let view = command::Root(
        command::RootProps::builder()
            .filter(|_value: &str, _search: &str, _keywords: &[String]| 1.0)
            .class(class("flex flex-col w-[360px]"))
            .children(
                Children::new().child(input()).child(command::List(
                    command::ListProps::builder()
                        .class(class("flex flex-col w-[320px]"))
                        .children(
                            Children::new()
                                .child(item(&log, "one", "one", false))
                                .child(item(&log, "two", "two", false))
                                .child(item(&log, "three", "three", false)),
                        )
                        .build(),
                )),
            )
            .build(),
    );
    let Some(mut app) = app_with(view) else {
        return;
    };
    focus_input(&mut app);
    app.key("ArrowDown").expect("move to two");
    app.type_text("x").expect("type");
    assert_eq!(
        highlighted(&mut app).as_deref(),
        Some("one"),
        "equal scores highlight the first matching item in document order"
    );
}

#[test]
fn search_highlights_best_match_and_scrolls_it_into_view() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let view = command::Root(
        command::RootProps::builder()
            .filter(|value: &str, search: &str, _keywords: &[String]| {
                if search.is_empty() {
                    1.0
                } else if value == "three" {
                    2.0
                } else {
                    1.0
                }
            })
            .class(class("flex flex-col w-[360px]"))
            .children(
                Children::new().child(input()).child(command::List(
                    command::ListProps::builder()
                        .test_id("list")
                        .class(class("flex flex-col w-[320px] h-[60px] overflow-y-auto"))
                        .children(
                            Children::new()
                                .child(item(&log, "one", "one", false))
                                .child(item(&log, "two", "two", false))
                                .child(item(&log, "three", "three", false)),
                        )
                        .build(),
                )),
            )
            .build(),
    );
    let Some(mut app) = app_with(view) else {
        return;
    };
    focus_input(&mut app);
    assert_eq!(highlighted(&mut app).as_deref(), Some("one"));
    let list_id = app
        .query_one(&Query::by_test_id("list"))
        .expect("list")
        .node_id();
    let before = app.tree().node(list_id).expect("list node").scroll_offset();
    app.type_text("x").expect("type");
    assert_eq!(highlighted(&mut app).as_deref(), Some("three"));
    app.advance_time(Duration::from_millis(16)).expect("frame");
    let after = app.tree().node(list_id).expect("list node").scroll_offset();
    assert!(
        after.y > before.y,
        "the highlighted item scrolls into view ({before:?} -> {after:?})"
    );
}

#[test]
fn on_select_focus_change_is_not_stolen_by_click() {
    let other = NodeRef::new();
    let focus_other = other.clone();
    let view = command::Root(
        command::RootProps::builder()
            .class(class("flex flex-col w-[360px]"))
            .children(
                Children::new()
                    .child(input())
                    .child(command::List(
                        command::ListProps::builder()
                            .class(class("flex flex-col w-[320px]"))
                            .children(
                                Children::new().child(command::Item(
                                    command::ItemProps::builder()
                                        .value("apple")
                                        .test_id("apple")
                                        .class(class("w-[320px] h-[28px]"))
                                        .on_select(move |_value: String| focus_other.focus())
                                        .build(),
                                )),
                            )
                            .build(),
                    ))
                    .child(
                        div()
                            .test_id("other")
                            .attr("tabindex", "0")
                            .class(class("w-[100px] h-[28px]"))
                            .node_ref(other),
                    ),
            )
            .build(),
    );
    let Some(mut app) = app_with(view) else {
        return;
    };
    focus_input(&mut app);
    app.click(Query::by_test_id("apple")).expect("click item");
    assert!(
        app.query_one(&Query::by_test_id("other"))
            .expect("other field")
            .focused,
        "clicking an item does not steal the focus set by on_select"
    );

    focus_input(&mut app);
    app.key("Enter").expect("select by keyboard");
    assert!(
        app.query_one(&Query::by_test_id("other"))
            .expect("other field")
            .focused,
        "Enter does not steal the focus set by on_select"
    );
}

#[test]
fn input_reports_expanded_state() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let Some(mut app) = app_with(sample_command(&log)) else {
        return;
    };
    focus_input(&mut app);
    let combo = app
        .query_one(&Query::by_role(AccessRole::ComboBox))
        .expect("combobox");
    assert_eq!(
        attr(&app, combo.node_id(), "aria-expanded").as_deref(),
        Some("true")
    );
}

#[test]
fn empty_search_shows_all_items_without_calling_the_filter() {
    let calls = Rc::new(Cell::new(0));
    let filter_calls = Rc::clone(&calls);
    let log = Rc::new(RefCell::new(Vec::new()));
    let view = command::Root(
        command::RootProps::builder()
            .filter(move |_value: &str, _search: &str, _keywords: &[String]| {
                filter_calls.set(filter_calls.get() + 1);
                0.0
            })
            .class(class("flex flex-col w-[360px]"))
            .children(
                Children::new().child(input()).child(command::List(
                    command::ListProps::builder()
                        .class(class("flex flex-col w-[320px]"))
                        .children(
                            Children::new()
                                .child(item(&log, "apple", "apple", false))
                                .child(item(&log, "tea", "tea", false)),
                        )
                        .build(),
                )),
            )
            .build(),
    );
    let Some(mut app) = app_with(view) else {
        return;
    };
    focus_input(&mut app);
    assert_eq!(calls.get(), 0, "an empty search never calls the filter");
    assert_eq!(options(&mut app), ["apple", "tea"]);
    app.type_text(" ").expect("whitespace only");
    assert_eq!(calls.get(), 0, "a whitespace search never calls the filter");
    assert_eq!(options(&mut app), ["apple", "tea"]);
    app.type_text("x").expect("real search");
    assert!(calls.get() > 0, "a non-empty search calls the filter");
    assert!(options(&mut app).is_empty());
}

#[test]
fn hover_click_and_ime_composition_behave_as_expected() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let Some(mut app) = app_with(sample_command(&log)) else {
        return;
    };
    focus_input(&mut app);
    app.hover(Query::by_test_id("item-coffee"))
        .expect("hover coffee");
    assert_eq!(highlighted(&mut app).as_deref(), Some("coffee"));

    app.click(Query::by_test_id("item-tea")).expect("click tea");
    assert_eq!(log.borrow().as_slice(), ["tea"]);
    let input = app
        .query_one(&Query::by_role(AccessRole::ComboBox))
        .expect("input");
    assert!(input.focused, "clicking an item keeps focus in the input");

    app.click(Query::by_test_id("item-banana"))
        .expect("click disabled");
    assert_eq!(log.borrow().as_slice(), ["tea"]);
    assert!(
        app.query_one(&Query::by_role(AccessRole::ComboBox))
            .expect("input")
            .focused
    );

    app.input(InputEvent::Ime(ImeEvent::Preedit {
        text: String::from("あ"),
        cursor: None,
    }))
    .expect("preedit");
    let mut enter = KeyEvent::new(Key::Named(NamedKey::Enter), KeyState::Pressed);
    enter.is_composing = true;
    app.input(InputEvent::Key(enter))
        .expect("enter while composing");
    assert_eq!(
        log.borrow().as_slice(),
        ["tea"],
        "Enter during an IME composition does not select"
    );
}

#[test]
fn controlled_search_and_highlight_follow_the_owner() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let search = signal(String::new());
    let search_target = search;
    let highlight = signal(Some(String::from("cherry")));
    let highlight_target = highlight;
    let log_for_items = Rc::clone(&log);
    let view = command::Root(
        command::RootProps::builder()
            .value(search)
            .on_value_change(move |value: String| search_target.set(value))
            .highlighted_value(highlight)
            .on_highlighted_value_change(move |value: Option<String>| {
                highlight_target.set(value);
            })
            .class(class("flex flex-col w-[360px]"))
            .children(
                Children::new().child(input()).child(command::List(
                    command::ListProps::builder()
                        .class(class("flex flex-col w-[320px]"))
                        .children(
                            Children::new()
                                .child(item(&log_for_items, "apple", "apple", false))
                                .child(item(&log_for_items, "banana", "banana", false))
                                .child(item(&log_for_items, "cherry", "cherry", false)),
                        )
                        .build(),
                )),
            )
            .build(),
    );
    let Some(mut app) = app_with(view) else {
        return;
    };
    focus_input(&mut app);
    assert_eq!(highlighted(&mut app).as_deref(), Some("cherry"));
    app.type_text("ban").expect("type");
    assert_eq!(search.get(), "ban");
    assert_eq!(highlight.get().as_deref(), Some("banana"));
    assert_eq!(options(&mut app), ["banana"]);
    assert_eq!(highlighted(&mut app).as_deref(), Some("banana"));
}

fn dynamic_command(items: Signal<Vec<String>>, log: &Rc<RefCell<Vec<String>>>) -> impl View {
    let log = Rc::clone(log);
    let list = For::new(
        items,
        |value: &String| value.clone(),
        move |value: &String| {
            let value_for_select = value.clone();
            let value_for_id = value.clone();
            let log = Rc::clone(&log);
            command::Item(
                command::ItemProps::builder()
                    .value(value.clone())
                    .test_id(format!("item-{value_for_id}"))
                    .class(class("w-[320px] h-[28px]"))
                    .on_select(move |selected: String| {
                        assert_eq!(selected, value_for_select);
                        log.borrow_mut().push(selected);
                    })
                    .build(),
            )
        },
    );
    command::Root(
        command::RootProps::builder()
            .class(class("flex flex-col w-[360px]"))
            .children(
                Children::new().child(input()).child(command::List(
                    command::ListProps::builder()
                        .class(class("flex flex-col w-[320px]"))
                        .child(list)
                        .build(),
                )),
            )
            .build(),
    )
}

#[test]
fn document_order_follows_an_insertion_at_the_front() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let items = signal(vec![String::from("apple"), String::from("banana")]);
    let Some(mut app) = app_with(dynamic_command(items, &log)) else {
        return;
    };
    focus_input(&mut app);
    assert_eq!(options(&mut app), ["apple", "banana"]);
    app.key("ArrowDown").expect("move to banana");
    assert_eq!(highlighted(&mut app).as_deref(), Some("banana"));

    items.set(vec![String::from("cherry"), String::from("banana")]);
    app.advance_time(Duration::from_millis(32)).expect("frames");
    assert_eq!(
        options(&mut app),
        ["cherry", "banana"],
        "new item appears at the front"
    );
    assert_eq!(highlighted(&mut app).as_deref(), Some("banana"));
    app.key("Home").expect("home");
    assert_eq!(
        highlighted(&mut app).as_deref(),
        Some("cherry"),
        "Home picks the first item on screen after an insertion at the front"
    );
    app.key("ArrowDown").expect("down");
    assert_eq!(highlighted(&mut app).as_deref(), Some("banana"));
}

#[test]
fn document_order_follows_a_pure_reorder() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let items = signal(vec![
        String::from("apple"),
        String::from("banana"),
        String::from("cherry"),
    ]);
    let Some(mut app) = app_with(dynamic_command(items, &log)) else {
        return;
    };
    focus_input(&mut app);
    app.key("ArrowDown").expect("move to banana");
    assert_eq!(highlighted(&mut app).as_deref(), Some("banana"));

    items.set(vec![
        String::from("cherry"),
        String::from("apple"),
        String::from("banana"),
    ]);
    app.advance_time(Duration::from_millis(32)).expect("frames");
    assert_eq!(options(&mut app), ["cherry", "apple", "banana"]);
    assert_eq!(highlighted(&mut app).as_deref(), Some("banana"));
    app.key("Home").expect("home");
    assert_eq!(highlighted(&mut app).as_deref(), Some("cherry"));
    app.key("End").expect("end");
    assert_eq!(highlighted(&mut app).as_deref(), Some("banana"));
    app.key("ArrowUp").expect("up");
    assert_eq!(
        highlighted(&mut app).as_deref(),
        Some("apple"),
        "ArrowUp follows the reordered document rows"
    );
}

#[test]
fn removed_highlight_falls_back_to_first_document_item_after_front_insertion() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let items = signal(vec![String::from("apple"), String::from("banana")]);
    let Some(mut app) = app_with(dynamic_command(items, &log)) else {
        return;
    };
    focus_input(&mut app);
    assert_eq!(highlighted(&mut app).as_deref(), Some("apple"));

    items.set(vec![String::from("cherry"), String::from("banana")]);
    app.advance_time(Duration::from_millis(32)).expect("frames");
    assert_eq!(options(&mut app), ["cherry", "banana"]);
    assert_eq!(
        highlighted(&mut app).as_deref(),
        Some("cherry"),
        "the fallback is the first visible row, not the first registered one"
    );
}

#[test]
fn asynchronous_items_keep_an_existing_highlight_or_fall_back() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let items = signal(vec![String::from("apple"), String::from("banana")]);
    let Some(mut app) = app_with(dynamic_command(items, &log)) else {
        return;
    };
    focus_input(&mut app);
    assert_eq!(highlighted(&mut app).as_deref(), Some("apple"));
    app.key("ArrowDown").expect("move to banana");
    assert_eq!(highlighted(&mut app).as_deref(), Some("banana"));

    items.set(vec![String::from("cherry"), String::from("banana")]);
    app.advance_time(Duration::from_millis(16)).expect("frame");
    assert_eq!(
        highlighted(&mut app).as_deref(),
        Some("banana"),
        "a highlighted value that still exists is kept"
    );

    items.set(vec![String::from("cherry"), String::from("date")]);
    app.advance_time(Duration::from_millis(16)).expect("frame");
    assert_eq!(
        highlighted(&mut app).as_deref(),
        Some("cherry"),
        "a removed highlighted value falls back to the first item"
    );
}

#[test]
fn accessibility_roles_labels_and_live_regions() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let Some(mut app) = app_with(sample_command(&log)) else {
        return;
    };
    focus_input(&mut app);
    assert_eq!(options(&mut app).len(), 5);

    let list = app
        .query_one(&Query::by_role(AccessRole::ListBox))
        .expect("listbox");
    assert_eq!(list.name.as_deref(), Some("Commands"));

    let group = app
        .query_one(&Query::by_test_id("group-fruit"))
        .expect("group");
    let heading = app
        .query(&Query::by_role(AccessRole::Heading))
        .expect("headings")
        .into_iter()
        .find(|heading| heading.name.as_deref() == Some("Fruit"))
        .expect("fruit heading");
    assert_eq!(
        attr(&app, group.node_id(), "aria-labelledby"),
        attr(&app, heading.node_id(), "id")
    );

    let apple = app
        .query_one(&Query::by_test_id("item-apple"))
        .expect("apple");
    assert_eq!(
        attr(&app, apple.node_id(), "tabindex").as_deref(),
        Some("-1")
    );
    assert_eq!(
        attr(&app, apple.node_id(), "aria-selected").as_deref(),
        Some("true")
    );
    let combo = app
        .query_one(&Query::by_role(AccessRole::ComboBox))
        .expect("combobox");
    assert_eq!(
        attr(&app, combo.node_id(), "aria-activedescendant"),
        attr(&app, apple.node_id(), "id")
    );

    app.type_text("zzz").expect("hide all items");
    let empty = app.query_one(&Query::by_test_id("empty")).expect("empty");
    let loading = app
        .query_one(&Query::by_test_id("loading"))
        .expect("loading");
    for element in [empty, loading] {
        let node = app
            .access_map()
            .get(&element.node_id())
            .expect("access node");
        assert_eq!(node.role, AccessRole::Status);
        assert_eq!(node.live, Some(AccessLive::Polite));
    }
}

struct Counted(Rc<Cell<usize>>);

impl View for Counted {
    fn mount(self, cx: &mut BuildCx<'_>) -> rui_core::NodeId {
        self.0.set(self.0.get() + 1);
        text("row").mount(cx)
    }
}

#[test]
fn command_filtering_cost_stays_linear() {
    const ITEMS: usize = 1000;
    const GROUPS: usize = 20;
    let calls = Rc::new(Cell::new(0));
    let filter_calls = Rc::clone(&calls);
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut groups = Children::new();
    for group in 0..GROUPS {
        let mut rows = Children::new();
        for row in 0..(ITEMS / GROUPS) {
            let index = group * (ITEMS / GROUPS) + row;
            let item_log = Rc::clone(&log);
            rows.push(command::Item(
                command::ItemProps::builder()
                    .value(format!("item-{index:04}"))
                    .test_id(format!("item-{index:04}"))
                    .class(class("w-[300px] h-[12px]"))
                    .on_select(move |value: String| item_log.borrow_mut().push(value))
                    .build(),
            ));
        }
        groups.push(command::Group(
            command::GroupProps::builder()
                .heading(format!("Group {group}"))
                .class(class("flex flex-col w-[320px]"))
                .children(rows)
                .build(),
        ));
    }
    let view = command::Root(
        command::RootProps::builder()
            .filter(move |value: &str, search: &str, _keywords: &[String]| {
                filter_calls.set(filter_calls.get() + 1);
                if value.contains(search) { 1.0 } else { 0.0 }
            })
            .class(class("flex flex-col w-[360px]"))
            .children(
                Children::new().child(input()).child(command::List(
                    command::ListProps::builder()
                        .class(class("flex flex-col w-[320px]"))
                        .children(groups)
                        .build(),
                )),
            )
            .build(),
    );
    let Some(mut app) = app_with(view) else {
        return;
    };
    focus_input(&mut app);
    let mount_calls = calls.get();
    let before_search = calls.get();
    app.type_text("i").expect("type a search");
    let search_calls = calls.get() - before_search;
    let before_arrow = calls.get();
    app.key("ArrowDown").expect("move the highlight");
    let arrow_calls = calls.get() - before_arrow;
    assert!(
        mount_calls <= 2 * ITEMS,
        "mounting calls the filter at most linearly: {mount_calls}"
    );
    assert!(
        search_calls <= 2 * ITEMS,
        "a changed search calls the filter at most linearly: {search_calls}"
    );
    assert!(
        arrow_calls <= ITEMS,
        "an arrow key scores all items at most once: {arrow_calls}"
    );
}

#[test]
fn filtering_a_thousand_items_does_not_rebuild_item_views() {
    let count = Rc::new(Cell::new(0));
    let search = signal(String::new());
    let mut children = Children::new();
    for index in 0..1000 {
        children.push(command::Item(
            command::ItemProps::builder()
                .value(format!("item-{index:03}"))
                .class(class("w-[300px] h-[20px]"))
                .child(Counted(Rc::clone(&count)))
                .build(),
        ));
    }
    let view = command::Root(
        command::RootProps::builder()
            .value(search)
            .children(
                Children::new().child(input()).child(command::List(
                    command::ListProps::builder()
                        .class(class("flex flex-col w-[320px]"))
                        .children(children)
                        .build(),
                )),
            )
            .build(),
    );
    let mut harness = TreeHarness::new(view);
    assert_eq!(count.get(), 1000, "every item view mounted once");
    search.set(String::from("item-999"));
    harness.frame();
    assert_eq!(count.get(), 1000, "filtering does not rebuild item views");
    search.set(String::new());
    harness.frame();
    assert_eq!(
        count.get(),
        1000,
        "clearing the search does not rebuild them"
    );
}

#[test]
fn works_inside_a_dialog_with_initial_focus_and_escape() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let content_log = Rc::clone(&log);
    let view = dialog::Root(
        dialog::RootProps::builder()
            .test_id("dialog")
            .children(
                Children::new()
                    .child(dialog::Trigger(
                        dialog::TriggerProps::builder()
                            .label("Open")
                            .test_id("trigger")
                            .class(class("w-[100px] h-[32px]"))
                            .build(),
                    ))
                    .child(dialog::Overlay(
                        dialog::OverlayProps::builder()
                            .class(class("w-[640px] h-[480px]"))
                            .build(),
                    ))
                    .child(dialog::Content(
                        dialog::ContentProps::builder()
                            .test_id("dialog-content")
                            .class(class("w-[400px] h-[380px] flex flex-col"))
                            .content(move || {
                                command::Root(
                                    command::RootProps::builder()
                                        .class(class("flex flex-col w-[360px]"))
                                        .children(
                                            Children::new().child(input()).child(command::List(
                                                command::ListProps::builder()
                                                    .class(class("flex flex-col w-[320px]"))
                                                    .children(Children::new().child(item(
                                                        &content_log,
                                                        "apple",
                                                        "apple",
                                                        false,
                                                    )))
                                                    .build(),
                                            )),
                                        )
                                        .build(),
                                )
                            })
                            .build(),
                    )),
            )
            .build(),
    );
    let Some(mut app) = app_with(view) else {
        return;
    };
    app.click(Query::by_test_id("trigger"))
        .expect("open dialog");
    app.advance_time(Duration::from_millis(16)).expect("frame");
    let input = app
        .query_one(&Query::by_role(AccessRole::ComboBox))
        .expect("command input");
    assert!(input.focused, "the dialog focuses the command input");
    app.key("Escape").expect("escape");
    app.advance_time(Duration::from_millis(16)).expect("frame");
    assert!(
        app.query(&Query::by_test_id("dialog-content"))
            .unwrap()
            .is_empty(),
        "Escape closes the dialog"
    );
}

#[test]
fn highlighted_item_scrolls_into_view() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut children = Children::new();
    for index in 0..8 {
        children.push(item(
            &log,
            [
                "one", "two", "three", "four", "five", "six", "seven", "eight",
            ][index],
            "row",
            false,
        ));
    }
    let view = command::Root(
        command::RootProps::builder()
            .class(class("flex flex-col w-[360px]"))
            .children(
                Children::new().child(input()).child(command::List(
                    command::ListProps::builder()
                        .test_id("list")
                        .class(class("flex flex-col w-[320px] h-[90px] overflow-y-auto"))
                        .children(children)
                        .build(),
                )),
            )
            .build(),
    );
    let Some(mut app) = app_with(view) else {
        return;
    };
    focus_input(&mut app);
    let list = app.query_one(&Query::by_test_id("list")).expect("list");
    let list_id = list.node_id();
    let before = app.tree().node(list_id).expect("list node").scroll_offset();
    app.key("End").expect("jump to last");
    app.advance_time(Duration::from_millis(16)).expect("frame");
    let after = app.tree().node(list_id).expect("list node").scroll_offset();
    assert!(
        after.y > before.y,
        "the highlighted item scrolls into view ({:?} -> {:?})",
        before,
        after
    );
}
