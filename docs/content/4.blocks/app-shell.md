---
title: "App Shell"
description: "App layout with collapsible sidebar navigation, header with user dropdown menu, content area, new-project dialog, toasts, and tooltips"
name: "app-shell"
module: "src/ui/app_shell.rs"
order: 2
categories: ["layout","navigation"]
dependencies: ["button","dialog","dropdown-menu","input","select","toast","tooltip"]
---

::component-preview{name="app-shell" story="default"}
```rust
// App shell — reference registry block.
//
// Copied into projects by `cargo rui add app-shell`; from then on the code
// belongs to the project. The block composes the button, dialog,
// dropdown-menu, input, select, toast, and tooltip components, which
// `registry_dependencies` copies into the same directory, and imports them
// from its sibling modules. Styled after shadcn/ui: sidebar on `bg-card`
// with visible `bg-accent` active highlight, header with sidebar toggle
// (also Cmd+B or Ctrl+B), help tooltip and user dropdown menu, content area with action toolbar and new-project
// dialog that pushes a toast on creation. All state lives in signals and all
// colors come from theme tokens.

use rui::prelude::*;
use rui::primitives::pressable::{Pressable, PressableProps};
use rui::view::NodeRef;

use super::{button, dialog, dropdown_menu, input, select, toast, tooltip};

/// Original help icon geometry; the stroke follows the text color.
const HELP_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"round\"><circle cx=\"8\" cy=\"8\" r=\"6.25\"/><path d=\"M6.4 6.4a1.6 1.6 0 1 1 2.3 1.5c-.5.25-.7.6-.7 1.1v.3\"/><path d=\"M8 11.6v.01\"/></svg>";

/// Minimal window icon with a left panel for the sidebar toggle.
const SIDEBAR_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><rect x=\"2.25\" y=\"2.25\" width=\"11.5\" height=\"11.5\" rx=\"1.5\"/><path d=\"M6.25 2.25v11.5\"/></svg>";

/// Minimal overview grid icon.
const OVERVIEW_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><rect x=\"2.25\" y=\"2.25\" width=\"4.75\" height=\"4.75\" rx=\"1\"/><rect x=\"9\" y=\"2.25\" width=\"4.75\" height=\"4.75\" rx=\"1\"/><rect x=\"2.25\" y=\"9\" width=\"4.75\" height=\"4.75\" rx=\"1\"/><rect x=\"9\" y=\"9\" width=\"4.75\" height=\"4.75\" rx=\"1\"/></svg>";

/// Minimal folder icon for projects.
const PROJECTS_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M2.25 4.25A1.25 1.25 0 0 1 3.5 3h2.6l1.4 1.5h5A1.25 1.25 0 0 1 13.75 5.75v6A1.25 1.25 0 0 1 12.5 13h-9a1.25 1.25 0 0 1-1.25-1.25v-7.5Z\"/></svg>";

/// Minimal sliders icon for settings.
const SETTINGS_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"round\"><path d=\"M2.5 4.5h11M2.5 8h11M2.5 11.5h11\"/><circle cx=\"5.5\" cy=\"4.5\" r=\"1.25\" fill=\"currentColor\"/><circle cx=\"10.5\" cy=\"8\" r=\"1.25\" fill=\"currentColor\"/><circle cx=\"7\" cy=\"11.5\" r=\"1.25\" fill=\"currentColor\"/></svg>";

const SHELL_CLASS: Class = tw!("flex min-h-96 w-full bg-background text-foreground");
const SIDEBAR_CLASS: Class = tw!(
    "flex w-60 shrink-0 flex-col gap-4 border-r border-border bg-card p-4 text-card-foreground"
);
const BRAND_ROW_CLASS: Class = tw!("flex items-center gap-2 px-1");
const BRAND_MARK_CLASS: Class = tw!(
    "flex h-6 w-6 items-center justify-center rounded-md bg-primary text-xs font-bold text-primary-foreground"
);
const BRAND_CLASS: Class = tw!("text-sm font-semibold tracking-tight");
const NAV_CLASS: Class = tw!("flex flex-col gap-1");
const NAV_ITEM_CLASS: Class = tw!("flex h-8 select-none items-center gap-2 rounded-md p-2 text-sm text-muted-foreground transition-all hover:bg-accent hover:text-accent-foreground outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 data-[active=true]:bg-accent data-[active=true]:font-medium data-[active=true]:text-accent-foreground motion-reduce:transition-none");
const MAIN_CLASS: Class = tw!("flex min-w-0 flex-1 flex-col");
const HEADER_CLASS: Class =
    tw!("flex h-14 shrink-0 items-center justify-between gap-4 border-b border-border px-6");
const HEADER_START_CLASS: Class = tw!("flex min-w-0 items-center gap-2");
const HEADER_DIVIDER_CLASS: Class = tw!("mr-2 h-4 w-px shrink-0 bg-border");
const SIDEBAR_TOGGLE_CLASS: Class = tw!("-ml-1 size-7");
const HEADER_TITLE_CLASS: Class = tw!("text-sm font-medium text-muted-foreground");
const HEADER_ACTIONS_CLASS: Class = tw!("flex items-center gap-2");
const CONTENT_CLASS: Class = tw!("flex flex-1 flex-col gap-5 p-6");
const CONTENT_HEADER_CLASS: Class = tw!("flex items-start justify-between gap-4");
const CONTENT_TITLE_GROUP_CLASS: Class = tw!("flex flex-col gap-1");
const CONTENT_TITLE_CLASS: Class = tw!("text-2xl font-semibold tracking-tight");
const CONTENT_LEAD_CLASS: Class = tw!("text-sm text-muted-foreground");
const PANEL_CLASS: Class = tw!(
    "flex flex-col gap-1.5 rounded-xl border border-border bg-card p-5 text-card-foreground shadow-xs"
);
const ICON_BUTTON_CLASS: Class = tw!("inline-flex size-9 shrink-0 select-none items-center justify-center gap-2 whitespace-nowrap rounded-md text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none text-foreground hover:bg-accent hover:text-accent-foreground dark:hover:bg-accent/50");
const FIELD_CLASS: Class = tw!("flex flex-col gap-1.5");
const FIELD_LABEL_CLASS: Class = tw!("text-sm font-medium");
const DIALOG_ACTIONS_CLASS: Class = tw!("flex flex-col-reverse gap-2 sm:flex-row sm:justify-end");

/// An app shell with sidebar, header, content, dialog, and toast.
///
/// The block owns its state: the selected workspace and navigation section,
/// the dialog open state, and the project name live in signals. The navigation
/// entries are buttons reachable by Tab and activated by Enter and Space; the
/// active entry carries `aria-current="page"` next to the `data-active`
/// highlight. "New project" opens the dialog; "Create" pushes an info toast
/// with the entered name and closes the dialog. The header button and the
/// app-wide Cmd+B (macOS) or Ctrl+B shortcut hide and show the sidebar; the
/// modal new-project dialog blocks the shortcut. `class` is reactive and
/// merges over the shell style.
#[component]
pub fn AppShell(class: Prop<Class>) -> impl View {
    let merged = {
        let user = class;
        move || SHELL_CLASS.merge(user.get())
    };
    let queue = toast::Queue::new();
    let workspace = signal(String::from("personal"));
    let section = signal(String::from("Overview"));
    let dialog_open = signal(false);
    let project_name = signal(String::new());
    let created_projects = signal(Vec::<String>::new());

    let sidebar_open = signal(true);
    let sidebar_toggle = NodeRef::new();
    let toggle_sidebar = move || sidebar_open.update(|open| *open = !*open);
    let shortcut_toggle = sidebar_toggle.clone();
    use_shortcut(
        Shortcut::parse("CmdOrCtrl+B").expect("valid shortcut"),
        move |cx| {
            // Hiding the sidebar removes a focused element inside it, so focus
            // moves to the toggle while it is still mounted.
            if let Some(node) = shortcut_toggle.id() {
                cx.focus(node);
            }
            toggle_sidebar();
            true
        },
    );

    let open_dialog = move || dialog_open.set(true);
    let content = {
        let queue = queue.clone();
        move || {
            let queue = queue.clone();
            let create = move || {
                let name = project_name.get_untracked();
                let title = if name.is_empty() {
                    String::from("Project created")
                } else {
                    created_projects.update(|items| items.push(name.clone()));
                    format!("Project \"{name}\" created")
                };
                queue.push(toast::ToastData::info(title).description("The workspace is ready."));
                project_name.set(String::new());
                dialog_open.set(false);
            };
            view! {
                <>
                    <dialog::DialogHeader>
                        <dialog::DialogTitle>"New project"</dialog::DialogTitle>
                        <dialog::DialogDescription>
                            "Give the project a name."
                        </dialog::DialogDescription>
                    </dialog::DialogHeader>
                    <div class={FIELD_CLASS}>
                        <span class={FIELD_LABEL_CLASS}>"Name"</span>
                        <input::Input
                            label="Project name"
                            placeholder="My project"
                            value={project_name}
                            on:change={move |text: String| project_name.set(text)}
                        />
                    </div>
                    <div class={DIALOG_ACTIONS_CLASS}>
                        <dialog::DialogClose as_child>
                            <button::Button variant={button::Variant::Outline}>
                                "Cancel"
                            </button::Button>
                        </dialog::DialogClose>
                        <button::Button on_press={create}>"Create"</button::Button>
                    </div>
                </>
            }
        }
    };

    view! {
        <toast::ToastProvider queue={queue.clone()}>
            <tooltip::TooltipProvider>
                <div class={merged} tabindex="-1">
                    <Show when={sidebar_open}>
                        <aside class={SIDEBAR_CLASS} tabindex="-1">
                            <div class={BRAND_ROW_CLASS}>
                                <span class={BRAND_MARK_CLASS}>"A"</span>
                                <span class={BRAND_CLASS}>"Acme Inc"</span>
                            </div>
                            <select::Select
                                placeholder="Pick a workspace"
                                value={workspace}
                                on_change={move |next: String| workspace.set(next)}
                            >
                                <select::SelectTrigger label="Workspace" class="w-full">
                                    <select::SelectValue />
                                </select::SelectTrigger>
                                <select::SelectContent>
                                    <select::SelectItem value="personal" label="Personal" />
                                    <select::SelectItem value="team" label="Team" />
                                </select::SelectContent>
                            </select::Select>
                            <nav class={NAV_CLASS}>
                                <Pressable
                                    class={NAV_ITEM_CLASS}
                                    label="Overview"
                                    as_child=true
                                    on:press={move || section.set(String::from("Overview"))}
                                >
                                    <div
                                        data-active={move || section.get() == "Overview"}
                                        aria-current={move || {
                                            (section.get() == "Overview")
                                                .then(|| String::from("page"))
                                        }}
                                    >
                                        <svg src={OVERVIEW_SVG} class="h-4 w-4 shrink-0" />
                                        <span>"Overview"</span>
                                    </div>
                                </Pressable>
                                <Pressable
                                    class={NAV_ITEM_CLASS}
                                    label="Projects"
                                    as_child=true
                                    on:press={move || section.set(String::from("Projects"))}
                                >
                                    <div
                                        data-active={move || section.get() == "Projects"}
                                        aria-current={move || {
                                            (section.get() == "Projects")
                                                .then(|| String::from("page"))
                                        }}
                                    >
                                        <svg src={PROJECTS_SVG} class="h-4 w-4 shrink-0" />
                                        <span>"Projects"</span>
                                    </div>
                                </Pressable>
                                <Pressable
                                    class={NAV_ITEM_CLASS}
                                    label="Settings"
                                    as_child=true
                                    on:press={move || section.set(String::from("Settings"))}
                                >
                                    <div
                                        data-active={move || section.get() == "Settings"}
                                        aria-current={move || {
                                            (section.get() == "Settings")
                                                .then(|| String::from("page"))
                                        }}
                                    >
                                        <svg src={SETTINGS_SVG} class="h-4 w-4 shrink-0" />
                                        <span>"Settings"</span>
                                    </div>
                                </Pressable>
                            </nav>
                        </aside>
                    </Show>
                    <div class={MAIN_CLASS}>
                        <header class={HEADER_CLASS}>
                            <div class={HEADER_START_CLASS}>
                                <Pressable
                                    class={ICON_BUTTON_CLASS.merge(SIDEBAR_TOGGLE_CLASS)}
                                    label="Toggle sidebar"
                                    as_child=true
                                    on:press={toggle_sidebar}
                                >
                                    <button
                                        node_ref={sidebar_toggle}
                                        aria-expanded={move || sidebar_open.get().to_string()}
                                    >
                                        <svg src={SIDEBAR_SVG} class="h-4 w-4" />
                                    </button>
                                </Pressable>
                                <div class={HEADER_DIVIDER_CLASS} />
                                <span class={HEADER_TITLE_CLASS}>
                                    {move || format!("Workspace: {}", workspace.get())}
                                </span>
                            </div>
                            <div class={HEADER_ACTIONS_CLASS}>
                                <tooltip::Tooltip>
                                    <tooltip::TooltipTrigger label="Help" as_child>
                                        <button class={ICON_BUTTON_CLASS}>
                                            <svg src={HELP_SVG} class="h-4 w-4" />
                                        </button>
                                    </tooltip::TooltipTrigger>
                                    <tooltip::TooltipContent content={move || view! {
                                        <span>"Docs and shortcuts"</span>
                                    }} />
                                </tooltip::Tooltip>
                                <dropdown_menu::DropdownMenu>
                                    <dropdown_menu::DropdownMenuTrigger
                                        label="User menu"
                                        as_child
                                    >
                                        <button::Button variant={button::Variant::Outline} size={button::Size::Sm}>
                                            "Ada"
                                        </button::Button>
                                    </dropdown_menu::DropdownMenuTrigger>
                                    <dropdown_menu::DropdownMenuContent
                                        align={dropdown_menu::Align::End}
                                    >
                                        <dropdown_menu::DropdownMenuLabel>
                                            "Ada Lovelace"
                                        </dropdown_menu::DropdownMenuLabel>
                                        <dropdown_menu::DropdownMenuSeparator />
                                        <dropdown_menu::DropdownMenuItem
                                            value="profile"
                                            label="Profile"
                                        >
                                            "Profile"
                                        </dropdown_menu::DropdownMenuItem>
                                        <dropdown_menu::DropdownMenuItem
                                            value="settings"
                                            label="Settings"
                                        >
                                            "Settings"
                                        </dropdown_menu::DropdownMenuItem>
                                        <dropdown_menu::DropdownMenuSeparator />
                                        <dropdown_menu::DropdownMenuItem
                                            value="logout"
                                            label="Log out"
                                        >
                                            "Log out"
                                        </dropdown_menu::DropdownMenuItem>
                                    </dropdown_menu::DropdownMenuContent>
                                </dropdown_menu::DropdownMenu>
                            </div>
                        </header>
                        <main class={CONTENT_CLASS}>
                            <div class={CONTENT_HEADER_CLASS}>
                                <div class={CONTENT_TITLE_GROUP_CLASS}>
                                    <h1 class={CONTENT_TITLE_CLASS}>{move || section.get()}</h1>
                                    <p class={CONTENT_LEAD_CLASS}>
                                        "Everything in this workspace."
                                    </p>
                                </div>
                                <button::Button on_press={open_dialog}>
                                    "New project"
                                </button::Button>
                            </div>
                            <div class={PANEL_CLASS}>
                                <span class="text-sm font-medium">"Projects"</span>
                                <span class="text-sm text-muted-foreground">
                                    {move || {
                                        let items = created_projects.get();
                                        if items.is_empty() {
                                            String::from("No projects yet. Create one to get started.")
                                        } else {
                                            format!("Created: {}", items.join(", "))
                                        }
                                    }}
                                </span>
                            </div>
                        </main>
                    </div>
                    <dialog::Dialog
                        open={dialog_open}
                        on_open_change={move |next: bool| dialog_open.set(next)}
                    >
                        <dialog::DialogOverlay />
                        <dialog::DialogContent content={content} />
                    </dialog::Dialog>
                    <toast::ToastViewport />
                </div>
            </tooltip::TooltipProvider>
        </toast::ToastProvider>
    }
}

/// The default app shell story.
#[story]
pub fn default() -> impl View {
    view! { <AppShell /> }
}
```
::

## Installation

:cli-command{command="add app-shell"}

## Included Components

- [Button](/components/button)
- [Dialog](/components/dialog)
- [Dropdown Menu](/components/dropdown-menu)
- [Input](/components/input)
- [Select](/components/select)
- [Toast](/components/toast)
- [Tooltip](/components/tooltip)

This block is copied to `src/ui/app_shell.rs`. Edit it freely in your project.
