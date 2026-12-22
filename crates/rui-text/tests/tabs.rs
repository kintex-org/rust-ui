//! Tab characters: stops, missing glyph boxes and byte indices.

use std::rc::Rc;

use rui_core::geom::Point;
use rui_core::traits::{
    Affinity, ParagraphStyle, TextLayout, TextSelection, TextSpan, TextStyle, TextSystem,
};
use rui_style::{Rgba, TextOverflow, WhiteSpace};
use rui_text::ParleyTextSystem;

fn mono() -> TextStyle {
    let mut style = TextStyle::new(16.0, Rgba::BLACK);
    style.font_family = Some("JetBrains Mono".into());
    style
}

fn paragraph(white_space: WhiteSpace) -> ParagraphStyle {
    ParagraphStyle {
        white_space,
        ..ParagraphStyle::default()
    }
}

fn shape(spans: &[(&str, TextStyle)], paragraph: &ParagraphStyle) -> Rc<dyn TextLayout> {
    let spans: Vec<TextSpan> = spans
        .iter()
        .map(|(text, style)| TextSpan::new(*text, style.clone()))
        .collect();
    ParleyTextSystem::without_system_fonts()
        .layout(&spans, paragraph, None, 1.0)
        .unwrap()
}

/// Byte and horizontal position of every glyph.
fn glyphs(layout: &dyn TextLayout) -> Vec<(usize, f32)> {
    layout
        .glyph_runs()
        .iter()
        .flat_map(|run| &run.glyphs)
        .map(|glyph| (glyph.cluster, glyph.x))
        .collect()
}

/// Column of the glyph at `byte` in a monospace layout.
fn column(layout: &dyn TextLayout, byte: usize) -> f32 {
    let space = shape(&[(" ", mono()), ("x", mono())], &paragraph(WhiteSpace::Pre));
    let width = glyphs(space.as_ref())[1].1;
    let (_, x) = glyphs(layout)
        .into_iter()
        .find(|(cluster, _)| *cluster == byte)
        .unwrap_or_else(|| panic!("no glyph at byte {byte}"));
    x / width
}

#[test]
fn tabs_end_at_the_next_stop_without_a_glyph() {
    for white_space in [WhiteSpace::Pre, WhiteSpace::PreWrap] {
        for (text, byte, expected) in [
            ("\tx", 1, 4.0),
            ("a\tx", 2, 4.0),
            ("abc\tx", 4, 4.0),
            ("abcd\tx", 5, 8.0),
            ("a\t\tx", 3, 8.0),
            ("\t\t\tx", 3, 12.0),
            ("abcdef\n\tx", 8, 4.0),
            ("ab\tcd\tx", 6, 8.0),
        ] {
            let layout = shape(&[(text, mono())], &paragraph(white_space));
            let column = column(layout.as_ref(), byte);
            assert!((column - expected).abs() < 0.01, "{text:?}: {column}");
            for (cluster, _) in glyphs(layout.as_ref()) {
                assert_ne!(text.as_bytes()[cluster], b'\t', "{text:?} draws a box");
            }
            assert_eq!(layout.text(), text, "copied text keeps its tabs");
        }
    }
}

#[test]
fn tab_stops_hold_across_spans_sizes_and_proportional_fonts() {
    let mut bold = mono();
    bold.font_weight = 700;
    let spans = [("ab", mono()), ("\tc", bold), ("\t", mono()), ("x", mono())];
    let layout = shape(&spans, &paragraph(WhiteSpace::Pre));
    assert!((column(layout.as_ref(), 3) - 4.0).abs() < 0.01);
    assert!((column(layout.as_ref(), 5) - 8.0).abs() < 0.01);
    assert_eq!(layout.span_ranges(), &[0..2, 2..4, 4..5, 5..6]);

    let inter = TextStyle::new(16.0, Rgba::BLACK);
    let text = "il\tx\nWW\tx";
    let layout = shape(&[(text, inter)], &paragraph(WhiteSpace::Pre));
    let x = |byte| {
        glyphs(layout.as_ref())
            .iter()
            .find(|g| g.0 == byte)
            .unwrap()
            .1
    };
    let interval = x(3);
    let stops = x(8) / interval;
    assert!((stops - stops.round()).abs() < 0.01, "{stops}");
    assert!(stops >= 1.0);
}

#[test]
fn caret_hits_and_selection_treat_a_tab_as_one_character() {
    let text = "a\tbc";
    let layout = shape(&[(text, mono())], &paragraph(WhiteSpace::Pre));
    let x = |byte| {
        layout
            .caret_rect(byte, Affinity::Downstream)
            .unwrap()
            .left()
    };
    let tab = x(1)..x(2);
    assert!(tab.end - tab.start > x(1) * 2.5, "three columns: {tab:?}");
    let middle = 8.0;
    let hit = |x| layout.hit_test(Point::new(x, middle)).unwrap().byte_index;
    assert_eq!(hit(tab.start + 2.0), 1);
    assert_eq!(hit(tab.end - 2.0), 2);
    let rects = layout.selection_rects(1..2);
    assert_eq!(rects.len(), 1);
    assert!((rects[0].left() - tab.start).abs() < 0.01);
    assert!((rects[0].right() - tab.end).abs() < 0.01);
    for byte in 0..=text.len() {
        let hit = layout.hit_test(Point::new(x(byte), middle)).unwrap();
        assert_eq!(hit.byte_index, byte);
    }
}

#[test]
fn truncated_and_wrapped_text_keeps_its_tabs() {
    let mut text = ParleyTextSystem::without_system_fonts();
    let spans = [TextSpan::new("ab\tcdefghijklmnop", mono())];
    let truncated = ParagraphStyle {
        text_overflow: TextOverflow::Ellipsis,
        max_lines: Some(1),
        ..paragraph(WhiteSpace::Pre)
    };
    let layout = text.layout(&spans, &truncated, Some(100.0), 1.0).unwrap();
    assert!(layout.text().starts_with("ab\tc"), "{:?}", layout.text());
    assert!(layout.text().ends_with('…'));
    assert!((column(layout.as_ref(), 3) - 4.0).abs() < 0.01);
    assert!(layout.size().width <= 100.0);

    let wrapped = text
        .layout(&spans, &paragraph(WhiteSpace::PreWrap), Some(70.0), 1.0)
        .unwrap();
    assert!(wrapped.lines().len() > 1);
    assert_eq!(wrapped.text(), "ab\tcdefghijklmnop");
}

#[test]
fn collapsed_tabs_are_spaces() {
    let layout = shape(&[("a\t\tb", mono())], &paragraph(WhiteSpace::Normal));
    assert_eq!(layout.text(), "a b");
    assert!((column(layout.as_ref(), 2) - 2.0).abs() < 0.01);
}

#[test]
fn editors_keep_the_width_of_a_tab_but_draw_no_box() {
    let mut text = ParleyTextSystem::without_system_fonts();
    let mut editor = text.create_editor();
    editor.set_style(mono());
    editor.set_text("a\tb");
    let layout = editor.layout().unwrap();
    let clusters: Vec<usize> = glyphs(layout.as_ref()).iter().map(|g| g.0).collect();
    assert_eq!(clusters, [0, 2]);
    let caret = |byte| {
        layout
            .caret_rect(byte, Affinity::Downstream)
            .unwrap()
            .left()
    };
    assert!(caret(2) > caret(1) + 4.0, "{} {}", caret(1), caret(2));
    editor.set_selection(TextSelection::new(1, 2));
    assert_eq!(editor.selected_text(), "\t");
}
