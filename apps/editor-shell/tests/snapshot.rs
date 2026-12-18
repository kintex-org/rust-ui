//! Snapshot tests of the editor shell in light and dark.
//!
//! The viewport content is deterministic: the scene renders without a time
//! component, the camera is at its default value. Before the screenshot the
//! test renders the scene once into the viewport texture, like `apps/cube`.

mod support;

use std::time::Duration;

use rui::test::{Query, Tolerance, assert_snapshot_with};

fn tolerance() -> Tolerance {
    Tolerance {
        max_channel_delta: 3,
        max_different_fraction: 0.002,
    }
}

#[test]
fn editor_shell_light_snapshot() {
    let Some(mut fx) = support::app() else {
        return;
    };
    // The first frame runs the layout and reports the viewport size.
    let _ = fx.app.screenshot().expect("first frame");
    fx.state.render_frame(fx.app.renderer());
    let image = fx.app.screenshot().expect("screenshot");
    assert_snapshot_with("editor-shell/light", &image, tolerance());
}

#[test]
fn editor_shell_dark_snapshot() {
    let Some(mut fx) = support::app() else {
        return;
    };
    let _ = fx.app.screenshot().expect("first frame");
    fx.app.set_dark_mode(true).expect("dark mode");
    // Color transitions (`transition-colors`) start with the theme change; the
    // capture waits for them so that it shows the final state.
    fx.app
        .advance_time(Duration::from_millis(400))
        .expect("transitions finish");
    fx.state.render_frame(fx.app.renderer());
    let image = fx.app.screenshot().expect("screenshot");
    assert_snapshot_with("editor-shell/dark", &image, tolerance());
}

#[test]
fn viewport_renders_the_scene_and_selection_changes_it() {
    let Some(mut fx) = support::app() else {
        return;
    };
    let _ = fx.app.screenshot().expect("first frame");
    fx.state.render_frame(fx.app.renderer());
    let first = fx.app.screenshot().expect("screenshot");

    // A different selection brightens a different object.
    let second = fx.state.scene.get().objects()[1].id;
    fx.state.select(Some(second));
    fx.state.render_frame(fx.app.renderer());
    let second_image = fx.app.screenshot().expect("screenshot");

    let viewport = fx
        .app
        .query_one(&Query::by_test_id("viewport"))
        .expect("viewport");
    let bounds = viewport.bounds;
    let mut differences = 0_u32;
    for y in 0..first.height {
        for x in 0..first.width {
            let offset = ((y * first.width + x) * 4) as usize;
            if first.data[offset..offset + 4] != second_image.data[offset..offset + 4] {
                let inside = x as f32 >= bounds.origin.x
                    && (x as f32) < bounds.origin.x + bounds.size.width
                    && y as f32 >= bounds.origin.y
                    && (y as f32) < bounds.origin.y + bounds.size.height;
                if inside {
                    differences += 1;
                }
            }
        }
    }
    assert!(
        differences > 100,
        "selecting another object must repaint the viewport, got {differences} differing pixels"
    );
}
