---
title: "Markdown"
description: "Markdown renderer with CommonMark blocks and inline spans, tables, task lists, streaming updates, link and task callbacks, and restylable parts"
name: "markdown"
module: "src/ui/markdown.rs"
group: "Components"
order: 19
categories: ["display"]
stories: ["default","blocks","callbacks","streaming"]
---

::component-preview{name="markdown" story="default"}
```rust
// Markdown — reference registry component.
//
// Copied into projects by `cargo rui add markdown`; from then on the code
// belongs to the project. Needs the facade features `markdown`, `code`,
// `code-all` and `icons`; `cargo rui add` enables them. `markdown` brings the
// parser and document model in `rui::markdown`. The code block item is copied
// as a registry dependency and reused for every fenced or indented code block;
// code blocks therefore share the syntax highlighter, copy button and
// streaming line keys of `CodeBlock`. Tables are laid out with the table item
// (`Table`, `TableHeader`, `TableBody`, `TableRow`, `TableHead`, `TableCell`).
//
// The component renders the owned `rui::markdown` model: headings, paragraphs,
// ordered/unordered and nested lists, task lists, quotes, tables, rules,
// fenced/indented code blocks, strong/emphasis/strikethrough/inline code,
// links, images, soft and hard breaks. Bare http(s) autolinks come from the
// parser. Raw HTML is rendered as literal text, never interpreted.
//
// Streaming: `source` is reactive. While `streaming` is true (the default),
// `Markdown` keeps one `MarkdownStream` and appends only a new source prefix;
// a non-prefix source resets the stream. Unfinished syntax is repaired by
// `MarkdownStream` (open markers, half links, incomplete fences and table
// delimiters stay hidden until they complete). Set `streaming` to false when
// the answer is complete: `finish()` turns repair off and the result equals a
// full parse. Top-level blocks are keyed by `BlockId` and revision; unchanged
// blocks keep their node ids, while a changed block mounts fresh content. Code
// blocks keep their node and receive a reactive source, so `CodeBlock`
// updates only changed lines while a fence streams. The parser limits block
// and inline nesting to depth 32, so deep input never overflows the stack.
//
// Layout and paint limits of the engine: a changed block marks its ancestors
// and the root layout dirty and the frame runs the layout engine and scene
// rebuild for the document; unchanged blocks keep their nodes and cached text
// layouts (they are not reshaped). There is no block-local layout or paint
// invalidation in the engine. On a streaming update the component reads the
// block list through `Signal::with` per block instead of cloning the whole
// document for every block, and an effect run with unchanged source and
// streaming state returns without resetting the block list. The ids list still
// collects every block id and each mounted block content and code-source
// closure scans the full block list, so the reactive update remains
// superlinear in block count until block contents are indexed incrementally.
//
// Links and images never open or fetch anything. A link has the `link` role,
// is tabbable and activates on click or Enter; activation calls `on_link`
// with the target exactly as written in the source (including `javascript:`
// or missing schemes), so the application decides whether and how to open it.
// The target is also exposed as the element's `href` attribute. Task list
// checkboxes are controlled by the parsed model and call
// `on_task_toggle((index, checked))` with the zero-based task index in
// document order and the requested new state; they never change the source or
// application state themselves. Images never load on their own: an inline
// image shows its alt text (or target if alt is empty) as a muted placeholder.
// The application may supply an image source per target through the reactive
// `images` map (path or inline SVG); an image supplied there is drawn with the
// existing image view. Supplied images inside paragraphs and list items,
// including inside strong, emphasis, strikethrough and link spans, are split
// into block image segments with surrounding text in its own rich-text
// paragraph. Images in headings and table cells stay alt text because those
// parts are single rich-text containers. `MarkdownImage` is the reusable part
// that draws a supplied source or falls back to alt text.
//
// Classes follow the existing shadcn-styled items: semantic tokens only, fine
// borders, muted secondary text, a visible focus ring on links, and the same
// light/dark tokens. Every public part (`MarkdownHeading`, `MarkdownParagraph`,
// `MarkdownList`, `MarkdownQuote`, `MarkdownTable`, `MarkdownCodeBlock`,
// `MarkdownRule`, `MarkdownLink`, `MarkdownImage`) takes a reactive `class`
// merged over its base style, so a project can restyle each block type or use
// a part directly.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use rui::markdown::{Alignment, Block, Inline, List, Table, TopBlock};
use rui::prelude::*;
use rui::events::{InputEvent, WindowEvent};
use rui::primitives::checkbox::{
    CheckState, Indicator, IndicatorProps, Root as CheckboxRoot, RootProps,
};
use rui::reactive::{effect, on_cleanup};
use rui::tree::{BuildCx, TreeHandle};
use rui::view::{For, NodeRef, Show};
use rui::{Condition, GridTemplate, StyleDecl};

use super::code_block::{CodeBlock, CodeBlockProps};
use super::table::{self, Table as TableView, TableProps};

const ROOT_CLASS: Class = tw!(
    "flex w-full min-w-0 select-text flex-col gap-3 text-sm leading-relaxed text-foreground"
);
const BLOCK_CLASS: Class = tw!("min-w-0");
const PARAGRAPH_CLASS: Class = tw!("min-w-0 whitespace-pre-line leading-relaxed");
const INLINE_FLOW_CLASS: Class = tw!("flex min-w-0 flex-col gap-2");
const LIST_CLASS: Class = tw!("flex min-w-0 flex-col gap-1");
const LIST_NESTED_CLASS: Class = tw!("mt-1");
const LIST_ITEM_CLASS: Class = tw!("flex min-w-0 items-start gap-2");
const LIST_MARKER_CLASS: Class =
    tw!("w-5 shrink-0 select-none text-right text-muted-foreground");
const LIST_CONTENT_TIGHT_CLASS: Class = tw!("flex min-w-0 flex-1 flex-col");
const LIST_CONTENT_LOOSE_CLASS: Class = tw!("flex min-w-0 flex-1 flex-col gap-2");
const QUOTE_CLASS: Class = tw!(
    "flex min-w-0 flex-col gap-2 border-l-2 border-border pl-4 text-muted-foreground"
);
const RULE_CLASS: Class = tw!("my-1 h-px w-full shrink-0 bg-border");
const LINK_CLASS: Class = tw!(
    "cursor-pointer rounded-[2px] text-primary underline outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50"
);
const STRONG_CLASS: Class = tw!("font-semibold");
const EMPHASIS_CLASS: Class = tw!("italic");
const STRIKETHROUGH_CLASS: Class = tw!("line-through");
const INLINE_CODE_CLASS: Class =
    tw!("rounded bg-muted px-1 py-0.5 font-mono text-[13px] text-foreground");
const IMAGE_CLASS: Class = tw!("max-w-full rounded-md");
const IMAGE_FALLBACK_CLASS: Class = tw!("text-muted-foreground italic");
const TABLE_CLASS: Class = tw!("rounded-lg border border-border");
/// The table frame already closes the last row.
const TABLE_LAST_ROW_CLASS: Class = tw!("border-b-0");
const TABLE_CELL_CLASS: Class = tw!("text-left");
const TABLE_CELL_CENTER_CLASS: Class = tw!("text-center");
const TABLE_CELL_RIGHT_CLASS: Class = tw!("text-right");
const TASK_MARKER_CLASS: Class = tw!("flex w-5 shrink-0 justify-end pt-0.5");
const TASK_CHECKBOX_CLASS: Class = tw!(
    "inline-flex size-4 shrink-0 items-center justify-center rounded-[4px] border border-input shadow-xs transition-shadow outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-50 dark:bg-input/30 data-[state=checked]:border-primary data-[state=checked]:bg-primary data-[state=checked]:text-primary-foreground dark:data-[state=checked]:bg-primary motion-reduce:transition-none"
);
const TASK_INDICATOR_CLASS: Class = tw!(
    "flex items-center justify-center data-[state=unchecked]:hidden"
);
const CHECK_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M20 6 9 17l-5-5\"/></svg>";

/// Heading typography for the Markdown heading levels.
fn heading_class(level: u8) -> Class {
    match level {
        1 => tw!("text-2xl font-bold leading-tight tracking-tight"),
        2 => tw!("text-xl font-semibold leading-tight tracking-tight"),
        3 => tw!("text-lg font-semibold leading-tight"),
        4 => tw!("text-base font-semibold leading-snug"),
        5 => tw!("text-sm font-semibold leading-snug"),
        _ => tw!("text-sm font-medium leading-snug text-muted-foreground"),
    }
}

/// Equal-column grid template shared by every row of a Markdown table.
fn columns_class(columns: usize) -> Class {
    let columns = columns.clamp(1, u16::MAX as usize) as u16;
    Class {
        decls: vec![StyleDecl::new(
            Condition::Always,
            StyleProp::GridColumns(GridTemplate::EqualColumns(columns)),
        )]
        .into(),
        source: format!("grid-cols-{columns}").into(),
        group: false,
    }
}

fn cell_class(alignment: Alignment) -> Class {
    match alignment {
        Alignment::Center => TABLE_CELL_CLASS.merge(TABLE_CELL_CENTER_CLASS),
        Alignment::Right => TABLE_CELL_CLASS.merge(TABLE_CELL_RIGHT_CLASS),
        Alignment::Left | Alignment::None => TABLE_CELL_CLASS,
    }
}

/// A Markdown heading with the heading role and level.
///
/// `level` is 1 to 6 and sets both the accessible heading level and the type
/// scale. `class` is reactive and merges over the base style.
///
/// # Example
///
/// ```rust,ignore
/// // Inside the copied `src/ui/markdown.rs` module:
/// use rui::prelude::*;
///
/// let view = view! { <MarkdownHeading level={2}>"Title"</MarkdownHeading> };
/// ```
///
/// The example is ignored as a standalone doctest because the copied
/// component lives in the application's `ui` module, where `MarkdownHeading`
/// is in scope together with the other parts.
#[component]
pub fn MarkdownHeading(level: u8, class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || heading_class(level).merge(user.get())
    };
    let mut heading = rich_text()
        .role(AccessRole::Heading)
        .class(merged)
        .attr("aria-level", level.to_string());
    heading = heading.child(children);
    heading
}

/// A Markdown paragraph rendered as one rich-text paragraph.
///
/// `class` is reactive and merges over the base style.
///
/// # Example
///
/// ```rust,ignore
/// // Inside the copied `src/ui/markdown.rs` module:
/// use rui::prelude::*;
///
/// let view = view! { <MarkdownParagraph>"Hello " <span class="font-semibold">"world"</span></MarkdownParagraph> };
/// ```
///
/// The example is ignored as a standalone doctest because the copied
/// component lives in the application's `ui` module.
#[component]
pub fn MarkdownParagraph(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || PARAGRAPH_CLASS.merge(user.get())
    };
    let mut paragraph = rich_text().class(merged);
    paragraph = paragraph.child(children);
    paragraph
}

/// A Markdown list container with the list role.
///
/// `ordered` and `tight` are exposed for styling and inspection through
/// `data-ordered` and `data-tight`; `class` is reactive and merges over the
/// base style.
///
/// # Example
///
/// ```rust,ignore
/// // Inside the copied `src/ui/markdown.rs` module:
/// use rui::prelude::*;
///
/// let view = view! { <MarkdownList ordered=true>"Items"</MarkdownList> };
/// ```
///
/// The example is ignored as a standalone doctest because the copied
/// component lives in the application's `ui` module.
#[component]
pub fn MarkdownList(
    #[prop(default)] ordered: bool,
    #[prop(default)] tight: bool,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || LIST_CLASS.merge(user.get())
    };
    let mut list = div()
        .role(AccessRole::List)
        .class(merged)
        .attr("data-ordered", ordered)
        .attr("data-tight", tight);
    list = list.child(children);
    list
}

/// A block quote container.
///
/// `class` is reactive and merges over the base style.
///
/// # Example
///
/// ```rust,ignore
/// // Inside the copied `src/ui/markdown.rs` module:
/// use rui::prelude::*;
///
/// let view = view! { <MarkdownQuote>"Quoted"</MarkdownQuote> };
/// ```
///
/// The example is ignored as a standalone doctest because the copied
/// component lives in the application's `ui` module.
#[component]
pub fn MarkdownQuote(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || QUOTE_CLASS.merge(user.get())
    };
    let mut quote = div().class(merged);
    quote = quote.child(children);
    quote
}

/// A thematic break rendered as a separator rule.
///
/// `class` is reactive and merges over the base style.
///
/// # Example
///
/// ```rust,ignore
/// // Inside the copied `src/ui/markdown.rs` module:
/// use rui::prelude::*;
///
/// let view = view! { <MarkdownRule /> };
/// ```
///
/// The example is ignored as a standalone doctest because the copied
/// component lives in the application's `ui` module.
#[component]
pub fn MarkdownRule(class: Prop<Class>) -> impl View {
    let merged = {
        let user = class;
        move || RULE_CLASS.merge(user.get())
    };
    div()
        .role(AccessRole::Separator)
        .class(merged)
}

/// A Markdown table built on the table registry item.
///
/// `columns` is the number of equal grid tracks shared by every row; `label`
/// names the table for assistive technology and defaults to "Markdown table".
/// `class` is reactive and merges over the table style.
///
/// # Example
///
/// ```rust,ignore
/// // Inside the copied `src/ui/markdown.rs` module:
/// use rui::prelude::*;
///
/// let view = view! { <MarkdownTable columns={2} label="Data">"Cells"</MarkdownTable> };
/// ```
///
/// The example is ignored as a standalone doctest because the copied
/// component lives in the application's `ui` module.
#[component]
pub fn MarkdownTable(
    columns: Prop<usize>,
    #[prop(default = String::from("Markdown table"))] label: String,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let grid = {
        let columns = columns;
        Prop::closure(move || columns_class(columns.get()))
    };
    let merged = {
        let user = class;
        move || TABLE_CLASS.merge(user.get())
    };
    TableView(
        TableProps::builder()
            .label(label)
            .columns(grid)
            .class(merged)
            .children(children)
            .build(),
    )
}

/// A Markdown code block rendered with the code block item.
///
/// `source` and `language` are reactive and forwarded to [`CodeBlock`], so
/// streaming fenced code updates only changed lines. `class` is reactive and
/// merges over the code block style.
///
/// # Example
///
/// ```rust,ignore
/// // Inside the copied `src/ui/markdown.rs` module:
/// use rui::prelude::*;
///
/// let view = view! { <MarkdownCodeBlock source="fn main() {}" language="rs" /> };
/// ```
///
/// The example is ignored as a standalone doctest because the copied
/// component lives in the application's `ui` module.
#[component]
pub fn MarkdownCodeBlock(
    source: Prop<String>,
    #[prop(default)] language: Prop<String>,
    class: Prop<Class>,
) -> impl View {
    let merged = {
        let user = class;
        move || Class::EMPTY.merge(user.get())
    };
    CodeBlock(
        CodeBlockProps::builder()
            .source(source)
            .language(language)
            .class(merged)
            .build(),
    )
}

/// A Markdown link with the link role, keyboard activation and callback.
///
/// `target` is passed to `on_link` exactly as written when the link activates
/// by click or Enter; nothing is opened by this component. `target` is also
/// exposed as the element's `href` attribute. `class` is reactive and merges
/// over the base style.
///
/// # Example
///
/// ```rust,ignore
/// // Inside the copied `src/ui/markdown.rs` module:
/// use rui::prelude::*;
///
/// let seen = signal(String::new());
/// let view = view! {
///     <MarkdownLink target="https://example.test" on_link={move |url: String| seen.set(url)}>
///         "Example"
///     </MarkdownLink>
/// };
/// ```
///
/// The example is ignored as a standalone doctest because the copied
/// component lives in the application's `ui` module.
#[component]
pub fn MarkdownLink(
    target: Prop<String>,
    class: Prop<Class>,
    on_link: rui::Callback<String>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || LINK_CLASS.merge(user.get())
    };
    let href = {
        let target = target.clone();
        move || target.get()
    };
    let click = {
        let target = target;
        let on_link = on_link;
        move |cx: &mut EventCtx<'_>| {
            cx.stop_propagation();
            on_link.call(target.get());
        }
    };
    let mut link = div()
        .role(AccessRole::Link)
        .class(merged)
        .attr("tabindex", "0")
        .attr("href", href)
        .on(Event::Click, click);
    link = link.child(children);
    link
}

/// An image part that draws an explicitly supplied source or falls back to
/// its alt text.
///
/// `src` is empty by default, which renders the alt text (or `target` when
/// the alt is empty) as a muted placeholder without loading anything.
/// A non-empty `src` is drawn with the existing image view; the application
/// supplies it, so remote Markdown URLs are never fetched by the component
/// itself. `class` is reactive and merges over the image style.
///
/// # Example
///
/// ```rust,ignore
/// // Inside the copied `src/ui/markdown.rs` module:
/// use rui::prelude::*;
///
/// let view = view! { <MarkdownImage alt="Logo" target="logo.svg" src="logo.svg" /> };
/// ```
///
/// The example is ignored as a standalone doctest because the copied
/// component lives in the application's `ui` module.
#[component]
pub fn MarkdownImage(
    #[prop(default)] alt: Prop<String>,
    #[prop(default)] target: Prop<String>,
    #[prop(default)] src: Prop<String>,
    class: Prop<Class>,
) -> impl View {
    let image_class = {
        let user = class.clone();
        move || IMAGE_CLASS.merge(user.get())
    };
    let fallback_class = {
        let user = class;
        move || IMAGE_FALLBACK_CLASS.merge(user.get())
    };
    let has_image = {
        let src = src.clone();
        move || !src.get().trim().is_empty()
    };
    let fallback_text = {
        let alt = alt.clone();
        let target = target;
        move || {
            let alt = alt.get();
            if alt.is_empty() {
                target.get()
            } else {
                alt
            }
        }
    };
    let fallback_label = {
        let alt = alt.clone();
        move || {
            let alt = alt.get();
            if alt.is_empty() {
                String::from("Image")
            } else {
                alt
            }
        }
    };
    let image = {
        let src = src.clone();
        let alt = alt.clone();
        move || view! { <img src={src.clone()} alt={alt.clone()} class={image_class.clone()} /> }
    };
    let fallback = move || {
        view! {
            <span
                class={fallback_class.clone()}
                role="image"
                label={fallback_label.clone()}
            >
                {fallback_text.clone()}
            </span>
        }
    };
    Show::new(has_image, image, fallback)
}

/// Renders a Markdown document with the `rui::markdown` parser and model.
///
/// `source` is reactive and rendered incrementally with `MarkdownStream`.
/// `streaming` defaults to true: appended text reparses only the trailing open
/// block and unfinished syntax stays hidden by the parser's streaming repair.
/// Set `streaming` to false when the text is complete to call `finish()` and
/// turn repair off; a source that is not a prefix of the previous source resets
/// the stream with `set_source`. `images` maps an image target to an
/// application-supplied source (a file path or inline SVG); other image
/// targets show their alt text and nothing is fetched or opened. Supplied
/// images in paragraphs and list items, including nested inside strong,
/// emphasis, strikethrough or link spans, render as block image segments;
/// images in headings and table cells remain alt text. `class` is reactive
/// and merges over the root style.
///
/// `on_link` receives link targets exactly as written when clicked or
/// activated with Enter. `on_task_toggle` receives `(index, checked)` with the
/// zero-based index of the task item in document order and the requested state
/// when a task checkbox is toggled. A toggled checkbox that had the keyboard
/// focus keeps it: when the application applies the toggle and the changed
/// block remounts, the replacement checkbox of the same task takes the focus
/// back. The marker-to-index map is rebuilt on
/// every parse; a stale checkbox whose marker is no longer in the model is a
/// safe no-op and does not report another task. Both callbacks belong to the
/// application: the component never opens a URL, fetches an image, or changes
/// task state on its own.
///
/// # Example
///
/// ```rust,ignore
/// // Inside the copied `src/ui/markdown.rs` module:
/// use rui::prelude::*;
///
/// let document = "## Status\n\n- [ ] **Run** tests\n\n[Details](https://example.test)";
/// let view = view! {
///     <Markdown
///         source={document}
///         on_link={move |url: String| println!("open {url}")}
///         on_task_toggle={move |(index, checked): (usize, bool)| {
///             println!("task {index} -> {checked}");
///         }}
///     />
/// };
/// ```
///
/// The example is ignored as a standalone doctest because the copied
/// component lives in the application's `ui` module, where `Markdown` is in
/// scope together with its parts.
#[component]
pub fn Markdown(
    source: Prop<String>,
    #[prop(default = true)] streaming: Prop<bool>,
    #[prop(default)] images: Prop<HashMap<String, String>>,
    class: Prop<Class>,
    on_link: rui::Callback<String>,
    on_task_toggle: rui::Callback<(usize, bool)>,
) -> impl View {
    let merged = {
        let user = class;
        move || ROOT_CLASS.merge(user.get())
    };
    let blocks = signal(Vec::<TopBlock>::new());
    let image_generation = signal(0_u64);
    let task_indices = Rc::new(RefCell::new(HashMap::<usize, usize>::new()));

    {
        let task_indices = Rc::clone(&task_indices);
        let stream = Rc::new(RefCell::new((rui::markdown::MarkdownStream::new(), false)));
        effect(move || {
            let next = source.get();
            let is_streaming = streaming.get();
            let mut state = stream.borrow_mut();
            let previous = state.0.source().to_string();
            let mut changed = false;
            if next != previous {
                if next.starts_with(&previous) {
                    state.0.append(&next[previous.len()..]);
                } else {
                    state.0.set_source(&next);
                }
                state.1 = false;
                changed = true;
            }
            if !is_streaming && !state.1 {
                state.0.finish();
                state.1 = true;
                changed = true;
            }
            if !changed {
                return;
            }
            let current = state.0.blocks().to_vec();
            {
                let mut map = task_indices.borrow_mut();
                map.clear();
                let mut ordinal = 0usize;
                for block in &current {
                    collect_task_indices(&block.block, &mut map, &mut ordinal);
                }
            }
            blocks.set(current);
        });
    }
    {
        let images = images.clone();
        let seen = Rc::new(RefCell::new(images.with_untracked(Clone::clone)));
        effect(move || {
            let map = images.get();
            if *seen.borrow() != map {
                *seen.borrow_mut() = map;
                image_generation.update(|generation| *generation = generation.wrapping_add(1));
            }
        });
    }

    let ctx = RenderContext {
        on_link,
        on_task_toggle,
        task_indices,
        task_focus: TaskFocus::default(),
        images,
    };
    let ids = move || {
        blocks.with(|blocks| blocks.iter().map(|block| block.id).collect::<Vec<_>>())
    };
    let list = For::new(
        ids,
        |id| *id,
        move |id| {
            let id = *id;
            let render_ctx = ctx.clone();
            let content = {
                let generation = image_generation;
                move || {
                    let generation = generation.get();
                    blocks.with(|blocks| {
                        blocks
                            .iter()
                            .filter(|block| block.id == id)
                            .map(|block| (block.clone(), generation))
                            .collect::<Vec<_>>()
                    })
                }
            };
            let items = For::new(
                content,
                |(block, generation)| {
                    let key = if matches!(block.block, Block::CodeBlock { .. }) {
                        0
                    } else {
                        block.revision
                    };
                    (block.id, key, *generation)
                },
                move |(block, _)| {
                    let ctx = render_ctx.clone();
                    if matches!(block.block, Block::CodeBlock { .. }) {
                        let source = Prop::closure(move || {
                            blocks.with(|blocks| {
                                find_block(blocks, id).map_or_else(String::new, |block| {
                                    match &block.block {
                                        Block::CodeBlock { text, .. } => text.clone(),
                                        _ => String::new(),
                                    }
                                })
                            })
                        });
                        let language = Prop::closure(move || {
                            blocks.with(|blocks| {
                                find_block(blocks, id).map_or_else(String::new, |block| {
                                    match &block.block {
                                        Block::CodeBlock { language, .. } => {
                                            language.clone().unwrap_or_default()
                                        }
                                        _ => String::new(),
                                    }
                                })
                            })
                        });
                        AnyView::new(MarkdownCodeBlock(
                            MarkdownCodeBlockProps::builder()
                                .source(source)
                                .language(language)
                                .build(),
                        ))
                    } else {
                        render_block(&block.block, &ctx)
                    }
                },
            );
            div()
                .class(BLOCK_CLASS)
                .attr("data-block-id", id.value().to_string())
                .child(items)
        },
    );
    let mut root = div().class(merged);
    root = root.child(list);
    root
}

#[derive(Clone)]
struct RenderContext {
    on_link: rui::Callback<String>,
    on_task_toggle: rui::Callback<(usize, bool)>,
    task_indices: Rc<RefCell<HashMap<usize, usize>>>,
    task_focus: TaskFocus,
    images: Prop<HashMap<String, String>>,
}

/// Focus bookkeeping for task checkboxes across block remounts.
///
/// Toggling a task changes the block revision, so the list remounts and the
/// focused checkbox node is replaced. `restore` remembers the index and node
/// id of the toggled checkbox that had focus; its remounted replacement takes
/// the focus back on mount, but only when the replaced node still holds the
/// focus at that moment. A blur because the focus moved elsewhere (a
/// different focused node, or a real input such as a click on the
/// background) clears `restore`, so an ignored toggle cannot steal the focus
/// back later; the blur the tree dispatches while removing the focused node
/// during the remount (synthetic input, no focused node) leaves it alone.
#[derive(Clone, Default)]
struct TaskFocus {
    /// Node id of the task checkbox that currently has focus, if any.
    focused: Rc<Cell<Option<NodeId>>>,
    /// Index and node id of the toggled checkbox whose remounted replacement
    /// should receive the focus.
    restore: Rc<Cell<Option<(usize, NodeId)>>>,
    /// Tree handle of the mounted checkboxes, to read the current focus.
    handle: Rc<RefCell<Option<TreeHandle>>>,
}

fn find_block(blocks: &[TopBlock], id: rui::markdown::BlockId) -> Option<&TopBlock> {
    blocks.iter().find(|block| block.id == id)
}

fn collect_task_indices(block: &Block, map: &mut HashMap<usize, usize>, ordinal: &mut usize) {
    match block {
        Block::List(list) => {
            for item in &list.items {
                if let Some(task) = &item.task {
                    map.insert(task.marker.start, *ordinal);
                    *ordinal += 1;
                }
                for child in &item.blocks {
                    collect_task_indices(child, map, ordinal);
                }
            }
        }
        Block::Quote { blocks } => {
            for child in blocks {
                collect_task_indices(child, map, ordinal);
            }
        }
        _ => {}
    }
}

fn inline_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    for inline in inlines {
        match inline {
            Inline::Text(text) | Inline::Code(text) => out.push_str(text),
            Inline::Strong(inner) | Inline::Emphasis(inner) | Inline::Strikethrough(inner) => {
                out.push_str(&inline_text(inner));
            }
            Inline::Link { text, .. } => out.push_str(&inline_text(text)),
            Inline::Image { alt, target, .. } => {
                if alt.is_empty() {
                    out.push_str(target);
                } else {
                    out.push_str(alt);
                }
            }
            Inline::SoftBreak | Inline::HardBreak => out.push(' '),
        }
    }
    out
}

fn blocks_text(blocks: &[Block]) -> String {
    let mut parts = Vec::new();
    for block in blocks {
        match block {
            Block::Heading { inlines, .. } | Block::Paragraph { inlines } => {
                parts.push(inline_text(inlines));
            }
            Block::List(list) => {
                for item in &list.items {
                    parts.push(blocks_text(&item.blocks));
                }
            }
            Block::Quote { blocks } => parts.push(blocks_text(blocks)),
            Block::CodeBlock { text, .. } => parts.push(text.clone()),
            Block::Table(table) => {
                for cell in &table.head {
                    parts.push(inline_text(cell));
                }
                for row in &table.rows {
                    for cell in row {
                        parts.push(inline_text(cell));
                    }
                }
            }
            Block::ThematicBreak => {}
        }
    }
    parts.join(" ")
}

fn inline_children(inlines: &[Inline], ctx: &RenderContext) -> rui::Children {
    let mut children = rui::Children::new();
    for inline in inlines {
        match inline {
            Inline::Text(value) => {
                children = children.child(text(value.clone()));
            }
            Inline::Strong(inner) => {
                children = children.child(
                    div()
                        .class(STRONG_CLASS)
                        .child(inline_children(inner, ctx)),
                );
            }
            Inline::Emphasis(inner) => {
                children = children.child(
                    div()
                        .class(EMPHASIS_CLASS)
                        .child(inline_children(inner, ctx)),
                );
            }
            Inline::Strikethrough(inner) => {
                children = children.child(
                    div()
                        .class(STRIKETHROUGH_CLASS)
                        .child(inline_children(inner, ctx)),
                );
            }
            Inline::Code(code) => {
                // Only inline elements paint a background inside rich text.
                children = children.child(
                    div().class(INLINE_CODE_CLASS).child(text(code.clone())),
                );
            }
            Inline::Link { text, target, .. } => {
                children = children.child(MarkdownLink(
                    MarkdownLinkProps::builder()
                        .target(Prop::Value(target.clone()))
                        .on_link(ctx.on_link.clone())
                        .children(inline_children(text, ctx))
                        .build(),
                ));
            }
            Inline::Image { alt, target, .. } => {
                let shown = if alt.is_empty() { target } else { alt };
                let label = if alt.is_empty() {
                    String::from("Image")
                } else {
                    alt.clone()
                };
                children = children.child(
                    div()
                        .role(AccessRole::Image)
                        .label(label)
                        .class(IMAGE_FALLBACK_CLASS)
                        .child(text(shown.clone())),
                );
            }
            Inline::SoftBreak => {
                children = children.child(text(" "));
            }
            Inline::HardBreak => {
                children = children.child(text("\n"));
            }
        }
    }
    children
}

/// Wraps the inlines of a table cell in one line of rich text, so mixed spans
/// share a baseline and inline code keeps the width of its text.
fn cell_children(inlines: &[Inline], ctx: &RenderContext) -> rui::Children {
    rui::Children::new().child(
        rich_text()
            .class(tw!("min-w-0"))
            .child(inline_children(inlines, ctx)),
    )
}

fn supplied_image(images: &HashMap<String, String>, target: &str) -> Option<String> {
    images
        .get(target)
        .filter(|source| !source.trim().is_empty())
        .cloned()
}

fn inline_has_supplied_image(inlines: &[Inline], images: &HashMap<String, String>) -> bool {
    inlines.iter().any(|inline| match inline {
        Inline::Image { target, .. } => supplied_image(images, target).is_some(),
        Inline::Strong(inner) | Inline::Emphasis(inner) | Inline::Strikethrough(inner) => {
            inline_has_supplied_image(inner, images)
        }
        Inline::Link { text, .. } => inline_has_supplied_image(text, images),
        _ => false,
    })
}

fn flush_inline_pending(
    pending: &mut Vec<Inline>,
    ctx: &RenderContext,
    stack: &mut rui::Children,
) {
    if pending.is_empty() {
        return;
    }
    let segment = std::mem::take(pending);
    stack.push(MarkdownParagraph(
        MarkdownParagraphProps::builder()
            .children(inline_children(&segment, ctx))
            .build(),
    ));
}

fn supplied_image_view(alt: &str, target: &str, source: String) -> AnyView {
    AnyView::new(MarkdownImage(
        MarkdownImageProps::builder()
            .alt(Prop::Value(alt.to_string()))
            .target(Prop::Value(target.to_string()))
            .src(Prop::Value(source))
            .build(),
    ))
}

fn flow_inline_segments(
    inlines: &[Inline],
    ctx: &RenderContext,
    images: &HashMap<String, String>,
    stack: &mut rui::Children,
) {
    let mut pending = Vec::<Inline>::new();
    for inline in inlines {
        match inline {
            Inline::Image { alt, target, .. }
                if supplied_image(images, target).is_some() =>
            {
                flush_inline_pending(&mut pending, ctx, stack);
                let source = supplied_image(images, target).unwrap_or_default();
                stack.push(supplied_image_view(alt, target, source));
            }
            Inline::Strong(inner) if inline_has_supplied_image(inner, images) => {
                flush_inline_pending(&mut pending, ctx, stack);
                let mut children = rui::Children::new();
                flow_inline_segments(inner, ctx, images, &mut children);
                stack.push(
                    div()
                        .class(STRONG_CLASS.merge(INLINE_FLOW_CLASS))
                        .child(children),
                );
            }
            Inline::Emphasis(inner) if inline_has_supplied_image(inner, images) => {
                flush_inline_pending(&mut pending, ctx, stack);
                let mut children = rui::Children::new();
                flow_inline_segments(inner, ctx, images, &mut children);
                stack.push(
                    div()
                        .class(EMPHASIS_CLASS.merge(INLINE_FLOW_CLASS))
                        .child(children),
                );
            }
            Inline::Strikethrough(inner) if inline_has_supplied_image(inner, images) => {
                flush_inline_pending(&mut pending, ctx, stack);
                let mut children = rui::Children::new();
                flow_inline_segments(inner, ctx, images, &mut children);
                stack.push(
                    div()
                        .class(STRIKETHROUGH_CLASS.merge(INLINE_FLOW_CLASS))
                        .child(children),
                );
            }
            Inline::Link { text, target, .. }
                if inline_has_supplied_image(text, images) =>
            {
                flush_inline_pending(&mut pending, ctx, stack);
                let mut children = rui::Children::new();
                flow_inline_segments(text, ctx, images, &mut children);
                stack.push(MarkdownLink(
                    MarkdownLinkProps::builder()
                        .target(Prop::Value(target.clone()))
                        .class(Prop::Value(INLINE_FLOW_CLASS))
                        .on_link(ctx.on_link.clone())
                        .children(children)
                        .build(),
                ));
            }
            _ => pending.push(inline.clone()),
        }
    }
    flush_inline_pending(&mut pending, ctx, stack);
}

fn paragraph_view(inlines: &[Inline], ctx: &RenderContext) -> AnyView {
    let images = ctx.images.with_untracked(Clone::clone);
    if !inline_has_supplied_image(inlines, &images) {
        return AnyView::new(MarkdownParagraph(
            MarkdownParagraphProps::builder()
                .children(inline_children(inlines, ctx))
                .build(),
        ));
    }
    let mut stack = rui::Children::new();
    flow_inline_segments(inlines, ctx, &images, &mut stack);
    AnyView::new(div().class(INLINE_FLOW_CLASS).child(stack))
}

fn checkbox_view(
    task_checked: bool,
    label: String,
    marker_start: usize,
    ctx: &RenderContext,
) -> AnyView {
    let checked = if task_checked {
        CheckState::Checked
    } else {
        CheckState::Unchecked
    };
    let indices = Rc::clone(&ctx.task_indices);
    let on_task_toggle = ctx.on_task_toggle.clone();
    let focus = ctx.task_focus.clone();
    let node_ref = NodeRef::new();
    let index = ctx.task_indices.borrow().get(&marker_start).copied();
    let indicator = Indicator(
        IndicatorProps::builder()
            .class(TASK_INDICATOR_CLASS)
            .children(
                rui::Children::new().child(rui::svg(CHECK_SVG).class(tw!("size-3.5 shrink-0"))),
            )
            .build(),
    );
    // The checkbox adopts this element (as_child), so the node reference and
    // the focus bookkeeping sit on the checkbox itself.
    let box_element = div()
        .node_ref(node_ref.clone())
        .on(Event::Focus, {
            let focus = focus.clone();
            move |cx: &mut EventCtx<'_>| focus.focused.set(Some(cx.target()))
        })
        .on(Event::Blur, {
            let focus = focus.clone();
            move |cx: &mut EventCtx<'_>| {
                if focus.focused.get() == Some(cx.target()) {
                    focus.focused.set(None);
                }
                // Clear a pending restore when the focus moved elsewhere.
                // The tree updates the focused node before dispatching Blur,
                // so a different focused node means the focus moved on (Tab,
                // click on another element, programmatic focus). A blur with
                // a real input also means the focus moved (for example a
                // click on the background). Only the blur the tree dispatches
                // while removing the focused node during a remount —
                // synthetic input and no focused node — leaves the restore
                // alone, so the remounted replacement still takes the focus.
                let current = focus.handle.borrow().as_ref().and_then(|handle| {
                    handle.focused_node().try_get_untracked().flatten()
                });
                let moved_elsewhere = current.is_some_and(|node| node != cx.target());
                let synthetic =
                    matches!(cx.input(), InputEvent::Window(WindowEvent::Focused(true)));
                if moved_elsewhere || !synthetic {
                    focus.restore.set(None);
                }
            }
        })
        .child(indicator);
    let root = CheckboxRoot(
        RootProps::builder()
            .checked(checked)
            .label(label)
            .class(TASK_CHECKBOX_CLASS)
            .as_child(true)
            .on_change({
                let focus = focus.clone();
                let node_ref = node_ref.clone();
                move |next: CheckState| {
                    if let Some(index) = indices.borrow().get(&marker_start).copied() {
                        // The block remounts when the application applies the
                        // toggle; remember the focused task so its replacement
                        // receives the focus back.
                        if let (Some(my_node), Some(focused_node)) =
                            (node_ref.id(), focus.focused.get())
                            && my_node == focused_node
                        {
                            focus.restore.set(Some((index, my_node)));
                        }
                        on_task_toggle.call((index, next == CheckState::Checked));
                    }
                }
            })
            .children(rui::Children::new().child(box_element))
            .build(),
    );
    AnyView::new(TaskCheckbox {
        index,
        node_ref,
        focus,
        inner: AnyView::new(root),
    })
}

/// A task checkbox that gives the focus back to its remounted replacement.
struct TaskCheckbox {
    index: Option<usize>,
    node_ref: NodeRef,
    focus: TaskFocus,
    inner: AnyView,
}

impl View for TaskCheckbox {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        *self.focus.handle.borrow_mut() = Some(cx.handle());
        let node = self.inner.mount(cx);
        if let (Some(index), Some((restore_index, old_node))) =
            (self.index, self.focus.restore.get())
            && index == restore_index
        {
            self.focus.restore.set(None);
            // Take the focus back only when the replaced checkbox still held
            // it at this moment. New nodes mount before the old ones are
            // removed, so the old node is still the focused one then; when
            // the focus moved elsewhere in between, the blur already cleared
            // the restore and this check fails safe as well.
            let still_focused =
                cx.handle().focused_node().try_get_untracked().flatten() == Some(old_node);
            if still_focused {
                self.node_ref.focus();
                self.focus.focused.set(self.node_ref.id());
            }
        }
        let focus = self.focus.clone();
        let node_ref = self.node_ref.clone();
        on_cleanup(move || {
            if focus.focused.get() == node_ref.id() {
                focus.focused.set(None);
            }
        });
        node
    }
}

fn render_list(list: &List, ctx: &RenderContext, nested: bool) -> AnyView {
    let mut items = rui::Children::new();
    for (index, item) in list.items.iter().enumerate() {
        let label = blocks_text(&item.blocks);
        let marker = if list.ordered {
            format!("{}.", list.start.saturating_add(index as u64))
        } else {
            String::from("•")
        };
        let marker_view = if let Some(task) = &item.task {
            let label = if label.is_empty() {
                String::from("Task item")
            } else {
                label
            };
            AnyView::new(
                div()
                    .class(TASK_MARKER_CLASS)
                    .child(checkbox_view(task.checked, label, task.marker.start, ctx)),
            )
        } else {
            AnyView::new(text(marker).class(LIST_MARKER_CLASS))
        };
        let content_class = if list.tight {
            LIST_CONTENT_TIGHT_CLASS
        } else {
            LIST_CONTENT_LOOSE_CLASS
        };
        let mut content = div().class(content_class);
        let mut child_views = rui::Children::new();
        for block in &item.blocks {
            child_views = child_views.child(render_block_at(block, ctx, true));
        }
        content = content.child(child_views);
        let row = AnyView::new(
            div()
                .role(AccessRole::ListItem)
                .class(LIST_ITEM_CLASS)
                .child(marker_view)
                .child(content),
        );
        items = items.child(row);
    }
    let class = if nested {
        Prop::Value(LIST_NESTED_CLASS)
    } else {
        Prop::Value(Class::EMPTY)
    };
    AnyView::new(MarkdownList(
        MarkdownListProps::builder()
            .ordered(list.ordered)
            .tight(list.tight)
            .class(class)
            .children(items)
            .build(),
    ))
}

fn render_table(table: &Table, ctx: &RenderContext) -> AnyView {
    let columns = table
        .head
        .len()
        .max(table.alignments.len())
        .max(table.rows.iter().map(Vec::len).max().unwrap_or(0))
        .max(1);
    let mut children = rui::Children::new();
    let mut head_cells = rui::Children::new();
    for (column, cell) in table.head.iter().enumerate() {
        let alignment = table
            .alignments
            .get(column)
            .copied()
            .unwrap_or(Alignment::None);
        head_cells = head_cells.child(table::TableHead(
            table::TableHeadProps::builder()
                .class(Prop::Value(cell_class(alignment)))
                .children(cell_children(cell, ctx))
                .build(),
        ));
    }
    let header_row = table::TableRow(
        table::TableRowProps::builder()
            .children(head_cells)
            .build(),
    );
    children = children.child(table::TableHeader(
        table::TableHeaderProps::builder()
            .children(rui::Children::new().child(header_row))
            .build(),
    ));
    if !table.rows.is_empty() {
        let mut body_rows = rui::Children::new();
        for (index, row) in table.rows.iter().enumerate() {
            let mut cells = rui::Children::new();
            for (column, cell) in row.iter().enumerate() {
                let alignment = table
                    .alignments
                    .get(column)
                    .copied()
                    .unwrap_or(Alignment::None);
                cells = cells.child(table::TableCell(
                    table::TableCellProps::builder()
                        .class(Prop::Value(cell_class(alignment)))
                        .children(cell_children(cell, ctx))
                        .build(),
                ));
            }
            body_rows = body_rows.child(table::TableRow(
                table::TableRowProps::builder()
                    .class(Prop::Value(if index + 1 == table.rows.len() {
                        TABLE_LAST_ROW_CLASS
                    } else {
                        Class::EMPTY
                    }))
                    .children(cells)
                    .build(),
            ));
        }
        children = children.child(table::TableBody(
            table::TableBodyProps::builder()
                .children(body_rows)
                .build(),
        ));
    }
    AnyView::new(MarkdownTable(
        MarkdownTableProps::builder()
            .columns(Prop::Value(columns))
            .label(String::from("Markdown table"))
            .children(children)
            .build(),
    ))
}

fn render_block(block: &Block, ctx: &RenderContext) -> AnyView {
    render_block_at(block, ctx, false)
}

fn render_block_at(block: &Block, ctx: &RenderContext, nested_list: bool) -> AnyView {
    match block {
        Block::Heading { level, inlines } => AnyView::new(MarkdownHeading(
            MarkdownHeadingProps::builder()
                .level(*level)
                .children(inline_children(inlines, ctx))
                .build(),
        )),
        Block::Paragraph { inlines } => paragraph_view(inlines, ctx),
        Block::List(list) => render_list(list, ctx, nested_list),
        Block::Quote { blocks } => {
            let mut children = rui::Children::new();
            for child in blocks {
                children = children.child(render_block_at(child, ctx, nested_list));
            }
            AnyView::new(MarkdownQuote(
                MarkdownQuoteProps::builder().children(children).build(),
            ))
        }
        Block::CodeBlock { language, text } => AnyView::new(MarkdownCodeBlock(
            MarkdownCodeBlockProps::builder()
                .source(Prop::Value(text.clone()))
                .language(Prop::Value(language.clone().unwrap_or_default()))
                .build(),
        )),
        Block::Table(table) => render_table(table, ctx),
        Block::ThematicBreak => AnyView::new(MarkdownRule(MarkdownRuleProps::builder().build())),
    }
}

const SAMPLE: &str = "# Release notes\n\nA paragraph with **strong**, *emphasis*, ~~strikethrough~~, `inline code` and a [link](https://example.test/docs). It also shows a bare autolink https://example.test and an image ![Diagram](https://example.test/diagram.png).\n\n> A quote with a nested list:\n>\n> - Tight item\n> - Second item\n\n1. First ordered item\n2. Second ordered item\n   - Nested unordered item\n\n- [x] Finished task\n- [ ] Open task\n\n| Name | Status | Count |\n| :--- | :---: | ---: |\n| Build | **ready** | 3 |\n| Lint | `clean` | 12 |\n\n---\n\n```rust\nfn main() {\n    println!(\"hello\");\n}\n```\n\nRaw <b>HTML</b> stays text.\n";

/// A representative Markdown document with headings, inline spans, a quote,
/// lists, a task list, a table, a rule, a fenced code block, an autolink,
/// an image placeholder and raw HTML as text.
#[story]
pub fn default() -> impl View {
    view! {
        <div class="w-full max-w-3xl bg-background p-6 text-foreground">
            <Markdown source={SAMPLE} />
        </div>
    }
}

/// Every major block type in one document: all heading levels, paragraphs with
/// every inline style, soft and hard breaks, nested lists, a quote, a table,
/// fenced and indented code, thematic breaks and literal HTML.
#[story]
pub fn blocks() -> impl View {
    let source = "# Heading one\n\n## Heading two\n\n### Heading three\n\n#### Heading four\n\n##### Heading five\n\n###### Heading six\n\nParagraph one with **strong**, *emphasis*, ~~strikethrough~~, `inline code`, a [link](https://example.test/path \"title\") and a bare link https://bare.example.test.\nSoft break line\nHard break line  \nAfter hard break.\n\n> Quoted paragraph\n>\n> > Nested quote\n\n- unordered one\n- unordered two\n  - nested item\n    1. ordered nested one\n    2. ordered nested two\n\n3. ordered starts at three\n4. ordered four\n\n- [ ] unchecked task\n- [x] checked task\n\n```rust\nfn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n```\n\n    indented code block\n    second line\n\n| Left | Center | Right | Plain |\n| :--- | :----: | ----: | ----- |\n| a | b | c | d |\n| **x** | `y` | ~~z~~ | [link](https://example.test) |\n\n---\n\n***\n\nRaw <div>HTML</div> as text and an image ![Alt text](https://example.test/remote.png).";
    view! {
        <div class="w-full max-w-3xl bg-background p-6 text-foreground">
            <Markdown source={source} />
        </div>
    }
}

/// Link and task callbacks owned by the application: the last link target and
/// task toggle are shown without the item opening or changing anything.
#[story]
pub fn callbacks() -> impl View {
    let link = signal(String::from("none"));
    let task = signal(String::from("none"));
    let on_link = move |url: String| link.set(url);
    let on_task = move |(index, checked): (usize, bool)| {
        task.set(format!("task {index} -> {checked}"));
    };
    let source = "Try [a link](https://example.test/docs) or a [javascript target](javascript:alert(1)).\n\n- [ ] First task\n- [x] Second task\n\n![Remote image](https://example.test/remote.png)";
    view! {
        <div class="flex w-full max-w-2xl flex-col gap-4 bg-background p-6 text-foreground">
            <div class="flex gap-4 text-xs text-muted-foreground">
                <span>{move || format!("Link: {}", link.get())}</span>
                <span>{move || format!("Task: {}", task.get())}</span>
            </div>
            <Markdown source={source} on_link={on_link} on_task_toggle={on_task} />
        </div>
    }
}

/// A chunked streaming document: buttons append chunks while `streaming` is
/// true and finish the answer with `streaming=false`, showing the repaired
/// unfinished syntax in between.
#[story]
pub fn streaming() -> impl View {
    let chunks = [
        "# Streaming answer\n\n",
        "A paragraph with **bold",
        " text** and a [link](https://example.test).\n\n```rust\nfn main() {\n",
        "    let value = 1;\n",
        "}\n```\n\n- [x] Done\n- [ ] Next",
    ];
    let source = signal(String::new());
    let streaming = signal(true);
    let index = signal(0usize);
    let append = move || {
        let next = index.get();
        if let Some(chunk) = chunks.get(next) {
            source.update(|text| text.push_str(chunk));
            index.set(next + 1);
            if next + 1 == chunks.len() {
                streaming.set(false);
            }
        }
    };
    let reset = move || {
        source.set(String::new());
        streaming.set(true);
        index.set(0);
    };
    view! {
        <div class="flex w-full max-w-2xl flex-col gap-4 bg-background p-6 text-foreground">
            <div class="flex gap-2">
                <button class="rounded-md border border-border px-3 py-1 text-sm" on:click={move |_cx: &mut EventCtx<'_>| append()}>
                    {move || if index.get() < chunks.len() { "Append chunk" } else { "Finished" }}
                </button>
                <button class="rounded-md border border-border px-3 py-1 text-sm" on:click={move |_cx: &mut EventCtx<'_>| reset()}>
                    "Reset"
                </button>
            </div>
            <Markdown source={source} streaming={streaming} />
        </div>
    }
}
```
::

## Installation

:cli-command{command="add markdown"}

## Features

`cargo rui add markdown` copies the component and its registry dependencies
`code-block` and `table`, and adds the facade features `markdown`, `code`,
`code-all` and `icons` to `Cargo.toml`. The parser and owned document model
live in `rui::markdown`; the copied component renders:
headings, paragraphs, ordered/unordered and nested lists, task lists, block
quotes, tables with column alignment, thematic breaks, fenced and indented
code blocks, strong/emphasis/strikethrough/inline code, links, images,
soft/hard breaks, bare `http(s)` autolinks and raw HTML as literal text.
Nesting in both blocks and inlines is capped at depth 32 by `rui::markdown`,
so deeply nested input cannot overflow the stack.

Fenced and indented code blocks are rendered with the `CodeBlock` item, so
they keep the syntax highlighting, copy button, line numbers and off-thread
worker of that item (including its `code-*` tokens). Tables use the `Table`
item with a shared equal-column grid template and alignment classes on header
and body cells. Text is selectable through `select-text`; dragging across
rendered blocks and copying gives readable text without Markdown markers.

## Streaming

`source` is a reactive `Prop<String>`. While `streaming` is true (the default)
the component keeps one `rui::markdown::MarkdownStream` and appends only the
new prefix; a source that is not a prefix resets with `set_source`. The stream
parser keeps finished blocks and reparses only the trailing open block, hides
unfinished syntax (open emphasis markers, half links, partial fences, unclosed
task markers or table delimiters) and keeps the displayed text stable. Set
`streaming` to false when the answer is complete: `finish()` turns repair off
and the result equals a full parse of the source.

Top-level blocks are keyed by `BlockId` with a revision, so an unchanged
block keeps its node while changed content is updated in place. Top-level code
blocks keep their `CodeBlock` node and receive a reactive source and language,
so their line list updates incrementally while a fence streams. The engine has
no block-local layout or paint invalidation: a changed block marks its
ancestors and the root dirty, the frame runs the layout engine and rebuilds the
scene for the document, but unchanged blocks keep their nodes and cached text
layouts and are not reshaped. The fixture test
`registry_markdown_streaming_reshapes_only_the_changed_block` checks that only
the changed paragraph is shaped after an append.

## Links, tasks and images

The component never opens a link, fetches a URL or toggles application state.
Links have the `link` role, are tabbable and activate with a click or Enter;
`on_link` receives the target exactly as written in the source (including
`javascript:` or missing schemes), and the target is exposed as the element's
`href` attribute for inspection. Task checkboxes are controlled by the parsed
model and call `on_task_toggle` with `(index, checked)`, where `index` is the
zero-based task index in document order and `checked` is the requested new
state. The application updates its source to reflect the change. The mapping
from a task marker to its current document index is rebuilt on every parse; a
stale checkbox node whose marker is no longer in the current model is a safe
no-op and never reports another task's index.

Images never load on their own: an inline image shows its alt text (or target
if the alt is empty) as muted placeholder text and never creates an image
request. An application can optionally supply a path or inline SVG per image
target through the reactive `images` map; only those supplied sources are drawn
with the existing image view. In paragraphs and list items, supplied images
inside strong, emphasis, strikethrough or link spans are rendered as block
image segments, splitting the surrounding text into its own rich-text
paragraph; images in headings and table cells remain alt text because those
parts are single rich-text containers. `MarkdownImage` is the public image part
that implements the supplied-source-or-alt fallback behavior.

## Parts

Every public part takes a reactive `class` merged over its base style so a
project can restyle that block type or use the part directly:

- `Markdown` — root document and reactive source, streaming flag, images map
  and callbacks.
- `MarkdownHeading` — heading with role `heading` and `aria-level`.
- `MarkdownParagraph` — rich-text paragraph.
- `MarkdownList` — list container with role `list` (`data-ordered` and
  `data-tight` expose the list shape); task list items use the checkbox
  primitive with role `checkbox`.
- `MarkdownQuote` — quoted block stack.
- `MarkdownTable` — `Table` wrapper taking the column count.
- `MarkdownCodeBlock` — `CodeBlock` wrapper with reactive source and language.
- `MarkdownRule` — thematic break with role `separator`.
- `MarkdownLink` — link with `link` role, keyboard activation and `on_link`.
- `MarkdownImage` — app-supplied image source or alt fallback.

The component adds no own theme tokens; it uses the existing semantic tokens
of the init template, the table item and the code block item. The `#[story]`
entries cover a representative document (`default`), every major block type
(`blocks`), application-owned link/task callbacks (`callbacks`) and chunked
append/finish/reset streaming (`streaming`).

## Ownership

Copies the component source to `src/ui/markdown.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot markdown --story default`
- `blocks` — `cargo rui screenshot markdown --story blocks`
- `callbacks` — `cargo rui screenshot markdown --story callbacks`
- `streaming` — `cargo rui screenshot markdown --story streaming`
