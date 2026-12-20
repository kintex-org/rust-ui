---
title: "Avatar"
description: "User picture with fallback, three sizes, status badge, and overlapping group"
name: "avatar"
module: "src/ui/avatar.rs"
group: "Components"
order: 12
categories: ["display"]
stories: ["default"]
---

::component-preview{name="avatar" story="default"}
```rust
// Avatar — reference registry component.
//
// Copied into projects by `cargo rui add avatar`; from then on the code
// belongs to the project. Classes follow the shadcn/ui avatar, and `class` is
// reactive and merges over each part's base style. Differences from
// shadcn/ui:
// - Images are files, inline SVG markup, decoded RGBA, or encoded bytes
//   through `ImageSrc`. `AvatarImage` reads the header for layout and follows
//   the renderer's load state: the fallback shows for empty, unusable, loading,
//   and failed sources, and hides once the image is loaded. A failed file is
//   retried by the renderer when it changes or after a backoff.
// - The avatar does not clip its content, because that would cut off the
//   badge. The image rounds its own corners instead.
// - Parts read the size from the surrounding `Avatar`; `AvatarGroupCount` has
//   its own `size` prop. Icons carry their size themselves.
// - In the light theme, text on `muted` is `text-foreground/60` instead of
//   `text-muted-foreground`, which falls below 4.5:1.

use rui::prelude::*;
use rui::reactive::on_cleanup;
use rui::render::image_size::image_sizer;
use rui::scene::{ImageLoadState, ImageSource, ImageSrc, image_load_state};

variants! {
    AvatarStyle {
        base: "relative flex shrink-0 select-none rounded-full",
        size: {
            default: "size-8",
            sm: "size-6",
            lg: "size-10",
        },
    }
}

const IMAGE_CLASS: Class = tw!("aspect-square size-full rounded-full");
const FALLBACK_CLASS: Class = tw!("flex size-full items-center justify-center rounded-full bg-muted text-sm text-foreground/60 dark:text-muted-foreground");
const FALLBACK_SM_CLASS: Class = tw!("text-xs");
const HIDDEN_CLASS: Class = tw!("hidden");
const BADGE_CLASS: Class = tw!("absolute right-0 bottom-0 z-10 inline-flex select-none items-center justify-center rounded-full bg-primary text-primary-foreground ring-2 ring-background");
const GROUP_CLASS: Class = tw!("flex -space-x-2");
const GROUP_COUNT_CLASS: Class = tw!("relative flex shrink-0 items-center justify-center rounded-full bg-muted text-sm text-foreground/60 ring-2 ring-background dark:text-muted-foreground");
const GROUPED_AVATAR_CLASS: Class = tw!("ring-2 ring-background");

/// State shared between an avatar and its parts.
#[derive(Clone, Copy)]
struct AvatarContext {
    size: Size,
    /// Whether the image replaces the fallback.
    has_image: Signal<bool>,
}

/// Marks avatars inside an [`AvatarGroup`].
#[derive(Clone, Copy)]
struct AvatarGroupContext;

/// Returns whether `source` has a readable image header.
fn is_usable(source: &ImageSource) -> bool {
    image_sizer()(source).is_some()
}

/// A round user picture with `AvatarImage`, `AvatarFallback`, and `AvatarBadge`.
#[component]
pub fn Avatar(
    #[prop(default)] size: Size,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let has_image = signal(false);
    provide_context(AvatarContext { size, has_image });
    let grouped = use_context::<AvatarGroupContext>().is_some();
    let merged = {
        let user = class;
        move || {
            let base = AvatarStyle::new(size);
            let base = if grouped {
                base.merge(GROUPED_AVATAR_CLASS)
            } else {
                base
            };
            base.merge(user.get())
        }
    };
    view! {
        <div class={merged}>{children}</div>
    }
}

/// The picture of an avatar; place it inside [`Avatar`].
///
/// `src` accepts a path or inline SVG string, decoded RGBA, or encoded image
/// bytes through `ImageSrc`. `alt` describes the picture for assistive
/// technology.
#[component]
pub fn AvatarImage(
    #[prop(default)] src: Prop<ImageSrc>,
    #[prop(default)] alt: Prop<String>,
    class: Prop<Class>,
) -> impl View {
    let context = use_context::<AvatarContext>().expect("AvatarImage must be placed inside Avatar");
    let source = {
        let src = src.clone();
        memo(move || ImageSource::from(src.get()))
    };
    let state = {
        memo(move || {
            let source = source.get();
            if !is_usable(&source) {
                return ImageLoadState::Failed;
            }
            image_load_state(&source).get()
        })
    };
    let show = {
        memo(move || state.get() != ImageLoadState::Failed)
    };
    effect(move || context.has_image.set(state.get() == ImageLoadState::Loaded));
    on_cleanup(move || context.has_image.set(false));
    let merged = {
        let user = class;
        move || IMAGE_CLASS.merge(user.get())
    };
    view! {
        <Show when={show}>
            <img src={src.clone()} alt={alt.clone()} class={merged.clone()} />
        </Show>
    }
}

/// The content shown while the avatar has no usable image, such as initials.
#[component]
pub fn AvatarFallback(class: Prop<Class>, children: rui::Children) -> impl View {
    let context =
        use_context::<AvatarContext>().expect("AvatarFallback must be placed inside Avatar");
    let merged = {
        let user = class;
        move || {
            let base = match context.size {
                Size::Sm => FALLBACK_CLASS.merge(FALLBACK_SM_CLASS),
                _ => FALLBACK_CLASS,
            };
            let merged = base.merge(user.get());
            if context.has_image.get() {
                merged.merge(HIDDEN_CLASS)
            } else {
                merged
            }
        }
    };
    view! {
        <span class={merged}>{children}</span>
    }
}

/// A status mark at the bottom right corner of an avatar.
///
/// The children can hold a `size-2` icon; the small avatar leaves it out.
#[component]
pub fn AvatarBadge(class: Prop<Class>, children: rui::Children) -> impl View {
    let context = use_context::<AvatarContext>().expect("AvatarBadge must be placed inside Avatar");
    let (size_class, children) = match context.size {
        Size::Sm => (tw!("size-2"), rui::Children::new()),
        Size::Default => (tw!("size-2.5"), children),
        Size::Lg => (tw!("size-3"), children),
    };
    let merged = {
        let user = class;
        move || BADGE_CLASS.merge(size_class.clone()).merge(user.get())
    };
    view! {
        <span class={merged}>{children}</span>
    }
}

/// A row of overlapping avatars.
#[component]
pub fn AvatarGroup(class: Prop<Class>, children: rui::Children) -> impl View {
    provide_context(AvatarGroupContext);
    let merged = {
        let user = class;
        move || GROUP_CLASS.merge(user.get())
    };
    view! {
        <div class={merged}>{children}</div>
    }
}

/// The number of further avatars at the end of an [`AvatarGroup`].
///
/// Set `size` to the size of the avatars in the group.
#[component]
pub fn AvatarGroupCount(
    #[prop(default)] size: Size,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let size_class = match size {
        Size::Sm => tw!("size-6"),
        Size::Default => tw!("size-8"),
        Size::Lg => tw!("size-10"),
    };
    let merged = {
        let user = class;
        move || {
            GROUP_COUNT_CLASS
                .merge(size_class.clone())
                .merge(user.get())
        }
    };
    view! {
        <div class={merged}>{children}</div>
    }
}

/// Portrait for the stories.
const PORTRAIT_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 40 40\"><rect width=\"40\" height=\"40\" fill=\"#bfdbfe\"/><circle cx=\"20\" cy=\"16\" r=\"7\" fill=\"#1e40af\"/><path d=\"M6 40a14 14 0 0 1 28 0Z\" fill=\"#1e40af\"/></svg>";

/// Plus sign for the badge in the stories.
const PLUS_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"4\" stroke-linecap=\"round\"><path d=\"M5 12h14\"/><path d=\"M12 5v14\"/></svg>";

/// An avatar story with an image, a fallback, badges, and a group.
#[story]
pub fn default() -> impl View {
    view! {
        <div class="flex flex-col items-center gap-6">
            <div class="flex items-center gap-4">
                <Avatar size={Size::Sm}>
                    <AvatarImage src={PORTRAIT_SVG} alt="Ada Lovelace" />
                    <AvatarFallback>"AL"</AvatarFallback>
                    <AvatarBadge />
                </Avatar>
                <Avatar>
                    <AvatarImage src={PORTRAIT_SVG} alt="Ada Lovelace" />
                    <AvatarFallback>"AL"</AvatarFallback>
                    <AvatarBadge class="bg-green-600 dark:bg-green-800" />
                </Avatar>
                <Avatar size={Size::Lg}>
                    <AvatarImage src="" alt="Grace Hopper" />
                    <AvatarFallback>"GH"</AvatarFallback>
                    <AvatarBadge><svg src={PLUS_SVG} class="size-2" /></AvatarBadge>
                </Avatar>
            </div>
            <AvatarGroup>
                <Avatar>
                    <AvatarImage src={PORTRAIT_SVG} alt="Ada Lovelace" />
                    <AvatarFallback>"AL"</AvatarFallback>
                </Avatar>
                <Avatar><AvatarFallback>"GH"</AvatarFallback></Avatar>
                <Avatar><AvatarFallback>"KJ"</AvatarFallback></Avatar>
                <AvatarGroupCount>"+3"</AvatarGroupCount>
            </AvatarGroup>
        </div>
    }
}
```
::

## Installation

:cli-command{command="add avatar"}

## Ownership

Copies the component source to `src/ui/avatar.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot avatar --story default`
