//! Real Taffy + Parley measurement test for intrinsic text sizing.

use std::time::Instant;

use rui::core::traits::{ParagraphStyle, TextSpan, TextStyle, TextSystem};
use rui::layout::TaffyLayoutEngine;
use rui::style::{Rgba, Theme};
use rui::text_backend::ParleyTextSystem;
use rui::{FrameServices, Size, UiTree, div, parse_class, text};

#[test]
fn min_content_and_max_content_measure_differ_and_flex_text_wraps() {
    let mut text_system = ParleyTextSystem::without_system_fonts();
    let style = TextStyle::new(16.0, Rgba::BLACK);
    let spans = [TextSpan::new("wonderful extraordinary day", style.clone())];
    let min = text_system
        .layout(&spans, &ParagraphStyle::default(), Some(0.0), 1.0)
        .unwrap();
    let max = text_system
        .layout(&spans, &ParagraphStyle::default(), None, 1.0)
        .unwrap();
    assert!(
        min.lines().len() > 1,
        "max_width 0 must wrap at spaces, got {} lines",
        min.lines().len()
    );
    assert_eq!(max.lines().len(), 1);
    assert!(min.size().width > 0.0);
    assert!(
        min.size().width < max.size().width,
        "min-content {} must be narrower than max-content {}",
        min.size().width,
        max.size().width
    );
    let longest = text_system
        .layout(
            &[TextSpan::new("extraordinary", style)],
            &ParagraphStyle::default(),
            None,
            1.0,
        )
        .unwrap();
    assert!(
        (min.size().width - longest.size().width).abs() < 1.5,
        "min-content width {} must match longest word {}",
        min.size().width,
        longest.size().width
    );

    let mut tree = UiTree::new();
    let class = |source: &str| parse_class(source, &Theme::default()).unwrap();
    let root = tree.mount_view(
        div()
            .class(class("flex w-[120px]"))
            .child(text("wonderful extraordinary day")),
    );
    let mut layout = TaffyLayoutEngine::new();
    let mut services = FrameServices::new(&mut layout, &mut text_system);
    let _ = tree.frame(&mut services, Size::new(200.0, 200.0), 1.0, Instant::now());
    let child = tree.node(root).unwrap().children()[0];
    let bounds = tree.node(child).unwrap().bounds();
    assert!(
        bounds.size.width <= 120.5,
        "flex text must shrink to the container, got {bounds:?}"
    );
    assert!(
        bounds.size.height > 30.0,
        "flex text must wrap to multiple lines, got {bounds:?}"
    );
}

/// Counts rendered text lines by distinct glyph baselines in the scene.
fn rendered_line_count(output: &rui::core::FrameOutput) -> usize {
    fn collect(
        items: &[rui::core::scene::SceneItem],
        baselines: &mut std::collections::BTreeSet<i64>,
    ) {
        for item in items {
            match item {
                rui::core::scene::SceneItem::GlyphRun(run) => {
                    for glyph in &run.glyphs {
                        baselines.insert((f64::from(glyph.y) * 4.0).round() as i64);
                    }
                }
                rui::core::scene::SceneItem::Layer(layer) => collect(&layer.items, baselines),
                _ => {}
            }
        }
    }
    let mut baselines = std::collections::BTreeSet::new();
    for layer in output.scene.layers() {
        collect(&layer.items, &mut baselines);
    }
    baselines.len()
}

#[test]
fn shrink_to_fit_text_keeps_its_max_content_line_count() {
    let strings = [
        "Save changes",
        "Hello, rust-ui",
        "Increment",
        "Count: 42",
        "A native card with a counter, hover, and dark mode.",
        "wonderful extraordinary day",
    ];
    let text_paddings = [
        "p-0",
        "p-1",
        "p-2",
        "p-3",
        "p-4",
        "p-5",
        "p-6",
        "p-7",
        "p-8",
        "p-[3.5px]",
        "p-[7.25px]",
        "px-2 py-1",
    ];
    let parent_paddings = ["p-0", "p-1", "p-4", "p-8", "p-[5.5px]"];
    let borders = ["", "border", "border-2"];
    let scales = [1.0, 1.25, 1.5, 2.0];

    let mut text_system = ParleyTextSystem::without_system_fonts();
    let mut layout = TaffyLayoutEngine::new();
    let style = TextStyle::new(16.0, Rgba::BLACK);
    let class = |source: &str| parse_class(source, &Theme::default()).unwrap();
    let mut checked = 0_usize;
    for scale in scales {
        for string in strings {
            let spans = [TextSpan::new(string, style.clone())];
            let max = text_system
                .layout(&spans, &ParagraphStyle::default(), None, scale)
                .unwrap();
            let expected_lines = max.lines().len();
            for text_pad in text_paddings {
                for parent_pad in parent_paddings {
                    for border in borders {
                        let parent_class = if border.is_empty() {
                            class(parent_pad)
                        } else {
                            class(&format!("{parent_pad} {border}"))
                        };
                        let mut tree = UiTree::new();
                        tree.mount_view(
                            div().class(class("flex")).child(
                                div()
                                    .class(parent_class)
                                    .child(text(string).class(class(text_pad))),
                            ),
                        );
                        let mut services = FrameServices::new(&mut layout, &mut text_system);
                        let output = tree.frame(
                            &mut services,
                            Size::new(800.0, 600.0),
                            scale,
                            Instant::now(),
                        );
                        let lines = rendered_line_count(&output);
                        assert_eq!(
                            lines, expected_lines,
                            "string {string:?} text_pad {text_pad:?} parent_pad {parent_pad:?} border {border:?} scale {scale} wrapped last word"
                        );
                        checked += 1;
                    }
                }
            }
        }
    }
    assert!(checked > 1000, "expected a broad matrix, got {checked}");
}

#[test]
fn text_size_tokens_set_their_tailwind_line_height() {
    let mut text_system = ParleyTextSystem::without_system_fonts();
    let mut layout = TaffyLayoutEngine::new();
    let class = |source: &str| parse_class(source, &Theme::default()).unwrap();
    for (token, expected_height) in [("text-2xl", 32.0), ("text-sm", 20.0)] {
        let mut tree = UiTree::new();
        let root = tree.mount_view(
            div()
                .class(class("flex flex-col items-start"))
                .child(text("Hello").class(class(token))),
        );
        let mut services = FrameServices::new(&mut layout, &mut text_system);
        let _ = tree.frame(&mut services, Size::new(200.0, 200.0), 1.0, Instant::now());
        let child = tree.node(root).unwrap().children()[0];
        let bounds = tree.node(child).unwrap().bounds();
        assert!(
            (bounds.size.height - expected_height).abs() < 0.5,
            "one-line {token} box must be {expected_height} px high, got {bounds:?}"
        );
    }
}

#[test]
fn text_without_size_class_inherits_the_root_line_height() {
    let mut text_system = ParleyTextSystem::without_system_fonts();
    let mut layout = TaffyLayoutEngine::new();
    let class = |source: &str| parse_class(source, &Theme::default()).unwrap();
    // The default font size is 16 px and the window root defaults to line
    // height 1.5 like Tailwind's preflight, so unstyled one-line text is
    // 24 px high; leading-* and text-* override the inherited default.
    for (text_class, expected_height) in [("", 24.0), ("leading-none", 16.0), ("text-sm", 20.0)] {
        let mut tree = UiTree::new();
        let label = text("Hello");
        let label = if text_class.is_empty() {
            label
        } else {
            label.class(class(text_class))
        };
        let root = tree.mount_view(
            div()
                .class(class("flex flex-col items-start"))
                .child(div().child(label)),
        );
        let mut services = FrameServices::new(&mut layout, &mut text_system);
        let _ = tree.frame(&mut services, Size::new(200.0, 200.0), 1.0, Instant::now());
        let wrapper = tree.node(root).unwrap().children()[0];
        let child = tree.node(wrapper).unwrap().children()[0];
        let bounds = tree.node(child).unwrap().bounds();
        assert!(
            (bounds.size.height - expected_height).abs() < 0.5,
            "one-line text with class {text_class:?} must be {expected_height} px high, got {bounds:?}"
        );
    }
}
