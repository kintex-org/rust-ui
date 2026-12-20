---
title: "Table"
description: "Table with shared grid columns, header, body, footer, caption, selected rows, hover, horizontal scrolling, and truncating cells"
name: "table"
module: "src/ui/table.rs"
group: "Components"
order: 16
categories: ["display","layout"]
stories: ["default","horizontal_scroll"]
---

::component-preview{name="table" story="default"}
```rust
// Table — reference registry component.
//
// Copied into projects by `cargo rui add table`; from then on the code
// belongs to the project. Classes follow the shadcn/ui table. The engine has
// no CSS table layout, so `Table` takes an explicit `columns` grid template
// (for example `tw!("grid-cols-[minmax(12rem,1fr)_8rem_6rem]")`) shared through
// context with every `TableRow`; header and body cells therefore align while
// each row stays an independent element, which also suits a later virtual list.
// Differences from shadcn/ui:
// - There is no CSS table layout: rows are grids on the shared `columns`
//   template, so `TableRow` adds `grid` and `Table` takes a `columns` prop.
// - `TableHeader`'s `[&_tr]:border-b`, `TableBody`'s
//   `[&_tr:last-child]:border-0` and `TableFooter`'s `[&>tr]:last:border-b-0`
//   need child selectors that do not exist; rows carry `border-b` themselves,
//   the last body row keeps its bottom border unless it overrides it with
//   `class="border-b-0"`, and `TableFooter` provides a context so its rows
//   omit the bottom border. With several footer rows every footer row omits
//   it, not only the last one.
// - `has-aria-expanded:bg-muted/50` and the checkbox-cell child selectors
//   `[&:has([role=checkbox])]:pr-0` and
//   `[&>[role=checkbox]]:translate-y-[2px]` do not exist; selected rows use
//   `data-[state=selected]:` from the `selected` prop.
// - `align-middle` and `caption-bottom` utilities do not exist: header cells
//   and rows add `items-center` for vertical alignment and the table omits
//   `caption-bottom`.
// - `Table` uses `w-[max-content] min-w-full` instead of `w-full` so the
//   overflow container measures the shared tracks; cells add
//   `min-w-0 truncate` to truncate instead of widening the table (pass
//   `overflow-visible` or `whitespace-normal` in `class` to opt out).
// - `border-border` and `motion-reduce:transition-none` are explicit because
//   the engine has no default border color and reduced motion disables
//   transitions everywhere.
// - `TableRow` sets `aria-selected` only when `selected` is provided; `Table`
//   takes an optional `label` for its accessible name.
// `class` is reactive on every part.

use rui::prelude::*;

const CONTAINER_CLASS: Class = tw!("relative w-full overflow-x-auto");
const TABLE_CLASS: Class = tw!("w-[max-content] min-w-full text-sm");
const DEFAULT_COLUMNS: Class = tw!("grid-cols-1");
const HEADER_CLASS: Class = Class::EMPTY;
const BODY_CLASS: Class = Class::EMPTY;
const FOOTER_CLASS: Class = tw!("border-t border-border bg-muted/50 font-medium");
const ROW_CLASS: Class = tw!(
    "border-b border-border transition-colors hover:bg-muted/50 data-[state=selected]:bg-muted grid items-center motion-reduce:transition-none"
);
const HEAD_CLASS: Class = tw!(
    "h-10 px-2 text-left font-medium whitespace-nowrap text-foreground min-w-0 truncate flex flex-col justify-center"
);
const CELL_CLASS: Class = tw!("p-2 whitespace-nowrap min-w-0 truncate");
const FOOTER_ROW_CLASS: Class = tw!("border-b-0");
const CAPTION_CLASS: Class = tw!("mt-4 text-sm text-muted-foreground");

/// Column template provided by [`Table`] to every row.
#[derive(Clone)]
struct TableColumns(Prop<Class>);

/// Marks rows inside [`TableFooter`] so they omit their bottom border.
#[derive(Clone)]
struct TableFooterContext;

/// A table with an explicit grid column template shared by all rows.
///
/// `columns` is a grid-template class such as
/// `tw!("grid-cols-[minmax(12rem,1fr)_8rem_6rem]")`; it is applied to every
/// [`TableRow`] so header and body cells align. Without it the table has one
/// column. `label` names the table for assistive technology when it is not
/// empty, and `class` is reactive and merges over the table element (the outer
/// container scrolls horizontally).
#[component]
pub fn Table(
    #[prop(default)] label: String,
    #[prop(default)] columns: Prop<Class>,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let row_columns = {
        let columns = columns;
        Prop::closure(move || {
            let columns = columns.get();
            if columns.source().trim().is_empty() {
                DEFAULT_COLUMNS.clone()
            } else {
                columns
            }
        })
    };
    provide_context(TableColumns(row_columns));
    let merged = {
        let user = class;
        move || TABLE_CLASS.merge(user.get())
    };
    let mut table = div().role(AccessRole::Table).class(merged).child(children);
    if !label.is_empty() {
        table = table.label(label);
    }
    view! {
        <div class={CONTAINER_CLASS}>{table}</div>
    }
}

/// Container for the header rows.
///
/// `class` is reactive and merges over the header style.
#[component]
pub fn TableHeader(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || HEADER_CLASS.merge(user.get())
    };
    view! { <div class={merged}>{children}</div> }
}

/// Container for the body rows.
///
/// `class` is reactive and merges over the body style.
#[component]
pub fn TableBody(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || BODY_CLASS.merge(user.get())
    };
    view! { <div class={merged}>{children}</div> }
}

/// Container for the footer rows.
///
/// `class` is reactive and merges over the footer style.
#[component]
pub fn TableFooter(class: Prop<Class>, children: rui::Children) -> impl View {
    provide_context(TableFooterContext);
    let merged = {
        let user = class;
        move || FOOTER_CLASS.merge(user.get())
    };
    view! { <div class={merged}>{children}</div> }
}

/// Presence and value of a [`TableRow`]'s selected state.
///
/// The `selected` prop accepts a `bool`, signal, memo, or `Prop<bool>` through
/// `IntoProp`; omitting it leaves the row without selection state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowSelection(Option<bool>);

/// Marker selecting a plain boolean for [`RowSelection`].
#[doc(hidden)]
pub struct SelectionValueTag;
/// Marker selecting a signal for [`RowSelection`].
#[doc(hidden)]
pub struct SelectionSignalTag;
/// Marker selecting a memo for [`RowSelection`].
#[doc(hidden)]
pub struct SelectionMemoTag;
/// Marker selecting a stored prop for [`RowSelection`].
#[doc(hidden)]
pub struct SelectionPropTag;

impl rui::reactive::IntoProp<RowSelection, SelectionValueTag> for bool {
    fn into_prop(self) -> Prop<RowSelection> {
        Prop::Value(RowSelection(Some(self)))
    }
}

impl rui::reactive::IntoProp<RowSelection, SelectionSignalTag> for rui::reactive::Signal<bool> {
    fn into_prop(self) -> Prop<RowSelection> {
        Prop::closure(move || RowSelection(Some(self.get())))
    }
}

impl rui::reactive::IntoProp<RowSelection, SelectionMemoTag> for rui::reactive::Memo<bool> {
    fn into_prop(self) -> Prop<RowSelection> {
        Prop::closure(move || RowSelection(Some(self.get())))
    }
}

impl rui::reactive::IntoProp<RowSelection, SelectionPropTag> for Prop<bool> {
    fn into_prop(self) -> Prop<RowSelection> {
        Prop::closure(move || RowSelection(Some(self.get())))
    }
}

/// A row of the table, laid out on the shared column template.
///
/// `selected` drives the selected row state (`data-state="selected"` and
/// `aria-selected`); set it to `true` or `false` (or a reactive value) to
/// publish `aria-selected`, and omit it for rows that are not selectable.
/// `class` is reactive and merges over the row style.
#[component]
pub fn TableRow(
    #[prop(default)] selected: Prop<RowSelection>,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let columns = use_context::<TableColumns>()
        .map(|columns| columns.0)
        .unwrap_or(Prop::Value(DEFAULT_COLUMNS));
    let in_footer = use_context::<TableFooterContext>().is_some();
    let merged = {
        let user = class;
        move || {
            let base = if in_footer {
                ROW_CLASS.merge(FOOTER_ROW_CLASS)
            } else {
                ROW_CLASS
            };
            base.merge(columns.get()).merge(user.get())
        }
    };
    let state = {
        let selected = selected.clone();
        move || {
            selected
                .get()
                .0
                .filter(|selected| *selected)
                .map(|_| String::from("selected"))
        }
    };
    let aria_selected = {
        let selected = selected;
        move || {
            selected
                .get()
                .0
                .map(|selected| if selected { "true" } else { "false" }.to_string())
        }
    };
    view! {
        <div
            class={merged}
            role="row"
            data-state={state}
            aria-selected={aria_selected}
        >
            {children}
        </div>
    }
}

/// A column header cell.
///
/// `class` is reactive and merges over the header cell style; long text
/// truncates unless the class opts out.
#[component]
pub fn TableHead(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || HEAD_CLASS.merge(user.get())
    };
    view! {
        <div class={merged} role="columnheader">{children}</div>
    }
}

/// A body cell.
///
/// `class` is reactive and merges over the cell style; long text truncates
/// unless the class opts out.
#[component]
pub fn TableCell(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || CELL_CLASS.merge(user.get())
    };
    view! {
        <div class={merged} role="cell">{children}</div>
    }
}

/// A caption below or above the table.
///
/// `class` is reactive and merges over the caption style.
#[component]
pub fn TableCaption(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || CAPTION_CLASS.merge(user.get())
    };
    view! {
        <div class={merged}>{children}</div>
    }
}

/// A table story with selected row state and three aligned columns.
#[story]
pub fn default() -> impl View {
    let first = signal(true);
    let second = signal(false);
    let third = signal(false);
    view! {
        <div class="flex w-full flex-col gap-4">
            <Table
                label="Recent invoices"
                columns={tw!("grid-cols-[minmax(10rem,1fr)_7rem_7rem]")}
                class="rounded-lg border border-border"
            >
                <TableHeader>
                    <TableRow>
                        <TableHead>"Invoice"</TableHead>
                        <TableHead>"Status"</TableHead>
                        <TableHead class="text-right">"Method"</TableHead>
                    </TableRow>
                </TableHeader>
                <TableBody>
                    <TableRow selected={first}>
                        <TableCell class="font-medium">"INV001"</TableCell>
                        <TableCell>"Paid"</TableCell>
                        <TableCell class="text-right">"Credit Card"</TableCell>
                    </TableRow>
                    <TableRow selected={second}>
                        <TableCell class="font-medium">"INV002"</TableCell>
                        <TableCell>"Pending"</TableCell>
                        <TableCell class="text-right">"PayPal"</TableCell>
                    </TableRow>
                    <TableRow selected={third} class="border-b-0">
                        <TableCell class="font-medium">"INV003"</TableCell>
                        <TableCell>"Unpaid"</TableCell>
                        <TableCell class="text-right">"Bank Transfer"</TableCell>
                    </TableRow>
                </TableBody>
                <TableFooter>
                    <TableRow>
                        <TableCell class="col-span-2">"Total"</TableCell>
                        <TableCell class="text-right">"$2,500.00"</TableCell>
                    </TableRow>
                </TableFooter>
            </Table>
            <div class="flex gap-2">
                <button class="rounded-md border border-border px-3 py-1 text-sm transition-colors hover:bg-accent hover:text-accent-foreground outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50 motion-reduce:transition-none" on:click={move |_cx: &mut EventCtx<'_>| { first.set(true); second.set(false); third.set(false); }}>"Select first"</button>
                <button class="rounded-md border border-border px-3 py-1 text-sm transition-colors hover:bg-accent hover:text-accent-foreground outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50 motion-reduce:transition-none" on:click={move |_cx: &mut EventCtx<'_>| { first.set(false); second.set(true); third.set(false); }}>"Select second"</button>
            </div>
        </div>
    }
}

/// A table story with a narrow window so the grid scrolls horizontally.
#[story]
pub fn horizontal_scroll() -> impl View {
    let rows = [
        ("Alpha", "Operating system", "Active"),
        ("Beta", "Design tool", "Invited"),
    ];
    view! {
        <div class="w-64 overflow-hidden">
            <Table
                label="Workspaces"
                columns={tw!("grid-cols-[12rem_14rem_6rem]")}
                class="rounded-lg border border-border"
            >
                <TableHeader>
                    <TableRow>
                        <TableHead>"Workspace"</TableHead>
                        <TableHead>"Description"</TableHead>
                        <TableHead>"Status"</TableHead>
                    </TableRow>
                </TableHeader>
                <TableBody>
                    <For each={rows.to_vec()} key={|row: &(&'static str, &'static str, &'static str)| row.0}>
                        <TableRow>
                            <TableCell>{item.0}</TableCell>
                            <TableCell>{item.1}</TableCell>
                            <TableCell>{item.2}</TableCell>
                        </TableRow>
                    </For>
                </TableBody>
            </Table>
        </div>
    }
}
```
::

## Installation

:cli-command{command="add table"}

## Ownership

Copies the component source to `src/ui/table.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot table --story default`
- `horizontal_scroll` — `cargo rui screenshot table --story horizontal_scroll`
