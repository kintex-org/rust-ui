//! Integration tests for the Canvas component: `view!` expansion, pipeline
//! wiring, dependency tracking, and pixel output.
//!
//! The tests drive the real chain (`view!` → tree → layout → pipeline →
//! wgpu renderer) through [`HeadlessApp`] and are skipped when no GPU adapter
//! is available, like the other headless tests.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use rui::Image;
use rui::canvas::{Canvas, CanvasContext, CanvasProps};
use rui::prelude::*;
use rui::test::HeadlessApp;
use rui::{Rgba, TextStyle};

const WIDTH: f32 = 200.0;
const HEIGHT: f32 = 200.0;

fn app_with(root: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(WIDTH, HEIGHT), 1.0, root) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("canvas headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping canvas headless test: {error}");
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

/// Fills the rectangle (`x0`, `y0`)–(`x1`, `y1`) with the current fill paint.
fn fill_rect(ctx: &mut CanvasContext, x0: f32, y0: f32, x1: f32, y1: f32) {
    ctx.begin_path();
    ctx.move_to(Point::new(x0, y0));
    ctx.line_to(Point::new(x1, y0));
    ctx.line_to(Point::new(x1, y1));
    ctx.line_to(Point::new(x0, y1));
    ctx.close_path();
    ctx.fill();
}

#[test]
fn canvas_draws_two_shapes_in_two_colors() {
    let Some(mut app) = app_with(view! {
        <Canvas
            draw={|ctx: &mut CanvasContext, _size| {
                ctx.set_fill(Rgba::new(1.0, 0.0, 0.0, 1.0));
                fill_rect(ctx, 20.0, 20.0, 80.0, 80.0);
                ctx.set_fill(Rgba::new(0.0, 0.0, 1.0, 1.0));
                fill_rect(ctx, 120.0, 20.0, 180.0, 80.0);
            }}
            class="w-[200px] h-[200px]"
            test_id="cv"
        />
    }) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");
    assert_eq!(pixel(&image, 50, 50), [255, 0, 0, 255], "red shape");
    assert_eq!(pixel(&image, 150, 50), [0, 0, 255, 255], "blue shape");
    assert_eq!(
        pixel(&image, 100, 100),
        [0, 0, 0, 0],
        "background stays empty"
    );
}

#[test]
fn canvas_strokes_an_outline() {
    let Some(mut app) = app_with(view! {
        <Canvas
            draw={|ctx: &mut CanvasContext, _size| {
                ctx.set_stroke(Rgba::new(0.0, 0.0, 0.0, 1.0), 4.0);
                ctx.begin_path();
                ctx.move_to(Point::new(40.0, 40.0));
                ctx.line_to(Point::new(160.0, 40.0));
                ctx.line_to(Point::new(160.0, 160.0));
                ctx.line_to(Point::new(40.0, 160.0));
                ctx.close_path();
                ctx.stroke();
            }}
            class="w-[200px] h-[200px]"
            test_id="cv"
        />
    }) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");
    assert_eq!(pixel(&image, 100, 40), [0, 0, 0, 255], "top edge stroked");
    assert_eq!(pixel(&image, 40, 100), [0, 0, 0, 255], "left edge stroked");
    assert_eq!(pixel(&image, 100, 100), [0, 0, 0, 0], "inside stays empty");
}

#[test]
fn canvas_fill_text_renders_glyphs() {
    let Some(mut app) = app_with(view! {
        <Canvas
            draw={|ctx: &mut CanvasContext, _size| {
                ctx.fill_text(
                    "Hi",
                    Point::new(20.0, 80.0),
                    TextStyle::new(48.0, Rgba::new(0.0, 0.0, 0.0, 1.0)),
                );
            }}
            class="w-[200px] h-[200px]"
            test_id="cv"
        />
    }) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");
    // Glyphs sit above the baseline at y=80; count covered pixels there.
    let mut covered = 0u32;
    for y in 30..80 {
        for x in 20..120 {
            if pixel(&image, x, y)[3] > 128 {
                covered += 1;
            }
        }
    }
    assert!(covered > 50, "expected glyph pixels, got {covered}");
    assert_eq!(pixel(&image, 150, 150), [0, 0, 0, 0], "no stray drawing");
}

#[test]
fn canvas_clips_to_rounded_corners() {
    let Some(mut app) = app_with(view! {
        <Canvas
            draw={|ctx: &mut CanvasContext, size| {
                ctx.set_fill(Rgba::new(1.0, 0.0, 0.0, 1.0));
                fill_rect(ctx, 0.0, 0.0, size.width, size.height);
            }}
            class="w-[200px] h-[200px] rounded-[60px] overflow-hidden"
            test_id="cv"
        />
    }) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 100, 100),
        [255, 0, 0, 255],
        "center is filled"
    );
    assert_eq!(
        pixel(&image, 5, 5)[3],
        0,
        "corner outside the rounded clip stays empty"
    );
    assert_eq!(
        pixel(&image, 195, 195)[3],
        0,
        "opposite corner outside the rounded clip stays empty"
    );
}

#[test]
fn canvas_redraws_when_a_read_signal_changes() {
    let color = signal(Rgba::new(1.0, 0.0, 0.0, 1.0));
    let draw_color = color;
    let Some(mut app) = app_with(view! {
        <Canvas
            draw={move |ctx: &mut CanvasContext, _size| {
                ctx.set_fill(draw_color.get());
                fill_rect(ctx, 0.0, 0.0, 100.0, 100.0);
            }}
            class="w-[200px] h-[200px]"
            test_id="cv"
        />
    }) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");
    assert_eq!(pixel(&image, 50, 50), [255, 0, 0, 255], "initial red");
    color.set(Rgba::new(0.0, 0.0, 1.0, 1.0));
    let image = app.screenshot().expect("screenshot");
    assert_eq!(pixel(&image, 50, 50), [0, 0, 255, 255], "redrawn blue");
}

#[test]
fn canvas_draw_is_not_repeated_on_unrelated_frames() {
    let calls = Rc::new(Cell::new(0u32));
    let counter = signal(0u32);
    let label = memo(move || format!("Count: {}", counter.get()));
    let draw_calls = Rc::clone(&calls);
    let Some(mut app) = app_with(view! {
        <div class="flex flex-col">
            <Canvas
                draw={move |ctx: &mut CanvasContext, _size| {
                    draw_calls.set(draw_calls.get() + 1);
                    ctx.set_fill(Rgba::new(0.0, 0.0, 0.0, 1.0));
                    fill_rect(ctx, 0.0, 0.0, 50.0, 50.0);
                }}
                class="w-[100px] h-[100px]"
                test_id="cv"
            />
            <span class="text-sm">{label}</span>
        </div>
    }) else {
        return;
    };
    let _ = app.screenshot().expect("screenshot");
    let after_first = calls.get();
    assert!(after_first >= 1, "draw closure ran at least once");
    let frames_before = app.frames();
    // Change an unrelated signal: a frame runs, but the canvas draw closure
    // must not be called again (no signal it reads changed, size is stable).
    counter.set(1);
    let _ = app.screenshot().expect("screenshot");
    assert!(
        app.frames() > frames_before,
        "the unrelated change must have run a frame"
    );
    assert_eq!(
        calls.get(),
        after_first,
        "draw closure must not re-run on an unchanged canvas"
    );
    // Idle time must not run frames or redraw either.
    let _ = app
        .advance_time(Duration::from_millis(500))
        .expect("advance");
    assert_eq!(calls.get(), after_first);
}

#[test]
fn canvas_props_builder_mounts_via_view_macro() {
    // Direct construction outside `view!` uses the same props builder.
    let props = CanvasProps::builder()
        .draw(|ctx: &mut CanvasContext, _size| {
            ctx.set_fill(Rgba::new(0.0, 1.0, 0.0, 1.0));
            fill_rect(ctx, 0.0, 0.0, 40.0, 40.0);
        })
        .class(rui::tw!("w-[200px] h-[200px]"))
        .test_id("cv")
        .label("Test canvas")
        .build();
    let Some(mut app) = app_with(Canvas(props)) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");
    assert_eq!(pixel(&image, 20, 20), [0, 255, 0, 255]);
    let element = app
        .query_one(&rui::test::Query::by_test_id("cv"))
        .expect("canvas queryable by test_id");
    assert_eq!(element.test_id.as_deref(), Some("cv"));
}

#[test]
fn canvas_inside_scrolled_container_paints_clips_and_hit_tests() {
    let Some(mut app) = app_with(view! {
        <div class="w-[200px] h-[200px]">
            <div test_id="scroll" class="w-[200px] h-[100px] overflow-y-auto">
                <div class="w-[200px] h-[300px]">
                    <div class="h-[50px]"></div>
                    <Canvas
                        draw={|ctx: &mut CanvasContext, size| {
                            ctx.set_fill(Rgba::new(1.0, 0.0, 0.0, 1.0));
                            fill_rect(ctx, 0.0, 0.0, size.width, size.height);
                        }}
                        class="w-[100px] h-[100px]"
                        test_id="cv"
                    />
                </div>
            </div>
        </div>
    }) else {
        return;
    };

    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 50, 75),
        [255, 0, 0, 255],
        "canvas paints at its layout position"
    );
    assert_eq!(pixel(&image, 50, 25)[3], 0, "above the canvas stays empty");
    assert_eq!(
        pixel(&image, 50, 105)[3],
        0,
        "scroll container clips the canvas at its bottom edge"
    );

    let scroll_id = app
        .query_one(&rui::test::Query::by_test_id("scroll"))
        .expect("scroll container")
        .node_id();
    let canvas_id = app
        .query_one(&rui::test::Query::by_test_id("cv"))
        .expect("canvas")
        .node_id();
    assert_eq!(
        app.tree().hit_test(Point::new(50.0, 75.0)),
        Some(canvas_id),
        "hit test finds the canvas at its layout position"
    );

    // Scroll down 60: the canvas moves to visible y = -10..90.
    app.tree_mut()
        .set_scroll_offset(scroll_id, Point::new(0.0, 60.0));
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 50, 25),
        [255, 0, 0, 255],
        "canvas paints at the scrolled position"
    );
    assert_eq!(
        pixel(&image, 50, 95)[3],
        0,
        "canvas no longer covers the scrolled viewport bottom"
    );
    assert_eq!(
        app.tree().hit_test(Point::new(50.0, 25.0)),
        Some(canvas_id),
        "hit test finds the canvas at the scrolled position"
    );

    // Scroll back: the paint-cached canvas returns to its original position.
    app.tree_mut()
        .set_scroll_offset(scroll_id, Point::new(0.0, 0.0));
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 50, 25)[3],
        0,
        "restored position above the canvas is empty again"
    );
    assert_eq!(
        pixel(&image, 50, 75),
        [255, 0, 0, 255],
        "paint-cached canvas is correct after scrolling back"
    );
}
