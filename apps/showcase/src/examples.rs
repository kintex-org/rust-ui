use rui::prelude::*;
use rui::primitives::{pressable, virtual_list::VirtualList};

pub(super) fn press() -> impl View {
    let n = signal(0usize);
    view! {
        <div class="flex items-center gap-3">
            <pressable::Pressable
                label="Press me"
                class="inline-flex h-9 shrink-0 select-none items-center justify-center gap-2 whitespace-nowrap rounded-md px-4 py-2 text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none border border-border bg-background text-foreground shadow-xs hover:bg-accent hover:text-accent-foreground dark:border-input dark:bg-input/30 dark:hover:bg-input/50"
                on:press={move || n.update(|v| *v += 1)}
            >
                "Press me"
            </pressable::Pressable>
            <span class="font-mono text-xs text-muted-foreground">
                {move || format!("Activations: {}", n.get())}
            </span>
        </div>
    }
}

pub(super) fn list() -> impl View {
    let rows = VirtualList::new(
        (1..=10_000).collect::<Vec<_>>(),
        |i: &i32| *i,
        |i, _| {
            view! {
                <div class="flex h-9 items-center justify-between border-b border-border px-4 text-sm">
                    <span>{format!("Item #{i:05}")}</span>
                    <span class="font-mono text-xs text-muted-foreground">{format!("row-{i}")}</span>
                </div>
            }
        },
    )
    .row_height(36.0)
    .label("Virtualized rows")
    .class(tw!("h-60 w-full"));

    view! {
        <div class="flex w-80 flex-col overflow-hidden rounded-xl border border-border bg-card text-card-foreground shadow-xs">
            <div class="flex items-center justify-between border-b border-border px-4 py-2.5">
                <span class="text-sm font-medium">"Virtual List"</span>
                <span class="rounded-md bg-secondary px-2 py-0.5 font-mono text-xs text-secondary-foreground">
                    "10,000 rows"
                </span>
            </div>
            {rows}
        </div>
    }
}

pub(super) fn layout() -> impl View {
    view! {
        <div class="flex w-full flex-col gap-5">
            <div class="flex flex-col gap-2">
                <span class="text-xs font-medium text-muted-foreground">"Flexbox row"</span>
                <div class="flex gap-2.5">
                    <div class="rounded-lg border border-border bg-card px-4 py-3 text-sm font-medium shadow-xs">"Fixed"</div>
                    <div class="flex-1 rounded-lg border border-border bg-card px-4 py-3 text-sm text-muted-foreground shadow-xs">"flex-1"</div>
                </div>
            </div>
            <div class="flex flex-col gap-2">
                <span class="text-xs font-medium text-muted-foreground">"Three-column grid"</span>
                <div class="grid grid-cols-3 gap-2.5">
                    <div class="rounded-lg border border-border bg-card px-4 py-3 text-sm font-medium shadow-xs">"Column 1"</div>
                    <div class="rounded-lg border border-border bg-card px-4 py-3 text-sm font-medium shadow-xs">"Column 2"</div>
                    <div class="rounded-lg border border-border bg-card px-4 py-3 text-sm font-medium shadow-xs">"Column 3"</div>
                </div>
            </div>
        </div>
    }
}

fn swatch(name: &'static str, fill: Class) -> impl View {
    view! {
        <div class="flex items-center gap-3 rounded-lg border border-border bg-card p-2.5">
            <div class={tw!("h-8 w-8 shrink-0 rounded-md border border-border").merge(fill)} />
            <span class="font-mono text-xs text-foreground">{name}</span>
        </div>
    }
}

pub(super) fn tokens() -> impl View {
    view! {
        <div class="flex w-full flex-col gap-6">
            <div class="flex flex-col gap-2.5">
                <span class="text-xs font-medium text-muted-foreground">"Semantic color tokens"</span>
                <div class="grid grid-cols-3 gap-2.5">
                    {swatch("background", tw!("bg-background"))}
                    {swatch("foreground", tw!("bg-foreground"))}
                    {swatch("card", tw!("bg-card"))}
                    {swatch("primary", tw!("bg-primary"))}
                    {swatch("secondary", tw!("bg-secondary"))}
                    {swatch("muted", tw!("bg-muted"))}
                    {swatch("accent", tw!("bg-accent"))}
                    {swatch("destructive", tw!("bg-destructive"))}
                    {swatch("border", tw!("bg-border"))}
                </div>
            </div>
            <div class="h-[1px] w-full bg-border" />
            <div class="flex flex-col gap-2">
                <span class="text-xs font-medium text-muted-foreground">"Typography scale"</span>
                <span class="text-2xl font-semibold tracking-tight">"Heading · 24px Semibold"</span>
                <span class="text-base font-medium">"Subheading · 16px Medium"</span>
                <span class="text-sm text-foreground">"Body · 14px Regular"</span>
                <span class="text-xs text-muted-foreground">"Caption · 12px Muted"</span>
                <span class="font-mono text-xs text-muted-foreground">"Monospace · cargo rui add button"</span>
            </div>
        </div>
    }
}
