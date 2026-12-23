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
use rui_core::view::{NodeRef, Presence, View, div};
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
                .child(div().class(content_class).test_id("child")),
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

fn content_id(tree: &UiTree) -> rui_core::tree::NodeId {
    tree.nodes()
        .find(|node| node.test_id() == Some("content"))
        .expect("content node")
        .id()
}

/// Block-layout popover whose content node is the scroll container: the child
/// overflows instead of shrinking, so the capped content node has a real
/// scroll range.
fn scroll_popover(height: Signal<f32>, anchor_top: Signal<f32>) -> impl View {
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
                .class(cls("overflow-y-auto"))
                .child(div().class(content_class).test_id("child")),
        )
}

/// Mounts the scroll popover, frames twice, scrolls the content node down by
/// 80px and returns the tree, layout engine, content node and height signal.
fn scrolled_popover(
    height: f32,
) -> (
    UiTree,
    TaffyLayoutEngine,
    rui_core::tree::NodeId,
    Signal<f32>,
) {
    let mut tree = UiTree::new();
    let height_signal = signal(height);
    let anchor_top = signal(500.0_f32);
    tree.mount_view(scroll_popover(height_signal, anchor_top));
    let mut layout = TaffyLayoutEngine::new();
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());
    let content = content_id(&tree);
    // 700px natural fit neither side; the larger side above caps at 496.
    assert_eq!(content_bounds(&tree).size.height, 496.0);
    assert!(tree.access_action(content, rui_core::access::AccessAction::ScrollDown));
    assert!(tree.access_action(content, rui_core::access::AccessAction::ScrollDown));
    frame(&mut tree, &mut layout, viewport());
    assert_eq!(tree.scroll_offset(content).y, 80.0);
    (tree, layout, content, height_signal)
}

#[test]
fn scrolled_popover_keeps_offset_when_descendant_grows() {
    let (mut tree, mut layout, content, height) = scrolled_popover(700.0);

    // A descendant grows; side and cap stay, the offset must survive the
    // natural measuring pass.
    height.set(720.0);
    frame(&mut tree, &mut layout, viewport());

    assert_eq!(
        tree.scroll_offset(content).y,
        80.0,
        "the measuring pass must not clamp the offset against the uncapped viewport"
    );
    assert_eq!(content_bounds(&tree).size.height, 496.0);
    assert_eq!(content_bounds(&tree).origin.y, 0.0);
}

#[test]
fn scrolled_popover_clamps_offset_to_the_real_range_on_shrink() {
    let (mut tree, mut layout, content, height) = scrolled_popover(700.0);

    // Shrinking to 550 leaves a real range of 54 below the cap: the offset
    // must be clamped against that range once the constrained layout ran,
    // not zeroed by the uncapped measuring pass.
    height.set(550.0);
    frame(&mut tree, &mut layout, viewport());

    assert_eq!(
        tree.scroll_offset(content).y,
        54.0,
        "offset clamps against the constrained range (550 - 496)"
    );
    assert_eq!(content_bounds(&tree).size.height, 496.0);
}

#[test]
fn scrolled_popover_flip_clamps_offset_against_the_new_side() {
    let (mut tree, mut layout, content, height) = scrolled_popover(700.0);

    // Shrinking to 50 flips the popover below the anchor, where everything
    // fits: the offset clamps to the new side's range once the constrained
    // layout ran.
    height.set(50.0);
    frame(&mut tree, &mut layout, viewport());

    let bounds = content_bounds(&tree);
    assert_eq!(bounds.origin.y, 536.0, "flipped below the anchor");
    assert_eq!(
        tree.scroll_offset(content).y,
        0.0,
        "clamped against the new side's real range"
    );
}

#[test]
fn measuring_pass_never_publishes_the_uncapped_viewport() {
    // Flex content: the child shrinks under the cap (496) and grows to its
    // natural height (720) when the cap is dropped, so a publish during the
    // measuring pass is observable.
    let mut tree = UiTree::new();
    let height = signal(700.0_f32);
    let anchor_top = signal(500.0_f32);
    tree.mount_view(popover(height, anchor_top, true));
    let mut layout = TaffyLayoutEngine::new();
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());
    let content = content_id(&tree);
    let child = tree
        .nodes()
        .find(|node| node.test_id() == Some("child"))
        .expect("child node")
        .id();
    assert_eq!(content_bounds(&tree).size.height, 496.0);

    // Consumers like VirtualList or a scrollbar read these signals.
    let handle = tree.handle();
    let metrics = handle.scroll_metrics(content);
    let content_size = handle.size_signal(content);
    let child_size = handle.size_signal(child);
    let seen = Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = Rc::clone(&seen);
    let _effect = rui_core::reactive::effect(move || {
        let m = metrics.get();
        log.borrow_mut().push((
            m.viewport.height,
            m.content.height,
            content_size.get().height,
            child_size.get().height,
        ));
    });
    frame(&mut tree, &mut layout, viewport());

    height.set(720.0);
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());

    for (viewport, extent, content_h, child_h) in seen.borrow().iter() {
        assert!(
            *viewport <= 496.0,
            "uncapped viewport {viewport} was published during the measuring pass"
        );
        assert!(
            *extent <= 496.0,
            "uncapped content extent {extent} was published during the measuring pass"
        );
        assert!(
            *content_h <= 496.0,
            "uncapped content size {content_h} was published during the measuring pass"
        );
        assert!(
            *child_h <= 496.0,
            "uncapped child size {child_h} was published during the measuring pass"
        );
    }
    assert_eq!(
        seen.borrow().last(),
        Some(&(496.0, 496.0, 496.0, 496.0)),
        "the constrained values are published once the constrained layout ran"
    );
}

#[test]
fn one_frame_after_change_paints_the_final_constrained_bounds() {
    let mut tree = UiTree::new();
    let height = signal(30.0_f32);
    let anchor_top = signal(500.0_f32);
    tree.mount_view(popover(height, anchor_top, false));
    let mut layout = TaffyLayoutEngine::new();
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());
    assert_eq!(content_bounds(&tree).origin.y, 536.0);

    // Growing to 330 flips the popover above the anchor. Exactly one frame
    // must be enough to reach the final constrained state; an intermediate
    // natural size must never be what a paint would use.
    height.set(330.0);
    frame(&mut tree, &mut layout, viewport());

    let bounds = content_bounds(&tree);
    assert_eq!(bounds.origin.y, 166.0, "500 - 4 - 330");
    assert_eq!(bounds.size.height, 330.0);
}

/// Scroll popover whose anchor can be unmounted while the popover stays open.
fn removable_anchor_popover(
    height: Signal<f32>,
    anchor_top: Signal<f32>,
    anchor_mounted: Signal<bool>,
) -> impl View {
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
    let anchor_ref_child = anchor_ref.clone();
    div()
        .class(cls("relative w-[800px] h-[600px]"))
        .child(Presence::new(anchor_mounted, move || {
            div()
                .class(anchor_class())
                .node_ref(anchor_ref_child.clone())
                .test_id("anchor")
        }))
        .child(
            Portal::new()
                .anchor(anchor_ref)
                .side(Side::Bottom)
                .align(Align::Start)
                .offset(4.0)
                .flip(true)
                .test_id("content")
                .class(cls("overflow-y-auto"))
                .child(div().class(content_class).test_id("child")),
        )
}

/// Scroll popover whose content can be hidden with `display: none` while the
/// popover stays open.
fn hideable_popover(height: Signal<f32>, anchor_top: Signal<f32>, open: Signal<bool>) -> impl View {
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
    let portal_class = move || {
        if open.get() {
            cls("overflow-y-auto")
        } else {
            cls("hidden overflow-y-auto")
        }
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
                .child(div().class(content_class).test_id("child")),
        )
}

/// Every published (viewport height, offset y) pair of a content node.
type SeenMetrics = Rc<std::cell::RefCell<Vec<(f32, f32)>>>;

/// Logs every published (viewport height, offset y) pair of the content node.
fn metrics_log(
    tree: &UiTree,
    content: rui_core::tree::NodeId,
) -> (SeenMetrics, rui_core::reactive::Effect) {
    let metrics = tree.handle().scroll_metrics(content);
    let seen = Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = Rc::clone(&seen);
    let effect = rui_core::reactive::effect(move || {
        let m = metrics.get();
        log.borrow_mut().push((m.viewport.height, m.offset.y));
    });
    (seen, effect)
}

#[test]
fn removed_anchor_keeps_last_position_and_content_keeps_updating() {
    let mut tree = UiTree::new();
    let height = signal(700.0_f32);
    let anchor_top = signal(500.0_f32);
    let anchor_mounted = signal(true);
    tree.mount_view(removable_anchor_popover(height, anchor_top, anchor_mounted));
    let mut layout = TaffyLayoutEngine::new();
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());
    let content = content_id(&tree);
    // 700px fit neither side; the larger side above caps at 496.
    assert_eq!(content_bounds(&tree).size.height, 496.0);
    assert!(tree.access_action(content, rui_core::access::AccessAction::ScrollDown));
    assert!(tree.access_action(content, rui_core::access::AccessAction::ScrollDown));
    frame(&mut tree, &mut layout, viewport());
    assert_eq!(tree.scroll_offset(content).y, 80.0);

    // The anchor unmounts while the popover stays open: the last valid
    // position and limit are kept.
    anchor_mounted.set(false);
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());
    assert!(
        tree.nodes()
            .find(|node| node.test_id() == Some("anchor"))
            .is_none(),
        "the anchor node is removed"
    );
    assert_eq!(
        content_bounds(&tree).origin.y,
        0.0,
        "the last position is kept"
    );
    assert_eq!(
        content_bounds(&tree).size.height,
        496.0,
        "the last limit is kept"
    );

    // Content dirt with the anchor gone must still update the layout
    // instead of freezing in a measuring window that nothing settles.
    height.set(720.0);
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());

    let child_bounds = tree
        .nodes()
        .find(|node| node.test_id() == Some("child"))
        .expect("child node")
        .bounds();
    assert_eq!(
        child_bounds.size.height, 720.0,
        "the content keeps updating without an anchor"
    );
    assert_eq!(
        content_bounds(&tree).size.height,
        496.0,
        "the last limit is kept"
    );
    assert_eq!(
        content_bounds(&tree).origin.y,
        0.0,
        "the last position is kept"
    );
    assert_eq!(
        tree.scroll_offset(content).y,
        80.0,
        "the scroll offset survives"
    );
}

#[test]
fn resize_keeps_scroll_offset_and_never_publishes_uncapped_metrics() {
    let mut tree = UiTree::new();
    let height = signal(700.0_f32);
    let anchor_top = signal(300.0_f32);
    tree.mount_view(scroll_popover(height, anchor_top));
    let mut layout = TaffyLayoutEngine::new();
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());
    let content = content_id(&tree);
    // Above the anchor 296px are free, below 264px: the larger side above
    // caps the 700px content at 296.
    assert_eq!(content_bounds(&tree).size.height, 296.0);
    assert_eq!(content_bounds(&tree).origin.y, 0.0);
    assert!(tree.access_action(content, rui_core::access::AccessAction::ScrollDown));
    assert!(tree.access_action(content, rui_core::access::AccessAction::ScrollDown));
    frame(&mut tree, &mut layout, viewport());
    assert_eq!(tree.scroll_offset(content).y, 80.0);

    let (seen, _effect) = metrics_log(&tree, content);
    frame(&mut tree, &mut layout, viewport());

    // Growing the window to 800px frees 464px below the anchor: the
    // popover flips below and caps at 464. The re-measure must run inside
    // the measuring window, so the offset is clamped only against the
    // constrained range and no uncapped viewport is published.
    frame(&mut tree, &mut layout, Size::new(800.0, 800.0));

    let bounds = content_bounds(&tree);
    assert_eq!(
        bounds.origin.y, 336.0,
        "flipped below the anchor (300 + 32 + 4)"
    );
    assert_eq!(
        bounds.size.height, 464.0,
        "capped to the roomier side below"
    );
    assert_eq!(
        tree.scroll_offset(content).y,
        80.0,
        "the resize must not reset the scroll offset"
    );
    for (viewport_h, _) in seen.borrow().iter() {
        assert!(
            *viewport_h <= 464.0,
            "uncapped viewport {viewport_h} was published during the resize"
        );
    }
    assert_eq!(
        seen.borrow().last(),
        Some(&(464.0, 80.0)),
        "the constrained values are published once the constrained layout ran"
    );
}

#[test]
fn reopened_popover_keeps_scroll_offset_and_never_publishes_uncapped_metrics() {
    let mut tree = UiTree::new();
    let height = signal(700.0_f32);
    let anchor_top = signal(500.0_f32);
    let open = signal(true);
    tree.mount_view(hideable_popover(height, anchor_top, open));
    let mut layout = TaffyLayoutEngine::new();
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());
    let content = content_id(&tree);
    assert_eq!(content_bounds(&tree).size.height, 496.0);
    assert!(tree.access_action(content, rui_core::access::AccessAction::ScrollDown));
    assert!(tree.access_action(content, rui_core::access::AccessAction::ScrollDown));
    frame(&mut tree, &mut layout, viewport());
    assert_eq!(tree.scroll_offset(content).y, 80.0);

    let (seen, _effect) = metrics_log(&tree, content);
    frame(&mut tree, &mut layout, viewport());

    // Close and reopen the popover without unmounting it. Showing the
    // content again must measure inside the measuring window.
    open.set(false);
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());
    assert_eq!(
        tree.nodes()
            .find(|node| node.test_id() == Some("content"))
            .expect("content node")
            .computed_style()
            .display,
        rui_style::Display::None,
        "the content is really hidden while closed"
    );
    open.set(true);
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());

    assert_eq!(content_bounds(&tree).size.height, 496.0);
    assert_eq!(content_bounds(&tree).origin.y, 0.0);
    assert_eq!(
        tree.scroll_offset(content).y,
        80.0,
        "closing and reopening must not reset the scroll offset"
    );
    for (viewport_h, _) in seen.borrow().iter() {
        assert!(
            *viewport_h <= 496.0,
            "uncapped viewport {viewport_h} was published while reopening"
        );
    }
    assert_eq!(
        seen.borrow().last(),
        Some(&(496.0, 80.0)),
        "the constrained values are published once the constrained layout ran"
    );
}

#[test]
fn reopened_popover_is_placed_from_its_natural_size() {
    let mut tree = UiTree::new();
    let height = signal(700.0_f32);
    let anchor_top = signal(500.0_f32);
    let open = signal(true);
    tree.mount_view(hideable_popover(height, anchor_top, open));
    let mut layout = TaffyLayoutEngine::new();
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());
    assert_eq!(content_bounds(&tree).size.height, 496.0);

    // Shrink the content while it is hidden, then show it again: the side
    // and position must be decided from the fresh natural size (300px fit
    // above the anchor), not from the stale constrained layout.
    open.set(false);
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());
    assert_eq!(
        tree.nodes()
            .find(|node| node.test_id() == Some("content"))
            .expect("content node")
            .computed_style()
            .display,
        rui_style::Display::None,
        "the content is really hidden while closed"
    );
    height.set(300.0);
    frame(&mut tree, &mut layout, viewport());
    open.set(true);
    frame(&mut tree, &mut layout, viewport());
    frame(&mut tree, &mut layout, viewport());

    let bounds = content_bounds(&tree);
    assert_eq!(bounds.size.height, 300.0, "measured at the natural size");
    assert_eq!(
        bounds.origin.y, 196.0,
        "placed from the natural size (500 - 4 - 300)"
    );
}
