//! Rich-text span ranges, inline padding and color-independent layout caching.

use rui_core::geom::{Point, Rect};
use rui_core::traits::{
    InlineSpanPadding, ParagraphStyle, TextLayout, TextSpan, TextStyle, TextSystem,
};
use rui_style::{Rgba, TextAlign, TextOverflow, WhiteSpace};
use rui_text::ParleyTextSystem;

fn system() -> ParleyTextSystem {
    ParleyTextSystem::without_system_fonts()
}

fn style(size: f32) -> TextStyle {
    TextStyle::new(size, Rgba::BLACK)
}

#[test]
fn text_and_span_ranges_follow_whitespace_processing() {
    let mut text = system();
    let spans = [
        TextSpan::new("hello  ", style(16.0)),
        TextSpan::new("world", style(16.0)),
    ];
    let layout = text
        .layout(&spans, &ParagraphStyle::default(), None, 1.0)
        .unwrap();
    assert_eq!(layout.text(), "hello world");
    assert_eq!(layout.span_ranges().len(), 2);
    assert_eq!(layout.span_ranges()[0], 0..6);
    assert_eq!(layout.span_ranges()[1], 6..11);
}

#[test]
fn span_ranges_keep_empty_spans_and_ellipsis_style() {
    let mut text = system();
    let mut bold = style(16.0);
    bold.font_weight = 700;
    let spans = [
        TextSpan::new("alpha ", style(16.0)),
        TextSpan::new("", style(16.0)),
        TextSpan::new("beta gamma delta", bold.clone()),
    ];
    let paragraph = ParagraphStyle {
        max_lines: Some(1),
        text_overflow: TextOverflow::Ellipsis,
        white_space: WhiteSpace::Normal,
        ..ParagraphStyle::default()
    };
    let layout = text.layout(&spans, &paragraph, Some(120.0), 1.0).unwrap();
    assert!(layout.text().ends_with('…'), "text: {:?}", layout.text());
    assert_eq!(layout.span_ranges().len(), 3);
    assert_eq!(layout.span_ranges()[1], 0..0);
    let last = layout.text().len();
    assert_eq!(layout.span_ranges()[2].end, last);
    assert!(
        layout
            .glyph_runs()
            .iter()
            .any(|run| run.color == bold.color && run.font_size == 16.0)
    );
}

#[test]
fn color_only_change_reuses_the_shaped_layout() {
    let mut text = system();
    let mut red = style(16.0);
    red.color = Rgba::new(1.0, 0.0, 0.0, 1.0);
    let first = text
        .layout(
            &[TextSpan::new("colored", red.clone())],
            &ParagraphStyle::default(),
            None,
            1.0,
        )
        .unwrap();
    red.color = Rgba::new(0.0, 0.0, 1.0, 1.0);
    let second = text
        .layout(
            &[TextSpan::new("colored", red)],
            &ParagraphStyle::default(),
            None,
            1.0,
        )
        .unwrap();
    assert!(
        std::rc::Rc::ptr_eq(&first, &second),
        "color-only change must hit the layout cache"
    );
}

#[test]
fn inline_padding_participates_in_line_breaking() {
    let mut text = system();
    let spans = [
        TextSpan::new("word ", style(16.0)),
        TextSpan::new("next", style(16.0)),
    ];
    let padding = [InlineSpanPadding::ZERO, InlineSpanPadding::new(24.0, 24.0)];
    let plain = text
        .layout(&spans, &ParagraphStyle::default(), Some(160.0), 1.0)
        .unwrap();
    let padded = text
        .layout_with_inline_padding(
            &spans,
            &padding,
            &ParagraphStyle::default(),
            Some(160.0),
            1.0,
        )
        .unwrap();
    assert_eq!(plain.text(), "word next");
    assert_eq!(padded.text(), "word next");
    assert!(
        padded.size().width > plain.size().width + 30.0,
        "padded width {} must include inline padding, plain {}",
        padded.size().width,
        plain.size().width
    );
    let narrow = text
        .layout_with_inline_padding(
            &spans,
            &padding,
            &ParagraphStyle::default(),
            Some(plain.size().width + 20.0),
            1.0,
        )
        .unwrap();
    assert!(
        narrow.lines().len() > plain.lines().len(),
        "padding must force a wrap: padded lines {} vs plain {}",
        narrow.lines().len(),
        plain.lines().len()
    );
    // The padding stays attached to its word instead of forming a line alone.
    let mut padded_word = text
        .layout_with_inline_padding(
            &[
                TextSpan::new("tail ", style(16.0)),
                TextSpan::new("padded", style(16.0)),
            ],
            &[InlineSpanPadding::ZERO, InlineSpanPadding::new(12.0, 12.0)],
            &ParagraphStyle::default(),
            Some(100.0),
            1.0,
        )
        .unwrap();
    assert!(!padded_word.lines().is_empty());
    padded_word = text
        .layout_with_inline_padding(
            &[
                TextSpan::new("tail ", style(16.0)),
                TextSpan::new("padded", style(16.0)),
            ],
            &[InlineSpanPadding::ZERO, InlineSpanPadding::new(12.0, 12.0)],
            &ParagraphStyle::default(),
            Some(100.0),
            1.0,
        )
        .unwrap();
    for line in padded_word.lines() {
        assert!(line.range.start < line.range.end, "empty line fragment");
    }
    assert!(
        padded_word
            .glyph_runs()
            .iter()
            .flat_map(|run| run.glyphs.iter())
            .all(|glyph| glyph.advance > 0.0 || glyph.glyph_id != 0),
        "internal padding markers must not leak as glyphs"
    );
}

#[test]
fn span_ranges_keep_the_input_count_when_later_spans_are_truncated() {
    let mut text = system();
    let mut bold = style(16.0);
    bold.font_weight = 700;
    let spans = [
        TextSpan::new("a very long first run ", style(16.0)),
        TextSpan::new("second run", bold),
        TextSpan::new(" third run that is cut away", style(16.0)),
    ];
    let paragraph = ParagraphStyle {
        max_lines: Some(1),
        text_overflow: TextOverflow::Ellipsis,
        ..ParagraphStyle::default()
    };
    let layout = text.layout(&spans, &paragraph, Some(150.0), 1.0).unwrap();
    assert_eq!(layout.span_ranges().len(), 3);
    assert!(layout.text().ends_with('…'));
    let end = layout.text().len();
    assert!(layout.span_ranges()[0].start < layout.span_ranges()[0].end);
    assert!(layout.span_ranges()[2].start == layout.span_ranges()[2].end);
    assert!(
        layout.span_ranges().iter().any(|range| range.end == end),
        "the ellipsis range must end at the laid-out text length"
    );
}

/// Asserts that the single pass equals one selection per span.
fn assert_equals_selections(layout: &dyn TextLayout, pass: &[Vec<Rect>], context: &str) {
    for (range, pass) in layout.span_ranges().iter().zip(pass) {
        let single = layout.selection_rects(range.clone());
        let equal = pass.len() == single.len()
            && pass.iter().zip(&single).all(|(a, b)| {
                (a.left() - b.left()).abs() < 0.001
                    && (a.top() - b.top()).abs() < 0.001
                    && (a.right() - b.right()).abs() < 0.001
                    && (a.bottom() - b.bottom()).abs() < 0.001
            });
        assert!(
            equal,
            "{context}, {range:?} of {:?}:\n pass   {pass:?}\n single {single:?}",
            layout.text()
        );
    }
}

/// Asserts that every rectangle lies on its span and that together they cover
/// the lines. Selections are no reference in mixed-direction text, where they
/// can end on the wrong line.
fn assert_covers_spans(layout: &dyn TextLayout, pass: &[Vec<Rect>], context: &str) {
    let mut covered = 0.0;
    for (range, rects) in layout.span_ranges().iter().zip(pass) {
        for rect in rects {
            covered += rect.size.width;
            // A selected line break is a small box beside the text.
            if rect.size.width < 7.0 {
                continue;
            }
            let y = rect.top() + rect.size.height * 0.5;
            let mut x = rect.left() + 0.25;
            while x < rect.right() {
                let hit = layout.hit_test(Point::new(x, y)).unwrap().byte_index;
                assert!(
                    (range.start..=range.end).contains(&hit),
                    "{context}, {range:?} of {:?}: {hit} at {x} in {rect:?}",
                    layout.text()
                );
                x += 1.0;
            }
        }
    }
    let whole: f32 = layout
        .glyph_runs()
        .iter()
        .flat_map(|run| &run.glyphs)
        .map(|glyph| glyph.advance)
        .sum();
    // Selected line breaks show as a box without a glyph.
    let slack = 8.0 * layout.lines().len() as f32;
    assert!(
        (covered - whole).abs() <= slack,
        "{context}, {:?}: {covered} of {whole}",
        layout.text()
    );
}

#[test]
fn span_rects_equal_the_selection_of_every_span() {
    const PIECES: [&str; 14] = [
        "\u{5e9}\u{5dc}\u{5d5}\u{5dd} ",
        "\u{5e2}\u{5d5}\u{5dc}\u{5dd}\n",
        "plain words ",
        "office affine ",
        "\n",
        "line\nbreak",
        "\r\n",
        "",
        " ",
        "a\u{301}e\u{308}",
        "\u{1f469}\u{200d}\u{1f4bb}",
        "averyveryverylongunbreakableword",
        "12.5% ",
        "tab\there",
    ];
    let mut text = system();
    // Fixed linear congruential sequence.
    let mut seed = 7_u32;
    let mut next = |limit: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) as usize % limit
    };
    let (mut exact, mut mixed) = (0, 0);
    for case in 0..600 {
        let count = 1 + next(9);
        let rtl = case % 3 == 0;
        let mut spans = Vec::new();
        let mut padding = Vec::new();
        for _ in 0..count {
            let mut style = style([12.0, 16.0, 23.0][next(3)]);
            style.font_weight = [400, 700][next(2)];
            // A tab has no glyph to measure the coverage with.
            let pieces = if rtl { &PIECES[..13] } else { &PIECES[2..] };
            spans.push(TextSpan::new(pieces[next(pieces.len())], style));
            padding.push(InlineSpanPadding {
                left: if rtl { 0.0 } else { [0.0, 0.0, 4.0][next(3)] },
                right: if rtl { 0.0 } else { [0.0, 0.0, 7.0][next(3)] },
            });
        }
        let paragraph = ParagraphStyle {
            white_space: [
                WhiteSpace::Normal,
                WhiteSpace::Pre,
                WhiteSpace::PreWrap,
                WhiteSpace::PreLine,
            ][next(4)],
            align: [TextAlign::Left, TextAlign::Center, TextAlign::Right][next(3)],
            max_lines: [None, None, Some(2)][next(3)],
            text_overflow: [TextOverflow::Clip, TextOverflow::Ellipsis][next(2)],
            ..ParagraphStyle::default()
        };
        let width = [None, Some(60.0), Some(130.0), Some(300.0)][next(4)];
        let layout = text
            .layout_with_inline_padding(&spans, &padding, &paragraph, width, 1.0)
            .unwrap();
        let context = format!("case {case}, width {width:?}, {paragraph:?}");
        let pass = layout.span_rects();
        assert_eq!(pass.len(), count, "{context}");
        let rects = pass.iter().map(Vec::len).sum::<usize>();
        if layout.text().contains('\u{5dd}') {
            mixed += rects;
            assert_covers_spans(layout.as_ref(), &pass, &context);
        } else {
            exact += rects;
            assert_equals_selections(layout.as_ref(), &pass, &context);
        }
    }
    assert!(exact > 1000 && mixed > 300, "exact {exact}, mixed {mixed}");
}
