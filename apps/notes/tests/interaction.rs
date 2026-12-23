//! What a user does, driven through the headless window.

mod support;

use std::time::Duration;

use rui::AccessRole;
use rui::events::{
    InputEvent, Key, KeyEvent, KeyState, Modifiers, MouseButton, NamedKey, PointerEvent,
    PointerPhase,
};
use rui::test::{HeadlessApp, Query, TestError};
use support::{Jobs, WELCOME, click, open, open_with, sample, settle, text_of, tree_row};

/// The primary modifier of the platform.
fn primary() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers {
            meta: true,
            ..Modifiers::default()
        }
    } else {
        Modifiers {
            control: true,
            ..Modifiers::default()
        }
    }
}

fn editor_value(app: &mut HeadlessApp) -> Result<String, TestError> {
    let editors = app.query(&Query::by_test_id("editor"))?;
    Ok(editors
        .into_iter()
        .find(|editor| editor.bounds.size.width > 0.0)
        .and_then(|editor| editor.value)
        .unwrap_or_default())
}

#[test]
fn create_type_search_and_reopen() -> Result<(), TestError> {
    let fs = sample();
    let (mut app, state) = open(fs.clone());
    app.key_with("n", primary())?;
    settle(&mut app);
    app.type_text("Garden")?;
    app.key("Enter")?;
    settle(&mut app);
    assert_eq!(fs.content("Garden.md").as_deref(), Some(&b""[..]));

    app.type_text("Plant the peonies in März")?;
    assert_eq!(text_of(&mut app, "save-state")?, "Unsaved");
    settle(&mut app);
    assert_eq!(text_of(&mut app, "save-state")?, "Saved");
    assert_eq!(
        fs.content("Garden.md").as_deref(),
        Some("Plant the peonies in März".as_bytes())
    );

    app.key_with(
        "f",
        Modifiers {
            shift: true,
            ..primary()
        },
    )?;
    settle(&mut app);
    app.type_text("peonies märz")?;
    settle(&mut app);
    assert!(text_of(&mut app, "search-summary")?.ends_with("1 note"));

    // A new window on the same files finds the note again.
    drop(app);
    drop(state);
    let (mut app, _state) = open(fs);
    app.key_with("p", primary())?;
    settle(&mut app);
    app.type_text("gard")?;
    settle(&mut app);
    app.key("Enter")?;
    settle(&mut app);
    assert_eq!(editor_value(&mut app)?, "Plant the peonies in März");
    Ok(())
}

#[test]
fn the_tree_works_with_the_keyboard() -> Result<(), TestError> {
    let fs = sample();
    let (mut app, _state) = open(fs.clone());
    click(&mut app, tree_row("journal"))?;
    app.key("ArrowDown")?;
    app.key("ArrowDown")?;
    app.key("ArrowRight")?;
    settle(&mut app);
    assert!(!app.query(&tree_row("Project plan"))?.is_empty());
    app.key("ArrowRight")?;
    app.key("ArrowDown")?;
    app.key("Enter")?;
    settle(&mut app);
    assert!(editor_value(&mut app)?.starts_with("# Project plan"));

    click(&mut app, tree_row("Ideas"))?;
    click(&mut app, Query::by_test_id("tree"))?;
    app.key("Delete")?;
    settle(&mut app);
    click(&mut app, Query::by_test_id("confirm-trash"))?;
    assert_eq!(fs.content("Ideas.md"), None);
    assert!(fs.content(".trash/Ideas.md").is_some());
    Ok(())
}

#[test]
fn ticking_a_task_writes_the_source() -> Result<(), TestError> {
    let fs = sample();
    let (mut app, state) = open(fs.clone());
    click(&mut app, tree_row("Welcome"))?;
    state.menu("show-preview");
    settle(&mut app);
    let boxes = app.query(&Query::by_role(AccessRole::Checkbox))?;
    assert_eq!(boxes.len(), 3);
    let second = boxes[1].bounds;
    app.click(rui::geom::Point::new(
        second.origin.x + second.size.width / 2.0,
        second.origin.y + second.size.height / 2.0,
    ))?;
    settle(&mut app);
    assert_eq!(
        fs.content("Welcome.md").as_deref(),
        Some(
            WELCOME
                .replace("- [ ] Write the plan", "- [x] Write the plan")
                .as_bytes()
        )
    );
    Ok(())
}

#[test]
fn wikilinks_open_notes_and_create_missing_ones() -> Result<(), TestError> {
    let fs = sample().with_file("Start.md", "[[Project plan]] and [[Brand new]]");
    let (mut app, state) = open(fs.clone());
    click(&mut app, tree_row("Start"))?;
    state.menu("show-preview");
    settle(&mut app);
    click(
        &mut app,
        Query::by_role(AccessRole::Link).name("Project plan"),
    )?;
    assert_eq!(text_of(&mut app, "note-path")?, "work/Project plan.md");
    assert_eq!(text_of(&mut app, "backlink-count")?, "2 backlinks");
    click(&mut app, Query::by_role(AccessRole::Tab).name("Start"))?;
    click(&mut app, Query::by_role(AccessRole::Link).name("Brand new"))?;
    assert!(fs.content("Brand new.md").is_some());
    Ok(())
}

#[test]
fn an_outside_change_during_editing_asks_which_version_wins() -> Result<(), TestError> {
    for (choice, note, copy) in [
        ("keep-mine", "mine Ideas", None),
        ("load-theirs", "theirs", None),
        ("save-copy", "theirs", Some("mine Ideas")),
    ] {
        let fs = sample().with_file("Ideas.md", "Ideas");
        let (mut app, _state) = open(fs.clone());
        click(&mut app, tree_row("Ideas"))?;
        app.key_with("Home", primary())?;
        app.type_text("mine ")?;
        fs.write("Ideas.md", "theirs");
        app.advance_time(Duration::from_secs(1))?;
        settle(&mut app);
        assert_eq!(fs.content("Ideas.md").as_deref(), Some(&b"theirs"[..]));
        assert!(!app.query(&Query::by_test_id(choice))?.is_empty());
        click(&mut app, Query::by_test_id(choice))?;
        assert_eq!(
            fs.content("Ideas.md").as_deref(),
            Some(note.as_bytes()),
            "{choice}"
        );
        assert_eq!(editor_value(&mut app)?, note, "{choice}");
        assert_eq!(
            fs.content("Ideas (my version).md").as_deref(),
            copy.map(str::as_bytes),
            "{choice}"
        );
        assert_eq!(text_of(&mut app, "save-state")?, "Saved");
    }
    Ok(())
}

#[test]
fn coming_back_to_the_window_picks_up_changes() -> Result<(), TestError> {
    let fs = sample();
    let (mut app, _state) = open(fs.clone());
    click(&mut app, tree_row("Ideas"))?;
    app.input(InputEvent::Window(rui::events::WindowEvent::Focused(false)))?;
    fs.write("Ideas.md", "changed elsewhere");
    fs.write("Another.md", "new file");
    app.input(InputEvent::Window(rui::events::WindowEvent::Focused(true)))?;
    settle(&mut app);
    assert_eq!(editor_value(&mut app)?, "changed elsewhere");
    assert!(!app.query(&tree_row("Another"))?.is_empty());
    Ok(())
}

#[test]
fn a_failed_save_keeps_the_text_and_blocks_closing() -> Result<(), TestError> {
    let fs = sample().with_file("Ideas.md", "Ideas");
    let (mut app, state) = open(fs.clone());
    click(&mut app, tree_row("Ideas"))?;
    app.key_with("End", primary())?;
    fs.set_broken(true);
    app.type_text("!")?;
    settle(&mut app);
    assert_eq!(text_of(&mut app, "save-state")?, "Save failed");
    assert!(!state.close_requested());
    settle(&mut app);
    assert!(!app.query(&Query::by_test_id("quit-anyway"))?.is_empty());
    click(&mut app, Query::by_test_id("cancel"))?;
    fs.set_broken(false);
    assert!(state.close_requested());
    assert_eq!(fs.content("Ideas.md").as_deref(), Some(&b"Ideas!"[..]));
    Ok(())
}

#[test]
fn closing_writes_edits_that_still_wait() -> Result<(), TestError> {
    let fs = sample().with_file("Ideas.md", "a\r\nb");
    let (mut app, state) = open(fs.clone());
    click(&mut app, tree_row("Ideas"))?;
    app.key_with("End", primary())?;
    app.type_text("c")?;
    assert!(state.close_requested());
    assert_eq!(fs.content("Ideas.md").as_deref(), Some(&b"a\r\nbc"[..]));
    Ok(())
}

#[test]
fn dropped_files_become_notes() -> Result<(), TestError> {
    let fs = sample().with_external("/elsewhere/Über uns.txt", "Hallo");
    let (mut app, _state) = open(fs.clone());
    app.input(InputEvent::FileDrop(rui::events::FileDropEvent::Dropped {
        paths: vec!["/elsewhere/Über uns.txt".into()],
        position: rui::geom::Point::new(600.0, 300.0),
    }))?;
    settle(&mut app);
    assert_eq!(
        fs.content("Über uns.md").as_deref(),
        Some("Hallo".as_bytes())
    );
    assert_eq!(text_of(&mut app, "note-path")?, "Über uns.md");
    Ok(())
}

#[test]
fn rename_and_move_keep_the_open_tab() -> Result<(), TestError> {
    let fs = sample();
    let (mut app, _state) = open(fs.clone());
    click(&mut app, tree_row("Ideas"))?;
    app.input(InputEvent::Key(KeyEvent::new(
        Key::Named(NamedKey::F2),
        KeyState::Pressed,
    )))?;
    settle(&mut app);
    app.key_with("a", primary())?;
    app.type_text("Welcome")?;
    app.key("Enter")?;
    settle(&mut app);
    assert!(text_of(&mut app, "name-error")?.contains("already exists"));
    app.key_with("a", primary())?;
    app.type_text("Plans")?;
    app.key("Enter")?;
    settle(&mut app);
    assert!(fs.content("Plans.md").is_some());
    assert_eq!(text_of(&mut app, "note-path")?, "Plans.md");

    app.key_with("k", primary())?;
    settle(&mut app);
    app.type_text("move")?;
    app.key("Enter")?;
    settle(&mut app);
    app.type_text("jour")?;
    app.key("Enter")?;
    settle(&mut app);
    assert!(fs.content("journal/Plans.md").is_some());
    assert_eq!(text_of(&mut app, "note-path")?, "journal/Plans.md");
    Ok(())
}

#[test]
fn large_notes_open_read_only_and_are_never_written() -> Result<(), TestError> {
    let text = "a line of text\n".repeat(6_000);
    let fs = sample().with_file("Big.md", text.as_str());
    let (mut app, state) = open(fs.clone());
    click(&mut app, tree_row("Big"))?;
    assert_eq!(text_of(&mut app, "save-state")?, "Read-only");
    assert!(!app.query(&Query::by_test_id("notice"))?.is_empty());
    assert!(app.query(&Query::by_test_id("editor"))?.is_empty());
    app.type_text("x")?;
    state.menu("show-split");
    settle(&mut app);
    assert!(state.close_requested());
    assert_eq!(fs.content("Big.md").as_deref(), Some(text.as_bytes()));
    Ok(())
}

#[test]
fn a_late_search_result_is_dropped() -> Result<(), TestError> {
    let jobs = Jobs::default();
    let (mut app, _state) = open_with(sample(), jobs.runner(), false);
    jobs.run(&mut app);
    app.key_with(
        "f",
        Modifiers {
            shift: true,
            ..primary()
        },
    )?;
    settle(&mut app);
    app.type_text("cold")?;
    settle(&mut app);
    let first = jobs.len();
    app.type_text("zzz")?;
    settle(&mut app);
    assert!(jobs.len() > first);
    jobs.run(&mut app);
    assert_eq!(app.query(&Query::by_role(AccessRole::Option))?.len(), 0);
    Ok(())
}

#[test]
fn long_notes_are_previewed_only_on_their_own() -> Result<(), TestError> {
    let text = "## Part\n\n- [ ] a task in a long note\n\n".repeat(800);
    let fs = sample().with_file("Long.md", text.as_str());
    let (mut app, state) = open(fs);
    click(&mut app, tree_row("Long"))?;
    state.menu("show-split");
    settle(&mut app);
    let boxes = Query::by_role(AccessRole::Checkbox);
    assert!(app.query(&boxes)?.is_empty());
    state.menu("show-preview");
    settle(&mut app);
    assert!(!app.query(&boxes)?.is_empty());
    Ok(())
}

#[test]
fn the_context_menu_and_backlinks_act_on_their_note() -> Result<(), TestError> {
    let fs = sample();
    let (mut app, _state) = open(fs.clone());
    let row = app.query_one(&tree_row("Ideas"))?.bounds;
    let center = rui::geom::Point::new(row.origin.x + 40.0, row.origin.y + 14.0);
    for phase in [PointerPhase::Down, PointerPhase::Up] {
        app.input(InputEvent::Pointer(PointerEvent {
            button: Some(MouseButton::Right),
            ..PointerEvent::new(phase, center)
        }))?;
    }
    settle(&mut app);
    click(
        &mut app,
        Query::by_role(AccessRole::MenuItem).name("Rename"),
    )?;
    app.key_with("a", primary())?;
    app.type_text("Thoughts")?;
    app.key("Enter")?;
    settle(&mut app);
    assert!(fs.content("Thoughts.md").is_some());

    click(&mut app, tree_row("Welcome"))?;
    click(&mut app, Query::by_test_id("backlink-count"))?;
    click(&mut app, Query::by_test_id("backlink"))?;
    assert_eq!(text_of(&mut app, "note-path")?, "work/Project plan.md");
    Ok(())
}

#[test]
fn a_search_hit_opens_with_the_match_selected() -> Result<(), TestError> {
    let (mut app, _state) = open(sample());
    app.key_with(
        "f",
        Modifiers {
            shift: true,
            ..primary()
        },
    )?;
    settle(&mut app);
    app.type_text("wolken")?;
    settle(&mut app);
    app.key("Enter")?;
    settle(&mut app);
    assert_eq!(text_of(&mut app, "note-path")?, "journal/2026-12-01.md");
    let editor = app.query_one(&Query::by_test_id("editor"))?;
    assert!(editor.focused);
    let (start, end) = editor.text_selection.expect("selection");
    let value = editor.value.unwrap_or_default();
    assert_eq!(&value[start.min(end)..start.max(end)], "Wolken");
    Ok(())
}

#[test]
fn tabs_close_and_cycle_with_the_keyboard() -> Result<(), TestError> {
    let (mut app, state) = open(sample());
    click(&mut app, tree_row("Ideas"))?;
    click(&mut app, tree_row("Welcome"))?;
    app.key_with(
        "[",
        Modifiers {
            shift: true,
            ..primary()
        },
    )?;
    settle(&mut app);
    assert_eq!(text_of(&mut app, "note-path")?, "Ideas.md");
    app.key_with("w", primary())?;
    settle(&mut app);
    assert_eq!(text_of(&mut app, "note-path")?, "Welcome.md");
    click(&mut app, Query::by_test_id("tab-close"))?;
    assert!(!app.query(&Query::by_test_id("nothing-open"))?.is_empty());
    assert!(state.menu("close-tab"), "with no tab the window closes");
    Ok(())
}

#[test]
fn a_note_deleted_elsewhere_can_be_saved_again() -> Result<(), TestError> {
    let fs = sample().with_file("Ideas.md", "Ideas");
    let (mut app, _state) = open(fs.clone());
    click(&mut app, tree_row("Ideas"))?;
    app.key_with("End", primary())?;
    app.type_text(" kept")?;
    fs.remove("Ideas.md");
    settle(&mut app);
    assert_eq!(fs.content("Ideas.md"), None);
    assert!(!app.query(&Query::by_test_id("notice"))?.is_empty());
    click(
        &mut app,
        Query::by_role(AccessRole::Button).name("Save it again"),
    )?;
    assert_eq!(fs.content("Ideas.md").as_deref(), Some(&b"Ideas kept"[..]));
    Ok(())
}
