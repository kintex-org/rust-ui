//! Compares frames that redraw only what changed with full redraws, pixel by
//! pixel, through the real layout, text, and render pipeline.

use std::time::{Duration, Instant};

use rui::core::view::For;
use rui::prelude::*;
use rui::render::wgpu::{
    BufferDescriptor, BufferUsages, CommandEncoderDescriptor, Extent3d, MapMode, PollType,
    TexelCopyBufferInfo, TexelCopyBufferLayout, TextureDescriptor, TextureDimension, TextureFormat,
    TextureUsages, TextureViewDescriptor,
};
use rui::render::{ExternalTarget, GpuContext, ImageLoadingMode, WgpuRenderer};
use rui::tree::UiTree;
use rui::view::{NodeRef, Show};
use rui::{ColorScheme, FrameServices, Point, Size, WindowId};
use rui_layout::TaffyLayoutEngine;
use rui_text::ParleyTextSystem;

/// Window whose frames build on each other.
const PARTIAL: WindowId = WindowId(1);

struct Stage {
    tree: UiTree,
    layout: TaffyLayoutEngine,
    text: ParleyTextSystem,
    renderer: WgpuRenderer,
    size: Size,
    scale: f32,
    start: Instant,
    /// The next window id for a full redraw; a new window has no history.
    fresh: u64,
    partial_frames: usize,
}

impl Stage {
    fn new(scale: f32, view: impl View) -> Option<Self> {
        let context = match GpuContext::new() {
            Ok(context) => context,
            Err(error) => {
                let required = |name| std::env::var_os(name).is_some();
                assert!(
                    !required("CI") && !required("RUI_REQUIRE_GPU"),
                    "GPU adapter required but unavailable: {error}"
                );
                eprintln!("skipping partial redraw test: {error}");
                return None;
            }
        };
        let mut renderer = WgpuRenderer::with_context(context);
        renderer.set_image_loading_mode(ImageLoadingMode::Sync);
        let mut tree = UiTree::new();
        tree.mount_view(view);
        Some(Self {
            tree,
            layout: TaffyLayoutEngine::new(),
            text: ParleyTextSystem::without_system_fonts(),
            renderer,
            size: Size::new(320.0, 240.0),
            scale,
            start: Instant::now(),
            fresh: 100,
            partial_frames: 0,
        })
    }

    /// Draws the frame at `ms` both ways, compares every pixel, and returns
    /// the share of the window the partial way redrew.
    fn frame(&mut self, ms: u64, label: &str) -> f32 {
        let now = self.start + Duration::from_millis(ms);
        let mut services = FrameServices::new(&mut self.layout, &mut self.text);
        let scene = self
            .tree
            .frame(&mut services, self.size, self.scale, now)
            .scene;
        let partial = self.draw(PARTIAL, &scene);
        let share = self.renderer.redrawn_share();
        self.fresh += 1;
        let full = self.draw(WindowId(self.fresh), &scene);
        assert_eq!(self.renderer.redrawn_share(), 1.0);
        let width = (self.size.width * self.scale).round() as usize;
        let different: Vec<usize> = (0..full.len() / 4)
            .filter(|index| full[index * 4..][..4] != partial[index * 4..][..4])
            .collect();
        if let Some(first) = different.first() {
            panic!(
                "{label} at {ms} ms, scale {}: {} pixels differ (share {share}), first at ({}, {}): full {:?}, partial {:?}",
                self.scale,
                different.len(),
                first % width,
                first / width,
                &full[first * 4..][..4],
                &partial[first * 4..][..4],
            );
        }
        if share < 1.0 {
            self.partial_frames += 1;
        }
        share
    }

    fn draw(&mut self, window: WindowId, scene: &rui::scene::Scene) -> Vec<u8> {
        // The format of most window surfaces.
        let format = TextureFormat::Bgra8Unorm;
        let width = (self.size.width * self.scale).round() as u32;
        let height = (self.size.height * self.scale).round() as u32;
        let extent = Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let device = self.renderer.device().clone();
        // A new texture every time, like a surface that rotates its images.
        let texture = device.create_texture(&TextureDescriptor {
            label: None,
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&TextureViewDescriptor::default());
        let target = ExternalTarget {
            texture: &texture,
            view: &view,
            format,
            copy_src: true,
        };
        self.renderer
            .render_window_to_texture(
                window,
                scene,
                &target,
                self.size,
                self.scale,
                &mut self.text,
            )
            .expect("render");
        let stride = (width * 4).next_multiple_of(256);
        let buffer = device.create_buffer(&BufferDescriptor {
            label: None,
            size: u64::from(stride) * u64::from(height),
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            extent,
        );
        self.renderer.queue().submit([encoder.finish()]);
        buffer.slice(..).map_async(MapMode::Read, |result| {
            result.expect("map readback");
        });
        device
            .poll(PollType::wait_indefinitely())
            .expect("poll readback");
        let mapped = buffer.slice(..).get_mapped_range().expect("mapped range");
        mapped
            .chunks(stride as usize)
            .flat_map(|row| row[..width as usize * 4].iter().copied())
            .collect()
    }
}

const SCALES: [f32; 4] = [1.0, 1.25, 1.5, 2.0];

/// Runs the view at every scale factor and checks that partial frames happen.
fn animate<V: View>(label: &str, view: impl Fn() -> V) {
    for scale in SCALES {
        let Some(mut stage) = Stage::new(scale, view()) else {
            return;
        };
        for step in 0..10 {
            stage.frame(step * 37, label);
        }
        assert!(
            stage.partial_frames >= 5,
            "{label} at scale {scale}: only {} partial frames",
            stage.partial_frames
        );
    }
}

/// Static content that exercises every kind of draw item.
fn backdrop() -> impl View {
    let mut row = div().class(tw!("flex flex-wrap gap-2 p-2"));
    for index in 0..6 {
        row = row.child(
            div()
                .class(tw!(
                    "w-20 rounded-lg border border-zinc-300 bg-linear-to-r from-sky-500 to-indigo-500 p-2 text-xs text-white shadow-lg"
                ))
                .child(text(format!("Card {index}"))),
        );
    }
    row
}

fn ring() -> impl View {
    div()
        .class(tw!(
            "size-8 shrink-0 animate-spin rounded-full border-2 border-zinc-900"
        ))
        .child(div().class(tw!("size-3 rounded-full bg-red-500")))
}

#[test]
fn a_spinner_beside_static_content() {
    animate("spinner", || {
        div()
            .class(tw!("size-full bg-white"))
            .child(ring())
            .child(backdrop())
    });
}

fn spinner_and_menu() -> impl View {
    use rui::primitives::menu;
    let item = menu::Item(
        menu::ItemProps::builder()
            .value("open")
            .label("Open")
            .child(text("Open"))
            .build(),
    );
    let menu = menu::Root(
        menu::RootProps::builder()
            .child(menu::Trigger(
                menu::TriggerProps::builder().label("Menu").build(),
            ))
            .child(menu::Content(
                menu::ContentProps::builder().child(item).build(),
            ))
            .build(),
    );
    div()
        .class(tw!("size-full bg-white"))
        .child(ring())
        .child(menu)
        .child(backdrop())
}

#[test]
fn spinner_with_closed_menu() {
    animate("closed menu", spinner_and_menu);
}

#[test]
fn keyboard_menu_focus_survives_exit_during_spin() {
    use rui::test::{HeadlessApp, Query};
    use rui::view::Presence;
    let visible = signal(true);
    let exiting = NodeRef::new();
    let node = exiting.clone();
    let root = div()
        .child(spinner_and_menu())
        .child(Presence::new(visible, move || {
            div().node_ref(node.clone()).class(move || {
                if visible.get() {
                    tw!("size-4 bg-black transition-opacity duration-150 opacity-100")
                } else {
                    tw!("size-4 bg-black transition-opacity duration-150 opacity-0")
                }
            })
        }));
    let mut app = match HeadlessApp::new(Size::new(320.0, 240.0), 1.0, root) {
        Ok(app) => app,
        Err(error) => {
            assert!(
                std::env::var_os("CI").is_none() && std::env::var_os("RUI_REQUIRE_GPU").is_none(),
                "{error}"
            );
            return;
        }
    };
    app.advance_time(Duration::from_millis(32)).unwrap();
    app.key("Tab").unwrap();
    app.key("ArrowDown").unwrap();
    assert!(app.query_one(&Query::by_name("Open")).unwrap().focused);
    let id = exiting.id().unwrap();
    visible.set(false);
    app.advance_time(Duration::from_millis(32)).unwrap();
    assert!(app.tree().node(id).is_some());
    app.advance_time(Duration::from_millis(300)).unwrap();
    assert!(app.tree().node(id).is_none());
    assert!(app.query_one(&Query::by_name("Open")).unwrap().focused);
    app.key("Escape").unwrap();
    assert!(app.query_one(&Query::by_name("Menu")).unwrap().focused);
    assert!(!app.animations_idle());
}

#[test]
fn spinner_beside_repainted_surface() {
    use rui::render::{surface_paint, wgpu};
    let id = rui::scene::SurfaceId(4512);
    let mut dark = false;
    surface_paint::register_surface_paint(
        id,
        move |cx| {
            dark = !dark;
            let color = if dark {
                wgpu::Color::BLACK
            } else {
                wgpu::Color::RED
            };
            let _pass = cx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: cx.target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            Ok(())
        },
        || {},
    );
    for scale in SCALES {
        let view = div()
            .class(tw!("size-full bg-white"))
            .child(ring())
            .child(rui::core::view::surface(id).class(tw!("size-10 shrink-0 ml-24")))
            .child(backdrop());
        let Some(mut stage) = Stage::new(scale, view) else {
            break;
        };
        for step in 0..10 {
            if step >= 5 {
                surface_paint::request_surface_repaint(id);
            }
            let share = stage.frame(step * 37, "painted surface");
            if step >= 5 {
                assert!(share < 1.0);
            }
        }
    }
    assert!(surface_paint::unregister_surface_paint(id));
}

#[test]
fn content_above_and_below_the_animation() {
    animate("overlap", || {
        div()
            .class(tw!("relative size-full bg-zinc-100"))
            .child(backdrop())
            .child(div().class(tw!("absolute left-6 top-6")).child(ring()))
            .child(div().class(tw!(
                "absolute left-8 top-8 h-10 w-24 rounded-md bg-emerald-500/50 shadow-md"
            )))
            .child(
                div()
                    .class(tw!("absolute left-4 top-10 opacity-50"))
                    .child(div().class(tw!("h-6 w-16 bg-red-500")))
                    .child(text("Faded text")),
            )
    });
}

#[test]
fn clipped_and_scrolled_animations() {
    animate("clip", || {
        div()
            .class(tw!("size-full bg-white p-3"))
            .child(
                div()
                    .class(tw!("h-14 w-16 overflow-hidden rounded-xl bg-amber-200"))
                    .child(div().class(tw!("ml-10 mt-8")).child(ring())),
            )
            .child(
                div()
                    .class(tw!(
                        "mt-2 h-20 w-40 overflow-y-auto rounded border border-zinc-400"
                    ))
                    .child(ring())
                    .child(div().class(tw!("h-60 w-10 bg-sky-500"))),
            )
            .child(backdrop())
    });
}

#[test]
fn shadows_and_blurs_reach_outside_their_node() {
    animate("effects", || {
        div()
            .class(tw!("relative size-full bg-white"))
            .child(backdrop())
            .child(div().class(tw!(
                "absolute left-20 top-20 size-10 animate-pulse rounded-lg bg-rose-500 shadow-2xl"
            )))
            .child(
                div()
                    .class(tw!("absolute left-40 top-24 blur-sm"))
                    .child(ring()),
            )
    });
}

#[test]
fn a_backdrop_blur_near_the_animation() {
    animate("backdrop blur", || {
        div()
            .class(tw!("relative size-full bg-white"))
            .child(backdrop())
            .child(div().class(tw!("absolute left-10 top-10")).child(ring()))
            .child(
                div()
                    .class(tw!(
                        "absolute left-16 top-12 h-12 w-20 rounded-lg bg-white/30 backdrop-blur-sm"
                    ))
                    .child(text("Glass")),
            )
            .child(
                div()
                    .class(tw!(
                        "absolute left-2 top-14 h-8 w-12 rounded bg-white/30 opacity-75 backdrop-blur-sm"
                    ))
                    .child(text("Pane")),
            )
    });
}

#[test]
fn moving_and_growing_animations() {
    animate("motion", || {
        div()
            .class(tw!("relative size-full bg-white"))
            .child(backdrop())
            .child(div().class(tw!(
                "absolute left-10 top-16 size-8 animate-bounce rounded-full bg-teal-500 shadow-lg"
            )))
            .child(div().class(tw!(
                "absolute left-48 top-16 size-8 animate-ping rounded-full bg-orange-500"
            )))
    });
}

#[test]
fn several_animations_at_once() {
    animate("several", || {
        let mut root = div()
            .class(tw!("relative size-full bg-white"))
            .child(backdrop());
        for class in [
            tw!("absolute left-2 top-2"),
            tw!("absolute right-2 top-2"),
            tw!("absolute bottom-2 left-2"),
            tw!("absolute bottom-2 right-2"),
            tw!("absolute left-1/2 top-1/2"),
            tw!("absolute left-1/3 top-1/3"),
        ] {
            root = root.child(div().class(class).child(ring()));
        }
        root
    });
}

#[test]
fn changes_besides_the_animation() {
    for scale in SCALES {
        let shown = signal(false);
        let label = signal(String::from("one"));
        let scroller = NodeRef::new();
        let view = div()
            .class(tw!("relative size-full bg-white dark:bg-zinc-900"))
            .child(ring())
            .child(
                div()
                    .class(tw!("text-sm text-zinc-900 dark:text-white"))
                    .child(text(label)),
            )
            .child(Show::new(
                shown,
                || {
                    div().class(tw!(
                        "absolute left-10 top-6 h-10 w-20 rounded bg-violet-500 shadow-xl"
                    ))
                },
                div,
            ))
            .child(
                div()
                    .class(tw!("h-20 w-40 overflow-y-auto"))
                    .node_ref(scroller.clone())
                    .child(backdrop())
                    .child(backdrop()),
            );
        let Some(mut stage) = Stage::new(scale, view) else {
            return;
        };
        let mut time = 0;
        let mut step = |stage: &mut Stage, label: &str| {
            for _ in 0..4 {
                time += 29;
                stage.frame(time, label);
            }
        };
        step(&mut stage, "start");
        shown.set(true);
        step(&mut stage, "node appears");
        label.set(String::from("a longer label"));
        step(&mut stage, "text changes");
        shown.set(false);
        step(&mut stage, "node disappears");
        let node = scroller.id().expect("mounted scroller");
        stage.tree.handle().scroll_to(node, Point::new(0.0, 33.0));
        step(&mut stage, "scrolled");
        stage.tree.set_color_scheme(Some(ColorScheme::Dark));
        step(&mut stage, "theme change");
        stage.size = Size::new(300.0, 260.0);
        step(&mut stage, "resize");
        stage.scale = if scale == 2.0 { 1.0 } else { 2.0 };
        step(&mut stage, "scale change");
        assert!(stage.partial_frames >= 12, "{}", stage.partial_frames);
    }
}

#[test]
fn a_small_animation_redraws_a_small_share() {
    let view = div()
        .class(tw!("size-full bg-white"))
        .child(ring())
        .child(backdrop());
    let Some(mut stage) = Stage::new(2.0, view) else {
        return;
    };
    for step in 0..3 {
        assert_eq!(stage.frame(step * 40, "warmup"), 1.0);
    }
    let share = stage.frame(160, "spinner");
    assert!(share < 0.05, "redrew {share}");
}

#[test]
fn shared_element_flight_matches_full_redraw() {
    for scale in SCALES {
        let on = signal(true);
        let cover_a = NodeRef::new();
        let cover_b = NodeRef::new();
        let a = cover_a.clone();
        let b = cover_b.clone();
        let view = div().class(tw!("flex flex-col")).child(Show::new(
            on,
            move || {
                div()
                    .class(tw!(
                        "transition-layout duration-100 ease-linear h-10 w-10 bg-red-500"
                    ))
                    .layout_id("cover")
                    .node_ref(a.clone())
            },
            move || {
                div()
                    .class(tw!("flex flex-col"))
                    .child(div().class(tw!("h-24 w-10")))
                    .child(
                        div()
                            .class(tw!(
                                "transition-layout duration-100 ease-linear h-10 w-10 bg-blue-500"
                            ))
                            .layout_id("cover")
                            .node_ref(b.clone()),
                    )
            },
        ));
        let Some(mut stage) = Stage::new(scale, view) else {
            return;
        };
        stage.frame(0, "flight mount");
        stage.frame(37, "flight rest");
        on.set(false);
        stage.frame(74, "flight start");
        stage.frame(111, "flight mid");
        stage.frame(148, "flight late");
        stage.frame(185, "flight end");
        stage.frame(222, "flight rest");
        assert!(
            stage.partial_frames >= 1,
            "flight at scale {scale}: no partial frame happened"
        );
    }
}

#[test]
fn exit_animation_matches_full_redraw() {
    for scale in SCALES {
        let items = signal(vec![1_u32, 2, 3]);
        let view = div().class(tw!("flex flex-col")).child(For::new(
            items,
            |item| *item,
            |item| {
                let row = div().class(tw!(
                    "transition-opacity duration-100 exit:opacity-0 h-10 w-10"
                ));
                let row = match item {
                    1 => row.class(tw!("bg-red-500")),
                    2 => row.class(tw!("bg-green-500")),
                    _ => row.class(tw!("bg-blue-500")),
                };
                row.child(text(format!("Row {item}")))
            },
        ));
        let Some(mut stage) = Stage::new(scale, view) else {
            return;
        };
        stage.frame(0, "exit mount");
        stage.frame(37, "exit rest");
        items.set(vec![2, 3]);
        stage.frame(74, "exit start");
        stage.frame(111, "exit mid");
        stage.frame(148, "exit late");
        stage.frame(185, "exit end");
        stage.frame(222, "exit rest");
        assert!(
            stage.partial_frames >= 1,
            "exit at scale {scale}: no partial frame happened"
        );
    }
}
