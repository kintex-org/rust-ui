//! Integration tests for the Viewport component: texture display, rounded
//! clipping, resize notifications, pointer capture, reactive surface ids, and
//! the documented request-frame path after new texture content.
//!
//! The tests drive the real chain (`view!` → tree → layout → pipeline →
//! wgpu renderer) through [`HeadlessApp`] and are skipped when no GPU adapter
//! is available, like the other headless tests.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use rui::events::{MouseButton, PointerPhase};
use rui::gpu as wgpu;
use rui::prelude::*;
use rui::test::HeadlessApp;
use rui::viewport::{Viewport, ViewportProps};
use rui::{Image, SurfaceId};

const WIDTH: f32 = 200.0;
const HEIGHT: f32 = 200.0;

fn app_with(root: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(WIDTH, HEIGHT), 1.0, root) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("viewport headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping viewport headless test: {error}");
            None
        }
    }
}

/// Returns the RGBA8 pixel at (`x`, `y`).
fn pixel(image: &Image, x: u32, y: u32) -> [u8; 4] {
    let offset = ((y * image.width + x) * 4) as usize;
    image.data[offset..offset + 4]
        .try_into()
        .expect("pixel inside image")
}

/// Creates a solid-color texture and registers it under `id`.
fn register_solid(app: &mut HeadlessApp, id: SurfaceId, width: u32, height: u32, rgba: [u8; 4]) {
    let renderer = app.renderer();
    let texture = renderer.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("viewport test surface"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..width * height {
        data.extend_from_slice(&rgba);
    }
    renderer.queue().write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    renderer
        .register_surface(id, Arc::new(texture))
        .expect("register surface");
}

#[test]
fn viewport_displays_registered_texture() {
    let Some(mut app) = app_with(view! {
        <div>
            <Viewport surface={SurfaceId(1)} class="w-[100px] h-[100px]" test_id="vp" />
        </div>
    }) else {
        return;
    };
    register_solid(&mut app, SurfaceId(1), 100, 100, [255, 0, 0, 255]);
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 50, 50),
        [255, 0, 0, 255],
        "viewport shows the registered texture"
    );
    assert_eq!(
        pixel(&image, 150, 150),
        [0, 0, 0, 0],
        "outside the viewport stays empty"
    );
}

#[test]
fn viewport_clips_to_rounded_corners() {
    let Some(mut app) = app_with(view! {
        <div>
            <Viewport
                surface={SurfaceId(2)}
                class="w-[100px] h-[100px] rounded-[40px] overflow-hidden"
                test_id="vp"
            />
        </div>
    }) else {
        return;
    };
    register_solid(&mut app, SurfaceId(2), 100, 100, [0, 128, 255, 255]);
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 50, 50),
        [0, 128, 255, 255],
        "center shows the texture"
    );
    assert_eq!(
        pixel(&image, 3, 3)[3],
        0,
        "rounded corner clips the texture"
    );
    assert_eq!(
        pixel(&image, 96, 96)[3],
        0,
        "opposite corner clips the texture too"
    );
}

#[test]
fn viewport_resize_reports_first_layout_and_changes() {
    let events: Rc<RefCell<Vec<(Size, f32)>>> = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&events);
    let class = signal(tw!("w-[100px] h-[100px]"));
    let viewport_class = class;
    let Some(mut app) = app_with(view! {
        <div>
            <Viewport
                surface={SurfaceId(3)}
                class={viewport_class}
                on:resize={move |cx: &mut EventCtx<'_>| {
                    if let Some(event) = cx.resize() {
                        record.borrow_mut().push((event.size, event.scale));
                    }
                }}
                test_id="vp"
            />
        </div>
    }) else {
        return;
    };
    register_solid(&mut app, SurfaceId(3), 100, 100, [255, 0, 0, 255]);

    let _ = app.screenshot().expect("screenshot");
    {
        let events = events.borrow();
        assert_eq!(events.len(), 1, "first layout notifies once");
        assert_eq!(events[0], (Size::new(100.0, 100.0), 1.0));
    }

    // An unchanged frame does not notify again.
    let _ = app.screenshot().expect("screenshot");
    assert_eq!(events.borrow().len(), 1, "unchanged frame stays silent");

    // A class change alters the content size and notifies again.
    class.set(tw!("w-[150px] h-[120px]"));
    let _ = app.screenshot().expect("screenshot");
    let events = events.borrow();
    assert_eq!(events.len(), 2, "size change notifies again");
    assert_eq!(events[1], (Size::new(150.0, 120.0), 1.0));
}

#[test]
fn viewport_pointer_capture_receives_moves_beyond_bounds() {
    let moves: Rc<RefCell<Vec<Point>>> = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&moves);
    let Some(mut app) = app_with(view! {
        <div>
            <Viewport
                surface={SurfaceId(4)}
                class="w-[100px] h-[100px]"
                on:press={|cx: &mut EventCtx<'_>| cx.capture_pointer()}
                on:move={move |cx: &mut EventCtx<'_>| {
                    if let Some(position) = cx.pointer_position() {
                        record.borrow_mut().push(position);
                    }
                }}
                test_id="vp"
            />
        </div>
    }) else {
        return;
    };
    register_solid(&mut app, SurfaceId(4), 100, 100, [255, 0, 0, 255]);
    let _ = app.screenshot().expect("screenshot");

    app.drag(Point::new(50.0, 50.0), Point::new(150.0, 150.0))
        .expect("drag");
    let moves = moves.borrow();
    assert!(
        moves.iter().any(|point| point.x > 100.0),
        "captured pointer keeps sending moves beyond the bounds: {moves:?}"
    );
}

#[test]
fn viewport_surface_signal_swaps_texture() {
    let id = signal(SurfaceId(1));
    let viewport_id = id;
    let Some(mut app) = app_with(view! {
        <div>
            <Viewport surface={viewport_id} class="w-[100px] h-[100px]" test_id="vp" />
        </div>
    }) else {
        return;
    };
    register_solid(&mut app, SurfaceId(1), 100, 100, [255, 0, 0, 255]);
    register_solid(&mut app, SurfaceId(2), 100, 100, [0, 0, 255, 255]);

    let image = app.screenshot().expect("screenshot");
    assert_eq!(pixel(&image, 50, 50), [255, 0, 0, 255], "first texture");

    id.set(SurfaceId(2));
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 50, 50),
        [0, 0, 255, 255],
        "reactive id swaps the texture"
    );
}

#[test]
fn viewport_request_frame_repaints_after_texture_update() {
    let Some(mut app) = app_with(view! {
        <div>
            <Viewport surface={SurfaceId(6)} class="w-[100px] h-[100px]" test_id="vp" />
        </div>
    }) else {
        return;
    };
    register_solid(&mut app, SurfaceId(6), 100, 100, [255, 0, 0, 255]);

    let image = app.screenshot().expect("screenshot");
    assert_eq!(pixel(&image, 50, 50), [255, 0, 0, 255], "initial texture");
    let frames = app.frames();

    // The application re-renders its texture and re-registers it under the
    // same id; on its own this schedules no frame.
    register_solid(&mut app, SurfaceId(6), 100, 100, [0, 255, 0, 255]);
    assert!(
        !app.needs_frame(),
        "re-registering alone schedules no frame"
    );

    // The documented way to display new content: request a frame.
    app.tree().handle().request_frame();
    assert!(app.needs_frame(), "request_frame schedules a frame");

    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 50, 50),
        [0, 255, 0, 255],
        "new texture content is displayed"
    );
    assert_eq!(app.frames(), frames + 1, "exactly one frame ran");
}

#[test]
fn viewport_inside_scrolled_container_paints_clips_and_hit_tests() {
    let Some(mut app) = app_with(view! {
        <div class="w-[200px] h-[200px]">
            <div test_id="scroll" class="w-[200px] h-[100px] overflow-y-auto">
                <div class="w-[200px] h-[300px]">
                    <div class="h-[50px]"></div>
                    <Viewport surface={SurfaceId(5)} class="w-[100px] h-[100px]" test_id="vp" />
                </div>
            </div>
        </div>
    }) else {
        return;
    };
    register_solid(&mut app, SurfaceId(5), 100, 100, [255, 0, 0, 255]);

    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 50, 75),
        [255, 0, 0, 255],
        "viewport paints at its layout position"
    );
    assert_eq!(
        pixel(&image, 50, 25)[3],
        0,
        "above the viewport stays empty"
    );
    assert_eq!(
        pixel(&image, 50, 105)[3],
        0,
        "scroll container clips the viewport at its bottom edge"
    );

    let scroll_id = app
        .query_one(&rui::test::Query::by_test_id("scroll"))
        .expect("scroll container")
        .node_id();
    let viewport_id = app
        .query_one(&rui::test::Query::by_test_id("vp"))
        .expect("viewport")
        .node_id();
    assert_eq!(
        app.tree().hit_test(Point::new(50.0, 75.0)),
        Some(viewport_id),
        "hit test finds the viewport at its layout position"
    );

    // Scroll down 60: the viewport moves to visible y = -10..90.
    app.tree_mut()
        .set_scroll_offset(scroll_id, Point::new(0.0, 60.0));
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 50, 25),
        [255, 0, 0, 255],
        "viewport paints at the scrolled position"
    );
    assert_eq!(
        pixel(&image, 50, 95)[3],
        0,
        "viewport no longer covers the scrolled viewport bottom"
    );
    assert_eq!(
        app.tree().hit_test(Point::new(50.0, 25.0)),
        Some(viewport_id),
        "hit test finds the viewport at the scrolled position"
    );

    // Scroll back: the paint-cached viewport returns to its original position.
    app.tree_mut()
        .set_scroll_offset(scroll_id, Point::new(0.0, 0.0));
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 50, 25)[3],
        0,
        "restored position above the viewport is empty again"
    );
    assert_eq!(
        pixel(&image, 50, 75),
        [255, 0, 0, 255],
        "paint-cached viewport is correct after scrolling back"
    );
}

#[test]
fn viewport_pointer_capture_inside_scrolled_container_maps_local_coordinates() {
    let presses: Rc<RefCell<Vec<Point>>> = Rc::new(RefCell::new(Vec::new()));
    let moves: Rc<RefCell<Vec<Point>>> = Rc::new(RefCell::new(Vec::new()));
    let press_record = Rc::clone(&presses);
    let move_record = Rc::clone(&moves);
    let Some(mut app) = app_with(view! {
        <div class="w-[200px] h-[200px]">
            <div test_id="scroll" class="w-[200px] h-[100px] overflow-y-auto">
                <div class="w-[200px] h-[300px]">
                    <div class="h-[50px]"></div>
                    <Viewport
                        surface={SurfaceId(7)}
                        class="w-[100px] h-[100px]"
                        test_id="vp"
                        on:press={move |cx: &mut EventCtx<'_>| {
                            if let Some(position) = cx.pointer_position() {
                                press_record.borrow_mut().push(position);
                            }
                            cx.capture_pointer();
                        }}
                        on:move={move |cx: &mut EventCtx<'_>| {
                            if let Some(position) = cx.pointer_position() {
                                move_record.borrow_mut().push(position);
                            }
                        }}
                    />
                </div>
            </div>
        </div>
    }) else {
        return;
    };
    register_solid(&mut app, SurfaceId(7), 100, 100, [255, 0, 0, 255]);
    let _ = app.screenshot().expect("screenshot");

    let scroll_id = app
        .query_one(&rui::test::Query::by_test_id("scroll"))
        .expect("scroll container")
        .node_id();
    let viewport_id = app
        .query_one(&rui::test::Query::by_test_id("vp"))
        .expect("viewport")
        .node_id();
    app.tree_mut()
        .set_scroll_offset(scroll_id, Point::new(0.0, 60.0));
    let _ = app.screenshot().expect("screenshot");
    let bounds = app
        .query_one(&rui::test::Query::by_test_id("vp"))
        .expect("viewport")
        .bounds;
    assert_eq!(
        bounds.origin,
        Point::new(0.0, -10.0),
        "viewport is scrolled to visible y = -10"
    );

    let start = Point::new(50.0, 40.0);
    app.pointer_event(
        PointerPhase::Down,
        start,
        Some(MouseButton::Left),
        Default::default(),
    )
    .expect("pointer down");
    assert_eq!(
        app.tree().pointer_capture(),
        Some(viewport_id),
        "viewport captures the pointer"
    );
    {
        let pressed = presses.borrow();
        assert_eq!(pressed.as_slice(), &[start]);
        let local = app
            .tree()
            .window_to_local(viewport_id, pressed[0])
            .expect("window to local map");
        assert!(
            (local.x - 50.0).abs() < 0.01 && (local.y - 50.0).abs() < 0.01,
            "press maps to viewport-local (50, 50), got {local:?}"
        );
    }

    // Move outside the viewport and scroll container; capture still routes it.
    let outside = Point::new(150.0, 120.0);
    assert_ne!(app.tree().hit_test(outside), Some(viewport_id));
    app.pointer_event(PointerPhase::Move, outside, None, Default::default())
        .expect("pointer move");
    assert_eq!(
        app.tree().pointer_capture(),
        Some(viewport_id),
        "capture remains active outside the bounds"
    );
    {
        let moves = moves.borrow();
        assert_eq!(
            moves.last(),
            Some(&outside),
            "captured move reaches the viewport handler"
        );
        let local = app
            .tree()
            .window_to_local(viewport_id, outside)
            .expect("window to local map");
        assert!(
            (local.x - 150.0).abs() < 0.01 && (local.y - 130.0).abs() < 0.01,
            "captured move maps to viewport-local (150, 130), got {local:?}"
        );
    }
    app.pointer_event(PointerPhase::Up, outside, None, Default::default())
        .expect("pointer up");
    assert_eq!(
        app.tree().pointer_capture(),
        None,
        "release ends pointer capture"
    );
}
