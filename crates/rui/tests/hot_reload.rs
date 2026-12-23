//! End-to-end hot reload without a window: a compiled baseline template, an
//! edited source text, the patch conversion of the facade, and the tree update
//! through the real layout and text backends.
//!
//! The fixtures carry real `view!` and `tw!` invocations, so the baseline
//! positions the diff reports are exactly the `file!()`, `line!()`, and
//! `column!()` values the compiled tree stores. The edited fixtures are read as
//! diff input only and never compiled. The GPU test at the end skips when no
//! wgpu adapter is available, unless `CI` or `RUI_REQUIRE_GPU` is set.

#![cfg(feature = "hot-reload")]

use std::time::Instant;

use rui::FrameServices;
use rui::backend::{ParleyTextSystem, TaffyLayoutEngine};
use rui::geom::Size;
use rui::hot_patch::{HotLocation, HotPatch};
use rui::hot_reload::{HotUpdate, patches_for};
use rui::overlay::Portal;
use rui::reactive::{Signal, signal};
use rui::style::{Display, Length};
use rui::test::HeadlessApp;
use rui::tree::{NodeId, NodeKind, UiTree};
use rui::tw;
use rui::view::{For, Presence, SourceLocation, div};

mod fixture {
    include!("fixtures/hot_reload_baseline.rs");
}

const BASELINE: &str = include_str!("fixtures/hot_reload_baseline.rs");
const CLASS_EDIT: &str = include_str!("fixtures/hot_reload_current.rs");
const STRUCTURAL_EDIT: &str = include_str!("fixtures/hot_reload_structural.rs");

/// A tree with the real layout and text backends, framed on demand.
///
/// The engines are kept across frames: the tree refers to layout nodes the
/// engine owns, so a fresh engine per frame is not a supported usage.
struct Session {
    tree: UiTree,
    layout: TaffyLayoutEngine,
    text: ParleyTextSystem,
}

impl Session {
    fn new() -> Self {
        Self {
            tree: UiTree::new(),
            layout: TaffyLayoutEngine::new(),
            text: ParleyTextSystem::without_system_fonts(),
        }
    }

    fn mount(&mut self) -> Signal<bool> {
        let open = signal(true);
        self.tree.mount_view(fixture::panel(open));
        open
    }

    fn frame(&mut self) {
        let mut services = FrameServices::new(&mut self.layout, &mut self.text);
        self.tree
            .frame(&mut services, Size::new(320.0, 240.0), 1.0, Instant::now());
    }

    /// Returns the baseline file name as reported by `file!()`.
    fn file(&self) -> String {
        self.tree
            .nodes()
            .filter_map(|node| node.source_location())
            .map(|location| location.file.to_string())
            .next()
            .expect("the fixture carries source locations")
    }

    fn class_sources(&self, id: NodeId) -> Vec<String> {
        self.tree
            .node(id)
            .expect("node is mounted")
            .classes()
            .iter()
            .map(|class| class.source().to_string())
            .collect()
    }

    fn text_of(&self, id: NodeId) -> Option<String> {
        match self.tree.node(id)?.kind() {
            NodeKind::Text { content } => Some(content.get()),
            _ => None,
        }
    }

    fn node_with_text(&self, needle: &str) -> Option<NodeId> {
        self.tree
            .nodes()
            .filter(|node| self.text_of(node.id()).as_deref() == Some(needle))
            .map(|node| node.id())
            .next()
    }

    fn node_with_class(&self, expected: &str) -> Option<NodeId> {
        let file = self.file();
        self.tree
            .nodes()
            .filter(|node| {
                node.source_location()
                    .is_some_and(|location| location.file == file)
            })
            .find(|node| self.class_sources(node.id()) == vec![String::from(expected)])
            .map(|node| node.id())
    }
}

#[test]
fn tag_role_tables_match_between_template_and_core() {
    // rui-core cannot depend on rui-template, so both carry the implicit
    // tag-to-role table; this test keeps the two copies in sync.
    assert_eq!(rui::tree::TAG_ROLES, rui_template::TAG_ROLES);
    for (tag, variant) in rui_template::TAG_ROLES {
        assert_eq!(
            rui::tree::tag_access_role(tag).map(|role| format!("{role:?}")),
            Some((*variant).to_string()),
            "tag {tag} resolves to the same role in both tables"
        );
    }
}

#[test]
fn class_and_text_edits_patch_the_running_tree() {
    let mut session = Session::new();
    session.mount();
    session.frame();
    let file = session.file();

    let container = session
        .node_with_class("flex items-center gap-2 p-2")
        .expect("baseline container");
    let container = session
        .tree
        .node(container)
        .map(|node| node.id())
        .expect("container is mounted");
    assert_eq!(
        session
            .tree
            .node(container)
            .unwrap()
            .computed_style()
            .display,
        Display::Flex
    );
    assert_eq!(
        session
            .tree
            .node(container)
            .unwrap()
            .computed_style()
            .padding_top,
        Length::Px(8.0)
    );
    assert!(session.node_with_text("Old").is_some());

    let update = patches_for(&file, BASELINE, CLASS_EDIT);
    assert!(matches!(update, HotUpdate::Patches(_)), "{update:?}");
    assert!(!update.requires_rebuild());
    let report = update.apply(&mut session.tree);

    assert!(report.is_complete(), "{report:?}");
    assert_eq!(report.applied().len(), 5, "{report:?}");
    let root = session.tree.root().expect("root");
    assert_eq!(
        session.class_sources(root),
        vec![String::from("flex flex-col gap-4")],
        "the tw! literal patch rewrites the root class"
    );
    assert_eq!(
        session.class_sources(container),
        vec![String::from("grid gap-6 p-6")]
    );
    assert!(session.node_with_text("Old").is_none());
    assert!(session.node_with_text("New").is_some());

    session.frame();
    let style = session.tree.node(container).unwrap().computed_style();
    assert_eq!(
        style.display,
        Display::Grid,
        "computed style follows the patched class"
    );
    assert_eq!(style.padding_top, Length::Px(24.0));
    assert_eq!(style.column_gap, Length::Px(24.0));
}

#[test]
fn nodes_mounted_after_the_patch_start_with_the_overrides() {
    let mut session = Session::new();
    let open = session.mount();
    session.frame();
    let file = session.file();

    let update = patches_for(&file, BASELINE, CLASS_EDIT);
    let report = update.apply(&mut session.tree);
    assert!(report.is_complete(), "{report:?}");

    let branch = session
        .node_with_class("text-base")
        .expect("the Show branch carries the patched class");
    assert_eq!(
        session.text_of(session.tree.node(branch).unwrap().children()[0]),
        Some(String::from("Branch"))
    );

    // Unmount the branch and mount it again: the new node is built from the
    // baseline source and must still start with the recorded overrides.
    open.set(false);
    session.frame();
    assert!(session.tree.node(branch).is_none(), "the branch unmounts");
    open.set(true);
    session.frame();
    let remounted = session
        .node_with_class("text-base")
        .expect("the branch mounts again");
    assert_ne!(remounted, branch, "the branch is a new node");
    assert_eq!(
        session.class_sources(remounted),
        vec![String::from("text-base")],
        "the remounted branch reads the override table"
    );
}

#[test]
fn for_rows_mounted_after_the_patch_start_with_the_overrides() {
    let mut session = Session::new();
    let items = signal(vec![1_u32]);
    let location = SourceLocation::new("list.rs", 4, 7);
    session.tree.mount_view(For::new(
        items,
        |item| *item,
        move |_item| div().class(tw!("flex")).source_location(location),
    ));
    session.frame();

    let report = session.tree.apply_hot_patches([HotPatch::Class {
        target: HotLocation::from_source(location),
        old: Some(String::from("flex")),
        new: Some(String::from("grid")),
    }]);
    assert!(report.is_complete(), "{report:?}");

    items.set(vec![1_u32, 2_u32]);
    session.frame();

    let root = session.tree.root().expect("root");
    let rows = session.tree.node(root).unwrap().children().to_vec();
    assert_eq!(rows.len(), 2, "the new row mounts after the patch");
    for row in rows {
        assert_eq!(
            session.class_sources(row),
            vec![String::from("grid")],
            "every row starts with the recorded override"
        );
    }
}

#[test]
fn presence_children_mounted_after_the_patch_start_with_the_overrides() {
    let mut session = Session::new();
    let open = signal(false);
    let location = SourceLocation::new("panel.rs", 6, 3);
    session.tree.mount_view(Presence::new(open, move || {
        div().class(tw!("flex")).source_location(location)
    }));
    session.frame();

    let report = session.tree.apply_hot_patches([HotPatch::Class {
        target: HotLocation::from_source(location),
        old: Some(String::from("flex")),
        new: Some(String::from("grid")),
    }]);
    assert_eq!(report.no_targets().len(), 1, "{report:?}");

    open.set(true);
    session.frame();

    let node = session
        .tree
        .nodes()
        .find(|node| node.source_location() == Some(location))
        .expect("the presence child mounts after the patch");
    assert_eq!(
        session.class_sources(node.id()),
        vec![String::from("grid")],
        "the late presence child reads the override table"
    );
}

#[test]
fn portal_content_mounted_after_the_patch_starts_with_the_overrides() {
    let mut session = Session::new();
    let location = SourceLocation::new("overlay.rs", 8, 5);
    let report = session.tree.apply_hot_patches([HotPatch::Class {
        target: HotLocation::from_source(location),
        old: Some(String::from("flex")),
        new: Some(String::from("grid")),
    }]);
    assert_eq!(report.no_targets().len(), 1, "{report:?}");

    session
        .tree
        .mount_view(Portal::new().child(div().class(tw!("flex")).source_location(location)));
    session.frame();

    let node = session
        .tree
        .nodes()
        .find(|node| node.source_location() == Some(location))
        .expect("the portal content mounts after the patch");
    assert_eq!(
        session.class_sources(node.id()),
        vec![String::from("grid")],
        "the late portal content reads the override table"
    );
}

#[test]
fn structural_edits_require_a_rebuild() {
    let mut session = Session::new();
    session.mount();
    session.frame();
    let file = session.file();

    let update = patches_for(&file, BASELINE, STRUCTURAL_EDIT);
    match &update {
        HotUpdate::RebuildRequired { reason, .. } => {
            assert!(!reason.is_empty(), "the rebuild carries a reason");
        }
        other => panic!("expected RebuildRequired, got {other:?}"),
    }
    assert!(update.requires_rebuild());
}

#[test]
fn unchanged_source_reports_no_change() {
    let mut session = Session::new();
    session.mount();
    let file = session.file();

    let update = patches_for(&file, BASELINE, BASELINE);
    assert!(matches!(update, HotUpdate::Unchanged));
    assert!(update.patches().is_empty());
    assert!(update.apply(&mut session.tree).is_complete());
}

#[test]
fn class_override_without_a_target_stays_recorded() {
    let mut session = Session::new();
    session.mount();
    let target = HotLocation::new("src/other.rs", 4, 7);
    let report = session.tree.apply_hot_patches([HotPatch::Class {
        target,
        old: Some(String::from("flex")),
        new: Some(String::from("grid")),
    }]);
    assert_eq!(report.no_targets().len(), 1);
    assert_eq!(session.tree.hot_overrides().len(), 1);
    session.frame();
    assert!(
        !session.tree.needs_frame(),
        "a frame settles the dirty flags"
    );
}

#[test]
fn class_patches_address_mounted_nodes() {
    let mut session = Session::new();
    session.mount();
    session.frame();
    let file = session.file();
    let update = patches_for(&file, BASELINE, CLASS_EDIT);
    let locations: Vec<SourceLocation> = session
        .tree
        .nodes()
        .filter_map(|node| node.source_location())
        .filter(|location| location.file == file)
        .collect();
    let mut class_patches = 0;
    for patch in update.patches() {
        let HotPatch::Class { target, .. } = patch else {
            continue;
        };
        class_patches += 1;
        assert!(
            locations.iter().any(|location| target.matches(*location)),
            "class patch at {target} addresses a mounted node"
        );
    }
    assert_eq!(class_patches, 3, "container, span, and Show branch");
}

#[test]
fn headless_render_shows_the_patched_class() {
    let open = signal(true);
    let mut app = match HeadlessApp::new(Size::new(320.0, 240.0), 1.0, fixture::panel(open)) {
        Ok(app) => app,
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless test: {error}");
            return;
        }
    };
    let before = app.screenshot().expect("baseline screenshot");
    let file = app
        .tree()
        .nodes()
        .filter_map(|node| node.source_location())
        .map(|location| location.file.to_string())
        .next()
        .expect("the fixture carries source locations");
    let update = patches_for(&file, BASELINE, CLASS_EDIT);
    let report = update.apply(app.tree_mut());
    assert!(report.is_complete(), "{report:?}");
    let after = app.screenshot().expect("patched screenshot");
    assert_eq!(before.width, after.width);
    assert_eq!(before.height, after.height);
    assert_ne!(
        before.data, after.data,
        "the patched classes change the rendered image"
    );
}

#[test]
fn revert_restores_the_baseline_render() {
    let open = signal(true);
    let mut app = match HeadlessApp::new(Size::new(320.0, 240.0), 1.0, fixture::panel(open)) {
        Ok(app) => app,
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless test: {error}");
            return;
        }
    };
    let before = app.screenshot().expect("baseline screenshot");
    let file = app
        .tree()
        .nodes()
        .filter_map(|node| node.source_location())
        .map(|location| location.file.to_string())
        .next()
        .expect("the fixture carries source locations");

    // Edit through the replace path the dev transport uses.
    let update = patches_for(&file, BASELINE, CLASS_EDIT);
    let report = app
        .tree_mut()
        .replace_hot_overrides_for_file(&file, update.patches().to_vec());
    assert!(report.is_complete(), "{report:?}");
    let patched = app.screenshot().expect("patched screenshot");
    assert_ne!(
        before.data, patched.data,
        "the patched classes change the rendered image"
    );

    // Revert: an empty patch set restores the baseline pixels exactly.
    let report = app
        .tree_mut()
        .replace_hot_overrides_for_file(&file, Vec::new());
    assert!(report.is_complete(), "{report:?}");
    let reverted = app.screenshot().expect("reverted screenshot");
    assert_eq!(
        before.data, reverted.data,
        "the revert restores the baseline pixels"
    );
    assert!(app.tree().hot_overrides().is_empty());
}
