//! Integration tests for the parley-backed text editor.

use rui_core::geom::Point;
use rui_core::traits::{
    Affinity, CursorMovement, DeleteGranularity, Preedit, SelectionMode, TextEditor, TextSystem,
};
use rui_text::ParleyTextSystem;

fn editor() -> Box<dyn TextEditor> {
    let mut text = ParleyTextSystem::without_system_fonts();
    text.create_editor()
}

fn preedit(text: &str, cursor: Option<std::ops::Range<usize>>) -> Option<Preedit> {
    Some(Preedit {
        text: text.to_string(),
        cursor,
    })
}

#[test]
fn insert_text_appends_at_caret_and_collapses_selection() {
    let mut editor = editor();
    editor.insert_text("hello");
    assert_eq!(editor.text(), "hello");
    assert_eq!(editor.selection().focus, 5);
    assert!(editor.selection().is_collapsed());
    editor.insert_text(" world");
    assert_eq!(editor.text(), "hello world");
}

#[test]
fn insert_replaces_the_selection() {
    let mut editor = editor();
    editor.insert_text("hello world");
    editor.set_selection(rui_core::traits::TextSelection::new(0, 5));
    editor.insert_text("goodbye");
    assert_eq!(editor.text(), "goodbye world");
    assert_eq!(editor.selection().focus, 7);
}

#[test]
fn character_movement_stops_at_buffer_ends() {
    let mut editor = editor();
    editor.insert_text("ab");
    editor.move_cursor(CursorMovement::CharacterLeft, false);
    editor.move_cursor(CursorMovement::CharacterLeft, false);
    assert_eq!(editor.selection().focus, 0);
    editor.move_cursor(CursorMovement::CharacterLeft, false);
    assert_eq!(editor.selection().focus, 0);
    editor.move_cursor(CursorMovement::DocumentEnd, false);
    assert_eq!(editor.selection().focus, 2);
    editor.move_cursor(CursorMovement::CharacterRight, false);
    assert_eq!(editor.selection().focus, 2);
}

#[test]
fn character_movement_steps_over_grapheme_clusters() {
    let mut editor = editor();
    // "e" + combining acute accent is one grapheme cluster (2 chars, 3 bytes).
    editor.insert_text("e\u{301}x");
    assert_eq!(editor.text().len(), 4);
    editor.move_cursor(CursorMovement::DocumentStart, false);
    editor.move_cursor(CursorMovement::CharacterRight, false);
    assert_eq!(editor.selection().focus, 3, "cluster moves as one unit");
    editor.move_cursor(CursorMovement::CharacterRight, false);
    assert_eq!(editor.selection().focus, 4);
    editor.move_cursor(CursorMovement::CharacterLeft, false);
    assert_eq!(editor.selection().focus, 3);
    editor.move_cursor(CursorMovement::CharacterLeft, false);
    assert_eq!(editor.selection().focus, 0);
}

#[test]
fn backspace_deletes_whole_grapheme_clusters() {
    let mut editor = editor();
    editor.insert_text("e\u{301}");
    editor.delete_backward(DeleteGranularity::Character);
    assert_eq!(editor.text(), "");
    // Emoji with modifier is one cluster as well.
    editor.insert_text("a\u{1F44D}\u{1F3FD}b");
    editor.move_cursor(CursorMovement::CharacterLeft, false);
    editor.delete_backward(DeleteGranularity::Character);
    assert_eq!(editor.text(), "ab");
}

#[test]
fn word_movement_jumps_between_words() {
    let mut editor = editor();
    editor.insert_text("hello beautiful world");
    editor.move_cursor(CursorMovement::WordLeft, false);
    assert_eq!(editor.selection().focus, 16, "start of 'world'");
    editor.move_cursor(CursorMovement::WordLeft, false);
    assert_eq!(editor.selection().focus, 6, "start of 'beautiful'");
    editor.move_cursor(CursorMovement::WordRight, false);
    assert_eq!(editor.selection().focus, 15, "end of 'beautiful'");
    editor.move_cursor(CursorMovement::DocumentStart, false);
    editor.move_cursor(CursorMovement::WordRight, false);
    assert!(editor.selection().focus >= 5);
}

#[test]
fn word_deletion_removes_to_word_boundaries() {
    let mut editor = editor();
    editor.insert_text("hello world");
    editor.delete_backward(DeleteGranularity::Word);
    assert_eq!(editor.text(), "hello ");
    editor.delete_backward(DeleteGranularity::Word);
    assert_eq!(editor.text(), "");
    editor.insert_text("one two");
    editor.move_cursor(CursorMovement::DocumentStart, false);
    editor.delete_forward(DeleteGranularity::Word);
    assert_eq!(
        editor.text(),
        "two",
        "forward word delete removes the trailing space"
    );
}

#[test]
fn line_movement_and_deletion_work_on_visual_lines() {
    let mut editor = editor();
    editor.insert_text("aaa bbb ccc");
    editor.set_width(Some(60.0));
    let layout = editor.layout().expect("layout");
    assert!(
        layout.lines().len() >= 2,
        "narrow width must wrap into several lines"
    );
    editor.move_cursor(CursorMovement::DocumentEnd, false);
    editor.move_cursor(CursorMovement::LineStart, false);
    let start = editor.selection().focus;
    editor.move_cursor(CursorMovement::LineEnd, false);
    assert!(editor.selection().focus >= start);
    editor.delete_backward(DeleteGranularity::Line);
    assert!(!editor.text().contains("ccc") || editor.text().len() < "aaa bbb ccc".len());
}

#[test]
fn up_down_move_between_visual_lines() {
    let mut editor = editor();
    editor.insert_text("one\ntwo\nthree");
    editor.move_cursor(CursorMovement::DocumentEnd, false);
    editor.move_cursor(CursorMovement::Up, false);
    let up = editor.selection().focus;
    assert!(up < "one\ntwo\nthree".len());
    editor.move_cursor(CursorMovement::Down, false);
    assert_eq!(editor.selection().focus, "one\ntwo\nthree".len());
}

#[test]
fn extend_selection_grows_from_the_anchor() {
    let mut editor = editor();
    editor.insert_text("hello world");
    editor.move_cursor(CursorMovement::DocumentStart, false);
    editor.move_cursor(CursorMovement::WordRight, true);
    let selection = editor.selection();
    assert_eq!(selection.anchor, 0);
    assert!(selection.focus >= 5);
    assert_eq!(editor.selected_text(), "hello");
}

#[test]
fn select_all_selects_the_whole_buffer() {
    let mut editor = editor();
    editor.insert_text("hello world");
    editor.select_all();
    assert_eq!(editor.selected_text(), "hello world");
    assert_eq!(editor.selection().anchor, 0);
    assert_eq!(editor.selection().focus, 11);
}

#[test]
fn select_at_point_moves_caret_and_selects_words_and_lines() {
    let mut editor = editor();
    editor.insert_text("hello world");
    let layout = editor.layout().expect("layout");
    let caret = layout
        .caret_rect(6, Affinity::Downstream)
        .expect("caret rect for byte 6");
    let point = Point::new(caret.left() + 1.0, caret.top() + 1.0);
    editor.select_at(point, SelectionMode::Simple);
    assert_eq!(editor.selection().focus, 6);
    assert!(editor.selection().is_collapsed());

    editor.select_at(point, SelectionMode::Word);
    assert_eq!(editor.selected_text(), "world");

    editor.select_at(point, SelectionMode::Line);
    assert_eq!(editor.selected_text(), "hello world");
}

#[test]
fn typing_groups_merge_and_movement_breaks_them() {
    let mut editor = editor();
    for ch in "hello".chars() {
        editor.insert_text(&ch.to_string());
    }
    editor.undo();
    assert_eq!(editor.text(), "", "one undo removes the whole typing group");
    editor.redo();
    assert_eq!(editor.text(), "hello");

    editor.move_cursor(CursorMovement::CharacterLeft, false);
    editor.insert_text("X");
    editor.undo();
    assert_eq!(editor.text(), "hello", "movement started a new group");
    editor.undo();
    assert_eq!(editor.text(), "");
}

#[test]
fn deletes_group_separately_from_inserts() {
    let mut editor = editor();
    editor.insert_text("abc");
    editor.delete_backward(DeleteGranularity::Character);
    editor.delete_backward(DeleteGranularity::Character);
    assert_eq!(editor.text(), "a");
    editor.undo();
    assert_eq!(
        editor.text(),
        "abc",
        "consecutive deletes merge into one group"
    );
    editor.undo();
    assert_eq!(editor.text(), "");
    editor.redo();
    editor.redo();
    assert_eq!(editor.text(), "a");
}

#[test]
fn undo_redo_restores_selection() {
    let mut editor = editor();
    editor.insert_text("hello");
    editor.set_selection(rui_core::traits::TextSelection::new(1, 4));
    editor.insert_text("X");
    assert_eq!(editor.text(), "hXo");
    editor.undo();
    assert_eq!(editor.text(), "hello");
    assert_eq!(editor.selection().anchor, 1);
    assert_eq!(editor.selection().focus, 4);
}

#[test]
fn set_text_clamps_selection_and_clears_preedit_and_undo() {
    let mut editor = editor();
    editor.insert_text("draft");
    editor.set_preedit(preedit("に", Some(3..3)));
    editor.set_text("fresh");
    assert_eq!(editor.text(), "fresh");
    assert!(editor.preedit().is_none());
    editor.undo();
    assert_eq!(editor.text(), "fresh", "set_text clears the undo history");
}

#[test]
fn set_text_keeps_a_fitting_selection_and_clamps_an_overflowing_one() {
    let mut editor = editor();
    editor.insert_text("hello world");
    editor.set_selection(rui_core::traits::TextSelection::new(1, 4));
    editor.set_text("hello there");
    assert_eq!(
        editor.selection(),
        rui_core::traits::TextSelection::new(1, 4),
        "a selection that still fits is preserved"
    );
    editor.set_text("hi");
    assert_eq!(
        editor.selection(),
        rui_core::traits::TextSelection::new(1, 2),
        "offsets beyond the new text clamp to its end"
    );
}

#[test]
fn preedit_is_excluded_from_text_and_undo() {
    let mut editor = editor();
    editor.insert_text("ab");
    editor.set_preedit(preedit("に", Some(3..3)));
    assert_eq!(editor.text(), "ab", "preedit is not committed text");
    assert_eq!(editor.preedit().map(|p| p.text.as_str()), Some("に"));
    editor.set_preedit(preedit("にほ", Some(6..6)));
    assert_eq!(editor.text(), "ab");
    // Committing replaces the preedit with the committed string.
    editor.set_preedit(None);
    editor.insert_text("日本");
    assert_eq!(editor.text(), "ab日本");
    editor.undo();
    assert_eq!(editor.text(), "ab", "the commit is one undo group");
    editor.undo();
    assert_eq!(editor.text(), "");
}

#[test]
fn preedit_cancel_removes_the_composition() {
    let mut editor = editor();
    editor.insert_text("ab");
    editor.set_preedit(preedit("に", Some(3..3)));
    editor.set_preedit(None);
    assert_eq!(editor.text(), "ab");
    assert!(editor.preedit().is_none());
    assert!(editor.selection().is_collapsed());
}

#[test]
fn no_undo_entry_is_recorded_during_preedit() {
    let mut editor = editor();
    editor.insert_text("ab");
    editor.set_preedit(preedit("に", Some(3..3)));
    // Deletes during composition (DeleteSurrounding) must not create groups.
    editor.delete_backward(DeleteGranularity::Character);
    editor.set_preedit(None);
    editor.undo();
    assert_eq!(editor.text(), "", "only the initial typing group is undone");
}

#[test]
fn dead_key_sequence_commits_composed_character() {
    let mut editor = editor();
    // Simulated dead key: preedit shows the accent, commit produces "ê".
    editor.set_preedit(preedit("^", Some(1..1)));
    assert_eq!(editor.text(), "");
    editor.set_preedit(None);
    editor.insert_text("ê");
    assert_eq!(editor.text(), "ê");
    editor.delete_backward(DeleteGranularity::Character);
    assert_eq!(editor.text(), "");
}

#[test]
fn preedit_is_underlined_in_the_layout() {
    let mut editor = editor();
    editor.insert_text("ab");
    assert!(editor.layout().unwrap().decorations().is_empty());
    editor.set_preedit(preedit("に", Some(3..3)));
    assert!(
        !editor.layout().unwrap().decorations().is_empty(),
        "the IME preedit carries an underline decoration"
    );
    editor.set_preedit(None);
    assert!(
        editor.layout().unwrap().decorations().is_empty(),
        "the underline disappears once the composition ends"
    );
}

#[test]
fn bidi_text_moves_by_visual_clusters() {
    let mut editor = editor();
    // Mixed LTR/RTL: visual order differs from logical order. The visual line
    // end of this text is represented by byte 3 (downstream affinity), so the
    // byte-offset sequence is not monotonic; it is deterministic for parley.
    editor.insert_text("ab אב גד");
    editor.move_cursor(CursorMovement::DocumentStart, false);
    let mut right = vec![editor.selection().focus];
    for _ in 0..16 {
        editor.move_cursor(CursorMovement::CharacterRight, false);
        let focus = editor.selection().focus;
        if focus == *right.last().unwrap() {
            break;
        }
        right.push(focus);
    }
    assert_eq!(
        right,
        vec![0, 1, 2, 3, 10, 8, 7, 5, 3],
        "visual right movement traverses the RTL run in reverse logical order"
    );
    for &offset in &right {
        assert!(editor.text().is_char_boundary(offset));
    }
    // Moving left from the visual end returns to the start through byte 12.
    let mut left = vec![editor.selection().focus];
    for _ in 0..16 {
        editor.move_cursor(CursorMovement::CharacterLeft, false);
        let focus = editor.selection().focus;
        if focus == *left.last().unwrap() {
            break;
        }
        left.push(focus);
    }
    assert_eq!(left, vec![3, 5, 7, 8, 10, 12, 2, 1, 0]);
}

#[test]
fn obscured_mode_shapes_replacement_characters() {
    let mut editor = editor();
    editor.set_obscured(true);
    assert!(editor.is_obscured());
    editor.insert_text("abc");
    assert_eq!(editor.text(), "abc", "text keeps the real characters");
    // Selection offsets index the obscured buffer: 3 bullets à 3 bytes.
    assert_eq!(editor.selection().focus, 9);
    let layout = editor.layout().expect("layout");
    let runs = layout.glyph_runs();
    let glyphs: usize = runs.iter().map(|run| run.glyphs.len()).sum();
    assert_eq!(glyphs, 3, "one glyph per obscured character");
    editor.delete_backward(DeleteGranularity::Character);
    assert_eq!(editor.text(), "ab");
    editor.undo();
    assert_eq!(editor.text(), "abc");
    editor.set_obscured(false);
    assert!(!editor.is_obscured());
    assert_eq!(
        editor.selection().focus,
        3,
        "offsets return to the real domain"
    );
}

#[test]
fn obscured_mode_replaces_selection_with_real_text() {
    let mut editor = editor();
    editor.set_obscured(true);
    editor.insert_text("secret");
    editor.select_all();
    editor.insert_text("xy");
    assert_eq!(editor.text(), "xy");
    editor.undo();
    assert_eq!(editor.text(), "secret");
}

#[test]
fn obscured_mode_never_reveals_the_preedit() {
    let mut editor = editor();
    editor.set_obscured(true);
    editor.insert_text("ab");
    // Two committed bullets occupy 6 buffer bytes. A real preedit "xy"
    // would add 2 bytes; replacement characters add 6, so the buffer-domain
    // selection proves the preedit is obscured as well.
    editor.set_preedit(preedit("xy", Some(2..2)));
    assert_eq!(editor.text(), "ab", "the preedit stays uncommitted");
    assert_eq!(
        editor.selection().focus,
        12,
        "the preedit shapes as replacement characters"
    );
    editor.set_preedit(None);
    editor.insert_text("に");
    assert_eq!(editor.text(), "abに");
    editor.delete_backward(DeleteGranularity::Character);
    assert_eq!(editor.text(), "ab");
}

#[test]
fn empty_editor_reports_a_layout_with_a_caret() {
    let editor = editor();
    let layout = editor.layout().expect("empty editor layouts");
    let caret = layout.caret_rect(0, Affinity::Downstream);
    assert!(caret.is_some(), "an empty focused editor shows a caret");
}

#[test]
fn style_and_width_are_stored() {
    let mut editor = editor();
    let style = rui_core::traits::TextStyle::new(20.0, rui_style::Rgba::BLACK);
    editor.set_style(style.clone());
    assert_eq!(editor.style().font_size, 20.0);
    editor.set_width(Some(120.0));
    assert_eq!(editor.width(), Some(120.0));
    editor.set_width(None);
    assert_eq!(editor.width(), None);
}

#[test]
fn editor_factory_vends_working_editors() {
    use rui_core::traits::EditorFactory;
    let text = ParleyTextSystem::without_system_fonts();
    let factory: std::rc::Rc<dyn EditorFactory> = text.editor_factory();
    let mut editor = factory.create_editor();
    editor.insert_text("hi");
    assert_eq!(editor.text(), "hi");
}

#[test]
fn zwj_emoji_sequence_is_one_cluster() {
    let mut editor = editor();
    // Family emoji: four people joined by zero-width joiners, 25 bytes.
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}";
    editor.insert_text(&format!("a{family}b"));
    editor.move_cursor(CursorMovement::DocumentStart, false);
    editor.move_cursor(CursorMovement::CharacterRight, false);
    assert_eq!(editor.selection().focus, 1);
    editor.move_cursor(CursorMovement::CharacterRight, false);
    assert_eq!(
        editor.selection().focus,
        1 + family.len(),
        "the whole ZWJ sequence moves as one cluster"
    );
    editor.move_cursor(CursorMovement::CharacterRight, false);
    assert_eq!(editor.selection().focus, 2 + family.len());
    // Deletion removes the entire sequence in one step.
    editor.delete_backward(DeleteGranularity::Character);
    assert_eq!(editor.text(), format!("a{family}"));
    editor.delete_backward(DeleteGranularity::Character);
    assert_eq!(editor.text(), "a");
}

#[test]
fn crlf_is_one_cluster_for_movement_and_deletion() {
    let mut editor = editor();
    editor.insert_text("a\r\nb");
    // Selection over the CRLF covers both bytes.
    editor.set_selection(rui_core::traits::TextSelection::new(1, 3));
    assert_eq!(editor.selected_text(), "\r\n");
    editor.move_cursor(CursorMovement::DocumentStart, false);
    editor.move_cursor(CursorMovement::CharacterRight, false);
    assert_eq!(editor.selection().focus, 1);
    editor.move_cursor(CursorMovement::CharacterRight, false);
    assert_eq!(
        editor.selection().focus,
        3,
        "CR LF is a single grapheme cluster"
    );
    editor.move_cursor(CursorMovement::CharacterRight, false);
    assert_eq!(editor.selection().focus, 4);
    editor.delete_backward(DeleteGranularity::Character);
    assert_eq!(editor.text(), "a\r\n");
    editor.delete_backward(DeleteGranularity::Character);
    assert_eq!(editor.text(), "a", "backspace removes CR and LF together");
}

#[test]
fn bidi_text_deletes_and_selects_across_the_direction_boundary() {
    let mut editor = editor();
    editor.insert_text("ab אב גד");
    editor.select_all();
    assert_eq!(editor.selected_text(), "ab אב גד");
    editor.delete_backward(DeleteGranularity::Character);
    assert_eq!(editor.text(), "", "select all + delete clears mixed text");
    // Deleting the Hebrew word across the LTR/RTL boundary keeps the rest.
    editor.insert_text("ab אב גד");
    // Bytes: a=0..1, b=1..2, space=2..3, א=3..5, ב=5..7, space=7..8, ג=8..10, ד=10..12.
    editor.set_selection(rui_core::traits::TextSelection::new(3, 7));
    editor.delete_backward(DeleteGranularity::Character);
    assert_eq!(editor.text(), "ab  גד");
    assert!(
        editor.selection().is_collapsed(),
        "deletion collapses the selection"
    );
}

#[test]
fn close_undo_group_separates_consecutive_typing() {
    let mut editor = editor();
    editor.insert_text("ab");
    editor.close_undo_group();
    editor.insert_text("cd");
    editor.undo();
    assert_eq!(
        editor.text(),
        "ab",
        "the second typing run is its own group"
    );
    editor.undo();
    assert_eq!(editor.text(), "");
}

#[test]
fn compose_over_a_selection_is_one_undo_group_with_the_commit() {
    let mut editor = editor();
    editor.insert_text("hello");
    editor.set_selection(rui_core::traits::TextSelection::new(2, 5));
    editor.set_preedit(preedit("に", Some(3..3)));
    assert_eq!(
        editor.text(),
        "he",
        "the replaced selection leaves the value"
    );
    editor.set_preedit(None);
    editor.insert_text("日本");
    assert_eq!(editor.text(), "he日本");
    editor.undo();
    assert_eq!(
        editor.text(),
        "hello",
        "one undo restores the replaced text"
    );
    assert_eq!(
        editor.selection(),
        rui_core::traits::TextSelection::new(2, 5),
        "one undo restores the replaced selection"
    );
}

#[test]
fn canceling_a_compose_over_a_selection_keeps_the_text_undoable() {
    let mut editor = editor();
    editor.insert_text("hello");
    editor.set_selection(rui_core::traits::TextSelection::new(2, 5));
    editor.set_preedit(preedit("に", Some(3..3)));
    editor.set_preedit(None);
    assert_eq!(
        editor.text(),
        "he",
        "canceling removes the preedit and the replaced selection"
    );
    editor.undo();
    assert_eq!(
        editor.text(),
        "hello",
        "the replaced text is restored by undo, not lost"
    );
    assert_eq!(
        editor.selection(),
        rui_core::traits::TextSelection::new(2, 5),
        "the selection is restored too"
    );
}

#[test]
fn obscured_compose_over_a_selection_commits_the_right_real_text() {
    let mut editor = editor();
    editor.set_obscured(true);
    editor.insert_text("secret");
    // Selection offsets index the obscured buffer: real chars 2..5 are
    // buffer bytes 6..15 (one 3-byte replacement character per char).
    editor.set_selection(rui_core::traits::TextSelection::new(6, 15));
    editor.set_preedit(preedit("x", Some(1..1)));
    editor.set_preedit(None);
    editor.insert_text("X");
    assert_eq!(
        editor.text(),
        "seXt",
        "the commit replaces the selected real text"
    );
    editor.undo();
    assert_eq!(editor.text(), "secret", "undo restores the real text");
}

#[test]
fn obscured_canceling_a_compose_keeps_the_real_text_undoable() {
    let mut editor = editor();
    editor.set_obscured(true);
    editor.insert_text("secret");
    editor.set_selection(rui_core::traits::TextSelection::new(6, 15));
    editor.set_preedit(preedit("x", Some(1..1)));
    editor.set_preedit(None);
    assert_eq!(editor.text(), "set", "the selection left the real value");
    editor.undo();
    assert_eq!(editor.text(), "secret", "undo restores the real text");
}

#[test]
fn delete_surrounding_deletes_the_exact_bytes_before_the_caret() {
    // Bytes: a=0..1, π=1..3, b=3..4.
    let mut editor = editor();
    editor.insert_text("a\u{3c0}b");
    editor.set_selection(rui_core::traits::TextSelection::new(3, 3));
    editor.delete_surrounding(2, 0);
    assert_eq!(
        editor.text(),
        "ab",
        "two bytes before the caret are exactly one multi-byte character"
    );
}

#[test]
fn delete_surrounding_deletes_the_exact_bytes_after_the_caret() {
    let mut editor = editor();
    editor.insert_text("a\u{3c0}b");
    editor.set_selection(rui_core::traits::TextSelection::new(1, 1));
    editor.delete_surrounding(0, 2);
    assert_eq!(
        editor.text(),
        "ab",
        "two bytes after the caret are exactly one multi-byte character"
    );
}

#[test]
fn delete_surrounding_handles_cjk_byte_ranges() {
    // Bytes: 日=0..3, 本=3..6, x=6..7.
    let mut editor = editor();
    editor.insert_text("日本x");
    editor.set_selection(rui_core::traits::TextSelection::new(6, 6));
    editor.delete_surrounding(3, 0);
    assert_eq!(editor.text(), "日x", "three bytes are exactly one CJK char");
}

#[test]
fn delete_surrounding_rounds_outward_to_cluster_boundaries() {
    // Bytes: a=0..1, 👍🏽=1..9, b=9..10; 4 bytes before the caret at 9 land
    // mid-emoji and round outward to the whole cluster.
    let mut editor = editor();
    editor.insert_text("a\u{1F44D}\u{1F3FD}b");
    editor.set_selection(rui_core::traits::TextSelection::new(9, 9));
    editor.delete_surrounding(4, 0);
    assert_eq!(
        editor.text(),
        "ab",
        "a byte range inside an emoji rounds outward to the whole cluster"
    );
}

#[test]
fn color_only_style_changes_keep_the_shaped_layout() {
    use std::rc::Rc;

    use rui_core::traits::TextStyle;

    let mut editor = editor();
    editor.insert_text("hello");
    let mut style = TextStyle::new(16.0, rui_style::Rgba::BLACK);
    editor.set_style(style.clone());
    let first = editor.layout().expect("layout");
    // A pure color change must not re-shape: painting overrides the color.
    style.color = rui_style::Rgba::WHITE;
    editor.set_style(style.clone());
    let second = editor.layout().expect("layout");
    assert!(
        Rc::ptr_eq(&first, &second),
        "a color-only style change re-shaped the text"
    );
    // A shape-relevant change must re-shape.
    style.font_size = 20.0;
    editor.set_style(style);
    let third = editor.layout().expect("layout");
    assert!(
        !Rc::ptr_eq(&second, &third),
        "a font-size change kept the old shaped layout"
    );
}

#[test]
fn undo_history_is_limited_by_bytes() {
    // Edits within the budget still undo.
    let mut small = editor();
    small.insert_text("ab");
    small.undo();
    assert_eq!(small.text(), "");
    // One edit larger than the 1 MiB history budget (MAX_UNDO_BYTES in
    // editor.rs) is not retained, bounding the memory the history can hold.
    let mut editor = editor();
    let big = "x".repeat(2 << 20);
    editor.insert_text(&big);
    assert_eq!(editor.text().len(), big.len());
    editor.undo();
    assert_eq!(
        editor.text().len(),
        big.len(),
        "an edit beyond the byte budget leaves no undo group"
    );
}

#[test]
fn undo_history_is_limited_by_group_count() {
    let mut editor = editor();
    for _ in 0..1001 {
        editor.insert_text("x");
        editor.close_undo_group();
    }
    assert_eq!(editor.text().len(), 1001);
    for _ in 0..1000 {
        editor.undo();
    }
    assert_eq!(
        editor.text(),
        "x",
        "the oldest of 1001 groups was dropped at the 1000 group cap"
    );
    editor.undo();
    assert_eq!(editor.text(), "x", "the history is empty after 1000 undos");
}

/// Returns the left and right x extent covered by the glyph runs.
fn glyph_x_bounds(layout: &dyn rui_core::traits::TextLayout) -> (f32, f32) {
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for run in layout.glyph_runs() {
        for glyph in run.glyphs {
            min = min.min(glyph.x);
            max = max.max(glyph.x + glyph.advance);
        }
    }
    (min, max)
}

fn assert_close(actual: f32, expected: f32, tolerance: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{what}: expected {expected}, got {actual}"
    );
}

#[test]
fn alignment_positions_glyphs_carets_selection_and_hit_testing() {
    use rui_style::TextAlign;

    let mut editor = editor();
    editor.insert_text("Hello");
    editor.set_wrap(false);
    editor.set_width(Some(200.0));
    editor.set_alignment(TextAlign::Left);
    let left = editor.layout().expect("layout");
    let natural = left.size().width;
    let (left_min, _) = glyph_x_bounds(left.as_ref());
    assert!(left_min < 1.0, "left alignment starts at the box start");

    let cases = [
        (
            TextAlign::Center,
            (200.0 - natural) / 2.0,
            (200.0 + natural) / 2.0,
        ),
        (TextAlign::Right, 200.0 - natural, 200.0),
    ];
    for (align, expected_left, expected_right) in cases {
        editor.set_alignment(align);
        let layout = editor.layout().expect("layout");
        let (min, max) = glyph_x_bounds(layout.as_ref());
        assert_close(min, expected_left, 0.5, "aligned glyph left edge");
        assert_close(max, expected_right, 0.5, "aligned glyph right edge");

        let caret_start = layout
            .caret_rect(0, Affinity::Downstream)
            .expect("caret at start");
        assert_close(caret_start.origin.x, expected_left, 0.5, "caret at start");
        let caret_end = layout
            .caret_rect(5, Affinity::Downstream)
            .expect("caret at end");
        assert_close(caret_end.origin.x, expected_right, 0.5, "caret at end");

        // Clicking inside the first glyph lands at its boundary, not at the
        // left edge of the field.
        let runs = layout.glyph_runs();
        let first = runs[0].glyphs.first().unwrap();
        let point = Point::new(
            first.x + first.advance * 0.5,
            caret_start.origin.y + caret_start.size.height * 0.5,
        );
        let hit = layout.hit_test(point).expect("hit inside aligned text");
        assert_eq!(
            hit.byte_index, 0,
            "hit testing follows the aligned first glyph"
        );
        assert_eq!(hit.line, 0);

        let rects = layout.selection_rects(0..5);
        assert!(!rects.is_empty(), "selection geometry exists");
        let sel_left = rects
            .iter()
            .map(|rect| rect.left())
            .fold(f32::INFINITY, f32::min);
        let sel_right = rects
            .iter()
            .map(|rect| rect.right())
            .fold(f32::NEG_INFINITY, f32::max);
        assert_close(sel_left, expected_left, 1.0, "selection left edge");
        assert_close(sel_right, expected_right, 1.0, "selection right edge");
    }
}

#[test]
fn empty_centered_and_right_aligned_fields_place_the_caret() {
    use rui_style::TextAlign;

    let mut editor = editor();
    editor.set_wrap(false);
    editor.set_width(Some(200.0));
    for (align, expected) in [(TextAlign::Center, 100.0), (TextAlign::Right, 200.0)] {
        editor.set_alignment(align);
        let layout = editor.layout().expect("empty layout");
        let caret = layout
            .caret_rect(0, Affinity::Downstream)
            .or_else(|| layout.caret_rect(0, Affinity::Upstream))
            .expect("empty field caret");
        assert_close(caret.origin.x, expected, 0.5, "empty field caret");
    }
}

#[test]
fn single_line_overflow_starts_at_the_left_edge_and_stays_wide() {
    use rui_style::TextAlign;

    let mut editor = editor();
    editor.insert_text("a very long line of text that cannot fit");
    editor.set_wrap(false);
    editor.set_width(Some(40.0));
    for align in [TextAlign::Left, TextAlign::Center, TextAlign::Right] {
        editor.set_alignment(align);
        let layout = editor.layout().expect("layout");
        assert_eq!(
            layout.lines().len(),
            1,
            "single-line text stays on one line"
        );
        let (min, max) = glyph_x_bounds(layout.as_ref());
        assert!(
            (0.0..0.5).contains(&min),
            "{align:?}: overflowing text must start at the left edge, got {min}"
        );
        assert!(
            max > 100.0,
            "{align:?}: overflowing text keeps its natural width, got {max}"
        );
        let caret_end = layout
            .caret_rect(editor.text().len(), Affinity::Downstream)
            .expect("caret at end");
        assert!(
            caret_end.left() > 40.0,
            "{align:?}: the caret at the text end lies beyond the field so scrolling can reveal it"
        );
    }
}

#[test]
fn multiline_vertical_movement_follows_alignment() {
    use rui_core::traits::TextSelection;
    use rui_style::TextAlign;

    let mut editor = editor();
    editor.insert_text("abc\nlonger line");
    editor.set_wrap(true);
    editor.set_width(Some(200.0));
    editor.set_alignment(TextAlign::Center);
    let layout = editor.layout().expect("layout");
    assert_eq!(layout.lines().len(), 2);
    let line0_start = layout
        .caret_rect(0, Affinity::Downstream)
        .expect("first line caret");
    assert!(
        line0_start.origin.x > 60.0,
        "centred first line starts right of the box quarter, got {}",
        line0_start.origin.x
    );

    editor.set_selection(TextSelection::new(0, 0));
    editor.move_cursor(CursorMovement::Down, false);
    let focus = editor.selection().focus;
    assert!(focus > 4, "down moves into the second line: {focus}");
    let layout = editor.layout().expect("layout");
    let after_down = layout
        .caret_rect(focus, Affinity::Downstream)
        .or_else(|| layout.caret_rect(focus, Affinity::Upstream))
        .expect("second line caret");
    assert!(
        after_down.origin.x > 60.0,
        "vertical movement keeps the centred x position, got {}",
        after_down.origin.x
    );
    assert!(
        after_down.origin.y > line0_start.origin.y + 1.0,
        "the caret moved down a line"
    );

    editor.move_cursor(CursorMovement::Up, false);
    let up = editor.selection().focus;
    let layout = editor.layout().expect("layout");
    let after_up = layout
        .caret_rect(up, Affinity::Downstream)
        .or_else(|| layout.caret_rect(up, Affinity::Upstream))
        .expect("first line caret again");
    assert_close(
        after_up.origin.y,
        line0_start.origin.y,
        0.5,
        "vertical movement returns to the first line",
    );
}

#[test]
fn right_to_left_text_alignment_positions_carets_and_selection() {
    use rui_style::TextAlign;

    let content = "\u{05D0}\u{05D1}\u{05D2}";
    let mut editor = editor();
    editor.insert_text(content);
    editor.set_wrap(false);
    editor.set_width(Some(200.0));
    editor.set_alignment(TextAlign::Left);
    let left = editor.layout().expect("layout");
    let natural = left.size().width;
    assert!(natural > 10.0, "RTL glyphs shaped");

    let cases = [
        (TextAlign::Left, 0.0, natural),
        (
            TextAlign::Center,
            (200.0 - natural) / 2.0,
            (200.0 + natural) / 2.0,
        ),
        (TextAlign::Right, 200.0 - natural, 200.0),
    ];
    for (align, expected_left, expected_right) in cases {
        editor.set_alignment(align);
        let layout = editor.layout().expect("layout");
        let (min, max) = glyph_x_bounds(layout.as_ref());
        assert_close(min, expected_left, 0.5, "RTL glyph left edge");
        assert_close(max, expected_right, 0.5, "RTL glyph right edge");
        let caret_start = layout
            .caret_rect(0, Affinity::Downstream)
            .expect("RTL caret at logical start");
        assert_close(
            caret_start.origin.x,
            expected_right,
            0.5,
            "RTL logical start caret sits on the right",
        );
        let caret_end = layout
            .caret_rect(content.len(), Affinity::Downstream)
            .expect("RTL caret at logical end");
        assert_close(
            caret_end.origin.x,
            expected_left,
            0.5,
            "RTL logical end caret sits on the left",
        );
        let mid = layout
            .caret_rect(3, Affinity::Downstream)
            .expect("RTL middle caret");
        let hit = layout
            .hit_test(Point::new(
                mid.origin.x + 0.5,
                mid.origin.y + mid.size.height * 0.5,
            ))
            .expect("hit in RTL text");
        assert!(hit.byte_index <= 4, "hit resolved in the RTL run: {hit:?}");
        let rects = layout.selection_rects(0..content.len());
        assert!(!rects.is_empty(), "RTL selection geometry exists");
        let sel_left = rects
            .iter()
            .map(|rect| rect.left())
            .fold(f32::INFINITY, f32::min);
        let sel_right = rects
            .iter()
            .map(|rect| rect.right())
            .fold(f32::NEG_INFINITY, f32::max);
        assert_close(sel_left, expected_left, 1.0, "RTL selection left");
        assert_close(sel_right, expected_right, 1.0, "RTL selection right");
    }
}

#[test]
fn preedit_glyphs_caret_and_underlines_follow_alignment() {
    use rui_style::TextAlign;

    let mut editor = editor();
    editor.insert_text("ab");
    editor.set_preedit(preedit("に", Some(3..3)));
    editor.set_wrap(false);
    editor.set_width(Some(200.0));
    editor.set_alignment(TextAlign::Center);
    let layout = editor.layout().expect("layout");
    let (min, _max) = glyph_x_bounds(layout.as_ref());
    assert!(
        min > 60.0,
        "preedit glyphs must be centred with the text, got {min}"
    );
    let caret = layout
        .caret_rect(editor.selection().focus, Affinity::Downstream)
        .or_else(|| layout.caret_rect(editor.selection().focus, Affinity::Upstream))
        .expect("preedit caret");
    assert!(
        caret.origin.x > 60.0,
        "caret inside the composition follows alignment, got {}",
        caret.origin.x
    );
    let decorations = layout.decorations();
    assert!(!decorations.is_empty(), "preedit underline exists");
    assert!(
        decorations
            .iter()
            .all(|decoration| decoration.rect.origin.x > 60.0),
        "preedit underline follows alignment: {:?}",
        decorations
    );
}

#[test]
fn obscured_editor_uses_the_same_alignment() {
    use rui_style::TextAlign;

    let mut editor = editor();
    editor.set_obscured(true);
    editor.insert_text("secret");
    editor.set_wrap(false);
    editor.set_width(Some(200.0));
    editor.set_alignment(TextAlign::Center);
    let layout = editor.layout().expect("layout");
    let natural = layout.size().width;
    let (min, max) = glyph_x_bounds(layout.as_ref());
    assert_close(min, (200.0 - natural) / 2.0, 0.5, "obscured glyph left");
    assert_close(max, (200.0 + natural) / 2.0, 0.5, "obscured glyph right");
    let caret_end = layout
        .caret_rect(editor.selection().focus, Affinity::Downstream)
        .expect("obscured caret");
    assert_close(
        caret_end.origin.x,
        (200.0 + natural) / 2.0,
        0.5,
        "obscured caret at end",
    );
}

#[test]
fn runtime_alignment_and_width_changes_relayout() {
    use rui_style::TextAlign;

    let mut editor = editor();
    editor.insert_text("Hello");
    editor.set_wrap(false);
    editor.set_width(Some(200.0));
    let natural = editor.layout().expect("layout").size().width;
    let left_min = glyph_x_bounds(editor.layout().expect("layout").as_ref()).0;
    assert!(left_min < 1.0);

    editor.set_alignment(TextAlign::Center);
    let center_min = glyph_x_bounds(editor.layout().expect("layout").as_ref()).0;
    assert_close(
        center_min,
        (200.0 - natural) / 2.0,
        0.5,
        "center after runtime change",
    );

    editor.set_width(Some(320.0));
    let wider_min = glyph_x_bounds(editor.layout().expect("layout").as_ref()).0;
    assert_close(
        wider_min,
        (320.0 - natural) / 2.0,
        0.5,
        "width change re-centres",
    );

    editor.set_alignment(TextAlign::Right);
    let right_max = glyph_x_bounds(editor.layout().expect("layout").as_ref()).1;
    assert_close(
        right_max,
        320.0,
        0.5,
        "right alignment after runtime change",
    );
}

#[test]
fn character_lengths_count_grapheme_clusters() {
    let mut editor = editor();
    // "e" + combining acute accent is one cluster of three bytes.
    editor.insert_text("e\u{301}x");
    assert_eq!(editor.character_lengths(), vec![3, 1]);
    let sum: usize = editor.character_lengths().iter().map(|l| *l as usize).sum();
    assert_eq!(sum, editor.text().len());

    // A two-byte character is one cluster, a newline one byte.
    editor.set_text("π\nb");
    assert_eq!(editor.character_lengths(), vec![2, 1, 1]);

    // An emoji with a skin-tone modifier is a single cluster as well.
    editor.set_text("👍🏽!");
    let lengths = editor.character_lengths();
    assert_eq!(lengths.len(), 2, "emoji cluster counts as one character");
    let sum: usize = lengths.iter().map(|l| *l as usize).sum();
    assert_eq!(sum, editor.text().len());
}

#[test]
fn width_changes_do_not_relayout_unwrapped_left_aligned_text() {
    let mut editor = editor();
    editor.insert_text("Hello wide world");
    editor.set_wrap(false);
    editor.set_width(Some(400.0));
    let first = editor.layout().expect("layout");
    editor.set_width(None);
    editor.set_width(Some(30.0));
    assert_eq!(editor.width(), Some(30.0));
    let second = editor.layout().expect("layout");
    assert!(std::rc::Rc::ptr_eq(&first, &second));
    assert_eq!(second.lines().len(), 1);

    // The stored width applies as soon as it matters.
    editor.set_wrap(true);
    assert!(editor.layout().expect("layout").lines().len() > 1);
    editor.set_wrap(false);
    assert_eq!(editor.layout().expect("layout").lines().len(), 1);
    editor.set_width(Some(400.0));
    editor.set_alignment(rui_style::TextAlign::Right);
    let right_max = glyph_x_bounds(editor.layout().expect("layout").as_ref()).1;
    assert_close(right_max, 400.0, 0.5, "right alignment uses the width");
}

#[test]
fn cursor_movement_keeps_the_shaped_layout() {
    use std::rc::Rc;

    let mut editor = editor();
    editor.insert_text("hello world");
    editor.set_width(Some(200.0));
    let first = editor.layout().expect("layout");
    let caret_end = first
        .caret_rect(editor.selection().focus, Affinity::Downstream)
        .expect("caret at the text end");
    for movement in [
        CursorMovement::CharacterLeft,
        CursorMovement::CharacterRight,
        CursorMovement::WordLeft,
        CursorMovement::WordRight,
        CursorMovement::LineStart,
        CursorMovement::LineEnd,
        CursorMovement::Up,
        CursorMovement::Down,
        CursorMovement::DocumentStart,
        CursorMovement::DocumentEnd,
    ] {
        editor.move_cursor(movement, false);
        let layout = editor.layout().expect("layout");
        assert!(
            Rc::ptr_eq(&first, &layout),
            "movement {movement:?} re-shaped the text"
        );
    }
    // Caret geometry still follows the cursor immediately.
    editor.move_cursor(CursorMovement::DocumentStart, false);
    let layout = editor.layout().expect("layout");
    let caret_start = layout
        .caret_rect(0, Affinity::Downstream)
        .expect("caret at the text start");
    assert!(caret_start.left() < caret_end.left());
}

#[test]
fn shift_selection_keeps_the_shaped_layout_and_updates_geometry() {
    use std::rc::Rc;

    let mut editor = editor();
    editor.insert_text("hello world");
    let first = editor.layout().expect("layout");
    editor.move_cursor(CursorMovement::DocumentStart, false);
    editor.move_cursor(CursorMovement::WordRight, true);
    let layout = editor.layout().expect("layout");
    assert!(Rc::ptr_eq(&first, &layout));
    let selection = editor.selection();
    assert!(!selection.is_collapsed());
    // Selection geometry is computed from the cached layout on demand.
    assert!(!layout.selection_rects(selection.normalized()).is_empty());
}

#[test]
fn double_click_word_selection_keeps_the_shaped_layout() {
    use std::rc::Rc;

    let mut editor = editor();
    editor.insert_text("hello world");
    let first = editor.layout().expect("layout");
    let caret = first
        .caret_rect(6, Affinity::Downstream)
        .expect("caret rect for byte 6");
    let point = Point::new(caret.left() + 1.0, caret.top() + 1.0);
    editor.select_at(point, SelectionMode::Word);
    let layout = editor.layout().expect("layout");
    assert!(Rc::ptr_eq(&first, &layout));
    assert_eq!(editor.selected_text(), "world");
}

#[test]
fn edits_preedit_and_obscuring_invalidate_the_shaped_layout() {
    use std::rc::Rc;

    let mut editor = editor();
    editor.insert_text("hello");
    let first = editor.layout().expect("layout");

    // Undo changes the text and must re-shape.
    editor.undo();
    let undone = editor.layout().expect("layout");
    assert!(!Rc::ptr_eq(&first, &undone));
    assert_eq!(editor.text(), "");

    // An IME preedit changes the buffer and must re-shape; clearing it again
    // must re-shape once more.
    editor.insert_text("ab");
    let committed = editor.layout().expect("layout");
    editor.set_preedit(preedit("xy", Some(2..2)));
    let composing = editor.layout().expect("layout");
    assert!(!Rc::ptr_eq(&committed, &composing));
    assert_eq!(composing.text(), "abxy");
    editor.set_preedit(None);
    let cleared = editor.layout().expect("layout");
    assert!(!Rc::ptr_eq(&composing, &cleared));
    assert_eq!(cleared.text(), "ab");

    // Password mode re-shapes the replacement characters; moving the caret
    // afterwards keeps that layout.
    editor.set_obscured(true);
    let obscured = editor.layout().expect("layout");
    assert!(!Rc::ptr_eq(&cleared, &obscured));
    editor.move_cursor(CursorMovement::CharacterLeft, false);
    let moved = editor.layout().expect("layout");
    assert!(Rc::ptr_eq(&obscured, &moved));
}

#[test]
fn measure_leaves_the_live_editor_untouched() {
    use std::rc::Rc;

    let mut editor = editor();
    editor.insert_text("hello brave new world");
    editor.set_wrap(true);
    editor.set_width(Some(400.0));
    let first = editor.layout().expect("layout");
    assert!(editor.measure(Some(0.0)).is_some());
    assert!(editor.measure(None).is_some());
    assert!(editor.measure(Some(120.0)).is_some());
    // The live editor keeps its own width and shaped layout.
    assert_eq!(editor.width(), Some(400.0));
    let second = editor.layout().expect("layout");
    assert!(Rc::ptr_eq(&first, &second));
}

#[test]
fn measure_min_content_is_the_longest_unbreakable_word() {
    let mut multi = editor();
    multi.insert_text("aa bbbb cc");
    multi.set_wrap(true);
    let min = multi.measure(Some(0.0)).expect("min-content size");
    let max = multi.measure(None).expect("max-content size");
    assert!(min.width < max.width, "min-content must not be max-content");

    // The min-content width is the width of the longest word alone.
    let mut word = editor();
    word.insert_text("bbbb");
    let word_width = word.measure(None).expect("word size").width;
    assert_close(
        min.width,
        word_width,
        0.5,
        "min-content is the longest word",
    );
}

#[test]
fn measure_matches_the_live_layout_size() {
    let mut editor = editor();
    editor.insert_text("hello brave new world");
    editor.set_wrap(true);
    for width in [Some(120.0), Some(400.0), None] {
        editor.set_width(width);
        let live = editor.layout().expect("layout").size();
        let measured = editor.measure(width).expect("measured size");
        assert_close(measured.width, live.width, 0.5, "measured width");
        assert_close(measured.height, live.height, 0.5, "measured height");
    }
}

#[test]
fn measure_reflects_preedit_obscuring_and_edits() {
    // An active preedit is part of the measured buffer.
    let mut composing_editor = editor();
    composing_editor.insert_text("ab");
    composing_editor.set_preedit(preedit("xyz", Some(3..3)));
    let composing = composing_editor.measure(None).expect("composing size");
    let mut plain = editor();
    plain.insert_text("abxyz");
    let committed = plain.measure(None).expect("committed size");
    assert_close(composing.width, committed.width, 0.5, "preedit width");

    // Password mode measures the replacement characters, not the real text.
    let mut obscured = editor();
    obscured.insert_text("hello");
    obscured.set_obscured(true);
    let hidden = obscured.measure(None).expect("obscured size");
    let mut bullets = editor();
    bullets.insert_text("\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}");
    let bullet_width = bullets.measure(None).expect("bullet size").width;
    assert_close(hidden.width, bullet_width, 0.5, "obscured width");

    // An edit invalidates the cached measurements.
    let mut edited = editor();
    edited.insert_text("aa");
    let before = edited.measure(None).expect("before size");
    edited.insert_text("bbbbbbbbbb");
    let after = edited.measure(None).expect("after size");
    assert!(after.width > before.width);
}
