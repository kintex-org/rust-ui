//! Regression tests for overlay placement when the content changes while a
//! size limit is active. The side must be decided from the unconstrained
//! natural size: the tree measures once without the limit, then places and
//! constrains again. These tests drive the real taffy layout engine.

use std::rc::Rc;
use std::time::Instant;

use rui_core::FrameServices;
use rui_core::geom::{Rect, Size};
use rui_core::overlay::{Align, Portal, Side};
use rui_core::reactive::{Signal, signal};
use rui_core::traits::{
    FontId, GlyphBitmap, GlyphRasterRequest, ParagraphStyle, TextEditor, TextError, TextLayout,
    TextSpan, TextSystem,
};
use rui_core::tree::UiTree;
use rui_core::view::{NodeRef, View, div};
use rui_layout::TaffyLayoutEngine;
use rui_style::{Class, Theme, parse_class};

/// Text system stub: the tests mount no text, so every entry point fails.
struct NoText;

impl TextSystem for NoText {
    fn register_font(&mut self, _name: &str, _data: Vec<u8>) -> Result<FontId, TextError> {
        Err(TextError::Unsupported(String::from("stub")))
    }

    fn layout(
        &mut self,
        _spans: &[TextSpan],
        _paragraph: &ParagraphStyle,
        _max_width: Option<f32>,
        _scale: f32,
    ) -> Result<Rc<dyn TextLayout>, TextError> {
        Err(TextError::Unsupported(String::from("stub")))
    }

    fn rasterize_glyph(&mut self, _request: &GlyphRasterRequest<'_>) -> Option<GlyphBitmap> {
        None
    }

    fn create_editor(&mut self) -> Box<dyn TextEditor> {
        unimplemented!("stub text system creates no editors")
    }
}

fn cls(source: &str) -> Class {
    parse_class(source, &Theme::default())
        .unwrap_or_else(|d| panic!("parse failed for `{source}`: {d:?}"))
}

fn frame(tree: &mut UiTree, layout: &mut TaffyLayoutEngine, size: Size) {
    let mut text = NoText;
    let mut services = FrameServices::new(layout, &mut text);
    tree.frame(&mut services, size, 1.0, Instant::now());
}

fn viewport() -> Size {
    Size::new(800.0, 600.0)
}

/// Returns the bounds of the portal content node.
fn content_bounds(tree: &UiTree) -> Rect {
    let content = tree
        .nodes()
        .find(|node| node.test_id() == Some("content"))
        .expect("content node");
    content.bounds()
}

/// Mounts an anchor at (100, anchor_top) and a bottom-flipping popover whose
/// content height follows `height`. The content node is a flex column, so a
/// capped layout shrinks the child instead of overflowing and hides the
/// natural size.
fn popover(height: Signal<f32>, anchor_top: Signal<f32>, scroll: bool) -> impl View {
    let anchor_ref = NodeRef::new();
    let top = anchor_top;
    let anchor_class = move || {
        cls(&format!(
            "absolute left-[100px] top-[{}px] w-[80px] h-[32px]",
            top.get()
        ))
    };
    let h = height;
    let content_class = move || cls(&format!("w-[200px] h-[{}px]", h.get()));
    let portal_class = if scroll {
        cls("flex flex-col overflow-y-auto")
    } else {
        cls("flex flex-col")
    };
    div()
        .class(cls("relative w-[800px] h-[600px]"))
        .child(div().class(anchor_class).node_ref(anchor_ref.clone()))
        .child(
            Portal::new()
                .anchor(anchor_ref)
                .side(Side::Bottom)
                .align(Align::Start)
                .offset(4.0)
                .flip(true)
                .test_id("content")
                .class(portal_class)
                .child(div().class(content_class)),
        )
}

#[test]
fn growing_content_flips_to_the_roomier_side() {
    let mut tree = UiTree::new();
    let height = signal(30.0_f32);
    let anchor_top = signal(500.0_f32);
    tree.mount_view(popover(height, anchor_top, false));
    let mut layout = TaffyLayoutEngine::new();
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());

    // 30px fit below the anchor (64px free), so the popover opens downward.
    let bounds = content_bounds(&tree);
    assert_eq!(bounds.origin.y, 536.0, "opens below the anchor");
    assert_eq!(bounds.size.height, 30.0);

    // The content grows to 330px: only the 496px above the anchor fit.
    height.set(330.0);
    frame(&mut tree, &mut layout, viewport());

    let bounds = content_bounds(&tree);
    assert_eq!(
        bounds.size.height, 330.0,
        "the content is measured at its natural size"
    );
    assert_eq!(
        bounds.origin.y, 166.0,
        "the popover flips above the anchor (500 - 4 - 330)"
    );
}

#[test]
fn shrinking_content_flips_back() {
    let mut tree = UiTree::new();
    let height = signal(330.0_f32);
    let anchor_top = signal(500.0_f32);
    tree.mount_view(popover(height, anchor_top, false));
    let mut layout = TaffyLayoutEngine::new();
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());

    let bounds = content_bounds(&tree);
    assert_eq!(bounds.origin.y, 166.0, "330px only fit above the anchor");

    height.set(30.0);
    frame(&mut tree, &mut layout, viewport());

    let bounds = content_bounds(&tree);
    assert_eq!(bounds.size.height, 30.0);
    assert_eq!(
        bounds.origin.y, 536.0,
        "the popover flips back below the anchor"
    );
}

#[test]
fn moved_anchor_repositions_from_the_natural_size() {
    let mut tree = UiTree::new();
    let height = signal(700.0_f32);
    let anchor_top = signal(500.0_f32);
    tree.mount_view(popover(height, anchor_top, false));
    let mut layout = TaffyLayoutEngine::new();
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());

    // 700px fit neither side; the larger side above (496px) wins and caps.
    let bounds = content_bounds(&tree);
    assert_eq!(bounds.size.height, 496.0);
    assert_eq!(bounds.origin.y, 0.0);

    // Moving the anchor down frees 556px above: the cap must grow to the
    // natural measurement, not stay at the old 496px.
    anchor_top.set(560.0);
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());

    let bounds = content_bounds(&tree);
    assert_eq!(
        bounds.size.height, 556.0,
        "the cap follows the natural size on the new side"
    );
    assert_eq!(bounds.origin.y, 0.0, "560 - 4 - 556");
}

#[test]
fn viewport_change_repositions_from_the_natural_size() {
    let mut tree = UiTree::new();
    let height = signal(30.0_f32);
    let anchor_top = signal(500.0_f32);
    tree.mount_view(popover(height, anchor_top, false));
    let mut layout = TaffyLayoutEngine::new();
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());
    assert_eq!(content_bounds(&tree).origin.y, 536.0);

    // A 560px viewport leaves only 24px below the anchor.
    frame(&mut tree, &mut layout, Size::new(800.0, 560.0));

    let bounds = content_bounds(&tree);
    assert_eq!(bounds.size.height, 30.0);
    assert_eq!(
        bounds.origin.y, 466.0,
        "the popover flips above the anchor (500 - 4 - 30)"
    );
}

#[test]
fn content_larger_than_both_sides_scrolls_within_the_larger_one() {
    let mut tree = UiTree::new();
    let height = signal(30.0_f32);
    let anchor_top = signal(500.0_f32);
    tree.mount_view(popover(height, anchor_top, true));
    let mut layout = TaffyLayoutEngine::new();
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());
    assert_eq!(content_bounds(&tree).origin.y, 536.0);

    // Growing to 700px fits neither side; the larger side above (496px)
    // wins and the content is capped to it so it can scroll.
    height.set(700.0);
    frame(&mut tree, &mut layout, viewport());

    let bounds = content_bounds(&tree);
    assert_eq!(
        bounds.size.height, 496.0,
        "capped to the larger side above the anchor"
    );
    assert_eq!(bounds.origin.y, 0.0, "500 - 4 - 496");
}

#[test]
fn idle_overlay_causes_no_extra_layout_pass() {
    let mut tree = UiTree::new();
    let height = signal(30.0_f32);
    let anchor_top = signal(500.0_f32);
    tree.mount_view(popover(height, anchor_top, false));
    let mut layout = TaffyLayoutEngine::new();
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());

    let published = tree.handle().bounds_publish_count();
    frame(&mut tree, &mut layout, viewport());
    assert_eq!(
        tree.handle().bounds_publish_count(),
        published,
        "a frame without changes must not re-run layout"
    );
}
