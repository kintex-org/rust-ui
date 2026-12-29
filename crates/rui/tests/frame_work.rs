//! Frame-pipeline work-counter regressions using the real layout and text backends.

use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rui::backend::{ParleyTextSystem, TaffyLayoutEngine};
use rui::geom::Size;
use rui::pipeline::FrameServices;
use rui::prelude::*;
use rui::traits::{
    FontId, GlyphBitmap, GlyphRasterRequest, InlineSpanPadding, ParagraphStyle, TextEditor,
    TextError, TextLayout, TextSpan, TextSystem,
};
use rui::tree::UiTree;
use rui::view::For;

struct CountingText {
    inner: ParleyTextSystem,
    calls: usize,
    keys: HashSet<String>,
}

impl CountingText {
    fn new() -> Self {
        Self {
            inner: ParleyTextSystem::without_system_fonts(),
            calls: 0,
            keys: HashSet::new(),
        }
    }

    fn record(
        &mut self,
        spans: &[TextSpan],
        padding: &[InlineSpanPadding],
        paragraph: &ParagraphStyle,
        max_width: Option<f32>,
        scale: f32,
    ) {
        self.calls += 1;
        self.keys.insert(format!(
            "{spans:?}|{padding:?}|{paragraph:?}|{max_width:?}|{scale:?}"
        ));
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
        self.record(spans, &[], paragraph, max_width, scale);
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
        self.record(spans, padding, paragraph, max_width, scale);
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
fn alternating_size_requests_send_each_text_key_once_per_frame() {
    let mut rows = div().class(tw!("flex w-full flex-col"));
    for index in 0..40 {
        rows = rows.child(
            div()
                .class(tw!("flex items-start gap-2"))
                .child(text(format!("marker-{index}")).class(tw!("w-4 shrink-0")))
                .child(
                    rich_text()
                        .class(tw!("flex-1 min-w-0 text-sm text-zinc-900"))
                        .child(text(format!(
                            "row-{index} has enough unique words to wrap across several lines when taffy changes the available width."
                        )))
                        .child(text(format!(" tail-{index}"))),
                ),
        );
    }
    for index in 0..4 {
        rows = rows.child(
            div()
                .class(tw!("grid grid-cols-2 gap-2"))
                .child(rich_text().child(text(format!(
                    "grid-{index}-left has unique content that wraps in a grid cell."
                ))))
                .child(rich_text().child(text(format!(
                    "grid-{index}-right has different unique content that wraps in a grid cell."
                )))),
        );
    }

    let mut text = CountingText::new();
    let mut tree = UiTree::new();
    tree.set_editor_factory(text.inner.editor_factory());
    tree.mount_view(
        div()
            .class(tw!("flex h-screen w-screen flex-col"))
            .child(rows),
    );
    let mut layout = TaffyLayoutEngine::new();
    {
        let mut services = FrameServices::new(&mut layout, &mut text);
        let _ = tree.frame(&mut services, Size::new(640.0, 480.0), 1.0, Instant::now());
    }

    assert!(text.calls > 0);
    assert_eq!(
        text.calls,
        text.keys.len(),
        "one frame requested a duplicate (node, key) pair; all text content in this test is unique"
    );
}

fn list_view(items: Signal<Vec<usize>>) -> impl View {
    div()
        .class(tw!("flex h-screen w-screen flex-col overflow-y-auto"))
        .child(For::new(
            items,
            |item| *item,
            |item| {
                div()
                    .class(tw!("flex items-start gap-2 border-b border-zinc-200 py-1"))
                    .child(text(format!("marker-{item}")).class(tw!("w-4 shrink-0")))
                    .child(
                        rich_text()
                            .class(tw!("flex-1 min-w-0 text-sm text-zinc-900"))
                            .child(text(format!(
                                "row-{item} has enough unique words to wrap across several lines when the available width changes."
                            )))
                            .child(text(format!(" tail-{item}"))),
                    )
            },
        ))
}

/// Returns style visits, layout sync visits, paint-bound evaluations, rebuilt
/// paints, text requests, and accessibility changes for changing a settled list
/// of `count` rows to `next` rows.
fn resize_work(count: usize, next: usize) -> (u64, u64, u64, u64, usize, usize) {
    let items = signal((0..count).collect::<Vec<usize>>());
    let mut text = CountingText::new();
    let mut tree = UiTree::new();
    tree.set_editor_factory(text.inner.editor_factory());
    tree.mount_view(list_view(items));
    let mut layout = TaffyLayoutEngine::new();
    let mut now = Instant::now();
    for _ in 0..3 {
        now += Duration::from_millis(16);
        let mut services = FrameServices::new(&mut layout, &mut text);
        let _ = tree.frame(&mut services, Size::new(640.0, 480.0), 1.0, now);
    }

    items.set((0..next).collect());
    let style_before = tree.style_resolve_visits();
    let sync_before = tree.layout_sync_visits();
    let paint_bounds_before = tree.handle().paint_bounds_count();
    let painted_before = tree.handle().painted_node_count();
    let text_before = text.calls;
    now += Duration::from_millis(16);
    let access_changes = {
        let mut services = FrameServices::new(&mut layout, &mut text);
        let output = tree.frame(&mut services, Size::new(640.0, 480.0), 1.0, now);
        output.a11y.nodes.len() + output.a11y.moved.len() + output.a11y.removed.len()
    };
    (
        tree.style_resolve_visits() - style_before,
        tree.layout_sync_visits() - sync_before,
        tree.handle().paint_bounds_count() - paint_bounds_before,
        tree.handle().painted_node_count() - painted_before,
        text.calls - text_before,
        access_changes,
    )
}

#[test]
fn one_append_work_is_independent_of_the_mounted_list() {
    let small = resize_work(100, 101);
    let large = resize_work(2_000, 2_001);
    assert_eq!(
        small, large,
        "append work must be independent of mounted nodes (style visits, sync visits, paint bounds, paints, text requests, access changes)"
    );
}

#[test]
fn one_removal_work_is_independent_of_the_mounted_list() {
    let small = resize_work(100, 99);
    let large = resize_work(2_000, 1_999);
    assert_eq!(
        small, large,
        "removal work must be independent of mounted nodes (style visits, sync visits, paint bounds, paints, text requests, access changes)"
    );
}
