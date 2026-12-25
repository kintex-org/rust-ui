//! Native shadcn-styled component gallery. Run with `cargo run -p showcase`.
mod examples;
#[allow(dead_code)] // the gallery shows a part of the copied variants
mod items;

use items::input::{Input, InputProps};
use rui::AnyView;
use rui::prelude::*;
use rui::primitives::pressable::{Pressable, PressableProps};
use rui::tree::{BuildCx, ColorScheme, NodeId};

/// Sun icon shown when dark mode is active (switches to light).
const SUN_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"round\"><circle cx=\"8\" cy=\"8\" r=\"3\"/><path d=\"M8 1.75v1.5M8 12.75v1.5M1.75 8h1.5M12.75 8h1.5M3.6 3.6l1.05 1.05M11.35 11.35l1.05 1.05M12.4 3.6l-1.05 1.05M4.65 11.35 3.6 12.4\"/></svg>";

/// Moon icon shown when light mode is active (switches to dark).
const MOON_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M13.25 9.8A5.5 5.5 0 0 1 6.2 2.75a5.5 5.5 0 1 0 7.05 7.05Z\"/></svg>";

/// Reset arrow icon for the preview toolbar.
const RESET_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M3.25 8a4.75 4.75 0 1 0 1.2-3.15\"/><path d=\"M3.25 2.75v2.75H6\"/></svg>";

fn main() -> Result<(), rui::PlatformError> {
    rui::app::App::window("rust-ui / Showcase", rui::Size::new(1160., 780.)).run(|| Gallery)
}

#[derive(Clone, Copy)]
struct Page {
    id: &'static str,
    title: &'static str,
    group: &'static str,
    hint: &'static str,
    registry_item: bool,
    full_width: bool,
    build: fn() -> AnyView,
}

macro_rules! catalog {
    ($($group:literal => [$($id:literal, $title:literal, $hint:literal, $reg:expr, $full:expr, $view:path;)+])+) => {
        const PAGES: &[Page] = &[$($(Page {
            id: $id,
            title: $title,
            group: $group,
            hint: $hint,
            registry_item: $reg,
            full_width: $full,
            build: || AnyView::new($view()),
        },)+)+];
    }
}

catalog! {
    "Components" => [
        "button", "Button", "Displays a button with shadcn variants, sizes, and reactive disabled state.", true, true, items::buttons;
        "badge", "Badge", "Displays a compact badge or status tag.", true, false, items::badge::default;
        "card", "Card", "Displays a card with header, description, content, and footer.", true, false, items::cards;
        "label", "Label", "Renders a consistent form label paired with controls.", true, false, items::labels;
        "separator", "Separator", "Visually or semantically separates content.", true, false, items::separator::default;
        "tabs", "Tabs", "Layered sections of content navigated with arrow keys or clicks.", true, false, items::tabs_demo;
        "kbd", "Kbd", "Displays keyboard keys and key combinations.", true, false, items::kbd::default;
        "spinner", "Spinner", "Rotating loading indicator announced as a status.", true, false, items::spinner::default;
        "skeleton", "Skeleton", "Pulsing placeholder in the shape of loading content.", true, false, items::skeleton::default;
        "progress", "Progress", "Progress bar with a reactive value and an indeterminate state.", true, false, items::progress_demo;
        "alert", "Alert", "Message with icon, title, and description in two variants.", true, false, items::alert::default;
        "avatar", "Avatar", "User picture with fallback, sizes, status badge, and group.", true, false, items::avatar::default;
        "empty", "Empty", "Placeholder for a view without content, with actions.", true, false, items::empty_demo;
        "icon", "Icon", "Lucide icon in the current text color with size, stroke width, and label.", true, false, items::icon::default;
        "collapsible", "Collapsible", "Section that a trigger shows and hides.", true, false, items::collapsible::default;
        "table", "Table", "Table with shared grid columns, selected rows, hover, horizontal scrolling, and truncation.", true, true, items::table::default;
        "window-controls", "Window Controls", "Minimize, maximize or restore, and close buttons for frameless windows.", true, false, items::window_controls::default;
        "code-block", "Code Block", "Syntax-highlighted code block with language label, copy button, line numbers, wrapping, and diff rows.", true, true, items::code_block::default;
        "markdown", "Markdown", "Markdown document with CommonMark blocks, inline spans, tables, task lists, callbacks, and streaming updates.", true, true, items::markdown::default;
    ]
    "Form Controls" => [
        "input", "Input", "Single-line text field with placeholder, validation error, and disabled states.", true, false, items::inputs;
        "textarea", "Textarea", "Multi-line text input supporting Enter for newlines.", true, false, items::textarea::default;
        "checkbox", "Checkbox", "Tri-state control toggled with click or Space.", true, false, items::checkboxes;
        "radio-group", "Radio Group", "Exclusive options navigated with arrow keys.", true, false, items::radio_group::default;
        "switch", "Switch", "Toggle control for binary settings in light and dark themes.", true, false, items::switches;
        "slider", "Slider", "Select a single value or range by dragging or pressing arrow keys.", true, false, items::sliders;
        "select", "Select", "Anchored listbox picker with keyboard type-ahead and selection checkmark.", true, false, items::selects;
        "combobox", "Combobox", "Searchable autocomplete input filtering a floating option list.", true, false, items::combobox::default;
        "toggle", "Toggle", "Button that stays pressed, in two variants and three sizes.", true, false, items::toggle::variants;
        "toggle-group", "Toggle Group", "Toggles that share a single or multiple selection, with arrow keys.", true, false, items::toggle_group::variants;
        "field", "Field", "Connects a control with its label, description, and error.", true, false, items::field_demo;
        "input-group", "Input Group", "Text field with text, icons, and buttons inside its frame.", true, false, items::input_group::variants;
    ]
    "Overlays" => [
        "dialog", "Dialog", "Modal window with focus trap, backdrop, Escape dismissal, and a scrolling body.", true, false, items::dialogs;
        "alert-dialog", "Alert Dialog", "Confirmation modal that focuses Cancel and requires an explicit choice.", true, false, items::alert_dialog::default;
        "popover", "Popover", "Non-modal floating panel anchored to a trigger.", true, false, items::popover::default;
        "dropdown-menu", "Dropdown Menu", "Action menu with checkbox items, radio groups, and submenus.", true, false, items::dropdown_menu::default;
        "context-menu", "Context Menu", "Right-click action menu positioned at the pointer.", true, false, items::context_menu::default;
        "tooltip", "Tooltip", "Short popup hint opened on hover or keyboard focus.", true, false, items::tooltip::default;
        "toast", "Toast", "Queued notifications with kinds, action buttons, and updates in place.", true, false, items::toasts;
        "sheet", "Sheet", "Side panel sliding from an edge with overlay, header, scrolling body, and footer.", true, false, items::sheet::default;
        "command", "Command", "Searchable command palette with groups, shortcuts, empty and loading states, and a dialog.", true, false, items::command_preview;
    ]
    "Layout" => [
        "scroll-area", "Scroll Area", "Scrollable viewport paired with a subtle draggable scrollbar thumb.", true, false, items::scroll_area::default;
        "resizable", "Resizable", "Panel groups with draggable handles, collapsible panels, and keyboard resizing.", true, true, items::resizable::default;
        "sidebar", "Sidebar", "Collapsible, resizable application sidebar with nested groups, icon mode, and floating or inset frames.", true, true, items::sidebar_preview;
        "virtual-list", "Virtual List", "Mounts only visible rows and a small overscan buffer across 10,000 items.", false, false, examples::list;
        "layout", "Flexbox and Grid", "Compare flexible rows with multi-column CSS Grid layouts.", false, true, examples::layout;
        "pressable", "Pressable", "Low-level press primitive handling pointer, Enter, and Space.", false, false, examples::press;
    ]
    "Design" => [
        "tokens", "Design System", "Semantic shadcn/ui color tokens and typography scale in light and dark.", false, true, examples::tokens;
        "motion", "Animations", "Color and transform transitions respecting reduced-motion preferences.", false, false, items::motion;
    ]
    "Blocks" => [
        "settings-page", "Settings Page", "Composed settings block with tabs, cards, inputs, switches, and validation.", true, true, items::settings_page::default;
        "app-shell", "App Shell", "Composed application shell with sidebar, workspace select, dialog, and toasts.", true, true, items::app_shell_preview;
    ]
}

fn matches(query: &str) -> Vec<Page> {
    let q = query.trim().to_lowercase();
    let pages = |wanted: &dyn Fn(&Page) -> bool| -> Vec<Page> {
        PAGES.iter().copied().filter(|p| wanted(p)).collect()
    };
    let named = pages(&|p| p.id.contains(&q) || p.title.to_lowercase().contains(&q));
    if named.is_empty() {
        // Group names share letters with many pages ("co" is in "Components"),
        // so they only count when no page has a matching name.
        pages(&|p| p.group.to_lowercase().contains(&q))
    } else {
        named
    }
}

struct Gallery;

impl View for Gallery {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let handle = cx.handle();
        let scheme = handle.color_scheme();
        let search = signal(String::new());
        let page = signal(PAGES[0]);
        let revision = signal(0usize);
        let toggle = move || {
            handle.set_color_scheme(Some(if scheme.get().is_dark() {
                ColorScheme::Light
            } else {
                ColorScheme::Dark
            }))
        };
        view! {
            <div class="flex h-full w-full bg-background text-foreground">
                <aside class="flex h-full w-60 shrink-0 flex-col border-r border-border bg-card text-card-foreground">
                    <div class="flex shrink-0 items-center justify-between px-4 pb-3 pt-4">
                        <div class="flex items-center gap-2">
                            <span class="flex h-6 w-6 items-center justify-center rounded-md bg-primary text-xs font-bold text-primary-foreground">"r"</span>
                            <span class="text-sm font-semibold tracking-tight">"rust-ui"</span>
                        </div>
                        <span class="rounded-md border border-border bg-background px-1.5 py-0.5 font-mono text-xs text-muted-foreground">"experimental"</span>
                    </div>
                    <div class="shrink-0 px-3 pb-3">
                        <Input
                            label="Search"
                            placeholder="Search components..."
                            class="h-8 text-xs"
                            value={search}
                            on:change={move |s: String| search.set(s)}
                        />
                    </div>
                    <div class="flex min-h-0 flex-1 flex-col gap-0.5 overflow-y-auto px-3 pb-4" test_id="navigation">
                        <Show when={move || matches(&search.get()).is_empty()}>
                            <span class="px-2.5 py-4 text-xs text-muted-foreground">"No matching components."</span>
                        </Show>
                        <For each={move || matches(&search.get())} key={|p: &Page| p.id}>
                            {link(*item, page, search)}
                        </For>
                    </div>
                    <div class="shrink-0 border-t border-border p-3">
                        <Pressable
                            label="Switch theme"
                            test_id="theme"
                            on:press={toggle}
                            class="flex h-9 w-full shrink-0 select-none items-center justify-center gap-2 whitespace-nowrap rounded-md px-4 py-2 text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none border border-border bg-background text-foreground shadow-xs hover:bg-accent hover:text-accent-foreground dark:border-input dark:bg-input/30 dark:hover:bg-input/50"
                        >
                            <Show when={move || scheme.get().is_dark()}>
                                <svg src={SUN_SVG} class="h-4 w-4 shrink-0" />
                            </Show>
                            <Show when={move || !scheme.get().is_dark()}>
                                <svg src={MOON_SVG} class="h-4 w-4 shrink-0" />
                            </Show>
                            <span>{move || if scheme.get().is_dark() { "Light theme" } else { "Dark theme" }}</span>
                        </Pressable>
                    </div>
                </aside>
                <div class="flex min-w-0 flex-1 flex-col bg-background">
                    <header class="flex h-14 shrink-0 items-center justify-between gap-4 border-b border-border px-6">
                        <div class="flex items-center gap-2 text-sm">
                            <span class="text-muted-foreground">"Showcase"</span>
                            <span class="text-muted-foreground">"/"</span>
                            <span class="text-muted-foreground">{move || page.get().group}</span>
                            <span class="text-muted-foreground">"/"</span>
                            <span class="font-medium text-foreground">{move || page.get().title}</span>
                        </div>
                        <div class="flex items-center gap-2">
                            <Show when={move || page.get().registry_item}>
                                <span class="rounded-md border border-border bg-muted/60 px-2.5 py-1 font-mono text-xs text-muted-foreground">
                                    {move || format!("cargo rui add {}", page.get().id)}
                                </span>
                            </Show>
                            <Pressable
                                label="Reset"
                                test_id="reset"
                                class="inline-flex h-8 shrink-0 select-none items-center justify-center gap-1.5 whitespace-nowrap rounded-md px-3 text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none border border-border bg-background text-foreground shadow-xs hover:bg-accent hover:text-accent-foreground dark:border-input dark:bg-input/30 dark:hover:bg-input/50"
                                on:press={move || revision.update(|n| *n += 1)}
                            >
                                <svg src={RESET_SVG} class="h-3.5 w-3.5 shrink-0" />
                                <span>"Reset"</span>
                            </Pressable>
                        </div>
                    </header>
                    <For each={move || vec![(page.get(), revision.get())]} key={|p: &(Page, usize)| (p.0.id, p.1)}>
                        {preview(item.0)}
                    </For>
                </div>
            </div>
        }
        .mount(cx)
    }
}

fn link(item: Page, page: Signal<Page>, search: Signal<String>) -> impl View {
    let first = move || {
        matches(&search.get())
            .iter()
            .find(|p| p.group == item.group)
            .is_some_and(|p| p.id == item.id)
    };
    let is_first_overall = move || {
        matches(&search.get())
            .first()
            .is_some_and(|p| p.id == item.id)
    };
    let heading_class = move || {
        if is_first_overall() {
            tw!("px-2.5 pb-1 pt-1 text-xs font-semibold text-muted-foreground")
        } else {
            tw!("px-2.5 pb-1 pt-4 text-xs font-semibold text-muted-foreground")
        }
    };
    let style = move || {
        if page.get().id == item.id {
            tw!(
                "flex select-none items-center rounded-md bg-accent px-2.5 py-1.5 text-sm font-medium text-accent-foreground outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50"
            )
        } else {
            tw!(
                "flex select-none items-center rounded-md px-2.5 py-1.5 text-sm text-muted-foreground transition-colors hover:bg-accent/50 hover:text-foreground outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50 motion-reduce:transition-none"
            )
        }
    };
    view! {
        <div class="flex shrink-0 flex-col">
            <Show when={first}>
                <span class={heading_class}>{item.group}</span>
            </Show>
            <Pressable
                label={item.title}
                test_id={item.id}
                class={style}
                on:press={move || page.set(item)}
            >
                {item.title}
            </Pressable>
        </div>
    }
}

fn preview(page: Page) -> impl View {
    let event = signal("Ready");
    let stage_class = if page.full_width {
        tw!(
            "flex min-h-64 w-full flex-col items-start justify-start bg-background p-6 text-foreground"
        )
    } else {
        tw!(
            "flex min-h-72 w-full flex-col items-center justify-center bg-background p-10 text-foreground"
        )
    };
    let sample = div()
        .test_id("sample")
        .class(stage_class)
        .on_capture(rui::Event::Click, move |_| event.set("Click"))
        .on_capture(rui::Event::KeyDown, move |_| event.set("Keyboard"))
        .child((page.build)());

    let module_name = page.id.replace('-', "_");
    view! {
        <div class="flex min-h-0 flex-1 flex-col overflow-auto" test_id="preview">
            <div class="mx-auto flex w-full max-w-4xl flex-col gap-6 px-8 py-8">
                <div class="flex flex-col gap-1.5">
                    <h1 class="text-3xl font-semibold tracking-tight" test_id="title">{page.title}</h1>
                    <p class="text-sm text-muted-foreground">{page.hint}</p>
                    <Show when={page.registry_item}>
                        <div class="flex items-center gap-2 pt-1">
                            <span class="rounded-md bg-secondary px-2 py-0.5 font-mono text-xs text-secondary-foreground">
                                {format!("src/ui/{module_name}.rs")}
                            </span>
                            <span class="text-xs text-muted-foreground">
                                "Copied into your project so you own and edit the code."
                            </span>
                        </div>
                    </Show>
                </div>
                <div class="flex flex-col overflow-hidden rounded-xl border border-border bg-background shadow-xs">
                    <div class="flex items-center justify-between border-b border-border bg-muted/30 px-4 py-2.5">
                        <span class="text-xs font-medium text-foreground">"Preview"</span>
                        <span class="font-mono text-xs text-muted-foreground" test_id="event">
                            {move || format!("Last event · {}", event.get())}
                        </span>
                    </div>
                    {sample}
                </div>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests;
