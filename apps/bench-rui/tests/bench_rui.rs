//! Headless contract tests for the benchmark app.
//!
//! The tests drive the real pipeline (Taffy layout, Parley text, wgpu
//! renderer) through `HeadlessApp` without a window, using the same view
//! construction as the native binary. They skip when no GPU adapter is
//! available, unless `CI` or `RUI_REQUIRE_GPU` is set, in which case a
//! missing adapter fails the test.
//!
//! Covered contracts:
//!
//! - The shell mounts the sidebar with four navigation buttons and the
//!   active screen; switching screens unmounts the old screen and mounts the
//!   new one.
//! - The list screen virtualizes: only the visible rows plus overscan are
//!   mounted, and filtering reduces the mounted rows to the matches.
//! - The form screen mounts exactly 30 controls, the dashboard 200 cards,
//!   the detail screen one node per generated block.
//! - The modal dialog mounts its 23 test-id nodes when open and none when
//!   closed; the animation overlay mounts 100 boxes.
//! - The content generators are deterministic and produce the documented
//!   sizes (detail text >= 5000 words, typing text 500 chars, ten filter
//!   steps, 30 form controls).

use std::time::Duration;

use bench_rui::{
    BenchState, Screen, app_view, detail_blocks, detail_word_count, filter_rows, filter_steps,
    form_controls, typing_text,
};
use rui::geom::Size;
use rui::test::{HeadlessApp, TestError};

/// Creates a headless app, or returns `None` to skip when no GPU adapter is
/// available.
fn make_app(state: BenchState) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(800.0, 600.0), 1.0, app_view(state)) {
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

/// Pumps frames until the tree is idle.
fn settle(app: &mut HeadlessApp) {
    for _ in 0..80 {
        if !app.needs_frame() {
            return;
        }
        app.advance_time(Duration::from_millis(16))
            .expect("pump frame");
    }
    panic!("tree did not settle");
}

/// Counts mounted nodes whose test id matches the predicate.
fn count_test_ids(app: &HeadlessApp, predicate: impl Fn(&str) -> bool) -> usize {
    app.tree()
        .nodes()
        .filter(|node| node.test_id().is_some_and(&predicate))
        .count()
}

/// Counts mounted nodes carrying the given data attribute.
fn count_attr(app: &HeadlessApp, name: &str) -> usize {
    app.tree()
        .nodes()
        .filter(|node| node.attributes().iter().any(|(key, _)| key == name))
        .count()
}

#[test]
fn shell_mounts_sidebar_and_active_screen() -> Result<(), TestError> {
    let state = BenchState::new(Screen::List);
    let Some(mut app) = make_app(state) else {
        return Ok(());
    };
    settle(&mut app);
    for key in ["list", "form", "dashboard", "detail"] {
        assert_eq!(
            count_test_ids(&app, |id| id == format!("nav-{key}")),
            1,
            "sidebar button nav-{key} must exist exactly once"
        );
    }
    let rows = count_attr(&app, "data-bench-row");
    assert!(rows > 0, "the list screen must mount rows");
    assert!(rows <= 40, "mounted rows must stay bounded, got {rows}");
    Ok(())
}

#[test]
fn switching_screens_unmounts_the_old_and_mounts_the_new() -> Result<(), TestError> {
    let state = BenchState::new(Screen::List);
    let Some(mut app) = make_app(state.clone()) else {
        return Ok(());
    };
    settle(&mut app);

    state.screen.set(Screen::Form);
    settle(&mut app);
    assert_eq!(
        count_attr(&app, "data-bench-row"),
        0,
        "list rows must unmount"
    );
    assert_eq!(
        count_test_ids(&app, |id| id == "form-typing"
            || id.starts_with("form-control-")),
        30,
        "the form screen must mount 30 controls"
    );

    state.screen.set(Screen::Dashboard);
    settle(&mut app);
    assert_eq!(
        count_test_ids(&app, |id| id.starts_with("card-")),
        200,
        "the dashboard must mount 200 cards"
    );
    assert_eq!(
        count_test_ids(&app, |id| id.starts_with("form-control-")
            || id == "form-typing"),
        0,
        "form controls must unmount"
    );

    state.screen.set(Screen::Detail);
    settle(&mut app);
    let blocks = detail_blocks().len();
    assert_eq!(
        count_test_ids(&app, |id| id.starts_with("detail-block-")),
        blocks,
        "the detail screen must mount one node per block"
    );
    Ok(())
}

#[test]
fn filter_reduces_the_mounted_rows_to_the_matches() -> Result<(), TestError> {
    let state = BenchState::new(Screen::List);
    let Some(mut app) = make_app(state.clone()) else {
        return Ok(());
    };
    settle(&mut app);

    state.query.set(String::from("row 9999"));
    settle(&mut app);
    assert_eq!(
        count_attr(&app, "data-bench-row"),
        1,
        "only Row 9999 matches the query"
    );
    assert_eq!(filter_rows("row 9999"), vec![9999]);

    state.query.set(String::new());
    settle(&mut app);
    let rows = count_attr(&app, "data-bench-row");
    assert!(rows > 0 && rows <= 40, "unfiltered list mounts {rows} rows");
    Ok(())
}

#[test]
fn dialog_mounts_its_content_only_when_open() -> Result<(), TestError> {
    let state = BenchState::new(Screen::List);
    let Some(mut app) = make_app(state.clone()) else {
        return Ok(());
    };
    settle(&mut app);
    let count = |app: &HeadlessApp| count_test_ids(app, |id| id.starts_with("dlg-"));
    assert_eq!(count(&app), 0, "closed dialog mounts nothing");

    state.dialog_open.set(true);
    settle(&mut app);
    // overlay, layer, panel, title, description, 15 rows, input, 2 buttons
    assert_eq!(count(&app), 23, "open dialog mounts its 23 test-id nodes");

    state.dialog_open.set(false);
    settle(&mut app);
    assert_eq!(count(&app), 0, "closed dialog unmounts everything");
    Ok(())
}

#[test]
fn animation_overlay_mounts_100_boxes() -> Result<(), TestError> {
    let state = BenchState::new(Screen::Dashboard);
    let Some(mut app) = make_app(state.clone()) else {
        return Ok(());
    };
    settle(&mut app);
    assert_eq!(count_test_ids(&app, |id| id.starts_with("anim-box-")), 0);

    state.anim_overlay.set(true);
    settle(&mut app);
    assert_eq!(
        count_test_ids(&app, |id| id.starts_with("anim-box-")),
        100,
        "the overlay must mount 100 boxes"
    );
    Ok(())
}

#[test]
fn generators_are_deterministic_and_documented_sizes() {
    let first = detail_blocks();
    let second = detail_blocks();
    assert_eq!(first, second, "the detail generator must be deterministic");
    let words = detail_word_count(&first);
    assert!(
        (5_000..=5_200).contains(&words),
        "detail text must have about 5000 words, got {words}"
    );
    eprintln!("detail text: {} blocks, {words} words", first.len());
    let text = first
        .iter()
        .map(|block| match block {
            bench_rui::Block::Heading(text) | bench_rui::Block::Paragraph(text) => text.as_str(),
        })
        .collect::<Vec<_>>()
        .join("\n");
    let checksum = text.bytes().enumerate().fold(0u64, |acc, (i, b)| {
        (acc + (i as u64 + 1) * b as u64) % 1_000_000_007
    });
    eprintln!("detail checksum: {checksum}");

    assert_eq!(
        typing_text().chars().count(),
        500,
        "typing text must be 500 chars"
    );
    assert_eq!(filter_steps().len(), 10, "filter must have ten steps");
    assert_eq!(
        filter_steps().last().map(String::as_str),
        Some("row 123456")
    );
    assert_eq!(form_controls().len(), 30, "form must have 30 controls");
    assert_eq!(
        filter_rows("").len(),
        10_000,
        "empty query matches all rows"
    );
}
