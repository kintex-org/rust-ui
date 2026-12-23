//! Interaction tests of the window with fixed data.

mod support;

use std::time::Duration;

use rui::events::{Modifiers, MouseButton, PointerKind, PointerPhase};
use rui::test::{HeadlessApp, Query};
use support::{Harness, command_modifiers, filled, harness, reading, settle};
use system_monitor::Action;
use system_monitor::sample::{ProcessKey, SignalError, Termination};
use system_monitor::worker::{Command, Update};

/// A window over five minutes of data.
fn window() -> Option<(Harness, HeadlessApp)> {
    let harness = filled();
    let mut app = support::app(&harness.state)?;
    settle(&mut app);
    Some((harness, app))
}

fn click(app: &mut HeadlessApp, test_id: &str) {
    app.click(Query::by_test_id(test_id))
        .unwrap_or_else(|error| panic!("click {test_id}: {error}"));
    settle(app);
}

fn key(app: &mut HeadlessApp, name: &str) {
    app.key(name).expect("key");
    settle(app);
}

fn key_with(app: &mut HeadlessApp, name: &str, modifiers: Modifiers) {
    app.key_with(name, modifiers).expect("key");
    settle(app);
}

fn exists(app: &mut HeadlessApp, query: Query) -> bool {
    !app.query(&query).expect("query").is_empty()
}

fn shows(app: &mut HeadlessApp, text: &str) -> bool {
    exists(app, Query::by_text(text))
}

/// The accessible name of the element with a test id.
fn name_of(app: &mut HeadlessApp, test_id: &str) -> String {
    app.query_one(&Query::by_test_id(test_id))
        .unwrap_or_else(|error| panic!("{test_id}: {error}"))
        .name
        .unwrap_or_default()
}

/// Selects a process that may be far down the table by searching for it.
fn find(app: &mut HeadlessApp, name: &str) {
    click(app, "search");
    app.type_text(name).expect("type");
    settle(app);
    key(app, "ArrowDown");
}

/// The process IDs of the rows on screen, from top to bottom.
fn visible_pids(app: &mut HeadlessApp) -> Vec<u32> {
    let Ok(table) = app.query_one(&Query::by_test_id("table")) else {
        return Vec::new();
    };
    let (top, bottom) = (table.bounds.top(), table.bounds.bottom());
    let mut rows: Vec<(f32, u32)> = app
        .tree()
        .nodes()
        .filter_map(|node| {
            let attributes = node.attributes();
            let pid = attributes
                .iter()
                .find(|(name, _)| name == "id")
                .and_then(|(_, value)| value.strip_prefix("process-"))
                .and_then(|value| value.split('-').next())
                .and_then(|pid| pid.parse().ok())?;
            let bounds = app.tree().handle().bounds(node.id())?;
            (bounds.bottom() > top && bounds.top() < bottom).then_some((bounds.top(), pid))
        })
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, pid)| pid).collect()
}

/// The process ID of the selected row, if it is mounted.
fn selected_pid(app: &HeadlessApp) -> Option<u32> {
    app.tree().nodes().find_map(|node| {
        let attributes = node.attributes();
        let selected = attributes
            .iter()
            .any(|(name, value)| name == "data-selected" && value == "true");
        selected
            .then(|| {
                attributes
                    .iter()
                    .find(|(name, _)| name == "id")
                    .and_then(|(_, value)| value.strip_prefix("process-"))
                    .and_then(|value| value.split('-').next())
                    .and_then(|pid| pid.parse().ok())
            })
            .flatten()
    })
}

fn process(pid: u32) -> ProcessKey {
    ProcessKey {
        pid,
        start: u64::from(pid),
    }
}

/// The signals the window sent, without the other commands.
fn signals(harness: &Harness) -> Vec<Command> {
    harness
        .take_commands()
        .into_iter()
        .filter(|command| matches!(command, Command::End { .. }))
        .collect()
}

#[test]
fn loading_turns_into_rows_with_the_first_reading() {
    let harness = harness();
    let Some(mut app) = support::app(&harness.state) else {
        return;
    };
    settle(&mut app);
    assert!(shows(&mut app, "Reading processes"));
    assert!(visible_pids(&mut app).is_empty());

    harness.state.apply(reading(0));
    settle(&mut app);
    assert!(!shows(&mut app, "Reading processes"));
    assert_eq!(visible_pids(&mut app)[..3], [530, 531, 532]);
    // The machine share needs a second sample.
    assert!(shows(&mut app, "Measuring"));
}

#[test]
fn a_failure_without_data_offers_a_retry_and_with_data_keeps_the_rows() {
    let harness = harness();
    let Some(mut app) = support::app(&harness.state) else {
        return;
    };
    harness
        .state
        .apply(Update::Failed(String::from("ps could not be started")));
    settle(&mut app);
    assert!(shows(&mut app, "Could not read the processes"));
    assert!(shows(&mut app, "ps could not be started"));
    click(&mut app, "retry");
    assert_eq!(harness.take_commands(), [Command::Refresh]);

    harness.state.apply(reading(1));
    settle(&mut app);
    harness
        .state
        .apply(Update::Failed(String::from("ps timed out")));
    settle(&mut app);
    assert!(exists(&mut app, Query::by_test_id("error-banner")));
    assert!(!visible_pids(&mut app).is_empty());
    harness.state.apply(reading(2));
    settle(&mut app);
    assert!(!exists(&mut app, Query::by_test_id("error-banner")));
}

#[test]
fn headers_and_shortcuts_sort_the_table() {
    let Some((_harness, mut app)) = window() else {
        return;
    };
    assert_eq!(visible_pids(&mut app)[..3], [530, 531, 532]);
    click(&mut app, "sort-memory");
    assert_eq!(visible_pids(&mut app)[..3], [702, 530, 640]);
    assert!(name_of(&mut app, "sort-memory").ends_with("sorted descending"));
    click(&mut app, "sort-memory");
    assert_eq!(visible_pids(&mut app)[0], 988);
    assert!(name_of(&mut app, "sort-memory").ends_with("sorted ascending"));
    key_with(&mut app, "4", command_modifiers());
    assert_eq!(visible_pids(&mut app)[..3], [1, 88, 131]);
}

#[test]
fn search_narrows_the_rows_and_escape_clears_it() {
    let Some((_harness, mut app)) = window() else {
        return;
    };
    key_with(&mut app, "f", command_modifiers());
    assert!(
        app.query_one(&Query::by_test_id("search"))
            .expect("search")
            .focused,
        "the shortcut moves to the search field"
    );
    app.type_text("rustc").expect("type");
    settle(&mut app);
    assert_eq!(visible_pids(&mut app), [530, 531, 532]);
    assert!(shows(&mut app, "3 of 24 processes"));

    app.type_text("zz").expect("type");
    settle(&mut app);
    assert!(shows(&mut app, "No process matches \"rustczz\""));
    click(&mut app, "clear-search");
    assert!(shows(&mut app, "24 processes"));

    click(&mut app, "search");
    app.type_text("vim").expect("type");
    settle(&mut app);
    // Down leaves the field and selects the first match.
    key(&mut app, "ArrowDown");
    assert_eq!(selected_pid(&app), Some(970));
    // In the table, Escape clears the search and keeps the selection.
    key(&mut app, "Escape");
    assert!(shows(&mut app, "24 processes"));
}

#[test]
fn the_keyboard_walks_the_rows_and_the_selection_survives_updates() {
    let Some((harness, mut app)) = window() else {
        return;
    };
    click(&mut app, "row-530");
    assert_eq!(selected_pid(&app), Some(530));
    key(&mut app, "ArrowDown");
    assert_eq!(selected_pid(&app), Some(531));
    key(&mut app, "End");
    let last = *visible_pids(&mut app).last().expect("rows");
    assert_eq!(
        selected_pid(&app),
        Some(last),
        "End scrolls to the last row"
    );
    key(&mut app, "Home");
    assert_eq!(selected_pid(&app), Some(530));

    harness.state.apply(reading(151));
    key_with(&mut app, "3", command_modifiers());
    harness.state.apply(reading(152));
    settle(&mut app);
    assert_eq!(
        app.query(&Query::by_test_id("details-name"))
            .expect("name")
            .len(),
        1
    );
    assert!(shows(&mut app, "rustc"));
}

#[test]
fn an_update_does_not_move_a_scrolled_table() {
    let Some((harness, mut app)) = window() else {
        return;
    };
    app.scroll(Query::by_test_id("table"), 0.0, 140.0)
        .expect("scroll");
    settle(&mut app);
    let before = visible_pids(&mut app);
    assert!(!before.contains(&530), "scrolled past the top: {before:?}");
    harness.state.apply(reading(151));
    settle(&mut app);
    assert_eq!(visible_pids(&mut app), before);
}

#[test]
fn the_tree_indents_collapses_and_follows_the_arrows() {
    let Some((_harness, mut app)) = window() else {
        return;
    };
    key_with(&mut app, "t", command_modifiers());
    let first = name_of(&mut app, "row-1");
    assert!(first.ends_with("level 1, expanded"), "{first}");
    click(&mut app, "row-1");
    assert_eq!(selected_pid(&app), Some(1));
    key(&mut app, "ArrowLeft");
    assert_eq!(visible_pids(&mut app), [1], "one branch, now closed");
    key(&mut app, "ArrowRight");
    assert!(visible_pids(&mut app).len() > 10);
    key(&mut app, "ArrowRight");
    assert_ne!(selected_pid(&app), Some(1), "steps into the branch");
    key(&mut app, "ArrowLeft");
    assert_eq!(selected_pid(&app), Some(1), "back up to the parent");
    click(&mut app, "twisty-1");
    assert_eq!(visible_pids(&mut app), [1]);
}

#[test]
fn quitting_asks_first_and_sends_only_after_the_answer() {
    let Some((harness, mut app)) = window() else {
        return;
    };
    find(&mut app, "sleep");
    harness.take_commands();

    key(&mut app, "Delete");
    assert!(shows(&mut app, "Quit sleep?"));
    // The focus starts on Cancel, so Enter must not send anything.
    key(&mut app, "Enter");
    assert!(!shows(&mut app, "Quit sleep?"));
    assert_eq!(signals(&harness), []);

    key_with(&mut app, "Backspace", command_modifiers());
    assert!(shows(&mut app, "Quit sleep?"));
    key(&mut app, "Escape");
    assert!(!shows(&mut app, "Quit sleep?"));
    assert_eq!(signals(&harness), []);

    key(&mut app, "Delete");
    assert!(shows(&mut app, "Quit sleep?"), "the focus came back");
    app.click(Query::by_role(rui::AccessRole::Button).name("Quit"))
        .expect("confirm");
    settle(&mut app);
    assert_eq!(
        signals(&harness),
        [Command::End {
            key: process(955),
            how: Termination::Quit
        }]
    );
    assert!(!shows(&mut app, "Quit sleep?"));
}

#[test]
fn force_quit_says_what_it_costs_and_a_refusal_is_shown() {
    let Some((harness, mut app)) = window() else {
        return;
    };
    find(&mut app, "sleep");
    let mut modifiers = command_modifiers();
    modifiers.shift = true;
    key_with(&mut app, "Backspace", modifiers);
    assert!(shows(&mut app, "Force quit sleep?"));
    assert!(shows(
        &mut app,
        "PID 955. It is stopped at once. Unsaved work is lost."
    ));
    harness.take_commands();
    app.click(Query::by_role(rui::AccessRole::Button).name("Force quit"))
        .expect("confirm");
    settle(&mut app);
    assert_eq!(
        signals(&harness),
        [Command::End {
            key: process(955),
            how: Termination::Force
        }]
    );

    harness.state.apply(Update::Ended {
        key: process(955),
        how: Termination::Force,
        result: Err(SignalError::Denied(955)),
    });
    settle(&mut app);
    assert!(shows(&mut app, "Could not quit sleep"));
    assert!(shows(&mut app, &SignalError::Denied(955).to_string()));
}

#[test]
fn the_context_menu_acts_on_the_row_under_the_pointer() {
    let Some((harness, mut app)) = window() else {
        return;
    };
    let row = app
        .query_one(&Query::by_test_id("row-702"))
        .expect("row")
        .center();
    for phase in [PointerPhase::Down, PointerPhase::Up] {
        app.pointer_event(phase, row, Some(MouseButton::Right), PointerKind::Mouse)
            .expect("right click");
    }
    settle(&mut app);
    assert_eq!(selected_pid(&app), Some(702));
    assert!(shows(&mut app, "Show details"));
    harness.take_commands();
    // The name of the entry ends with its keys, which differ per platform.
    let entry = app
        .query(&Query::by_role(rui::AccessRole::MenuItem))
        .expect("entries")
        .into_iter()
        .find(|entry| {
            entry
                .name
                .as_deref()
                .is_some_and(|name| name.starts_with("Quit…"))
        })
        .expect("quit entry");
    app.click(entry.center()).expect("menu entry");
    settle(&mut app);
    assert!(shows(&mut app, "Quit rust-analyzer?"));
    assert_eq!(signals(&harness), []);
}

#[test]
fn an_exited_process_stays_described_and_cannot_be_quit() {
    let Some((harness, mut app)) = window() else {
        return;
    };
    find(&mut app, "sleep");
    let Update::Reading(mut next) = reading(151) else {
        unreachable!("readings are readings");
    };
    next.processes.retain(|process| process.info.key.pid != 955);
    harness.state.apply(Update::Reading(next));
    settle(&mut app);
    assert!(exists(&mut app, Query::by_test_id("details-exited")));
    assert!(shows(&mut app, "0 of 23 processes"));
    harness.take_commands();
    key_with(&mut app, "Backspace", command_modifiers());
    assert!(!shows(&mut app, "Quit sleep?"));
    assert!(shows(&mut app, "sleep already exited"));
    assert_eq!(signals(&harness), []);
}

#[test]
fn details_ask_for_the_command_line_and_lead_to_the_parent() {
    let Some((harness, mut app)) = window() else {
        return;
    };
    click(&mut app, "row-530");
    assert_eq!(
        harness.take_commands(),
        [Command::CommandLine(process(530))]
    );
    harness.state.apply(Update::CommandLine(
        process(530),
        Some(String::from("rustc --edition=2024 src/lib.rs")),
    ));
    settle(&mut app);
    assert!(shows(&mut app, "rustc --edition=2024 src/lib.rs"));

    click(&mut app, "details-parent");
    assert_eq!(selected_pid(&app), Some(512));
    assert_eq!(
        harness.take_commands(),
        [Command::CommandLine(process(512))]
    );

    key_with(&mut app, "i", command_modifiers());
    assert!(!exists(&mut app, Query::by_test_id("details")));
    key(&mut app, "ArrowDown");
    assert_eq!(harness.take_commands(), [], "nothing to fetch while hidden");
}

#[test]
fn pause_and_interval_reach_the_sampler() {
    let Some((harness, mut app)) = window() else {
        return;
    };
    click(&mut app, "pause");
    assert_eq!(harness.take_commands(), [Command::Pause(true)]);
    assert!(shows(&mut app, "Paused"));
    assert!(name_of(&mut app, "pause").starts_with("Resume sampling"));
    key_with(&mut app, "p", command_modifiers());
    assert_eq!(harness.take_commands(), [Command::Pause(false)]);

    app.click(Query::by_name("Sampling interval"))
        .expect("select");
    settle(&mut app);
    app.click(Query::by_text("Every 5 s")).expect("option");
    settle(&mut app);
    assert_eq!(
        harness.take_commands(),
        [Command::Interval(Duration::from_secs(5))]
    );
    assert!(shows(&mut app, "Sampling every 5 s"));

    key_with(&mut app, "r", command_modifiers());
    assert_eq!(harness.take_commands(), [Command::Refresh]);
}

#[test]
fn charts_read_out_samples_and_describe_themselves() {
    let Some((_harness, mut app)) = window() else {
        return;
    };
    let label = name_of(&mut app, "chart-cpu");
    assert!(
        label.starts_with("CPU over the last 5 minutes: now "),
        "{label}"
    );
    assert!(label.contains("peak"), "{label}");
    assert!(name_of(&mut app, "chart-memory").contains("GB"));

    click(&mut app, "chart-cpu");
    key(&mut app, "End");
    key(&mut app, "ArrowLeft");
    key(&mut app, "ArrowLeft");
    assert!(shows(&mut app, "4 s ago"));
    key(&mut app, "Escape");
    assert!(!shows(&mut app, "4 s ago"));

    click(&mut app, "show-history");
    assert!(shows(&mut app, "Chart data"));
    assert!(shows(&mut app, "now"));
    key(&mut app, "Escape");
    assert!(!shows(&mut app, "Chart data"));
}

#[test]
fn the_shortcut_sheet_lists_the_keys_and_holds_them_back() {
    let Some((harness, mut app)) = window() else {
        return;
    };
    click(&mut app, "row-530");
    key_with(&mut app, "/", command_modifiers());
    assert!(shows(&mut app, "Keyboard shortcuts"));
    for action in Action::ALL {
        assert!(shows(&mut app, action.title()), "{action:?}");
    }
    harness.take_commands();
    key_with(&mut app, "p", command_modifiers());
    harness.state.perform(Action::Pause);
    assert_eq!(harness.take_commands(), [], "the sheet is modal");
    key(&mut app, "Escape");
    assert!(!shows(
        &mut app,
        "Quitting always asks before it sends anything."
    ));
    key(&mut app, "ArrowDown");
    assert_eq!(
        selected_pid(&app),
        Some(531),
        "the table has the focus again"
    );
}

#[test]
fn the_theme_button_switches_between_light_and_dark() {
    let Some((_harness, mut app)) = window() else {
        return;
    };
    let before = name_of(&mut app, "toggle-theme");
    click(&mut app, "toggle-theme");
    assert_ne!(name_of(&mut app, "toggle-theme"), before);
}

#[test]
fn nothing_is_drawn_between_two_readings() {
    let Some((harness, mut app)) = window() else {
        return;
    };
    click(&mut app, "row-530");
    app.hover(Query::by_test_id("status-count")).expect("hover");
    settle(&mut app);
    assert!(!app.needs_frame());
    let drawn = app.advance_time(Duration::from_secs(30)).expect("idle");
    assert_eq!(drawn, 0, "an idle window must not draw");

    harness.state.apply(reading(151));
    let drawn = app.advance_time(Duration::from_secs(2)).expect("update");
    assert!(drawn <= 2, "one reading drew {drawn} frames");
}
