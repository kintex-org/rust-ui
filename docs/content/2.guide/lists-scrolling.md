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

## Sticky positioning

`sticky` keeps an element in normal flow, so its space stays reserved and
siblings never move because of it. The inset utilities `top-*`, `right-*`,
`bottom-*` and `left-*` define the minimum distance to the matching edge of
the element's **nearest scroll-container ancestor on that axis** (any
ancestor whose overflow is not `visible`, including `overflow-hidden`).
Only set (non-`auto`) insets apply; if `top` and `bottom` conflict, `top`
wins, and if `left` and `right` conflict, `left` wins. Percent insets resolve
against the scroll container's padding box. Outer scroll containers do not
change the shift; their scrolling moves the inner container and the sticky
element together. Without a scroll-container ancestor the viewport is used,
which produces no shift in practice.

The element is clamped to its parent's content box, taking its own margins
into account, so the next section eventually pushes it away. When the parent
is itself a scroll container, its scrollable content extent acts as the
content box. Nested sticky elements include the shift of sticky ancestors
between them and the scroll container.

When a sibling list contains a sticky element, children with a positioned
scheme (`relative`, `absolute`, `fixed`, `sticky`) paint and hit-test after
static siblings at the same `z-index`, keeping document order among the
positioned children. A later absolute sibling therefore still paints above an
earlier sticky one, and static siblings lie below. Without sticky siblings
the existing order is unchanged. `z-index` remains the primary stacking
order, so `z-*` still changes the order or lifts an element above an
explicitly raised sibling.

`VirtualList` positions its rows itself. A `sticky` element inside a row
works only within that row; the list does not provide sticky sections across
rows.

Limits: rust-ui models no local elastic overscroll or rubber band, so scroll
offsets are clamped to the scrollable range; fractional offsets are
supported, and `display: none` clears the sticky shift. Sticky positioning
does not alter layout bounds, layout computation, or scrollable content
extents.

Programmatically you control scroll containers via `TreeHandle` (from
`UiTree::handle()`, `BuildCx::handle()` or `NodeRef`):

- `scroll_to(node, Point)`: sets the offset,
- `scroll_into_view(node)`: scrolls the node into view,
- `scroll_metrics(node)`: reactive `Signal<ScrollMetrics>` with `offset`,
  `viewport` and `content`; it is released with its node, so read a handle
  that may outlive the node with `try_get`,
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
content does not jump. At offset zero the list stays at its top. Focus
on a row or a nested element protects the row: it keeps `NodeId` and row
state even when it is outside the window. Scrolling without item change
does not call the row builder.

The container class sets size and appearance (the container scrolls
vertically automatically); `row_height`, `row_height_mode`, `overscan`,
`class`, `role` (default `List`, with `ListBox` rows become `Option`),
`label`, `handle`, `follow_end` and `keep_offset` are builder methods.

Row motion uses `row_class`: the row content is a child of the absolutely
positioned row wrapper, so layout classes belong on the wrapper, not on
the content. `row_class` with `transition-layout` lets reordered rows
glide, and the anchor correction absorbs its scroll delta so anchored rows
stay still when items are inserted above the viewport. With `exit:`
classes in `row_class`, rows deleted from the data play their exit
animation; rows that only scrolled out of the mounted window are removed
immediately (see [Animation](/guide/animation)).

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

### Lists that reorder (`keep_offset`)

The anchor follows the first visible row. In a list that sorts by a live value,
such as a process table sorted by CPU use, that row moves with every update and
takes the viewport with it. `keep_offset(true)` keeps the scroll offset when the
items change instead. It is off by default. The offset is still clamped to the
new content, and a list with `follow_end` that is following stays at its end.
`apps/system-monitor` uses it for its process table.

```rust
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use rui::backend::{ParleyTextSystem, TaffyLayoutEngine};
use rui::pipeline::FrameServices;
use rui::prelude::*;
use rui::primitives::virtual_list::{VirtualList, VirtualListHandle};

fn main() {
    let ranking = signal((0..100_u32).collect::<Vec<_>>());
    let handle: Rc<RefCell<Option<VirtualListHandle>>> = Rc::default();
    let list = VirtualList::new(
        ranking,
        |entry: &u32| *entry,
        |entry: &u32, _index| rui::text(format!("Process {entry}")),
    )
    .row_height(20.0)
    .keep_offset(true)
    .handle(Rc::clone(&handle))
    .class(tw!("h-[100px] w-[200px]"));

    let mut tree = UiTree::new();
    tree.mount_view(list);
    let mut layout = TaffyLayoutEngine::new();
    let mut text = ParleyTextSystem::without_system_fonts();
    let mut services = FrameServices::new(&mut layout, &mut text);
    let mut frames = |tree: &mut UiTree| {
        // The list needs a few frames to measure itself and mount its rows.
        for _ in 0..3 {
            tree.frame(&mut services, Size::new(200.0, 100.0), 1.0, Instant::now());
        }
    };
    frames(&mut tree);

    // The element that scrolls carries `data-virtual-list`.
    let scroller = tree
        .nodes()
        .find(|node| node.attributes().iter().any(|(name, _)| name == "data-virtual-list"))
        .map(|node| node.id())
        .expect("list container");
    tree.set_scroll_offset(scroller, Point::new(0.0, 400.0));
    frames(&mut tree);
    assert_eq!(tree.scroll_offset(scroller).y, 400.0);

    // A new ranking moves the visible rows elsewhere; the viewport stays.
    ranking.update(|entries| entries.reverse());
    frames(&mut tree);
    assert_eq!(tree.scroll_offset(scroller).y, 400.0);
}
```

### Following the end (chat)

`follow_end(true)` keeps the list at its end while content grows, for
example while a chat answer streams in. It is off by default and accepts a
value, a signal or a closure. The list starts at the end, and the end of the
content stays at the bottom of the viewport when rows are appended, the last
row grows, rows are measured again or the viewport resizes, within the same
frame.

- **Release:** any scroll up by the user releases the list, even by one
  pixel: wheel, trackpad, keyboard, scrollbar or `scroll_to_index` to a row
  away from the end. New content then no longer moves the visible rows.
  `TreeHandle::scroll_to` on the list container counts as a user scroll,
  because scrollbars use it.
- **Follow again:** scrolling down to within `FOLLOW_END_THRESHOLD` (8 px) of
  the end or `VirtualListHandle::scroll_to_end()`. A list also follows again
  when its content shrinks so far that it rests exactly at the end, for
  example when everything fits the viewport.
- **Older messages:** prepended rows keep the visible rows in place. In
  follow mode this also holds at the very top of the list, where a list
  without it shows the new first rows.
- **Switching at runtime:** switching on follows right away only at the end,
  otherwise as soon as the user returns there. Switching off keeps the
  position.

The handle provides two signals for a "Jump to latest" button: `following()`
and `at_end()` (within the threshold of the end, also without `follow_end`).
Use `VirtualList::reactive` with `RowHeightMode::Measured` for a chat, so
that a growing message updates its text instead of rebuilding its row:

```rust
use std::cell::RefCell;
use std::rc::Rc;

use rui::prelude::*;
use rui::primitives::virtual_list::{RowHeightMode, RowState, VirtualList, VirtualListHandle};
use rui::view::Show;

#[derive(Clone, PartialEq)]
struct Message {
    id: u64,
    text: String,
}

fn chat(messages: Signal<Vec<Message>>) -> impl View {
    let handle: Rc<RefCell<Option<VirtualListHandle>>> = Rc::new(RefCell::new(None));
    let list = VirtualList::reactive(
        messages,
        |message: &Message| message.id,
        |row: RowState<Message>| {
            let message = row.item();
            div()
                .class(tw!("px-4 py-2 text-sm"))
                .child(move || text(message.get().text))
        },
    )
    .row_height_mode(RowHeightMode::Measured { estimated: 48.0 })
    .follow_end(true)
    .handle(Rc::clone(&handle))
    .label("Messages")
    .class(tw!("h-full w-full"));

    div()
        .class(tw!("relative h-96 w-80"))
        .child(list)
        // Mounted after the list, so the handle is set.
        .child(move || {
            let list = handle.borrow().clone().expect("the list is mounted");
            let at_end = list.at_end();
            Show::new(
                move || !at_end.get(),
                move || {
                    let list = list.clone();
                    view! {
                        <button
                            class="absolute bottom-4 right-4 rounded-full bg-primary px-3 py-1 text-xs text-primary-foreground"
                            on:click={move |_| list.scroll_to_end()}
                        >
                            "Jump to latest"
                        </button>
                    }
                },
                div,
            )
        })
}

fn main() {
    let messages = signal(vec![Message { id: 1, text: String::from("Hello") }]);
    let mut tree = UiTree::new();
    let root = tree.mount_view(chat(messages));
    assert!(tree.node(root).is_some());

    // Streaming: each chunk grows the last message.
    messages.update(|messages| {
        if let Some(last) = messages.last_mut() {
            last.text.push_str(", how are you?");
        }
    });
}
```

Growing a row keeps the key map and the height index. What still grows with
the number of rows is cloning the item list and comparing its keys, so keep
items cheap to clone in very long chats, for example with `Rc<str>`.

### Selecting text across rows

With `select-text` on the list, users can select and copy text across rows, also
while dragging scrolls the list. Rows that are not mounted have no text, so
supply it with `copy_text`; without it they are missing from the copied text:

```rust
use rui::prelude::*;
use rui::primitives::virtual_list::VirtualList;

fn main() {
    let lines: Vec<String> = (0..1000).map(|line| format!("Line {line}")).collect();
    let list = VirtualList::new(
        lines,
        |line: &String| line.clone(),
        |line: &String, _index| rui::text(line.clone()),
    )
    .copy_text(|line: &String| line.clone())
    .class(tw!("h-64 select-text"));

    let mut tree = UiTree::new();
    let root = tree.mount_view(list);
    assert!(tree.node(root).is_some());
}
```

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
