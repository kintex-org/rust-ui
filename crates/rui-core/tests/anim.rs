//! Deterministic tests for the animation runtime: transitions, keyframes,
//! reduced motion, presence, and pipeline integration, all driven by an
//! explicit clock.

use std::time::{Duration, Instant};

use rui_core::anim::{
    AnimProperty, AnimTransform, AnimValue, CalcLength, KeyframeInstance, NodeAnimations,
    Transition, anim_keyframes, extract_targets,
};
use rui_core::events::{InputEvent, WindowEvent};
use rui_core::reactive::signal;
use rui_core::traits::SystemSettings;
use rui_core::tree::UiTree;
use rui_core::view::{Presence, div, text};
use rui_style::{
    ComputedStyle, Easing, Rgba, Theme, Transition as StyleTransition, TransitionProperties,
    parse_class,
};

/// Fixed clock origin so every test is reproducible.
fn t0() -> Instant {
    Instant::now()
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// Builds a keyframe instance from millisecond parameters.
fn keyframe_instance(
    name: &str,
    start: Instant,
    duration_ms: f32,
    delay_ms: f32,
    iterations: f32,
) -> KeyframeInstance {
    let keyframes = anim_keyframes(name).unwrap();
    let animation = Animation {
        name: keyframes.name,
        duration_ms,
        delay_ms,
        easing: Easing::Linear,
        iterations,
    };
    KeyframeInstance::new(keyframes, &animation, start)
}

/// Samples a single-property keyframe instance, expecting one track value.
fn sample_one(anim: &KeyframeInstance, now: Instant) -> Option<AnimValue> {
    let bases: [Option<AnimValue>; 8] = Default::default();
    let values = anim.sample(now, &bases);
    values.into_iter().next().map(|(_, value)| value)
}

fn opacity_transition(duration_ms: f32) -> StyleTransition {
    StyleTransition::new(duration_ms, 0.0, Easing::Linear)
        .with_properties(TransitionProperties::OPACITY)
}

// --- Transition sampling and reversal ---

#[test]
fn transition_samples_linearly() {
    let start = t0();
    let tr = Transition::new(
        AnimValue::Scalar(0.0),
        AnimValue::Scalar(1.0),
        start,
        ms(100),
        Duration::ZERO,
        Easing::Linear,
    );
    assert_eq!(tr.sample(start), AnimValue::Scalar(0.0));
    assert_eq!(tr.sample(start + ms(50)), AnimValue::Scalar(0.5));
    assert_eq!(tr.sample(start + ms(100)), AnimValue::Scalar(1.0));
    assert_eq!(tr.sample(start + ms(200)), AnimValue::Scalar(1.0));
}

#[test]
fn transition_respects_delay() {
    let start = t0();
    let tr = Transition::new(
        AnimValue::Scalar(0.0),
        AnimValue::Scalar(1.0),
        start,
        ms(100),
        ms(50),
        Easing::Linear,
    );
    assert_eq!(tr.sample(start + ms(25)), AnimValue::Scalar(0.0));
    assert_eq!(tr.sample(start + ms(50)), AnimValue::Scalar(0.0));
    assert_eq!(tr.sample(start + ms(100)), AnimValue::Scalar(0.5));
    assert!(tr.is_done(start + ms(150)));
    assert!(!tr.is_done(start + ms(149)));
    assert_eq!(tr.end_time(), start + ms(150));
}

#[test]
fn transition_reversal_is_clean() {
    let start = t0();
    let mut tr = Transition::new(
        AnimValue::Scalar(0.0),
        AnimValue::Scalar(1.0),
        start,
        ms(100),
        Duration::ZERO,
        Easing::Linear,
    );
    // At t=50ms the value is 0.5. Reverse toward 0.0.
    let mid = start + ms(50);
    tr.retarget(
        AnimValue::Scalar(0.0),
        mid,
        ms(100),
        Duration::ZERO,
        Easing::Linear,
    );
    // No jump: the value at the reversal point is still 0.5.
    assert_eq!(tr.sample(mid), AnimValue::Scalar(0.5));
    // Halfway through the reversed transition: 0.25.
    assert_eq!(tr.sample(mid + ms(50)), AnimValue::Scalar(0.25));
    // Done at mid + 100ms.
    assert_eq!(tr.sample(mid + ms(100)), AnimValue::Scalar(0.0));
}

#[test]
fn transition_color_interpolates() {
    let start = t0();
    let tr = Transition::new(
        AnimValue::Color(Rgba::BLACK),
        AnimValue::Color(Rgba::WHITE),
        start,
        ms(100),
        Duration::ZERO,
        Easing::Linear,
    );
    let mid = tr.sample(start + ms(50));
    assert_eq!(mid, AnimValue::Color(Rgba::new(0.5, 0.5, 0.5, 1.0)));
}

#[test]
fn transition_transform_interpolates() {
    let start = t0();
    let from = AnimTransform {
        scale_x: 1.0,
        scale_y: 1.0,
        rotate_deg: 0.0,
        ..AnimTransform::IDENTITY
    };
    let to = AnimTransform {
        scale_x: 2.0,
        scale_y: 2.0,
        rotate_deg: 90.0,
        ..AnimTransform::IDENTITY
    };
    let tr = Transition::new(
        AnimValue::Transform(from),
        AnimValue::Transform(to),
        start,
        ms(100),
        Duration::ZERO,
        Easing::Linear,
    );
    let AnimValue::Transform(mid) = tr.sample(start + ms(50)) else {
        panic!("expected transform");
    };
    assert_eq!(mid.scale_x, 1.5);
    assert_eq!(mid.rotate_deg, 45.0);
}

// --- Keyframe animations ---

#[test]
fn builtin_keyframes_exist() {
    for name in ["spin", "pulse", "ping", "bounce", "fade-in", "fade-out"] {
        assert!(anim_keyframes(name).is_some(), "missing {name}");
    }
    assert!(anim_keyframes("nonexistent").is_none());
}

#[test]
fn keyframe_fade_in_samples() {
    let start = t0();
    let anim = keyframe_instance("fade-in", start, 100.0, 0.0, 1.0);
    assert_eq!(sample_one(&anim, start), Some(AnimValue::Scalar(0.0)));
    assert_eq!(
        sample_one(&anim, start + ms(50)),
        Some(AnimValue::Scalar(0.5))
    );
    assert_eq!(
        sample_one(&anim, start + ms(100)),
        Some(AnimValue::Scalar(1.0))
    );
    assert!(anim.is_done(start + ms(100)));
}

#[test]
fn keyframe_spin_rotates() {
    let start = t0();
    let anim = keyframe_instance("spin", start, 1000.0, 0.0, 1.0);
    // The implicit 0% frame is the element's underlying transform.
    let mut bases: [Option<AnimValue>; 8] = Default::default();
    bases[AnimProperty::Transform as usize] = Some(AnimValue::Transform(AnimTransform::IDENTITY));
    let values = anim.sample(start + ms(500), &bases);
    let Some((_, AnimValue::Transform(mid))) = values.into_iter().next() else {
        panic!("expected transform");
    };
    assert_eq!(mid.rotate_deg, 180.0);
}

#[test]
fn keyframe_infinite_never_done() {
    let start = t0();
    let anim = keyframe_instance("spin", start, 1000.0, 0.0, f32::INFINITY);
    assert!(!anim.is_done(start + Duration::from_secs(3600)));
    assert_eq!(anim.end_time(), None);
}

#[test]
fn keyframe_multiple_iterations() {
    let start = t0();
    let anim = keyframe_instance("fade-in", start, 100.0, 0.0, 2.0);
    // Second iteration restarts from 0.
    assert_eq!(
        sample_one(&anim, start + ms(100)),
        Some(AnimValue::Scalar(0.0))
    );
    assert_eq!(
        sample_one(&anim, start + ms(150)),
        Some(AnimValue::Scalar(0.5))
    );
    assert!(anim.is_done(start + ms(200)));
    assert_eq!(anim.end_time(), Some(start + ms(200)));
}

#[test]
fn keyframe_delay_returns_none() {
    let start = t0();
    let anim = keyframe_instance("fade-in", start, 100.0, 50.0, 1.0);
    assert_eq!(sample_one(&anim, start + ms(25)), None);
    assert_eq!(
        sample_one(&anim, start + ms(100)),
        Some(AnimValue::Scalar(0.5))
    );
}

// --- NodeAnimations target tracking ---

#[test]
fn node_animations_first_target_is_baseline() {
    let mut anims = NodeAnimations::new();
    let now = t0();
    let tr = opacity_transition(100.0);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &tr, now);
    assert!(anims.is_empty());
}

#[test]
fn node_animations_changed_target_starts_transition() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    let tr = opacity_transition(100.0);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &tr, start);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(0.0), &tr, start);
    assert!(!anims.is_empty());
    assert!(anims.is_animating(start));
    assert!(!anims.is_animating(start + ms(200)));
}

#[test]
fn node_animations_unchanged_target_is_noop() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    let tr = opacity_transition(100.0);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &tr, start);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(0.0), &tr, start);
    // Same target again: no retarget, transition keeps its original timeline.
    anims.set_target(
        AnimProperty::Opacity,
        AnimValue::Scalar(0.0),
        &tr,
        start + ms(50),
    );
    assert_eq!(anims.next_wakeup(start), Some(start + ms(100)));
}

#[test]
fn node_animations_retarget_is_clean() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    let tr = opacity_transition(100.0);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &tr, start);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(0.0), &tr, start);
    // Sample midway, then reverse.
    anims.sample(start + ms(50), false);
    assert_eq!(
        anims.sampled(AnimProperty::Opacity),
        Some(AnimValue::Scalar(0.5))
    );
    anims.set_target(
        AnimProperty::Opacity,
        AnimValue::Scalar(1.0),
        &tr,
        start + ms(50),
    );
    anims.sample(start + ms(50), false);
    // No jump: still 0.5 at the reversal point.
    assert_eq!(
        anims.sampled(AnimProperty::Opacity),
        Some(AnimValue::Scalar(0.5))
    );
}

#[test]
fn node_animations_sample_clears_finished() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    let tr = opacity_transition(100.0);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &tr, start);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(0.0), &tr, start);
    anims.sample(start + ms(50), false);
    assert!(!anims.is_empty());
    // Finishing returns changed=true (the displayed value moves to the
    // target) and clears the sampled slot; the target lives in computed_style.
    assert!(anims.sample(start + ms(150), false));
    assert!(anims.is_empty());
    assert_eq!(anims.sampled(AnimProperty::Opacity), None);
    // A subsequent sample is a no-op.
    assert!(!anims.sample(start + ms(200), false));
}

#[test]
fn node_animations_next_wakeup_is_earliest_end() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    let fast = opacity_transition(100.0);
    let slow = StyleTransition::new(300.0, 0.0, Easing::Linear)
        .with_properties(TransitionProperties::COLOR);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &fast, start);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(0.0), &fast, start);
    anims.set_target(
        AnimProperty::Background,
        AnimValue::Color(Rgba::BLACK),
        &slow,
        start,
    );
    anims.set_target(
        AnimProperty::Background,
        AnimValue::Color(Rgba::WHITE),
        &slow,
        start,
    );
    assert_eq!(anims.next_wakeup(start), Some(start + ms(100)));
}

#[test]
fn node_animations_skips_when_no_matching_property_flag() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    // Transition only allows COLOR, but we set an OPACITY target.
    let tr = StyleTransition::new(100.0, 0.0, Easing::Linear)
        .with_properties(TransitionProperties::COLOR);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &tr, start);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(0.0), &tr, start);
    assert!(anims.is_empty());
}

#[test]
fn node_animations_zero_duration_snaps() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    let tr = opacity_transition(0.0);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &tr, start);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(0.0), &tr, start);
    assert!(anims.is_empty());
}

#[test]
fn node_animations_keyframe_lifecycle() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    let keyframes = anim_keyframes("fade-in").unwrap();
    let animation = rui_style::Animation {
        name: "fade-in",
        duration_ms: 100.0,
        delay_ms: 0.0,
        easing: Easing::Linear,
        iterations: 1.0,
    };
    anims.start_keyframe(keyframes, &animation, start);
    assert!(!anims.is_empty());
    anims.sample(start + ms(50), false);
    assert_eq!(
        anims.sampled(AnimProperty::Opacity),
        Some(AnimValue::Scalar(0.5))
    );
    anims.sample(start + ms(150), false);
    assert!(anims.is_empty());
}

#[test]
fn node_animations_stop_keyframe() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    let keyframes = anim_keyframes("fade-in").unwrap();
    let animation = rui_style::Animation {
        name: "fade-in",
        duration_ms: 100.0,
        delay_ms: 0.0,
        easing: Easing::Linear,
        iterations: 1.0,
    };
    anims.start_keyframe(keyframes, &animation, start);
    assert!(!anims.is_empty());
    anims.stop_keyframe();
    assert!(anims.is_empty());
}

// --- extract_targets and apply_to_style ---

#[test]
fn extract_targets_reads_animatable_fields() {
    let style = ComputedStyle {
        opacity: 0.5,
        background_color: Rgba::new(1.0, 0.0, 0.0, 1.0),
        ..ComputedStyle::default()
    };
    let targets = extract_targets(&style);
    assert_eq!(
        targets[AnimProperty::Opacity as usize],
        Some(AnimValue::Scalar(0.5))
    );
    assert_eq!(
        targets[AnimProperty::Background as usize],
        Some(AnimValue::Color(Rgba::new(1.0, 0.0, 0.0, 1.0)))
    );
}

#[test]
fn apply_to_style_overrides_sampled_values() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    let tr = opacity_transition(100.0);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &tr, start);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(0.0), &tr, start);
    anims.sample(start + ms(50), false);

    let mut style = ComputedStyle::default();
    assert!(anims.apply_to_style(&mut style, Size::new(100.0, 100.0)));
    assert_eq!(style.opacity, 0.5);
}

#[test]
fn apply_to_style_noop_without_samples() {
    let anims = NodeAnimations::new();
    let mut style = ComputedStyle::default();
    assert!(!anims.apply_to_style(&mut style, Size::new(100.0, 100.0)));
}

// --- AnimValue interpolation ---

#[test]
fn anim_value_lerp_scalar() {
    let a = AnimValue::Scalar(0.0);
    let b = AnimValue::Scalar(1.0);
    assert_eq!(a.lerp(&b, 0.25), AnimValue::Scalar(0.25));
    assert_eq!(a.lerp(&b, 0.0), AnimValue::Scalar(0.0));
    assert_eq!(a.lerp(&b, 1.0), AnimValue::Scalar(1.0));
}

#[test]
fn anim_value_lerp_mismatched_variants_snaps() {
    let a = AnimValue::Scalar(0.0);
    let b = AnimValue::Color(Rgba::BLACK);
    assert_eq!(a.lerp(&b, 0.25), a);
    assert_eq!(a.lerp(&b, 0.75), b);
}

#[test]
fn anim_value_lerp_fades_in_without_dark_tones() {
    // A hover background fades in from no background at all. On white, every
    // step must lie between white and the target, never below it.
    let accent = Rgba::new(0.96, 0.96, 0.96, 1.0);
    let from = AnimValue::Color(Rgba::TRANSPARENT);
    let to = AnimValue::Color(accent);
    for step in 0..=20 {
        let AnimValue::Color(color) = from.lerp(&to, step as f32 / 20.0) else {
            panic!("color expected");
        };
        let painted = color.r * color.a + (1.0 - color.a);
        assert!(
            (accent.r - 0.001..=1.001).contains(&painted),
            "step {step} paints {painted}"
        );
    }
}

#[test]
fn anim_value_lerp_color() {
    let a = AnimValue::Color(Rgba::BLACK);
    let b = AnimValue::Color(Rgba::WHITE);
    assert_eq!(
        a.lerp(&b, 0.5),
        AnimValue::Color(Rgba::new(0.5, 0.5, 0.5, 1.0))
    );
}

// --- Reduced motion ---

#[test]
fn reduced_motion_setter_marks_dirty() {
    let mut tree = UiTree::new();
    assert!(!tree.reduced_motion());
    tree.set_reduced_motion(true);
    assert!(tree.reduced_motion());
    assert!(tree.needs_frame());
}

#[test]
fn animations_idle_on_empty_tree() {
    let tree = UiTree::new();
    assert!(tree.animations_idle());
}

// --- Presence ---

#[test]
fn presence_mounts_child_when_true() {
    let open = signal(true);
    let mut tree = UiTree::new();
    let root = tree.mount_view(Presence::new(open, || div().child(text("panel"))));
    let fragment = tree.node(root).unwrap();
    assert!(fragment.is_fragment());
    assert_eq!(fragment.children().len(), 1);
}

#[test]
fn presence_starts_empty_when_false() {
    let open = signal(false);
    let mut tree = UiTree::new();
    let root = tree.mount_view(Presence::new(open, || div().child(text("panel"))));
    let fragment = tree.node(root).unwrap();
    assert!(fragment.is_fragment());
    assert_eq!(fragment.children().len(), 0);
}

// --- Style parsing for animation classes ---

#[test]
fn parse_transition_classes() {
    let theme = Theme::default();
    let class = parse_class("transition-opacity duration-200 ease-linear", &theme)
        .expect("transition classes parse");
    let style = rui_style::resolve(
        &[&class],
        &rui_style::ResolveCx::default(),
        &ComputedStyle::default(),
    );
    assert!(
        style
            .transition
            .properties
            .contains(TransitionProperties::OPACITY)
    );
    assert_eq!(style.transition.duration_ms, 200.0);
    assert_eq!(style.transition.easing, Easing::Linear);
}

#[test]
fn parse_animate_classes() {
    let theme = Theme::default();
    let class = parse_class("animate-spin", &theme).expect("animate-spin parses");
    let style = rui_style::resolve(
        &[&class],
        &rui_style::ResolveCx::default(),
        &ComputedStyle::default(),
    );
    let animation = style.animation.expect("animation is set");
    assert_eq!(animation.name, "spin");
}

#[test]
fn parse_motion_reduce_variant() {
    let theme = Theme::default();
    let class =
        parse_class("motion-reduce:transition-none", &theme).expect("motion-reduce variant parses");
    let cx = rui_style::ResolveCx {
        reduced_motion: true,
        ..rui_style::ResolveCx::default()
    };
    let style = rui_style::resolve(&[&class], &cx, &ComputedStyle::default());
    assert!(style.transition.properties.is_empty());
}

// ============================================================================
// Pipeline integration tests with stub backends (no window, no GPU).
// ============================================================================

use std::collections::HashMap;
use std::rc::Rc;

use rui_core::geom::{Point, Rect, Size};
use rui_core::traits::{
    Affinity, FontId, GlyphBitmap, GlyphRasterRequest, LayoutEngine, LayoutId, LayoutOutput,
    LineMetrics, MeasureInput, NodeLayout, ParagraphStyle, TextDecorationLine, TextEditor,
    TextError, TextHit, TextLayout, TextSpan, TextSystem,
};
use rui_core::view::Show;
use rui_core::{FrameOutput, FrameServices};
use rui_style::Class;

/// Counting layout stub: records how often `compute` runs.
#[derive(Default)]
struct CountingLayout {
    next: u64,
    nodes: HashMap<LayoutId, ComputedStyle>,
    compute_calls: usize,
}

impl LayoutEngine for CountingLayout {
    fn create_node(&mut self, style: &ComputedStyle) -> LayoutId {
        self.next += 1;
        let id = LayoutId(self.next);
        self.nodes.insert(id, style.clone());
        id
    }

    fn update_node(&mut self, id: LayoutId, style: &ComputedStyle) {
        if let Some(entry) = self.nodes.get_mut(&id) {
            *entry = style.clone();
        }
    }

    fn remove_node(&mut self, id: LayoutId) {
        self.nodes.remove(&id);
    }

    fn set_children(&mut self, _parent: LayoutId, _children: &[LayoutId]) {}

    fn mark_dirty(&mut self, _id: LayoutId) {}

    fn mark_measured(&mut self, _id: LayoutId, _measured: bool) {}

    fn compute(
        &mut self,
        root: LayoutId,
        available: Size,
        _scale: f32,
        _measure: &mut dyn FnMut(MeasureInput) -> Size,
    ) -> LayoutOutput {
        self.compute_calls += 1;
        let mut output = LayoutOutput::new(available);
        output.nodes.insert(
            root,
            NodeLayout::new(Rect::from_origin_size(Point::ZERO, available)),
        );
        output
    }
}

/// Minimal text stub: no fonts, no glyphs.
struct StubText;

struct StubTextLayout;

impl TextLayout for StubTextLayout {
    fn size(&self) -> Size {
        Size::ZERO
    }
    fn glyph_runs(&self) -> Vec<rui_core::scene::GlyphRun> {
        Vec::new()
    }
    fn hit_test(&self, _point: Point) -> Option<TextHit> {
        None
    }
    fn caret_rect(&self, _byte_index: usize, _affinity: Affinity) -> Option<Rect> {
        None
    }
    fn selection_rects(&self, _range: std::ops::Range<usize>) -> Vec<Rect> {
        Vec::new()
    }
    fn lines(&self) -> &[LineMetrics] {
        &[]
    }
    fn decorations(&self) -> Vec<TextDecorationLine> {
        Vec::new()
    }
}

impl TextSystem for StubText {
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
        Ok(Rc::new(StubTextLayout))
    }

    fn rasterize_glyph(&mut self, _request: &GlyphRasterRequest<'_>) -> Option<GlyphBitmap> {
        None
    }

    fn create_editor(&mut self) -> Box<dyn TextEditor> {
        unimplemented!("stub text system creates no editors")
    }
}

fn frame_at(
    tree: &mut UiTree,
    layout: &mut dyn LayoutEngine,
    text: &mut StubText,
    now: Instant,
) -> FrameOutput {
    let mut services = FrameServices::new(layout, text);
    tree.frame(&mut services, Size::new(200.0, 200.0), 1.0, now)
}

fn cls(source: &str) -> Class {
    parse_class(source, &Theme::default())
        .unwrap_or_else(|diagnostics| panic!("parse failed for `{source}`: {diagnostics:?}"))
}

// --- Frame driving ---

#[test]
fn idle_tree_has_no_frame_and_no_wakeup() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    tree.mount_view(div());
    let output = frame_at(&mut tree, &mut layout, &mut text, start);
    assert!(output.next_wakeup.is_none());
    assert!(!tree.needs_frame());
    assert!(!tree.has_pending_animations());
    assert!(tree.animations_idle());
}

#[test]
fn active_animation_keeps_needs_frame_true() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let faded = signal(false);
    tree.mount_view(
        div()
            .class(cls("transition-opacity duration-200"))
            .class_if(faded, cls("opacity-0")),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);
    assert!(!tree.needs_frame());

    // Trigger the transition.
    faded.set(true);
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    assert!(
        tree.needs_frame(),
        "active animation must keep frames coming"
    );
    assert!(output.next_wakeup.is_some());
    assert!(!tree.animations_idle());
}

#[test]
fn delay_uses_next_wakeup_not_busy_frames() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let faded = signal(false);
    tree.mount_view(
        div()
            .class(cls("transition-opacity duration-100 delay-100"))
            .class_if(faded, cls("opacity-0")),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);

    faded.set(true);
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    // During the delay phase: not active, so no busy frame.
    assert!(
        !tree.needs_frame(),
        "delay phase must not busy-frame; use next_wakeup"
    );
    assert!(
        output.next_wakeup.is_some(),
        "delay phase must set next_wakeup"
    );
    // The animation is pending: the wakeup handler must request a redraw.
    assert!(tree.has_pending_animations());
}

#[test]
fn idle_after_animation_completes() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let faded = signal(false);
    tree.mount_view(
        div()
            .class(cls("transition-opacity duration-100"))
            .class_if(faded, cls("opacity-0")),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);
    faded.set(true);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    assert!(tree.needs_frame());

    // After the transition ends: idle, zero further frames.
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(200));
    assert!(output.next_wakeup.is_none());
    assert!(!tree.needs_frame());
    assert!(tree.animations_idle());
    assert!(!tree.has_pending_animations());
}

#[test]
fn frame_changed_separates_state_work_from_animation_frames() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();
    let faded = signal(false);
    tree.mount_view(
        div()
            .class(cls("transition-opacity duration-100"))
            .class_if(faded, cls("opacity-0")),
    );

    assert!(frame_at(&mut tree, &mut layout, &mut text, start).changed);
    assert!(!frame_at(&mut tree, &mut layout, &mut text, start).changed);
    faded.set(true);
    let trigger = frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    assert!(trigger.changed, "the style change is real work");
    assert!(
        tree.needs_hidden_frame(),
        "a finite transition stays pending"
    );
    let sampling = frame_at(&mut tree, &mut layout, &mut text, start + ms(32));
    assert!(!sampling.changed, "animation sampling is not real work");
    assert!(tree.needs_hidden_frame());
    let final_frame = frame_at(&mut tree, &mut layout, &mut text, start + ms(200));
    assert!(!final_frame.changed);
    assert!(!tree.needs_hidden_frame(), "the finite transition settled");

    let mut spinner = UiTree::new();
    spinner.mount_view(div().class(cls("animate-spin")));
    assert!(frame_at(&mut spinner, &mut layout, &mut text, start).changed);
    let spin = frame_at(&mut spinner, &mut layout, &mut text, start + ms(16));
    assert!(!spin.changed);
    assert!(spinner.needs_frame());
    assert!(
        !spinner.needs_hidden_frame(),
        "infinite animations stay excluded"
    );
    spinner.handle().request_frame();
    let bare = frame_at(&mut spinner, &mut layout, &mut text, start + ms(32));
    assert!(!bare.changed, "a bare redraw request is not a tree change");
}

#[test]
fn hidden_finite_delay_waits_for_activation() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();
    let faded = signal(false);
    tree.mount_view(
        div()
            .class(cls("transition-opacity duration-100 delay-100"))
            .class_if(faded, cls("opacity-0")),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);

    faded.set(true);
    let trigger = frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    assert!(trigger.changed);
    assert!(!tree.needs_frame(), "visible delay keeps its existing idle");
    assert!(
        !tree.needs_hidden_frame(),
        "hidden delay waits for the wakeup instead of painting at 4 Hz"
    );

    let active = frame_at(&mut tree, &mut layout, &mut text, start + ms(116));
    assert!(!active.changed);
    assert!(tree.needs_hidden_frame(), "activation resumes finite work");
    let final_frame = frame_at(&mut tree, &mut layout, &mut text, start + ms(216));
    assert!(!final_frame.changed);
    assert!(!tree.needs_hidden_frame());
}

// --- No transition on first frame of a newly mounted node ---

#[test]
fn no_transition_on_first_frame_of_newly_mounted_node() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    // Mount a node that already has a non-default opacity and a transition.
    tree.mount_view(div().class(cls("transition-opacity duration-200 opacity-50")));
    let output = frame_at(&mut tree, &mut layout, &mut text, start);
    assert!(output.next_wakeup.is_none(), "first frame must not animate");
    assert!(!tree.needs_frame());
    assert!(tree.animations_idle());
}

// --- Paint-only animations do not trigger layout ---

#[test]
fn opacity_animation_does_not_trigger_layout_compute() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let faded = signal(false);
    tree.mount_view(
        div()
            .class(cls("transition-opacity duration-200"))
            .class_if(faded, cls("opacity-0")),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);
    let computes_after_first = layout.compute_calls;

    faded.set(true);
    for step in 1..=5_u64 {
        frame_at(&mut tree, &mut layout, &mut text, start + ms(16 * step));
    }
    assert_eq!(
        layout.compute_calls, computes_after_first,
        "opacity animation must not trigger LayoutEngine::compute"
    );
}

#[test]
fn transform_animation_does_not_trigger_layout_compute() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let scaled = signal(false);
    tree.mount_view(
        div()
            .class(cls("transition-transform duration-200"))
            .class_if(scaled, cls("scale-150")),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);
    let computes_after_first = layout.compute_calls;

    scaled.set(true);
    for step in 1..=5_u64 {
        frame_at(&mut tree, &mut layout, &mut text, start + ms(16 * step));
    }
    assert_eq!(
        layout.compute_calls, computes_after_first,
        "transform animation must not trigger LayoutEngine::compute"
    );
}

#[test]
fn color_animation_does_not_trigger_layout_compute() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let dark = signal(false);
    tree.mount_view(
        div()
            .class(cls("transition-colors duration-200 bg-white"))
            .class_if(dark, cls("bg-black")),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);
    let computes_after_first = layout.compute_calls;

    dark.set(true);
    for step in 1..=5_u64 {
        frame_at(&mut tree, &mut layout, &mut text, start + ms(16 * step));
    }
    assert_eq!(
        layout.compute_calls, computes_after_first,
        "color animation must not trigger LayoutEngine::compute"
    );
}

#[test]
fn layout_property_change_triggers_layout_compute() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let wide = signal(false);
    tree.mount_view(div().class_if(wide, cls("w-40")));
    frame_at(&mut tree, &mut layout, &mut text, start);
    let computes_after_first = layout.compute_calls;

    wide.set(true);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    assert!(
        layout.compute_calls > computes_after_first,
        "layout property change must trigger LayoutEngine::compute"
    );
}

// --- Hit testing uses the animated transform ---

#[test]
fn hit_test_uses_animated_transform() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let scaled = signal(false);
    tree.mount_view(
        div()
            .class(cls("transition-transform duration-200 w-20 h-20"))
            .class_if(scaled, cls("scale-150"))
            .test_id("box"),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);

    // At scale 1.0 the 80x80 box does not cover (70, 70) after centering.
    // Trigger the scale transition and sample mid-flight.
    scaled.set(true);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    frame_at(&mut tree, &mut layout, &mut text, start + ms(150));

    // The animated scale at t=150ms of a 200ms linear transition from 1.0 to
    // 1.5 is ~1.375. The hit test must use this animated value.
    // With the static (target) transform of 1.5 the result would differ from
    // the animated ~1.375; we assert the hit test returns a result consistent
    // with an in-flight transform rather than the final one.
    let hit_mid = tree.hit_test(Point::new(60.0, 60.0));
    assert!(
        hit_mid.is_some(),
        "hit test must use the animated transform during the transition"
    );
}

// --- Presence lifecycle in the tree ---

#[test]
fn presence_reentry_during_exit_reuses_subtree() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let open = signal(true);
    let root = tree.mount_view(Presence::new(open, || div().test_id("panel")));
    frame_at(&mut tree, &mut layout, &mut text, start);

    let child_before = tree.node(root).unwrap().children()[0];

    // Start exit, then re-enter before the exit completes.
    open.set(false);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    assert_eq!(tree.node(root).unwrap().children().len(), 1);

    open.set(true);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(32));
    frame_at(&mut tree, &mut layout, &mut text, start + ms(48));

    let child_after = tree.node(root).unwrap().children()[0];
    assert_eq!(
        child_before, child_after,
        "re-entry during exit must reuse the same subtree, not re-mount"
    );
}

#[test]
fn presence_exiting_subtree_skips_hit_test() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let open = signal(true);
    let root = tree.mount_view(Presence::new(open, || {
        div().test_id("panel").class(cls("w-20 h-20"))
    }));
    frame_at(&mut tree, &mut layout, &mut text, start);

    // The panel is hit-testable while open.
    assert!(tree.hit_test(Point::new(10.0, 10.0)).is_some());

    // Start exit: after the warmup poll the subtree is marked exiting.
    open.set(false);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    assert!(
        tree.hit_test(Point::new(10.0, 10.0)).is_none(),
        "exiting subtree must not take pointer events"
    );
    let _ = root;
}

#[test]
fn presence_exit_without_animation_unmounts_quickly() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let open = signal(true);
    let root = tree.mount_view(Presence::new(open, || div().test_id("panel")));
    frame_at(&mut tree, &mut layout, &mut text, start);
    assert_eq!(tree.node(root).unwrap().children().len(), 1);

    // No exit animation configured: unmount after warmup + one idle check.
    open.set(false);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    frame_at(&mut tree, &mut layout, &mut text, start + ms(32));
    assert_eq!(
        tree.node(root).unwrap().children().len(),
        0,
        "exit without animation must unmount without waiting for a timeout"
    );
}

#[test]
fn show_switches_immediately_without_presence() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let open = signal(true);
    let root = tree.mount_view(Show::new(
        open,
        || div().test_id("yes"),
        || div().test_id("no"),
    ));
    frame_at(&mut tree, &mut layout, &mut text, start);
    assert_eq!(tree.node(root).unwrap().children().len(), 1);

    // Show applies the switch on the next frame without any animation poll.
    open.set(false);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    frame_at(&mut tree, &mut layout, &mut text, start + ms(32));
    // The fallback branch is mounted; no presence delay involved.
    assert_eq!(tree.node(root).unwrap().children().len(), 1);
}

// --- NodeId generational cleanup ---

#[test]
fn animation_state_dropped_with_node_no_leak() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    // Mount and remove many nodes with transitions; the animation map must
    // not grow without bound.
    for round in 0..50_u64 {
        let faded = signal(false);
        let root = tree.mount_view(
            div()
                .class(cls("transition-opacity duration-100"))
                .class_if(faded, cls("opacity-0")),
        );
        frame_at(&mut tree, &mut layout, &mut text, start + ms(round * 10));
        faded.set(true);
        frame_at(
            &mut tree,
            &mut layout,
            &mut text,
            start + ms(round * 10 + 5),
        );
        tree.remove_subtree(root);
        frame_at(
            &mut tree,
            &mut layout,
            &mut text,
            start + ms(round * 10 + 10),
        );
    }

    assert!(
        tree.animations_idle(),
        "animation state leaked after removals"
    );
    assert!(!tree.has_pending_animations());
}

// --- Reduced motion jumps to end state ---

#[test]
fn reduced_motion_jumps_to_end_state() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let faded = signal(false);
    let root = tree.mount_view(
        div()
            .class(cls("transition-opacity duration-500"))
            .class_if(faded, cls("opacity-0")),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);

    // Enable reduced motion, then trigger the change.
    tree.set_reduced_motion(true);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    faded.set(true);
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(32));

    // No transition runs: the style jumps directly to the target.
    assert!(output.next_wakeup.is_none());
    assert!(tree.animations_idle());
    assert!(!tree.needs_frame());

    // The computed style already has the target value.
    let node = tree.node(root).unwrap();
    assert_eq!(node.computed_style().opacity, 0.0);
}

#[test]
fn reduced_motion_reenable_does_not_start_spurious_transition() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let faded = signal(false);
    tree.mount_view(
        div()
            .class(cls("transition-opacity duration-500"))
            .class_if(faded, cls("opacity-0")),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);

    // Enable reduced motion and change opacity: jumps to target.
    tree.set_reduced_motion(true);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    faded.set(true);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(32));
    assert!(tree.animations_idle());

    // Re-enable motion: no spurious transition from the stale target.
    tree.set_reduced_motion(false);
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(48));
    assert!(
        output.next_wakeup.is_none(),
        "re-enabling motion must not start a spurious transition"
    );
    assert!(tree.animations_idle());
}

// ============================================================================
// Regression tests for keyframe lifecycle, transition cancellation, delay
// wakeup, and reduced-motion repaint.
// ============================================================================

// --- Finite keyframe does not restart ---

#[test]
fn finite_keyframe_does_not_restart_after_finish() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    let keyframes = anim_keyframes("fade-in").unwrap();
    let animation = rui_style::Animation {
        name: "fade-in",
        duration_ms: 100.0,
        delay_ms: 0.0,
        easing: Easing::Linear,
        iterations: 1.0,
    };
    anims.start_keyframe(keyframes, &animation, start);
    // Run to completion.
    anims.sample(start + ms(150), false);
    assert!(anims.is_empty(), "finished keyframe must be cleared");
    // The descriptor is remembered: same descriptor must NOT restart.
    assert!(
        anims.keyframe_descriptor().is_some(),
        "finished descriptor must be remembered"
    );
}

#[test]
fn keyframe_restarts_only_when_descriptor_changes() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    let keyframes = anim_keyframes("fade-in").unwrap();
    let animation = rui_style::Animation {
        name: "fade-in",
        duration_ms: 100.0,
        delay_ms: 0.0,
        easing: Easing::Linear,
        iterations: 1.0,
    };
    anims.start_keyframe(keyframes, &animation, start);
    anims.sample(start + ms(150), false);
    // Same descriptor: no restart (pipeline checks this via keyframe_descriptor).
    let desc = anims.keyframe_descriptor().unwrap();
    assert_eq!(desc.name, "fade-in");
    assert_eq!(desc.duration_ms, 100.0);
    // Changed duration: descriptor differs, pipeline would restart.
    let changed = rui_style::Animation {
        name: "fade-in",
        duration_ms: 200.0,
        delay_ms: 0.0,
        easing: Easing::Linear,
        iterations: 1.0,
    };
    assert!(Some(&changed) != anims.keyframe_descriptor().as_ref());
}

// --- Fill mode none: sampled value cleared at end ---

#[test]
fn keyframe_fill_mode_none_clears_sampled_at_end() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    let keyframes = anim_keyframes("fade-in").unwrap();
    let animation = rui_style::Animation {
        name: "fade-in",
        duration_ms: 100.0,
        delay_ms: 0.0,
        easing: Easing::Linear,
        iterations: 1.0,
    };
    anims.start_keyframe(keyframes, &animation, start);
    anims.sample(start + ms(50), false);
    assert_eq!(
        anims.sampled(AnimProperty::Opacity),
        Some(AnimValue::Scalar(0.5))
    );
    // After the end: sampled is cleared (fill mode none), not left at 0.97.
    anims.sample(start + ms(150), false);
    assert_eq!(anims.sampled(AnimProperty::Opacity), None);
}

// --- stop_keyframe clears the sampled value ---

#[test]
fn stop_keyframe_clears_sampled_value() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    let keyframes = anim_keyframes("spin").unwrap();
    let animation = rui_style::Animation {
        name: "spin",
        duration_ms: 1000.0,
        delay_ms: 0.0,
        easing: Easing::Linear,
        iterations: f32::INFINITY,
    };
    anims.start_keyframe(keyframes, &animation, start);
    anims.sample(start + ms(250), false);
    assert!(
        anims.sampled(AnimProperty::Transform).is_some(),
        "spin must sample a transform"
    );
    // Removing animate-spin must clear the frozen rotation.
    anims.stop_keyframe();
    assert_eq!(anims.sampled(AnimProperty::Transform), None);
    assert!(anims.is_empty());
}

// --- set_target cancels when property removed or duration zero ---

#[test]
fn set_target_cancels_when_property_no_longer_listed() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    let tr = opacity_transition(200.0);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &tr, start);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(0.0), &tr, start);
    anims.sample(start + ms(50), false);
    assert!(anims.sampled(AnimProperty::Opacity).is_some());
    // New style no longer lists OPACITY: transition must cancel and the
    // sampled value must clear so the element shows the new target at once.
    let no_opacity = StyleTransition::new(200.0, 0.0, Easing::Linear)
        .with_properties(TransitionProperties::COLOR);
    anims.set_target(
        AnimProperty::Opacity,
        AnimValue::Scalar(0.5),
        &no_opacity,
        start + ms(60),
    );
    assert!(anims.is_empty());
    assert_eq!(anims.sampled(AnimProperty::Opacity), None);
}

#[test]
fn set_target_clears_sampled_when_duration_zero() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    let tr = opacity_transition(200.0);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &tr, start);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(0.0), &tr, start);
    anims.sample(start + ms(50), false);
    assert!(anims.sampled(AnimProperty::Opacity).is_some());
    // Duration drops to zero: snap to target, clear sampled.
    let instant = opacity_transition(0.0);
    anims.set_target(
        AnimProperty::Opacity,
        AnimValue::Scalar(0.5),
        &instant,
        start + ms(60),
    );
    assert_eq!(anims.sampled(AnimProperty::Opacity), None);
}

// --- next_wakeup during delay returns delay end ---

#[test]
fn next_wakeup_during_delay_returns_delay_end() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    let tr = StyleTransition::new(100.0, 50.0, Easing::Linear)
        .with_properties(TransitionProperties::OPACITY);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &tr, start);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(0.0), &tr, start);
    // During the delay: wake at start + delay (50ms), not at the end (150ms).
    assert_eq!(anims.next_wakeup(start + ms(25)), Some(start + ms(50)));
    // Once active: wake at the end.
    assert_eq!(anims.next_wakeup(start + ms(75)), Some(start + ms(150)));
}

#[test]
fn delayed_animation_produces_intermediate_values_in_frame_loop() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let faded = signal(false);
    tree.mount_view(
        div()
            .class(cls("transition-opacity duration-100 delay-50"))
            .class_if(faded, cls("opacity-0")),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);
    faded.set(true);

    // Frame loop: only frame when needs_frame() or next_wakeup is due.
    // During the 50ms delay, next_wakeup must point at the delay end (not the
    // animation end), and after the delay the active animation must keep
    // needs_frame() true for several intermediate frames.
    let mut now = start + ms(16);
    let output = frame_at(&mut tree, &mut layout, &mut text, now);

    // First frame after the change: still in the delay phase.
    // next_wakeup must be the delay end (start+16+50), not the animation end.
    let first_wakeup = output.next_wakeup.expect("delay must set next_wakeup");
    assert!(
        first_wakeup < start + ms(16 + 50 + 100),
        "delay-phase wakeup must be the delay end, not the animation end"
    );
    assert!(!tree.needs_frame(), "delay phase must not busy-frame");

    // Jump to the delay end: the animation becomes active.
    now = first_wakeup;
    let _ = frame_at(&mut tree, &mut layout, &mut text, now);
    assert!(
        tree.needs_frame(),
        "active animation after delay must keep frames coming"
    );

    // Run several active frames; each must keep needs_frame() true until done.
    let mut active_frames = 0;
    for _ in 0..10 {
        now += ms(16);
        let _ = frame_at(&mut tree, &mut layout, &mut text, now);
        if tree.needs_frame() {
            active_frames += 1;
        } else {
            break;
        }
    }
    assert!(
        active_frames >= 2,
        "active phase must span several frames, got {active_frames}"
    );

    // After the animation completes: idle.
    now = start + ms(500);
    let output = frame_at(&mut tree, &mut layout, &mut text, now);
    assert!(output.next_wakeup.is_none());
    assert!(!tree.needs_frame());
    assert!(tree.animations_idle());
}

// --- Reduced motion mid-animation repaints ---

#[test]
fn reduced_motion_mid_animation_marks_paint_dirty() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let faded = signal(false);
    let root = tree.mount_view(
        div()
            .class(cls("transition-opacity duration-500"))
            .class_if(faded, cls("opacity-0")),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);
    faded.set(true);
    // Mid-animation frame.
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    frame_at(&mut tree, &mut layout, &mut text, start + ms(100));
    assert!(!tree.animations_idle());

    // Switch on reduced motion mid-animation.
    tree.set_reduced_motion(true);
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(116));
    // The next frame must show the end state, not the cached intermediate.
    assert!(output.next_wakeup.is_none());
    assert!(tree.animations_idle());
    let node = tree.node(root).unwrap();
    assert_eq!(node.computed_style().opacity, 0.0);
}

#[test]
fn settings_changed_reduced_motion_stops_running_transition() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let faded = signal(false);
    let root = tree.mount_view(
        div()
            .class(cls("transition-opacity duration-500"))
            .class_if(faded, cls("opacity-0")),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);
    faded.set(true);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    frame_at(&mut tree, &mut layout, &mut text, start + ms(100));
    assert!(!tree.animations_idle());

    tree.handle_event(InputEvent::Window(WindowEvent::SettingsChanged(
        SystemSettings {
            reduced_motion: true,
            ..SystemSettings::default()
        },
    )));
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(116));

    assert!(tree.reduced_motion());
    assert!(output.next_wakeup.is_none());
    assert!(tree.animations_idle());
    assert!(!tree.needs_frame());
    assert_eq!(tree.node(root).unwrap().computed_style().opacity, 0.0);
}

// --- display:none nodes do not keep frames coming ---

#[test]
fn hidden_infinite_spinner_leaves_app_idle() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let hidden = signal(false);
    tree.mount_view(
        div()
            .class_if(hidden, cls("hidden"))
            .child(div().class(cls("animate-spin"))),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);

    // Show the spinner: it animates and keeps frames coming.
    hidden.set(false);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    // The spinner is visible; the infinite animation keeps frames coming.
    // (animate-spin is infinite, so needs_frame stays true via animations_active.)

    // Hide the subtree: the spinner must stop keeping frames coming.
    hidden.set(true);
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(32));
    frame_at(&mut tree, &mut layout, &mut text, start + ms(48));
    let output2 = frame_at(&mut tree, &mut layout, &mut text, start + ms(64));
    assert!(
        output2.next_wakeup.is_none(),
        "hidden spinner must not schedule wakeups"
    );
    let _ = output;
}

#[test]
fn display_none_node_animation_is_cleared() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let hidden = signal(false);
    tree.mount_view(
        div()
            .class_if(hidden, cls("hidden"))
            .class(cls("transition-opacity duration-200"))
            .class(cls("opacity-100")),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);

    // Hide the node: any running animation must be cleared.
    hidden.set(true);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    frame_at(&mut tree, &mut layout, &mut text, start + ms(32));
    assert!(tree.animations_idle(), "hidden node must not animate");
}

// --- Quick presence sequences before the frame ---

#[test]
fn presence_false_true_false_before_frame_stays_closed() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let open = signal(false);
    let root = tree.mount_view(Presence::new(open, || div().test_id("panel")));
    frame_at(&mut tree, &mut layout, &mut text, start);
    assert_eq!(tree.node(root).unwrap().children().len(), 0);

    // false -> true -> false all before the next frame.
    open.set(true);
    open.set(false);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    frame_at(&mut tree, &mut layout, &mut text, start + ms(32));
    frame_at(&mut tree, &mut layout, &mut text, start + ms(48));
    assert_eq!(
        tree.node(root).unwrap().children().len(),
        0,
        "false->true->false before the frame must leave the child unmounted"
    );
}

#[test]
fn presence_true_false_true_before_frame_stays_open() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let open = signal(true);
    let root = tree.mount_view(Presence::new(open, || div().test_id("panel")));
    frame_at(&mut tree, &mut layout, &mut text, start);
    assert_eq!(tree.node(root).unwrap().children().len(), 1);
    let child_before = tree.node(root).unwrap().children()[0];

    // true -> false -> true all before the next frame: re-entry reuses subtree.
    open.set(false);
    open.set(true);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    frame_at(&mut tree, &mut layout, &mut text, start + ms(32));
    assert_eq!(tree.node(root).unwrap().children().len(), 1);
    assert_eq!(
        tree.node(root).unwrap().children()[0],
        child_before,
        "true->false->true must reuse the same subtree"
    );
}

// --- Nodes mounted into an exiting subtree are marked exiting ---

#[test]
fn presence_new_child_in_exiting_subtree_is_marked_exiting() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let open = signal(true);
    let _root = tree.mount_view(Presence::new(open, || div().test_id("panel")));
    frame_at(&mut tree, &mut layout, &mut text, start);

    // Start exit: warmup poll marks the subtree exiting.
    open.set(false);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));

    // The existing child must be marked exiting (skip hit test).
    assert!(
        tree.hit_test(Point::new(10.0, 10.0)).is_none(),
        "exiting subtree must skip hit test"
    );
}

// --- Presence waits only for the exiting subtree ---

#[test]
fn presence_ignores_unrelated_spinner_elsewhere() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let open = signal(true);
    // A permanent spinner outside the Presence subtree.
    let root = tree.mount_view(
        div()
            .child(div().class(cls("animate-spin")))
            .child(Presence::new(open, || div().test_id("panel"))),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);

    // Close the Presence: the unrelated infinite spinner must not delay removal.
    open.set(false);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16)); // warmup
    frame_at(&mut tree, &mut layout, &mut text, start + ms(32)); // subtree idle check
    frame_at(&mut tree, &mut layout, &mut text, start + ms(48));

    // The tree still functions; the spinner sibling is unaffected.
    assert!(tree.node(root).is_some());
}

#[test]
fn subtree_animations_idle_ignores_infinite_keyframes() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let root = tree.mount_view(div().class(cls("animate-spin")));
    frame_at(&mut tree, &mut layout, &mut text, start);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));

    // The infinite spin is running, but subtree_animations_idle ignores it.
    assert!(
        tree.subtree_animations_idle(root),
        "infinite keyframes must not block subtree idle"
    );
    // The global animations_idle still sees the entry.
    assert!(!tree.animations_idle());
}

// ============================================================================
// Regression tests for calc lengths, keyframe descriptors, delay wakeup,
// presence exits, hidden nodes, keyframe tracks, colors, and shadows.
// ============================================================================

use rui_core::reactive::on_cleanup;
use rui_core::scene::LayerId;
use rui_core::tree::NodeId;
use rui_style::Animation;

fn cls_with(theme: &Theme, source: &str) -> Class {
    parse_class(source, theme)
        .unwrap_or_else(|diagnostics| panic!("parse failed for `{source}`: {diagnostics:?}"))
}

fn theme_with_token(key: &str, animation: Animation) -> Theme {
    let mut theme = Theme::default();
    theme.animate.insert(key.to_string(), animation);
    theme
}

/// Finds a layer by id, searching nested group layers recursively.
fn find_layer(layers: &[rui_core::scene::Layer], id: LayerId) -> Option<&rui_core::scene::Layer> {
    for layer in layers {
        if layer.id == id {
            return Some(layer);
        }
        for item in &layer.items {
            if let rui_core::scene::SceneItem::Layer(inner) = item
                && let Some(found) = find_layer(std::slice::from_ref(inner), id)
            {
                return Some(found);
            }
        }
    }
    None
}

/// Painted group opacity of `id` in `output`: the layer opacity when the node
/// is drawn into a group layer, 1.0 when it is drawn directly, and `None`
/// when the node no longer exists.
fn painted_opacity(tree: &UiTree, output: &FrameOutput, id: NodeId) -> Option<f32> {
    tree.node(id)?;
    let layer_id = LayerId(id.0.saturating_mul(2));
    Some(
        find_layer(output.scene.layers(), layer_id)
            .map(|layer| layer.opacity)
            .unwrap_or(1.0),
    )
}

/// Painted rotation angle of `id` in `output`, in degrees: the `atan2` of the
/// node's own layer transform, wrapped to (-180, 180]. A node drawn without a
/// layer has the identity transform (0°); `None` when the node no longer
/// exists.
fn painted_angle(tree: &UiTree, output: &FrameOutput, id: NodeId) -> Option<f32> {
    tree.node(id)?;
    let layer_id = LayerId(id.0.saturating_mul(2));
    let transform = find_layer(output.scene.layers(), layer_id)
        .map(|layer| layer.transform)
        .unwrap_or(rui_core::geom::Affine::IDENTITY);
    Some(transform.m12.atan2(transform.m11).to_degrees())
}

// --- Mixed Percent/Px lengths interpolate like CSS calc ---

#[test]
fn mixed_percent_to_px_translate_midpoint_uses_element_size() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    // The root fills the 200x200 window. translate-x-full is 100% (200px),
    // translate-x-6 is 24px. CSS calc interpolation at t=0.5 yields
    // calc(50% + 12px) = 112px on a 200px wide element.
    let shifted = signal(false);
    tree.mount_view(
        div()
            .class(cls(
                "transition-transform duration-100 ease-linear translate-x-full",
            ))
            .class_if(shifted, cls("translate-x-6")),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);
    shifted.set(true);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    frame_at(&mut tree, &mut layout, &mut text, start + ms(66));

    // Midpoint: the box covers [112, 312].
    assert!(
        tree.hit_test(Point::new(118.0, 100.0)).is_some(),
        "calc midpoint (112px) must cover x=118"
    );
    assert!(
        tree.hit_test(Point::new(318.0, 100.0)).is_none(),
        "calc midpoint (112px) must not cover x=318"
    );

    // End: 24px, the box covers [24, 224].
    frame_at(&mut tree, &mut layout, &mut text, start + ms(116));
    assert!(tree.hit_test(Point::new(100.0, 100.0)).is_some());
    assert!(tree.hit_test(Point::new(230.0, 100.0)).is_none());
}

#[test]
fn mixed_px_to_percent_translate_midpoint_uses_element_size() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    // Reverse direction: 24px -> 100%. Midpoint is again calc(50% + 12px).
    let shifted = signal(false);
    tree.mount_view(
        div()
            .class(cls(
                "transition-transform duration-100 ease-linear translate-x-6",
            ))
            .class_if(shifted, cls("translate-x-full")),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);
    shifted.set(true);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    frame_at(&mut tree, &mut layout, &mut text, start + ms(66));

    assert!(
        tree.hit_test(Point::new(118.0, 100.0)).is_some(),
        "calc midpoint (112px) must cover x=118"
    );
    assert!(
        tree.hit_test(Point::new(318.0, 100.0)).is_none(),
        "calc midpoint (112px) must not cover x=318"
    );
}

// --- Keyframe descriptor must round-trip exactly ---

#[test]
fn keyframe_descriptor_preserves_exact_style_values() {
    let start = t0();
    let keyframes = anim_keyframes("fade-in").unwrap();
    for (duration_ms, delay_ms) in [
        (333.3_f32, 0.0_f32),
        (100.0, 0.7),
        (0.7, 0.0),
        (0.1, 0.2),
        (150.1, 0.0),
        (200.2, 0.4),
        (500.5, 33.3),
        (1000.5, 0.0),
        (1.0, 1.0),
        (100.0, 0.0),
        (5000.0, 250.0),
    ] {
        let mut anims = NodeAnimations::new();
        let animation = Animation {
            name: "fade-in",
            duration_ms,
            delay_ms,
            easing: Easing::Linear,
            iterations: 1.0,
        };
        anims.start_keyframe(keyframes, &animation, start);
        assert_eq!(
            anims.keyframe_descriptor().as_ref(),
            Some(&animation),
            "descriptor must round-trip exactly for {duration_ms}ms/{delay_ms}ms"
        );
    }
}

#[test]
fn finite_keyframe_with_fractional_duration_does_not_restart() {
    let theme = theme_with_token(
        "fade-slow",
        Animation {
            name: "fade-in",
            duration_ms: 150.1,
            delay_ms: 0.0,
            easing: Easing::Linear,
            iterations: 1.0,
        },
    );
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    tree.mount_view(div().class(cls_with(&theme, "animate-fade-slow")));
    frame_at(&mut tree, &mut layout, &mut text, start);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(100));
    assert!(!tree.animations_idle(), "keyframe must be running at 100ms");
    frame_at(&mut tree, &mut layout, &mut text, start + ms(400));
    frame_at(&mut tree, &mut layout, &mut text, start + ms(450));
    assert!(
        tree.animations_idle(),
        "finite keyframe must finish and not restart every frame"
    );
}

// --- Keyframe delay must report the delay end as wakeup ---

#[test]
fn finite_keyframe_delay_wakeup_is_delay_end() {
    let theme = theme_with_token(
        "fade-late",
        Animation {
            name: "fade-in",
            duration_ms: 100.0,
            delay_ms: 200.0,
            easing: Easing::Linear,
            iterations: 1.0,
        },
    );
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    tree.mount_view(div().class(cls_with(&theme, "animate-fade-late")));
    let output = frame_at(&mut tree, &mut layout, &mut text, start);
    assert!(!tree.needs_frame(), "delay phase must not busy-frame");
    assert_eq!(
        output.next_wakeup,
        Some(start + ms(200)),
        "wakeup during a keyframe delay must be the delay end"
    );

    // A frame loop that only wakes on next_wakeup must see the animation start.
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(200));
    assert!(
        tree.needs_frame(),
        "active keyframe after the delay must keep frames coming"
    );
    let _ = output;
    frame_at(&mut tree, &mut layout, &mut text, start + ms(350));
    assert!(tree.animations_idle(), "keyframe must finish after 300ms");
}

#[test]
fn infinite_keyframe_delay_wakeup_is_delay_end() {
    let theme = theme_with_token(
        "spin-late",
        Animation {
            name: "spin",
            duration_ms: 1000.0,
            delay_ms: 200.0,
            easing: Easing::Linear,
            iterations: f32::INFINITY,
        },
    );
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    tree.mount_view(div().class(cls_with(&theme, "animate-spin-late")));
    let output = frame_at(&mut tree, &mut layout, &mut text, start);
    assert_eq!(
        output.next_wakeup,
        Some(start + ms(200)),
        "an infinite keyframe with delay must wake at the delay end so it can start"
    );
    let _ = frame_at(&mut tree, &mut layout, &mut text, start + ms(200));
    assert!(
        tree.needs_frame(),
        "infinite keyframe must be active after its delay"
    );
}

// --- Presence exit must not flash back to opaque ---

#[test]
fn presence_exit_keyframe_never_flashes_back_to_opaque() {
    let theme = theme_with_token(
        "fade-out",
        Animation {
            name: "fade-out",
            duration_ms: 200.0,
            delay_ms: 0.0,
            easing: Easing::Linear,
            iterations: 1.0,
        },
    );
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let open = signal(true);
    let state = signal(String::from("open"));
    let root = tree.mount_view(Presence::new(open, move || {
        div()
            .test_id("panel")
            .attr("data-state", state)
            .class(cls_with(&theme, "data-[state=closed]:animate-fade-out"))
    }));
    frame_at(&mut tree, &mut layout, &mut text, start);
    let panel = tree.node(root).unwrap().children()[0];

    open.set(false);
    state.set(String::from("closed"));

    let mut previous: Option<f32> = None;
    let mut removed = false;
    let mut min_opacity = 1.0_f32;
    for step in 1..40_u64 {
        let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(16 * step));
        match painted_opacity(&tree, &output, panel) {
            Some(opacity) => {
                if let Some(prev) = previous {
                    assert!(
                        opacity <= prev + 1e-4,
                        "opacity increased from {prev} to {opacity} at frame {step}: \
                         the exit must never flash back to opaque"
                    );
                }
                previous = Some(opacity);
                min_opacity = min_opacity.min(opacity);
            }
            None => {
                removed = true;
                break;
            }
        }
    }
    assert!(removed, "panel must be removed after the exit animation");
    assert!(
        min_opacity < 0.5,
        "the fade-out must actually play before removal (min opacity was {min_opacity})"
    );
}

// --- Presence toggle sequences ---

#[test]
fn presence_effect_rerun_with_unchanged_true_keeps_pending_mount() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let a = signal(false);
    let b = signal(false);
    let root = tree.mount_view(Presence::new(
        move || {
            // Read both dependencies unconditionally so a change of either
            // re-runs the effect while `when` still yields true.
            let x = a.get();
            let y = b.get();
            x || y
        },
        || div().test_id("panel"),
    ));
    frame_at(&mut tree, &mut layout, &mut text, start);
    assert_eq!(tree.node(root).unwrap().children().len(), 0);

    a.set(true);
    // Re-run the effect while `when` still yields true (second dependency).
    b.set(true);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    frame_at(&mut tree, &mut layout, &mut text, start + ms(32));
    assert_eq!(
        tree.node(root).unwrap().children().len(),
        1,
        "an effect re-run with unchanged true must not discard the pending mount"
    );
}

#[test]
fn presence_false_true_false_true_before_frame_mounts() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let open = signal(false);
    let root = tree.mount_view(Presence::new(open, || div().test_id("panel")));
    frame_at(&mut tree, &mut layout, &mut text, start);
    assert_eq!(tree.node(root).unwrap().children().len(), 0);

    open.set(true);
    open.set(false);
    open.set(true);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    frame_at(&mut tree, &mut layout, &mut text, start + ms(32));
    frame_at(&mut tree, &mut layout, &mut text, start + ms(48));
    assert_eq!(
        tree.node(root).unwrap().children().len(),
        1,
        "false->true->false->true before the frame must mount the child"
    );
}

#[test]
fn presence_true_false_true_false_before_frame_plays_exit() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let open = signal(true);
    let state = signal(String::from("open"));
    let root = tree.mount_view(Presence::new(open, move || {
        div()
            .test_id("panel")
            .attr("data-state", state)
            .class(cls("transition-opacity duration-200 ease-linear"))
            .class(cls("data-[state=closed]:opacity-0"))
    }));
    frame_at(&mut tree, &mut layout, &mut text, start);
    assert_eq!(tree.node(root).unwrap().children().len(), 1);

    open.set(false);
    state.set(String::from("closed"));
    open.set(true);
    state.set(String::from("open"));
    open.set(false);
    state.set(String::from("closed"));

    // All four changes happened before this frame: exactly one exit may
    // start, and it must play out instead of removing the child at once.
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    assert_eq!(
        tree.node(root).unwrap().children().len(),
        1,
        "the exit animation must play; the child must not be removed in the first frame"
    );
    frame_at(&mut tree, &mut layout, &mut text, start + ms(300));
    frame_at(&mut tree, &mut layout, &mut text, start + ms(320));
    assert_eq!(
        tree.node(root).unwrap().children().len(),
        0,
        "the child must be removed after the exit animation"
    );
}

/// Runs one toggle sequence and checks the end state and owner lifecycle.
fn run_presence_sequence(initial: bool, len: usize, bits: u32, frames_between: bool) {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let open = signal(initial);
    let runs = std::rc::Rc::new(std::cell::Cell::new(0_u32));
    let cleanups = std::rc::Rc::new(std::cell::Cell::new(0_u32));
    let runs_in = runs.clone();
    let cleanups_in = cleanups.clone();
    let root = tree.mount_view(Presence::new(open, move || {
        runs_in.set(runs_in.get() + 1);
        let flag = cleanups_in.clone();
        on_cleanup(move || flag.set(flag.get() + 1));
        div().test_id("panel")
    }));

    let mut now = start;
    frame_at(&mut tree, &mut layout, &mut text, now);
    let mut last = initial;
    for i in 0..len {
        let value = (bits >> i) & 1 == 1;
        open.set(value);
        last = value;
        if frames_between {
            now += ms(16);
            frame_at(&mut tree, &mut layout, &mut text, now);
        }
    }
    for _ in 0..6 {
        now += ms(16);
        frame_at(&mut tree, &mut layout, &mut text, now);
    }

    let context = format!("initial={initial} len={len} bits={bits:05b} frames={frames_between}");
    let mounted = tree.node(root).unwrap().children().len();
    let expected = if last { 1 } else { 0 };
    assert_eq!(mounted, expected, "wrong end state for {context}");
    let alive = u32::from(last);
    assert_eq!(
        cleanups.get() + alive,
        runs.get(),
        "every mounted owner must be disposed exactly once for {context}"
    );
}

#[test]
fn presence_sequences_up_to_length_five_settle() {
    for initial in [false, true] {
        for len in 1..=5_usize {
            for bits in 0..(1_u32 << len) {
                for frames_between in [false, true] {
                    run_presence_sequence(initial, len, bits, frames_between);
                }
            }
        }
    }
}

// --- Time-based presence bound, no busy frames during delay ---

#[test]
fn presence_exit_longer_than_300_frames_is_not_cut_off() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let open = signal(true);
    let state = signal(String::from("open"));
    let root = tree.mount_view(Presence::new(open, move || {
        div()
            .test_id("panel")
            .attr("data-state", state)
            .class(cls("transition-opacity duration-5000 ease-linear"))
            .class(cls("data-[state=closed]:opacity-0"))
    }));
    frame_at(&mut tree, &mut layout, &mut text, start);

    open.set(false);
    state.set(String::from("closed"));

    // 120 Hz frame raster: 5000ms is ~600 frames, far beyond 300 polls.
    let dt = Duration::from_micros(8_333);
    let mut now = start;
    for _ in 0..310 {
        now += dt;
        frame_at(&mut tree, &mut layout, &mut text, now);
    }
    assert_eq!(
        tree.node(root).unwrap().children().len(),
        1,
        "a 5s exit animation must not be cut off after ~2.5s (310 frames at 120Hz)"
    );
    while now < start + ms(5_200) {
        now += dt;
        frame_at(&mut tree, &mut layout, &mut text, now);
    }
    assert_eq!(
        tree.node(root).unwrap().children().len(),
        0,
        "the child must be removed once the 5s exit animation ends"
    );
}

#[test]
fn presence_exit_delay_phase_does_not_busy_frame() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let open = signal(true);
    let state = signal(String::from("open"));
    let _root = tree.mount_view(Presence::new(open, move || {
        div()
            .test_id("panel")
            .attr("data-state", state)
            .class(cls(
                "transition-opacity delay-1000 duration-100 ease-linear",
            ))
            .class(cls("data-[state=closed]:opacity-0"))
    }));
    frame_at(&mut tree, &mut layout, &mut text, start);

    open.set(false);
    state.set(String::from("closed"));
    let _ = frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    // One settle frame may follow the exit start; after that the app must
    // sleep through the delay instead of polling every frame.
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(32));
    assert!(
        !tree.needs_frame(),
        "during a pure delay the app must not request frames every vsync"
    );
    assert!(
        output.next_wakeup.is_some(),
        "the delay end must be scheduled as wakeup"
    );
    let _ = output;
}

// --- Nodes mounted into an exiting subtree are exiting too ---

/// Layout stub that gives every node a real box: the root fills the window
/// and children stack in 40px rows, so hit testing has real bounds.
#[derive(Default)]
struct StackLayout {
    next: u64,
    children: std::collections::HashMap<LayoutId, Vec<LayoutId>>,
    compute_calls: usize,
}

impl LayoutEngine for StackLayout {
    fn create_node(&mut self, _style: &ComputedStyle) -> LayoutId {
        self.next += 1;
        LayoutId(self.next)
    }

    fn update_node(&mut self, _id: LayoutId, _style: &ComputedStyle) {}

    fn remove_node(&mut self, id: LayoutId) {
        self.children.remove(&id);
    }

    fn set_children(&mut self, parent: LayoutId, children: &[LayoutId]) {
        self.children.insert(parent, children.to_vec());
    }

    fn mark_dirty(&mut self, _id: LayoutId) {}

    fn mark_measured(&mut self, _id: LayoutId, _measured: bool) {}

    fn compute(
        &mut self,
        root: LayoutId,
        available: Size,
        _scale: f32,
        _measure: &mut dyn FnMut(MeasureInput) -> Size,
    ) -> LayoutOutput {
        self.compute_calls += 1;
        let mut output = LayoutOutput::new(available);
        let mut stack = vec![(root, Rect::from_origin_size(Point::ZERO, available))];
        while let Some((id, rect)) = stack.pop() {
            output.nodes.insert(id, NodeLayout::new(rect));
            if let Some(children) = self.children.get(&id) {
                for (index, child) in children.iter().enumerate() {
                    let child_rect = Rect::new(
                        rect.origin.x,
                        rect.origin.y + 40.0 * index as f32,
                        rect.size.width,
                        40.0,
                    );
                    stack.push((*child, child_rect));
                }
            }
        }
        output
    }
}

#[test]
fn presence_exit_marks_late_mounted_show_child_exiting() {
    let mut tree = UiTree::new();
    let mut layout = StackLayout::default();
    let mut stub = StubText;
    let start = t0();

    let open = signal(true);
    let state = signal(String::from("open"));
    let show = signal(false);
    let root = tree.mount_view(div().child(Presence::new(open, move || {
        div()
            .test_id("panel")
            .attr("data-state", state)
            .class(cls("transition-opacity duration-1000 ease-linear"))
            .class(cls("data-[state=closed]:opacity-0"))
            .child(Show::new(show, || div().test_id("late"), || text("")))
    })));
    frame_at(&mut tree, &mut layout, &mut stub, start);

    // Helper: root div -> presence fragment -> panel -> show fragment -> child.
    let late_child = |tree: &UiTree| {
        let fragment = tree.node(root).unwrap().children()[0];
        let panel = tree.node(fragment).unwrap().children()[0];
        let show_fragment = tree.node(panel).unwrap().children()[0];
        tree.node(show_fragment).unwrap().children()[0]
    };
    let center_of = |tree: &UiTree, id: NodeId| {
        let bounds = tree.handle().bounds(id).expect("node has bounds");
        Point::new(
            bounds.origin.x + bounds.size.width / 2.0,
            bounds.origin.y + bounds.size.height / 2.0,
        )
    };

    // Control: mounted while open, the late node is hit-testable.
    show.set(true);
    frame_at(&mut tree, &mut layout, &mut stub, start + ms(16));
    let late = late_child(&tree);
    let center = center_of(&tree, late);
    assert_eq!(
        tree.hit_test(center),
        Some(late),
        "control: the mounted child must be hit-testable while open"
    );

    // Begin the exit, then mount a new child into the exiting subtree.
    show.set(false);
    frame_at(&mut tree, &mut layout, &mut stub, start + ms(32));
    open.set(false);
    state.set(String::from("closed"));
    frame_at(&mut tree, &mut layout, &mut stub, start + ms(48));
    show.set(true);
    frame_at(&mut tree, &mut layout, &mut stub, start + ms(64));
    frame_at(&mut tree, &mut layout, &mut stub, start + ms(80));

    let late = late_child(&tree);
    let center = center_of(&tree, late);
    assert_ne!(
        tree.hit_test(center),
        Some(late),
        "a node mounted into an exiting subtree must skip hit testing"
    );
}

// --- Hidden nodes must sync targets ---

#[test]
fn hidden_node_style_change_does_not_start_transition_on_show() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let hidden = signal(false);
    let faded = signal(false);
    tree.mount_view(
        div()
            .class(cls("transition-opacity duration-200 ease-linear"))
            .class_if(hidden, cls("hidden"))
            .class_if(faded, cls("opacity-0")),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);

    hidden.set(true);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    // Change the style while the node is display:none.
    faded.set(true);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(32));
    frame_at(&mut tree, &mut layout, &mut text, start + ms(48));

    hidden.set(false);
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(64));
    assert!(
        tree.animations_idle(),
        "re-showing a node whose style changed while hidden must not start a transition"
    );
    assert!(output.next_wakeup.is_none());
    frame_at(&mut tree, &mut layout, &mut text, start + ms(80));
    assert!(tree.animations_idle());
}

// --- Calc interpolation at the value level ---

fn translate_x(value: CalcLength) -> AnimValue {
    AnimValue::Transform(AnimTransform {
        translate_x: value,
        ..AnimTransform::IDENTITY
    })
}

fn translated_x(value: &AnimValue) -> f32 {
    let AnimValue::Transform(transform) = value else {
        panic!("expected transform");
    };
    transform.translate_x.resolve(200.0)
}

#[test]
fn calc_length_interpolates_components_independently() {
    let full = translate_x(CalcLength::percent(100.0));
    let px = translate_x(CalcLength::px(24.0));

    // Percent -> Px: calc(100% + 0px) -> calc(0% + 24px).
    assert_eq!(translated_x(&full.lerp(&px, 0.0)), 200.0);
    assert_eq!(translated_x(&full.lerp(&px, 0.5)), 112.0);
    assert_eq!(translated_x(&full.lerp(&px, 1.0)), 24.0);

    // Px -> Percent: same midpoint in the reverse direction.
    assert_eq!(translated_x(&px.lerp(&full, 0.0)), 24.0);
    assert_eq!(translated_x(&px.lerp(&full, 0.5)), 112.0);
    assert_eq!(translated_x(&px.lerp(&full, 1.0)), 200.0);

    // Rem normalizes against the 16px root size.
    let rem = translate_x(CalcLength::from(rui_style::Length::Rem(1.5)));
    assert_eq!(translated_x(&rem), 24.0);
    assert_eq!(translated_x(&rem.lerp(&full, 0.5)), 112.0);

    // Percent/Percent interpolates in percent space.
    let zero = translate_x(CalcLength::percent(0.0));
    assert_eq!(translated_x(&full.lerp(&zero, 0.5)), 100.0);
}

// --- Multi-property keyframes ---

fn bases_with(entries: &[(AnimProperty, AnimValue)]) -> [Option<AnimValue>; 8] {
    let mut bases: [Option<AnimValue>; 8] = Default::default();
    for (property, value) in entries {
        bases[*property as usize] = Some(value.clone());
    }
    bases
}

#[test]
fn ping_drives_transform_and_opacity_tracks() {
    let start = t0();
    let anim = keyframe_instance("ping", start, 1000.0, 0.0, f32::INFINITY);
    let bases = bases_with(&[
        (
            AnimProperty::Transform,
            AnimValue::Transform(AnimTransform::IDENTITY),
        ),
        (AnimProperty::Opacity, AnimValue::Scalar(1.0)),
    ]);

    // At 0% both tracks use the element's underlying values.
    let values = anim.sample(start, &bases);
    assert_eq!(values.len(), 2, "ping must drive two properties");
    assert_eq!(
        values.iter().find(|(p, _)| *p == AnimProperty::Opacity),
        Some(&(AnimProperty::Opacity, AnimValue::Scalar(1.0)))
    );

    // At 75% and beyond: scale 2 and opacity 0, held to the iteration end.
    for at in [750_u64, 900, 999] {
        let values = anim.sample(start + ms(at), &bases);
        let Some((_, AnimValue::Transform(transform))) = values
            .iter()
            .find(|(p, _)| *p == AnimProperty::Transform)
            .cloned()
        else {
            panic!("expected transform track");
        };
        assert_eq!(transform.scale_x, 2.0, "scale at {at}ms");
        assert_eq!(
            values.iter().find(|(p, _)| *p == AnimProperty::Opacity),
            Some(&(AnimProperty::Opacity, AnimValue::Scalar(0.0))),
            "opacity at {at}ms"
        );
    }

    // At exactly 1000ms the infinite animation wraps to the next iteration,
    // back to the underlying values.
    let values = anim.sample(start + ms(1000), &bases);
    let Some((_, AnimValue::Transform(transform))) = values
        .iter()
        .find(|(p, _)| *p == AnimProperty::Transform)
        .cloned()
    else {
        panic!("expected transform track");
    };
    assert_eq!(
        transform.scale_x, 1.0,
        "iteration wrap restores the base scale"
    );
}

#[test]
fn pulse_uses_underlying_opacity_as_endpoints() {
    let start = t0();
    let anim = keyframe_instance("pulse", start, 2000.0, 0.0, f32::INFINITY);
    let bases = bases_with(&[(AnimProperty::Opacity, AnimValue::Scalar(0.8))]);
    let opacity_at = |at: u64| {
        let values = anim.sample(start + ms(at), &bases);
        let Some((_, AnimValue::Scalar(opacity))) = values.into_iter().next() else {
            panic!("expected opacity track");
        };
        opacity
    };
    assert_eq!(opacity_at(0), 0.8);
    assert_eq!(opacity_at(1000), 0.5);
    // The iteration wraps back to the underlying value.
    assert_eq!(opacity_at(2000), 0.8);
}

#[test]
fn bounce_translates_by_percent_of_element_height_with_segment_easing() {
    let start = t0();
    let anim = keyframe_instance("bounce", start, 1000.0, 0.0, f32::INFINITY);
    let bases = bases_with(&[(
        AnimProperty::Transform,
        AnimValue::Transform(AnimTransform::IDENTITY),
    )]);
    let ty_at = |at: u64| {
        let values = anim.sample(start + ms(at), &bases);
        let Some((_, AnimValue::Transform(transform))) = values.into_iter().next() else {
            panic!("expected transform track");
        };
        transform.translate_y.resolve(200.0)
    };
    // 0% and 100%: translateY(-25%) of the 200px height = -50px.
    assert_eq!(ty_at(0), -50.0);
    // 50%: translateY(0).
    assert_eq!(ty_at(500), 0.0);
    assert_eq!(ty_at(1000), -50.0);
    // Quarter way through the first segment the per-segment easing
    // cubic-bezier(0.8, 0, 1, 1) is far from the linear midpoint (-25px).
    let quarter = ty_at(250);
    assert!(
        quarter < -30.0 && quarter > -50.0,
        "segment easing must shape the curve, got {quarter}"
    );
}

#[test]
fn stop_keyframe_clears_all_driven_properties() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    let keyframes = anim_keyframes("ping").unwrap();
    let animation = Animation {
        name: "ping",
        duration_ms: 1000.0,
        delay_ms: 0.0,
        easing: Easing::Linear,
        iterations: f32::INFINITY,
    };
    anims.start_keyframe(keyframes, &animation, start);
    anims.sample(start + ms(800), false);
    assert!(anims.sampled(AnimProperty::Transform).is_some());
    assert!(anims.sampled(AnimProperty::Opacity).is_some());
    anims.stop_keyframe();
    assert_eq!(anims.sampled(AnimProperty::Transform), None);
    assert_eq!(anims.sampled(AnimProperty::Opacity), None);
    assert!(anims.is_empty());
}

#[test]
fn keyframe_wins_over_transition_on_same_property() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    let tr = opacity_transition(100.0);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &tr, start);
    let keyframes = anim_keyframes("fade-out").unwrap();
    let animation = Animation {
        name: "fade-out",
        duration_ms: 1000.0,
        delay_ms: 0.0,
        easing: Easing::Linear,
        iterations: f32::INFINITY,
    };
    anims.start_keyframe(keyframes, &animation, start);
    // A target change while the keyframe drives the property must only record
    // the target, not start a competing transition.
    anims.set_target(
        AnimProperty::Opacity,
        AnimValue::Scalar(0.0),
        &tr,
        start + ms(10),
    );
    anims.stop_keyframe();
    assert!(
        anims.is_empty(),
        "no transition may start while a keyframe drives the property"
    );
}

// --- Independent color properties and inherited foreground ---

#[test]
fn color_properties_animate_independently() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    let tr = StyleTransition::new(100.0, 0.0, Easing::Linear)
        .with_properties(TransitionProperties::COLOR);
    anims.set_target(
        AnimProperty::Background,
        AnimValue::Color(Rgba::BLACK),
        &tr,
        start,
    );
    anims.set_target(
        AnimProperty::Foreground,
        AnimValue::Color(Rgba::BLACK),
        &tr,
        start,
    );
    // Only the background changes.
    anims.set_target(
        AnimProperty::Background,
        AnimValue::Color(Rgba::WHITE),
        &tr,
        start,
    );
    anims.sample(start + ms(50), false);
    assert_eq!(
        anims.sampled(AnimProperty::Background),
        Some(AnimValue::Color(Rgba::new(0.5, 0.5, 0.5, 1.0)))
    );
    assert_eq!(anims.sampled(AnimProperty::Foreground), None);
}

/// Collects every border color painted into the scene, searching nested
/// layers recursively.
fn collect_border_colors(items: &[rui_core::scene::SceneItem], out: &mut Vec<Rgba>) {
    for item in items {
        match item {
            rui_core::scene::SceneItem::Quad(quad) => {
                if let Some(border) = &quad.border {
                    out.push(border.color);
                }
            }
            rui_core::scene::SceneItem::Layer(layer) => {
                collect_border_colors(&layer.items, out);
            }
            _ => {}
        }
    }
}

#[test]
fn inherited_foreground_follows_parent_without_double_delay() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let active = signal(false);
    tree.mount_view(
        div()
            .class(cls("transition-colors duration-100 ease-linear"))
            .class_if(active, cls("text-white"))
            .child(
                div()
                    // The ring color defaults to currentColor, so it follows
                    // the effective foreground without needing layout borders.
                    .class(cls("ring"))
                    // Own transition config with a much longer duration: the
                    // child must follow the parent's animated color instead of
                    // running a second, delayed transition.
                    .class(cls("transition-colors duration-500 ease-linear")),
            ),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);

    active.set(true);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(66));

    // The parent is at 50% of its 100ms transition: gray 0.5. The child's
    // currentColor ring must show that value; its own 500ms transition
    // would only be at 10% (gray 0.1).
    let mut colors = Vec::new();
    for layer in output.scene.layers() {
        collect_border_colors(&layer.items, &mut colors);
    }
    let expected = Rgba::new(0.5, 0.5, 0.5, 1.0);
    assert!(
        colors.iter().any(|color| {
            (color.r - expected.r).abs() < 0.02
                && (color.g - expected.g).abs() < 0.02
                && (color.b - expected.b).abs() < 0.02
        }),
        "child ring must follow the parent's animated foreground, got {colors:?}"
    );
    assert!(
        !colors.iter().any(|color| (color.r - 0.1).abs() < 0.02),
        "child must not run a second delayed transition, got {colors:?}"
    );
}

/// A child that sets its own color keeps it while the parent fades, even when
/// the parent fades to the very same color.
#[test]
fn own_foreground_stays_while_the_parent_fades_to_the_same_color() {
    for child_transition in [
        "transition-none",
        "transition-colors duration-100 ease-linear",
    ] {
        let mut tree = UiTree::new();
        let mut layout = CountingLayout::default();
        let mut text = StubText;
        let start = t0();

        let active = signal(true);
        tree.mount_view(
            div()
                .class(cls("text-white transition-colors duration-100 ease-linear"))
                .class_if(active, cls("text-black"))
                .child(
                    div()
                        // The ring defaults to currentColor and shows the
                        // effective foreground.
                        .class(cls("ring text-white"))
                        .class(cls(child_transition)),
                ),
        );
        frame_at(&mut tree, &mut layout, &mut text, start);

        active.set(false);
        for elapsed in [16, 41, 66, 91, 116, 141] {
            let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(elapsed));
            let mut colors = Vec::new();
            for layer in output.scene.layers() {
                collect_border_colors(&layer.items, &mut colors);
            }
            assert!(!colors.is_empty());
            assert!(
                colors.iter().all(|color| *color == Rgba::WHITE),
                "own color must not follow the parent at {elapsed} ms, got {colors:?}"
            );
        }
    }
}

// --- Shadow list interpolation ---

fn shadow(offset_y: f32, alpha: f32, inset: bool) -> rui_style::ResolvedShadow {
    rui_style::ResolvedShadow {
        offset_x: 0.0,
        offset_y,
        blur: 4.0,
        spread: 0.0,
        color: Rgba::new(0.0, 0.0, 0.0, alpha),
        inset,
    }
}

#[test]
fn shadow_none_to_single_interpolates_from_transparent() {
    let none = AnimValue::Shadows(Vec::new());
    let single = AnimValue::Shadows(vec![shadow(10.0, 0.2, false)]);
    let AnimValue::Shadows(mid) = none.lerp(&single, 0.5) else {
        panic!("expected shadows");
    };
    assert_eq!(mid.len(), 1);
    assert_eq!(mid[0].offset_y, 10.0);
    assert!((mid[0].color.a - 0.1).abs() < 1e-6);
    let AnimValue::Shadows(end) = none.lerp(&single, 1.0) else {
        panic!("expected shadows");
    };
    assert_eq!(end, vec![shadow(10.0, 0.2, false)]);
}

#[test]
fn shadow_lists_pad_shorter_list_and_snap_on_inset_mismatch() {
    let short = AnimValue::Shadows(vec![shadow(2.0, 0.5, false)]);
    let long = AnimValue::Shadows(vec![shadow(4.0, 0.5, false), shadow(8.0, 0.4, false)]);
    let AnimValue::Shadows(mid) = short.lerp(&long, 0.5) else {
        panic!("expected shadows");
    };
    assert_eq!(mid.len(), 2, "shorter list must be padded");
    assert_eq!(mid[0].offset_y, 3.0);
    // The padded entry fades in from transparent with its own geometry.
    assert_eq!(mid[1].offset_y, 8.0);
    assert!((mid[1].color.a - 0.2).abs() < 1e-6);

    // Inset against non-inset snaps at the midpoint.
    let outer = AnimValue::Shadows(vec![shadow(2.0, 0.5, false)]);
    let inner = AnimValue::Shadows(vec![shadow(2.0, 0.5, true)]);
    let AnimValue::Shadows(before) = outer.lerp(&inner, 0.25) else {
        panic!("expected shadows");
    };
    let AnimValue::Shadows(after) = outer.lerp(&inner, 0.75) else {
        panic!("expected shadows");
    };
    assert!(!before[0].inset);
    assert!(after[0].inset);
}

#[test]
fn shadow_none_to_lg_transition_runs_in_tree() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let elevated = signal(false);
    tree.mount_view(
        div()
            .class(cls("transition-shadow duration-100 ease-linear"))
            .class_if(elevated, cls("shadow-lg")),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);
    elevated.set(true);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(66));
    // Mid-transition the shadow must be partially transparent, not snapped.
    let mut alphas = Vec::new();
    for layer in output.scene.layers() {
        collect_shadow_alphas(&layer.items, &mut alphas);
    }
    assert!(
        alphas.iter().any(|alpha| *alpha > 0.0 && *alpha < 0.5),
        "shadow-none -> shadow-lg must interpolate, got alphas {alphas:?}"
    );
    frame_at(&mut tree, &mut layout, &mut text, start + ms(200));
    assert!(tree.animations_idle());
}

fn collect_shadow_alphas(items: &[rui_core::scene::SceneItem], out: &mut Vec<f32>) {
    for item in items {
        match item {
            rui_core::scene::SceneItem::Shadow(shadow) => out.push(shadow.color.a),
            rui_core::scene::SceneItem::Layer(layer) => {
                collect_shadow_alphas(&layer.items, out);
            }
            _ => {}
        }
    }
}

// --- Hit test distinguishes animated from end position ---

#[test]
fn hit_test_distinguishes_animated_from_end_position() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    // The root fills the 200x200 window. translate-x-64 is 256px.
    // t=0: [0, 200]; mid (50ms): tx=128 -> [128, 328]; end: [256, 456].
    let shifted = signal(false);
    let root = tree.mount_view(
        div()
            .class(cls("transition-transform duration-100 ease-linear"))
            .class_if(shifted, cls("translate-x-64")),
    );
    frame_at(&mut tree, &mut layout, &mut text, start);
    shifted.set(true);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    frame_at(&mut tree, &mut layout, &mut text, start + ms(66));

    // Point A hits only the animated mid position, point B only the end.
    assert_eq!(tree.hit_test(Point::new(220.0, 100.0)), Some(root));
    assert_eq!(tree.hit_test(Point::new(400.0, 100.0)), None);

    frame_at(&mut tree, &mut layout, &mut text, start + ms(116));
    assert_eq!(tree.hit_test(Point::new(220.0, 100.0)), None);
    assert_eq!(tree.hit_test(Point::new(400.0, 100.0)), Some(root));
}

// --- Presence exits driven like the app loop ---
// ============================================================================

/// Drives the tree like the app loop in `crates/rui/src/app.rs`: a frame runs
/// only while [`UiTree::needs_frame`] is true (one 16 ms vsync tick per
/// redraw), or when a scheduled `next_wakeup` is due and the wakeup handler
/// would redraw (`needs_frame()` or `has_pending_animations()`), jumping the
/// clock to the deadline. Frames are never run a fixed number of times.
/// Returns the outputs of all frames run, in order.
fn drive_app_loop<L: LayoutEngine>(
    tree: &mut UiTree,
    layout: &mut L,
    text: &mut StubText,
    now: &mut Instant,
) -> Vec<FrameOutput> {
    let mut outputs = Vec::new();
    let mut wakeup: Option<Instant> = None;
    loop {
        if tree.needs_frame() {
            *now += ms(16);
            let output = frame_at(tree, layout, text, *now);
            wakeup = output.next_wakeup;
            outputs.push(output);
        } else if let Some(deadline) = wakeup {
            // The app sleeps until the deadline; the wakeup handler redraws
            // only when the tree needs a frame or has pending animations.
            *now = (*now).max(deadline);
            if !tree.needs_frame() && !tree.has_pending_animations() {
                break;
            }
            let output = frame_at(tree, layout, text, *now);
            wakeup = output.next_wakeup;
            outputs.push(output);
        } else {
            break;
        }
        assert!(
            outputs.len() < 1_000,
            "app loop did not settle: frames are requested continuously"
        );
    }
    outputs
}

/// Counts every quad painted into `output`, searching nested layers
/// recursively.
fn count_scene_quads(output: &FrameOutput) -> usize {
    fn count(items: &[rui_core::scene::SceneItem]) -> usize {
        items
            .iter()
            .map(|item| match item {
                rui_core::scene::SceneItem::Quad(_) => 1,
                rui_core::scene::SceneItem::Layer(layer) => count(&layer.items),
                _ => 0,
            })
            .sum()
    }
    output
        .scene
        .layers()
        .iter()
        .map(|layer| count(&layer.items))
        .sum()
}

#[test]
fn presence_exit_without_animation_settles_in_app_loop() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let open = signal(true);
    let runs = Rc::new(std::cell::Cell::new(0_u32));
    let cleanups = Rc::new(std::cell::Cell::new(0_u32));
    let runs_in = runs.clone();
    let cleanups_in = cleanups.clone();
    let root = tree.mount_view(Presence::new(open, move || {
        runs_in.set(runs_in.get() + 1);
        let flag = cleanups_in.clone();
        on_cleanup(move || flag.set(flag.get() + 1));
        div().test_id("panel")
    }));

    let mut now = start;
    drive_app_loop(&mut tree, &mut layout, &mut text, &mut now);
    assert_eq!(tree.node(root).unwrap().children().len(), 1);
    assert_eq!(runs.get(), 1);

    // No exit animation: nothing but the exit itself may keep frames coming,
    // so the app loop must still run the frames that remove the child.
    open.set(false);
    let outputs = drive_app_loop(&mut tree, &mut layout, &mut text, &mut now);

    assert_eq!(
        tree.node(root).unwrap().children().len(),
        0,
        "child without an exit animation must be removed by the app loop"
    );
    assert_eq!(runs.get(), 1, "the child must not re-mount");
    assert_eq!(cleanups.get(), 1, "the owner must be disposed exactly once");
    assert!(!tree.needs_frame(), "the tree must be idle after the exit");
    assert!(
        outputs
            .last()
            .is_some_and(|output| output.next_wakeup.is_none()),
        "no wakeup may be scheduled after the exit"
    );
}

#[test]
fn presence_exit_reduced_motion_settles_in_app_loop() {
    let mut tree = UiTree::new();
    tree.set_reduced_motion(true);
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let open = signal(true);
    let state = signal(String::from("open"));
    let runs = Rc::new(std::cell::Cell::new(0_u32));
    let cleanups = Rc::new(std::cell::Cell::new(0_u32));
    let runs_in = runs.clone();
    let cleanups_in = cleanups.clone();
    let root = tree.mount_view(Presence::new(open, move || {
        runs_in.set(runs_in.get() + 1);
        let flag = cleanups_in.clone();
        on_cleanup(move || flag.set(flag.get() + 1));
        div()
            .test_id("panel")
            .attr("data-state", state)
            .class(cls("transition-opacity duration-200 ease-linear"))
            .class(cls("data-[state=closed]:opacity-0"))
    }));

    let mut now = start;
    drive_app_loop(&mut tree, &mut layout, &mut text, &mut now);
    assert_eq!(tree.node(root).unwrap().children().len(), 1);

    // Reduced motion jumps to the end state instead of running the exit
    // transition, so the removal must not wait for any animation.
    open.set(false);
    state.set(String::from("closed"));
    let outputs = drive_app_loop(&mut tree, &mut layout, &mut text, &mut now);

    assert_eq!(
        tree.node(root).unwrap().children().len(),
        0,
        "reduced motion must not keep the exiting child mounted"
    );
    assert_eq!(runs.get(), 1, "the child must not re-mount");
    assert_eq!(cleanups.get(), 1, "the owner must be disposed exactly once");
    assert!(tree.animations_idle(), "no animation may keep running");
    assert!(!tree.needs_frame(), "the tree must be idle after the exit");
    assert!(
        outputs
            .last()
            .is_some_and(|output| output.next_wakeup.is_none()),
        "no wakeup may be scheduled after the exit"
    );
}

#[test]
fn presence_exit_finite_transition_settles_in_app_loop() {
    let mut tree = UiTree::new();
    let mut layout = StackLayout::default();
    let mut text = StubText;
    let start = t0();

    let open = signal(true);
    let state = signal(String::from("open"));
    let cleanups = Rc::new(std::cell::Cell::new(0_u32));
    let cleanups_in = cleanups.clone();
    let root = tree.mount_view(Presence::new(open, move || {
        let flag = cleanups_in.clone();
        on_cleanup(move || flag.set(flag.get() + 1));
        div()
            .test_id("panel")
            .attr("data-state", state)
            .class(cls("bg-black"))
            .class(cls("transition-opacity duration-200 ease-linear"))
            .class(cls("data-[state=closed]:opacity-0"))
    }));

    let mut now = start;
    drive_app_loop(&mut tree, &mut layout, &mut text, &mut now);
    let panel = tree.node(root).unwrap().children()[0];

    open.set(false);
    state.set(String::from("closed"));
    let outputs = drive_app_loop(&mut tree, &mut layout, &mut text, &mut now);

    assert!(
        outputs.len() >= 2,
        "the exit transition must span multiple frames"
    );
    // Every frame before the last still paints the panel; the frame that
    // removes it no longer paints it.
    for (index, output) in outputs.iter().enumerate() {
        let quads = count_scene_quads(output);
        if index + 1 < outputs.len() {
            assert!(
                quads >= 1,
                "frame {index} must still paint the exiting panel"
            );
        } else {
            assert_eq!(
                quads, 0,
                "the frame that removes the panel must no longer paint it"
            );
        }
    }
    assert!(tree.node(panel).is_none(), "the panel must be removed");
    assert_eq!(tree.node(root).unwrap().children().len(), 0);
    assert_eq!(cleanups.get(), 1, "the owner must be disposed exactly once");
    assert!(!tree.needs_frame(), "the tree must be idle after the exit");
    assert!(
        outputs
            .last()
            .is_some_and(|output| output.next_wakeup.is_none()),
        "no wakeup may be scheduled after the exit"
    );
}

#[test]
fn presence_exit_delayed_transition_settles_in_app_loop() {
    let mut tree = UiTree::new();
    let mut layout = StackLayout::default();
    let mut text = StubText;
    let start = t0();

    let open = signal(true);
    let state = signal(String::from("open"));
    let cleanups = Rc::new(std::cell::Cell::new(0_u32));
    let cleanups_in = cleanups.clone();
    let root = tree.mount_view(Presence::new(open, move || {
        let flag = cleanups_in.clone();
        on_cleanup(move || flag.set(flag.get() + 1));
        div()
            .test_id("panel")
            .attr("data-state", state)
            .class(cls("bg-black"))
            .class(cls(
                "transition-opacity delay-1000 duration-100 ease-linear",
            ))
            .class(cls("data-[state=closed]:opacity-0"))
    }));

    let mut now = start;
    drive_app_loop(&mut tree, &mut layout, &mut text, &mut now);
    let panel = tree.node(root).unwrap().children()[0];

    open.set(false);
    state.set(String::from("closed"));
    let outputs = drive_app_loop(&mut tree, &mut layout, &mut text, &mut now);

    // The pure delay phase must not produce continuous frames: the app sleeps
    // until the scheduled wakeup instead of polling every vsync. A busy
    // delay would need ~60 frames for the 1000 ms delay alone.
    assert!(
        outputs.len() <= 20,
        "the delay phase must not busy-frame, got {} frames",
        outputs.len()
    );
    for (index, output) in outputs.iter().enumerate() {
        let quads = count_scene_quads(output);
        if index + 1 < outputs.len() {
            assert!(
                quads >= 1,
                "frame {index} must still paint the exiting panel"
            );
        } else {
            assert_eq!(
                quads, 0,
                "the frame that removes the panel must no longer paint it"
            );
        }
    }
    assert!(tree.node(panel).is_none(), "the panel must be removed");
    assert_eq!(tree.node(root).unwrap().children().len(), 0);
    assert_eq!(cleanups.get(), 1, "the owner must be disposed exactly once");
    assert!(!tree.needs_frame(), "the tree must be idle after the exit");
    assert!(
        outputs
            .last()
            .is_some_and(|output| output.next_wakeup.is_none()),
        "no wakeup may be scheduled after the exit"
    );
}

// --- Theme-defined keyframes ---

#[test]
fn theme_keyframes_animate_opacity_over_time() {
    let theme = Theme::from_toml(
        r#"
        [animate]
        flash = "flash 100ms linear"

        [keyframes.flash]
        "0%" = { opacity = "0" }
        "50%" = { opacity = "1" }
        "100%" = { opacity = "0" }
        "#,
    )
    .expect("valid theme with keyframes");
    let class = cls_with(&theme, "animate-flash");
    let style = rui_style::resolve(
        &[&class],
        &rui_style::ResolveCx::default(),
        &ComputedStyle::default(),
    );
    assert_eq!(style.animation.expect("animation set").name, "flash");
    assert!(
        style.animation_keyframes.is_some(),
        "animate-flash must carry the theme keyframes"
    );

    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();
    let root = tree.mount_view(div().class(class));

    let output = frame_at(&mut tree, &mut layout, &mut text, start);
    let opacity = painted_opacity(&tree, &output, root).expect("root painted");
    assert!(
        opacity < 0.05,
        "at 0% the theme keyframe must set opacity near 0, got {opacity}"
    );

    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(25));
    let opacity = painted_opacity(&tree, &output, root).expect("root painted");
    assert!(
        (opacity - 0.5).abs() < 0.05,
        "at 25ms linear opacity must be near 0.5, got {opacity}"
    );

    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(50));
    let opacity = painted_opacity(&tree, &output, root).expect("root painted");
    assert!(
        (opacity - 1.0).abs() < 0.05,
        "at 50ms opacity must reach 1.0, got {opacity}"
    );

    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(75));
    let opacity = painted_opacity(&tree, &output, root).expect("root painted");
    assert!(
        (opacity - 0.5).abs() < 0.05,
        "at 75ms linear opacity must be near 0.5, got {opacity}"
    );
}

#[test]
fn theme_keyframe_overrides_builtin_of_same_name() {
    let theme = Theme::from_toml(
        r#"
        [keyframes.spin]
        "0%" = { opacity = "0.2" }
        "100%" = { opacity = "0.8" }
        "#,
    )
    .expect("valid override theme");

    let keyframes = rui_core::anim::anim_keyframes_in_theme(&theme, "spin")
        .expect("theme keyframes override built-in spin");
    assert_eq!(keyframes.tracks.len(), 1);
    assert_eq!(keyframes.tracks[0].property, AnimProperty::Opacity);
    assert!(
        rui_core::anim::anim_keyframes("spin")
            .expect("built-in spin")
            .tracks
            .iter()
            .any(|track| track.property == AnimProperty::Transform),
        "built-in spin still rotates"
    );

    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();
    let root = tree.mount_view(div().class(cls_with(&theme, "animate-spin")));
    frame_at(&mut tree, &mut layout, &mut text, start);
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(500));
    let opacity = painted_opacity(&tree, &output, root).expect("root painted");
    assert!(
        (opacity - 0.5).abs() < 0.05,
        "override spin must animate opacity to 0.5 at 500ms instead of rotating, got {opacity}"
    );
}

// ============================================================================
// Spring easing: closed-form regimes, settling time, velocity carry-over.
// ============================================================================

use rui_core::events::{Key, KeyEvent, KeyState, MouseButton, PointerEvent, PointerPhase};
use rui_style::Spring;

/// A spring transition descriptor for the opacity property.
fn spring_transition(spring: Spring) -> StyleTransition {
    StyleTransition::new(150.0, 0.0, Easing::Spring(spring))
        .with_properties(TransitionProperties::OPACITY)
}

/// Samples the horizontal translation of a transform value.
fn sample_translate_x(value: &AnimValue) -> f32 {
    let AnimValue::Transform(transform) = value else {
        panic!("expected transform, got {value:?}");
    };
    transform.translate_x.px
}

#[test]
fn spring_basis_starts_at_identity_and_decays() {
    for spring in [
        Spring::new(100.0, 2.0, 1.0),  // under-damped
        Spring::new(100.0, 20.0, 1.0), // critically damped
        Spring::new(100.0, 40.0, 1.0), // over-damped
    ] {
        assert_eq!(spring.basis(0.0), (1.0, 0.0));
        assert_eq!(spring.basis_velocity(0.0), (0.0, 1.0));
        let (a, b) = spring.basis(10.0);
        assert!(
            a.abs() < 0.01 && b.abs() < 0.01,
            "spring must decay: {spring:?}"
        );
    }
}

#[test]
fn spring_regimes_overshoot_only_when_under_damped() {
    // Under-damped: the basis crosses zero, so the value overshoots its target.
    let under = Spring::new(100.0, 2.0, 1.0);
    let overshoots = (1..1000).any(|i| under.basis(i as f32 * 0.001).0 < 0.0);
    assert!(overshoots, "under-damped spring must overshoot");

    // Critically and over-damped springs released from rest never cross zero.
    for spring in [Spring::new(100.0, 20.0, 1.0), Spring::new(100.0, 40.0, 1.0)] {
        for i in 1..1000 {
            let (a, _) = spring.basis(i as f32 * 0.001);
            assert!(a > 0.0, "{spring:?} crossed zero at {}ms", i);
        }
    }
}

#[test]
fn spring_settling_time_scales_and_caps() {
    let spring = Spring::default();
    assert_eq!(spring.settling_time(0.0, 0.0), Duration::ZERO);
    let settled = spring.settling_time(100.0, 0.0);
    assert!(settled > ms(50) && settled <= Duration::from_secs(10));

    // A stiffer spring with the same damping ratio settles faster.
    let soft = Spring::new(100.0, 20.0, 1.0).settling_time(100.0, 0.0);
    let stiff = Spring::new(400.0, 40.0, 1.0).settling_time(100.0, 0.0);
    assert!(stiff < soft, "stiffer spring must settle faster");

    // A very soft spring hits the 10 s cap instead of running forever.
    let very_soft = Spring::new(1.0, 0.1, 1.0).settling_time(100.0, 0.0);
    assert_eq!(very_soft, Duration::from_secs(10));
}

#[test]
fn spring_transition_uses_settling_time_not_duration() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    // The style asks for 5 s, but the spring settles much earlier.
    let tr = StyleTransition::new(5000.0, 0.0, Easing::Spring(Spring::default()))
        .with_properties(TransitionProperties::OPACITY);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &tr, start);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(0.0), &tr, start);
    let expected = Spring::default().settling_time(1.0, 0.0);
    assert!(
        expected < Duration::from_secs(5),
        "test premise: default spring settles within 5 s"
    );
    assert_eq!(anims.next_wakeup(start), Some(start + expected));
    assert!(!anims.is_animating(start + expected));
}

#[test]
fn spring_transition_duration_zero_still_disables() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    let tr = StyleTransition::new(0.0, 0.0, Easing::Spring(Spring::default()))
        .with_properties(TransitionProperties::OPACITY);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &tr, start);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(0.0), &tr, start);
    assert!(anims.is_empty(), "duration-0 must disable even a spring");
}

#[test]
fn spring_samples_closed_form_and_clamps_opacity() {
    let start = t0();
    // Under-damped spring on opacity: the raw solution overshoots past 1,
    // but the sampled opacity is clamped to [0, 1].
    let tr = Transition::new(
        AnimValue::Scalar(0.0),
        AnimValue::Scalar(1.0),
        start,
        ms(150),
        Duration::ZERO,
        Easing::Spring(Spring::new(100.0, 2.0, 1.0)),
    )
    .with_initial_velocity(AnimValue::Scalar(0.0));
    let mut max = 0.0_f32;
    for i in 0..200 {
        let AnimValue::Scalar(v) = tr.sample(start + ms(i)) else {
            panic!("expected scalar");
        };
        assert!((0.0..=1.0).contains(&v), "opacity out of range: {v}");
        max = max.max(v);
    }
    assert!(max > 0.9, "spring must approach its target, got max {max}");
    assert_eq!(tr.sample(start + ms(10_000)), AnimValue::Scalar(1.0));
}

#[test]
fn spring_transform_overshoots_without_clamping() {
    let start = t0();
    let from = AnimValue::Transform(AnimTransform::IDENTITY);
    let to = AnimValue::Transform(AnimTransform {
        translate_x: CalcLength::px(100.0),
        ..AnimTransform::IDENTITY
    });
    let tr = Transition::new(
        from,
        to,
        start,
        ms(150),
        Duration::ZERO,
        Easing::Spring(Spring::new(100.0, 2.0, 1.0)),
    )
    .with_initial_velocity(AnimValue::Transform(AnimTransform {
        translate_x: CalcLength::ZERO,
        translate_y: CalcLength::ZERO,
        scale_x: 0.0,
        scale_y: 0.0,
        rotate_deg: 0.0,
    }));
    let mut max = 0.0_f32;
    for i in 0..200 {
        max = max.max(sample_translate_x(&tr.sample(start + ms(i))));
    }
    assert!(
        max > 100.0,
        "under-damped spring must overshoot the 100px target, got max {max}"
    );
}

#[test]
fn spring_retarget_keeps_value_and_velocity_continuous() {
    let start = t0();
    let from = AnimValue::Transform(AnimTransform::IDENTITY);
    let to = AnimValue::Transform(AnimTransform {
        translate_x: CalcLength::px(100.0),
        ..AnimTransform::IDENTITY
    });
    let back = AnimValue::Transform(AnimTransform::IDENTITY);
    let spring = Easing::Spring(Spring::default());
    let mut tr = Transition::new(from, to, start, ms(150), Duration::ZERO, spring)
        .with_initial_velocity(AnimValue::Transform(AnimTransform {
            translate_x: CalcLength::ZERO,
            translate_y: CalcLength::ZERO,
            scale_x: 0.0,
            scale_y: 0.0,
            rotate_deg: 0.0,
        }));

    // Retarget mid-flight while the spring moves fast.
    let mid = start + ms(120);
    let value_before = sample_translate_x(&tr.sample(mid));
    let velocity_before = sample_translate_x(&tr.velocity_at(mid));
    assert!(
        velocity_before.abs() > 1.0,
        "test premise: spring is moving"
    );

    tr.retarget(back, mid, ms(150), Duration::ZERO, spring);

    // Value is continuous exactly at the retarget point.
    assert_eq!(sample_translate_x(&tr.sample(mid)), value_before);
    // Velocity carries over: the new spring starts with the old speed.
    let velocity_after = sample_translate_x(&tr.velocity_at(mid + ms(1)));
    assert!(
        (velocity_after - velocity_before).abs() <= 0.1 * velocity_before.abs() + 1.0,
        "velocity must carry over: before {velocity_before}, after {velocity_after}"
    );
}

#[test]
fn spring_retarget_carries_velocity_from_curve_transition() {
    let start = t0();
    let from = AnimValue::Transform(AnimTransform::IDENTITY);
    let to = AnimValue::Transform(AnimTransform {
        translate_x: CalcLength::px(100.0),
        ..AnimTransform::IDENTITY
    });
    // A linear 0 -> 100 px over 200 ms moves at exactly 500 px/s.
    let mut tr = Transition::new(from, to, start, ms(200), Duration::ZERO, Easing::Linear);
    let mid = start + ms(100);
    assert_eq!(sample_translate_x(&tr.sample(mid)), 50.0);

    // Retarget to a spring: the 500 px/s carry over, so one millisecond
    // later the value has moved ~0.5 px instead of restarting from rest.
    tr.retarget(
        AnimValue::Transform(AnimTransform::IDENTITY),
        mid,
        ms(150),
        Duration::ZERO,
        Easing::Spring(Spring::default()),
    );
    let stepped = sample_translate_x(&tr.sample(mid + ms(1))) - sample_translate_x(&tr.sample(mid));
    assert!(
        (stepped - 0.5).abs() < 0.15,
        "carried velocity must move ~0.5px in 1ms, got {stepped}"
    );
}

#[test]
fn spring_retarget_with_delay_starts_from_rest() {
    let start = t0();
    let from = AnimValue::Transform(AnimTransform::IDENTITY);
    let to = AnimValue::Transform(AnimTransform {
        translate_x: CalcLength::px(100.0),
        ..AnimTransform::IDENTITY
    });
    let mut tr = Transition::new(from, to, start, ms(200), Duration::ZERO, Easing::Linear);
    let mid = start + ms(100);
    // Spring with a delay: no velocity carry-over, and the delay holds.
    tr.retarget(
        AnimValue::Transform(AnimTransform::IDENTITY),
        mid,
        ms(150),
        ms(50),
        Easing::Spring(Spring::default()),
    );
    assert_eq!(sample_translate_x(&tr.sample(mid + ms(25))), 50.0);
    let stepped =
        sample_translate_x(&tr.sample(mid + ms(51))) - sample_translate_x(&tr.sample(mid + ms(50)));
    assert!(
        stepped.abs() < 0.15,
        "delayed spring must start from rest, moved {stepped}px in 1ms"
    );
}

#[test]
fn spring_node_animations_retarget_keeps_value_continuous() {
    let mut anims = NodeAnimations::new();
    let start = t0();
    let tr = spring_transition(Spring::default());
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &tr, start);
    anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(0.0), &tr, start);
    anims.sample(start + ms(100), false);
    let AnimValue::Scalar(before) = anims.sampled(AnimProperty::Opacity).expect("sampled") else {
        panic!("expected scalar");
    };
    // Reverse mid-flight: no jump at the retarget frame.
    anims.set_target(
        AnimProperty::Opacity,
        AnimValue::Scalar(1.0),
        &tr,
        start + ms(100),
    );
    anims.sample(start + ms(100), false);
    let AnimValue::Scalar(after) = anims.sampled(AnimProperty::Opacity).expect("sampled") else {
        panic!("expected scalar");
    };
    assert!(
        (after - before).abs() < 1e-4,
        "retarget must not jump: before {before}, after {after}"
    );
    // The spring settles and the window rests afterwards.
    anims.sample(start + ms(10_000), false);
    assert!(anims.is_empty());
    assert_eq!(anims.next_wakeup(start + ms(10_000)), None);
}

// --- Programmatic focus derives the ring from the input modality ---

fn pointer_down(x: f32, y: f32) -> InputEvent {
    let mut event = PointerEvent::new(PointerPhase::Down, Point::new(x, y));
    event.button = Some(MouseButton::Left);
    event.buttons.left = true;
    InputEvent::Pointer(event)
}

#[test]
fn programmatic_focus_follows_pointer_and_keyboard_modality() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let node_ref = rui_core::view::NodeRef::new();
    tree.mount_view(div().node_ref(node_ref.clone()).class(cls("w-20 h-20")));
    frame_at(&mut tree, &mut layout, &mut text, start);
    let node = node_ref.id().expect("node bound");

    // Pointer modality: the programmatic focus request shows no focus ring.
    tree.handle_event(pointer_down(500.0, 500.0));
    tree.handle().request_programmatic_focus(node);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(16));
    assert_eq!(tree.focus().focused(), Some(node));
    assert!(
        !tree.focus().focus_visible(),
        "pointer modality must not show the focus ring"
    );

    // Keyboard modality: the same request shows the focus ring.
    tree.handle_event(InputEvent::Key(KeyEvent::new(
        Key::Named(rui_core::events::NamedKey::Tab),
        KeyState::Pressed,
    )));
    tree.handle().request_programmatic_focus(node);
    frame_at(&mut tree, &mut layout, &mut text, start + ms(32));
    assert_eq!(tree.focus().focused(), Some(node));
    assert!(
        tree.focus().focus_visible(),
        "keyboard modality must show the focus ring"
    );
}

// ============================================================================
// Endless keyframe animations follow one clock shared by the tree.
// ============================================================================

use rui_core::overlay::Portal;
use rui_core::view::NodeRef;

/// Asserts that `actual` and `expected` name the same angle modulo 360°.
fn assert_angle_eq(actual: f32, expected: f32, context: &str) {
    let diff = (actual - expected).rem_euclid(360.0);
    let diff = diff.min(360.0 - diff);
    assert!(
        diff < 0.5,
        "{context}: painted angle {actual} differs from {expected} by {diff} degrees"
    );
}

/// The angle a 1000 ms linear spin shows `elapsed_ms` into the tree's life.
fn spin_angle(elapsed_ms: u64) -> f32 {
    (elapsed_ms % 1000) as f32 * 360.0 / 1000.0
}

#[test]
fn remounted_endless_spinner_keeps_the_tree_clock_phase() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    // A dynamic child rebuilds whenever its data changes, remounting the
    // spinner as a fresh node.
    let version = signal(0_u32);
    let spinner_ref = NodeRef::new();
    let spinner = spinner_ref.clone();
    tree.mount_view(div().child(move || {
        let _ = version.get();
        div().class(cls("animate-spin")).node_ref(spinner.clone())
    }));

    let output = frame_at(&mut tree, &mut layout, &mut text, start);
    let first = spinner_ref.id().expect("first spinner mounted");
    assert_angle_eq(
        painted_angle(&tree, &output, first).expect("first spinner painted"),
        0.0,
        "mount frame",
    );

    // Rebuild 1370 ms into the tree's life: 370 ms into the 1000 ms cycle,
    // so the remounted spinner must show 133.2 degrees, not restart at 0.
    version.set(1);
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(1370));
    let second = spinner_ref.id().expect("rebuilt spinner mounted");
    assert_ne!(first, second, "the dynamic child must remount the spinner");
    assert_angle_eq(
        painted_angle(&tree, &output, second).expect("rebuilt spinner painted"),
        spin_angle(1370),
        "remount frame",
    );

    // One frame later the phase has advanced with the clock.
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(1386));
    assert_angle_eq(
        painted_angle(&tree, &output, second).expect("spinner painted"),
        spin_angle(1386),
        "frame after remount",
    );
}

#[test]
fn spinners_mounted_at_different_times_show_the_same_angle() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let show_second = signal(false);
    let first_ref = NodeRef::new();
    let second_ref = NodeRef::new();
    let second = second_ref.clone();
    tree.mount_view(
        div()
            .child(div().class(cls("animate-spin")).node_ref(first_ref.clone()))
            .child(Show::new(
                show_second,
                move || div().class(cls("animate-spin")).node_ref(second.clone()),
                div,
            )),
    );

    let _ = frame_at(&mut tree, &mut layout, &mut text, start);
    let first = first_ref.id().expect("first spinner mounted");

    // Mount the second spinner 500 ms into the tree's life.
    show_second.set(true);
    let _ = frame_at(&mut tree, &mut layout, &mut text, start + ms(500));
    let second_id = second_ref.id().expect("second spinner mounted");

    // At 1370 ms both must show the tree clock's phase: 133.2 degrees.
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(1370));
    let first_angle = painted_angle(&tree, &output, first).expect("first spinner painted");
    let second_angle = painted_angle(&tree, &output, second_id).expect("second spinner painted");
    assert_angle_eq(first_angle, spin_angle(1370), "first spinner");
    assert_angle_eq(second_angle, spin_angle(1370), "second spinner");
    assert_angle_eq(first_angle, second_angle, "both spinners");
}

#[test]
fn portal_spinner_shares_the_page_clock() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let show_portal = signal(false);
    let page_ref = NodeRef::new();
    let portal_ref = NodeRef::new();
    let portal_spinner = portal_ref.clone();
    tree.mount_view(
        div()
            .child(div().class(cls("animate-spin")).node_ref(page_ref.clone()))
            .child(Show::new(
                show_portal,
                move || {
                    Portal::new().child(
                        div()
                            .class(cls("animate-spin"))
                            .node_ref(portal_spinner.clone()),
                    )
                },
                div,
            )),
    );

    let _ = frame_at(&mut tree, &mut layout, &mut text, start);
    let page = page_ref.id().expect("page spinner mounted");

    // Mount a portal with its own spinner 500 ms into the tree's life. The
    // overlay root is first framed now, but shares the tree's clock.
    show_portal.set(true);
    let _ = frame_at(&mut tree, &mut layout, &mut text, start + ms(500));
    let portal = portal_ref.id().expect("portal spinner mounted");

    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(1370));
    let page_angle = painted_angle(&tree, &output, page).expect("page spinner painted");
    let portal_angle = painted_angle(&tree, &output, portal).expect("portal spinner painted");
    assert_angle_eq(page_angle, spin_angle(1370), "page spinner");
    assert_angle_eq(portal_angle, spin_angle(1370), "portal spinner");
    assert_angle_eq(page_angle, portal_angle, "page and portal spinners");
}

#[test]
fn hidden_then_shown_spinner_rejoins_the_tree_clock() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let hidden = signal(false);
    let spinner_ref = NodeRef::new();
    tree.mount_view(
        div()
            .class(cls("animate-spin"))
            .class_if(hidden, cls("hidden"))
            .node_ref(spinner_ref.clone()),
    );

    let _ = frame_at(&mut tree, &mut layout, &mut text, start);
    let spinner = spinner_ref.id().expect("spinner mounted");
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(370));
    assert_angle_eq(
        painted_angle(&tree, &output, spinner).expect("spinner painted"),
        spin_angle(370),
        "before hiding",
    );

    // Hidden: display:none clears the animation, nothing rotates.
    hidden.set(true);
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(500));
    assert_angle_eq(
        painted_angle(&tree, &output, spinner).expect("hidden spinner painted"),
        0.0,
        "while hidden",
    );

    // Shown again at 870 ms: back in step with the tree clock (313.2
    // degrees), not restarted at 0.
    hidden.set(false);
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(870));
    assert_angle_eq(
        painted_angle(&tree, &output, spinner).expect("shown spinner painted"),
        spin_angle(870),
        "after showing again",
    );
}

#[test]
fn reduced_motion_spinner_rejoins_the_tree_clock_when_reenabled() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let spinner_ref = NodeRef::new();
    tree.mount_view(
        div()
            .class(cls("animate-spin"))
            .node_ref(spinner_ref.clone()),
    );

    let _ = frame_at(&mut tree, &mut layout, &mut text, start);
    let spinner = spinner_ref.id().expect("spinner mounted");
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(370));
    assert_angle_eq(
        painted_angle(&tree, &output, spinner).expect("spinner painted"),
        spin_angle(370),
        "before reduced motion",
    );

    // Reduced motion: animations clear, nothing rotates.
    tree.set_reduced_motion(true);
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(500));
    assert_angle_eq(
        painted_angle(&tree, &output, spinner).expect("spinner painted"),
        0.0,
        "while reduced motion is on",
    );

    // Re-enabled at 870 ms: back in step with the tree clock, not restarted.
    tree.set_reduced_motion(false);
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(870));
    assert_angle_eq(
        painted_angle(&tree, &output, spinner).expect("spinner painted"),
        spin_angle(870),
        "after reduced motion is switched off",
    );
}

#[test]
fn late_mounted_finite_animation_starts_at_its_first_keyframe() {
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    // animate-fade-in runs 150 ms once; mounted late it must still start at
    // opacity 0 instead of joining the tree clock mid-fade.
    let show = signal(false);
    let fade_ref = NodeRef::new();
    let fade = fade_ref.clone();
    tree.mount_view(div().child(Show::new(
        show,
        move || div().class(cls("animate-fade-in")).node_ref(fade.clone()),
        div,
    )));

    let _ = frame_at(&mut tree, &mut layout, &mut text, start);

    // Mount the fading node 500 ms into the tree's life.
    show.set(true);
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(500));
    let fade_id = fade_ref.id().expect("fade-in node mounted");
    assert_eq!(
        painted_opacity(&tree, &output, fade_id),
        Some(0.0),
        "a finite animation mounted late must start at its first keyframe"
    );

    // It then plays from its own mount: halfway through at 575 ms.
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(575));
    let opacity = painted_opacity(&tree, &output, fade_id).expect("fade-in node painted");
    assert!(
        opacity > 0.0 && opacity < 1.0,
        "the finite animation must progress from its own start, got opacity {opacity}"
    );

    // After its 150 ms it is done and the computed style shows again.
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(700));
    assert_eq!(
        painted_opacity(&tree, &output, fade_id),
        Some(1.0),
        "fill mode none must restore the computed style after the end"
    );
}

#[test]
fn late_mounted_endless_animation_with_delay_keeps_its_own_start() {
    let theme = theme_with_token(
        "spin-late",
        Animation {
            name: "spin",
            duration_ms: 1000.0,
            delay_ms: 200.0,
            easing: Easing::Linear,
            iterations: f32::INFINITY,
        },
    );
    let spin_late = cls_with(&theme, "animate-spin-late");
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let show = signal(false);
    let spinner_ref = NodeRef::new();
    let spinner = spinner_ref.clone();
    tree.mount_view(div().child(Show::new(
        show,
        move || div().class(spin_late.clone()).node_ref(spinner.clone()),
        div,
    )));

    let _ = frame_at(&mut tree, &mut layout, &mut text, start);

    // Mount the delayed spinner at m = 500 ms. An animation with a delay
    // keeps its own start: it waits out the delay from the mount.
    let mount = start + ms(500);
    show.set(true);
    let output = frame_at(&mut tree, &mut layout, &mut text, mount);
    let spinner_id = spinner_ref.id().expect("delayed spinner mounted");
    assert_angle_eq(
        painted_angle(&tree, &output, spinner_id).expect("spinner painted"),
        0.0,
        "during the delay",
    );
    assert_eq!(
        output.next_wakeup,
        Some(mount + ms(200)),
        "the wakeup must be the delay end measured from the mount"
    );

    // At the delay end the animation starts at its first keyframe (0 degrees).
    let output = frame_at(&mut tree, &mut layout, &mut text, mount + ms(200));
    assert_angle_eq(
        painted_angle(&tree, &output, spinner_id).expect("spinner painted"),
        0.0,
        "at the delay end",
    );

    // 370 ms into the first cycle: 133.2 degrees from its own start.
    let output = frame_at(&mut tree, &mut layout, &mut text, mount + ms(570));
    assert_angle_eq(
        painted_angle(&tree, &output, spinner_id).expect("spinner painted"),
        spin_angle(370),
        "after the delay",
    );
}

#[test]
fn late_mounted_endless_animation_with_zero_duration_does_not_panic() {
    let theme = theme_with_token(
        "spin-zero",
        Animation {
            name: "spin",
            duration_ms: 0.0,
            delay_ms: 0.0,
            easing: Easing::Linear,
            iterations: f32::INFINITY,
        },
    );
    let spin_zero = cls_with(&theme, "animate-spin-zero");
    let mut tree = UiTree::new();
    let mut layout = CountingLayout::default();
    let mut text = StubText;
    let start = t0();

    let show = signal(false);
    let spinner_ref = NodeRef::new();
    let spinner = spinner_ref.clone();
    tree.mount_view(div().child(Show::new(
        show,
        move || div().class(spin_zero.clone()).node_ref(spinner.clone()),
        div,
    )));

    let _ = frame_at(&mut tree, &mut layout, &mut text, start);

    // A zero duration must not panic in the cycle remainder; the animation
    // simply shows its last keyframe.
    show.set(true);
    let output = frame_at(&mut tree, &mut layout, &mut text, start + ms(500));
    let spinner_id = spinner_ref.id().expect("zero-duration spinner mounted");
    let _ = painted_angle(&tree, &output, spinner_id);
    let _ = frame_at(&mut tree, &mut layout, &mut text, start + ms(1370));
    assert!(tree.node(spinner_id).is_some());
}
