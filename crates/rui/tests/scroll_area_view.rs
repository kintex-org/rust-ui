//! Integration tests for using ScrollArea and VirtualList primitives through
//! the `view!` macro with module paths.

use rui::primitives::scroll_area;
use rui::primitives::scroll_area::{
    Root, RootProps, Scrollbar, ScrollbarOrientation, ScrollbarProps, Thumb, ThumbProps, Viewport,
    ViewportProps,
};
use rui::primitives::virtual_list::{RowHeightMode, VirtualList};
use rui::{UiTree, div, text, view};

#[test]
fn view_macro_builds_scroll_area_with_module_paths() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <scroll_area::Root>
            <scroll_area::Viewport>
                <div>{text("content")}</div>
            </scroll_area::Viewport>
            <scroll_area::Scrollbar orientation=ScrollbarOrientation::Vertical>
                <scroll_area::Thumb />
            </scroll_area::Scrollbar>
        </scroll_area::Root>
    });
    assert!(tree.node(root).is_some());

    // Verify the expected data attributes are present.
    let has = |attr: &str| {
        tree.nodes()
            .any(|node| node.attributes().iter().any(|(name, _)| name == attr))
    };
    assert!(has("data-scroll-area-root"), "root attribute missing");
    assert!(
        has("data-scroll-area-viewport"),
        "viewport attribute missing"
    );
    assert!(
        has("data-scroll-area-scrollbar"),
        "scrollbar attribute missing"
    );
    assert!(has("data-scroll-area-thumb"), "thumb attribute missing");
}

#[test]
fn view_macro_scroll_area_parts_are_directly_constructible() {
    // The same parts used via view! must also work when constructed directly
    // through their Props builders.
    let view = Root(
        RootProps::builder()
            .child(Viewport(
                ViewportProps::builder()
                    .child(div().child(text("content")))
                    .build(),
            ))
            .child(Scrollbar(
                ScrollbarProps::builder()
                    .orientation(ScrollbarOrientation::Vertical)
                    .child(Thumb(ThumbProps::builder().build()))
                    .build(),
            ))
            .build(),
    );
    let mut tree = UiTree::new();
    let root = tree.mount_view(view);
    assert!(tree.node(root).is_some());
}

#[test]
fn view_macro_virtual_list_as_expression_child() {
    let items = vec![1_u32, 2, 3, 4, 5];
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <div>
            {VirtualList::new(
                items,
                |item| *item,
                |item, _index| text(format!("Row {item}")),
            )
            .row_height_mode(RowHeightMode::Fixed(24.0))
            .overscan(2)}
        </div>
    });
    assert!(tree.node(root).is_some());

    // The virtual list mounts a spacer and a window of rows.
    let has_spacer = tree.nodes().any(|node| {
        node.attributes()
            .iter()
            .any(|(name, _)| name == "data-virtual-list-spacer")
    });
    assert!(has_spacer, "virtual list spacer missing");
}
