---
title: "Rich text"
order: 17
---

# Rich text

`rich_text()` — or `<rich_text>` in `view!` — lays out its children as one
paragraph. Inline runs are real tree nodes, so every run keeps its classes,
hover/focus state, pointer events, accessibility role and label, `node_ref`,
`tabindex` and reactive structure (`For`, `Show`, fragments).

```rust
use rui::prelude::*;

fn main() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        rich_text()
            .child(text("Read the "))
            .child(text("docs").class(tw!("font-semibold text-primary")))
            .child(text(" about "))
            .child(text("rich text").class(tw!("underline"))),
    );
    assert!(tree.node(root).is_some());
}
```

In `view!` a paragraph with inline runs looks like this:

```rust
use rui::prelude::*;

fn main() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <rich_text class="text-sm text-foreground">
            "See "
            <a class="underline cursor-pointer hover:text-primary" href="/docs" on:click={|_cx| {}}>
                "the docs"
            </a>
            " for details."
        </rich_text>
    });
    assert!(tree.node(root).is_some());
}
```

The rich text node measures the flattened inline content as one paragraph and
paints it as one block. Inline children do not get layout boxes: block-only
styles on them (`width`, `height`, `flex`, grid, margins, vertical padding and
transforms) are ignored, while typography, color, decoration, background,
corner radius, horizontal padding, ring and outline apply. Horizontal padding
takes part in line breaking. Backgrounds, radii, horizontal padding, borders
and focus rings paint per line fragment, so a wrapped link can be clicked on
both lines, focus follows the fragments, while `bounds()` and
`scroll_into_view()` use their union. `display: none` (and hidden reactive
branches) removes an inline child and its subtree from layout, painting,
hit-testing, focus and accessibility.

Links (`<a>` or `role(AccessRole::Link)`) are focusable, participate in Tab
order, respond to pointer clicks and Enter when focused, and are exposed to
AccessKit as `Link` nodes with their own name and bounds. The paragraph text
is complete and in document order, and text inside a link is not announced
twice.

Truncation (`truncate`) and line clamping (`line-clamp-*`) apply to the whole
paragraph and preserve the styles of the visible runs. Whitespace collapsing
happens across run boundaries, so `"Hello "` followed by `"world"` renders with
one space. Color changes — including `dark:` variants and hover/focus colors —
do not reshape the text; only paint changes. Right-to-left and combining text
follow the text backend's shaping and bidi handling.
