---
title: "Lists and scrolling"
order: 7
---

# Lists and scrolling

## Scroll containers

Every element with `overflow-auto`, `overflow-x-auto`, `overflow-y-auto` or
`overflow-hidden` becomes a scroll container. The tree processes scrolling
via mouse wheel, trackpad and keyboard (arrows, Page Up/Down, Home/End);
`overscroll-*` controls whether the rest is passed on to the parent
container. The core does not draw a visible scrollbar; for that there is
`ScrollArea`.

Programmatically you control scroll containers via `TreeHandle` (from
`UiTree::handle()`, `BuildCx::handle()` or `NodeRef`):

- `scroll_to(node, Point)`: sets the offset,
- `scroll_into_view(node)`: scrolls the node into view,
- `scroll_metrics(node)`: reactive `Signal<ScrollMetrics>` with `offset`,
  `viewport` and `content`,
- `UiTree::lock_scroll()` / `unlock_scroll()`: locks input-driven
  scrolling (nestable); programmatic `scroll_to` requests remain
  effective.

## ScrollArea

`ScrollArea` consists of four parts from `rui::primitives::scroll_area`:

- `Root`: outer container with its own context (`data-scroll-area-root`),
- `Viewport`: scrollable area with `overflow: auto` and the contents
  (`data-scroll-area-viewport`); publishes node and `ScrollMetrics` in the
  context when mounting; `tab_stop` gives it an accessible name and makes
  it focusable while it overflows, for content without focusable elements,
- `Scrollbar`: styleable track of one axis
  (`ScrollbarOrientation::Vertical`/`Horizontal`), state via
  `data-state="visible"|"hidden"` and `data-orientation`; a click on the
  track pages 90 % of the viewport in the direction of the pointer,
- `Thumb`: draggable grip with minimum size 20 px; dragging scrolls via
  `TreeHandle::scroll_to`.

The order does not matter: a scrollbar mounted before the viewport starts
hidden and reacts as soon as the viewport publishes its metrics.
The tree's scroll locking ignores thumb drag and track clicks. The parts
only bring structure and behavior; you give sizes, positioning and colors
via `class` (the builders take a static `Class` there).

```rust
use rui::prelude::*;
use rui::primitives::scroll_area::{
    Root, RootProps, Scrollbar, ScrollbarOrientation, ScrollbarProps, Thumb, ThumbProps,
    Viewport, ViewportProps,
};

fn main() {
    let rows: Vec<_> = (1..=30)
        .map(|i| div().class(tw!("h-8 shrink-0 rounded bg-muted px-2 text-sm")).child(text(format!("Row {i}"))))
        .collect();
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <Root class="relative h-48 w-64 overflow-hidden rounded-md border border-border">
            <Viewport class="h-48 w-56 p-2">
                <div class="flex w-full flex-col gap-1">{rows}</div>
            </Viewport>
            <Scrollbar
                orientation={ScrollbarOrientation::Vertical}
                class="absolute right-0 top-0 h-48 w-2"
            >
                <Thumb class="rounded-full bg-muted-foreground" />
            </Scrollbar>
        </Root>
    });
    assert!(tree.node(root).is_some());
}
```

## VirtualList

`VirtualList` only mounts the visible rows plus `overscan` rows above
and below. It is suited for long lists; rows carry
`aria-posinset` and `aria-setsize`. There are two size modes:

- `RowHeightMode::Fixed(h)` (default 32 px): all rows equally high, pure
  arithmetic,
- `RowHeightMode::Measured { estimated }`: rows are measured after the
  layout and cached per key (Fenwick tree for offset/index).
  New keys start with `estimated`.

Both modes keep the key of the first visible row including its inner
offset fixed (anchor) when items or measured heights change, so that the
content does not jump. Focus on a row or a nested element protects the
row: it keeps `NodeId` and row state even when it is outside the
window. Scrolling without item change does not call the row builder.

The container class sets size and appearance (the container scrolls
vertically automatically); `row_height`, `row_height_mode`, `overscan`,
`class`, `role` (default `List`, with `ListBox` rows become `Option`),
`label` and `handle` are builder methods.

### `VirtualList::new`

The builder is a pure function `|item, index| view`; the item needs
no `PartialEq`. As soon as the item list changes, the content of all
mounted rows is rebuilt: row-local state and focus within the row are
lost, only the row wrapper `NodeId` remains (with equal key). A simple
list for showcase use without its own row state:

```rust
use rui::prelude::*;
use rui::primitives::virtual_list::{RowHeightMode, VirtualList};

fn main() {
    let items: Vec<u32> = (1..=10_000).collect();
    let list = VirtualList::new(items, |item| *item, |item, index| {
        div()
            .class(tw!("flex h-8 items-center px-3 text-sm"))
            .child(text(format!("{index}: Entry {item}")))
    })
    .row_height_mode(RowHeightMode::Fixed(32.0))
    .overscan(4)
    .class(tw!("h-64 w-72 rounded-md border border-border bg-background"));

    let mut tree = UiTree::new();
    let root = tree.mount_view(list);
    assert!(tree.node(root).is_some());
}
```

### `VirtualList::reactive`

The builder runs once per mounted key and receives `RowState<T>`
with reactive signals `item()` and `index()`. When the item list changes,
row wrappers, row-local state, text field content and caret as well as
focus within the row survive as long as the key remains; only bindings
that read the changed signal update themselves. `T` must be `PartialEq`
so that unchanged items do not notify their bindings.

```rust
use rui::prelude::*;
use rui::primitives::virtual_list::{RowState, VirtualList};

fn main() {
    let items = signal(vec![
        String::from("Alpha"),
        String::from("Beta"),
        String::from("Gamma"),
    ]);
    let list = VirtualList::reactive(
        items,
        |item: &String| item.clone(),
        |row: RowState<String>| {
            let item = row.item();
            let index = row.index();
            view! {
                <div class="flex h-8 items-center gap-3 px-3 text-sm">
                    <span class="w-8 text-muted-foreground">{move || format!("{}", index.get())}</span>
                    <span>{move || item.get()}</span>
                </div>
            }
        },
    )
    .row_height(32.0)
    .overscan(3)
    .label("Entries")
    .class(tw!("h-64 w-72 rounded-md border border-border bg-background"));

    let mut tree = UiTree::new();
    let root = tree.mount_view(list);
    assert!(tree.node(root).is_some());
}
```

You get a `VirtualListHandle` via
`Rc<RefCell<Option<VirtualListHandle>>>` with `VirtualList::handle`;
`scroll_to_index(index, align)` scrolls with `ScrollAlign::Start`, `Center`,
`End` or `Nearest` to the row.

## Which variant when?

- **Short or medium contents** (all children remain mounted): normal
  `overflow-auto` element or `ScrollArea` when a visible, styleable
  scrollbar is needed.
- **Long list, rows without own state** (pure presentation from item and
  index): `VirtualList::new`; no `PartialEq` requirement, but every item
  change resets the content of the mounted rows.
- **Long list with row state** (text fields, expanded rows, focus in the
  row that should survive item changes): `VirtualList::reactive`;
  builder once per key, reactive `item()`/`index()` signals,
  `T: PartialEq`.

All examples can be tested with `HeadlessApp` and `scroll(...)` or
queries of `aria-posinset` elements; see [Testing](/guide/testing).
