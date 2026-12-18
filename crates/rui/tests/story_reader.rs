//! Story registration and section reader tests across several modules.

#[path = "story_fixture/button.rs"]
mod button;

#[path = "story_fixture/card.rs"]
mod card;

#[path = "story_fixture/anim.rs"]
mod anim;

use rui::scene::Image;
use rui::style::{Class, ComputedStyle, ResolveCx, Rgba, Theme, parse_class, resolve};
use rui::test::{StoryImage, StoryRenderError, StoryRenderOptions, render_story, stories};

fn class(source: &str) -> Class {
    parse_class(source, &Theme::default())
        .unwrap_or_else(|diagnostics| panic!("parse failed for `{source}`: {diagnostics:?}"))
}

fn resolved(source: &str) -> ComputedStyle {
    let class = class(source);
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

fn pixel(image: &Image, x: u32, y: u32) -> [u8; 4] {
    let offset = ((y * image.width + x) * 4) as usize;
    image.data[offset..offset + 4]
        .try_into()
        .expect("pixel inside image")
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

fn decode(image: &StoryImage) -> Image {
    rui::render::png_to_image(&image.png).expect("decode story PNG")
}

fn render_named(name: &str, options: &StoryRenderOptions) -> Option<StoryImage> {
    let story = stories()
        .into_iter()
        .find(|story| story.name == name)
        .unwrap_or_else(|| panic!("story {name} is registered"));
    match render_story(&story, options) {
        Ok(image) => Some(image),
        Err(StoryRenderError::Render(message)) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless story test requires a wgpu adapter: {message}");
            }
            eprintln!("skipping headless story test: {message}");
            None
        }
        Err(other) => panic!("unexpected story render error: {other}"),
    }
}

fn registered() -> Vec<rui::test::Story> {
    let stories = stories();
    assert!(
        stories.iter().all(|story| !story.id.is_empty()),
        "sentinel entries must be filtered out"
    );
    stories
}

#[test]
fn lists_stories_from_several_modules() {
    let stories = registered();
    let summary: Vec<(&str, &str)> = stories
        .iter()
        .map(|story| (story.component.as_str(), story.name.as_str()))
        .collect();
    assert!(summary.contains(&("button", "outline")), "{summary:?}");
    assert!(summary.contains(&("button", "filled")), "{summary:?}");
    assert!(summary.contains(&("card", "card")), "{summary:?}");
    let outline = stories
        .iter()
        .find(|story| story.component == "button" && story.name == "outline")
        .expect("button outline story");
    assert!(
        outline.source_file.ends_with("story_fixture/button.rs"),
        "{}",
        outline.source_file
    );
    let mut parts = outline.id.rsplitn(3, ':');
    let column = parts.next().expect("column");
    let line = parts.next().expect("line");
    assert!(column.chars().all(|ch| ch.is_ascii_digit()));
    assert!(line.chars().all(|ch| ch.is_ascii_digit()));
    assert_eq!(parts.next(), Some(outline.source_file.as_str()));
    // Sorted by source file, then id, then name.
    let mut sorted = stories.clone();
    sorted.sort_by(|a, b| (&a.source_file, &a.id, &a.name).cmp(&(&b.source_file, &b.id, &b.name)));
    assert_eq!(stories, sorted);
}

#[test]
fn renders_one_registered_story_headless() {
    let stories = registered();
    let story = stories
        .iter()
        .find(|story| story.component == "button" && story.name == "outline")
        .expect("button outline story")
        .clone();
    match render_story(&story, &StoryRenderOptions::default()) {
        Ok(image) => {
            assert_eq!((image.width, image.height), (320, 200));
            assert!(
                image
                    .png
                    .starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]),
                "expected PNG signature"
            );
        }
        Err(StoryRenderError::Render(message)) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless story test requires a wgpu adapter: {message}");
            }
            eprintln!("skipping headless story test: {message}");
        }
        Err(other) => panic!("unexpected story render error: {other}"),
    }
}

#[test]
fn dark_mode_before_first_frame_has_dark_end_colors() {
    let options = StoryRenderOptions {
        size: rui::geom::Size::new(320.0, 200.0),
        scale: 1.0,
        dark: true,
    };
    let Some(image) = render_named("transition_dark", &options) else {
        return;
    };
    let decoded = decode(&image);
    let root_bg = rgba_u8(resolved("bg-zinc-950").background_color);
    let child_bg = rgba_u8(resolved("bg-blue-500").background_color);
    assert_pixel(pixel(&decoded, 2, 2), root_bg, 2, "dark root background");
    assert_pixel(
        pixel(&decoded, 160, 100),
        child_bg,
        2,
        "dark child background",
    );
}

#[test]
fn fade_in_story_is_visible_after_settling() {
    let Some(image) = render_named("fade_in", &StoryRenderOptions::default()) else {
        return;
    };
    let decoded = decode(&image);
    let expected = rgba_u8(resolved("bg-zinc-900").background_color);
    assert_pixel(
        pixel(&decoded, 160, 100),
        expected,
        2,
        "fade-in must end fully visible",
    );
}

#[test]
fn spin_story_captures_at_a_deterministic_virtual_time() {
    let options = StoryRenderOptions::default();
    let Some(first) = render_named("spin", &options) else {
        return;
    };
    let Some(second) = render_named("spin", &options) else {
        return;
    };
    let first_decoded = decode(&first);
    let expected = rgba_u8(resolved("bg-zinc-900").background_color);
    assert_pixel(
        pixel(&first_decoded, 160, 100),
        expected,
        2,
        "spin element stays visible",
    );
    assert_eq!(
        first.png, second.png,
        "two renders of an infinite animation must be identical"
    );
}

#[test]
fn story_without_background_is_opaque_black_like_a_window() {
    let Some(image) = render_named("plain", &StoryRenderOptions::default()) else {
        return;
    };
    let decoded = decode(&image);
    assert_pixel(
        pixel(&decoded, 318, 198),
        [0, 0, 0, 255],
        0,
        "unset background must match an opaque window",
    );
}
