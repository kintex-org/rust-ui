---
title: "Icons"
order: 18
---

# Icons

The [Lucide](https://lucide.dev) icon set is built in as one constant per icon.
It is optional: enable the feature `icons` of the `rui` dependency.

```toml
[dependencies]
rui = { git = "https://github.com/kintex-org/rust-ui", features = ["icons"] }
```

## Drawing an icon

A constant is a `rui::icons::Icon`, a small `Copy` type with a name and SVG
markup. The `svg` view draws the markup in the current text color:

```rust
use rui::icons::CHEVRON_DOWN;
use rui::prelude::*;

fn main() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <svg src={CHEVRON_DOWN.svg()} class="size-4 text-muted-foreground" aria-hidden="true" />
    });
    assert!(tree.node(root).is_some());
    assert_eq!(CHEVRON_DOWN.name(), "chevron-down");
}
```

`svg_with_stroke_width(1.5)` returns the markup with thinner or thicker lines.

## The Icon component

`cargo rui add icon` copies a component with the props `icon`, `size` (24 by
default), `stroke_width` (2 by default), `label` and `class`, and enables the
feature `icons` in `Cargo.toml`:

```rust,ignore
<Icon icon={rui::icons::SEARCH} size={16.0} />
<Icon icon={rui::icons::TRIANGLE_ALERT} class="text-destructive" label="Warning" />
```

Without `label` the icon is hidden from assistive technology, which is right
next to visible text. With `label` it has the role `image` and that name.

## Names

The constant is the Lucide name in upper case: `chevron-down` becomes
`CHEVRON_DOWN`. A name that starts with a digit gets the prefix `ICON_`. Former
Lucide names are aliases, for example `EDIT` for `SQUARE_PEN`.

Own icons use the same type and work with the same component:

```rust
use rui::icons::Icon;

const DOT: Icon = Icon::new(
    "dot",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><circle cx="12" cy="12" r="4"/></svg>"#,
);

fn main() {
    assert_eq!(DOT.name(), "dot");
}
```

## Binary size

Only the icons you use end up in the binary. If icon names are only known at
run time, the separate feature `icons-lookup` adds `rui::icons::by_name` and
`rui::icons::ALL`. Using either links the whole set, which adds about 0.9 MB to a
release binary.

## License

Lucide is available under the ISC license, and the icons it derives from
Feather under the MIT license. An application that ships icons must include
both texts. They are in
[Lucide-LICENSE.txt](https://github.com/kintex-org/rust-ui/blob/main/crates/rui-icons/assets/Lucide-LICENSE.txt).
