//! Light and dark pictures of the main screens with fixed data.
//!
//! The goldens were recorded on macOS, so the tests pin the shortcut labels
//! to that platform; without the pin a host with other conventions renders
//! `Ctrl+…` where the goldens show `⌘…`.

#[path = "support/fake.rs"]
mod fake;

use fake::{Ui, sample};
use rui::shortcut::TextPlatform;
use rui::test::{Tolerance, assert_snapshot_with};

fn both(ui: &mut Ui, name: &str) {
    for (dark, mode) in [(false, "light"), (true, "dark")] {
        ui.app.set_dark_mode(dark).expect("theme");
        ui.frame();
        ui.app
            .wait_for_animations(std::time::Duration::from_secs(2))
            .ok();
        let image = ui.app.screenshot().expect("screenshot");
        let tolerance = Tolerance {
            max_channel_delta: 3,
            max_different_fraction: 0.002,
        };
        assert_snapshot_with(&format!("{name}-{mode}"), &image, tolerance);
    }
}

#[test]
fn welcome() {
    TextPlatform::pin(TextPlatform::MacOs);
    let store = git_client::config::ConfigStore::in_memory();
    let Some(mut ui) = Ui::with_store(sample(), store) else {
        return;
    };
    both(&mut ui, "welcome");
}

#[test]
fn changes() {
    TextPlatform::pin(TextPlatform::MacOs);
    let Some(mut ui) = Ui::open(sample()) else {
        return;
    };
    ui.click_id("unstaged-src/forecast.rs");
    both(&mut ui, "changes");
}

#[test]
fn history() {
    TextPlatform::pin(TextPlatform::MacOs);
    let Some(mut ui) = Ui::open(sample()) else {
        return;
    };
    ui.command("2", false);
    both(&mut ui, "history");
}

#[test]
fn dialogs() {
    TextPlatform::pin(TextPlatform::MacOs);
    let mut data = sample();
    data.fail_next = Some(git_client::git::GitError::Failed {
        command: String::from("git push"),
        stderr: String::from(
            "To github.com:example/harbor.git\n ! [rejected]        feature/wind -> feature/wind (fetch first)\nerror: failed to push some refs to 'github.com:example/harbor.git'",
        ),
    });
    let Some(mut ui) = Ui::open(data) else {
        return;
    };
    ui.click_id("push");
    both(&mut ui, "error");
    ui.key("Escape");
    ui.command("k", false);
    both(&mut ui, "palette");
    ui.key("Escape");
    ui.click_id("discard-file");
    both(&mut ui, "discard");
}
