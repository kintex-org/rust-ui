//! Headless interaction tests for the notes-api example app.
//!
//! The tests drive the real pipeline through `HeadlessApp` against a
//! [`FakeApi`] whose jobs the test runs manually, so every response arrives
//! exactly when the test decides. Time-driven behavior (the search debounce)
//! is advanced explicitly through the virtual clock.

mod support;

use std::time::Duration;

use notes_api::{ApiError, ListState, Note, Page};
use rui::AccessRole;
use rui::test::Query;
use support::Harness;

/// A page with the given titles, page 1, matching `total`.
fn page(titles: &[&str], total: usize) -> Page<Note> {
    let items = titles
        .iter()
        .enumerate()
        .map(|(index, title)| Note::new((index + 1) as u64, *title, "Text", false))
        .collect();
    Page::new(items, 1, 20, total)
}

/// Starts the initial load, mounts the app, and delivers the first page.
fn loaded_app(titles: &[&str]) -> Option<(Harness, rui::test::HeadlessApp)> {
    let harness = support::harness();
    harness.fake.push_list(Ok(page(titles, titles.len())));
    harness.state.refresh();
    let mut app = support::app(&harness.state)?;
    harness.run_all_jobs();
    app.advance_time(Duration::ZERO).expect("frame");
    Some((harness, app))
}

#[test]
fn loading_then_data() {
    let harness = support::harness();
    harness.fake.push_list(Ok(page(&["Alpha", "Beta"], 2)));
    harness.state.refresh();
    let Some(mut app) = support::app(&harness.state) else {
        return;
    };
    // The request is in flight: the skeleton shows, no rows yet.
    assert_eq!(
        app.query(&Query::by_test_id("list-skeleton"))
            .unwrap()
            .len(),
        1,
        "the skeleton shows while loading"
    );
    assert_eq!(
        app.query(&Query::by_test_id("note-row-1")).unwrap().len(),
        0,
        "no rows before the response"
    );
    assert_eq!(harness.pending_jobs(), 1, "one request is in flight");

    harness.run_all_jobs();
    app.advance_time(Duration::ZERO).expect("frame");
    assert_eq!(
        app.query(&Query::by_test_id("list-skeleton"))
            .unwrap()
            .len(),
        0,
        "the skeleton is gone"
    );
    assert_eq!(
        app.query(&Query::by_test_id("note-row-1")).unwrap().len(),
        1,
        "the first row shows"
    );
    assert_eq!(
        app.query(&Query::by_test_id("note-row-2")).unwrap().len(),
        1,
        "the second row shows"
    );
    assert_eq!(harness.state.list_state.get_untracked(), ListState::Ready);
}

#[test]
fn error_then_retry_then_data() {
    let harness = support::harness();
    harness.fake.push_list(Err(ApiError::Status(500)));
    harness.state.refresh();
    let Some(mut app) = support::app(&harness.state) else {
        return;
    };
    harness.run_all_jobs();
    app.advance_time(Duration::ZERO).expect("frame");
    assert_eq!(
        app.query(&Query::by_test_id("list-error")).unwrap().len(),
        1,
        "the error state shows"
    );
    assert_eq!(
        app.query(&Query::by_test_id("offline-badge"))
            .unwrap()
            .len(),
        1,
        "the offline badge shows"
    );

    // Retry succeeds this time.
    harness.fake.push_list(Ok(page(&["Alpha"], 1)));
    app.click(Query::by_test_id("list-retry")).expect("retry");
    assert_eq!(harness.pending_jobs(), 1, "the retry started a request");
    harness.run_all_jobs();
    app.advance_time(Duration::ZERO).expect("frame");
    assert_eq!(
        app.query(&Query::by_test_id("list-error")).unwrap().len(),
        0,
        "the error state is gone"
    );
    assert_eq!(
        app.query(&Query::by_test_id("note-row-1")).unwrap().len(),
        1,
        "the row shows after the retry"
    );
    assert_eq!(
        app.query(&Query::by_test_id("offline-badge"))
            .unwrap()
            .len(),
        0,
        "the offline badge is gone"
    );
}

#[test]
fn search_debounces_and_drops_stale_responses() {
    let Some((harness, mut app)) = loaded_app(&["Alpha", "Beta"]) else {
        return;
    };
    app.click(Query::by_test_id("search"))
        .expect("focus search");

    // Typing alone must not start a request before the debounce elapses.
    app.type_text("a").expect("type");
    assert_eq!(
        harness.pending_jobs(),
        0,
        "no request before the debounce elapses"
    );
    app.advance_time(Duration::from_millis(200)).expect("wait");
    assert_eq!(harness.pending_jobs(), 0, "still no request after 200 ms");

    // The debounce fires and starts the request for "a".
    app.advance_time(Duration::from_millis(100)).expect("wait");
    assert_eq!(harness.pending_jobs(), 1, "the debounced request started");

    // Typing more reschedules the debounce; the second request supersedes
    // the first.
    app.type_text("b").expect("type");
    app.advance_time(Duration::from_millis(300)).expect("wait");
    assert_eq!(harness.pending_jobs(), 2, "the second request started");

    // The newer response arrives first, the stale one last; only the newer
    // one may reach the list. The fake answers in execution order.
    harness.fake.push_list(Ok(page(&["ab-match"], 1)));
    harness.fake.push_list(Ok(page(&["a-match"], 1)));
    harness.run_newest_job();
    harness.run_oldest_job();
    app.advance_time(Duration::ZERO).expect("frame");
    assert_eq!(
        app.query(&Query::by_text("ab-match")).unwrap().len(),
        1,
        "the newer response wins"
    );
    assert_eq!(
        app.query(&Query::by_text("a-match")).unwrap().len(),
        0,
        "the stale response is dropped"
    );
    assert_eq!(
        harness.state.query.get_untracked(),
        "ab",
        "the committed query is the newest"
    );
}

#[test]
fn pagination_loads_the_next_page() {
    let harness = support::harness();
    // Two pages of two items each, three notes in total.
    harness.fake.push_list(Ok(Page::new(
        vec![
            Note::new(3, "Gamma", "", false),
            Note::new(2, "Beta", "", false),
        ],
        1,
        2,
        3,
    )));
    harness.fake.push_list(Ok(Page::new(
        vec![Note::new(1, "Alpha", "", false)],
        2,
        2,
        3,
    )));
    harness.state.refresh();
    let Some(mut app) = support::app(&harness.state) else {
        return;
    };
    harness.run_all_jobs();
    app.advance_time(Duration::ZERO).expect("frame");
    assert_eq!(
        app.query(&Query::by_test_id("note-row-3")).unwrap().len(),
        1,
        "the first page shows"
    );
    assert_eq!(
        app.query(&Query::by_test_id("note-row-1")).unwrap().len(),
        0,
        "the second page is not loaded yet"
    );
    assert_eq!(
        app.query(&Query::by_test_id("load-more")).unwrap().len(),
        1,
        "the load-more button shows"
    );

    app.click(Query::by_test_id("load-more"))
        .expect("load more");
    assert_eq!(harness.pending_jobs(), 1, "the next page was requested");
    harness.run_all_jobs();
    app.advance_time(Duration::ZERO).expect("frame");
    assert_eq!(
        app.query(&Query::by_test_id("note-row-1")).unwrap().len(),
        1,
        "the second page is appended"
    );
    assert_eq!(
        app.query(&Query::by_test_id("load-more")).unwrap().len(),
        0,
        "no more pages exist"
    );
    assert_eq!(
        app.query(&Query::by_test_id("list-count")).unwrap().len(),
        1,
        "the count shows"
    );
}

#[test]
fn scrolling_to_the_list_end_loads_the_next_page() {
    let harness = support::harness();
    // Page 1 fills more than the viewport; 40 notes exist in total.
    let first: Vec<Note> = (1..=20)
        .map(|id| Note::new(id, format!("Note {id}"), "", false))
        .collect();
    let second: Vec<Note> = (21..=40)
        .map(|id| Note::new(id, format!("Note {id}"), "", false))
        .collect();
    harness.fake.push_list(Ok(Page::new(first, 1, 20, 40)));
    harness.fake.push_list(Ok(Page::new(second, 2, 20, 40)));
    harness.state.refresh();
    let Some(mut app) = support::app(&harness.state) else {
        return;
    };
    harness.run_all_jobs();
    app.advance_time(Duration::ZERO).expect("frame");
    assert_eq!(
        app.query(&Query::by_test_id("note-row-1")).unwrap().len(),
        1,
        "the first page shows"
    );
    assert_eq!(
        harness.pending_jobs(),
        0,
        "no request before the user scrolls"
    );

    // Scrolling to the very end starts the next page without a click.
    app.scroll(Query::by_test_id("note-list"), 0.0, 10_000.0)
        .expect("scroll to end");
    app.advance_time(Duration::ZERO).expect("frame");
    assert_eq!(
        harness.pending_jobs(),
        1,
        "scrolling to the end requested the next page"
    );

    // Scrolling again while the request is in flight must not duplicate it.
    app.scroll(Query::by_test_id("note-list"), 0.0, 10_000.0)
        .expect("scroll again");
    app.advance_time(Duration::ZERO).expect("frame");
    assert_eq!(
        harness.pending_jobs(),
        1,
        "no duplicate request while the page loads"
    );

    // The response appends the page below the viewport; the scroll offset
    // stays where the user left it.
    let list = app
        .query_one(&Query::by_test_id("note-list"))
        .expect("list");
    let offset_before = app.tree().scroll_offset(list.node_id());
    assert!(offset_before.y > 0.0, "the list actually scrolled");
    harness.run_all_jobs();
    app.advance_time(Duration::ZERO).expect("frame");
    assert_eq!(
        app.query(&Query::by_test_id("note-row-21")).unwrap().len(),
        1,
        "the second page is appended"
    );
    let offset_after = app.tree().scroll_offset(list.node_id());
    assert_eq!(
        offset_before, offset_after,
        "appending the page does not move the scroll position"
    );
    assert_eq!(
        harness.pending_jobs(),
        0,
        "no further request once every page is loaded"
    );
    assert_eq!(
        app.query(&Query::by_test_id("load-more")).unwrap().len(),
        0,
        "the footer button disappears when no page is left"
    );
}

#[test]
fn detail_loads_the_selected_note() {
    let Some((harness, mut app)) = loaded_app(&["Alpha"]) else {
        return;
    };
    assert_eq!(
        app.query(&Query::by_test_id("detail-empty")).unwrap().len(),
        1,
        "no note is selected initially"
    );

    app.click(Query::by_test_id("note-row-1"))
        .expect("select note");
    assert_eq!(
        harness.pending_jobs(),
        1,
        "selecting started the detail request"
    );
    assert_eq!(
        app.query(&Query::by_test_id("detail-loading"))
            .unwrap()
            .len(),
        1,
        "the detail loading state shows"
    );

    harness
        .fake
        .push_get(Ok(Note::new(1, "Alpha", "The text", false)));
    harness.run_all_jobs();
    app.advance_time(Duration::ZERO).expect("frame");
    assert_eq!(
        app.query(&Query::by_test_id("detail-note")).unwrap().len(),
        1,
        "the detail shows the note"
    );
    assert_eq!(
        app.query(&Query::by_text("The text")).unwrap().len(),
        1,
        "the body shows"
    );
}

#[test]
fn detail_error_retries() {
    let Some((harness, mut app)) = loaded_app(&["Alpha"]) else {
        return;
    };
    app.click(Query::by_test_id("note-row-1"))
        .expect("select note");
    harness.fake.push_get(Err(ApiError::Status(404)));
    harness.run_all_jobs();
    app.advance_time(Duration::ZERO).expect("frame");
    assert_eq!(
        app.query(&Query::by_test_id("detail-error")).unwrap().len(),
        1,
        "the detail error state shows"
    );

    harness
        .fake
        .push_get(Ok(Note::new(1, "Alpha", "The text", false)));
    app.click(Query::by_test_id("detail-retry"))
        .expect("retry detail");
    harness.run_all_jobs();
    app.advance_time(Duration::ZERO).expect("frame");
    assert_eq!(
        app.query(&Query::by_test_id("detail-note")).unwrap().len(),
        1,
        "the retry loaded the note"
    );
}

#[test]
fn create_is_optimistic_and_rolls_back_on_error() {
    let Some((harness, mut app)) = loaded_app(&["Alpha"]) else {
        return;
    };
    app.click(Query::by_test_id("new-note"))
        .expect("open editor");
    assert_eq!(
        app.query(&Query::by_test_id("editor-content"))
            .unwrap()
            .len(),
        1,
        "the editor dialog opens"
    );
    app.click(Query::by_test_id("editor-title"))
        .expect("focus title");
    app.type_text("New").expect("type title");

    harness.fake.push_create(Err(ApiError::Timeout));
    app.click(Query::by_test_id("editor-save")).expect("save");
    // The optimistic note is in the list immediately, the dialog closed.
    assert_eq!(
        app.query(&Query::by_test_id("editor-content"))
            .unwrap()
            .len(),
        0,
        "the dialog closed"
    );
    assert_eq!(
        app.query(&Query::by_text("New")).unwrap().len(),
        1,
        "the optimistic note shows"
    );

    harness.run_all_jobs();
    app.advance_time(Duration::ZERO).expect("frame");
    assert_eq!(
        app.query(&Query::by_text("New")).unwrap().len(),
        0,
        "the rollback removed the note"
    );
    assert_eq!(
        app.query(&Query::by_role(AccessRole::Alert)).unwrap().len(),
        1,
        "the error toast shows"
    );
    assert_eq!(
        app.query(&Query::by_test_id("offline-badge"))
            .unwrap()
            .len(),
        1,
        "the offline badge shows"
    );
}

#[test]
fn create_replaces_the_optimistic_note_on_success() {
    let Some((harness, mut app)) = loaded_app(&["Alpha"]) else {
        return;
    };
    app.click(Query::by_test_id("new-note"))
        .expect("open editor");
    app.click(Query::by_test_id("editor-title"))
        .expect("focus title");
    app.type_text("New").expect("type title");
    harness
        .fake
        .push_create(Ok(Note::new(99, "New", "", false)));
    app.click(Query::by_test_id("editor-save")).expect("save");
    harness.run_all_jobs();
    app.advance_time(Duration::ZERO).expect("frame");
    assert_eq!(
        app.query(&Query::by_test_id("note-row-99")).unwrap().len(),
        1,
        "the server note replaced the optimistic one"
    );
}

#[test]
fn create_with_empty_title_shows_a_validation_error() {
    let Some((_harness, mut app)) = loaded_app(&["Alpha"]) else {
        return;
    };
    app.click(Query::by_test_id("new-note"))
        .expect("open editor");
    app.click(Query::by_test_id("editor-save")).expect("save");
    assert_eq!(
        app.query(&Query::by_test_id("editor-content"))
            .unwrap()
            .len(),
        1,
        "the dialog stays open"
    );
    assert_eq!(
        app.query(&Query::by_text("The title must not be empty."))
            .unwrap()
            .len(),
        1,
        "the validation message shows"
    );
}

#[test]
fn delete_requires_confirmation() {
    let Some((harness, mut app)) = loaded_app(&["Alpha"]) else {
        return;
    };
    app.click(Query::by_test_id("note-row-1"))
        .expect("select note");
    harness.fake.push_get(Ok(Note::new(1, "Alpha", "", false)));
    harness.run_all_jobs();
    app.advance_time(Duration::ZERO).expect("frame");

    // Delete opens the confirmation; Cancel keeps the note.
    app.key("Delete").expect("delete key");
    assert_eq!(
        app.query(&Query::by_test_id("delete-content"))
            .unwrap()
            .len(),
        1,
        "the confirmation opens"
    );
    app.click(Query::by_test_id("delete-cancel"))
        .expect("cancel");
    // The dialog buttons transition their colors; the closed dialog leaves the
    // tree (and returns focus to the app root) once the transition finished.
    app.advance_time(Duration::from_millis(400))
        .expect("transitions finish");
    assert_eq!(
        app.query(&Query::by_test_id("delete-content"))
            .unwrap()
            .len(),
        0,
        "cancel closed the dialog"
    );
    assert_eq!(
        app.query(&Query::by_test_id("note-row-1")).unwrap().len(),
        1,
        "the note is still there"
    );

    // Confirming deletes the note after the response arrives.
    app.key("Delete").expect("delete key");
    harness.fake.push_delete(Ok(()));
    app.click(Query::by_test_id("delete-confirm"))
        .expect("confirm");
    assert_eq!(harness.pending_jobs(), 1, "the delete was requested");
    harness.run_all_jobs();
    app.advance_time(Duration::ZERO).expect("frame");
    assert_eq!(
        app.query(&Query::by_test_id("note-row-1")).unwrap().len(),
        0,
        "the note is gone"
    );
    assert_eq!(
        app.query(&Query::by_test_id("detail-empty")).unwrap().len(),
        1,
        "the selection was cleared"
    );
}

#[test]
fn keyboard_shortcuts_work() {
    let Some((_harness, mut app)) = loaded_app(&["Alpha"]) else {
        return;
    };
    // Cmd/Ctrl+N opens the create dialog.
    app.key_with("n", support::command_modifiers())
        .expect("new shortcut");
    assert_eq!(
        app.query(&Query::by_test_id("editor-content"))
            .unwrap()
            .len(),
        1,
        "Cmd/Ctrl+N opens the editor"
    );
    app.key("Escape").expect("escape");
    assert_eq!(
        app.query(&Query::by_test_id("editor-content"))
            .unwrap()
            .len(),
        0,
        "Escape closes the editor"
    );

    // Cmd/Ctrl+F focuses the search field.
    app.key_with("f", support::command_modifiers())
        .expect("focus shortcut");
    assert!(
        app.query_one(&Query::by_test_id("search"))
            .expect("search field")
            .focused,
        "Cmd/Ctrl+F focuses the search field"
    );

    // Delete inside the search field edits the text instead of deleting the
    // selected note: the field consumed the key.
    app.type_text("Alpha").expect("type");
    app.key("Delete").expect("delete in field");
    assert_eq!(
        app.query(&Query::by_test_id("delete-content"))
            .unwrap()
            .len(),
        0,
        "Delete while typing does not open the confirmation"
    );
}

#[test]
fn status_bar_counts_requests_and_latency() {
    let Some((harness, mut app)) = loaded_app(&["Alpha"]) else {
        return;
    };
    assert_eq!(
        app.query(&Query::by_text("Requests: 1")).unwrap().len(),
        1,
        "one request counted"
    );
    assert_eq!(
        app.query(&Query::by_test_id("status-latency"))
            .unwrap()
            .len(),
        1,
        "the latency shows"
    );

    // A second request (the detail load) increments the count.
    app.click(Query::by_test_id("note-row-1"))
        .expect("select note");
    harness.fake.push_get(Ok(Note::new(1, "Alpha", "", false)));
    harness.run_all_jobs();
    app.advance_time(Duration::ZERO).expect("frame");
    assert_eq!(
        app.query(&Query::by_text("Requests: 2")).unwrap().len(),
        1,
        "two requests counted"
    );
}

#[test]
fn theme_toggle_switches_the_classes() {
    let Some((_harness, mut app)) = loaded_app(&["Alpha"]) else {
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
    app.click(Query::by_test_id("toggle-theme"))
        .expect("toggle");
    app.advance_time(Duration::ZERO).expect("frame");
    let dark = app
        .tree()
        .node(root_id)
        .expect("root node")
        .computed_style()
        .background_color;
    assert_ne!(light, dark, "the background follows the theme toggle");
}

/// Loading the next page appends a row without rebuilding the existing
/// ones: the content closure depends only on the content kind, so the `For`
/// keys keep their nodes.
#[test]
fn load_more_keeps_the_existing_rows() {
    let harness = support::harness();
    harness.fake.push_list(Ok(Page::new(
        vec![Note::new(2, "Beta", "Text", false)],
        1,
        1,
        2,
    )));
    harness.fake.push_list(Ok(Page::new(
        vec![Note::new(1, "Alpha", "Text", false)],
        2,
        1,
        2,
    )));
    harness.state.refresh();
    let Some(mut app) = support::app(&harness.state) else {
        return;
    };
    harness.run_all_jobs();
    app.advance_time(Duration::ZERO).expect("frame");
    let first_node = app
        .query_one(&Query::by_test_id("note-row-2"))
        .expect("first row")
        .node_id();

    app.click(Query::by_test_id("load-more"))
        .expect("load more");
    harness.run_all_jobs();
    app.advance_time(Duration::ZERO).expect("frame");
    let first = app
        .query_one(&Query::by_test_id("note-row-2"))
        .expect("first row after load more");
    assert_eq!(first.node_id(), first_node, "the first row keeps its node");
    assert_eq!(
        app.query(&Query::by_test_id("note-row-1"))
            .expect("query rows")
            .len(),
        1,
        "the loaded page appended a row"
    );
}

/// Saving a note updates its row in place: the row reads the title and
/// preview reactively from the notes signal and keeps its node.
#[test]
fn saving_a_note_updates_its_row_in_place() {
    let Some((harness, mut app)) = loaded_app(&["Alpha"]) else {
        return;
    };
    let row_node = app
        .query_one(&Query::by_test_id("note-row-1"))
        .expect("row")
        .node_id();

    // Save through the state, as the edit dialog does.
    harness.state.open_edit(1);
    harness.state.update_draft(|editor| {
        editor.title = String::from("Beta");
        editor.body = String::from("New text");
    });
    harness
        .fake
        .push_update(Ok(Note::new(1, "Beta", "New text", false)));
    harness.state.submit_editor();
    harness.run_all_jobs();
    app.advance_time(Duration::ZERO).expect("frame");

    let row = app
        .query_one(&Query::by_test_id("note-row-1"))
        .expect("row after save");
    assert_eq!(row.node_id(), row_node, "the row keeps its node");
    assert_eq!(
        app.query(&Query::by_text("Beta"))
            .expect("query title")
            .len(),
        1,
        "the row shows the new title"
    );
    assert_eq!(
        app.query(&Query::by_text("New text"))
            .expect("query preview")
            .len(),
        1,
        "the row shows the new preview"
    );
    assert_eq!(
        app.query(&Query::by_text("Alpha"))
            .expect("query title")
            .len(),
        0,
        "the old title is gone"
    );
}

/// Deleting a note removes only its row; the other rows keep their nodes.
#[test]
fn delete_removes_only_the_deleted_row() {
    let Some((harness, mut app)) = loaded_app(&["Alpha", "Beta"]) else {
        return;
    };
    let keep_node = app
        .query_one(&Query::by_test_id("note-row-2"))
        .expect("second row")
        .node_id();

    // Confirm the delete directly on the state; the dialog flow is covered
    // by delete_requires_confirmation.
    harness.state.confirm_delete.set(Some(1));
    harness.fake.push_delete(Ok(()));
    harness.state.confirm_delete();
    harness.run_all_jobs();
    app.advance_time(Duration::ZERO).expect("frame");

    assert_eq!(
        app.query(&Query::by_test_id("note-row-1"))
            .expect("query rows")
            .len(),
        0,
        "the deleted row is gone"
    );
    let kept = app
        .query_one(&Query::by_test_id("note-row-2"))
        .expect("second row after delete");
    assert_eq!(kept.node_id(), keep_node, "the other row keeps its node");
}
