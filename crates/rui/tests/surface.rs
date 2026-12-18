//! Integration tests for the Surface component: painting before the UI pass,
//! repaint triggers (explicit request, tracked signals, size changes),
//! physical pixel size, unmount cleanup, and panic/error resilience.
//!
//! The tests drive the real chain (`view!` → tree → layout → pipeline →
//! wgpu renderer) through [`HeadlessApp`] and are skipped when no GPU adapter
//! is available, like the other headless tests.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rui::core::view::Show;
use rui::gpu as wgpu;
use rui::prelude::*;
use rui::render::surface_paint::{is_registered, request_surface_repaint};
use rui::surface::{Surface, SurfacePaintCx, SurfaceProps};
use rui::test::HeadlessApp;
use rui::{Image, SurfaceId};

const WIDTH: f32 = 200.0;
const HEIGHT: f32 = 200.0;

fn app_with(root: impl View) -> Option<HeadlessApp> {
    app_with_scale(root, 1.0)
}

fn app_with_scale(root: impl View, scale: f32) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(WIDTH, HEIGHT), scale, root) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("surface headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping surface headless test: {error}");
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

/// Records a render pass that clears the target to `color`.
fn fill_pass(cx: &mut SurfacePaintCx<'_>, color: wgpu::Color) -> Result<(), String> {
    let _pass = cx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("surface test fill"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: cx.target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(color),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    Ok(())
}

#[test]
fn surface_paints_texture_before_ui_pass() {
    let Some(mut app) = app_with(view! {
        <div>
            <Surface
                surface={SurfaceId(1)}
                paint={|cx: &mut SurfacePaintCx<'_>| fill_pass(cx, wgpu::Color::RED)}
                class="w-[100px] h-[100px]"
                test_id="sf"
            />
        </div>
    }) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 50, 50),
        [255, 0, 0, 255],
        "painted texture is displayed"
    );
    assert_eq!(
        pixel(&image, 150, 150),
        [0, 0, 0, 0],
        "outside the surface stays empty"
    );
}

#[test]
fn surface_repaints_only_when_requested() {
    let calls = Rc::new(Cell::new(0u32));
    let paint_calls = Rc::clone(&calls);
    let Some(mut app) = app_with(view! {
        <div>
            <Surface
                surface={SurfaceId(2)}
                paint={move |cx: &mut SurfacePaintCx<'_>| {
                    paint_calls.set(paint_calls.get() + 1);
                    fill_pass(cx, wgpu::Color::RED)
                }}
                class="w-[100px] h-[100px]"
                test_id="sf"
            />
        </div>
    }) else {
        return;
    };
    let _ = app.screenshot().expect("screenshot");
    assert_eq!(calls.get(), 1, "first frame paints");
    let _ = app.screenshot().expect("screenshot");
    assert_eq!(calls.get(), 1, "unchanged frames do not repaint");
    request_surface_repaint(SurfaceId(2));
    let _ = app.screenshot().expect("screenshot");
    assert_eq!(calls.get(), 2, "explicit request repaints");
}

#[test]
fn surface_repaints_when_tracked_signal_changes() {
    let color = signal(wgpu::Color::RED);
    let paint_color = color;
    let calls = Rc::new(Cell::new(0u32));
    let paint_calls = Rc::clone(&calls);
    let Some(mut app) = app_with(view! {
        <div>
            <Surface
                surface={SurfaceId(3)}
                paint={move |cx: &mut SurfacePaintCx<'_>| {
                    paint_calls.set(paint_calls.get() + 1);
                    fill_pass(cx, paint_color.get())
                }}
                class="w-[100px] h-[100px]"
                test_id="sf"
            />
        </div>
    }) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");
    assert_eq!(pixel(&image, 50, 50), [255, 0, 0, 255], "initial red");
    assert_eq!(calls.get(), 1);

    color.set(wgpu::Color::GREEN);
    assert!(
        app.needs_frame(),
        "a tracked signal change requests a frame"
    );
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 50, 50),
        [0, 255, 0, 255],
        "repainted with the new color"
    );
    assert_eq!(calls.get(), 2, "exactly one repaint");
}

#[test]
fn surface_repaints_on_size_change() {
    let sizes: Rc<RefCell<Vec<(u32, u32)>>> = Rc::new(RefCell::new(Vec::new()));
    let paint_sizes = Rc::clone(&sizes);
    let class = signal(tw!("w-[100px] h-[100px]"));
    let surface_class = class;
    let Some(mut app) = app_with(view! {
        <div>
            <Surface
                surface={SurfaceId(4)}
                paint={move |cx: &mut SurfacePaintCx<'_>| {
                    paint_sizes.borrow_mut().push((cx.width, cx.height));
                    fill_pass(cx, wgpu::Color::RED)
                }}
                class={surface_class}
                test_id="sf"
            />
        </div>
    }) else {
        return;
    };
    let _ = app.screenshot().expect("screenshot");
    assert_eq!(sizes.borrow().as_slice(), &[(100, 100)]);

    class.set(tw!("w-[150px] h-[120px]"));
    let _ = app.screenshot().expect("screenshot");
    assert_eq!(
        sizes.borrow().as_slice(),
        &[(100, 100), (150, 120)],
        "a new element size repaints at the new size"
    );
}

#[test]
fn surface_paints_at_physical_pixel_size() {
    let sizes: Rc<RefCell<Vec<(u32, u32)>>> = Rc::new(RefCell::new(Vec::new()));
    let paint_sizes = Rc::clone(&sizes);
    let Some(mut app) = app_with_scale(
        view! {
            <div>
                <Surface
                    surface={SurfaceId(5)}
                    paint={move |cx: &mut SurfacePaintCx<'_>| {
                        paint_sizes.borrow_mut().push((cx.width, cx.height));
                        fill_pass(cx, wgpu::Color::RED)
                    }}
                    class="w-[100px] h-[50px]"
                    test_id="sf"
                />
            </div>
        },
        2.0,
    ) else {
        return;
    };
    let _ = app.screenshot().expect("screenshot");
    assert_eq!(
        sizes.borrow().as_slice(),
        &[(200, 100)],
        "the paint target uses physical pixels (logical size times scale)"
    );
}

#[test]
fn surface_unmount_frees_registration_and_texture() {
    let open = signal(true);
    let Some(mut app) = app_with(Show::new(
        open,
        || {
            view! {
                <div>
                    <Surface
                        surface={SurfaceId(6)}
                        paint={|cx: &mut SurfacePaintCx<'_>| fill_pass(cx, wgpu::Color::RED)}
                        class="w-[100px] h-[100px]"
                        test_id="sf"
                    />
                </div>
            }
        },
        div,
    )) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 50, 50),
        [255, 0, 0, 255],
        "painted while mounted"
    );
    assert!(is_registered(SurfaceId(6)));
    assert!(app.renderer().has_surface(SurfaceId(6)));

    open.set(false);
    let image = app.screenshot().expect("screenshot");
    assert!(
        !is_registered(SurfaceId(6)),
        "unmount unregisters the paint function"
    );
    assert!(
        !app.renderer().has_surface(SurfaceId(6)),
        "unmount frees the painted texture"
    );
    assert_eq!(
        pixel(&image, 50, 50),
        [0, 0, 0, 0],
        "nothing is painted after unmount"
    );
}

#[test]
fn surface_panic_keeps_registration_active() {
    let calls = Rc::new(Cell::new(0u32));
    let paint_calls = Rc::clone(&calls);
    let Some(mut app) = app_with(view! {
        <div>
            <Surface
                surface={SurfaceId(7)}
                paint={move |cx: &mut SurfacePaintCx<'_>| {
                    let call = paint_calls.get() + 1;
                    paint_calls.set(call);
                    if call == 1 {
                        panic!("intentional test panic");
                    }
                    fill_pass(cx, wgpu::Color::GREEN)
                }}
                class="w-[100px] h-[100px]"
                test_id="sf"
            />
        </div>
    }) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");
    assert_eq!(calls.get(), 1, "the panicking call ran");
    assert_eq!(
        pixel(&image, 50, 50),
        [0, 0, 0, 0],
        "a failed first paint leaves the target empty"
    );
    assert!(
        is_registered(SurfaceId(7)),
        "a panic does not lock the registration"
    );

    request_surface_repaint(SurfaceId(7));
    let image = app.screenshot().expect("screenshot");
    assert_eq!(calls.get(), 2, "the next trigger retries");
    assert_eq!(
        pixel(&image, 50, 50),
        [0, 255, 0, 255],
        "the retry paints successfully"
    );
}

#[test]
fn culled_surface_does_not_redraw_until_scrolled_back() {
    let color = signal(wgpu::Color::RED);
    let paint_color = color;
    let calls = Rc::new(Cell::new(0u32));
    let paint_calls = Rc::clone(&calls);
    let Some(mut app) = app_with(view! {
        <div class="w-[200px] h-[100px] overflow-y-auto">
            <div class="w-[200px] h-[150px]" />
            <Surface
                surface={SurfaceId(9)}
                paint={move |cx: &mut SurfacePaintCx<'_>| {
                    paint_calls.set(paint_calls.get() + 1);
                    fill_pass(cx, paint_color.get())
                }}
                class="w-[50px] h-[20px]"
                test_id="sf"
            />
            <div class="w-[200px] h-[200px]" />
        </div>
    }) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        calls.get(),
        0,
        "a culled surface does not paint while off screen"
    );
    assert_eq!(pixel(&image, 25, 10), [0, 0, 0, 0]);

    app.scroll(Point::new(50.0, 50.0), 0.0, 150.0)
        .expect("scroll surface into view");
    let image = app.screenshot().expect("screenshot");
    assert_eq!(calls.get(), 1, "visible surface paints once");
    assert_eq!(pixel(&image, 25, 10), [255, 0, 0, 255], "initial red");

    app.scroll(Point::new(50.0, 50.0), 0.0, -150.0)
        .expect("scroll surface out of view");
    let image = app.screenshot().expect("screenshot");
    assert_eq!(calls.get(), 1, "scrolling out does not repaint");
    assert_eq!(pixel(&image, 25, 10), [0, 0, 0, 0]);

    color.set(wgpu::Color::GREEN);
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        calls.get(),
        1,
        "a signal change while culled does not redraw the surface"
    );
    assert_eq!(pixel(&image, 25, 10), [0, 0, 0, 0]);

    app.scroll(Point::new(50.0, 50.0), 0.0, 150.0)
        .expect("scroll surface back into view");
    let image = app.screenshot().expect("screenshot");
    assert_eq!(calls.get(), 2, "scrolling back repaints once");
    assert_eq!(
        pixel(&image, 25, 10),
        [0, 255, 0, 255],
        "the surface shows its current state after scrolling back"
    );
}

#[test]
fn surface_error_keeps_registration_active() {
    let calls = Rc::new(Cell::new(0u32));
    let paint_calls = Rc::clone(&calls);
    let Some(mut app) = app_with(view! {
        <div>
            <Surface
                surface={SurfaceId(8)}
                paint={move |cx: &mut SurfacePaintCx<'_>| {
                    let call = paint_calls.get() + 1;
                    paint_calls.set(call);
                    if call == 1 {
                        return Err(String::from("intentional test error"));
                    }
                    fill_pass(cx, wgpu::Color::GREEN)
                }}
                class="w-[100px] h-[100px]"
                test_id="sf"
            />
        </div>
    }) else {
        return;
    };
    let _ = app.screenshot().expect("screenshot");
    assert_eq!(calls.get(), 1);
    assert!(
        is_registered(SurfaceId(8)),
        "an error does not lock the registration"
    );

    request_surface_repaint(SurfaceId(8));
    let image = app.screenshot().expect("screenshot");
    assert_eq!(calls.get(), 2, "the next trigger retries");
    assert_eq!(
        pixel(&image, 50, 50),
        [0, 255, 0, 255],
        "the retry paints successfully"
    );
}
