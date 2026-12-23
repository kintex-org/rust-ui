---
title: "Scroll Area"
description: "Scrollable viewport with a subtle shadcn-styled draggable scrollbar thumb"
name: "scroll-area"
module: "src/ui/scroll_area.rs"
group: "Layout"
order: 1
categories: ["layout"]
stories: ["default"]
---

::component-preview{name="scroll-area" story="default"}
```rust
// Scroll area — reference registry component.
//
// Copied into projects by `cargo rui add scroll-area`; from then on the code
// belongs to the project. Built on the `scroll_area` primitive (`Root`,
// `Viewport`, `Scrollbar`, `Thumb`), so wheel/trackpad scrolling, track
// paging, and draggable thumb positioning come from the primitive. Classes
// follow the shadcn/ui scroll area.

use rui::prelude::*;
use rui::primitives::scroll_area::{
    Root, RootProps, Scrollbar, ScrollbarOrientation, ScrollbarProps, Thumb, ThumbProps, Viewport,
    ViewportProps,
};

const ROOT_CLASS: Class = tw!("relative flex overflow-hidden");
const VIEWPORT_CLASS: Class = tw!("flex h-full min-w-0 flex-1 flex-col");
const BAR_VERTICAL_CLASS: Class = tw!("relative flex h-full w-2.5 shrink-0 select-none border-l border-transparent p-px transition-colors data-[state=hidden]:hidden");
// Position and size of the thumb come from the primitive; a width utility here
// would override them.
const THUMB_CLASS: Class = tw!("rounded-full bg-border");

/// A scrollable container with a shadcn-styled vertical scrollbar thumb.
///
/// `class` and `viewport_class` are reactive and merge over the root and
/// viewport styles. `label` names the viewport for assistive technology; while
/// the content overflows, the viewport becomes a Tab stop with that name so
/// keyboard users can scroll content that contains no focusable element.
#[component]
pub fn ScrollArea(
    class: Prop<Class>,
    #[prop(default)] viewport_class: Prop<Class>,
    #[prop(default)] label: String,
    children: rui::Children,
) -> impl View {
    let root_class = {
        let class = class;
        Prop::closure(move || ROOT_CLASS.merge(class.get()))
    };
    let view_class = {
        let viewport_class = viewport_class;
        Prop::closure(move || VIEWPORT_CLASS.merge(viewport_class.get()))
    };
    let mut viewport_builder = ViewportProps::builder()
        .class(view_class)
        .children(children);
    if !label.is_empty() {
        viewport_builder = viewport_builder.tab_stop(label);
    }
    let viewport = Viewport(viewport_builder.build());
    let scrollbar = Scrollbar(
        ScrollbarProps::builder()
            .orientation(ScrollbarOrientation::Vertical)
            .class(BAR_VERTICAL_CLASS)
            .child(Thumb(ThumbProps::builder().class(THUMB_CLASS).build()))
            .build(),
    );
    Root(
        RootProps::builder()
            .class(root_class)
            .child(viewport)
            .child(scrollbar)
            .build(),
    )
}

/// A scroll area story displaying a list of version tags.
#[story]
pub fn default() -> impl View {
    let tags: Vec<String> = (1..=30).map(|i| format!("v1.2.0-beta.{i}")).collect();
    view! {
        <ScrollArea class="h-60 w-56 rounded-lg border border-border bg-card text-card-foreground">
            <div class="flex flex-col p-4">
                <span class="pb-3 text-sm font-medium leading-none">"Tags"</span>
                <For each={tags} key={|tag: &String| tag.clone()}>
                    <div class="flex flex-col">
                        <span class="py-2 text-sm">{item.clone()}</span>
                        <div class="h-[1px] w-full bg-border" />
                    </div>
                </For>
            </div>
        </ScrollArea>
    }
}
```
::

## Installation

:cli-command{command="add scroll-area"}

## Ownership

Copies the component source to `src/ui/scroll_area.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot scroll-area --story default`
