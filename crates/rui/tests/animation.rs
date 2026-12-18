//! End-to-end animation tests through the real headless pipeline: real Taffy
//! layout, real Parley text shaping, the real wgpu renderer, and the virtual
//! clock of [`HeadlessApp`]. The tests skip when no wgpu adapter is available,
//! unless `CI` or `RUI_REQUIRE_GPU` is set, in which case a missing adapter
//! fails the test.

use std::time::Duration;

use rui::events::{InputEvent, WindowEvent};
use rui::geom::Size;
use rui::reactive::signal;
use rui::scene::Image;
use rui::style::{
    Animation, Class, ComputedStyle, Easing, ResolveCx, Rgba, Theme, parse_class, resolve,
};
use rui::test::{HeadlessApp, Query};
use rui::traits::SystemSettings;
use rui::view::{Presence, View, div, text};

/// Creates a headless app, or returns `None` to skip when no GPU adapter is
/// available.
fn app(size: Size, root: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(size, 1.0, root) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless test: {error}");
            None
        }
    }
}

fn cls(source: &str) -> Class {
    parse_class(source, &Theme::default())
        .unwrap_or_else(|diagnostics| panic!("parse failed for `{source}`: {diagnostics:?}"))
}

/// Resolves a single class against the default theme with no interactive
/// state, to derive expected colors instead of hardcoding them.
fn resolved(source: &str) -> ComputedStyle {
    let class = cls(source);
    resolve(&[&class], &ResolveCx::default(), &ComputedStyle::default())
}

fn rgba_u8(color: Rgba) -> [u8; 4] {
    [
        (color.r * 255.0).round() as u8,
        (color.g * 255.0).round() as u8,
        (color.b * 255.0).round() as u8,
        (color.a * 255.0).round() as u8,
    ]
}

/// Component-wise midpoint, matching the sRGB-space interpolation of the
/// animation runtime.
fn midpoint(a: [u8; 4], b: [u8; 4]) -> [u8; 4] {
    let mut out = [0; 4];
    for (index, (a, b)) in a.into_iter().zip(b).enumerate() {
        out[index] = ((f32::from(a) + f32::from(b)) / 2.0).round() as u8;
    }
    out
}

fn pixel(image: &Image, x: u32, y: u32) -> [u8; 4] {
    let offset = ((y * image.width + x) * 4) as usize;
    image.data[offset..offset + 4]
        .try_into()
        .expect("pixel inside image")
}

fn channels_near(got: [u8; 4], expected: [u8; 4], tolerance: u8) -> bool {
    got.into_iter().zip(expected).all(|(got, expected)| {
        (i16::from(got) - i16::from(expected)).unsigned_abs() as u8 <= tolerance
    })
}

fn assert_pixel(got: [u8; 4], expected: [u8; 4], tolerance: u8, what: &str) {
    for (channel, (got_channel, expected_channel)) in got.into_iter().zip(expected).enumerate() {
        let diff = (i16::from(got_channel) - i16::from(expected_channel)).unsigned_abs() as u8;
        assert!(
            diff <= tolerance,
            "{what}: channel {channel} differs: got {got:?}, expected {expected:?} (tolerance {tolerance})"
        );
    }
}

/// Counts pixels in the rectangle `x..x + width`, `y..y + height` whose
/// channels are all within `tolerance` of `expected`.
fn count_near(
    image: &Image,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    expected: [u8; 4],
    tolerance: u8,
) -> usize {
    let mut count = 0;
    for py in y..y + height {
        for px in x..x + width {
            if channels_near(pixel(image, px, py), expected, tolerance) {
                count += 1;
            }
        }
    }
    count
}

fn luma(pixel: [u8; 4]) -> i32 {
    (i32::from(pixel[0]) + i32::from(pixel[1]) + i32::from(pixel[2])) / 3
}

#[test]
fn hover_transition_background_and_text_pixels() {
    let from_bg = rgba_u8(resolved("bg-black").background_color);
    let to_bg = rgba_u8(resolved("bg-white").background_color);
    let from_fg = rgba_u8(resolved("text-white").foreground);
    let to_fg = rgba_u8(resolved("text-red-500").foreground);

    let root = div().class(cls("bg-white")).child(
        div()
            .test_id("button")
            .class(cls(
                "w-40 h-20 px-4 py-2 bg-black text-white transition-colors duration-200 ease-linear hover:bg-white hover:text-red-500",
            ))
            .child(text("H")),
    );
    let Some(mut app) = app(Size::new(200.0, 120.0), root) else {
        return;
    };

    // 0 %: before any hover. The background probe sits in the padding left of
    // the glyph, the text probes scan the content area.
    let image = app.screenshot().expect("screenshot");
    assert_pixel(pixel(&image, 4, 4), from_bg, 2, "background at 0 %");
    assert!(
        count_near(&image, 16, 8, 144, 32, from_fg, 64) >= 8,
        "no text pixels found at 0 %"
    );

    // The hover frame starts the transition at t = 0 and still paints the
    // from values.
    app.hover(Query::by_test_id("button")).expect("hover");
    let image = app.screenshot().expect("screenshot");
    assert_pixel(pixel(&image, 4, 4), from_bg, 2, "background at hover start");
    assert!(
        count_near(&image, 16, 8, 144, 32, from_fg, 64) >= 8,
        "no text pixels found at hover start"
    );

    // 50 %: 100 ms into the 200 ms linear transition.
    app.advance_time(Duration::from_millis(100))
        .expect("advance");
    let image = app.screenshot().expect("screenshot");
    assert_pixel(
        pixel(&image, 4, 4),
        midpoint(from_bg, to_bg),
        3,
        "background at 50 %",
    );
    assert!(
        count_near(&image, 16, 8, 144, 32, midpoint(from_fg, to_fg), 64) >= 8,
        "no text pixels found at 50 %"
    );

    // 100 %: the transition has ended and no longer requests frames.
    app.advance_time(Duration::from_millis(100))
        .expect("advance");
    let image = app.screenshot().expect("screenshot");
    assert_pixel(pixel(&image, 4, 4), to_bg, 2, "background at 100 %");
    assert!(
        count_near(&image, 16, 8, 144, 32, to_fg, 64) >= 8,
        "no text pixels found at 100 %"
    );
    assert!(
        !app.needs_frame(),
        "frames requested after the transition ended"
    );
    assert!(
        app.animations_idle(),
        "animations still active after the transition ended"
    );
}

#[test]
fn presence_dialog_fades_out_until_removed() {
    let mut theme = Theme::default();
    theme.animate.insert(
        String::from("fade-out"),
        Animation {
            name: "fade-out",
            duration_ms: 200.0,
            delay_ms: 0.0,
            easing: Easing::Linear,
            iterations: 1.0,
        },
    );
    let open = signal(true);
    let state = signal(String::from("open"));
    let root = div()
        .class(cls("bg-white"))
        .child(Presence::new(open, move || {
            let fade_out = parse_class("data-[state=closed]:animate-fade-out", &theme)
                .unwrap_or_else(|diagnostics| panic!("parse failed: {diagnostics:?}"));
            div()
                .test_id("dialog")
                .attr("data-state", state)
                .class(fade_out)
                .class(cls("w-20 h-20 bg-black"))
        }));
    let Some(mut app) = app(Size::new(120.0, 120.0), root) else {
        return;
    };

    let image = app.screenshot().expect("screenshot");
    assert_pixel(
        pixel(&image, 10, 10),
        [0, 0, 0, 255],
        2,
        "dialog while open",
    );
    assert_eq!(
        app.query(&Query::by_test_id("dialog"))
            .expect("query")
            .len(),
        1,
        "dialog not mounted while open"
    );

    open.set(false);
    state.set(String::from("closed"));

    // Step through the exit with a fixed number of frames. The dialog is
    // black on a white background, so the luma of a pixel inside it rises as
    // the opacity falls; it must never fall again, because that would mean
    // the opacity rose. 24 frames at 16 ms cover the 200 ms fade-out plus
    // the removal.
    let mut previous = luma(pixel(&image, 10, 10));
    let mut saw_partial = false;
    for _ in 0..24 {
        app.advance_time(Duration::from_millis(16))
            .expect("advance");
        let image = app.screenshot().expect("screenshot");
        let current = luma(pixel(&image, 10, 10));
        assert!(
            current + 2 >= previous,
            "opacity rose during the exit: luma {previous} -> {current}"
        );
        if current > 20 && current < 235 {
            saw_partial = true;
        }
        previous = current;
    }
    assert!(
        saw_partial,
        "no intermediate opacity was painted during the exit"
    );
    assert!(
        app.query(&Query::by_test_id("dialog"))
            .expect("query")
            .is_empty(),
        "dialog still mounted after the exit animation"
    );
    let image = app.screenshot().expect("screenshot");
    assert_pixel(
        pixel(&image, 10, 10),
        [255, 255, 255, 255],
        2,
        "background after removal",
    );
    assert!(
        app.animations_idle(),
        "animations still active after removal"
    );
    assert!(!app.needs_frame(), "frames requested after removal");
}

#[test]
fn ping_scales_and_fades_at_fixed_times() {
    let root = div().class(cls("bg-white")).child(
        div()
            .test_id("ping")
            .class(cls("w-10 h-10 bg-black animate-ping")),
    );
    let Some(mut app) = app(Size::new(120.0, 120.0), root) else {
        return;
    };

    // t = 0: scale 1 and opacity 1, the 40x40 box sits at the origin.
    let image = app.screenshot().expect("screenshot");
    assert_pixel(
        pixel(&image, 20, 20),
        [0, 0, 0, 255],
        2,
        "ping center at t = 0",
    );
    assert_pixel(
        pixel(&image, 41, 20),
        [255, 255, 255, 255],
        2,
        "right of the box at t = 0",
    );

    // t = 100 ms: the cubic-bezier(0, 0, 0.2, 1) segment has scaled the box
    // past x = 41 while the opacity is still clearly above zero.
    app.advance_time(Duration::from_millis(100))
        .expect("advance");
    let image = app.screenshot().expect("screenshot");
    let probe = pixel(&image, 41, 20);
    assert!(
        luma(probe) < 230,
        "ping has not scaled past x = 41 at t = 100 ms: {probe:?}"
    );

    // t = 800 ms: past the 75 % keyframe the opacity holds at 0.
    app.advance_time(Duration::from_millis(700))
        .expect("advance");
    let image = app.screenshot().expect("screenshot");
    assert_pixel(
        pixel(&image, 20, 20),
        [255, 255, 255, 255],
        2,
        "ping center at t = 800 ms",
    );
}

#[test]
fn bounce_translates_by_element_height_at_fixed_times() {
    let root = div().class(cls("bg-white")).child(
        div()
            .test_id("bounce")
            .class(cls("w-10 h-10 bg-black animate-bounce")),
    );
    let Some(mut app) = app(Size::new(120.0, 120.0), root) else {
        return;
    };

    // t = 0: translateY(-25 % of the 40 px element height) = -10 px, so the
    // box covers y in -10..30.
    let image = app.screenshot().expect("screenshot");
    assert_pixel(
        pixel(&image, 20, 29),
        [0, 0, 0, 255],
        2,
        "inside the shifted box at t = 0",
    );
    assert_pixel(
        pixel(&image, 20, 31),
        [255, 255, 255, 255],
        2,
        "below the shifted box at t = 0",
    );

    // t = 500 ms: the 50 % keyframe is translateY(0), the box covers y in
    // 0..40.
    app.advance_time(Duration::from_millis(500))
        .expect("advance");
    let image = app.screenshot().expect("screenshot");
    assert_pixel(
        pixel(&image, 20, 35),
        [0, 0, 0, 255],
        2,
        "inside the box at t = 500 ms",
    );
    assert_pixel(
        pixel(&image, 20, 41),
        [255, 255, 255, 255],
        2,
        "below the box at t = 500 ms",
    );
}

#[test]
fn settings_change_stops_running_transition_through_app_input() {
    let faded = signal(false);
    let root = div().class(cls("bg-white")).child(
        div()
            .test_id("fade")
            .class(cls(
                "w-20 h-20 bg-black transition-opacity duration-500 ease-linear",
            ))
            .class_if(faded, cls("opacity-0")),
    );
    let Some(mut app) = app(Size::new(100.0, 100.0), root) else {
        return;
    };

    faded.set(true);
    app.advance_time(Duration::ZERO).expect("start transition");
    app.advance_time(Duration::from_millis(100))
        .expect("advance to intermediate frame");
    assert!(!app.animations_idle(), "transition did not start");

    let frames_before_settings = app.frames();
    app.input(InputEvent::Window(WindowEvent::SettingsChanged(
        SystemSettings {
            reduced_motion: true,
            ..SystemSettings::default()
        },
    )))
    .expect("dispatch platform settings");

    assert!(app.tree().reduced_motion());
    assert!(
        app.animations_idle(),
        "settings change did not finish the transition"
    );
    assert!(
        !app.needs_frame(),
        "finished transition requested more frames"
    );
    assert!(
        app.frames() > frames_before_settings,
        "settings change did not repaint the end state"
    );
    let image = app.screenshot().expect("screenshot");
    assert_pixel(
        pixel(&image, 10, 10),
        [255, 255, 255, 255],
        2,
        "reduced-motion end state",
    );
}

#[test]
fn wait_for_animations_includes_the_delay_phase() {
    let faded = signal(false);
    let root = div().class(cls("bg-white")).child(
        div()
            .test_id("fade")
            .class(cls(
                "w-20 h-20 bg-black transition-opacity duration-100 delay-100 ease-linear",
            ))
            .class_if(faded, cls("opacity-0")),
    );
    let Some(mut app) = app(Size::new(100.0, 100.0), root) else {
        return;
    };

    faded.set(true);
    app.advance_time(Duration::ZERO)
        .expect("start delayed transition");
    assert!(!app.animations_idle(), "delayed transition did not start");
    assert!(
        app.next_wakeup().is_some(),
        "delay phase did not schedule its wakeup"
    );

    let frames = app
        .wait_for_animations(Duration::from_millis(500))
        .expect("delayed transition finishes");
    assert!(frames > 0, "delayed transition rendered no frames");
    assert!(app.animations_idle(), "delayed transition is still pending");
    let image = app.screenshot().expect("screenshot");
    assert_pixel(
        pixel(&image, 10, 10),
        [255, 255, 255, 255],
        2,
        "delayed transition end state",
    );
}
