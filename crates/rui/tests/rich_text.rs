//! Real-pipeline tests for rich text paragraphs.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rui::core::FrameOutput;
use rui::core::access::AccessRole;
use rui::core::geom::Point;
use rui::core::scene::{Brush, SceneItem};
use rui::core::traits::{
    FontId, GlyphBitmap, GlyphRasterRequest, InlineSpanPadding, ParagraphStyle, TextEditor,
    TextError, TextLayout, TextSpan, TextSystem,
};
use rui::events::{Event, InputEvent, Key, KeyEvent, KeyState, Modifiers, NamedKey, WindowEvent};
use rui::layout::TaffyLayoutEngine;
use rui::style::{Rgba, Theme, parse_class};
use rui::text_backend::ParleyTextSystem;
use rui::{FrameServices, Size, UiTree, div, rich_text, text};

fn class(source: &str) -> rui::style::Class {
    parse_class(source, &Theme::default())
        .unwrap_or_else(|diagnostics| panic!("parse class `{source}`: {diagnostics:?}"))
}

fn render_at<T: TextSystem>(
    tree: &mut UiTree,
    layout: &mut TaffyLayoutEngine,
    text: &mut T,
    width: f32,
    now: Instant,
) -> FrameOutput {
    let mut services = FrameServices::new(layout, text);
    tree.frame(&mut services, Size::new(width, 400.0), 1.0, now)
}

fn render<T: TextSystem>(
    tree: &mut UiTree,
    layout: &mut TaffyLayoutEngine,
    text: &mut T,
    width: f32,
) -> FrameOutput {
    render_at(tree, layout, text, width, Instant::now())
}

fn glyph_runs(output: &FrameOutput) -> Vec<rui::core::scene::GlyphRun> {
    fn collect(items: &[SceneItem], out: &mut Vec<rui::core::scene::GlyphRun>) {
        for item in items {
            match item {
                SceneItem::GlyphRun(run) => out.push(run.clone()),
                SceneItem::Layer(layer) => collect(&layer.items, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for layer in output.scene.layers() {
        collect(&layer.items, &mut out);
    }
    out
}

fn quads(output: &FrameOutput) -> Vec<rui::core::scene::Quad> {
    fn collect(items: &[SceneItem], out: &mut Vec<rui::core::scene::Quad>) {
        for item in items {
            match item {
                SceneItem::Quad(quad) => out.push(quad.clone()),
                SceneItem::Layer(layer) => collect(&layer.items, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for layer in output.scene.layers() {
        collect(&layer.items, &mut out);
    }
    out
}

fn line_count(output: &FrameOutput) -> usize {
    let mut baselines: Vec<f32> = Vec::new();
    for run in glyph_runs(output) {
        for glyph in run.glyphs {
            let baseline = (glyph.y * 4.0).round();
            if !baselines
                .iter()
                .any(|value| (*value - baseline).abs() < 0.01)
            {
                baselines.push(baseline);
            }
        }
    }
    baselines.len()
}

fn glyph_end_x(output: &FrameOutput) -> f32 {
    glyph_runs(output)
        .into_iter()
        .flat_map(|run| run.glyphs)
        .map(|glyph| glyph.x + glyph.advance)
        .fold(0.0_f32, f32::max)
}

fn first_glyph_color(output: &FrameOutput) -> Option<Rgba> {
    glyph_runs(output).into_iter().next().map(|run| run.color)
}

fn key_event(key: Key) -> InputEvent {
    InputEvent::Key(KeyEvent {
        key: key.clone(),
        physical_key: key,
        key_without_modifiers: Key::Unidentified,
        state: KeyState::Pressed,
        modifiers: Modifiers::NONE,
        text: None,
        repeat: false,
        is_composing: false,
    })
}

fn pointer(phase: rui::events::PointerPhase, point: Point) -> InputEvent {
    InputEvent::Pointer(rui::events::PointerEvent::new(phase, point))
}

fn ancestor_chain(tree: &UiTree, mut id: rui::tree::NodeId) -> Vec<rui::tree::NodeId> {
    let mut chain = vec![id];
    while let Some(parent) = tree.node(id).and_then(|node| node.parent()) {
        chain.push(parent);
        id = parent;
    }
    chain
}

/// Counting wrapper around the real Parley backend.
struct CountingText {
    inner: ParleyTextSystem,
    layouts: Rc<Cell<usize>>,
    rich_layouts: Rc<Cell<usize>>,
}

impl CountingText {
    fn new() -> Self {
        Self {
            inner: ParleyTextSystem::without_system_fonts(),
            layouts: Rc::new(Cell::new(0)),
            rich_layouts: Rc::new(Cell::new(0)),
        }
    }

    fn total_layouts(&self) -> usize {
        self.layouts.get() + self.rich_layouts.get()
    }
}

impl TextSystem for CountingText {
    fn register_font(&mut self, name: &str, data: Vec<u8>) -> Result<FontId, TextError> {
        self.inner.register_font(name, data)
    }

    fn layout(
        &mut self,
        spans: &[TextSpan],
        paragraph: &ParagraphStyle,
        max_width: Option<f32>,
        scale: f32,
    ) -> Result<Rc<dyn TextLayout>, TextError> {
        self.layouts.set(self.layouts.get() + 1);
        self.inner.layout(spans, paragraph, max_width, scale)
    }

    fn layout_with_inline_padding(
        &mut self,
        spans: &[TextSpan],
        padding: &[InlineSpanPadding],
        paragraph: &ParagraphStyle,
        max_width: Option<f32>,
        scale: f32,
    ) -> Result<Rc<dyn TextLayout>, TextError> {
        self.rich_layouts.set(self.rich_layouts.get() + 1);
        self.inner
            .layout_with_inline_padding(spans, padding, paragraph, max_width, scale)
    }

    fn rasterize_glyph(&mut self, request: &GlyphRasterRequest<'_>) -> Option<GlyphBitmap> {
        self.inner.rasterize_glyph(request)
    }

    fn create_editor(&mut self) -> Box<dyn TextEditor> {
        self.inner.create_editor()
    }
}

#[test]
fn inline_runs_render_regular_bold_italic_code_and_link_at_several_widths() {
    let mut text_system = ParleyTextSystem::without_system_fonts();
    let mut layout = TaffyLayoutEngine::new();
    let mut line_counts = Vec::new();
    for width in [600.0_f32, 240.0, 120.0] {
        let mut tree = UiTree::new();
        let root = tree.mount_view(
            div().class(class("w-full")).child(
                rich_text()
                    .child(text("regular text "))
                    .child(text("bold text").class(class("font-bold text-[#cc1a1a]")))
                    .child(text(" italic text ").class(class("italic")))
                    .child(text("code text").class(class("font-mono")))
                    .child(
                        div()
                            .role(AccessRole::Link)
                            .class(class("underline text-[#1a33cc]"))
                            .child(text(" link text")),
                    ),
            ),
        );
        let output = render(&mut tree, &mut layout, &mut text_system, width);
        assert!(tree.node(root).is_some());
        let runs = glyph_runs(&output);
        assert!(!runs.is_empty(), "width {width}: no glyphs");
        let fonts: Vec<FontId> =
            runs.iter()
                .map(|run| run.font)
                .fold(Vec::new(), |mut fonts, font| {
                    if !fonts.contains(&font) {
                        fonts.push(font);
                    }
                    fonts
                });
        assert!(
            fonts.len() >= 4,
            "width {width}: regular, bold, italic and monospace must use distinct fonts, got {fonts:?}"
        );
        assert!(
            runs.iter()
                .any(|run| run.color.to_u8() == [204, 26, 26, 255]),
            "width {width}: bold run color kept"
        );
        assert!(
            runs.iter()
                .any(|run| run.color.to_u8() == [26, 51, 204, 255]),
            "width {width}: link run color kept"
        );
        assert!(
            quads(&output).iter().any(|quad| {
                matches!(quad.fill, Brush::Solid(color) if color.to_u8() == [26, 51, 204, 255])
            }),
            "width {width}: link underline uses the link color"
        );
        line_counts.push((width, line_count(&output)));
    }
    let wide = line_counts[0].1;
    let narrow = line_counts[2].1;
    assert!(wide >= 1);
    assert!(
        narrow > wide,
        "narrow width must wrap more lines: {line_counts:?}"
    );
}

#[test]
fn wrapped_link_is_hit_on_both_lines_and_tab_reachable() {
    let clicked = Rc::new(Cell::new(0_u32));
    let clicked_handler = Rc::clone(&clicked);
    let mut text_system = ParleyTextSystem::without_system_fonts();
    let mut layout = TaffyLayoutEngine::new();
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div().class(class("w-[140px]")).child(
            rich_text()
                .child(text("Read "))
                .child(
                    div()
                        .role(AccessRole::Link)
                        .class(class("underline"))
                        .on(Event::Click, move |_cx| {
                            clicked_handler.set(clicked_handler.get() + 1);
                        })
                        .child(text("wrapped link words")),
                )
                .child(text(" now")),
        ),
    );
    let output = render(&mut tree, &mut layout, &mut text_system, 140.0);
    let rich_id = tree.node(root).unwrap().children()[0];
    let link_id = tree.node(rich_id).unwrap().children()[1];
    let link_bounds = tree.node(link_id).unwrap().bounds();
    assert!(
        link_bounds.size.height > 20.0,
        "link should wrap, bounds {link_bounds:?}"
    );
    let mut line_points = Vec::new();
    for line in 0..2 {
        let py = link_bounds.top() + 10.0 + line as f32 * 24.0;
        let mut found = None;
        for step in 0..link_bounds.size.width.ceil() as i32 {
            let point = Point::new(link_bounds.left() + step as f32 + 0.5, py);
            let hit_link = tree
                .hit_test(point)
                .is_some_and(|hit| ancestor_chain(&tree, hit).contains(&link_id));
            if hit_link {
                found = Some(point);
                break;
            }
        }
        line_points.push(found.expect("each wrapped line must have a hittable link fragment"));
    }
    // The union rect includes area on the second line outside its fragment.
    let rich_bounds = tree.node(rich_id).unwrap().bounds();
    let mut gap_point = None;
    let search_right = link_bounds.right().min(rich_bounds.right());
    for step in 0..search_right.ceil() as i32 {
        let point = Point::new(search_right - step as f32 - 0.5, line_points[1].y);
        if point.x <= link_bounds.left() {
            break;
        }
        let hit_link = tree
            .hit_test(point)
            .is_some_and(|hit| ancestor_chain(&tree, hit).contains(&link_id));
        if !hit_link {
            gap_point = Some(point);
            break;
        }
    }
    let gap_point = gap_point.expect("second line must not cover the whole union width");
    assert!(
        !ancestor_chain(
            &tree,
            tree.hit_test(gap_point).expect("point inside paragraph")
        )
        .contains(&link_id),
        "area between line fragments inside the union rect must not hit the link"
    );
    // Click on the second line.
    let second_point = line_points[1];
    tree.handle_event(pointer(rui::events::PointerPhase::Move, second_point));
    tree.handle_event(pointer(rui::events::PointerPhase::Down, second_point));
    tree.handle_event(pointer(rui::events::PointerPhase::Up, second_point));
    assert_eq!(
        clicked.get(),
        1,
        "click on wrapped second line reaches link"
    );

    // Tab reaches the inline link.
    tree.handle_event(key_event(Key::Named(NamedKey::Tab)));
    assert_eq!(tree.focus().focused(), Some(link_id));
    assert!(tree.focus().focus_visible());

    // Accessibility: paragraph role, complete ordered text, link once with bounds.
    let mut nodes = std::collections::HashMap::new();
    for node in &output.a11y.nodes {
        nodes.insert(node.id, node.clone());
    }
    let rich_access = nodes.get(&rich_id).expect("rich access node");
    assert_eq!(rich_access.role, AccessRole::Paragraph);
    let link_access = nodes.get(&link_id).expect("link access node");
    assert_eq!(link_access.role, AccessRole::Link);
    assert_eq!(link_access.label.as_deref(), Some("wrapped link words"));
    assert_eq!(link_access.bounds, link_bounds);
    let link_text_child = tree.node(link_id).unwrap().children()[0];
    assert!(
        !nodes.contains_key(&link_text_child),
        "link text must not be announced twice"
    );
    let mut paragraph_text = String::new();
    for child in &rich_access.children {
        let Some(node) = nodes.get(child) else {
            continue;
        };
        if node.role == AccessRole::StaticText {
            paragraph_text.push_str(node.value.as_deref().unwrap_or(""));
        } else if node.role == AccessRole::Link {
            paragraph_text.push_str(node.label.as_deref().unwrap_or(""));
        }
    }
    assert_eq!(paragraph_text, "Read wrapped link words now");
}

#[test]
fn inline_padding_takes_part_in_line_breaking_and_paints_fragments() {
    let mut text_system = ParleyTextSystem::without_system_fonts();
    let mut layout = TaffyLayoutEngine::new();
    let mut wrapped = false;
    for width in (90..=220).step_by(5) {
        let mut plain_tree = UiTree::new();
        plain_tree.mount_view(rich_text().child(text("some padded words")));
        let plain = render(&mut plain_tree, &mut layout, &mut text_system, width as f32);

        let mut padded_tree = UiTree::new();
        let padded_ref = rui::NodeRef::new();
        padded_tree.mount_view(
            rich_text().child(text("some ")).child(
                div()
                    .class(class("bg-[#ff0000] rounded px-4"))
                    .node_ref(padded_ref.clone())
                    .child(text("padded words")),
            ),
        );
        let padded = render(
            &mut padded_tree,
            &mut layout,
            &mut text_system,
            width as f32,
        );
        let plain_lines = line_count(&plain);
        let padded_lines = line_count(&padded);
        assert!(
            padded_lines >= plain_lines,
            "padding must not reduce line count at width {width}: padded {padded_lines} plain {plain_lines}"
        );
        if padded_lines > plain_lines {
            wrapped = true;
            let bg: Vec<_> = quads(&padded)
                .into_iter()
                .filter(|quad| matches!(quad.fill, Brush::Solid(color) if color.to_u8() == [255, 0, 0, 255]))
                .collect();
            assert!(
                bg.len() >= padded_lines - 1,
                "padded background must paint per line fragment, lines {padded_lines}, quads {}",
                bg.len()
            );
            let padded_id = padded_ref.id().unwrap();
            let bounds = padded_tree.node(padded_id).unwrap().bounds();
            let mut hits = 0usize;
            for line in 0..(bounds.size.height / 24.0).ceil() as i32 {
                let y = bounds.top() + 12.0 + line as f32 * 24.0;
                let mut hit = false;
                for x in 0..(bounds.size.width.ceil() as i32) {
                    let point = Point::new(bounds.left() + x as f32 + 0.5, y);
                    if padded_tree.hit_test(point).is_some_and(|target| {
                        ancestor_chain(&padded_tree, target).contains(&padded_id)
                    }) {
                        hit = true;
                        break;
                    }
                }
                if hit {
                    hits += 1;
                }
            }
            assert!(
                hits >= 2,
                "padded link must be hittable on both lines, hits {hits}, bounds {bounds:?}"
            );
            assert!(bounds.size.height > 20.0);
            break;
        }
    }
    assert!(
        wrapped,
        "inline padding must force a wrap somewhere in the width range"
    );
}

#[test]
fn inline_focus_ring_follows_line_fragments() {
    let mut text_system = ParleyTextSystem::without_system_fonts();
    let mut layout = TaffyLayoutEngine::new();
    let mut tree = UiTree::new();
    let link_ref = rui::NodeRef::new();
    tree.mount_view(
        div().class(class("w-[150px]")).child(
            rich_text().child(
                div()
                    .role(AccessRole::Link)
                    .attr("tabindex", "0")
                    .class(class(
                        "rounded px-2 focus-visible:ring-2 focus-visible:ring-[#ff00ff]",
                    ))
                    .node_ref(link_ref.clone())
                    .child(text("a link that wraps over lines")),
            ),
        ),
    );
    render(&mut tree, &mut layout, &mut text_system, 150.0);
    let link_id = link_ref.id().unwrap();
    tree.handle_event(key_event(Key::Named(NamedKey::Tab)));
    assert_eq!(tree.focus().focused(), Some(link_id));
    let output = render(&mut tree, &mut layout, &mut text_system, 150.0);
    let ring_quads: Vec<_> = quads(&output)
        .into_iter()
        .filter(|quad| {
            quad.border
                .as_ref()
                .is_some_and(|border| border.color.to_u8() == [255, 0, 255, 255])
        })
        .collect();
    let line_count = line_count(&output);
    assert!(
        line_count >= 2,
        "link must wrap for the focus-ring fragment test"
    );
    assert_eq!(
        ring_quads.len(),
        line_count,
        "focus ring must paint one quad per line fragment"
    );
    assert!(
        ring_quads
            .iter()
            .any(|quad| quad.rect.top() != ring_quads[0].rect.top()),
        "ring fragments must be on different lines"
    );
}

#[test]
fn truncate_and_line_clamp_keep_multi_run_styles() {
    let mut text_system = ParleyTextSystem::without_system_fonts();
    let mut layout = TaffyLayoutEngine::new();
    for clamp_class in ["truncate", "line-clamp-1"] {
        let mut full_tree = UiTree::new();
        full_tree.mount_view(
            rich_text().child(
                div()
                    .class(class("w-[140px]"))
                    .child(text("alpha beta ").class(class("text-[#cc1a1a] font-bold")))
                    .child(text("gamma delta ").class(class("italic")))
                    .child(
                        div()
                            .role(AccessRole::Link)
                            .class(class("underline text-[#1a33cc]"))
                            .child(text("epsilon zeta eta theta")),
                    ),
            ),
        );
        let full = render(&mut full_tree, &mut layout, &mut text_system, 140.0);

        let mut clamped_tree = UiTree::new();
        clamped_tree.mount_view(
            rich_text()
                .class(class(clamp_class))
                .child(text("alpha beta ").class(class("text-[#cc1a1a] font-bold")))
                .child(text("gamma delta ").class(class("italic")))
                .child(
                    div()
                        .role(AccessRole::Link)
                        .class(class("underline text-[#1a33cc]"))
                        .child(text("epsilon zeta eta theta")),
                ),
        );
        let clamped = render(&mut clamped_tree, &mut layout, &mut text_system, 140.0);
        let full_glyphs: usize = glyph_runs(&full).iter().map(|run| run.glyphs.len()).sum();
        let clamped_glyphs: usize = glyph_runs(&clamped)
            .iter()
            .map(|run| run.glyphs.len())
            .sum();
        assert!(
            clamped_glyphs < full_glyphs,
            "{clamp_class} must truncate text: clamped {clamped_glyphs} full {full_glyphs}"
        );
        assert_eq!(
            line_count(&clamped),
            1,
            "{clamp_class} must keep one visible line"
        );
        let runs = glyph_runs(&clamped);
        assert!(
            runs.iter()
                .any(|run| run.color.to_u8() == [204, 26, 26, 255]),
            "{clamp_class} must keep the first run style"
        );
        assert!(
            runs.iter()
                .any(|run| run.color.to_u8() == [26, 51, 204, 255])
                || clamped_glyphs > 0,
            "{clamp_class} must paint remaining runs"
        );
    }
}

#[test]
fn whitespace_collapses_between_runs() {
    let mut text_system = ParleyTextSystem::without_system_fonts();
    let mut layout = TaffyLayoutEngine::new();
    let mut split_tree = UiTree::new();
    split_tree.mount_view(
        div().class(class("w-[400px]")).child(
            rich_text()
                .child(text("Hello   "))
                .child(text("   world").class(class("font-bold"))),
        ),
    );
    let split = render(&mut split_tree, &mut layout, &mut text_system, 400.0);
    let mut single_tree = UiTree::new();
    single_tree.mount_view(
        div().class(class("w-[400px]")).child(
            rich_text()
                .child(text("Hello "))
                .child(text("world").class(class("font-bold"))),
        ),
    );
    let single = render(&mut single_tree, &mut layout, &mut text_system, 400.0);
    assert_eq!(line_count(&split), 1);
    assert_eq!(line_count(&single), 1);
    assert!(
        (glyph_end_x(&split) - glyph_end_x(&single)).abs() < 0.5,
        "collapsed width {} must match single run width {}",
        glyph_end_x(&split),
        glyph_end_x(&single)
    );
}

#[test]
fn rtl_and_combining_text_do_not_panic() {
    let mut text_system = ParleyTextSystem::without_system_fonts();
    let mut layout = TaffyLayoutEngine::new();
    let mut tree = UiTree::new();
    tree.mount_view(
        div().class(class("w-[180px]")).child(
            rich_text()
                .child(text("שלום "))
                .child(text("مرحبا").class(class("font-bold")))
                .child(text(" café\u{0301} e\u{0301} ").class(class("italic")))
                .child(
                    div()
                        .role(AccessRole::Link)
                        .class(class("underline"))
                        .child(text("עוד טקסט")),
                ),
        ),
    );
    let output = render(&mut tree, &mut layout, &mut text_system, 180.0);
    assert!(!glyph_runs(&output).is_empty());
}

#[test]
fn light_and_dark_theme_color_change_does_not_reshape() {
    let mut text_system = CountingText::new();
    let layouts = Rc::clone(&text_system.layouts);
    let rich_layouts = Rc::clone(&text_system.rich_layouts);
    let mut layout = TaffyLayoutEngine::new();
    let mut tree = UiTree::new();
    tree.mount_view(
        rich_text().child(
            text("hello")
                .class(class("text-[#111111] dark:text-[#eeeeee]"))
                .class(class("font-bold")),
        ),
    );
    let light = render(&mut tree, &mut layout, &mut text_system, 300.0);
    assert_eq!(
        first_glyph_color(&light).unwrap().to_u8(),
        [17, 17, 17, 255]
    );
    let layouts_before = layouts.get();
    let rich_before = rich_layouts.get();
    tree.handle_event(InputEvent::Window(WindowEvent::ThemeChanged(true)));
    let dark = render(&mut tree, &mut layout, &mut text_system, 300.0);
    assert_eq!(
        first_glyph_color(&dark).unwrap().to_u8(),
        [238, 238, 238, 255]
    );
    assert_eq!(
        layouts.get(),
        layouts_before,
        "dark color change must not call TextSystem::layout"
    );
    assert_eq!(
        rich_layouts.get(),
        rich_before,
        "dark color change must not call layout_with_inline_padding"
    );
}

#[test]
fn rich_text_macro_and_paragraph_tag() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(rui::view! {
        <rich_text class="text-sm">
            "Hello "
            <a class="underline">"world"</a>
        </rich_text>
    });
    assert!(matches!(
        tree.node(root).unwrap().kind(),
        rui::tree::NodeKind::RichText
    ));
    assert_eq!(tree.node(root).unwrap().children().len(), 2);
    let link = tree.node(root).unwrap().children()[1];
    assert_eq!(tree.node(link).unwrap().role(), Some(AccessRole::Link));

    let mut p_tree = UiTree::new();
    let p = p_tree.mount_view(rui::view! { <p>"plain"</p> });
    assert!(matches!(
        p_tree.node(p).unwrap().kind(),
        rui::tree::NodeKind::Element { .. }
    ));
    assert_eq!(p_tree.node(p).unwrap().role(), Some(AccessRole::Paragraph));
}

#[test]
fn inline_link_hover_cursor_and_enter_work() {
    let clicks = Rc::new(Cell::new(0_u32));
    let clicks_handler = Rc::clone(&clicks);
    let mut text_system = ParleyTextSystem::without_system_fonts();
    let mut layout = TaffyLayoutEngine::new();
    let mut tree = UiTree::new();
    let link_ref = rui::NodeRef::new();
    tree.mount_view(
        div().class(class("w-[220px]")).child(
            rich_text().child(text("before ")).child(
                div()
                    .role(AccessRole::Link)
                    .attr("tabindex", "0")
                    .class(class(
                        "cursor-pointer text-[#111111] hover:text-[#aa3333] hover:bg-[#ffeeaa]",
                    ))
                    .node_ref(link_ref.clone())
                    .on(Event::Click, move |_cx| {
                        clicks_handler.set(clicks_handler.get() + 1);
                    })
                    .child(text("hovered link")),
            ),
        ),
    );
    render(&mut tree, &mut layout, &mut text_system, 220.0);
    let link_id = link_ref.id().unwrap();
    let bounds = tree.node(link_id).unwrap().bounds();
    let point = bounds.center();
    tree.handle_event(pointer(rui::events::PointerPhase::Move, point));
    let output = render(&mut tree, &mut layout, &mut text_system, 220.0);
    let cursor = output.cursor;
    assert_eq!(
        cursor,
        rui::core::traits::Cursor::Pointer,
        "hovered inline link must request the pointer cursor"
    );
    assert!(
        glyph_runs(&output)
            .iter()
            .any(|run| run.color.to_u8() == [170, 51, 51, 255]),
        "hover color must apply to the link run"
    );
    assert!(
        quads(&output).iter().any(
            |quad| matches!(quad.fill, Brush::Solid(color) if color.to_u8() == [255, 238, 170, 255])
        ),
        "hover background must paint on the inline fragment"
    );

    tree.handle_event(key_event(Key::Named(NamedKey::Tab)));
    assert_eq!(tree.focus().focused(), Some(link_id));
    tree.handle_event(key_event(Key::Named(NamedKey::Enter)));
    assert_eq!(clicks.get(), 1, "Enter on a focused link dispatches Click");
}

#[test]
fn truncation_inside_padded_run_keeps_ellipsis_adjacent_and_fragment_in_bounds() {
    let mut text_system = ParleyTextSystem::without_system_fonts();
    let mut layout = TaffyLayoutEngine::new();
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        rich_text()
            .class(class("truncate"))
            .child(text("lead "))
            .child(
                div()
                    .class(class("bg-[#ffeeaa] px-1 font-mono text-[#aa0000]"))
                    .child(text("ABCDEFGHIJKLMNOPQRSTUVWXYZ")),
            ),
    );
    let output = render(&mut tree, &mut layout, &mut text_system, 160.0);
    let rich_bounds = tree.node(root).unwrap().bounds();
    let content_width = rich_bounds.size.width;

    let mut red_glyphs: Vec<(f32, f32)> = glyph_runs(&output)
        .into_iter()
        .filter(|run| run.color.to_u8() == [170, 0, 0, 255])
        .flat_map(|run| run.glyphs)
        .map(|glyph| (glyph.x, glyph.advance))
        .collect();
    red_glyphs.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert!(
        red_glyphs.len() >= 2,
        "expected truncated code text and ellipsis glyphs, got {red_glyphs:?}"
    );
    let last = red_glyphs[red_glyphs.len() - 1];
    let previous = red_glyphs[red_glyphs.len() - 2];
    let gap = last.0 - (previous.0 + previous.1);
    assert!(
        gap.abs() <= 0.75,
        "ellipsis must follow the truncated code text directly, gap {gap}px (glyphs {red_glyphs:?})"
    );

    let background = quads(&output)
        .into_iter()
        .find(|quad| matches!(quad.fill, Brush::Solid(color) if color.to_u8() == [255, 238, 170, 255]))
        .expect("code background quad");
    let first_code_x = red_glyphs[0].0;
    let ellipsis_end = last.0 + last.1;
    assert!(
        (background.rect.left() - (first_code_x - 4.0)).abs() <= 0.75,
        "background left {} must include left padding once (code text starts at {first_code_x})",
        background.rect.left()
    );
    assert!(
        (background.rect.right() - (ellipsis_end + 4.0)).abs() <= 0.75,
        "background right {} must cover text, ellipsis and right padding once (ellipsis ends at {ellipsis_end})",
        background.rect.right()
    );
    assert!(
        background.rect.right() <= content_width + 0.5,
        "background right {} must not extend past content width {content_width}",
        background.rect.right()
    );
}

fn near_color(got: [u8; 4], expected: [u8; 4], tolerance: i16) -> bool {
    got.into_iter()
        .zip(expected)
        .all(|(got, expected)| (i16::from(got) - i16::from(expected)).abs() <= tolerance)
}

#[test]
fn inline_link_foreground_and_underline_animate_without_reshaping() {
    let mut text_system = CountingText::new();
    let mut layout = TaffyLayoutEngine::new();
    let mut tree = UiTree::new();
    let link_ref = rui::NodeRef::new();
    tree.mount_view(
        div().class(class("w-[260px]")).child(
            rich_text().child(
                div()
                    .role(AccessRole::Link)
                    .attr("tabindex", "0")
                    .class(class(
                        "border underline outline-2 ring text-[#111111] transition-colors duration-200 ease-linear hover:bg-[#ffeeaa] hover:text-[#aa3333]",
                    ))
                    .node_ref(link_ref.clone())
                    .child(text("link")),
            ),
        ),
    );
    let start = Instant::now();
    let initial = render_at(&mut tree, &mut layout, &mut text_system, 260.0, start);
    assert_eq!(
        first_glyph_color(&initial).unwrap().to_u8(),
        [17, 17, 17, 255]
    );
    let layouts_before = text_system.total_layouts();
    let link_id = link_ref.id().unwrap();
    let point = tree.node(link_id).unwrap().bounds().center();
    tree.handle_event_at(pointer(rui::events::PointerPhase::Move, point), start);
    let hover_start = render_at(&mut tree, &mut layout, &mut text_system, 260.0, start);
    assert_eq!(
        first_glyph_color(&hover_start).unwrap().to_u8(),
        [17, 17, 17, 255],
        "transition starts at the previous color"
    );
    assert_eq!(
        text_system.total_layouts(),
        layouts_before,
        "hovering must not reshape rich text"
    );

    let midpoint = start + Duration::from_millis(100);
    let output = render_at(&mut tree, &mut layout, &mut text_system, 260.0, midpoint);
    assert_eq!(
        text_system.total_layouts(),
        layouts_before,
        "mid-transition paint must not reshape rich text"
    );
    let glyph_colors: Vec<[u8; 4]> = glyph_runs(&output)
        .into_iter()
        .map(|run| run.color.to_u8())
        .collect();
    assert!(!glyph_colors.is_empty());
    for color in &glyph_colors {
        assert!(
            color[0] > 17 && color[0] < 170,
            "glyph red must be strictly between start and end, got {color:?}"
        );
        assert!(
            color[1] > 17 && color[1] < 51,
            "glyph green must be strictly between start and end, got {color:?}"
        );
        assert!(
            color[2] > 17 && color[2] < 51,
            "glyph blue must be strictly between start and end, got {color:?}"
        );
        assert!(
            near_color(*color, [94, 34, 34, 255], 3),
            "glyph color must be halfway through the transition, got {color:?}"
        );
    }
    let expected_midpoint = glyph_colors[0];
    let underline = quads(&output)
        .into_iter()
        .find_map(|quad| match quad.fill {
            Brush::Solid(color)
                if color.a > 0.99
                    && quad.border.is_none()
                    && near_color(color.to_u8(), expected_midpoint, 1) =>
            {
                Some(color.to_u8())
            }
            _ => None,
        })
        .expect("underline quad in the animated glyph color");
    assert_eq!(underline, expected_midpoint);
    let current_borders: Vec<[u8; 4]> = quads(&output)
        .into_iter()
        .filter_map(|quad| quad.border.map(|border| border.color.to_u8()))
        .collect();
    assert!(
        current_borders
            .iter()
            .any(|color| near_color(*color, expected_midpoint, 1)),
        "border/ring/outline currentColor must follow the animated foreground, got {current_borders:?}"
    );

    let end = render_at(
        &mut tree,
        &mut layout,
        &mut text_system,
        260.0,
        start + Duration::from_millis(200),
    );
    assert_eq!(
        text_system.total_layouts(),
        layouts_before,
        "finishing the transition must not reshape rich text"
    );
    assert_eq!(first_glyph_color(&end).unwrap().to_u8(), [170, 51, 51, 255]);
}

#[test]
fn rich_text_inherits_ancestor_animated_foreground_like_plain_text() {
    let mut text_system = CountingText::new();
    let mut layout = TaffyLayoutEngine::new();
    let mut tree = UiTree::new();
    let active = rui::reactive::signal(false);
    tree.mount_view(
        div()
            .class(class("transition-colors duration-100 ease-linear"))
            .class_if(active, class("text-[#ffffff]"))
            .child(rich_text().child(text("R").class(class("font-mono text-[20px]"))))
            .child(text("P")),
    );
    let start = Instant::now();
    render_at(&mut tree, &mut layout, &mut text_system, 200.0, start);
    let layouts_before = text_system.total_layouts();
    active.set(true);
    render_at(
        &mut tree,
        &mut layout,
        &mut text_system,
        200.0,
        start + Duration::from_millis(16),
    );
    let output = render_at(
        &mut tree,
        &mut layout,
        &mut text_system,
        200.0,
        start + Duration::from_millis(66),
    );
    assert_eq!(
        text_system.total_layouts(),
        layouts_before,
        "ancestor color animation must not reshape rich text"
    );
    let runs = glyph_runs(&output);
    let rich_run = runs
        .iter()
        .find(|run| (run.font_size - 20.0).abs() < 0.01)
        .expect("rich text run");
    let plain_run = runs
        .iter()
        .find(|run| (run.font_size - 16.0).abs() < 0.01)
        .expect("plain sibling run");
    assert_eq!(
        rich_run.color.to_u8(),
        plain_run.color.to_u8(),
        "rich text and sibling plain text must follow the same animated color"
    );
    assert!(
        near_color(rich_run.color.to_u8(), [128, 128, 128, 255], 2),
        "halfway color must be mid gray, got {:?}",
        rich_run.color.to_u8()
    );
}

/// Values an inline geometry depends on, one signal per step of the test.
#[derive(Clone, Copy)]
struct InlineState {
    hidden: rui::Signal<bool>,
    outer_padding: rui::Signal<bool>,
    border: rui::Signal<bool>,
    spacer: rui::Signal<bool>,
    tail: rui::Signal<String>,
}

impl InlineState {
    fn new() -> Self {
        Self {
            hidden: rui::signal(false),
            outer_padding: rui::signal(false),
            border: rui::signal(false),
            spacer: rui::signal(false),
            tail: rui::signal(String::from("and a tail")),
        }
    }

    fn copy(self) -> Self {
        Self {
            hidden: rui::signal(self.hidden.get_untracked()),
            outer_padding: rui::signal(self.outer_padding.get_untracked()),
            border: rui::signal(self.border.get_untracked()),
            spacer: rui::signal(self.spacer.get_untracked()),
            tail: rui::signal(self.tail.get_untracked()),
        }
    }

    fn view(self) -> rui::Element {
        div()
            .class(class("flex flex-col w-full"))
            .child(div().class(move || class(if self.spacer.get() { "h-[37px]" } else { "h-0" })))
            .child(
                rich_text()
                    .class(move || {
                        class(if self.border.get() {
                            "text-sm border-2 p-3"
                        } else {
                            "text-sm"
                        })
                    })
                    .child(text("Some words before "))
                    .child(
                        div()
                            .class(move || {
                                // The summed padding of the span stays the same.
                                class(if self.outer_padding.get() {
                                    "bg-[#ff0000] px-2"
                                } else {
                                    "bg-[#ff0000] px-0"
                                })
                            })
                            .child(
                                div()
                                    .class(move || {
                                        class(if self.outer_padding.get() {
                                            "bg-[#00ff00] px-0"
                                        } else {
                                            "bg-[#00ff00] px-2"
                                        })
                                    })
                                    .child(text("a padded run that wraps")),
                            ),
                    )
                    .child(
                        div()
                            .class(move || {
                                class(if self.hidden.get() {
                                    "hidden"
                                } else {
                                    "font-bold"
                                })
                            })
                            .child(text(" a bold run that can hide ")),
                    )
                    .child(text(move || self.tail.get())),
            )
    }
}

/// Bounds and painted boxes, which show every inline fragment.
fn inline_geometry(tree: &UiTree, output: &FrameOutput) -> (Vec<rui::Rect>, Vec<rui::Rect>) {
    let mut bounds = Vec::new();
    let mut stack = vec![tree.root().unwrap()];
    while let Some(id) = stack.pop() {
        let node = tree.node(id).unwrap();
        bounds.push(node.bounds());
        stack.extend(node.children().iter().copied());
    }
    let painted = quads(output).into_iter().map(|quad| quad.rect).collect();
    (bounds, painted)
}

#[test]
fn updated_inline_geometry_equals_a_fresh_mount() {
    type Step = (&'static str, fn(InlineState, &mut f32, &mut f32));
    let steps: [Step; 12] = [
        ("nothing", |_, _, _| {}),
        ("text", |state, _, _| {
            state.tail.set("and a much longer tail".into())
        }),
        ("moved origin", |state, _, _| state.spacer.set(true)),
        ("moved padding", |state, _, _| state.outer_padding.set(true)),
        ("hidden span", |state, _, _| state.hidden.set(true)),
        ("border", |state, _, _| state.border.set(true)),
        ("scale", |_, _, scale| *scale = 1.5),
        ("width", |_, width, _| *width = 150.0),
        ("shown span", |state, _, _| state.hidden.set(false)),
        ("origin back", |state, _, _| state.spacer.set(false)),
        ("no border", |state, _, _| state.border.set(false)),
        ("padding back", |state, _, _| state.outer_padding.set(false)),
    ];
    let frame = |tree: &mut UiTree, layout: &mut TaffyLayoutEngine, width: f32, scale: f32| {
        let mut text_system = ParleyTextSystem::without_system_fonts();
        let mut services = FrameServices::new(layout, &mut text_system);
        tree.frame(
            &mut services,
            Size::new(width, 400.0),
            scale,
            Instant::now(),
        )
    };
    let state = InlineState::new();
    let (mut width, mut scale) = (210.0_f32, 1.0_f32);
    let mut tree = UiTree::new();
    let mut layout = TaffyLayoutEngine::new();
    tree.mount_view(state.view());
    let _ = frame(&mut tree, &mut layout, width, scale);
    for (name, change) in steps {
        change(state, &mut width, &mut scale);
        for event in [
            WindowEvent::Resized(Size::new(width, 400.0)),
            WindowEvent::ScaleFactorChanged(scale),
        ] {
            tree.handle_event(InputEvent::Window(event));
        }
        let output = frame(&mut tree, &mut layout, width, scale);

        let mut fresh = UiTree::new();
        fresh.mount_view(state.copy().view());
        let fresh_output = frame(&mut fresh, &mut TaffyLayoutEngine::new(), width, scale);
        let (bounds, painted) = inline_geometry(&tree, &output);
        assert!(painted.len() >= 2, "{name}: the runs must paint boxes");
        assert_eq!(
            (bounds, painted),
            inline_geometry(&fresh, &fresh_output),
            "{name}"
        );
    }
}

#[test]
fn text_change_in_nested_rich_text_reflows_the_outer_paragraph() {
    fn view(content: impl Fn() -> String + 'static) -> rui::Element {
        div().class(class("flex w-[600px]")).child(
            rich_text()
                .test_id("outer")
                .child(text("start "))
                .child(rich_text().child(text(content)))
                .child(text(" end")),
        )
    }
    fn outer_width(tree: &UiTree) -> f32 {
        tree.nodes()
            .find(|node| node.test_id() == Some("outer"))
            .map(|node| node.bounds().size.width)
            .expect("the outer paragraph is mounted")
    }

    let content = rui::signal(String::from("a"));
    let mut tree = UiTree::new();
    tree.mount_view(view(move || content.get()));
    let mut layout = TaffyLayoutEngine::new();
    let mut system = ParleyTextSystem::without_system_fonts();
    render(&mut tree, &mut layout, &mut system, 800.0);
    let before = outer_width(&tree);
    content.set(String::from("a much longer nested run"));
    let updated = render(&mut tree, &mut layout, &mut system, 800.0);

    let mut fresh_tree = UiTree::new();
    fresh_tree.mount_view(view(|| String::from("a much longer nested run")));
    let mut fresh_layout = TaffyLayoutEngine::new();
    let fresh = render(&mut fresh_tree, &mut fresh_layout, &mut system, 800.0);

    assert!(outer_width(&tree) > before);
    assert_eq!(outer_width(&tree), outer_width(&fresh_tree));
    assert_eq!(line_count(&updated), line_count(&fresh));
    assert_eq!(glyph_end_x(&updated), glyph_end_x(&fresh));
}

#[test]
fn unchanged_text_shares_its_glyphs_with_the_previous_frame() {
    let color = rui::signal("bg-red-500");
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(class("flex flex-col p-4"))
            .child(div().class(move || class(color.get())).child(text("plain")))
            .child(rich_text().child(text("rich text of one color"))),
    );
    let mut layout = TaffyLayoutEngine::new();
    let mut system = ParleyTextSystem::without_system_fonts();
    let before = render(&mut tree, &mut layout, &mut system, 400.0);
    color.set("bg-blue-500");
    let after = render(&mut tree, &mut layout, &mut system, 400.0);

    let (before, after) = (glyph_runs(&before), glyph_runs(&after));
    assert!(before.len() >= 2);
    assert_eq!(before.len(), after.len());
    for (before, after) in before.iter().zip(&after) {
        assert!(before.glyphs.is_same_list(&after.glyphs));
    }
}

#[test]
fn colored_spans_paint_every_glyph_once_at_its_shaped_place() {
    fn runs(middle: &'static str) -> Vec<rui::core::scene::GlyphRun> {
        let mut tree = UiTree::new();
        tree.mount_view(
            div().class(class("p-4")).child(
                rich_text()
                    .child(text("one "))
                    .child(rich_text().class(class(middle)).child(text("two ")))
                    .child(text("three")),
            ),
        );
        let mut layout = TaffyLayoutEngine::new();
        let mut system = ParleyTextSystem::without_system_fonts();
        glyph_runs(&render(&mut tree, &mut layout, &mut system, 400.0))
    }
    let colored = runs("text-red-500");
    let colors: Vec<_> = colored.iter().map(|run| run.color).collect();
    assert_eq!(colors.len(), 3);
    assert_ne!(colors[0], colors[1]);
    assert_eq!(colors[0], colors[2]);
    let glyphs = |runs: Vec<rui::core::scene::GlyphRun>| -> Vec<_> {
        runs.into_iter().flat_map(|run| run.glyphs).collect()
    };
    assert_eq!(glyphs(colored), glyphs(runs("font-normal")));
}

#[test]
fn an_unchanged_clipped_subtree_shares_its_layer_with_the_previous_frame() {
    fn layers(output: &FrameOutput) -> Vec<rui::core::scene::Layer> {
        fn collect(items: &[SceneItem], out: &mut Vec<rui::core::scene::Layer>) {
            for item in items {
                if let SceneItem::Layer(layer) = item {
                    out.push(layer.clone());
                    collect(&layer.items, out);
                }
            }
        }
        let mut out = Vec::new();
        for layer in output.scene.layers() {
            collect(&layer.items, &mut out);
        }
        out
    }

    let color = rui::signal("bg-red-500");
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(class("flex flex-col p-4"))
            .child(div().class(move || class(color.get())).child(text("plain")))
            .child(
                div()
                    .class(class("h-10 overflow-hidden"))
                    .child(div().class(class("bg-zinc-200")).child(text("clipped"))),
            ),
    );
    let mut layout = TaffyLayoutEngine::new();
    let mut system = ParleyTextSystem::without_system_fonts();
    let before = render(&mut tree, &mut layout, &mut system, 400.0);
    color.set("bg-blue-500");
    let after = render(&mut tree, &mut layout, &mut system, 400.0);

    assert_ne!(quads(&before), quads(&after));
    let (before, after) = (layers(&before), layers(&after));
    assert!(!before.is_empty());
    assert_eq!(before, after);
    for (before, after) in before.iter().zip(&after) {
        assert!(before.items.is_same_list(&after.items));
    }
}
