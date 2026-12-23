//! Changes during a running animation: a frame that only animates skips work,
//! and a frame that also changes something must not.

use std::time::{Duration, Instant};

use rui::access::AccessRole;
use rui::events::Event;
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
}

fn ring() -> impl View {
    div().class(tw!("size-8 shrink-0 animate-spin border-2 border-zinc-900"))
}

#[test]
fn an_animation_frame_reports_no_accessibility_change() {
    let mut stage = Stage::new(div().child(ring()).child(text("still")));
    for _ in 0..5 {
        let output = stage.frame();
        assert!(output.a11y.is_empty(), "{:?}", output.a11y);
        assert!(stage.tree.needs_frame(), "the ring keeps turning");
    }
}

#[test]
fn a_label_changed_during_an_animation_is_published() {
    let label = signal(String::from("before"));
    let mut stage = Stage::new(
        div()
            .child(ring())
            .child(div().role(AccessRole::Button).label(move || label.get())),
    );
    assert!(stage.frame().a11y.is_empty());
    label.set(String::from("after"));
    let output = stage.frame();
    assert!(
        output
            .a11y
            .nodes
            .iter()
            .any(|node| node.label.as_deref() == Some("after")),
        "{:?}",
        output.a11y
    );
    assert!(stage.frame().a11y.is_empty());
}

#[test]
fn scrolling_during_an_animation_moves_accessibility_nodes() {
    let list = NodeRef::new();
    let mut stage = Stage::new(
        div().child(ring()).child(
            div()
                .class(tw!("h-20 w-40 overflow-y-auto"))
                .node_ref(list.clone())
                .child(div().class(tw!("h-40")).child(text("inside"))),
        ),
    );
    assert!(stage.frame().a11y.is_empty());
    let id = list.id().expect("mounted list");
    stage.tree.handle().scroll_to(id, Point::new(0.0, 30.0));
    let output = stage.frame();
    assert!(!output.a11y.moved.is_empty(), "{:?}", output.a11y);
}

#[test]
fn a_resize_during_an_animation_reaches_its_handler() {
    let wide = signal(false);
    let resized = signal(0_u32);
    let mut stage = Stage::new(
        div().child(ring()).child(
            div()
                .class(move || {
                    if wide.get() {
                        tw!("h-4 w-40")
                    } else {
                        tw!("h-4 w-20")
                    }
                })
                .on(Event::Resize, move |_| resized.update(|count| *count += 1)),
        ),
    );
    let before = resized.get_untracked();
    stage.frame();
    assert_eq!(resized.get_untracked(), before);
    wide.set(true);
    stage.frame();
    assert_eq!(resized.get_untracked(), before + 1);
}

#[test]
fn a_transition_starts_while_another_animation_runs() {
    let solid = signal(true);
    let mut stage = Stage::new(
        div()
            .child(div().class(move || {
                if solid.get() {
                    tw!("size-8 bg-black opacity-100 transition-opacity duration-200")
                } else {
                    tw!("size-8 bg-black opacity-0 transition-opacity duration-200")
                }
            }))
            .child(ring()),
    );
    let still = stage.frame().scene;
    solid.set(false);
    stage.frame();
    let mut scenes = vec![still];
    for _ in 0..3 {
        stage.now += Duration::from_millis(30);
        scenes.push(stage.frame().scene);
    }
    let opacity = |scene: &rui::scene::Scene| {
        fn lowest(layer: &rui::scene::Layer) -> f32 {
            layer
                .items
                .iter()
                .fold(layer.opacity, |low, item| match item {
                    rui::scene::SceneItem::Layer(child) => low.min(lowest(child)),
                    _ => low,
                })
        }
        scene.layers().iter().map(lowest).fold(1.0, f32::min)
    };
    let values: Vec<f32> = scenes.iter().map(opacity).collect();
    assert!(
        values.windows(2).all(|pair| pair[1] < pair[0]),
        "the transition must advance: {values:?}"
    );
}
