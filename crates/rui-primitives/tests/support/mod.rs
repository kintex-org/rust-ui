//! Shared support for the primitive harness tests.

pub mod tree;

use rui_core::geom::Size;
use rui_core::tree::NodeId;
use rui_core::view::View;
use rui_style::{Class, Theme, parse_class};
use rui_test::HeadlessApp;

pub const WIDTH: f32 = 640.0;
pub const HEIGHT: f32 = 480.0;

/// Builds a headless app, skipping when no wgpu adapter is available.
#[allow(dead_code)]
pub fn app_with(root: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(WIDTH, HEIGHT), 1.0, root) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless primitive test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless test: {error}");
            None
        }
    }
}

/// Parses a utility class string used to size test elements.
#[allow(dead_code)]
pub fn class(source: &str) -> Class {
    parse_class(source, &Theme::default()).expect("valid test class")
}

/// Reads an evaluated attribute of a mounted node.
#[allow(dead_code)]
pub fn attr(app: &HeadlessApp, id: NodeId, name: &str) -> Option<String> {
    app.tree()
        .node(id)?
        .attributes()
        .into_iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.to_string())
}

/// Finds a node by test id directly in the tree, including nodes that are
/// hidden from the accessibility tree (for example `aria-hidden` parts).
#[allow(dead_code)]
pub fn find_by_test_id(app: &HeadlessApp, test_id: &str) -> Option<NodeId> {
    app.tree()
        .nodes()
        .find(|node| node.test_id() == Some(test_id))
        .map(|node| node.id())
}
