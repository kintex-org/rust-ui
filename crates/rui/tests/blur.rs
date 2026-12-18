//! Integration tests for GPU blur: `backdrop-blur-*` and `blur-*` classes
//! through the real chain (`view!` → tree → layout → pipeline → wgpu
//! renderer), driven by [`HeadlessApp`] with pixel checks.
//!
//! The tests are skipped when no GPU adapter is available, like the other
//! headless tests. Comparisons use tolerances so other GPUs do not break.

use std::time::Duration;

use rui::Image;
use rui::prelude::*;
use rui::style::parse_class;
use rui::test::HeadlessApp;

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
                panic!("blur headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping blur headless test: {error}");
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

#[test]
fn backdrop_blur_softens_hard_edge_and_keeps_outside_sharp() {
    let Some(mut app) = app_with(view! {
        <div class="relative w-[200px] h-[200px]">
            <div class="absolute top-0 left-0 w-[100px] h-[200px] bg-[#ff0000]"></div>
            <div class="absolute top-0 left-[100px] w-[100px] h-[200px] bg-[#0000ff]"></div>
            <div class="absolute top-[50px] left-[40px] w-[120px] h-[100px] backdrop-blur-md"></div>
        </div>
    }) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");

    // On the edge inside the blur element the colors mix (soft edge).
    let center = pixel(&image, 100, 100);
    assert!(
        center[0] > 40 && center[2] > 40,
        "edge inside blur should mix red and blue, got {center:?}"
    );
    // Far from the edge inside the blur the original color dominates.
    let left = pixel(&image, 60, 100);
    assert!(
        left[0] > 240 && left[2] < 30,
        "left of edge inside blur should stay red, got {left:?}"
    );
    let right = pixel(&image, 140, 100);
    assert!(
        right[2] > 240 && right[0] < 30,
        "right of edge inside blur should stay blue, got {right:?}"
    );
    // Outside the element (above it) the edge stays hard.
    assert_eq!(pixel(&image, 99, 20), [255, 0, 0, 255], "hard edge left");
    assert_eq!(pixel(&image, 101, 20), [0, 0, 255, 255], "hard edge right");

    // A blur scene needs extra passes and pooled textures.
    let (passes, textures) = app.renderer().frame_diagnostics();
    assert!(
        passes > 1,
        "blur scene should use extra passes, got {passes}"
    );
    assert!(
        textures > 0,
        "blur scene should allocate pool textures, got {textures}"
    );
}

#[test]
fn backdrop_blur_respects_rounded_corners() {
    let Some(mut app) = app_with(view! {
        <div class="relative w-[200px] h-[200px]">
            <div class="absolute top-0 left-0 w-[100px] h-[200px] bg-[#ff0000]"></div>
            <div class="absolute top-0 left-[100px] w-[100px] h-[200px] bg-[#0000ff]"></div>
            <div class="absolute top-[50px] left-[40px] w-[120px] h-[100px] rounded-[30px] backdrop-blur-md"></div>
        </div>
    }) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");

    // The center is blurred as before.
    let center = pixel(&image, 100, 100);
    assert!(
        center[0] > 40 && center[2] > 40,
        "center should be blurred, got {center:?}"
    );
    // Inside the bounding box but outside the rounded corner the sharp
    // backdrop shows through: the corner at (40, 50) has radius 30, so
    // (45, 55) lies outside the rounded shape.
    let corner = pixel(&image, 45, 55);
    assert!(
        corner[0] > 240 && corner[2] < 30,
        "outside the rounded corner the backdrop stays sharp red, got {corner:?}"
    );
}

#[test]
fn two_backdrop_blurs_stack() {
    // One blur element over the edge.
    let Some(mut single) = app_with(view! {
        <div class="relative w-[200px] h-[200px]">
            <div class="absolute top-0 left-0 w-[100px] h-[200px] bg-[#ff0000]"></div>
            <div class="absolute top-0 left-[100px] w-[100px] h-[200px] bg-[#0000ff]"></div>
            <div class="absolute top-[40px] left-[40px] w-[80px] h-[120px] backdrop-blur-sm"></div>
        </div>
    }) else {
        return;
    };
    let single_image = single.screenshot().expect("screenshot");

    // A second blur element overlaps the first; it blurs the first one's
    // output, so the transition gets wider (more red bleeds right of the edge).
    let Some(mut double) = app_with(view! {
        <div class="relative w-[200px] h-[200px]">
            <div class="absolute top-0 left-0 w-[100px] h-[200px] bg-[#ff0000]"></div>
            <div class="absolute top-0 left-[100px] w-[100px] h-[200px] bg-[#0000ff]"></div>
            <div class="absolute top-[40px] left-[40px] w-[80px] h-[120px] backdrop-blur-sm"></div>
            <div class="absolute top-[40px] left-[80px] w-[80px] h-[120px] backdrop-blur-sm"></div>
        </div>
    }) else {
        return;
    };
    let double_image = double.screenshot().expect("screenshot");

    let single_pixel = pixel(&single_image, 110, 100);
    let double_pixel = pixel(&double_image, 110, 100);
    assert!(
        double_pixel[0] > single_pixel[0] + 8,
        "stacked blur should bleed more red past the edge: single {single_pixel:?} double {double_pixel:?}"
    );
    // Outside both elements the edge stays hard.
    assert_eq!(
        pixel(&double_image, 99, 20),
        [255, 0, 0, 255],
        "hard edge left"
    );
    assert_eq!(
        pixel(&double_image, 101, 20),
        [0, 0, 255, 255],
        "hard edge right"
    );
}

#[test]
fn backdrop_blur_inside_opacity_group() {
    let Some(mut app) = app_with(view! {
        <div class="relative w-[200px] h-[200px] opacity-50">
            <div class="absolute top-0 left-0 w-[100px] h-[200px] bg-[#ff0000]"></div>
            <div class="absolute top-0 left-[100px] w-[100px] h-[200px] bg-[#0000ff]"></div>
            <div class="absolute top-[50px] left-[40px] w-[120px] h-[100px] backdrop-blur-md"></div>
        </div>
    }) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");

    // The group is composited at 50% over the transparent window.
    let center = pixel(&image, 100, 100);
    assert!(
        center[0] > 40 && center[2] > 40,
        "edge inside the group blur should mix, got {center:?}"
    );
    assert!(
        center[3] > 100 && center[3] < 156,
        "group opacity should halve alpha, got {center:?}"
    );
    let outside = pixel(&image, 99, 20);
    assert!(
        outside[0] > 240 && outside[3] > 100 && outside[3] < 156,
        "sharp red at group opacity, got {outside:?}"
    );
}

#[test]
fn backdrop_blur_at_window_edge() {
    let Some(mut app) = app_with(view! {
        <div class="relative w-[200px] h-[200px]">
            <div class="absolute top-0 left-0 w-[100px] h-[200px] bg-[#ff0000]"></div>
            <div class="absolute top-0 left-[100px] w-[100px] h-[200px] bg-[#0000ff]"></div>
            <div class="absolute top-[50px] -left-[20px] w-[120px] h-[100px] backdrop-blur-md"></div>
        </div>
    }) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");

    // The element hangs over the left window edge; the copy region clamps to
    // the window and the result stays sane (no black or garbage pixels).
    let edge = pixel(&image, 2, 100);
    assert!(
        edge[0] > 200 && edge[2] < 60,
        "near the window edge the blurred backdrop stays red, got {edge:?}"
    );
    // Near the element's right side blue bleeds in over the edge at x = 100.
    let bleed = pixel(&image, 95, 100);
    assert!(
        bleed[2] > 20,
        "blue should bleed into the blur near the edge, got {bleed:?}"
    );
}

#[test]
fn own_blur_blurs_own_content_and_bleeds_past_bounds() {
    let Some(mut app) = app_with(view! {
        <div class="relative w-[200px] h-[200px]">
            <div class="absolute top-[50px] left-[50px] w-[100px] h-[100px] blur-sm">
                <div class="absolute top-0 left-0 w-[50px] h-[100px] bg-[#ff0000]"></div>
                <div class="absolute top-0 left-[50px] w-[50px] h-[100px] bg-[#0000ff]"></div>
            </div>
        </div>
    }) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");

    // The element's own hard edge at x = 100 is softened.
    let center = pixel(&image, 100, 100);
    assert!(
        center[0] > 40 && center[2] > 40,
        "own content edge should be blurred, got {center:?}"
    );
    // The blur bleeds past the element bounds (no mask on own blur).
    let bleed = pixel(&image, 100, 45);
    assert!(
        bleed[3] > 8,
        "blur should bleed above the element bounds, got {bleed:?}"
    );
    // Far outside the bleed margin nothing is painted.
    let far = pixel(&image, 100, 10);
    assert!(
        far[3] < 8,
        "far outside the element nothing should be painted, got {far:?}"
    );
}

#[test]
fn backdrop_blur_over_transparent_background_keeps_alpha() {
    let Some(mut app) = app_with(view! {
        <div class="relative w-[200px] h-[200px]">
            <div class="absolute top-0 left-0 w-[200px] h-[200px] bg-[#ff0000]/50"></div>
            <div class="absolute top-[50px] left-[40px] w-[120px] h-[100px] backdrop-blur-md"></div>
        </div>
    }) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");

    // Semi-transparent red behind the blur stays semi-transparent red.
    let inside = pixel(&image, 100, 100);
    assert!(
        inside[0] > 200 && inside[3] > 100 && inside[3] < 156,
        "blurred semi-transparent red keeps its alpha, got {inside:?}"
    );
    let outside = pixel(&image, 100, 20);
    assert!(
        outside[0] > 200 && outside[3] > 100 && outside[3] < 156,
        "sharp semi-transparent red keeps its alpha, got {outside:?}"
    );
}

#[test]
fn backdrop_blur_scales_with_the_scale_factor() {
    let root = view! {
        <div class="relative w-[200px] h-[200px]">
            <div class="absolute top-0 left-0 w-[100px] h-[200px] bg-[#ff0000]"></div>
            <div class="absolute top-0 left-[100px] w-[100px] h-[200px] bg-[#0000ff]"></div>
            <div class="absolute top-[50px] left-[40px] w-[120px] h-[100px] backdrop-blur-md"></div>
        </div>
    };
    let Some(mut app) = (match HeadlessApp::new(Size::new(WIDTH, HEIGHT), 2.0, root) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("blur headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping blur headless test: {error}");
            None
        }
    }) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");
    assert_eq!((image.width, image.height), (400, 400), "physical size");

    // At scale 2.0 the edge sits at physical x = 200 and the blur radius
    // doubles, so the mix reaches further from the edge than at scale 1.0.
    let center = pixel(&image, 200, 200);
    assert!(
        center[0] > 40 && center[2] > 40,
        "edge inside blur should mix at scale 2.0, got {center:?}"
    );
    let near = pixel(&image, 230, 200);
    assert!(
        near[0] > 20,
        "the doubled radius should bleed red 30px past the edge, got {near:?}"
    );
    // Outside the element the edge stays hard.
    assert_eq!(pixel(&image, 199, 40), [255, 0, 0, 255], "hard edge left");
    assert_eq!(pixel(&image, 201, 40), [0, 0, 255, 255], "hard edge right");
}

#[test]
fn zero_radius_draws_like_no_blur() {
    let Some(mut app) = app_with(view! {
        <div class="relative w-[200px] h-[200px]">
            <div class="absolute top-0 left-0 w-[100px] h-[200px] bg-[#ff0000]"></div>
            <div class="absolute top-0 left-[100px] w-[100px] h-[200px] bg-[#0000ff]"></div>
            <div class="absolute top-[50px] left-[40px] w-[120px] h-[100px] backdrop-blur-none"></div>
        </div>
    }) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");
    assert_eq!(pixel(&image, 99, 100), [255, 0, 0, 255], "hard edge left");
    assert_eq!(pixel(&image, 101, 100), [0, 0, 255, 255], "hard edge right");
    let (passes, textures) = app.renderer().frame_diagnostics();
    assert_eq!(
        (passes, textures),
        (1, 0),
        "radius zero should not add passes or textures"
    );
}

#[test]
fn scene_without_blur_pays_nothing() {
    let Some(mut app) = app_with(view! {
        <div class="w-[200px] h-[200px] bg-[#ff0000]"></div>
    }) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");
    assert_eq!(pixel(&image, 100, 100), [255, 0, 0, 255], "plain red");
    let (passes, textures) = app.renderer().frame_diagnostics();
    assert_eq!(passes, 1, "plain scene uses exactly one pass");
    assert_eq!(textures, 0, "plain scene allocates no pool textures");

    // A second frame keeps the same cost.
    let _ = app.screenshot().expect("screenshot");
    let (passes, textures) = app.renderer().frame_diagnostics();
    assert_eq!(
        (passes, textures),
        (1, 0),
        "plain scene keeps one pass and no textures"
    );
}

/// Parses a class list against the default theme for builder-style views.
fn cls(source: &str) -> Class {
    parse_class(source, &Theme::default())
        .unwrap_or_else(|diagnostics| panic!("parse failed for `{source}`: {diagnostics:?}"))
}

/// Channel-wise midpoint of two pixels.
fn midpoint(a: [u8; 4], b: [u8; 4]) -> [u8; 4] {
    let mut out = [0; 4];
    for (index, (a, b)) in a.into_iter().zip(b).enumerate() {
        out[index] = ((i32::from(a) + i32::from(b)) / 2) as u8;
    }
    out
}

/// Largest absolute channel difference between two pixels.
fn max_delta(a: [u8; 4], b: [u8; 4]) -> i32 {
    (0..4)
        .map(|index| (i32::from(a[index]) - i32::from(b[index])).abs())
        .max()
        .unwrap_or(0)
}

/// Red/blue half bars plus a blur element with the given extra classes.
fn bars_with_blur(extra: &str) -> impl View {
    div()
        .class(cls("relative w-[200px] h-[200px]"))
        .child(div().class(cls(
            "absolute top-0 left-0 w-[100px] h-[200px] bg-[#ff0000]",
        )))
        .child(div().class(cls(
            "absolute top-0 left-[100px] w-[100px] h-[200px] bg-[#0000ff]",
        )))
        .child(div().class(cls(&format!(
            "absolute top-[50px] left-[40px] w-[120px] h-[100px] {extra}"
        ))))
}

/// Vertical 10px red/blue stripes plus a blur element with the given classes.
///
/// Stripes make the blur detectable at every probe point: inside the element
/// the colors mix, outside they stay pure.
fn stripes_with_blur(extra: &str) -> impl View {
    let stripes = (0..20).map(|index| {
        let color = if index % 2 == 0 { "ff0000" } else { "0000ff" };
        div().class(cls(&format!(
            "absolute top-0 left-[{}px] w-[10px] h-[200px] bg-[#{color}]",
            10 * index
        )))
    });
    div()
        .class(cls("relative w-[200px] h-[200px]"))
        .children(stripes)
        .child(div().class(cls(&format!(
            "absolute top-[50px] left-[40px] w-[120px] h-[100px] {extra}"
        ))))
}

#[test]
fn backdrop_blur_with_own_opacity_fades_the_group() {
    // The blurred backdrop must sit inside the element's group and fade with
    // the element's own opacity: at opacity 0.5 a pixel inside the element is
    // halfway between the sharp backdrop and the blurred rendering.
    let Some(mut sharp_app) = app_with(bars_with_blur("backdrop-blur-none")) else {
        return;
    };
    let Some(mut blurred_app) = app_with(bars_with_blur("backdrop-blur-md")) else {
        return;
    };
    let Some(mut half_app) = app_with(bars_with_blur("backdrop-blur-md opacity-50")) else {
        return;
    };
    let sharp = sharp_app.screenshot().expect("screenshot");
    let blurred = blurred_app.screenshot().expect("screenshot");
    let half = half_app.screenshot().expect("screenshot");

    for (x, y) in [(100, 100), (60, 100), (140, 100), (100, 60), (100, 140)] {
        let expected = midpoint(pixel(&sharp, x, y), pixel(&blurred, x, y));
        let actual = pixel(&half, x, y);
        assert!(
            max_delta(actual, expected) <= 8,
            "pixel ({x}, {y}): half {actual:?} not near midpoint {expected:?} \
             (sharp {:?}, blurred {:?})",
            pixel(&sharp, x, y),
            pixel(&blurred, x, y),
        );
    }
    // Outside the element nothing changes.
    assert_eq!(
        pixel(&half, 100, 20),
        pixel(&sharp, 100, 20),
        "outside the element stays sharp"
    );
    // The half rendering really blurs: the edge inside the element mixes.
    let center = pixel(&half, 100, 100);
    assert!(
        center[0] > 40 && center[2] > 40,
        "edge inside the element should mix, got {center:?}"
    );
}

#[test]
fn backdrop_blur_fade_ends_without_a_jump() {
    // A dialog backdrop fading in: opacity transitions 0 -> 1 while the
    // element carries a backdrop blur. The frame just before the end uses the
    // offscreen group path, the final frame the direct path at opacity 1;
    // neither may jump.
    let state = signal(String::from("closed"));
    let root = div()
        .class(cls("relative w-[200px] h-[200px]"))
        .child(div().class(cls(
            "absolute top-0 left-0 w-[100px] h-[200px] bg-[#ff0000]",
        )))
        .child(div().class(cls(
            "absolute top-0 left-[100px] w-[100px] h-[200px] bg-[#0000ff]",
        )))
        .child(div().attr("data-state", state).class(cls(
            "absolute top-[50px] left-[40px] w-[120px] h-[100px] backdrop-blur-md \
                     opacity-0 transition-opacity duration-1000 ease-linear \
                     data-[state=open]:opacity-100",
        )));
    let Some(mut app) = app_with(root) else {
        return;
    };
    let before = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&before, 100, 100),
        pixel(&before, 100, 20),
        "at opacity 0 the element paints nothing"
    );

    state.set(String::from("open"));
    let mut previous = pixel(&before, 100, 100);
    let mut final_image = before.clone();
    for _ in 0..63 {
        app.advance_time(Duration::from_millis(16))
            .expect("advance");
        let image = app.screenshot().expect("screenshot");
        let current = pixel(&image, 100, 100);
        assert!(
            max_delta(current, previous) <= 10,
            "jump during the fade: {previous:?} -> {current:?}"
        );
        previous = current;
        final_image = image;
    }

    // The final frame matches a static opacity-1 rendering of the same scene.
    let Some(mut reference_app) = app_with(bars_with_blur("backdrop-blur-md")) else {
        return;
    };
    let reference = reference_app.screenshot().expect("screenshot");
    for (x, y) in [(100, 100), (60, 100), (140, 100), (100, 20)] {
        assert!(
            max_delta(pixel(&final_image, x, y), pixel(&reference, x, y)) <= 3,
            "final frame at ({x}, {y}) differs from the static reference: \
             {:?} vs {:?}",
            pixel(&final_image, x, y),
            pixel(&reference, x, y),
        );
    }
}

#[test]
fn backdrop_blur_scale_in_ends_without_a_jump() {
    // A popover scaling in: the transform transition reaches the identity,
    // where the element switches from the offscreen group path to the direct
    // path. The frames around the switch must not jump.
    let state = signal(String::from("closed"));
    let root = div()
        .class(cls("relative w-[200px] h-[200px]"))
        .child(div().class(cls(
            "absolute top-0 left-0 w-[100px] h-[200px] bg-[#ff0000]",
        )))
        .child(div().class(cls(
            "absolute top-0 left-[100px] w-[100px] h-[200px] bg-[#0000ff]",
        )))
        .child(div().attr("data-state", state).class(cls(
            "absolute top-[50px] left-[40px] w-[120px] h-[100px] backdrop-blur-md \
                     scale-95 transition-transform duration-1000 ease-linear \
                     data-[state=open]:scale-100",
        )));
    let Some(mut app) = app_with(root) else {
        return;
    };
    let before = app.screenshot().expect("screenshot");

    state.set(String::from("open"));
    let mut previous = pixel(&before, 100, 100);
    let mut final_image = before.clone();
    for _ in 0..63 {
        app.advance_time(Duration::from_millis(16))
            .expect("advance");
        let image = app.screenshot().expect("screenshot");
        let current = pixel(&image, 100, 100);
        assert!(
            max_delta(current, previous) <= 10,
            "jump during the scale-in: {previous:?} -> {current:?}"
        );
        previous = current;
        final_image = image;
    }

    let Some(mut reference_app) = app_with(bars_with_blur("backdrop-blur-md")) else {
        return;
    };
    let reference = reference_app.screenshot().expect("screenshot");
    for (x, y) in [(100, 100), (60, 100), (140, 100)] {
        assert!(
            max_delta(pixel(&final_image, x, y), pixel(&reference, x, y)) <= 3,
            "final frame at ({x}, {y}) differs from the static reference: \
             {:?} vs {:?}",
            pixel(&final_image, x, y),
            pixel(&reference, x, y),
        );
    }
}

#[test]
fn backdrop_blur_with_scale_and_rounded_corners() {
    // A scaled element with rounded corners: the blur must sample what lies
    // behind the transformed box and be masked by the transformed rounded
    // box. Stripes make the blur visible at every probe.
    let Some(mut app) = app_with(stripes_with_blur(
        "scale-110 rounded-[20px] backdrop-blur-md",
    )) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");

    // The transformed box spans (34,45)-(166,155) with corner radius 22.
    let center = pixel(&image, 100, 100);
    assert!(
        center[0] > 40 && center[2] > 40,
        "center should mix the stripes, got {center:?}"
    );
    // Inside the transformed box but outside the untransformed one the blur
    // still applies (x = 36 is a blue stripe).
    let inside = pixel(&image, 36, 100);
    assert!(
        inside[0] > 40 && inside[2] > 40,
        "inside the transformed box the stripes should mix, got {inside:?}"
    );
    // Outside the transformed box the stripes stay pure.
    let outside = pixel(&image, 170, 100);
    assert!(
        outside[2] > 240 && outside[0] < 30,
        "outside the transformed box the stripe stays pure, got {outside:?}"
    );
    // Outside the transformed rounded corner (arc center (56,67), radius 22)
    // the backdrop stays sharp even inside the bounding box.
    let corner = pixel(&image, 38, 49);
    assert!(
        corner[2] > 240 && corner[0] < 30,
        "outside the transformed corner the stripe stays pure, got {corner:?}"
    );
    // Inside the corner arc the stripes mix.
    let arc = pixel(&image, 56, 49);
    assert!(
        arc[0] > 40 && arc[2] > 40,
        "inside the transformed corner arc the stripes should mix, got {arc:?}"
    );
}

#[test]
fn backdrop_blur_with_overflow_hidden_and_rounded_corners() {
    // A panel with rounded corners, overflow hidden, a backdrop blur, and its
    // own opacity: the content clips to the rounded box while the blurred
    // backdrop fills it, both fading with the panel's opacity.
    let root = div()
        .class(cls("relative w-[200px] h-[200px]"))
        .child(div().class(cls(
            "absolute top-0 left-0 w-[100px] h-[200px] bg-[#ff0000]",
        )))
        .child(div().class(cls(
            "absolute top-0 left-[100px] w-[100px] h-[200px] bg-[#0000ff]",
        )))
        .child(
            div()
                .class(cls(
                    "absolute top-[50px] left-[40px] w-[120px] h-[100px] rounded-[20px] \
                     overflow-hidden backdrop-blur-md opacity-90",
                ))
                .child(div().class(cls("absolute top-0 left-0 w-[120px] h-[40px] bg-[#00ff00]"))),
        );
    let Some(mut app) = app_with(root) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");

    // The blurred backdrop mixes the edge inside the panel.
    let center = pixel(&image, 100, 100);
    assert!(
        center[0] > 40 && center[2] > 40,
        "center should mix, got {center:?}"
    );
    // The green content strip shows inside the panel, faded by opacity 0.9.
    let content = pixel(&image, 100, 60);
    assert!(
        content[1] > 200 && content[0] < 60,
        "green content should show inside the panel, got {content:?}"
    );
    // Outside the rounded corner (local (5,5), arc center (20,20) radius 20)
    // the panel paints nothing and the sharp backdrop shows.
    assert_eq!(
        pixel(&image, 45, 55),
        [255, 0, 0, 255],
        "outside the rounded corner the backdrop stays sharp red"
    );
    // Inside the corner arc the content is clipped in, not cut off.
    let arc = pixel(&image, 58, 68);
    assert!(
        arc[1] > 150,
        "inside the corner arc the green content should show, got {arc:?}"
    );
}

#[test]
fn backdrop_blur_with_own_opacity_inside_opacity_group() {
    // An opacity group bounds what the backdrop blur can sample: the element
    // with its own opacity inside the group must blur the group's content,
    // not the window behind the group.
    let root = div()
        .class(cls("relative w-[200px] h-[200px] opacity-50"))
        .child(div().class(cls(
            "absolute top-0 left-0 w-[100px] h-[200px] bg-[#ff0000]",
        )))
        .child(div().class(cls(
            "absolute top-0 left-[100px] w-[100px] h-[200px] bg-[#0000ff]",
        )))
        .child(div().class(cls(
            "absolute top-[50px] left-[40px] w-[120px] h-[100px] backdrop-blur-md opacity-80",
        )));
    let Some(mut app) = app_with(root) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");

    // The center mixes red and blue: the blur sampled the group's bars. If it
    // had sampled the (empty) window behind the group, the edge would stay
    // sharp with a single dominant channel.
    let center = pixel(&image, 100, 100);
    assert!(
        center[0] > 40 && center[2] > 40,
        "edge inside the group blur should mix, got {center:?}"
    );
    assert!(
        center[3] > 100 && center[3] < 156,
        "group opacity should halve alpha, got {center:?}"
    );
    let outside = pixel(&image, 50, 20);
    assert!(
        outside[0] > 240 && outside[3] > 100 && outside[3] < 156,
        "sharp red at group opacity outside the element, got {outside:?}"
    );
}

#[test]
fn backdrop_blur_with_own_opacity_at_scale_factor_two() {
    // The same group fade at window scale 2: all geometry and the blur radius
    // double in physical pixels.
    let Some(mut sharp_app) = app_with_scale(bars_with_blur("backdrop-blur-none"), 2.0) else {
        return;
    };
    let Some(mut blurred_app) = app_with_scale(bars_with_blur("backdrop-blur-md"), 2.0) else {
        return;
    };
    let Some(mut half_app) = app_with_scale(bars_with_blur("backdrop-blur-md opacity-50"), 2.0)
    else {
        return;
    };
    let sharp = sharp_app.screenshot().expect("screenshot");
    let blurred = blurred_app.screenshot().expect("screenshot");
    let half = half_app.screenshot().expect("screenshot");
    assert_eq!((half.width, half.height), (400, 400), "physical size");

    for (x, y) in [(200, 200), (120, 200), (280, 200), (200, 120)] {
        let expected = midpoint(pixel(&sharp, x, y), pixel(&blurred, x, y));
        let actual = pixel(&half, x, y);
        assert!(
            max_delta(actual, expected) <= 8,
            "pixel ({x}, {y}): half {actual:?} not near midpoint {expected:?} \
             (sharp {:?}, blurred {:?})",
            pixel(&sharp, x, y),
            pixel(&blurred, x, y),
        );
    }
    assert_eq!(
        pixel(&half, 200, 40),
        pixel(&sharp, 200, 40),
        "outside the element stays sharp"
    );
}

#[test]
fn backdrop_blur_updates_when_the_content_behind_changes() {
    // The paint cache must not keep a stale backdrop: when only the content
    // behind the element changes, the next frame samples the new content.
    let state = signal(String::from("a"));
    let left_state = state;
    let right_state = state;
    let root = div()
        .class(cls("relative w-[200px] h-[200px]"))
        .child(
            div()
                .attr("data-state", left_state)
                .class(cls("absolute top-0 left-0 w-[100px] h-[200px] \
                     data-[state=a]:bg-[#ff0000] data-[state=b]:bg-[#00ff00]")),
        )
        .child(
            div()
                .attr("data-state", right_state)
                .class(cls("absolute top-0 left-[100px] w-[100px] h-[200px] \
                     data-[state=a]:bg-[#0000ff] data-[state=b]:bg-[#ffff00]")),
        )
        .child(div().class(cls(
            "absolute top-[50px] left-[40px] w-[120px] h-[100px] backdrop-blur-md opacity-50",
        )));
    let Some(mut app) = app_with(root) else {
        return;
    };
    let first = app.screenshot().expect("screenshot");
    let center = pixel(&first, 100, 100);
    assert!(
        center[0] > 40 && center[2] > 40 && center[1] < 40,
        "red/blue mix expected, got {center:?}"
    );

    state.set(String::from("b"));
    let second = app.screenshot().expect("screenshot");
    let updated = pixel(&second, 100, 100);
    assert!(
        updated[1] > 40 && updated[2] < 40,
        "green/yellow mix expected after the change, got {updated:?} (stale backdrop?)"
    );
    assert_eq!(
        pixel(&second, 50, 20),
        [0, 255, 0, 255],
        "the bar behind the element changed to green"
    );
}

#[test]
fn backdrop_blur_with_rotation_samples_the_bounding_box() {
    // Rotation is approximated: the copy region is the axis-aligned bounding
    // box of the transformed element and the sampled image does not rotate,
    // while the mask still follows the rotated box exactly (documented in
    // docs/content/5.reference/tailwind-differences.md). The center must blur and points outside
    // the rotated box must stay sharp.
    let Some(mut app) = app_with(stripes_with_blur("rotate-45 backdrop-blur-md")) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");

    let center = pixel(&image, 100, 100);
    assert!(
        center[0] > 40 && center[2] > 40,
        "center of the rotated element should mix, got {center:?}"
    );
    // (25,30) lies inside the axis-aligned bounding box of the rotated
    // element but outside the rotated box itself: the mask follows the
    // rotated box, so the stripe stays pure (x = 25 is a red stripe).
    let outside = pixel(&image, 25, 30);
    assert!(
        outside[0] > 240 && outside[2] < 30,
        "outside the rotated box the stripe stays pure, got {outside:?}"
    );
}
#[test]
fn own_blur_inside_scrolled_container_paints_clips_and_hit_tests() {
    let Some(mut app) = app_with(view! {
        <div class="w-[200px] h-[200px]">
            <div test_id="scroll" class="w-[200px] h-[100px] overflow-y-auto">
                <div class="w-[200px] h-[300px]">
                    <div class="h-[50px]"></div>
                    <div test_id="blurred" class="relative w-[100px] h-[100px] blur-sm">
                        <div class="absolute top-0 left-0 w-[50px] h-[100px] bg-[#ff0000] pointer-events-none"></div>
                        <div class="absolute top-0 left-[50px] w-[50px] h-[100px] bg-[#0000ff] pointer-events-none"></div>
                    </div>
                </div>
            </div>
        </div>
    }) else {
        return;
    };

    let image = app.screenshot().expect("screenshot");
    let center = pixel(&image, 50, 75);
    assert!(
        center[0] > 40 && center[2] > 40,
        "blurred edge mixes at the layout position, got {center:?}"
    );
    assert_eq!(
        pixel(&image, 50, 25)[3],
        0,
        "above the blurred element stays empty"
    );
    assert_eq!(
        pixel(&image, 50, 105)[3],
        0,
        "scroll container clips the blurred element at its bottom edge"
    );

    let scroll_id = app
        .query_one(&rui::test::Query::by_test_id("scroll"))
        .expect("scroll container")
        .node_id();
    let blurred_id = app
        .query_one(&rui::test::Query::by_test_id("blurred"))
        .expect("blurred element")
        .node_id();
    assert_eq!(
        app.tree().hit_test(Point::new(50.0, 75.0)),
        Some(blurred_id),
        "hit test finds the blurred element at its layout position"
    );

    // Scroll down 100: the element moves to visible y = -50..50.
    app.tree_mut()
        .set_scroll_offset(scroll_id, Point::new(0.0, 100.0));
    let image = app.screenshot().expect("screenshot");
    let center = pixel(&image, 50, 25);
    assert!(
        center[0] > 40 && center[2] > 40,
        "blurred edge mixes at the scrolled position, got {center:?}"
    );
    assert_eq!(
        pixel(&image, 50, 90)[3],
        0,
        "below the scrolled blurred element stays empty"
    );
    assert_eq!(
        app.tree().hit_test(Point::new(50.0, 25.0)),
        Some(blurred_id),
        "hit test finds the blurred element at the scrolled position"
    );

    // Scroll back: the paint-cached blurred element returns to its position.
    app.tree_mut()
        .set_scroll_offset(scroll_id, Point::new(0.0, 0.0));
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 50, 25)[3],
        0,
        "restored position above the blurred element is empty again"
    );
    let center = pixel(&image, 50, 75);
    assert!(
        center[0] > 40 && center[2] > 40,
        "paint-cached blurred element is correct after scrolling back, got {center:?}"
    );
}

#[test]
fn backdrop_blur_inside_scrolled_container_paints_clips_and_hit_tests() {
    let Some(mut app) = app_with(view! {
        <div class="w-[200px] h-[200px]">
            <div test_id="scroll" class="w-[200px] h-[100px] overflow-y-auto">
                <div class="relative w-[200px] h-[300px]">
                    <div class="absolute top-0 left-0 w-[100px] h-[300px] bg-[#ff0000]"></div>
                    <div class="absolute top-0 left-[100px] w-[100px] h-[300px] bg-[#0000ff]"></div>
                    <div
                        test_id="blurred"
                        class="absolute top-[50px] left-[20px] w-[160px] h-[100px] backdrop-blur-md"
                    ></div>
                </div>
            </div>
        </div>
    }) else {
        return;
    };

    let image = app.screenshot().expect("screenshot");
    let center = pixel(&image, 100, 75);
    assert!(
        center[0] > 40 && center[2] > 40,
        "backdrop edge mixes inside the blur at the layout position, got {center:?}"
    );
    assert_eq!(
        pixel(&image, 99, 25),
        [255, 0, 0, 255],
        "above the blur the backdrop stays sharp red"
    );
    assert_eq!(
        pixel(&image, 101, 25),
        [0, 0, 255, 255],
        "above the blur the backdrop stays sharp blue"
    );
    assert_eq!(
        pixel(&image, 100, 105)[3],
        0,
        "scroll container clips the blurred backdrop region"
    );

    let scroll_id = app
        .query_one(&rui::test::Query::by_test_id("scroll"))
        .expect("scroll container")
        .node_id();
    let blurred_id = app
        .query_one(&rui::test::Query::by_test_id("blurred"))
        .expect("blurred element")
        .node_id();
    assert_eq!(
        app.tree().hit_test(Point::new(100.0, 75.0)),
        Some(blurred_id),
        "hit test finds the blurred element at its layout position"
    );

    // Scroll down 60: the blur region moves to visible y = -10..90.
    app.tree_mut()
        .set_scroll_offset(scroll_id, Point::new(0.0, 60.0));
    let image = app.screenshot().expect("screenshot");
    let center = pixel(&image, 100, 25);
    assert!(
        center[0] > 40 && center[2] > 40,
        "backdrop edge mixes at the scrolled position, got {center:?}"
    );
    assert_eq!(
        pixel(&image, 99, 95),
        [255, 0, 0, 255],
        "below the scrolled blur the backdrop stays sharp red"
    );
    assert_eq!(
        pixel(&image, 101, 95),
        [0, 0, 255, 255],
        "below the scrolled blur the backdrop stays sharp blue"
    );
    assert_eq!(
        app.tree().hit_test(Point::new(100.0, 25.0)),
        Some(blurred_id),
        "hit test finds the blurred element at the scrolled position"
    );

    // Scroll back: the paint-cached backdrop blur is correct at offset 0.
    app.tree_mut()
        .set_scroll_offset(scroll_id, Point::new(0.0, 0.0));
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 99, 25),
        [255, 0, 0, 255],
        "restored position above the blur is sharp red again"
    );
    assert_eq!(
        pixel(&image, 101, 25),
        [0, 0, 255, 255],
        "restored position above the blur is sharp blue again"
    );
    let center = pixel(&image, 100, 75);
    assert!(
        center[0] > 40 && center[2] > 40,
        "paint-cached backdrop blur is correct after scrolling back, got {center:?}"
    );
}

/// Copies the top-left `width` x `height` pixels of an image.
fn crop_top_left(image: &Image, width: u32, height: u32) -> Image {
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        let start = (y * image.width * 4) as usize;
        let end = start + (width * 4) as usize;
        data.extend_from_slice(&image.data[start..end]);
    }
    Image::new(width, height, data)
}

#[test]
fn blurred_child_outside_clip_matches_larger_clip_crop() {
    let Some(mut clipped) = app_with(view! {
        <div class="relative w-[200px] h-[200px] bg-[#000000]">
            <div class="absolute top-0 left-0 w-[100px] h-[100px] overflow-hidden">
                <div class="absolute left-[10px] top-[135px] w-[20px] h-[20px] blur-[10px]">
                    <div class="absolute left-0 -top-[20px] w-[20px] h-[10px] bg-[#0000ff]"></div>
                </div>
            </div>
        </div>
    }) else {
        return;
    };
    let clipped_image = clipped.screenshot().expect("screenshot");

    let Some(mut unclipped) = app_with(view! {
        <div class="relative w-[200px] h-[200px] bg-[#000000]">
            <div class="absolute top-0 left-0 w-[200px] h-[200px] overflow-hidden">
                <div class="absolute left-[10px] top-[135px] w-[20px] h-[20px] blur-[10px]">
                    <div class="absolute left-0 -top-[20px] w-[20px] h-[10px] bg-[#0000ff]"></div>
                </div>
            </div>
        </div>
    }) else {
        return;
    };
    let unclipped_image = unclipped.screenshot().expect("screenshot");

    let clipped_crop = crop_top_left(&clipped_image, 100, 100);
    let unclipped_crop = crop_top_left(&unclipped_image, 100, 100);
    let diff = rui::test::compare_images(
        &unclipped_crop,
        &clipped_crop,
        rui::test::Tolerance::default(),
    );
    assert!(
        diff.is_match(),
        "blur bleed inside the clip must match the unclipped crop: {} differing pixels",
        diff.different_pixels
    );
}
