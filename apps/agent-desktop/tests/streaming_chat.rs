//! Deterministic headless contract tests for the streaming chat scenario.

mod support;

use std::time::Duration;

use agent_desktop::scenario::{
    ANSWER_MESSAGE_ID, MESSAGE_COUNT, Scenario, ScenarioSession, schedule_demo,
};
use agent_desktop::state::AppState;
use rui::AccessRole;
use rui::geom::Point;
use rui::test::{HeadlessApp, Query};
use rui::tree::NodeId;

fn settle(app: &mut HeadlessApp) {
    // The app keeps detached component fragments dirty, so `needs_frame` is
    // not a reliable quiescence signal here; pump enough frames for the
    // measured rows and streaming Markdown effects to settle.
    for _ in 0..6 {
        app.advance_time(Duration::from_millis(16))
            .expect("pump frame");
    }
}

fn advance(app: &mut HeadlessApp) {
    app.advance_time(Duration::from_millis(16)).expect("frame");
    settle(app);
}

fn list_query() -> Query {
    Query::by_role(AccessRole::List).name("Messages")
}

fn list_node(app: &mut HeadlessApp) -> NodeId {
    app.query_one(&list_query())
        .expect("message list")
        .node_id()
}

fn descendants(app: &HeadlessApp, root: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        out.push(id);
        if let Some(node) = app.tree().node(id) {
            stack.extend(node.children().iter().copied().rev());
        }
    }
    out
}

fn chat_mounted_rows(app: &mut HeadlessApp) -> usize {
    let root = list_node(app);
    let ids = descendants(app, root);
    ids.into_iter()
        .filter(|id| {
            app.tree().node(*id).is_some_and(|node| {
                node.attributes()
                    .iter()
                    .any(|(name, _)| name.as_ref() == "data-virtual-list-row")
            })
        })
        .count()
}

fn message_nodes(app: &HeadlessApp) -> Vec<(u64, NodeId)> {
    app.tree()
        .nodes()
        .filter_map(|node| {
            let id = node
                .test_id()?
                .strip_prefix("message-")?
                .parse::<u64>()
                .ok()?;
            Some((id, node.id()))
        })
        .collect()
}

fn message_node(app: &HeadlessApp, id: u64) -> Option<NodeId> {
    app.tree()
        .nodes()
        .find(|node| node.test_id() == Some(&format!("message-{id}")))
        .map(|node| node.id())
}

/// Top of every mounted message row relative to the list viewport.
fn visible_tops(app: &mut HeadlessApp) -> Vec<(u64, f32)> {
    let root = list_node(app);
    let handle = app.tree().handle();
    let list = app.tree().node(root).expect("list node");
    let list_top = list.bounds().origin.y;
    let list_height = list.bounds().size.height;
    let mut rows: Vec<(u64, f32)> = message_nodes(app)
        .into_iter()
        .filter_map(|(id, node_id)| {
            let bounds = handle.bounds(node_id)?;
            let top = bounds.origin.y - list_top;
            let bottom = top + bounds.size.height;
            (bottom > 0.0 && top < list_height).then_some((id, top))
        })
        .collect();
    rows.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));
    rows
}

fn handle(session: &ScenarioSession) -> rui::primitives::virtual_list::VirtualListHandle {
    session
        .state
        .list_handle
        .borrow()
        .clone()
        .expect("list handle is set on mount")
}

fn offset(app: &mut HeadlessApp) -> f32 {
    let root = list_node(app);
    app.tree().scroll_offset(root).y
}

fn last_row_bottom_gap(app: &mut HeadlessApp) -> f32 {
    let root = list_node(app);
    let handle = app.tree().handle();
    let list = app.tree().node(root).expect("list node").bounds();
    let last_id = message_node(app, ANSWER_MESSAGE_ID).expect("answer row");
    let last = handle.bounds(last_id).expect("laid out answer row");
    list.origin.y + list.size.height - (last.origin.y + last.size.height)
}

#[test]
fn scenario_size_determinism_and_chunk_boundaries() {
    let long = Scenario::long();
    let again = Scenario::long();
    assert_eq!(long.message_count(), MESSAGE_COUNT);
    assert_eq!(long.answer(), again.answer());
    assert_eq!(long.chunks(), again.chunks());
    assert!(long.answer_words() >= 5_000);
    assert!(long.answer().matches("```").count() >= 4);
    assert_eq!(long.chunks().concat(), long.answer());
    let ids: Vec<u64> = long.messages().into_iter().map(|m| m.id).collect();
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), MESSAGE_COUNT);
    assert_eq!(*ids.last().unwrap(), ANSWER_MESSAGE_ID);
    assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));

    let short = Scenario::short();
    assert!(short.answer_words() < long.answer_words());
    assert!(short.answer().contains("```"));
}

#[test]
fn scenario_streaming_append_finish_reset() {
    let session = ScenarioSession::short();
    let Some(mut app) = support::app(&session.state) else {
        return;
    };
    settle(&mut app);
    let root = list_node(&mut app);
    assert!(app.tree().node(root).is_some());
    assert_eq!(session.state.messages.get_untracked().len(), MESSAGE_COUNT);
    assert_eq!(session.state.message_markdown(ANSWER_MESSAGE_ID), "");

    assert_eq!(session.append(), Some(0));
    advance(&mut app);
    assert_eq!(
        session.state.message_markdown(ANSWER_MESSAGE_ID),
        session.scenario().chunks()[0]
    );
    assert!(!session.state.message_markdown(ANSWER_MESSAGE_ID).is_empty());

    while session.append().is_some() {}
    advance(&mut app);
    assert_eq!(
        session.state.message_markdown(ANSWER_MESSAGE_ID),
        session.scenario().answer()
    );
    assert!(session.is_streaming());
    session.finish();
    advance(&mut app);
    assert!(!session.is_streaming());
    assert_eq!(session.shown_words(), session.scenario().answer_words());
    assert_eq!(session.append(), None);

    session.reset();
    advance(&mut app);
    assert_eq!(session.chunk_index(), 0);
    assert_eq!(session.shown_words(), 0);
    assert!(session.is_streaming());
    assert_eq!(session.state.message_markdown(ANSWER_MESSAGE_ID), "");
}

#[test]
fn scenario_mounts_bounded_rows_and_keeps_unchanged_node_ids() {
    let session = ScenarioSession::long();
    let Some(mut app) = support::app(&session.state) else {
        return;
    };
    settle(&mut app);
    let mounted = chat_mounted_rows(&mut app);
    assert!(mounted > 0, "rows are mounted");
    assert!(
        mounted < 60,
        "1,000 messages mount only the visible window, got {mounted}"
    );
    let total_nodes = app.tree().nodes().count();
    assert!(
        total_nodes < 5_000,
        "the 1,000-message chat keeps the tree small, got {total_nodes} nodes"
    );

    let before = message_nodes(&app);
    assert!(before.len() >= 2);
    assert_eq!(session.append(), Some(0));
    advance(&mut app);
    let after = message_nodes(&app);
    let common = before
        .iter()
        .filter(|(id, _)| after.iter().any(|(other, _)| other == id))
        .count();
    assert!(common > 0, "unchanged rows stay in the mounted window");
    for (id, node_id) in before {
        if let Some(other) = after.iter().find(|(other, _)| *other == id) {
            assert_eq!(other.1, node_id, "row {id} keeps its NodeId");
        }
    }
}

#[test]
fn streaming_growth_stays_at_the_end_while_following() {
    let session = ScenarioSession::long();
    let Some(mut app) = support::app(&session.state) else {
        return;
    };
    settle(&mut app);
    let list_handle = handle(&session);
    assert!(list_handle.following().get_untracked());
    assert!(list_handle.at_end().get_untracked());
    let gap = last_row_bottom_gap(&mut app);
    assert!(gap.abs() < 2.0, "initial end gap {gap}");

    for _ in 0..24 {
        assert!(session.append().is_some());
        advance(&mut app);
        assert!(
            list_handle.following().get_untracked(),
            "still following while streaming"
        );
        assert!(list_handle.at_end().get_untracked());
        let gap = last_row_bottom_gap(&mut app);
        assert!(
            gap.abs() < 3.0,
            "answer stays at the end, bottom gap {gap} on chunk {}",
            session.chunk_index()
        );
    }
}

#[test]
fn scrolling_up_releases_following_without_a_jump_and_resumes() {
    let session = ScenarioSession::long();
    let Some(mut app) = support::app(&session.state) else {
        return;
    };
    settle(&mut app);
    let list_handle = handle(&session);

    app.scroll(list_query(), 0.0, -120.0).expect("scroll up");
    settle(&mut app);
    assert!(!list_handle.following().get_untracked());
    assert!(!list_handle.at_end().get_untracked());
    let before = visible_tops(&mut app);
    let offset_before = offset(&mut app);

    assert!(session.append().is_some());
    advance(&mut app);
    assert!(!list_handle.following().get_untracked());
    let after = visible_tops(&mut app);
    let mut compared = 0;
    for (id, top) in &before {
        if let Some((_, new_top)) = after.iter().find(|(other, _)| other == id) {
            assert!(
                (new_top - top).abs() < 1.0,
                "row {id} jumped from {top} to {new_top} on a later chunk"
            );
            compared += 1;
        }
    }
    assert!(compared > 0, "the visible rows stay comparable");
    assert!(
        (offset(&mut app) - offset_before).abs() < 1.0,
        "a released list keeps its offset while the answer grows offscreen"
    );

    // Scrolling down to the end resumes following.
    app.scroll(list_query(), 0.0, 100_000.0)
        .expect("scroll to end");
    settle(&mut app);
    assert!(list_handle.following().get_untracked());
    assert!(list_handle.at_end().get_untracked());
}

#[test]
fn jump_to_latest_restores_following_and_status_is_accessible() {
    let session = ScenarioSession::long();
    let Some(mut app) = support::app(&session.state) else {
        return;
    };
    settle(&mut app);
    let list_handle = handle(&session);
    let status = app
        .query_one(&Query::by_test_id("chat-follow-status"))
        .expect("follow status");
    assert_eq!(status.role, AccessRole::Status);
    assert_eq!(status.name.as_deref(), Some("Following end"));
    assert_eq!(
        app.query(&Query::by_test_id("jump-to-latest"))
            .unwrap()
            .len(),
        0,
        "jump action is hidden at the end"
    );

    app.scroll(list_query(), 0.0, -400.0).expect("scroll up");
    settle(&mut app);
    assert!(!list_handle.following().get_untracked());
    let status = app
        .query_one(&Query::by_test_id("chat-follow-status"))
        .expect("paused status");
    assert_eq!(status.name.as_deref(), Some("Paused above end"));
    app.query_one(&Query::by_test_id("jump-to-latest"))
        .expect("jump action appears when paused");

    app.click(Query::by_test_id("jump-to-latest"))
        .expect("jump to latest");
    settle(&mut app);
    assert!(list_handle.following().get_untracked());
    assert!(list_handle.at_end().get_untracked());
    assert!(
        app.query(&Query::by_test_id("jump-to-latest"))
            .unwrap()
            .is_empty(),
        "jump action hides again at the end"
    );
    let status = app
        .query_one(&Query::by_test_id("chat-follow-status"))
        .expect("following status");
    assert_eq!(status.name.as_deref(), Some("Following end"));
    let gap = last_row_bottom_gap(&mut app);
    assert!(gap.abs() < 2.0, "jump reached the latest row, gap {gap}");
}

#[test]
fn markdown_answer_renders_headings_and_fenced_code() {
    let session = ScenarioSession::short();
    let Some(mut app) = support::app(&session.state) else {
        return;
    };
    settle(&mut app);
    session.finish();
    advance(&mut app);
    assert!(
        !app.query(&Query::by_role(AccessRole::Heading))
            .unwrap()
            .is_empty(),
        "headings render through the markdown item"
    );
    assert!(
        !app.query(&Query::by_test_id("code-block-copy"))
            .unwrap()
            .is_empty(),
        "fenced blocks render through the CodeBlock dependency"
    );
    let has_highlight = app.tree().nodes().any(|node| {
        node.classes()
            .iter()
            .any(|class| class.source().contains("text-code-keyword"))
    });
    assert!(has_highlight, "code blocks use the shared highlighter");
    let text: String = app
        .tree()
        .nodes()
        .filter_map(|node| match node.kind() {
            rui::tree::NodeKind::Text { content } => Some(content.get()),
            _ => None,
        })
        .collect();
    assert!(
        text.contains("Section 1:"),
        "answer text is visible: {text}"
    );
}

#[test]
fn streaming_markdown_keeps_unchanged_block_nodes() {
    let session = ScenarioSession::long();
    let Some(mut app) = support::app(&session.state) else {
        return;
    };
    settle(&mut app);
    for _ in 0..4 {
        assert!(session.append().is_some());
        advance(&mut app);
    }
    let blocks = |app: &HeadlessApp| -> Vec<(String, NodeId)> {
        let Some(root) = message_node(app, ANSWER_MESSAGE_ID) else {
            return Vec::new();
        };
        descendants(app, root)
            .into_iter()
            .filter_map(|node_id| {
                let node = app.tree().node(node_id)?;
                let id = node
                    .attributes()
                    .into_iter()
                    .find(|(name, _)| name.as_ref() == "data-block-id")?
                    .1
                    .into_owned();
                Some((id, node.id()))
            })
            .collect()
    };
    let before = blocks(&app);
    assert!(before.len() >= 2, "the streamed answer has parsed blocks");
    assert!(session.append().is_some());
    advance(&mut app);
    let after = blocks(&app);
    let mut kept = 0;
    for (block_id, node_id) in &before {
        if let Some((_, other)) = after.iter().find(|(id, _)| id == block_id) {
            assert_eq!(other, node_id, "unchanged block {block_id} keeps its node");
            kept += 1;
        }
    }
    assert!(kept > 0, "unchanged blocks stay mounted while streaming");
}

#[test]
fn text_selection_works_in_markdown_messages() {
    let state = AppState::new();
    let Some(mut app) = support::app(&state) else {
        return;
    };
    settle(&mut app);
    let rich: Vec<rui::geom::Rect> = app
        .tree()
        .nodes()
        .filter(|node| matches!(node.kind(), rui::tree::NodeKind::RichText))
        .map(|node| node.bounds())
        .collect();
    let paragraph = rich
        .iter()
        .copied()
        .find(|rect| rect.size.width > 40.0 && rect.size.height > 8.0)
        .expect("a markdown paragraph");
    let start = Point::new(paragraph.left() + 1.0, paragraph.center().y);
    let end = Point::new(paragraph.right() - 1.0, paragraph.center().y);
    app.drag(start, end).expect("drag select");
    app.advance_time(Duration::ZERO).expect("selection frame");
    let selected = app.tree().selected_text().expect("selected text");
    assert!(!selected.trim().is_empty(), "selected: {selected:?}");
    use rui::events::Modifiers;
    let command = Modifiers {
        meta: cfg!(target_os = "macos"),
        control: !cfg!(target_os = "macos"),
        ..Modifiers::NONE
    };
    app.key_with("c", command).expect("copy selection");
    assert_eq!(
        app.tree().clipboard().read().as_deref(),
        Some(selected.as_str())
    );
}

#[test]
fn schedule_demo_reset_and_finish_invalidate_pending_callbacks() {
    let session = ScenarioSession::short();
    let Some(mut app) = support::app(&session.state) else {
        return;
    };
    app.advance_time(Duration::ZERO).expect("initial frame");
    let tree = app.tree().handle();

    schedule_demo(&session, &tree);
    tree.request_frame();
    app.advance_time(Duration::from_millis(16))
        .expect("first demo tick");
    assert_eq!(session.chunk_index(), 1);

    session.reset();
    app.advance_time(Duration::from_millis(64))
        .expect("stale demo ticks");
    assert_eq!(session.chunk_index(), 0);
    assert!(session.is_streaming());
    assert_eq!(session.state.message_markdown(ANSWER_MESSAGE_ID), "");

    schedule_demo(&session, &tree);
    tree.request_frame();
    app.advance_time(Duration::from_millis(16))
        .expect("tick after reset");
    assert_eq!(session.chunk_index(), 1);
    session.finish();
    app.advance_time(Duration::from_millis(128))
        .expect("stale ticks after finish");
    assert!(!session.is_streaming());
    assert_eq!(session.chunk_index(), session.scenario().chunk_count());
    assert_eq!(
        session.state.message_markdown(ANSWER_MESSAGE_ID),
        session.scenario().answer()
    );

    session.reset();
    schedule_demo(&session, &tree);
    tree.request_frame();
    let chunks = session.scenario().chunk_count();
    for _ in 0..chunks {
        app.advance_time(Duration::from_millis(16))
            .expect("chunk tick");
    }
    assert_eq!(session.chunk_index(), chunks);
    assert!(session.is_streaming(), "the finish timer is still pending");
    session.reset();
    app.advance_time(Duration::from_millis(64))
        .expect("stale finish tick");
    assert_eq!(session.chunk_index(), 0);
    assert!(session.is_streaming());
    assert_eq!(session.state.message_markdown(ANSWER_MESSAGE_ID), "");
}

#[test]
fn scenario_composer_send_still_works() {
    let session = ScenarioSession::short();
    let Some(mut app) = support::app(&session.state) else {
        return;
    };
    settle(&mut app);
    app.click(Query::by_test_id("composer"))
        .expect("focus composer");
    app.type_text("Follow-up").expect("type");
    app.click(Query::by_test_id("send")).expect("send");
    assert_eq!(
        session.state.messages.get_untracked().len(),
        MESSAGE_COUNT + 2,
        "the composer appends user and agent messages"
    );
    assert_eq!(session.state.draft.get_untracked(), "");
}

#[test]
#[ignore = "rough wall-clock check; run with `cargo test --release -p agent-desktop --test streaming_chat -- --ignored --nocapture`"]
fn streaming_append_frame_time_rough_check() {
    use std::time::Instant;
    let session = ScenarioSession::long();
    let Some(mut app) = support::app(&session.state) else {
        return;
    };
    settle(&mut app);
    let mut early = Vec::new();
    let mut late = Vec::new();
    let chunks = session.scenario().chunk_count();
    for index in 0..chunks.min(80) {
        let start = Instant::now();
        assert!(session.append().is_some());
        settle(&mut app);
        let elapsed = start.elapsed();
        if index < 4 {
            early.push(elapsed);
        } else if index + 4 >= chunks.min(80) {
            late.push(elapsed);
        }
    }
    let mean = |values: &[Duration]| -> Duration {
        values.iter().sum::<Duration>() / values.len().max(1) as u32
    };
    eprintln!(
        "streaming append early {:?}, late {:?}",
        mean(&early),
        mean(&late)
    );
    assert!(
        mean(&late) < Duration::from_millis(250),
        "rough budget: late streaming frame under 250 ms"
    );
}
