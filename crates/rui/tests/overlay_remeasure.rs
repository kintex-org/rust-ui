//! A real VirtualList inside a capped popover: a content change must not make
//! the natural measuring pass publish the uncapped viewport (which would mount
//! every row) or clamp the scroll offset against it. Drives the real taffy
//! layout engine and Parley text without a GPU.

use std::time::Instant;

use rui::access::AccessAction;
use rui::geom::Size;
use rui::layout::TaffyLayoutEngine;
use rui::overlay::{Align, Portal, Side};
use rui::primitives::virtual_list::VirtualList;
use rui::reactive::{Signal, signal};
use rui::style::{Theme, parse_class};
use rui::text_backend::ParleyTextSystem;
use rui::tree::NodeId;
use rui::view::{NodeRef, View, div, text};
use rui::{Class, FrameServices, UiTree};

fn cls(source: &str) -> Class {
    parse_class(source, &Theme::default())
        .unwrap_or_else(|d| panic!("parse failed for `{source}`: {d:?}"))
}

fn frame(tree: &mut UiTree, layout: &mut TaffyLayoutEngine, text: &mut ParleyTextSystem) {
    let mut services = FrameServices::new(layout, text);
    tree.frame(&mut services, Size::new(800.0, 600.0), 1.0, Instant::now());
}

fn find_by_attr(tree: &UiTree, name: &str) -> Vec<NodeId> {
    tree.nodes()
        .filter(|node| node.attributes().iter().any(|(n, _)| n == name))
        .map(|node| node.id())
        .collect()
}

/// Anchor near the bottom plus a popover holding a header (reactive height)
/// and a virtual list with 100 rows of 20px.
fn list_popover(header_height: Signal<f32>) -> impl View {
    let anchor_ref = NodeRef::new();
    let items: Vec<usize> = (0..100).collect();
    let h = header_height;
    let header_class = move || cls(&format!("w-[200px] h-[{}px]", h.get()));
    div()
        .class(cls("relative w-[800px] h-[600px]"))
        .child(
            div()
                .class(cls("absolute left-[100px] top-[500px] w-[80px] h-[32px]"))
                .node_ref(anchor_ref.clone()),
        )
        .child(
            Portal::new()
                .anchor(anchor_ref)
                .side(Side::Bottom)
                .align(Align::Start)
                .offset(4.0)
                .flip(true)
                .test_id("content")
                .class(cls("flex flex-col"))
                .child(
                    div()
                        .class(header_class)
                        .test_id("header")
                        .child(text("Head")),
                )
                .child(
                    VirtualList::new(
                        items,
                        |item| *item,
                        |item, _index| {
                            div()
                                .class(cls("w-[200px] h-[20px]"))
                                .child(text(format!("Row {item}")))
                        },
                    )
                    .row_height(20.0)
                    .overscan(2)
                    .class(cls("w-[200px]")),
                ),
        )
}

#[test]
fn virtual_list_in_capped_popover_keeps_rows_and_offset_on_content_change() {
    let mut tree = UiTree::new();
    let header_height = signal(30.0_f32);
    tree.mount_view(list_popover(header_height));
    let mut layout = TaffyLayoutEngine::new();
    let mut text = ParleyTextSystem::new();
    for _ in 0..3 {
        frame(&mut tree, &mut layout, &mut text);
    }

    let list = find_by_attr(&tree, "data-virtual-list")
        .into_iter()
        .next()
        .expect("virtual list container");
    let rows_before = find_by_attr(&tree, "data-virtual-list-row").len();
    // 100 rows of 20px in a ~466px viewport mount a fraction of the rows.
    assert!(
        rows_before < 100,
        "only the visible rows mount, got {rows_before}"
    );

    // Scroll the list down; the offset must survive the re-measure.
    for _ in 0..5 {
        assert!(tree.access_action(list, AccessAction::ScrollDown));
    }
    frame(&mut tree, &mut layout, &mut text);
    frame(&mut tree, &mut layout, &mut text);
    let offset_before = tree.scroll_offset(list).y;
    assert!(
        offset_before > 0.0,
        "scrolling must not be undone by the re-measure that mounting rows triggers"
    );
    let rows_scrolled = find_by_attr(&tree, "data-virtual-list-row").len();

    // A descendant (the header) changes height: the re-measure must not
    // publish the uncapped viewport (which would mount all 100 rows) or
    // clamp the offset against it.
    header_height.set(60.0);
    frame(&mut tree, &mut layout, &mut text);
    frame(&mut tree, &mut layout, &mut text);

    let rows_after = find_by_attr(&tree, "data-virtual-list-row").len();
    assert!(
        rows_after < 100,
        "the measuring pass must not mount all rows, got {rows_after}"
    );
    assert!(
        rows_after.abs_diff(rows_scrolled) <= 4,
        "row count changes only with the real viewport: {rows_scrolled} -> {rows_after}"
    );
    assert_eq!(
        tree.scroll_offset(list).y,
        offset_before,
        "the scroll offset survives the re-measure"
    );
}
