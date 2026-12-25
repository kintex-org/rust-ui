//! Layout motion: opt-in transitions of a node's bounds, driven by the real
//! Taffy layout and an explicit clock.

use std::time::{Duration, Instant};

use rui::core::view::For;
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
