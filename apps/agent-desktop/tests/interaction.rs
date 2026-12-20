//! Headless interaction tests for the agent-desktop reference app.
//!
//! The tests drive the real pipeline through `HeadlessApp` and are skipped
//! when no GPU adapter is available, like the other app tests. Time-driven
//! behavior (the simulated agent typing) is advanced explicitly through the
//! virtual clock.

mod support;

use std::time::Duration;

use agent_desktop::{AppState, Tempo, agent_reply_text};
use rui::AccessRole;
use rui::events::{MouseButton, PointerKind, PointerPhase};
use rui::test::Query;

/// Sends the composer content with the platform submit shortcut.
fn submit_composer(app: &mut rui::test::HeadlessApp) {
    app.key_with("Enter", support::command_modifiers())
        .expect("submit shortcut");
}

/// Waits until the first Markdown line of a simulated reply is rendered.
fn wait_for_reply(app: &mut rui::test::HeadlessApp, reply: &str) {
    let first = reply.lines().next().expect("reply has a first line");
    app.wait_for(&Query::by_text(first), Duration::from_secs(30))
        .unwrap_or_else(|error| panic!("reply line {first:?} did not render: {error}"));
}

/// Advances the virtual clock until the simulated reply has finished typing.
fn finish_reply(app: &mut rui::test::HeadlessApp, state: &AppState) {
    for _ in 0..2_000 {
        if state.typing.get_untracked().is_none() {
            return;
        }
        app.advance_time(Duration::from_millis(10))
            .expect("advance reply typing");
    }
    panic!("simulated reply did not finish");
}

#[test]
fn thread_selection_switches_the_chat() {
    let state = AppState::new();
    let Some(mut app) = support::app(&state) else {
        return;
    };
    // The selected title shows in the header and in its sidebar row.
    assert_eq!(
        app.query(&Query::by_text("Renderer setup")).unwrap().len(),
        2,
        "the selected thread title shows in the header and the row"
    );
    app.click(Query::by_test_id("thread-row-2"))
        .expect("select thread");
    assert_eq!(
        app.query(&Query::by_text("Snapshot tolerances"))
            .unwrap()
            .len(),
        2,
        "the header follows the selection"
    );
    assert_eq!(
        app.query(&Query::by_text("Renderer setup")).unwrap().len(),
        1,
        "only the sidebar row keeps the old title"
    );
    assert_eq!(
        app.query(&Query::by_text(
            "How do I build a virtual list with 10,000 rows?\nPlease include an example."
        ))
        .unwrap()
        .len(),
        0,
        "the previous thread's messages are gone"
    );
    assert_eq!(
        app.query(&Query::by_text("No messages yet – write the first one."))
            .unwrap()
            .len(),
        1,
        "the empty state shows"
    );
}

#[test]
fn project_selection_shows_its_threads() {
    let state = AppState::new();
    let Some(mut app) = support::app(&state) else {
        return;
    };
    app.click(Query::by_test_id("project-row-2"))
        .expect("select project");
    assert_eq!(state.selected_project.get_untracked(), 2);
    assert_eq!(
        app.query(&Query::by_test_id("thread-row-4")).unwrap().len(),
        1,
        "the engine project lists its threads"
    );
    assert_eq!(
        app.query(&Query::by_test_id("thread-row-1")).unwrap().len(),
        0,
        "the rust-ui threads are no longer listed"
    );
}

#[test]
fn send_button_appends_user_message_and_agent_types_the_reply() {
    let state = AppState::new();
    state.tempo.set(Tempo::Fast);
    let Some(mut app) = support::app(&state) else {
        return;
    };
    app.click(Query::by_test_id("composer"))
        .expect("focus composer");
    app.type_text("Hello Agent").expect("type draft");
    app.click(Query::by_test_id("send")).expect("click send");

    assert_eq!(
        app.query(&Query::by_text("Hello Agent")).unwrap().len(),
        1,
        "the user message appears"
    );
    assert_eq!(state.draft.get_untracked(), "", "the composer is cleared");

    // Each advance fires exactly one typing tick on the tree clock.
    let reply = agent_reply_text("Hello Agent");
    let prefix: String = reply.chars().take(3).collect();
    for _ in 0..3 {
        app.advance_time(Duration::from_millis(10)).expect("tick");
    }
    assert_eq!(
        app.query(&Query::by_text(&prefix)).unwrap().len(),
        1,
        "the agent reply types character by character"
    );

    wait_for_reply(&mut app, &reply);
    finish_reply(&mut app, &state);
    let first = reply.lines().next().unwrap();
    let full = app.query_one(&Query::by_text(first)).expect("full reply");
    assert!(full.bounds.size.width > 0.0);
    assert!(state.typing.get_untracked().is_none(), "typing finished");
}

#[test]
fn submit_shortcut_sends_the_composer() {
    let state = AppState::new();
    state.tempo.set(Tempo::Fast);
    let Some(mut app) = support::app(&state) else {
        return;
    };
    app.click(Query::by_test_id("composer"))
        .expect("focus composer");
    app.type_text("Keyboard").expect("type draft");
    submit_composer(&mut app);
    assert_eq!(
        app.query(&Query::by_text("Keyboard")).unwrap().len(),
        1,
        "Ctrl+Enter (Cmd+Enter on macOS) sends"
    );
    let reply = agent_reply_text("Keyboard");
    wait_for_reply(&mut app, &reply);
    finish_reply(&mut app, &state);
}

#[test]
fn command_palette_opens_filters_and_executes() {
    let state = AppState::new();
    let Some(mut app) = support::app(&state) else {
        return;
    };
    assert_eq!(
        app.query(&Query::by_test_id("palette-content"))
            .unwrap()
            .len(),
        0,
        "the palette starts closed"
    );
    app.key_with("k", support::command_modifiers())
        .expect("open palette");
    assert_eq!(
        app.query(&Query::by_test_id("palette-content"))
            .unwrap()
            .len(),
        1,
        "Ctrl+K (Cmd+K) opens the palette"
    );

    app.type_text("theme").expect("filter");
    assert_eq!(
        app.query(&Query::by_test_id("palette-item-toggle-theme"))
            .unwrap()
            .len(),
        1,
        "the matching command stays visible"
    );
    assert_eq!(
        app.query(&Query::by_test_id("palette-item-new-thread"))
            .unwrap()
            .len(),
        0,
        "non-matching commands are filtered out"
    );

    app.key("Enter").expect("run command");
    assert!(state.dark.get_untracked(), "the command toggled the theme");
    assert_eq!(
        app.query(&Query::by_test_id("palette-content"))
            .unwrap()
            .len(),
        0,
        "the palette closes after running a command"
    );
    assert_eq!(state.queue.len(), 1, "the action pushed a toast");
}

#[test]
fn palette_closes_on_escape() {
    let state = AppState::new();
    let Some(mut app) = support::app(&state) else {
        return;
    };
    app.key_with("k", support::command_modifiers())
        .expect("open palette");
    assert_eq!(
        app.query(&Query::by_test_id("palette-content"))
            .unwrap()
            .len(),
        1
    );
    app.key("Escape").expect("escape");
    assert_eq!(
        app.query(&Query::by_test_id("palette-content"))
            .unwrap()
            .len(),
        0,
        "Escape closes the palette"
    );
    assert!(!state.palette_open.get_untracked());
}

#[test]
fn context_menu_renames_a_thread() {
    let state = AppState::new();
    let Some(mut app) = support::app(&state) else {
        return;
    };
    let row = app
        .query_one(&Query::by_test_id("thread-row-1"))
        .expect("thread row");
    let center = row.center();
    app.pointer_event(
        PointerPhase::Down,
        center,
        Some(MouseButton::Right),
        PointerKind::Mouse,
    )
    .expect("right press");
    app.pointer_event(
        PointerPhase::Up,
        center,
        Some(MouseButton::Right),
        PointerKind::Mouse,
    )
    .expect("right release");
    assert_eq!(
        app.query(&Query::by_test_id("thread-menu-1"))
            .unwrap()
            .len(),
        1,
        "the right-click opens the context menu"
    );

    app.click(Query::by_test_id("menu-rename-1"))
        .expect("choose rename");
    assert_eq!(
        app.query(&Query::by_test_id("rename-content"))
            .unwrap()
            .len(),
        1,
        "the rename dialog opens"
    );
    app.click(Query::by_test_id("rename-input"))
        .expect("focus input");
    app.key_with("a", support::command_modifiers())
        .expect("select all");
    app.type_text("New title").expect("type title");
    app.click(Query::by_test_id("rename-confirm"))
        .expect("confirm");
    assert_eq!(
        app.query(&Query::by_text("New title")).unwrap().len(),
        2,
        "the thread title updated in the row and the header"
    );
    assert_eq!(state.queue.len(), 1, "the rename pushed a toast");
}

#[test]
fn context_menu_deletes_a_thread() {
    let state = AppState::new();
    let Some(mut app) = support::app(&state) else {
        return;
    };
    app.click(Query::by_test_id("thread-row-1"))
        .expect("select thread");
    let row = app
        .query_one(&Query::by_test_id("thread-row-1"))
        .expect("thread row");
    let center = row.center();
    app.pointer_event(
        PointerPhase::Down,
        center,
        Some(MouseButton::Right),
        PointerKind::Mouse,
    )
    .expect("right press");
    app.pointer_event(
        PointerPhase::Up,
        center,
        Some(MouseButton::Right),
        PointerKind::Mouse,
    )
    .expect("right release");
    app.click(Query::by_test_id("menu-delete-1"))
        .expect("choose delete");
    assert_eq!(
        app.query(&Query::by_test_id("thread-row-1")).unwrap().len(),
        0,
        "the thread is gone from the list"
    );
    assert_eq!(
        state.selected_thread.get_untracked(),
        Some(2),
        "the selection moves to the next thread"
    );
    assert_eq!(state.queue.len(), 1, "the delete pushed a toast");
}

#[test]
fn settings_dialog_switches_theme_and_tempo() {
    let state = AppState::new();
    let Some(mut app) = support::app(&state) else {
        return;
    };
    let root_id = app
        .query_one(&Query::by_test_id("app-root"))
        .expect("root")
        .node_id();
    let light = app
        .tree()
        .node(root_id)
        .expect("root node")
        .computed_style()
        .background_color;

    app.click(Query::by_test_id("open-settings"))
        .expect("open settings");
    assert_eq!(
        app.query(&Query::by_test_id("settings-content"))
            .unwrap()
            .len(),
        1,
        "the settings dialog opens"
    );

    app.click(Query::by_test_id("theme-switch"))
        .expect("toggle theme");
    assert!(state.dark.get_untracked(), "the switch turned dark mode on");
    let dark = app
        .tree()
        .node(root_id)
        .expect("root node")
        .computed_style()
        .background_color;
    assert_ne!(light, dark, "the app background follows the theme switch");

    app.click(Query::by_test_id("settings-tab-agent"))
        .expect("agent tab");
    app.click(Query::by_test_id("tempo-trigger"))
        .expect("open tempo select");
    assert_eq!(
        app.query(&Query::by_test_id("tempo-list")).unwrap().len(),
        1,
        "the select list opens"
    );
    app.click(Query::by_test_id("tempo-item-fast"))
        .expect("pick fast");
    assert_eq!(state.tempo.get_untracked(), Tempo::Fast);

    app.click(Query::by_test_id("settings-close"))
        .expect("close settings");
    assert_eq!(
        app.query(&Query::by_test_id("settings-content"))
            .unwrap()
            .len(),
        0,
        "the dialog closes"
    );
}

#[test]
fn tabs_are_operable_by_keyboard() {
    let state = AppState::new();
    let Some(mut app) = support::app(&state) else {
        return;
    };
    app.click(Query::by_test_id("open-settings"))
        .expect("open settings");
    app.click(Query::by_test_id("settings-tab-general"))
        .expect("focus first tab");
    app.key("ArrowRight").expect("arrow right");
    assert!(
        app.query_one(&Query::by_test_id("settings-tab-agent"))
            .expect("agent tab")
            .focused,
        "arrow keys move the tab focus"
    );
    assert_eq!(
        app.query(&Query::by_test_id("settings-panel-agent"))
            .unwrap()
            .len(),
        1,
        "the agent panel is mounted"
    );
    app.key("Escape").expect("escape closes dialog");
    assert_eq!(
        app.query(&Query::by_test_id("settings-content"))
            .unwrap()
            .len(),
        0,
        "Escape closes the settings dialog"
    );
}

#[test]
fn new_messages_scroll_the_chat_to_the_end() {
    let state = AppState::new();
    state.tempo.set(Tempo::Fast);
    let Some(mut app) = support::app(&state) else {
        return;
    };
    let scroll_id = app
        .query_one(&Query::by_role(AccessRole::List).name("Messages"))
        .expect("message list")
        .node_id();
    for index in 0..6 {
        app.click(Query::by_test_id("composer"))
            .expect("focus composer");
        let draft = format!("Message {index} with some more text to fill");
        app.type_text(&draft).expect("type");
        app.click(Query::by_test_id("send")).expect("send");
        let reply = agent_reply_text(&draft);
        wait_for_reply(&mut app, &reply);
    }
    let offset = app.tree().scroll_offset(scroll_id);
    assert!(
        offset.y > 0.0,
        "auto-scroll moved the chat to the end, got {offset:?}"
    );
}

#[test]
fn tooltips_open_on_hover_and_toasts_are_visible() {
    let state = AppState::new();
    let Some(mut app) = support::app(&state) else {
        return;
    };
    assert_eq!(
        app.query(&Query::by_role(AccessRole::Tooltip))
            .unwrap()
            .len(),
        0,
        "no tooltip before hovering"
    );
    app.hover(Query::by_test_id("open-settings"))
        .expect("hover button");
    app.advance_time(Duration::from_millis(800))
        .expect("tooltip delay");
    assert_eq!(
        app.query(&Query::by_role(AccessRole::Tooltip))
            .unwrap()
            .len(),
        1,
        "the tooltip opens after the hover delay"
    );

    // An action pushes a toast that shows with role status.
    app.click(Query::by_test_id("thread-row-1"))
        .expect("select thread");
    state.delete_thread(1);
    app.advance_time(Duration::ZERO).expect("frame");
    assert_eq!(
        app.query(&Query::by_text("Thread deleted")).unwrap().len(),
        1,
        "the toast shows its message"
    );
    let statuses = app.query(&Query::by_role(AccessRole::Status)).unwrap();
    assert!(
        statuses.len() >= 2,
        "the toast shows with role status next to the chat follow status"
    );
}

#[test]
fn messages_show_author_labels_and_code_blocks() {
    let state = AppState::new();
    let Some(mut app) = support::app(&state) else {
        return;
    };
    assert_eq!(
        app.query(&Query::by_text("You")).unwrap().len(),
        1,
        "the user author label shows"
    );
    assert_eq!(
        app.query(&Query::by_text("Agent")).unwrap().len(),
        1,
        "the agent author label shows"
    );
    app.query_one(&Query::by_text("Rust"))
        .expect("fenced code reaches the code block item");
    let code_text: String = app
        .tree()
        .nodes()
        .filter_map(|node| match node.kind() {
            rui::tree::NodeKind::Text { content } => Some(content.get()),
            _ => None,
        })
        .collect();
    assert!(
        code_text.contains("VirtualList::new"),
        "the code block shows its highlighted lines: {code_text}"
    );
    assert!(code_text.contains(".row_height(32.0);"));
    app.query_one(&Query::by_role(AccessRole::Button).name("Copy"))
        .expect("code block copy action");
}
