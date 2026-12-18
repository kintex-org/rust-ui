//! Performance-shape test for the virtualized thread list: the stress test
//! project contributes 10,000 deterministically generated threads, and
//! scrolling must keep only the visible window mounted.

mod support;

use agent_desktop::{AppState, STRESS_THREAD_COUNT};
use rui::prelude::*;
use rui::test::Query;

/// Counts the mounted thread rows by their test id prefix.
fn mounted_rows(app: &rui::test::HeadlessApp) -> usize {
    app.tree()
        .nodes()
        .filter(|node| {
            node.test_id()
                .is_some_and(|test_id| test_id.starts_with("thread-row-"))
        })
        .count()
}

#[test]
fn stress_list_mounts_only_the_visible_window() {
    let state = AppState::new();
    let Some(mut app) = support::app(&state) else {
        return;
    };
    app.click(Query::by_test_id("project-row-4"))
        .expect("select stress project");
    assert_eq!(
        state.current_threads.get_untracked().len(),
        STRESS_THREAD_COUNT,
        "the stress project lists 10,000 threads"
    );

    let mounted = mounted_rows(&app);
    assert!(mounted > 0, "some rows are mounted");
    assert!(
        mounted < 100,
        "only the visible window is mounted, got {mounted} rows for {STRESS_THREAD_COUNT} threads"
    );

    let setsize = app.tree().nodes().any(|node| {
        node.attributes()
            .iter()
            .any(|(name, value)| name.as_ref() == "aria-setsize" && value.as_ref() == "10000")
    });
    assert!(
        setsize,
        "rows announce the full set size through aria-setsize"
    );
}

#[test]
fn scrolling_the_stress_list_keeps_the_window_small() {
    let state = AppState::new();
    let Some(mut app) = support::app(&state) else {
        return;
    };
    app.click(Query::by_test_id("project-row-4"))
        .expect("select stress project");
    let before = mounted_rows(&app);

    let list = Query::by_role(AccessRole::List).name("Threads");
    app.scroll(list, 0.0, 5_000.0).expect("scroll down");
    let after = mounted_rows(&app);
    assert!(
        after < 100,
        "the mounted window stays small while scrolling, got {after} rows"
    );

    let scrolled_far = app.tree().nodes().any(|node| {
        node.test_id().is_some_and(|test_id| {
            test_id
                .strip_prefix("thread-row-")
                .and_then(|rest| rest.parse::<u64>().ok())
                .is_some_and(|id| id >= 10_100)
        })
    });
    assert!(
        scrolled_far,
        "rows far down the list are mounted after scrolling (before: {before}, after: {after})"
    );

    app.scroll(
        Query::by_role(AccessRole::List).name("Threads"),
        0.0,
        -5_000.0,
    )
    .expect("scroll back up");
    let back = mounted_rows(&app);
    assert!(back < 100, "scrolling back keeps the window small");
    assert!(
        app.query(&Query::by_test_id("thread-row-10000"))
            .unwrap()
            .len()
            == 1,
        "the first stress thread is mounted again after scrolling back"
    );
}
