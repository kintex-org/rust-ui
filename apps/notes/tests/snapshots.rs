//! Light and dark pictures of the main screens with fixed notes. Update with
//! `RUI_UPDATE_SNAPSHOTS=1 cargo test -p notes --test snapshots`.

mod support;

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
