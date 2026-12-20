use super::*;
use rui::test::{HeadlessApp, Query, Tolerance, assert_snapshot_with};
use rui::{AccessRole, Size};
use std::io::Write;

fn app(size: Size, view: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(size, 1., view) {
        Ok(app) => Some(app),
        Err(e @ rui::test::TestError::Render(_))
            if std::env::var_os("CI").is_none()
                && std::env::var_os("RUI_REQUIRE_GPU").is_none() =>
        {
            // Direct stderr stays visible when libtest captures successful tests.
            let thread = std::thread::current();
            let name = thread.name().unwrap_or("showcase");
            writeln!(std::io::stderr(), "SKIP {name}: GPU unavailable ({e})").unwrap();
            None
        }
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn catalog_covers_registry_and_mounts() {
    let registry = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../registry/items");
    for entry in std::fs::read_dir(registry).unwrap() {
        let path = entry.unwrap().path();
        if path
            .extension()
            .is_some_and(|ext| ext == "json" || ext == "rs")
        {
            let id = path.file_stem().unwrap().to_str().unwrap();
            assert_eq!(PAGES.iter().filter(|p| p.id == id).count(), 1, "{id}");
        }
    }
    let mut ids = std::collections::HashSet::new();
    for page in PAGES {
        assert!(ids.insert(page.id));
        let mut tree = rui::tree::UiTree::new();
        let root = tree.mount_view(preview(*page));
        assert!(tree.node(root).is_some());
    }
}

#[test]
fn all_pages_render() {
    for page in PAGES {
        let Some(mut app) = app(Size::new(920., 640.), preview(*page)) else {
            return;
        };
        let title = app.query_one(&Query::by_test_id("title")).unwrap();
        assert!(
            title.bounds.size.width > 0. && title.bounds.size.width <= 920.,
            "{}",
            page.id
        );
        let sample = app.query_one(&Query::by_test_id("sample")).unwrap().bounds;
        assert!(
            sample.size.height > 48.
                && sample.origin.x >= 0.
                && sample.origin.x + sample.size.width <= 920.,
            "{} {sample:?}",
            page.id
        );
        for dark in [false, true] {
            app.set_dark_mode(dark).unwrap();
            let settle = std::time::Duration::from_secs(2);
            // These pages show animations that never end.
            if matches!(page.id, "spinner" | "skeleton" | "progress" | "sidebar") {
                app.advance_time(settle).unwrap();
            } else {
                app.wait_for_animations(settle).unwrap();
            }
            assert_eq!(app.screenshot().unwrap().height, 640);
        }
    }
}

#[test]
fn light_and_dark() {
    let Some(mut app) = app(Size::new(1080., 720.), Gallery) else {
        return;
    };
    for name in ["light", "dark"] {
        if name == "dark" {
            app.click(Query::by_test_id("theme")).unwrap();
            app.query_one(&Query::by_text("Light theme")).unwrap();
        }
        app.wait_for_animations(std::time::Duration::from_secs(2))
            .unwrap();
        let image = app.screenshot().unwrap();
        assert_snapshot_with(
            name,
            &image,
            Tolerance {
                max_channel_delta: 3,
                max_different_fraction: 0.002,
            },
        );
    }
}

#[test]
fn activate_disable_reset_and_search() {
    let Some(mut app) = app(Size::new(1080., 720.), Gallery) else {
        return;
    };
    let count = Query::by_role(AccessRole::Button).name("Count");
    app.click(count.clone()).unwrap();
    app.query_one(&Query::by_text("Last event · Click"))
        .unwrap();
    app.key("Enter").unwrap();
    app.query_one(&Query::by_text("Last event · Keyboard"))
        .unwrap();
    app.query_one(&Query::by_text("Clicks 2")).unwrap();
    app.click(Query::by_name("Disable")).unwrap();
    assert!(app.query_one(&count).unwrap().disabled);
    app.click(Query::by_test_id("reset")).unwrap();
    app.query_one(&Query::by_text("Clicks 0")).unwrap();
    assert!(!app.query_one(&count).unwrap().disabled);
    app.click(Query::by_name("Search")).unwrap();
    app.type_text("slider").unwrap();
    assert!(app.query(&Query::by_test_id("button")).unwrap().is_empty());
    app.click(Query::by_test_id("slider")).unwrap();
    app.query_one(&Query::by_name("Volume")).unwrap();
}

#[test]
fn dialog_restores_focus() {
    let Some(mut app) = app(Size::new(1080., 720.), Gallery) else {
        return;
    };
    app.click(Query::by_name("Search")).unwrap();
    app.type_text("dialog").unwrap();
    app.click(Query::by_test_id("dialog")).unwrap();
    let trigger = Query::by_role(AccessRole::Button).name("Edit profile");
    app.click(trigger.clone()).unwrap();
    assert!(app.query_one(&Query::by_name("Name")).unwrap().focused);
    app.key("Tab").unwrap();
    assert!(app.query_one(&Query::by_name("Username")).unwrap().focused);
    app.key("Escape").unwrap();
    app.wait_for_animations(std::time::Duration::from_secs(2))
        .unwrap();
    assert!(app.query_one(&trigger).unwrap().focused);
}

#[test]
fn slider_keyboard() {
    let Some(mut app) = app(Size::new(560., 360.), items::sliders()) else {
        return;
    };
    let thumb = Query::by_name("Volume");
    app.click(thumb.clone()).unwrap();
    assert!(app.query_one(&thumb).unwrap().focused);
    app.key("ArrowRight").unwrap();
    assert_eq!(app.query_one(&thumb).unwrap().value.as_deref(), Some("41"));
    app.query_one(&Query::by_text("41 %")).unwrap();
}

/// Every text on the hover card turns with the surface: it moves in step with
/// the title and is readable once the transition has ended.
#[test]
fn color_transition_keeps_all_texts_in_step() {
    use rui::events::{PointerKind, PointerPhase};
    use rui::scene::{Brush, SceneItem};
    use rui::{Point, Rect, Rgba};
    use std::time::Duration;

    /// Fill of the card and the text colors on it, in paint order.
    fn colors(app: &HeadlessApp, card: Rect) -> (Rgba, Vec<Rgba>) {
        fn walk(items: &[SceneItem], size: Size, fill: &mut Option<Rgba>, text: &mut Vec<Rgba>) {
            for item in items {
                match item {
                    SceneItem::Quad(quad) if quad.rect.size == size && fill.is_none() => {
                        if let Brush::Solid(color) = quad.fill {
                            *fill = Some(color);
                        }
                    }
                    SceneItem::GlyphRun(run) => text.push(run.color),
                    SceneItem::Layer(layer) => walk(&layer.items, size, fill, text),
                    _ => {}
                }
            }
        }
        let (mut fill, mut text) = (None, Vec::new());
        for layer in app.scene().layers() {
            walk(&layer.items, card.size, &mut fill, &mut text);
        }
        // Title, description, and badge come first; the switches follow.
        text.truncate(3);
        (fill.expect("card fill"), text)
    }

    let Some(mut app) = app(
        Size::new(560., 480.),
        view! { <div class="bg-background p-6 text-foreground">{items::motion()}</div> },
    ) else {
        return;
    };
    for dark in [false, true] {
        app.set_dark_mode(dark).unwrap();
        app.wait_for_animations(Duration::from_secs(2)).unwrap();
        let card = app
            .query_one(&Query::by_test_id("color-transition"))
            .unwrap()
            .bounds;
        for target in [card.center(), Point::new(2., 470.)] {
            app.pointer_event(PointerPhase::Move, target, None, PointerKind::Mouse)
                .unwrap();
            for frame in 0..24 {
                let (_, text) = colors(&app, card);
                assert_eq!(text.len(), 3);
                assert!(
                    text.iter().all(|color| *color == text[0]),
                    "dark: {dark}, frame {frame}: {text:?}"
                );
                app.advance_time(Duration::from_millis(16)).unwrap();
            }
            assert!(app.animations_idle());
            let (fill, text) = colors(&app, card);
            assert!(
                text[2].contrast_ratio(&fill) >= 4.5,
                "dark: {dark}: {:?} on {fill:?}",
                text[2]
            );
        }
    }
}

/// Compares the view with its light and dark goldens.
fn assert_themes(app: &mut HeadlessApp, name: &str) {
    for (mode, dark) in [("light", false), ("dark", true)] {
        app.set_dark_mode(dark).unwrap();
        app.advance_time(std::time::Duration::from_secs(1)).unwrap();
        let image = app.screenshot().unwrap();
        assert_snapshot_with(
            &format!("{name}-{mode}"),
            &image,
            Tolerance {
                max_channel_delta: 3,
                max_different_fraction: 0.002,
            },
        );
    }
}

#[test]
fn toast_kinds_and_actions_snapshots() {
    for (name, height, build) in [
        (
            "toast-kinds",
            460.,
            (|| AnyView::new(items::toast::kinds())) as fn() -> AnyView,
        ),
        ("toast-actions", 220., || {
            AnyView::new(items::toast::actions())
        }),
    ] {
        let Some(mut app) = app(
            Size::new(440., height),
            view! { <div class="h-full w-full bg-background text-foreground">{build()}</div> },
        ) else {
            return;
        };
        // The spinner turns on the virtual clock, so its angle is fixed.
        assert_themes(&mut app, name);
    }
}

#[test]
fn scrollable_dialog_snapshots() {
    let Some(mut app) = app(
        Size::new(640., 420.),
        view! { <div class="h-full w-full bg-background p-6 text-foreground">{items::dialog::scrollable()}</div> },
    ) else {
        return;
    };
    app.click(Query::by_name("Read terms")).unwrap();
    assert_themes(&mut app, "dialog-scrollable");
}

#[test]
fn upload_toast_turns_into_success() {
    let Some(mut app) = app(Size::new(920., 640.), items::toasts()) else {
        return;
    };
    let finish = Query::by_role(AccessRole::Button).name("Finish upload");
    assert!(app.query_one(&finish).unwrap().disabled);
    app.click(Query::by_name("Start upload")).unwrap();
    app.advance_time(std::time::Duration::from_secs(60))
        .unwrap();
    app.query_one(&Query::by_text("Uploading 3 files")).unwrap();
    app.click(finish).unwrap();
    app.advance_time(std::time::Duration::ZERO).unwrap();
    app.query_one(&Query::by_text("3 files uploaded")).unwrap();
    assert!(
        app.query(&Query::by_text("Uploading 3 files"))
            .unwrap()
            .is_empty()
    );
}

/// Returns the golden name of a view with shortcut labels.
///
/// macOS shows `⌘K` where other systems show `Ctrl+K`, so each has its golden.
fn shortcut_golden(name: &str) -> String {
    if cfg!(target_os = "macos") {
        name.to_owned()
    } else {
        format!("{name}-ctrl")
    }
}

/// Snapshot name, window size, and story.
type Story = (&'static str, Size, fn() -> AnyView);

#[test]
fn display_and_feedback_snapshots() {
    let stories: &[Story] = &[
        ("kbd", Size::new(240., 120.), || {
            AnyView::new(items::kbd::default())
        }),
        ("spinner", Size::new(320., 160.), || {
            AnyView::new(items::spinner::default())
        }),
        ("skeleton", Size::new(400., 120.), || {
            AnyView::new(items::skeleton::default())
        }),
        ("progress", Size::new(400., 100.), || {
            AnyView::new(items::progress::default())
        }),
        ("progress-indeterminate", Size::new(400., 100.), || {
            AnyView::new(items::progress::indeterminate())
        }),
        ("alert", Size::new(560., 320.), || {
            AnyView::new(items::alert::default())
        }),
        ("avatar", Size::new(320., 180.), || {
            AnyView::new(items::avatar::default())
        }),
        ("empty", Size::new(600., 380.), || {
            AnyView::new(items::empty::default())
        }),
        ("icon", Size::new(360., 240.), || {
            AnyView::new(items::icon::default())
        }),
        ("collapsible", Size::new(400., 240.), || {
            AnyView::new(items::collapsible::default())
        }),
        ("collapsible-open", Size::new(400., 240.), || {
            AnyView::new(items::collapsible::open())
        }),
        ("toggle", Size::new(400., 180.), || {
            AnyView::new(items::toggle::variants())
        }),
        ("toggle-group", Size::new(560., 220.), || {
            AnyView::new(items::toggle_group::variants())
        }),
        ("toggle-group-icons", Size::new(240., 100.), || {
            AnyView::new(items::toggle_group::default())
        }),
        ("field", Size::new(420., 440.), || {
            AnyView::new(items::field::default())
        }),
        ("field-controls", Size::new(520., 960.), || {
            AnyView::new(items::field_demo())
        }),
        ("field-responsive-wide", Size::new(560., 300.), || {
            AnyView::new(items::responsive_fields(500.))
        }),
        ("field-responsive-narrow", Size::new(400., 440.), || {
            AnyView::new(items::responsive_fields(340.))
        }),
        ("input-group", Size::new(400., 420.), || {
            AnyView::new(items::input_group::variants())
        }),
    ];
    for (name, size, build) in stories {
        let Some(mut app) = app(
            *size,
            view! { <div class="flex h-full w-full items-center justify-center bg-background p-6 text-foreground">{build()}</div> },
        ) else {
            return;
        };
        let golden = match *name {
            "kbd" => shortcut_golden(name),
            _ => (*name).to_owned(),
        };
        // Endless animations run on the virtual clock, so their phase is fixed.
        assert_themes(&mut app, &golden);
    }
}

#[test]
fn focused_input_group_snapshots() {
    let Some(mut app) = app(
        Size::new(400., 100.),
        view! { <div class="flex h-full w-full items-center justify-center bg-background p-6 text-foreground">{items::input_group::default()}</div> },
    ) else {
        return;
    };
    app.click(Query::by_text("12 results")).unwrap();
    assert_themes(&mut app, "input-group-focused");
}

#[test]
fn table_snapshots() {
    let stories: &[Story] = &[
        ("table", Size::new(620., 380.), || {
            AnyView::new(items::table::default())
        }),
        ("table-scroll", Size::new(420., 260.), || {
            AnyView::new(items::table::horizontal_scroll())
        }),
    ];
    for (name, size, build) in stories {
        let Some(mut app) = app(
            *size,
            view! { <div class="flex h-full w-full items-center justify-center bg-background p-6 text-foreground">{build()}</div> },
        ) else {
            return;
        };
        assert_themes(&mut app, name);
    }
}

#[test]
fn resizable_snapshots() {
    let stories: &[Story] = &[
        ("resizable", Size::new(640., 360.), || {
            AnyView::new(items::resizable::default())
        }),
        ("resizable-nested", Size::new(640., 360.), || {
            AnyView::new(items::resizable::nested_and_collapsible())
        }),
    ];
    for (name, size, build) in stories {
        let Some(mut app) = app(
            *size,
            view! { <div class="flex h-full w-full items-center justify-center bg-background p-6 text-foreground">{build()}</div> },
        ) else {
            return;
        };
        assert_themes(&mut app, name);
    }
}

#[test]
fn code_block_snapshots() {
    let stories: &[Story] = &[
        ("code-block", Size::new(560., 240.), || {
            AnyView::new(items::code_block::default())
        }),
        ("code-block-line-numbers", Size::new(560., 240.), || {
            AnyView::new(items::code_block::line_numbers())
        }),
        ("code-block-diff", Size::new(560., 360.), || {
            AnyView::new(items::code_block::diff())
        }),
    ];
    for (name, size, build) in stories {
        let Some(mut app) = app(
            *size,
            view! { <div class="flex h-full w-full items-center justify-center bg-background p-6 text-foreground">{build()}</div> },
        ) else {
            return;
        };
        assert_themes(&mut app, name);
    }
}

#[test]
fn markdown_snapshots() {
    let stories: &[Story] = &[
        ("markdown", Size::new(640., 1100.), || {
            AnyView::new(items::markdown::default())
        }),
        ("markdown-blocks", Size::new(640., 1600.), || {
            AnyView::new(items::markdown::blocks())
        }),
        ("markdown-callbacks", Size::new(600., 360.), || {
            AnyView::new(items::markdown::callbacks())
        }),
    ];
    for (name, size, build) in stories {
        let Some(mut app) = app(
            *size,
            view! { <div class="flex h-full w-full items-start justify-center bg-background p-6 text-foreground">{build()}</div> },
        ) else {
            return;
        };
        assert_themes(&mut app, name);
    }
}

#[test]
fn sheet_snapshots() {
    let Some(mut app) = app(
        Size::new(640., 420.),
        view! { <div class="h-full w-full bg-background p-6 text-foreground">{items::sheet::default()}</div> },
    ) else {
        return;
    };
    app.click(Query::by_name("Open sheet")).unwrap();
    assert_themes(&mut app, "sheet");
}

#[test]
fn sidebar_snapshots() {
    let stories: &[Story] = &[
        ("sidebar-expanded", Size::new(960., 560.), || {
            AnyView::new(items::sidebar::default())
        }),
        ("sidebar-icon", Size::new(960., 560.), || {
            AnyView::new(items::sidebar::icon_mode())
        }),
        ("sidebar-floating", Size::new(960., 560.), || {
            AnyView::new(items::sidebar::floating())
        }),
        ("sidebar-inset", Size::new(960., 560.), || {
            AnyView::new(items::sidebar::inset())
        }),
        ("sidebar-nested", Size::new(960., 560.), || {
            AnyView::new(items::sidebar::nested())
        }),
    ];
    for (name, size, build) in stories {
        let Some(mut app) = app(
            *size,
            view! { <div class="h-full w-full bg-background text-foreground">{build()}</div> },
        ) else {
            return;
        };
        assert_themes(&mut app, name);
    }
}

#[test]
fn command_snapshots() {
    let stories: &[Story] = &[
        ("command", Size::new(520., 420.), || {
            AnyView::new(items::command::default())
        }),
        ("command-empty", Size::new(520., 340.), || {
            AnyView::new(items::command::empty())
        }),
    ];
    for (name, size, build) in stories {
        let Some(mut app) = app(
            *size,
            view! { <div class="flex h-full w-full items-center justify-center bg-background p-6 text-foreground">{build()}</div> },
        ) else {
            return;
        };
        let golden = match *name {
            "command" => shortcut_golden(name),
            _ => (*name).to_owned(),
        };
        assert_themes(&mut app, &golden);
    }
    let Some(mut app) = app(
        Size::new(640., 480.),
        view! { <div class="h-full w-full bg-background p-6 text-foreground">{items::command::dialog()}</div> },
    ) else {
        return;
    };
    app.click(Query::by_name("Open command palette")).unwrap();
    assert_themes(&mut app, &shortcut_golden("command-dialog"));
}

/// A page without an endless animation settles, so the window stops drawing.
#[test]
fn still_pages_stop_requesting_frames() {
    for page in PAGES {
        let Some(mut app) = app(Size::new(920., 640.), preview(*page)) else {
            return;
        };
        app.advance_time(std::time::Duration::from_secs(5)).unwrap();
        let endless = matches!(page.id, "spinner" | "skeleton" | "progress" | "sidebar");
        assert_eq!(app.needs_frame(), endless, "{}", page.id);
    }
}

/// A click on the text next to a control reaches the control.
#[test]
fn labels_activate_their_controls() {
    use rui::access::AccessChecked;
    for (page, text, role, name) in [
        ("button", "Disable button", AccessRole::Switch, "Disable"),
        ("radio-group", "Compact", AccessRole::Radio, "Compact"),
        (
            "checkbox",
            "Indeterminate state (click to check)",
            AccessRole::Checkbox,
            "Select all items",
        ),
        (
            "switch",
            "Product updates",
            AccessRole::Switch,
            "Product updates",
        ),
    ] {
        let page = *PAGES.iter().find(|p| p.id == page).unwrap();
        let Some(mut app) = app(Size::new(920., 640.), preview(page)) else {
            return;
        };
        let control = Query::by_role(role).name(name);
        let checked = |app: &mut HeadlessApp| {
            let id = app.query_one(&control).unwrap().node_id();
            app.access_map()[&id].checked
        };
        let before = checked(&mut app);
        assert_ne!(before, Some(AccessChecked::True), "{name}");
        app.click(Query::by_text(text)).unwrap();
        let after = checked(&mut app);
        assert_eq!(after, Some(AccessChecked::True), "{name}");
    }
    let page = *PAGES.iter().find(|p| p.id == "input").unwrap();
    let Some(mut app) = app(Size::new(920., 640.), preview(page)) else {
        return;
    };
    app.click(Query::by_text("Email")).unwrap();
    assert!(app.query_one(&Query::by_name("Email")).unwrap().focused);
}

/// The menu opens above its trigger when that side has more room, and scrolls
/// inside the window when neither side is tall enough.
#[test]
fn dropdown_menu_stays_inside_a_small_window() {
    let page = *PAGES.iter().find(|p| p.id == "dropdown-menu").unwrap();
    for height in [480., 620., 900.] {
        let Some(mut app) = app(Size::new(920., height), preview(page)) else {
            return;
        };
        // The second round opens a menu that was closed and stayed mounted.
        for round in 0..2 {
            let trigger = Query::by_role(AccessRole::Button).name("Open menu");
            app.click(trigger.clone()).unwrap();
            app.advance_time(std::time::Duration::from_secs(1)).unwrap();
            let menu = app.query_one(&Query::by_role(AccessRole::Menu)).unwrap();
            assert!(
                menu.bounds.top() >= 0. && menu.bounds.bottom() <= height,
                "{height} round {round}: {:?}",
                menu.bounds
            );
            let trigger = app.query_one(&trigger).unwrap().bounds;
            assert_eq!(menu.bounds.top() > trigger.top(), height == 900.);
            app.key("End").unwrap();
            let last = app.query_one(&Query::by_name("Delete")).unwrap().bounds;
            assert!(last.bottom() <= menu.bounds.bottom(), "{height}: {last:?}");
            app.key("Escape").unwrap();
            app.advance_time(std::time::Duration::from_secs(1)).unwrap();
        }
    }
}

/// The event display around the preview adds no tab stop of its own.
#[test]
fn tab_reaches_the_first_control_of_a_page() {
    let page = *PAGES.iter().find(|p| p.id == "radio-group").unwrap();
    let Some(mut app) = app(Size::new(920., 640.), preview(page)) else {
        return;
    };
    app.key("Tab").unwrap();
    let radio = |name: &str| Query::by_role(AccessRole::Radio).name(name);
    assert!(app.query_one(&radio("Comfortable")).unwrap().focused);
    app.key("ArrowDown").unwrap();
    assert!(app.query_one(&radio("Compact")).unwrap().focused);
}

#[test]
fn search_prefers_names_over_groups() {
    let ids = |query: &str| matches(query).iter().map(|p| p.id).collect::<Vec<_>>();
    assert!(ids("comb").contains(&"combobox"));
    assert!(!ids("co").contains(&"button"), "the group is not a name");
    assert!(ids("Overlays").contains(&"dropdown-menu"));
    assert_eq!(ids(" ").len(), PAGES.len());
    assert!(ids("no such page").is_empty());
}
