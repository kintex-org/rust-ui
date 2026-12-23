//! Light and dark pictures of the main screens with fixed notes. Update with
//! `RUI_UPDATE_SNAPSHOTS=1 cargo test -p notes --test snapshots`.
//!
//! The goldens were recorded on macOS, so the tests pin the shortcut labels
//! to that platform; without the pin a host with other conventions renders
//! `Ctrl+…` where the goldens show `⌘…`.

mod support;

use rui::shortcut::TextPlatform;
use rui::test::{HeadlessApp, TestError, Tolerance, assert_snapshot_with};
use support::{click, open_with, sample, settle, tree_row};

fn check(name: &str, app: &mut HeadlessApp) -> Result<(), TestError> {
    let image = app.screenshot()?;
    assert_snapshot_with(
        name,
        &image,
        Tolerance {
            max_channel_delta: 3,
            max_different_fraction: 0.002,
        },
    );
    Ok(())
}

#[test]
fn main_screens() -> Result<(), TestError> {
    TextPlatform::pin(TextPlatform::MacOs);
    for dark in [false, true] {
        let theme = if dark { "dark" } else { "light" };
        let inline: notes::BlockingRunner = std::rc::Rc::new(|job| job());
        let (mut app, state) = open_with(sample(), inline, dark);
        check(&format!("empty-{theme}"), &mut app)?;
        click(&mut app, tree_row("work"))?;
        click(&mut app, tree_row("Project plan"))?;
        click(&mut app, tree_row("Welcome"))?;
        check(&format!("editor-{theme}"), &mut app)?;
        state.menu("show-split");
        settle(&mut app);
        check(&format!("split-{theme}"), &mut app)?;
        state.menu("search");
        settle(&mut app);
        app.type_text("welcome")?;
        settle(&mut app);
        check(&format!("search-{theme}"), &mut app)?;
    }
    Ok(())
}

#[test]
fn welcome_dialog_and_reading_view() -> Result<(), TestError> {
    TextPlatform::pin(TextPlatform::MacOs);
    for dark in [false, true] {
        let theme = if dark { "dark" } else { "light" };
        let size = rui::geom::Size::new(support::WIDTH, support::HEIGHT);
        let state = notes::AppState::new(std::rc::Rc::new(|job| job()), None);
        let view = notes::app_view(state);
        let mut app = if dark {
            HeadlessApp::new_with_dark_mode(size, 1.0, view, true)?
        } else {
            HeadlessApp::new(size, 1.0, view)?
        };
        settle(&mut app);
        check(&format!("welcome-{theme}"), &mut app)?;

        let fs = sample();
        let inline: notes::BlockingRunner = std::rc::Rc::new(|job| job());
        let (mut app, state) = open_with(fs.clone(), inline, dark);
        click(&mut app, tree_row("Ideas"))?;
        app.type_text("Edited here. ")?;
        fs.write("Ideas.md", "Edited elsewhere.");
        settle(&mut app);
        check(&format!("conflict-{theme}"), &mut app)?;
        click(&mut app, rui::test::Query::by_test_id("load-theirs"))?;
        click(&mut app, tree_row("work"))?;
        click(&mut app, tree_row("Project plan"))?;
        state.menu("show-preview");
        settle(&mut app);
        check(&format!("reading-{theme}"), &mut app)?;
        state.menu("new-note");
        settle(&mut app);
        app.type_text("con")?;
        app.key("Enter")?;
        settle(&mut app);
        check(&format!("name-{theme}"), &mut app)?;
    }
    Ok(())
}
