//! Layout motion: opt-in transitions of a node's bounds, driven by the real
//! Taffy layout and an explicit clock.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rui::core::on_cleanup;
use rui::core::view::{For, Show};
use rui::prelude::*;
use rui::tree::UiTree;
use rui::view::NodeRef;
use rui::{FrameOutput, FrameServices, Size};
use rui_layout::TaffyLayoutEngine;
use rui_text::ParleyTextSystem;

struct Stage {
    tree: UiTree,
    layout: TaffyLayoutEngine,
    text: ParleyTextSystem,
    now: Instant,
}

impl Stage {
    fn new(view: impl View) -> Self {
        let mut tree = UiTree::new();
        tree.mount_view(view);
        let mut stage = Self {
            tree,
            layout: TaffyLayoutEngine::new(),
            text: ParleyTextSystem::without_system_fonts(),
            now: Instant::now(),
        };
        for _ in 0..4 {
            stage.frame();
        }
        stage
    }

    fn frame(&mut self) -> FrameOutput {
        self.now += Duration::from_millis(16);
        let mut services = FrameServices::new(&mut self.layout, &mut self.text);
        self.tree
            .frame(&mut services, Size::new(320.0, 240.0), 1.0, self.now)
    }

    /// Runs frames until the tree rests, with a bound against infinite loops.
    fn settle(&mut self) {
        for _ in 0..60 {
            self.frame();
            if !self.tree.needs_frame() {
                return;
            }
        }
        panic!("tree did not rest after 60 frames");
    }
}

/// A column whose first child grows from 40px to 80px, pushing the second
/// child (the moving box) down by 40px.
fn column(tall: Signal<bool>, moved: &NodeRef) -> impl View {
    div()
        .class(tw!("flex flex-col"))
        .child(div().class(move || {
            if tall.get() {
                tw!("h-20 w-10")
            } else {
                tw!("h-10 w-10")
            }
        }))
        .child(
            div()
                .class(tw!("transition-layout duration-100 ease-linear h-10 w-10"))
                .node_ref(moved.clone()),
        )
}

#[test]
fn layout_transition_animates_a_moved_node_from_its_old_bounds() {
    let tall = signal(false);
    let moved = NodeRef::new();
    let mut stage = Stage::new(column(tall, &moved));
    let id = moved.id().expect("moving box mounted");

    let before = stage.tree.visual_bounds(id).expect("bounds");
    tall.set(true);
    stage.frame();

    // The motion starts at the old position: the first frame after the change
    // still paints the box where it was.
    let start = stage.tree.visual_bounds(id).expect("bounds");
    assert_eq!(
        start.origin.y, before.origin.y,
        "motion must start at the old position"
    );
    assert!(stage.tree.needs_frame(), "motion keeps frames coming");

    // Hit testing follows the painted box. The growing first box spans y 0..80
    // and paints below the moving box, so probes compare against the moving
    // node's id: y=45 is inside the old position (40..80) but above the
    // mid-flight top (~46.4), y=60 is inside the mid-flight box, and y=100 is
    // only inside the final position (80..120).
    assert_eq!(
        stage.tree.hit_test(Point::new(5.0, 45.0)),
        Some(id),
        "old position must hit at the motion start"
    );

    // Mid-flight (16ms into a 100ms linear move of 40px): ~6.4px down.
    stage.frame();
    let mid = stage.tree.visual_bounds(id).expect("bounds");
    let expected_mid = before.origin.y + 40.0 * 0.16;
    assert!(
        (mid.origin.y - expected_mid).abs() < 2.0,
        "mid-flight y {} should be near {expected_mid}",
        mid.origin.y
    );
    assert_ne!(
        stage.tree.hit_test(Point::new(5.0, 45.0)),
        Some(id),
        "old position must not hit the moving box mid-flight"
    );
    assert_eq!(
        stage.tree.hit_test(Point::new(5.0, 60.0)),
        Some(id),
        "painted mid-flight position must hit"
    );
    assert_ne!(
        stage.tree.hit_test(Point::new(5.0, 100.0)),
        Some(id),
        "final position must not hit yet mid-flight"
    );

    // The motion ends at the new layout bounds and the window rests.
    stage.settle();
    let end = stage.tree.visual_bounds(id).expect("bounds");
    assert!(
        (end.origin.y - (before.origin.y + 40.0)).abs() < 0.5,
        "end y {} should be {}",
        end.origin.y,
        before.origin.y + 40.0
    );
    assert!(!stage.tree.needs_frame());
    assert!(stage.tree.animations_idle());
    assert_eq!(
        stage.tree.hit_test(Point::new(5.0, 100.0)),
        Some(id),
        "final position must hit after the motion"
    );
}

#[test]
fn layout_motion_retarget_mid_flight_does_not_jump() {
    let tall = signal(false);
    let moved = NodeRef::new();
    let mut stage = Stage::new(column(tall, &moved));
    let id = moved.id().expect("moving box mounted");
    let before = stage.tree.visual_bounds(id).expect("bounds").origin.y;

    tall.set(true);
    stage.frame();
    stage.frame();
    let mid = stage.tree.visual_bounds(id).expect("bounds").origin.y;
    assert!(mid > before, "the box must be moving down");

    // Reverse mid-flight: the displayed value continues from where it was,
    // instead of snapping to either target.
    tall.set(false);
    stage.frame();
    let after = stage.tree.visual_bounds(id).expect("bounds").origin.y;
    assert!(
        after > mid && after < before + 40.0,
        "retarget must continue from {mid}, got {after}"
    );

    stage.settle();
    assert!(
        (stage.tree.visual_bounds(id).expect("bounds").origin.y - before).abs() < 0.5,
        "the reversed motion ends at the original position"
    );
    assert!(!stage.tree.needs_frame());
}

#[test]
fn layout_motion_reduced_motion_jumps_to_the_new_bounds() {
    let tall = signal(false);
    let moved = NodeRef::new();
    let mut stage = Stage::new(column(tall, &moved));
    let id = moved.id().expect("moving box mounted");
    let before = stage.tree.visual_bounds(id).expect("bounds").origin.y;

    stage.tree.set_reduced_motion(true);
    stage.frame();
    tall.set(true);
    stage.frame();

    let after = stage.tree.visual_bounds(id).expect("bounds").origin.y;
    assert!(
        (after - (before + 40.0)).abs() < 0.5,
        "reduced motion jumps to the new bounds, got {after}"
    );
    assert!(!stage.tree.needs_frame());
    assert!(stage.tree.animations_idle());
}

#[test]
fn layout_motion_keyed_reorder_animates_rows() {
    let items = signal(vec![1, 2, 3]);
    let refs: std::collections::HashMap<i32, NodeRef> = [
        (1, NodeRef::new()),
        (2, NodeRef::new()),
        (3, NodeRef::new()),
    ]
    .into_iter()
    .collect();
    let row_refs = refs.clone();
    let mut stage = Stage::new(div().class(tw!("flex flex-col")).child(For::new(
        items,
        |item| *item,
        move |item| {
            div()
                .class(tw!("transition-layout duration-100 ease-linear h-10 w-10"))
                .node_ref(row_refs[item].clone())
                .child(text(format!("row {item}")))
        },
    )));

    let one = refs[&1].id().expect("row 1 mounted");
    let three = refs[&3].id().expect("row 3 mounted");
    assert_eq!(stage.tree.visual_bounds(one).expect("bounds").origin.y, 0.0);
    assert_eq!(
        stage.tree.visual_bounds(three).expect("bounds").origin.y,
        80.0
    );

    items.update(|items| items.reverse());
    stage.frame();
    // The motion starts at the old positions.
    assert_eq!(stage.tree.visual_bounds(one).expect("bounds").origin.y, 0.0);
    stage.frame();
    let one_mid = stage.tree.visual_bounds(one).expect("bounds").origin.y;
    let three_mid = stage.tree.visual_bounds(three).expect("bounds").origin.y;
    assert!(
        one_mid > 0.0 && one_mid < 80.0,
        "row 1 must travel down, got {one_mid}"
    );
    assert!(
        three_mid > 0.0 && three_mid < 80.0,
        "row 3 must travel up, got {three_mid}"
    );

    stage.settle();
    assert!(
        (stage.tree.visual_bounds(one).expect("bounds").origin.y - 80.0).abs() < 0.5,
        "row 1 ends at the bottom"
    );
    assert!(
        stage
            .tree
            .visual_bounds(three)
            .expect("bounds")
            .origin
            .y
            .abs()
            < 0.5,
        "row 3 ends at the top"
    );
    assert!(!stage.tree.needs_frame());
}

#[test]
fn layout_motion_scrolling_does_not_trigger_motion() {
    let scroller = NodeRef::new();
    let row = NodeRef::new();
    let mut stage = Stage::new(
        div().child(
            div()
                .class(tw!("h-20 w-40 overflow-y-auto"))
                .node_ref(scroller.clone())
                .child(
                    div()
                        .class(tw!("flex flex-col"))
                        .child(
                            div()
                                .class(tw!("transition-layout duration-100 h-10 w-10"))
                                .node_ref(row.clone()),
                        )
                        .child(div().class(tw!("h-40 w-10"))),
                ),
        ),
    );
    let row_id = row.id().expect("row mounted");
    let scroller_id = scroller.id().expect("scroller mounted");
    let before = stage.tree.visual_bounds(row_id).expect("bounds").origin.y;

    stage
        .tree
        .handle()
        .scroll_to(scroller_id, Point::new(0.0, 30.0));
    stage.frame();

    // Scrolling moves the painted position through the scroll offset, not
    // through layout, so no layout motion may start. The scroll itself may
    // keep one settling frame, but no animation state may appear.
    assert!(
        stage.tree.animations_idle(),
        "scrolling started an animation"
    );
    assert!(
        !stage.tree.has_pending_animations(),
        "scrolling left pending animation state"
    );
    stage.frame();
    assert!(
        !stage.tree.needs_frame(),
        "the tree must rest after scrolling"
    );
    let after = stage.tree.visual_bounds(row_id).expect("bounds").origin.y;
    assert!(
        (after - (before - 30.0)).abs() < 0.5,
        "the row follows the scroll offset: before {before}, after {after}"
    );
}

/// A layout engine wrapper that counts `compute` calls, to prove that
/// position-only motion runs no layout pass.
struct CountingLayout {
    inner: TaffyLayoutEngine,
    compute_calls: usize,
}

impl rui::traits::LayoutEngine for CountingLayout {
    fn create_node(&mut self, style: &rui::ComputedStyle) -> rui::traits::LayoutId {
        self.inner.create_node(style)
    }

    fn update_node(&mut self, id: rui::traits::LayoutId, style: &rui::ComputedStyle) {
        self.inner.update_node(id, style);
    }

    fn remove_node(&mut self, id: rui::traits::LayoutId) {
        self.inner.remove_node(id);
    }

    fn set_children(&mut self, parent: rui::traits::LayoutId, children: &[rui::traits::LayoutId]) {
        self.inner.set_children(parent, children);
    }

    fn mark_dirty(&mut self, id: rui::traits::LayoutId) {
        self.inner.mark_dirty(id);
    }

    fn mark_measured(&mut self, id: rui::traits::LayoutId, measured: bool) {
        self.inner.mark_measured(id, measured);
    }

    fn compute(
        &mut self,
        root: rui::traits::LayoutId,
        available: Size,
        scale: f32,
        measure: &mut dyn FnMut(rui::traits::MeasureInput) -> Size,
    ) -> rui::traits::LayoutOutput {
        self.compute_calls += 1;
        self.inner.compute(root, available, scale, measure)
    }
}

#[test]
fn layout_motion_position_only_runs_no_layout_compute() {
    let tall = signal(false);
    let moved = NodeRef::new();
    let mut tree = UiTree::new();
    tree.mount_view(column(tall, &moved));
    let mut layout = CountingLayout {
        inner: TaffyLayoutEngine::new(),
        compute_calls: 0,
    };
    let mut text = ParleyTextSystem::without_system_fonts();
    let mut now = Instant::now();
    let size = Size::new(320.0, 240.0);

    let frame = |tree: &mut UiTree,
                 layout: &mut CountingLayout,
                 text: &mut ParleyTextSystem,
                 now: &mut Instant| {
        *now += Duration::from_millis(16);
        let mut services = FrameServices::new(layout, text);
        tree.frame(&mut services, size, 1.0, *now)
    };

    for _ in 0..4 {
        frame(&mut tree, &mut layout, &mut text, &mut now);
    }
    let id = moved.id().expect("moving box mounted");
    tall.set(true);
    frame(&mut tree, &mut layout, &mut text, &mut now);
    assert!(tree.needs_frame(), "the motion keeps frames coming");
    let computes_after_change = layout.compute_calls;

    // Five motion frames: the box only changes its paint offset, so no
    // layout pass may run.
    for _ in 0..5 {
        frame(&mut tree, &mut layout, &mut text, &mut now);
        assert!(tree.needs_frame(), "motion frame must keep going");
    }
    assert_eq!(
        layout.compute_calls, computes_after_change,
        "position-only motion must not run LayoutEngine::compute"
    );
    assert!(
        tree.visual_bounds(id).expect("bounds").origin.y > 40.0,
        "the box is mid-flight"
    );
}

#[test]
fn layout_motion_size_animates_the_painted_box_without_moving_children() {
    let wide = signal(false);
    let sized = NodeRef::new();
    let child = NodeRef::new();
    let mut stage = Stage::new(
        div().child(
            div()
                .class(move || {
                    if wide.get() {
                        tw!("transition-layout duration-100 ease-linear w-20 h-10")
                    } else {
                        tw!("transition-layout duration-100 ease-linear w-10 h-10")
                    }
                })
                .node_ref(sized.clone())
                .child(div().class(tw!("h-4 w-4")).node_ref(child.clone())),
        ),
    );
    let sized_id = sized.id().expect("sized box mounted");
    let child_id = child.id().expect("child mounted");
    let before = stage.tree.visual_bounds(sized_id).expect("bounds");
    let child_before = stage.tree.visual_bounds(child_id).expect("bounds");
    assert_eq!(before.size.width, 40.0);

    wide.set(true);
    stage.frame();
    stage.frame();
    let mid = stage.tree.visual_bounds(sized_id).expect("bounds");
    assert!(
        mid.size.width > 40.0 && mid.size.width < 80.0,
        "painted width animates, got {}",
        mid.size.width
    );
    // The child keeps its final layout bounds: it is never scaled or moved
    // by the parent's size motion.
    let child_mid = stage.tree.visual_bounds(child_id).expect("bounds");
    assert_eq!(child_mid.origin, child_before.origin);
    assert_eq!(child_mid.size, child_before.size);

    stage.settle();
    let end = stage.tree.visual_bounds(sized_id).expect("bounds");
    assert!(
        (end.size.width - 80.0).abs() < 0.5,
        "end width {}",
        end.size.width
    );
    assert!(!stage.tree.needs_frame());
}

#[test]
fn layout_motion_spring_ignores_duration_and_settles() {
    let tall = signal(false);
    let moved = NodeRef::new();
    let mut stage = Stage::new(
        div()
            .class(tw!("flex flex-col"))
            .child(div().class(move || {
                if tall.get() {
                    tw!("h-20 w-10")
                } else {
                    tw!("h-10 w-10")
                }
            }))
            .child(
                div()
                    .class(tw!("transition-layout duration-5000 ease-spring h-10 w-10"))
                    .node_ref(moved.clone()),
            ),
    );
    let id = moved.id().expect("moving box mounted");
    let before = stage.tree.visual_bounds(id).expect("bounds").origin.y;

    tall.set(true);
    stage.frame();
    assert!(stage.tree.needs_frame(), "the spring keeps frames coming");
    // The style asks for 5 s, but the spring settles on its own, well within
    // two seconds of frames.
    for _ in 0..120 {
        stage.frame();
        if !stage.tree.needs_frame() {
            break;
        }
    }
    assert!(!stage.tree.needs_frame(), "the spring must settle");
    assert!(stage.tree.animations_idle());
    let end = stage.tree.visual_bounds(id).expect("bounds").origin.y;
    assert!(
        (end - (before + 40.0)).abs() < 0.5,
        "the spring ends at the new bounds, got {end}"
    );
}

#[test]
fn layout_motion_first_mount_and_resize_do_not_animate() {
    let moved = NodeRef::new();
    let mut stage = Stage::new(
        div()
            .class(tw!("flex h-full w-full items-center justify-center"))
            .child(
                div()
                    .class(tw!("transition-layout duration-100 h-10 w-10"))
                    .node_ref(moved.clone()),
            ),
    );
    let id = moved.id().expect("moving box mounted");
    // First mount: the box sits at its layout position with no motion.
    assert!(!stage.tree.needs_frame(), "first mount must not animate");
    assert!(stage.tree.animations_idle());
    let before = stage.tree.visual_bounds(id).expect("bounds");

    // Window resize: the centered box moves, but the resize records a fresh
    // baseline instead of animating from the old bounds.
    stage.now += Duration::from_millis(16);
    let mut services = FrameServices::new(&mut stage.layout, &mut stage.text);
    stage
        .tree
        .frame(&mut services, Size::new(400.0, 240.0), 1.0, stage.now);
    let after = stage.tree.visual_bounds(id).expect("bounds");
    assert!(
        (after.origin.x - (before.origin.x + 40.0)).abs() < 0.5,
        "resize jumps to the new center: before {}, after {}",
        before.origin.x,
        after.origin.x
    );
    assert!(!stage.tree.needs_frame(), "resize must not start motion");
    assert!(stage.tree.animations_idle());
}

/// A shared element that unmounts at the top of a column and mounts 96px
/// lower in the same frame: the `Show` children branch renders the cover at
/// the top, the fallback renders a spacer and then the cover.
fn shared_element_scene(on: Signal<bool>, cover_a: &NodeRef, cover_b: &NodeRef) -> impl View {
    let cover_a = cover_a.clone();
    let cover_b = cover_b.clone();
    div().class(tw!("flex flex-col")).child(Show::new(
        on,
        move || {
            div()
                .class(tw!("transition-layout duration-100 ease-linear h-10 w-10"))
                .layout_id("cover")
                .node_ref(cover_a.clone())
        },
        move || {
            div()
                .class(tw!("flex flex-col"))
                .child(div().class(tw!("h-24 w-10")))
                .child(
                    div()
                        .class(tw!("transition-layout duration-100 ease-linear h-10 w-10"))
                        .layout_id("cover")
                        .node_ref(cover_b.clone()),
                )
        },
    ))
}

/// Returns whether the scene paints a quad matching `predicate`, searching
/// nested layers.
fn scene_has_quad(
    scene: &rui::core::scene::Scene,
    predicate: impl Fn(&rui::core::scene::Quad) -> bool,
) -> bool {
    fn items_have(
        items: &[rui::core::scene::SceneItem],
        predicate: &impl Fn(&rui::core::scene::Quad) -> bool,
    ) -> bool {
        items.iter().any(|item| match item {
            rui::core::scene::SceneItem::Quad(quad) => predicate(quad),
            rui::core::scene::SceneItem::Layer(layer) => items_have(&layer.items, predicate),
            _ => false,
        })
    }
    scene
        .layers()
        .iter()
        .any(|layer| items_have(&layer.items, &predicate))
}

/// Finds the shared-element flight layer in the frame's scene: the layer
/// whose id carries the flight tag bit, nested in the root layer's items.
fn flight_layer(scene: &rui::core::scene::Scene) -> Option<&rui::core::scene::Layer> {
    fn find_in_items(items: &[rui::core::scene::SceneItem]) -> Option<&rui::core::scene::Layer> {
        for item in items {
            if let rui::core::scene::SceneItem::Layer(layer) = item {
                if layer.id.0 & (1_u64 << 63) != 0 {
                    return Some(layer);
                }
                if let Some(found) = find_in_items(&layer.items) {
                    return Some(found);
                }
            }
        }
        None
    }
    for layer in scene.layers() {
        if layer.id.0 & (1_u64 << 63) != 0 {
            return Some(layer);
        }
        if let Some(found) = find_in_items(&layer.items) {
            return Some(found);
        }
    }
    None
}

#[test]
fn shared_element_flies_from_the_removed_bounds_to_the_new_ones() {
    let on = signal(true);
    let cover_a = NodeRef::new();
    let cover_b = NodeRef::new();
    let mut stage = Stage::new(shared_element_scene(on, &cover_a, &cover_b));
    let id_a = cover_a.id().expect("cover mounted at the top");
    let before = stage.tree.visual_bounds(id_a).expect("bounds");
    assert_eq!(before.origin.y, 0.0);

    // Toggle: the top cover unmounts and the lower cover mounts in the same
    // frame, so the lower cover flies from the old bounds.
    on.set(false);
    let output = stage.frame();
    let id_b = cover_b.id().expect("cover mounted below");
    let start = stage.tree.visual_bounds(id_b).expect("bounds");
    assert_eq!(
        start.origin.y, before.origin.y,
        "the flight must start at the removed node's bounds"
    );
    assert!(stage.tree.needs_frame(), "the flight keeps frames coming");
    assert!(!stage.tree.animations_idle(), "the flight is an animation");
    assert!(
        flight_layer(&output.scene).is_some(),
        "the flight paints in its own layer"
    );

    // Hit testing follows the painted box: the old position hits the arriving
    // cover while the flight starts there.
    assert_eq!(stage.tree.hit_test(Point::new(5.0, 5.0)), Some(id_b));

    // Mid-flight the cover travels down (16ms into a 100ms linear move of
    // 96px: ~15.4px).
    stage.frame();
    let mid = stage.tree.visual_bounds(id_b).expect("bounds");
    let expected_mid = before.origin.y + 96.0 * 0.16;
    assert!(
        (mid.origin.y - expected_mid).abs() < 2.0,
        "mid-flight y {} should be near {expected_mid}",
        mid.origin.y
    );
    assert_ne!(
        stage.tree.hit_test(Point::new(5.0, 5.0)),
        Some(id_b),
        "the old position must not hit mid-flight"
    );

    // The flight ends at the new layout bounds and the window rests.
    stage.settle();
    let end = stage.tree.visual_bounds(id_b).expect("bounds");
    assert!(
        (end.origin.y - 96.0).abs() < 0.5,
        "the flight ends at the new bounds, got {}",
        end.origin.y
    );
    assert!(
        !stage.tree.needs_frame(),
        "the window rests after the flight"
    );
    assert!(stage.tree.animations_idle());
    let output = stage.frame();
    assert!(
        flight_layer(&output.scene).is_none(),
        "the flight layer is gone after the flight"
    );
}

#[test]
fn shared_element_retarget_mid_flight_does_not_jump() {
    let on = signal(true);
    let cover_a = NodeRef::new();
    let cover_b = NodeRef::new();
    let mut stage = Stage::new(shared_element_scene(on, &cover_a, &cover_b));
    let id_a = cover_a.id().expect("cover mounted at the top");

    on.set(false);
    stage.frame();
    stage.frame();
    let id_b = cover_b.id().expect("cover mounted below");
    let mid = stage.tree.visual_bounds(id_b).expect("bounds").origin.y;
    assert!(mid > 0.0 && mid < 96.0, "mid-flight, got {mid}");

    // Toggle back mid-flight: the lower cover unmounts at its painted
    // position and the top cover remounts, flying back from there.
    on.set(true);
    stage.frame();
    let id_a2 = cover_a.id().expect("cover remounted at the top");
    let start = stage.tree.visual_bounds(id_a2).expect("bounds").origin.y;
    assert!(
        (start - mid).abs() < 2.0,
        "the reversed flight starts at the painted position: start {start}, mid {mid}"
    );
    assert!(stage.tree.needs_frame(), "the reversed flight keeps going");

    stage.settle();
    let end = stage.tree.visual_bounds(id_a2).expect("bounds").origin.y;
    assert!(
        (end - 0.0).abs() < 0.5,
        "the flight ends at the top, got {end}"
    );
    assert!(!stage.tree.needs_frame());
    assert!(stage.tree.animations_idle());
    let _ = id_a;
}

#[test]
fn shared_element_reduced_motion_jumps_to_the_new_bounds() {
    let on = signal(true);
    let cover_a = NodeRef::new();
    let cover_b = NodeRef::new();
    let mut stage = Stage::new(shared_element_scene(on, &cover_a, &cover_b));
    stage.tree.set_reduced_motion(true);
    stage.frame();

    on.set(false);
    stage.frame();
    let id_b = cover_b.id().expect("cover mounted below");
    let after = stage.tree.visual_bounds(id_b).expect("bounds").origin.y;
    assert!(
        (after - 96.0).abs() < 0.5,
        "reduced motion jumps to the new bounds, got {after}"
    );
    assert!(!stage.tree.needs_frame(), "no flight under reduced motion");
    assert!(stage.tree.animations_idle());
}

#[test]
fn shared_element_without_transition_layout_does_not_fly() {
    let on = signal(true);
    let cover_a = NodeRef::new();
    let cover_b = NodeRef::new();
    let cover_a2 = cover_a.clone();
    let cover_b2 = cover_b.clone();
    let mut stage = Stage::new(div().class(tw!("flex flex-col")).child(Show::new(
        on,
        move || {
            div()
                .class(tw!("h-10 w-10"))
                .layout_id("cover")
                .node_ref(cover_a2.clone())
        },
        move || {
            div()
                .class(tw!("flex flex-col"))
                .child(div().class(tw!("h-24 w-10")))
                .child(
                    div()
                        .class(tw!("h-10 w-10"))
                        .layout_id("cover")
                        .node_ref(cover_b2.clone()),
                )
        },
    )));
    on.set(false);
    stage.frame();
    let id_b = cover_b.id().expect("cover mounted below");
    let after = stage.tree.visual_bounds(id_b).expect("bounds").origin.y;
    assert!(
        (after - 96.0).abs() < 0.5,
        "without transition-layout the cover jumps, got {after}"
    );
    assert!(!stage.tree.needs_frame(), "no flight without the opt-in");
    assert!(stage.tree.animations_idle());
}

#[test]
fn shared_element_flight_paints_outside_clipping_ancestors() {
    let on = signal(true);
    let cover_a = NodeRef::new();
    let cover_b = NodeRef::new();
    let cover_a2 = cover_a.clone();
    let cover_b2 = cover_b.clone();
    // The column clips at 80px; the cover flies from y=0 to y=96, so
    // mid-flight and at the end it paints below the clip bottom.
    let mut stage = Stage::new(div().class(tw!("h-20 overflow-hidden")).child(
        div().class(tw!("flex flex-col")).child(Show::new(
            on,
            move || {
                div()
                    .class(tw!("transition-layout duration-100 ease-linear h-10 w-10"))
                    .layout_id("cover")
                    .node_ref(cover_a2.clone())
            },
            move || {
                div()
                    .class(tw!("flex flex-col"))
                    .child(div().class(tw!("h-24 w-10")))
                    .child(
                        div()
                            .class(tw!("transition-layout duration-100 ease-linear h-10 w-10"))
                            .layout_id("cover")
                            .node_ref(cover_b2.clone()),
                    )
            },
        )),
    ));
    on.set(false);
    let output = stage.frame();
    let id_b = cover_b.id().expect("cover mounted below");

    // The flight paints in its own layer without the ancestor's clip: the
    // layer carries no clips, and the painted box already sits below the
    // 80px clip bottom at the end of the flight.
    let layer = flight_layer(&output.scene).expect("flight layer");
    assert!(
        layer.clips.is_empty(),
        "the flight layer must not inherit ancestor clips"
    );
    stage.settle();
    let end = stage.tree.visual_bounds(id_b).expect("bounds");
    assert!(
        end.origin.y >= 80.0,
        "the cover paints below the clip bottom, got {}",
        end.origin.y
    );
    // Hit testing still respects the clipping ancestor: below 80px the cover
    // cannot be clicked even though it paints there.
    assert_ne!(
        stage.tree.hit_test(Point::new(5.0, 90.0)),
        Some(id_b),
        "the clipping ancestor still limits hit testing"
    );
}

/// A column of keyed rows whose top element declares an exit animation.
/// `cleanups` counts owner disposals via `on_cleanup`.
fn exit_list(
    items: Signal<Vec<u32>>,
    cleanups: Rc<Cell<u32>>,
    first_row: &NodeRef,
    second_row: &NodeRef,
    with_exit: bool,
) -> impl View {
    let first_row = first_row.clone();
    let second_row = second_row.clone();
    div().class(tw!("flex flex-col")).child(For::new(
        items,
        |item| *item,
        move |item| {
            let cleanups = Rc::clone(&cleanups);
            on_cleanup(move || cleanups.set(cleanups.get() + 1));
            let class = if with_exit {
                tw!("transition-opacity duration-100 exit:opacity-0 h-10 w-10")
            } else {
                tw!("h-10 w-10")
            };
            let row = div().class(class);
            let row = match item {
                1 => row.class(tw!("bg-red-500")),
                2 => row.class(tw!("bg-green-500")),
                _ => row.class(tw!("bg-blue-500")),
            };
            match item {
                1 => row.node_ref(first_row.clone()),
                2 => row.node_ref(second_row.clone()),
                _ => row,
            }
        },
    ))
}

#[test]
fn exit_animation_keeps_the_removed_row_painted_until_its_exit_ends() {
    let items = signal(vec![1_u32, 2, 3]);
    let cleanups = Rc::new(Cell::new(0_u32));
    let row1 = NodeRef::new();
    let row2 = NodeRef::new();
    let mut stage = Stage::new(exit_list(items, Rc::clone(&cleanups), &row1, &row2, true));
    let id1 = row1.id().expect("row 1 mounted");
    let id2 = row2.id().expect("row 2 mounted");
    let row1_before = stage.tree.visual_bounds(id1).expect("bounds");
    let row2_before = stage.tree.visual_bounds(id2).expect("bounds");

    // Remove row 1: it leaves the layout at once but keeps painting.
    items.set(vec![2, 3]);
    let output = stage.frame();
    assert!(
        stage.tree.node(id1).is_some(),
        "the exiting row stays mounted"
    );
    // The exiting row still paints: its red background quad is in the scene
    // (behind the sibling that moved into its slot).
    let is_red = |quad: &rui::core::scene::Quad| {
        let rui::core::scene::Brush::Solid(color) = quad.fill else {
            return false;
        };
        color.r > 0.5 && color.g < 0.5 && color.b < 0.5
    };
    assert!(
        scene_has_quad(&output.scene, is_red),
        "the exiting row still paints its background"
    );
    let exiting = stage.tree.visual_bounds(id1).expect("bounds");
    assert_eq!(
        exiting.origin.y, row1_before.origin.y,
        "the exiting row keeps its frozen position"
    );
    let row2_after = stage.tree.visual_bounds(id2).expect("bounds");
    assert!(
        row2_after.origin.y < row2_before.origin.y,
        "the sibling closed the gap in layout"
    );
    // Hit testing skips the exiting row and hits the sibling that moved up.
    assert_eq!(stage.tree.hit_test(Point::new(5.0, 5.0)), Some(id2));
    // The exit animation keeps frames coming; the owner is not disposed yet.
    assert!(stage.tree.needs_frame(), "the exit keeps frames coming");
    assert!(!stage.tree.animations_idle(), "the exit is an animation");
    assert_eq!(
        cleanups.get(),
        0,
        "the owner is disposed when the exit ends"
    );

    // Mid-exit the row is still mounted.
    stage.frame();
    assert!(stage.tree.node(id1).is_some(), "mid-exit the row remains");

    // After the exit ends the row is removed and the owner disposed once.
    stage.settle();
    assert!(
        stage.tree.node(id1).is_none(),
        "the row is removed when the exit ends"
    );
    let output = stage.frame();
    assert!(
        !scene_has_quad(&output.scene, is_red),
        "the removed row no longer paints"
    );
    assert_eq!(cleanups.get(), 1, "the owner is disposed exactly once");
    assert!(!stage.tree.needs_frame(), "the window rests after the exit");
    assert!(stage.tree.animations_idle());
}

#[test]
fn exit_animation_revive_keeps_the_node_id() {
    let items = signal(vec![1_u32, 2, 3]);
    let cleanups = Rc::new(Cell::new(0_u32));
    let row1 = NodeRef::new();
    let row2 = NodeRef::new();
    let mut stage = Stage::new(exit_list(items, Rc::clone(&cleanups), &row1, &row2, true));
    let id1 = row1.id().expect("row 1 mounted");

    items.set(vec![2, 3]);
    stage.frame();
    stage.frame();
    assert!(stage.tree.node(id1).is_some(), "mid-exit the row remains");

    // Re-add the key mid-exit: the same node revives.
    items.set(vec![1, 2, 3]);
    stage.frame();
    assert!(
        stage.tree.node(id1).is_some(),
        "the revived row keeps its node id"
    );
    assert_eq!(
        row1.id(),
        Some(id1),
        "the node ref still points at the revived row"
    );
    assert_eq!(
        stage.tree.hit_test(Point::new(5.0, 5.0)),
        Some(id1),
        "the revived row is hit-testable again"
    );
    stage.settle();
    assert!(
        stage.tree.node(id1).is_some(),
        "the revived row stays mounted"
    );
    assert_eq!(cleanups.get(), 0, "a revive disposes nothing");
    assert!(!stage.tree.needs_frame());
    assert!(stage.tree.animations_idle());
}

#[test]
fn exit_animation_reduced_motion_removes_immediately() {
    let items = signal(vec![1_u32, 2, 3]);
    let cleanups = Rc::new(Cell::new(0_u32));
    let row1 = NodeRef::new();
    let row2 = NodeRef::new();
    let mut stage = Stage::new(exit_list(items, Rc::clone(&cleanups), &row1, &row2, true));
    let id1 = row1.id().expect("row 1 mounted");
    stage.tree.set_reduced_motion(true);
    stage.frame();

    items.set(vec![2, 3]);
    stage.frame();
    assert!(
        stage.tree.node(id1).is_none(),
        "reduced motion removes the row in the same frame"
    );
    assert_eq!(cleanups.get(), 1, "the owner is disposed at once");
    assert!(!stage.tree.needs_frame());
    assert!(stage.tree.animations_idle());
}

#[test]
fn removal_without_exit_class_removes_immediately() {
    let items = signal(vec![1_u32, 2, 3]);
    let cleanups = Rc::new(Cell::new(0_u32));
    let row1 = NodeRef::new();
    let row2 = NodeRef::new();
    let mut stage = Stage::new(exit_list(items, Rc::clone(&cleanups), &row1, &row2, false));
    let id1 = row1.id().expect("row 1 mounted");

    items.set(vec![2, 3]);
    stage.frame();
    assert!(
        stage.tree.node(id1).is_none(),
        "without an exit: class the row is removed at once"
    );
    assert_eq!(cleanups.get(), 1);
    assert!(!stage.tree.needs_frame());
}

#[test]
fn show_exit_animation_keeps_the_branch_until_its_exit_ends() {
    let on = signal(true);
    let cleanups = Rc::new(Cell::new(0_u32));
    let branch = NodeRef::new();
    let branch_ref = branch.clone();
    let cleanups_clone = Rc::clone(&cleanups);
    let mut stage = Stage::new(div().class(tw!("flex flex-col")).child(Show::new(
        on,
        move || {
            let cleanups = Rc::clone(&cleanups_clone);
            on_cleanup(move || cleanups.set(cleanups.get() + 1));
            div()
                .class(tw!(
                    "transition-opacity duration-100 exit:opacity-0 h-10 w-10"
                ))
                .node_ref(branch_ref.clone())
        },
        || div().class(tw!("h-10 w-10")),
    )));
    let id = branch.id().expect("branch mounted");

    on.set(false);
    stage.frame();
    assert!(
        stage.tree.node(id).is_some(),
        "the exiting branch stays mounted"
    );
    assert!(stage.tree.needs_frame(), "the exit keeps frames coming");
    assert_eq!(cleanups.get(), 0);

    stage.settle();
    assert!(
        stage.tree.node(id).is_none(),
        "the branch is removed when the exit ends"
    );
    assert_eq!(cleanups.get(), 1, "the owner is disposed exactly once");
    assert!(!stage.tree.needs_frame());
    assert!(stage.tree.animations_idle());
}
