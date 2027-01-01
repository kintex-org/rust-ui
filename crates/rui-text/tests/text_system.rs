//! Integration tests for the parley-backed text system using bundled fonts.

use std::rc::Rc;

use rui_core::geom::Point;
use rui_core::traits::{
    Affinity, FontId, GlyphBitmap, GlyphFormat, GlyphRasterRequest, ParagraphStyle, TextError,
    TextLayout, TextSpan, TextStyle, TextSystem,
};
use rui_style::{FontStyle, LineHeight, Rgba, TextAlign, TextDecoration, TextOverflow, WhiteSpace};
use rui_text::ParleyTextSystem;

/// Bundled test fixture containing an sbix bitmap glyph for U+1F600.
const BITMAP_EMOJI_FONT: &[u8] = include_bytes!("assets/bitmap-emoji.ttf");

/// Self-made static outline test font without bold or italic faces.
const STATIC_OUTLINE_FONT: &[u8] = include_bytes!("assets/static-outline.ttf");

fn system() -> ParleyTextSystem {
    ParleyTextSystem::without_system_fonts()
}

fn style(size: f32) -> TextStyle {
    TextStyle::new(size, Rgba::BLACK)
}

fn span(text: &str, size: f32) -> TextSpan {
    TextSpan::new(text, style(size))
}

fn layout_text(
    text: &mut ParleyTextSystem,
    content: &str,
    paragraph: &ParagraphStyle,
    max_width: Option<f32>,
) -> Rc<dyn TextLayout> {
    let spans = [span(content, 20.0)];
    text.layout(&spans, paragraph, max_width, 1.0).unwrap()
}

fn request<'a>(font: FontId, size_px: f32, glyph_id: u32) -> GlyphRasterRequest<'a> {
    GlyphRasterRequest {
        font,
        size_px,
        glyph_id,
        subpixel_x: 0.0,
        synthetic_oblique: None,
        variations: &[],
    }
}

fn first_glyph(layout: &Rc<dyn TextLayout>) -> (FontId, f32, u32) {
    let runs = layout.glyph_runs();
    let run = runs.first().expect("layout has a glyph run");
    let glyph = run.glyphs.first().expect("glyph run has a glyph");
    (run.font, run.font_size, glyph.glyph_id)
}

#[test]
fn word_range_follows_unicode_words() {
    let mut text = system();
    let content = "It can't über-fly 👩‍👩‍👧";
    let layout = layout_text(&mut text, content, &ParagraphStyle::default(), None);
    let y = layout.size().height / 2.0;
    let word_at = |part: &str| {
        let start = content.find(part).expect("part");
        let caret = layout
            .caret_rect(start, Affinity::Downstream)
            .expect("caret");
        let range = layout
            .word_range(Point::new(caret.left() + 2.0, y))
            .expect("word");
        &content[range]
    };
    assert_eq!(word_at("It"), "It");
    assert_eq!(word_at("can't"), "can't");
    assert_eq!(word_at("ber"), "über");
    assert_eq!(word_at("👩‍👩‍👧"), "👩‍👩‍👧");
    assert_eq!(layout.word_range(Point::new(f32::NAN, y)), None);
}

#[test]
fn wraps_text_and_reports_lines() {
    let mut text = system();
    let content = "hello world hello world";
    let paragraph = ParagraphStyle::default();
    let narrow = layout_text(&mut text, content, &paragraph, Some(120.0));
    assert!(narrow.lines().len() >= 2, "text must wrap at narrow width");
    assert!(narrow.size().width <= 120.01);
    let mut expected_top = 0.0_f32;
    let mut previous_end = 0;
    let mut previous_baseline = 0.0_f32;
    for line in narrow.lines() {
        assert!(line.range.start < line.range.end);
        assert_eq!(line.range.start, previous_end);
        assert!(line.height > 0.0);
        assert!(line.baseline > expected_top);
        assert!(line.baseline <= expected_top + line.height + 0.01);
        assert!(line.baseline > previous_baseline);
        expected_top += line.height;
        previous_baseline = line.baseline;
        previous_end = line.range.end;
    }
    assert_eq!(narrow.lines().last().unwrap().range.end, content.len());
    assert!((narrow.size().height - expected_top).abs() < 0.01);
    assert!(!narrow.glyph_runs().is_empty());
    for run in narrow.glyph_runs() {
        for glyph in run.glyphs {
            assert!(glyph.cluster < content.len());
            assert!(glyph.advance >= 0.0);
        }
    }

    let _wide = layout_text(&mut text, content, &paragraph, Some(500.0));
    assert_eq!(_wide.lines().len(), 1);

    let compact = ParagraphStyle {
        max_lines: Some(1),
        text_overflow: TextOverflow::Clip,
        ..ParagraphStyle::default()
    };
    let clipped = layout_text(&mut text, content, &compact, Some(120.0));
    assert_eq!(clipped.lines().len(), 1);
    assert!(clipped.lines()[0].range.end > 0);
    assert!(clipped.lines()[0].range.end <= content.len());
}

#[test]
fn ellipsis_truncates_lines_and_width() {
    let mut text = system();
    let ellipsis_layout = layout_text(&mut text, "…", &ParagraphStyle::default(), None);
    let (_, _, ellipsis_glyph) = first_glyph(&ellipsis_layout);
    let content = "alpha beta gamma delta epsilon zeta";

    let clamped = ParagraphStyle {
        max_lines: Some(2),
        text_overflow: TextOverflow::Ellipsis,
        ..ParagraphStyle::default()
    };
    let layout = layout_text(&mut text, content, &clamped, Some(120.0));
    assert_eq!(layout.lines().len(), 2);
    assert!(layout.size().width <= 120.01);
    let glyphs: Vec<_> = layout
        .glyph_runs()
        .into_iter()
        .flat_map(|run| run.glyphs)
        .collect();
    assert_eq!(
        glyphs.last().expect("last glyph").glyph_id,
        ellipsis_glyph,
        "clamped text must end with an ellipsis"
    );
    assert!(layout.size().height > 0.0);
    for line in layout.lines() {
        assert!(line.range.end <= content.len());
    }

    let no_wrap_layout = layout_text(
        &mut text,
        "abcdefghijklmnopqrstuvwxyz",
        &ParagraphStyle {
            white_space: WhiteSpace::NoWrap,
            text_overflow: TextOverflow::Ellipsis,
            ..ParagraphStyle::default()
        },
        Some(80.0),
    );
    assert_eq!(no_wrap_layout.lines().len(), 1);
    assert!(no_wrap_layout.size().width <= 80.01);
    let no_wrap_glyphs: Vec<_> = no_wrap_layout
        .glyph_runs()
        .into_iter()
        .flat_map(|run| run.glyphs)
        .collect();
    assert_eq!(no_wrap_glyphs.last().unwrap().glyph_id, ellipsis_glyph);

    let clip = ParagraphStyle {
        max_lines: Some(2),
        text_overflow: TextOverflow::Clip,
        ..ParagraphStyle::default()
    };
    let clipped = layout_text(&mut text, content, &clip, Some(120.0));
    assert_eq!(clipped.lines().len(), 2);
    let clip_glyphs: Vec<_> = clipped
        .glyph_runs()
        .into_iter()
        .flat_map(|run| run.glyphs)
        .collect();
    assert!(
        clip_glyphs
            .iter()
            .all(|glyph| glyph.glyph_id != ellipsis_glyph)
    );
    assert!(clipped.size().width > 0.0 && clipped.size().width <= 120.01);

    let zero = ParagraphStyle {
        max_lines: Some(0),
        ..ParagraphStyle::default()
    };
    let empty = layout_text(&mut text, content, &zero, Some(120.0));
    assert!(empty.lines().is_empty());
    assert_eq!(empty.size().width, 0.0);
    assert_eq!(empty.size().height, 0.0);
    assert!(empty.glyph_runs().is_empty());
    assert_eq!(empty.hit_test(Point::new(1.0, 1.0)), None);
    assert_eq!(empty.caret_rect(0, Affinity::Downstream), None);
}

#[test]
fn bidi_reorders_rtl_clusters() {
    let mut text = system();
    let content = "abc \u{05D0}\u{05D1}\u{05D2} def";
    let layout = layout_text(&mut text, content, &ParagraphStyle::default(), None);
    assert_eq!(layout.lines().len(), 1);
    let runs = layout.glyph_runs();
    let rtl_run = runs
        .iter()
        .find(|run| run.glyphs.iter().any(|glyph| glyph.cluster == 8))
        .expect("RTL run exists");
    let clusters: Vec<_> = rtl_run
        .glyphs
        .iter()
        .filter(|glyph| (4..10).contains(&glyph.cluster))
        .map(|glyph| glyph.cluster)
        .collect();
    assert_eq!(
        clusters,
        vec![8, 6, 4],
        "RTL clusters must run right-to-left"
    );
    let xs: Vec<_> = rtl_run
        .glyphs
        .iter()
        .filter(|glyph| (4..10).contains(&glyph.cluster))
        .map(|glyph| glyph.x)
        .collect();
    assert!(xs.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn hit_test_and_caret_round_trip() {
    let mut text = system();
    let content = "Hello";
    let layout = layout_text(&mut text, content, &ParagraphStyle::default(), None);
    let boundaries = content
        .char_indices()
        .map(|(index, _)| index)
        .chain(std::iter::once(content.len()));
    for index in boundaries {
        let caret = layout
            .caret_rect(index, Affinity::Downstream)
            .expect("caret at valid boundary");
        assert!(caret.size.height > 0.0);
        assert!(caret.size.width > 0.0);
        let point = Point::new(
            caret.origin.x + 0.5,
            caret.origin.y + caret.size.height * 0.5,
        );
        let hit = layout.hit_test(point).expect("hit test inside layout");
        assert_eq!(hit.byte_index, index, "hit test at boundary {index}");
        assert_eq!(hit.line, 0);
        let back = layout
            .caret_rect(hit.byte_index, hit.affinity)
            .expect("caret from hit");
        assert!((back.origin.x - caret.origin.x).abs() < 0.01);
    }
    assert_eq!(
        layout.hit_test(Point::new(-50.0, 5.0)).unwrap().byte_index,
        0
    );
    assert_eq!(
        layout.hit_test(Point::new(500.0, 5.0)).unwrap().byte_index,
        content.len()
    );
    assert_eq!(
        layout.caret_rect(content.len() + 1, Affinity::Downstream),
        None
    );
    assert_eq!(layout.hit_test(Point::new(f32::NAN, 1.0)), None);
    assert_eq!(layout.hit_test(Point::new(1.0, f32::INFINITY)), None);

    let wrapped = layout_text(
        &mut text,
        "hello world hello world",
        &ParagraphStyle::default(),
        Some(120.0),
    );
    let second_line = wrapped.lines()[1].range.start;
    let caret = wrapped
        .caret_rect(second_line, Affinity::Downstream)
        .unwrap();
    let hit = wrapped
        .hit_test(Point::new(
            caret.origin.x + 0.5,
            caret.origin.y + caret.size.height * 0.5,
        ))
        .unwrap();
    assert_eq!(hit.line, 1);
    assert_eq!(hit.byte_index, second_line);

    let clipped = layout_text(
        &mut text,
        "hello world hello world hello world",
        &ParagraphStyle {
            max_lines: Some(1),
            text_overflow: TextOverflow::Clip,
            ..ParagraphStyle::default()
        },
        Some(100.0),
    );
    assert_eq!(clipped.lines().len(), 1);
    assert!(
        clipped
            .caret_rect(clipped.lines()[0].range.end + 1, Affinity::Downstream)
            .is_none()
    );
}

#[test]
fn selection_rects_cover_single_and_multi_line_ranges() {
    let mut text = system();
    let content = "Hello world";
    let layout = layout_text(&mut text, content, &ParagraphStyle::default(), None);
    let rects = layout.selection_rects(0..5);
    assert_eq!(rects.len(), 1);
    let rect = rects[0];
    assert!(rect.size.width > 0.0 && rect.size.height > 0.0);
    let start = layout.caret_rect(0, Affinity::Downstream).unwrap();
    let end = layout.caret_rect(5, Affinity::Downstream).unwrap();
    assert!((rect.origin.x - start.origin.x).abs() < 0.5);
    assert!((rect.origin.x + rect.size.width - end.origin.x).abs() < 0.5);
    assert!(layout.selection_rects(3..3).is_empty());
    let (reversed_start, reversed_end) = (5, 2);
    assert!(
        layout
            .selection_rects(reversed_start..reversed_end)
            .is_empty()
    );
    let clamped = layout.selection_rects(6..500);
    assert_eq!(clamped.len(), 1);
    assert!(clamped[0].size.width > 0.0);

    let wrapped = layout_text(
        &mut text,
        "hello world hello world",
        &ParagraphStyle::default(),
        Some(120.0),
    );
    let wrapped_rects = wrapped.selection_rects(0..wrapped.lines().last().unwrap().range.end);
    assert!(wrapped_rects.len() >= 2);
    assert!(
        wrapped_rects
            .iter()
            .all(|rect| rect.size.width > 0.0 && rect.size.height > 0.0)
    );
    let clipped = layout_text(
        &mut text,
        "hello world hello world",
        &ParagraphStyle {
            max_lines: Some(1),
            text_overflow: TextOverflow::Clip,
            ..ParagraphStyle::default()
        },
        Some(120.0),
    );
    let all = clipped.selection_rects(0..content_len("hello world hello world"));
    assert!(all.iter().all(|rect| rect.origin.y < clipped.size().height));
}

fn content_len(text: &str) -> usize {
    text.len()
}

#[test]
fn emoji_falls_back_to_bundled_color_font() {
    let mut text = system();
    let content = "Hi \u{1F600}!";
    let layout = layout_text(&mut text, content, &ParagraphStyle::default(), None);
    let runs = layout.glyph_runs();
    assert!(
        runs.len() >= 3,
        "Latin, emoji and punctuation runs expected"
    );
    let emoji_run = runs
        .iter()
        .find(|run| run.glyphs.iter().any(|glyph| glyph.cluster == 3))
        .expect("emoji cluster run");
    assert!(
        emoji_run.font != runs[0].font,
        "emoji must use Twemoji fallback"
    );
    let emoji_glyphs: Vec<_> = emoji_run
        .glyphs
        .iter()
        .filter(|glyph| glyph.cluster == 3)
        .collect();
    assert_eq!(emoji_glyphs.len(), 1);
    assert_ne!(emoji_glyphs[0].glyph_id, 0, "emoji glyph must exist");
    assert!(
        runs.iter()
            .flat_map(|run| run.glyphs.iter())
            .all(|glyph| !(4..7).contains(&glyph.cluster)),
        "emoji cluster must not be split"
    );
    assert!(layout.caret_rect(3, Affinity::Downstream).is_some());
}

#[test]
fn rich_spans_use_families_sizes_colors_and_styles() {
    let mut text = system();
    let mut bold = style(24.0);
    bold.font_weight = 700;
    bold.color = Rgba::new(0.8, 0.1, 0.1, 1.0);
    bold.decoration = TextDecoration::Underline;
    bold.letter_spacing = 1.5;
    let mut italic = style(20.0);
    italic.font_style = FontStyle::Italic;
    let mut mono = style(20.0);
    mono.font_family = Some("JetBrains Mono".to_owned());
    let regular = span("aa", 20.0);
    let bold = TextSpan::new("bb", bold);
    let italic = TextSpan::new("cc", italic);
    let mono = TextSpan::new("iiWW", mono);
    let spans = [regular.clone(), bold, italic, mono];
    let layout = text
        .layout(&spans, &ParagraphStyle::default(), None, 1.0)
        .unwrap();
    let runs = layout.glyph_runs();
    assert!(runs.len() >= 4);
    let red_run = runs
        .iter()
        .find(|run| run.color == Rgba::new(0.8, 0.1, 0.1, 1.0))
        .expect("bold span run color");
    assert_eq!(red_run.font_size, 24.0);
    assert!(
        runs.iter()
            .any(|run| run.color == Rgba::BLACK && run.font_size == 20.0)
    );

    let normal_layout = layout_text(&mut text, "aa", &ParagraphStyle::default(), None);
    let normal_font = first_glyph(&normal_layout).0;
    let italic_only = [TextSpan::new("cc", italic_style())];
    let italic_layout = text
        .layout(&italic_only, &ParagraphStyle::default(), None, 1.0)
        .unwrap();
    let italic_font = first_glyph(&italic_layout).0;
    assert_ne!(italic_font, normal_font, "italic span must use italic face");

    let mono_only = [TextSpan::new("iiWW", mono_style())];
    let mono_layout = text
        .layout(&mono_only, &ParagraphStyle::default(), None, 1.0)
        .unwrap();
    let mono_run = &mono_layout.glyph_runs()[0];
    assert_ne!(mono_run.font, normal_font);
    let advances: Vec<f32> = mono_run.glyphs.iter().map(|glyph| glyph.advance).collect();
    assert!(
        advances
            .windows(2)
            .all(|pair| (pair[0] - pair[1]).abs() < 0.01)
    );

    let spaced = [TextSpan::new("abc", spaced_style())];
    let spaced_layout = text
        .layout(&spaced, &ParagraphStyle::default(), None, 1.0)
        .unwrap();
    let plain = layout_text(&mut text, "abc", &ParagraphStyle::default(), None);
    assert!(spaced_layout.size().width > plain.size().width + 4.0);

    let tabular = ParagraphStyle {
        tabular_numbers: true,
        ..ParagraphStyle::default()
    };
    let ones = layout_text(&mut text, "1111", &tabular, None);
    let zeros = layout_text(&mut text, "0000", &tabular, None);
    assert!((ones.size().width - zeros.size().width).abs() < 0.05);

    let decorated = layout_text(&mut text, "decorated", &ParagraphStyle::default(), None);
    assert!(!decorated.glyph_runs().is_empty());
}

fn italic_style() -> TextStyle {
    let mut style = style(20.0);
    style.font_style = FontStyle::Italic;
    style
}

fn mono_style() -> TextStyle {
    let mut style = style(20.0);
    style.font_family = Some("JetBrains Mono".to_owned());
    style
}

fn spaced_style() -> TextStyle {
    let mut style = style(20.0);
    style.letter_spacing = 4.0;
    style
}

#[test]
fn white_space_modes_and_line_height() {
    let mut text = system();
    let normal = layout_text(&mut text, "a   b", &ParagraphStyle::default(), None);
    let single = layout_text(&mut text, "a b", &ParagraphStyle::default(), None);
    assert!((normal.size().width - single.size().width).abs() < 0.05);
    assert_eq!(normal.lines().len(), 1);

    let collapsed_break = layout_text(&mut text, "a\nb", &ParagraphStyle::default(), None);
    assert_eq!(collapsed_break.lines().len(), 1);

    let pre = layout_text(
        &mut text,
        "a  b\nc",
        &ParagraphStyle {
            white_space: WhiteSpace::Pre,
            ..ParagraphStyle::default()
        },
        Some(50.0),
    );
    assert_eq!(pre.lines().len(), 2);
    assert!(pre.size().width > normal.size().width);

    let pre_wrap = layout_text(
        &mut text,
        "a  b c d e f",
        &ParagraphStyle {
            white_space: WhiteSpace::PreWrap,
            ..ParagraphStyle::default()
        },
        Some(60.0),
    );
    assert!(pre_wrap.lines().len() >= 2);

    let pre_line = layout_text(
        &mut text,
        "a   b\nc",
        &ParagraphStyle {
            white_space: WhiteSpace::PreLine,
            ..ParagraphStyle::default()
        },
        None,
    );
    assert_eq!(pre_line.lines().len(), 2);

    let px = ParagraphStyle {
        line_height: LineHeight::Px(30.0),
        white_space: WhiteSpace::PreLine,
        ..ParagraphStyle::default()
    };
    let layout = layout_text(&mut text, "line one\nline two", &px, None);
    assert_eq!(layout.lines().len(), 2);
    assert!((layout.size().height - 60.0).abs() < 0.01);

    let multiplier = ParagraphStyle {
        line_height: LineHeight::Multiplier(2.0),
        white_space: WhiteSpace::PreLine,
        ..ParagraphStyle::default()
    };
    let spans = [span("one\ntwo", 16.0)];
    let layout = text.layout(&spans, &multiplier, None, 1.0).unwrap();
    assert_eq!(layout.lines().len(), 2);
    assert!((layout.size().height - 64.0).abs() < 0.01);

    let rem = ParagraphStyle {
        line_height: LineHeight::Rem(2.0),
        white_space: WhiteSpace::PreLine,
        ..ParagraphStyle::default()
    };
    let px32 = ParagraphStyle {
        line_height: LineHeight::Px(32.0),
        white_space: WhiteSpace::PreLine,
        ..ParagraphStyle::default()
    };
    let rem_layout = text.layout(&spans, &rem, None, 1.0).unwrap();
    let px_layout = text.layout(&spans, &px32, None, 1.0).unwrap();
    assert_eq!(rem_layout.lines().len(), 2);
    assert!((rem_layout.size().height - 64.0).abs() < 0.01);
    assert!((rem_layout.size().height - px_layout.size().height).abs() < 0.01);
    assert!(
        !Rc::ptr_eq(&rem_layout, &px_layout),
        "rem and px keys must remain distinct"
    );
}

#[test]
fn alignment_offsets_glyphs() {
    let mut text = system();
    let spans = [span("hi", 20.0)];
    let left = ParagraphStyle {
        align: TextAlign::Left,
        ..ParagraphStyle::default()
    };
    let center = ParagraphStyle {
        align: TextAlign::Center,
        ..ParagraphStyle::default()
    };
    let right = ParagraphStyle {
        align: TextAlign::Right,
        ..ParagraphStyle::default()
    };
    let left_layout = text.layout(&spans, &left, Some(200.0), 1.0).unwrap();
    let center_layout = text.layout(&spans, &center, Some(200.0), 1.0).unwrap();
    let right_layout = text.layout(&spans, &right, Some(200.0), 1.0).unwrap();
    let left_x = left_layout.glyph_runs()[0].glyphs.first().unwrap().x;
    let center_x = center_layout.glyph_runs()[0].glyphs.first().unwrap().x;
    let right_x = right_layout.glyph_runs()[0].glyphs.first().unwrap().x;
    assert!(left_x < 1.0);
    assert!(center_x > 50.0);
    assert!(right_x > center_x + 50.0);
    assert!((center_layout.size().width - left_layout.size().width).abs() < 0.05);
}

#[test]
fn layout_cache_reuses_and_invalidates() {
    let mut text = system();
    let spans = [span("cached text", 20.0)];
    let paragraph = ParagraphStyle::default();
    let a = text.layout(&spans, &paragraph, Some(100.0), 1.0).unwrap();
    let b = text.layout(&spans, &paragraph, Some(100.0), 1.0).unwrap();
    assert!(Rc::ptr_eq(&a, &b), "identical requests must hit the cache");
    let c = text.layout(&spans, &paragraph, Some(150.0), 1.0).unwrap();
    assert!(
        !Rc::ptr_eq(&a, &c),
        "different widths must not share entries"
    );
    let d = text.layout(&spans, &paragraph, Some(100.0), 2.0).unwrap();
    assert!(
        Rc::ptr_eq(&a, &d),
        "scale does not change the logical layout and must share entries"
    );
    let other = [span("other", 20.0)];
    let e = text.layout(&other, &paragraph, Some(100.0), 1.0).unwrap();
    assert!(
        !Rc::ptr_eq(&a, &e),
        "different content must not share entries"
    );
    let extra = text
        .register_font("RuiTestBitmapEmoji", BITMAP_EMOJI_FONT.to_vec())
        .unwrap();
    assert!(extra.0 >= 5);
    let after = text.layout(&spans, &paragraph, Some(100.0), 1.0).unwrap();
    assert!(
        !Rc::ptr_eq(&a, &after),
        "registering a font must invalidate the cache"
    );
}

#[test]
fn layout_rejects_invalid_parameters() {
    let mut text = system();
    let spans = [span("x", 20.0)];
    let paragraph = ParagraphStyle::default();
    assert!(matches!(
        text.layout(&spans, &paragraph, Some(-1.0), 1.0),
        Err(TextError::Layout(_))
    ));
    assert!(matches!(
        text.layout(&spans, &paragraph, Some(f32::NAN), 1.0),
        Err(TextError::Layout(_))
    ));
    assert!(matches!(
        text.layout(&spans, &paragraph, None, 0.0),
        Err(TextError::Layout(_))
    ));
    assert!(matches!(
        text.layout(&spans, &paragraph, None, f32::INFINITY),
        Err(TextError::Layout(_))
    ));
    let mut bad_size = [span("x", 20.0)];
    bad_size[0].style.font_size = 0.0;
    assert!(matches!(
        text.layout(&bad_size, &paragraph, None, 1.0),
        Err(TextError::Layout(_))
    ));
    let mut bad_spacing = [span("x", 20.0)];
    bad_spacing[0].style.letter_spacing = f32::NAN;
    assert!(matches!(
        text.layout(&bad_spacing, &paragraph, None, 1.0),
        Err(TextError::Layout(_))
    ));
    let bad_height = ParagraphStyle {
        line_height: LineHeight::Px(-2.0),
        ..ParagraphStyle::default()
    };
    assert!(matches!(
        text.layout(&spans, &bad_height, None, 1.0),
        Err(TextError::Layout(_))
    ));
    let bad_rem = ParagraphStyle {
        line_height: LineHeight::Rem(-1.0),
        ..ParagraphStyle::default()
    };
    assert!(matches!(
        text.layout(&spans, &bad_rem, None, 1.0),
        Err(TextError::Layout(_))
    ));
    assert_eq!(
        text.layout(&[], &paragraph, None, 1.0)
            .unwrap()
            .size()
            .width,
        0.0
    );
}

#[test]
fn font_registration_validates_and_exposes_custom_font() {
    let mut text = system();
    let font = BITMAP_EMOJI_FONT.to_vec();
    assert!(matches!(
        text.register_font("", font.clone()),
        Err(TextError::FontLoad(_))
    ));
    assert!(matches!(
        text.register_font("   ", font.clone()),
        Err(TextError::FontLoad(_))
    ));
    assert!(matches!(
        text.register_font("Empty", Vec::new()),
        Err(TextError::FontLoad(_))
    ));
    assert!(matches!(
        text.register_font("Broken", vec![1, 2, 3, 4]),
        Err(TextError::FontLoad(_))
    ));
    let id = text
        .register_font("RuiTestBitmapEmoji", font)
        .expect("valid fixture font");
    assert!(id.0 >= 5);
    let mut custom = style(32.0);
    custom.font_family = Some("RuiTestBitmapEmoji".to_owned());
    let layout = text
        .layout(
            &[TextSpan::new("\u{1F600}", custom)],
            &ParagraphStyle::default(),
            None,
            1.0,
        )
        .unwrap();
    let run = &layout.glyph_runs()[0];
    assert_eq!(run.font, id);
    assert_eq!(run.glyphs.len(), 1);
    assert_eq!(run.glyphs.first().unwrap().glyph_id, 1);

    let mut missing = style(20.0);
    missing.font_family = Some("Missing Family Name".to_owned());
    let fallback = text
        .layout(
            &[TextSpan::new("hello", missing)],
            &ParagraphStyle::default(),
            None,
            1.0,
        )
        .unwrap();
    assert!(!fallback.glyph_runs().is_empty());
    assert!(fallback.size().width > 0.0);
}

#[test]
fn rasterizes_grayscale_outline_deterministically() {
    let mut text = system();
    let layout = layout_text(&mut text, "A", &ParagraphStyle::default(), None);
    let (font, size_px, glyph_id) = first_glyph(&layout);
    let req = request(font, size_px, glyph_id);
    let bitmap = text.rasterize_glyph(&req).expect("outline raster");
    assert_eq!(bitmap.format, GlyphFormat::Grayscale);
    assert!(bitmap.width > 0 && bitmap.height > 0);
    assert_eq!(bitmap.data.len(), (bitmap.width * bitmap.height) as usize);
    assert!(bitmap.data.iter().any(|&coverage| coverage > 0));
    assert!(bitmap.advance > 0.0);
    assert!(bitmap.top < 0, "glyphs sit above the baseline");
    assert!(bitmap.top + bitmap.height as i32 <= 2);
    assert_eq!(bitmap.left, 0);
    let again = text.rasterize_glyph(&req).unwrap();
    assert_eq!(bitmap, again);
    let mut fresh = system();
    assert_eq!(bitmap, fresh.rasterize_glyph(&req).unwrap());

    let space_layout = layout_text(&mut text, "A A", &ParagraphStyle::default(), None);
    let runs = space_layout.glyph_runs();
    let space_glyph = runs
        .iter()
        .flat_map(|run| run.glyphs.iter())
        .find(|glyph| glyph.cluster == 1)
        .expect("space glyph");
    let space = text
        .rasterize_glyph(&request(
            runs[0].font,
            runs[0].font_size,
            space_glyph.glyph_id,
        ))
        .expect("space raster");
    assert_eq!(space.format, GlyphFormat::Grayscale);
    assert_eq!(space.width, 0);
    assert_eq!(space.height, 0);
    assert!(space.data.is_empty());
    assert!(space.advance > 0.0);
}

#[test]
fn rasterizes_subpixel_quarters_and_oblique() {
    let mut text = system();
    let layout = layout_text(&mut text, "A", &ParagraphStyle::default(), None);
    let (font, size_px, glyph_id) = first_glyph(&layout);
    let mut base = request(font, size_px, glyph_id);
    let zero = text.rasterize_glyph(&base).unwrap();
    base.subpixel_x = 0.25;
    let quarter = text.rasterize_glyph(&base).unwrap();
    base.subpixel_x = 0.26;
    let quarter_rounded = text.rasterize_glyph(&base).unwrap();
    assert_eq!(quarter, quarter_rounded, "subpixels quantize to quarters");
    base.subpixel_x = 0.5;
    let half = text.rasterize_glyph(&base).unwrap();
    assert_ne!(zero, quarter);
    assert_ne!(zero, half);

    let mut oblique = request(font, size_px, glyph_id);
    oblique.synthetic_oblique = Some(12.0);
    let slanted = text.rasterize_glyph(&oblique).unwrap();
    assert_eq!(slanted.format, GlyphFormat::Grayscale);
    assert_eq!(slanted, text.rasterize_glyph(&oblique).unwrap());
    assert_ne!(slanted, zero);
    assert!(slanted.data.iter().any(|&coverage| coverage > 0));
}

#[test]
fn rasterizes_variable_weight_axis() {
    let mut text = system();
    let layout = layout_text(&mut text, "A", &ParagraphStyle::default(), None);
    let (font, size_px, glyph_id) = first_glyph(&layout);
    let tag = u32::from_be_bytes(*b"wght");
    let regular_vars = [(tag, 400.0)];
    let bold_vars = [(tag, 800.0)];
    let mut regular_req = request(font, size_px, glyph_id);
    regular_req.variations = &regular_vars;
    let mut bold_req = request(font, size_px, glyph_id);
    bold_req.variations = &bold_vars;
    let regular = text.rasterize_glyph(&regular_req).unwrap();
    let bold = text.rasterize_glyph(&bold_req).unwrap();
    assert_eq!(regular.format, GlyphFormat::Grayscale);
    assert_eq!(bold.format, GlyphFormat::Grayscale);
    assert_ne!(regular, bold);
    assert!(
        bold.data.iter().map(|&c| u64::from(c)).sum::<u64>()
            > regular.data.iter().map(|&c| u64::from(c)).sum::<u64>()
    );
}

#[test]
fn rasterizes_color_emoji_deterministically() {
    let mut text = system();
    let layout = layout_text(&mut text, "\u{1F600}", &ParagraphStyle::default(), None);
    let (font, size_px, glyph_id) = first_glyph(&layout);
    let req = request(font, size_px, glyph_id);
    let bitmap = text.rasterize_glyph(&req).expect("COLR emoji raster");
    assert_eq!(bitmap.format, GlyphFormat::Color);
    assert!(bitmap.width > 0 && bitmap.height > 0);
    assert_eq!(
        bitmap.data.len(),
        (bitmap.width * bitmap.height * 4) as usize
    );
    let opaque = bitmap
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[3] > 0)
        .count();
    let colored = bitmap
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[3] > 0 && (pixel[0] != pixel[1] || pixel[1] != pixel[2]))
        .count();
    assert!(opaque > 100);
    assert!(colored > 50, "Twemoji output must contain color pixels");
    let edge_pixels: Vec<_> = bitmap
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[3] > 0 && pixel[3] < 255)
        .collect();
    assert!(
        !edge_pixels.is_empty(),
        "COLR emoji must have antialiased edge pixels"
    );
    assert!(
        edge_pixels
            .iter()
            .any(|pixel| pixel[0].max(pixel[1]).max(pixel[2]) > pixel[3]),
        "edge pixels must be straight alpha, not premultiplied"
    );
    assert!(bitmap.advance > 0.0);
    assert_eq!(bitmap, text.rasterize_glyph(&req).unwrap());
    let mut fresh = system();
    assert_eq!(bitmap, fresh.rasterize_glyph(&req).unwrap());
}

#[test]
fn rasterizes_bitmap_strike_emoji() {
    let mut text = system();
    let id = text
        .register_font("RuiTestBitmapEmoji", BITMAP_EMOJI_FONT.to_vec())
        .unwrap();
    let mut custom = style(32.0);
    custom.font_family = Some("RuiTestBitmapEmoji".to_owned());
    let layout = text
        .layout(
            &[TextSpan::new("\u{1F600}", custom)],
            &ParagraphStyle::default(),
            None,
            1.0,
        )
        .unwrap();
    let glyph = layout.glyph_runs()[0].glyphs.first().unwrap();
    let req = request(id, 32.0, glyph.glyph_id);
    let bitmap = text.rasterize_glyph(&req).expect("sbix bitmap raster");
    assert_eq!(bitmap.format, GlyphFormat::Color);
    assert_eq!((bitmap.width, bitmap.height), (32, 32));
    assert_eq!((bitmap.left, bitmap.top), (0, -32));
    assert!((bitmap.advance - 32.0).abs() < 0.01);
    assert_eq!(bitmap.data.len(), 32 * 32 * 4);
    let pixel = |x: usize, y: usize| {
        let index = (y * 32 + x) * 4;
        [
            bitmap.data[index],
            bitmap.data[index + 1],
            bitmap.data[index + 2],
            bitmap.data[index + 3],
        ]
    };
    assert_eq!(pixel(0, 0), [220, 30, 30, 255]);
    assert_eq!(pixel(31, 0), [30, 190, 60, 255]);
    assert_eq!(pixel(0, 31), [30, 60, 220, 255]);
    assert_eq!(pixel(31, 31), [240, 210, 30, 255]);
    assert_eq!(bitmap, text.rasterize_glyph(&req).unwrap());

    let scaled = text
        .rasterize_glyph(&request(id, 16.0, glyph.glyph_id))
        .unwrap();
    assert_eq!(scaled.format, GlyphFormat::Color);
    assert_eq!((scaled.width, scaled.height), (16, 16));
    assert_eq!((scaled.left, scaled.top), (0, -16));
    assert_eq!(scaled.data.len(), 16 * 16 * 4);
}

#[test]
fn rasterizer_rejects_invalid_requests() {
    let mut text = system();
    let layout = layout_text(&mut text, "A", &ParagraphStyle::default(), None);
    let (font, size_px, glyph_id) = first_glyph(&layout);
    let mut req = request(font, size_px, glyph_id);
    req.size_px = 0.0;
    assert_eq!(text.rasterize_glyph(&req), None);
    req.size_px = f32::NAN;
    assert_eq!(text.rasterize_glyph(&req), None);
    let mut req = request(font, size_px, glyph_id);
    req.subpixel_x = f32::NAN;
    assert_eq!(text.rasterize_glyph(&req), None);
    let mut req = request(font, size_px, glyph_id);
    req.synthetic_oblique = Some(f32::INFINITY);
    assert_eq!(text.rasterize_glyph(&req), None);
    assert_eq!(
        text.rasterize_glyph(&request(font, size_px, u32::MAX)),
        None
    );
    assert_eq!(
        text.rasterize_glyph(&request(FontId(9999), size_px, glyph_id)),
        None
    );
}

#[test]
fn font_instances_encode_variation_and_synthesis() {
    let mut text = system();
    let paragraph = ParagraphStyle::default();

    let mut regular_style = style(24.0);
    regular_style.font_weight = 400;
    let mut bold_style = style(24.0);
    bold_style.font_weight = 700;
    let regular_layout = text
        .layout(&[TextSpan::new("A", regular_style)], &paragraph, None, 1.0)
        .unwrap();
    let bold_layout = text
        .layout(&[TextSpan::new("A", bold_style)], &paragraph, None, 1.0)
        .unwrap();
    let (regular_font, size_px, regular_glyph) = first_glyph(&regular_layout);
    let (bold_font, _, bold_glyph) = first_glyph(&bold_layout);
    assert_ne!(
        regular_font, bold_font,
        "weight 400 and 700 must map to distinct font instances"
    );
    assert_eq!(regular_glyph, bold_glyph);
    let coverage =
        |bitmap: &GlyphBitmap| -> u64 { bitmap.data.iter().map(|&value| u64::from(value)).sum() };
    let regular_bitmap = text
        .rasterize_glyph(&request(regular_font, size_px, regular_glyph))
        .unwrap();
    let bold_bitmap = text
        .rasterize_glyph(&request(bold_font, size_px, bold_glyph))
        .unwrap();
    assert_eq!(regular_bitmap.format, GlyphFormat::Grayscale);
    assert_eq!(bold_bitmap.format, GlyphFormat::Grayscale);
    assert_ne!(
        regular_bitmap, bold_bitmap,
        "stored weight axis must be used when variations are empty"
    );
    assert!(
        coverage(&bold_bitmap) > coverage(&regular_bitmap),
        "weight 700 must have more coverage than 400"
    );

    let wght = u32::from_be_bytes(*b"wght");
    let regular_variations = [(wght, 400.0)];
    let mut override_request = request(bold_font, size_px, bold_glyph);
    override_request.variations = &regular_variations;
    let overridden = text.rasterize_glyph(&override_request).unwrap();
    assert_eq!(
        overridden, regular_bitmap,
        "request.variations must override stored axes"
    );

    let static_id = text
        .register_font("RuiTestStatic", STATIC_OUTLINE_FONT.to_vec())
        .unwrap();
    let mut static_style = style(24.0);
    static_style.font_family = Some("RuiTestStatic".to_owned());
    let normal_layout = text
        .layout(
            &[TextSpan::new("A", static_style.clone())],
            &paragraph,
            None,
            1.0,
        )
        .unwrap();
    let (normal_font, size_px, normal_glyph) = first_glyph(&normal_layout);
    assert_eq!(
        normal_font, static_id,
        "registered FontId must match the default instance of its face"
    );
    let cached = text
        .layout(
            &[TextSpan::new("A", static_style.clone())],
            &paragraph,
            None,
            1.0,
        )
        .unwrap();
    assert!(Rc::ptr_eq(&normal_layout, &cached));
    assert_eq!(first_glyph(&cached).0, normal_font);
    let normal_bitmap = text
        .rasterize_glyph(&request(normal_font, size_px, normal_glyph))
        .unwrap();
    assert_eq!(normal_bitmap.format, GlyphFormat::Grayscale);

    let mut static_bold_style = static_style.clone();
    static_bold_style.font_weight = 700;
    let static_bold_layout = text
        .layout(
            &[TextSpan::new("A", static_bold_style)],
            &paragraph,
            None,
            1.0,
        )
        .unwrap();
    let (static_bold_font, _, static_bold_glyph) = first_glyph(&static_bold_layout);
    assert_ne!(
        static_bold_font, normal_font,
        "synthetic bold must use a distinct instance"
    );
    let static_bold_bitmap = text
        .rasterize_glyph(&request(static_bold_font, size_px, static_bold_glyph))
        .unwrap();
    assert_eq!(static_bold_bitmap.format, GlyphFormat::Grayscale);
    assert_ne!(static_bold_bitmap, normal_bitmap);
    assert!(
        coverage(&static_bold_bitmap) > coverage(&normal_bitmap),
        "synthetic bold must add coverage"
    );

    let mut static_italic_style = static_style;
    static_italic_style.font_style = FontStyle::Italic;
    let italic_layout = text
        .layout(
            &[TextSpan::new("A", static_italic_style)],
            &paragraph,
            None,
            1.0,
        )
        .unwrap();
    let (italic_font, _, italic_glyph) = first_glyph(&italic_layout);
    assert_ne!(
        italic_font, normal_font,
        "synthetic oblique must use a distinct instance"
    );
    let italic_bitmap = text
        .rasterize_glyph(&request(italic_font, size_px, italic_glyph))
        .unwrap();
    assert_eq!(italic_bitmap.format, GlyphFormat::Grayscale);
    assert_ne!(italic_bitmap, normal_bitmap);
    let mut upright_request = request(italic_font, size_px, italic_glyph);
    upright_request.synthetic_oblique = Some(0.0);
    assert_eq!(
        text.rasterize_glyph(&upright_request).unwrap(),
        normal_bitmap,
        "request.synthetic_oblique must override the stored skew"
    );
}

#[test]
fn decorations_report_underline_and_strikethrough() {
    let mut text = system();
    let paragraph = ParagraphStyle::default();
    let plain = layout_text(&mut text, "plain", &paragraph, None);
    assert!(plain.decorations().is_empty());

    let underline_color = Rgba::new(0.9, 0.1, 0.1, 1.0);
    let strike_color = Rgba::new(0.1, 0.2, 0.9, 1.0);
    let mut underlined = style(24.0);
    underlined.color = underline_color;
    underlined.decoration = TextDecoration::Underline;
    let mut struck = style(24.0);
    struck.color = strike_color;
    struck.decoration = TextDecoration::LineThrough;
    let spans = [
        TextSpan::new("ab", underlined.clone()),
        TextSpan::new("cd", struck),
    ];
    let layout = text.layout(&spans, &paragraph, None, 1.0).unwrap();
    let decorations = layout.decorations();
    assert_eq!(decorations.len(), 2, "one stroke per decorated run");
    let baseline = layout.lines()[0].baseline;
    let underline = decorations
        .iter()
        .find(|line| line.color == underline_color)
        .expect("underline stroke");
    let strike = decorations
        .iter()
        .find(|line| line.color == strike_color)
        .expect("strikethrough stroke");
    for line in &decorations {
        assert!(line.rect.size.width > 0.0);
        assert!(line.rect.size.height >= 1.0);
        assert!(line.rect.origin.x.is_finite() && line.rect.origin.y.is_finite());
    }
    assert!(
        underline.rect.origin.y > baseline,
        "underline must sit below the baseline"
    );
    assert!(
        strike.rect.origin.y < baseline,
        "strikethrough must sit above the baseline"
    );
    assert!(underline.rect.origin.x < 1.0);

    let mut tiny_style = style(2.0);
    tiny_style.decoration = TextDecoration::Underline;
    let tiny = text
        .layout(&[TextSpan::new("ab", tiny_style)], &paragraph, None, 1.0)
        .unwrap();
    let tiny_decorations = tiny.decorations();
    assert!(!tiny_decorations.is_empty());
    assert!(
        tiny_decorations
            .iter()
            .all(|line| line.rect.size.height >= 1.0),
        "strokes must be at least one pixel thick"
    );

    let clipped = text
        .layout(
            &[TextSpan::new("ab\ncd", underlined)],
            &ParagraphStyle {
                max_lines: Some(1),
                white_space: WhiteSpace::PreLine,
                text_overflow: TextOverflow::Clip,
                ..ParagraphStyle::default()
            },
            None,
            1.0,
        )
        .unwrap();
    assert_eq!(clipped.lines().len(), 1);
    let clipped_decorations = clipped.decorations();
    assert_eq!(
        clipped_decorations.len(),
        1,
        "only visible lines contribute decorations"
    );
    assert!(clipped_decorations[0].rect.origin.y < clipped.size().height);
}

#[test]
fn alignment_offsets_nowrap_and_pre_relative_to_width() {
    let mut text = system();
    let spans = [span("hi", 20.0)];
    for white_space in [WhiteSpace::NoWrap, WhiteSpace::Pre] {
        let make = |align| ParagraphStyle {
            align,
            white_space,
            ..ParagraphStyle::default()
        };
        let left = text
            .layout(&spans, &make(TextAlign::Left), Some(200.0), 1.0)
            .unwrap();
        let center = text
            .layout(&spans, &make(TextAlign::Center), Some(200.0), 1.0)
            .unwrap();
        let right = text
            .layout(&spans, &make(TextAlign::Right), Some(200.0), 1.0)
            .unwrap();
        for layout in [&left, &center, &right] {
            assert_eq!(layout.lines().len(), 1, "text must stay on one line");
        }
        let x = |layout: &Rc<dyn TextLayout>| layout.glyph_runs()[0].glyphs.first().unwrap().x;
        assert!(x(&left) < 1.0);
        assert!(
            x(&center) > x(&left) + 50.0,
            "center must align relative to max_width"
        );
        assert!(
            x(&right) > x(&center) + 50.0,
            "right must align relative to max_width"
        );
    }

    let long = [span("abcdefghijklmnopqrstuvwxyz", 20.0)];
    for white_space in [WhiteSpace::NoWrap, WhiteSpace::Pre] {
        for align in [TextAlign::Center, TextAlign::Right] {
            let layout = text
                .layout(
                    &long,
                    &ParagraphStyle {
                        align,
                        white_space,
                        ..ParagraphStyle::default()
                    },
                    Some(40.0),
                    1.0,
                )
                .unwrap();
            assert_eq!(layout.lines().len(), 1);
            let x = layout.glyph_runs()[0].glyphs.first().unwrap().x;
            assert!(
                x < 1.0,
                "overflowing {white_space:?} text aligned {align:?} must start left"
            );
        }
    }
}

#[test]
fn layout_cache_keeps_five_hundred_layouts() {
    let mut text = system();
    let paragraph = ParagraphStyle::default();
    let texts: Vec<String> = (0..500)
        .map(|index| format!("cached line {index} with some words"))
        .collect();
    let first: Vec<Rc<dyn TextLayout>> = texts
        .iter()
        .map(|content| {
            let spans = [span(content, 16.0)];
            text.layout(&spans, &paragraph, Some(300.0), 1.0).unwrap()
        })
        .collect();
    for (content, original) in texts.iter().zip(&first) {
        let spans = [span(content, 16.0)];
        let second = text.layout(&spans, &paragraph, Some(300.0), 2.0).unwrap();
        assert!(
            Rc::ptr_eq(original, &second),
            "layout for {content:?} must survive 500 entries and ignore scale"
        );
    }
}

#[test]
fn layout_cache_byte_budget_evicts_streamed_layouts() {
    let mut text = system();
    let paragraph = ParagraphStyle::default();
    // Each layout of this size estimates at roughly a megabyte, so eighty of
    // them exceed the 64 MiB byte budget while staying far below the 4096
    // entry limit.
    let layout = |text: &mut ParleyTextSystem, index: usize| {
        let spans = [span(
            &format!("{index}: {}", "streamed text line ".repeat(600)),
            16.0,
        )];
        text.layout(&spans, &paragraph, Some(400.0), 1.0).unwrap()
    };

    let first = layout(&mut text, 0);
    for index in 1..80 {
        layout(&mut text, index);
    }
    // Touch a recent entry so it becomes the most recently used one.
    let touched = layout(&mut text, 70);
    for index in 80..90 {
        layout(&mut text, index);
    }

    let first_again = layout(&mut text, 0);
    assert!(
        !Rc::ptr_eq(&first, &first_again),
        "the oldest streamed layout must be evicted by the byte budget"
    );
    let touched_again = layout(&mut text, 70);
    assert!(
        Rc::ptr_eq(&touched, &touched_again),
        "a recently used layout must survive the byte budget eviction"
    );
}

#[test]
fn pre_and_prewrap_preserve_input_byte_indices() {
    let mut text = system();
    let content = "ab\tcd\nef";
    let pre = ParagraphStyle {
        white_space: WhiteSpace::Pre,
        ..ParagraphStyle::default()
    };
    let layout = layout_text(&mut text, content, &pre, None);
    assert_eq!(layout.lines().len(), 2);
    assert_eq!(layout.lines()[0].range.start, 0);
    assert_eq!(
        layout.lines()[0].range.end,
        6,
        "the first line includes its newline byte"
    );
    assert_eq!(layout.lines()[1].range.start, 6);
    assert_eq!(layout.lines()[1].range.end, 8);
    let clusters: Vec<usize> = layout
        .glyph_runs()
        .into_iter()
        .flat_map(|run| run.glyphs)
        .map(|glyph| glyph.cluster)
        .collect();
    for expected in [3, 4, 6, 7] {
        assert!(
            clusters.contains(&expected),
            "glyph cluster {expected} must reference the input text: {clusters:?}"
        );
    }
    assert!(
        clusters
            .iter()
            .all(|&cluster| cluster < content.len() && content.is_char_boundary(cluster))
    );
    for boundary in [0, 2, 3, 5, 6, 7, 8] {
        assert!(
            layout.caret_rect(boundary, Affinity::Downstream).is_some(),
            "caret at input byte {boundary} must exist"
        );
    }
    let caret = layout.caret_rect(6, Affinity::Downstream).unwrap();
    let hit = layout
        .hit_test(Point::new(
            caret.origin.x + 0.5,
            caret.origin.y + caret.size.height * 0.5,
        ))
        .unwrap();
    assert_eq!(hit.byte_index, 6);
    assert_eq!(hit.line, 1);

    let wrapped_content = "ab\tcd ef\ngh";
    let pre_wrap = ParagraphStyle {
        white_space: WhiteSpace::PreWrap,
        ..ParagraphStyle::default()
    };
    let wrapped = layout_text(&mut text, wrapped_content, &pre_wrap, Some(60.0));
    assert!(wrapped.lines().len() >= 2);
    let first = &wrapped.lines()[0];
    let last = wrapped.lines().last().unwrap();
    assert_eq!(first.range.start, 0);
    assert_eq!(last.range.end, wrapped_content.len());
    for line in wrapped.lines() {
        assert!(line.range.start <= line.range.end);
        assert!(
            wrapped_content.is_char_boundary(line.range.start)
                && wrapped_content.is_char_boundary(line.range.end)
        );
    }
    let wrapped_clusters: Vec<usize> = wrapped
        .glyph_runs()
        .into_iter()
        .flat_map(|run| run.glyphs)
        .map(|glyph| glyph.cluster)
        .collect();
    for expected in [6, 9, 10] {
        assert!(
            wrapped_clusters.contains(&expected),
            "wrapped glyph cluster {expected} must reference the input text: {wrapped_clusters:?}"
        );
    }
    assert!(wrapped_clusters.iter().all(
        |&cluster| cluster < wrapped_content.len() && wrapped_content.is_char_boundary(cluster)
    ));
    let wrapped_caret = wrapped.caret_rect(9, Affinity::Downstream).unwrap();
    assert!(
        wrapped
            .hit_test(Point::new(
                wrapped_caret.origin.x + 0.5,
                wrapped_caret.origin.y + wrapped_caret.size.height * 0.5,
            ))
            .is_some()
    );
}

/// Right- and centre-aligned text must align to the exact box width; the
/// wrap tolerance may only widen the line-break decision.
#[test]
fn alignment_uses_the_exact_box_width() {
    let mut text = system();
    let spans = [span("hi", 20.0)];
    let natural = text
        .layout(&spans, &ParagraphStyle::default(), None, 1.0)
        .unwrap();
    let natural_width = natural.size().width;
    let box_width = natural_width + 40.0;

    let right = ParagraphStyle {
        align: TextAlign::Right,
        ..ParagraphStyle::default()
    };
    let right_layout = text.layout(&spans, &right, Some(box_width), 1.0).unwrap();
    let run = &right_layout.glyph_runs()[0];
    let last = run.glyphs.last().expect("glyph");
    let right_edge = last.x + last.advance;
    assert!(
        (right_edge - box_width).abs() < 0.05,
        "right-aligned text must end at the box edge {box_width}, got {right_edge}"
    );

    let center = ParagraphStyle {
        align: TextAlign::Center,
        ..ParagraphStyle::default()
    };
    let center_layout = text.layout(&spans, &center, Some(box_width), 1.0).unwrap();
    let run = &center_layout.glyph_runs()[0];
    let first = run.glyphs.first().expect("glyph");
    let last = run.glyphs.last().expect("glyph");
    let left_edge = first.x;
    let right_edge = last.x + last.advance;
    let expected_left = (box_width - natural_width) / 2.0;
    assert!(
        (left_edge - expected_left).abs() < 0.05,
        "centred text must start at {expected_left}, got {left_edge}"
    );
    assert!(
        ((left_edge + right_edge) / 2.0 - box_width / 2.0).abs() < 0.05,
        "centred text must be centred on the box, got [{left_edge}, {right_edge}]"
    );
}

/// An ellipsised line must never exceed the real box width, even though the
/// line-break decision uses a tolerance.
#[test]
fn ellipsised_line_never_exceeds_the_box_width() {
    let mut text = system();
    let spans = [span("abcdefghijklmnopqrstuvwxyz", 20.0)];
    let natural = text
        .layout(&spans, &ParagraphStyle::default(), None, 1.0)
        .unwrap();
    let natural_width = natural.size().width;
    let ellipsis_layout = layout_text(&mut text, "…", &ParagraphStyle::default(), None);
    let (_, _, ellipsis_glyph) = first_glyph(&ellipsis_layout);
    let paragraph = ParagraphStyle {
        white_space: WhiteSpace::NoWrap,
        text_overflow: TextOverflow::Ellipsis,
        ..ParagraphStyle::default()
    };
    // Boxes well below the tolerance window: the text genuinely overflows and
    // must be ellipsised to fit the real box width.
    for step in 0..77 {
        let box_width = natural_width - 40.0 + step as f32 * 0.5;
        let layout = text
            .layout(&spans, &paragraph, Some(box_width), 1.0)
            .unwrap();
        let glyphs: Vec<_> = layout
            .glyph_runs()
            .into_iter()
            .flat_map(|run| run.glyphs)
            .collect();
        assert_eq!(
            glyphs.last().map(|glyph| glyph.glyph_id),
            Some(ellipsis_glyph),
            "text at box {box_width} must be ellipsised"
        );
        assert!(
            layout.size().width <= box_width + 0.01,
            "ellipsised line at box {box_width} must not exceed it, got width {}",
            layout.size().width
        );
    }
}

/// A text that fits only through the wrap tolerance must not be ellipsised.
#[test]
fn text_fitting_only_through_tolerance_is_not_ellipsised() {
    let mut text = system();
    let spans = [span("hi", 20.0)];
    let natural = text
        .layout(&spans, &ParagraphStyle::default(), None, 1.0)
        .unwrap();
    let natural_width = natural.size().width;
    let ellipsis_layout = layout_text(&mut text, "…", &ParagraphStyle::default(), None);
    let (_, _, ellipsis_glyph) = first_glyph(&ellipsis_layout);

    let paragraph = ParagraphStyle {
        white_space: WhiteSpace::NoWrap,
        text_overflow: TextOverflow::Ellipsis,
        ..ParagraphStyle::default()
    };
    // 0.5 px narrower than the text: fits only through the 1 px tolerance.
    let box_width = natural_width - 0.5;
    let layout = text
        .layout(&spans, &paragraph, Some(box_width), 1.0)
        .unwrap();
    assert_eq!(layout.lines().len(), 1);
    let glyphs: Vec<_> = layout
        .glyph_runs()
        .into_iter()
        .flat_map(|run| run.glyphs)
        .collect();
    assert_eq!(glyphs.len(), 2, "the full text must be kept");
    assert!(
        glyphs.iter().all(|glyph| glyph.glyph_id != ellipsis_glyph),
        "text fitting through the tolerance must not be ellipsised"
    );
}

/// A text system whose font store was built on a background thread shapes
/// identically to one built synchronously: the parallel system font scan must
/// not change font resolution or layout results.
#[test]
fn background_font_build_shapes_identically_to_synchronous_build() {
    let mut sync = ParleyTextSystem::new();
    let mut background = ParleyTextSystem::start_with_system_fonts().finish();
    let spans = [span("Hello, World! 123", 20.0)];
    let paragraph = ParagraphStyle::default();
    let a = sync.layout(&spans, &paragraph, Some(300.0), 1.0).unwrap();
    let b = background
        .layout(&spans, &paragraph, Some(300.0), 1.0)
        .unwrap();
    assert_eq!(a.size(), b.size());
    assert_eq!(a.lines().len(), b.lines().len());
    // FontId handles are system-local, so compare the shaped output without
    // them: same sizes, colors, glyph ids, and positions must result.
    let project = |layout: &Rc<dyn TextLayout>| {
        layout
            .glyph_runs()
            .into_iter()
            .map(|run| (run.font_size, run.color, run.glyphs))
            .collect::<Vec<_>>()
    };
    assert_eq!(project(&a), project(&b));
}

/// With preserved whitespace, an overflowing hard line must be truncated on
/// its own instead of dropping every line after it.
#[test]
fn ellipsis_truncates_each_overflowing_hard_line_and_keeps_the_others() {
    let mut text = system();
    let long_line = "wrap ".repeat(40);
    let content = format!("short\n{long_line}\ntail");
    let paragraph = ParagraphStyle {
        white_space: WhiteSpace::Pre,
        text_overflow: TextOverflow::Ellipsis,
        ..ParagraphStyle::default()
    };
    let layout = layout_text(&mut text, &content, &paragraph, Some(120.0));

    assert_eq!(
        layout.lines().len(),
        3,
        "lines after the overflowing hard line must stay visible"
    );
    let shown = layout.text();
    assert!(
        shown.starts_with("short\n"),
        "the first hard line must stay whole: {shown:?}"
    );
    assert!(
        shown.ends_with("\ntail"),
        "the last hard line must stay whole: {shown:?}"
    );
    let middle = &shown["short\n".len()..shown.len() - "\ntail".len()];
    assert!(
        middle.ends_with('…'),
        "the overflowing hard line must end with an ellipsis: {middle:?}"
    );
    assert_eq!(shown.matches('…').count(), 1);
    let kept = &middle[..middle.len() - '…'.len_utf8()];
    assert!(!kept.is_empty());
    assert!(
        long_line.starts_with(kept),
        "the truncation must be a prefix of the hard line: {kept:?}"
    );
    assert!(
        layout.size().width <= 120.01,
        "the truncated line must fit the box, got {}",
        layout.size().width
    );

    // Byte offsets used by selection and hit testing must stay consistent.
    assert_eq!(layout.lines()[0].range, 0.."short\n".len());
    let last_line = layout.lines()[2].clone();
    assert_eq!(last_line.range.end, shown.len());
    let caret = layout
        .caret_rect(last_line.range.start, Affinity::Downstream)
        .expect("caret at the last line start");
    let hit = layout
        .hit_test(Point::new(
            caret.origin.x + 0.5,
            caret.origin.y + caret.size.height * 0.5,
        ))
        .expect("hit on the last line");
    assert_eq!(hit.line, 2);
    assert!(last_line.range.contains(&hit.byte_index));
    let rects = layout.selection_rects(last_line.range.clone());
    assert!(!rects.is_empty(), "the last line must be selectable");
    assert!(
        rects
            .iter()
            .all(|rect| rect.origin.y >= caret.origin.y - 0.01),
        "selection rects must lie on the last line"
    );
}

/// `max_lines` clamping with preserved whitespace must behave as before: the
/// first lines stay and one ellipsis ends the last visible line.
#[test]
fn ellipsis_keeps_max_lines_clamping_with_preserved_whitespace() {
    let mut text = system();
    let content = "one\ntwo\nthree\nfour\nfive";
    let paragraph = ParagraphStyle {
        white_space: WhiteSpace::Pre,
        max_lines: Some(2),
        text_overflow: TextOverflow::Ellipsis,
        ..ParagraphStyle::default()
    };
    let layout = layout_text(&mut text, content, &paragraph, Some(400.0));
    assert_eq!(layout.lines().len(), 2);
    let shown = layout.text();
    assert!(
        shown.starts_with("one\ntwo"),
        "the first two hard lines must stay: {shown:?}"
    );
    assert!(shown.ends_with('…'), "the clamp must end with an ellipsis");
    assert_eq!(shown.matches('…').count(), 1);
    assert!(
        !shown.contains("three"),
        "lines past the clamp must be dropped: {shown:?}"
    );
}

#[test]
fn glyphs_keep_their_clusters_after_a_cluster_without_glyphs() {
    let mut text = system();
    // Inter draws the arrows as one glyph of the first character, so the
    // second one is a cluster without glyphs. The colors split the shaped run
    // into several glyph runs: with such a cluster inside of a glyph run, at
    // its end, and before the last glyph run.
    let parts = ["a->b", "c->", "d=>e->", "f"];
    let colors = [Rgba::BLACK, Rgba::WHITE];
    let spans: Vec<TextSpan> = parts
        .iter()
        .enumerate()
        .map(|(index, part)| TextSpan::new(*part, TextStyle::new(20.0, colors[index % 2])))
        .collect();
    let layout = text
        .layout(&spans, &ParagraphStyle::default(), None, 1.0)
        .unwrap();
    let clusters: Vec<Vec<usize>> = layout
        .glyph_runs()
        .iter()
        .map(|run| run.glyphs.iter().map(|glyph| glyph.cluster).collect())
        .collect();
    assert_eq!(
        clusters,
        [vec![0, 1, 3], vec![4, 5], vec![7, 8, 10, 11], vec![13]]
    );
}
