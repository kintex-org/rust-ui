//! Dialogs, the command palette and toasts.

use std::path::Path;

use rui::icons::{self, Icon};
use rui::prelude::*;
use rui::primitives::text_input::{TextInput, TextInputProps};

use super::button::{Button, ButtonProps, Variant as ButtonVariant};
use super::common::FIELD;
use super::items::alert_dialog::{
    AlertDialog, AlertDialogAction, AlertDialogActionProps, AlertDialogCancel,
    AlertDialogCancelProps, AlertDialogContent, AlertDialogContentProps, AlertDialogDescription,
    AlertDialogDescriptionProps, AlertDialogFooter, AlertDialogFooterProps, AlertDialogHeader,
    AlertDialogHeaderProps, AlertDialogOverlay, AlertDialogOverlayProps, AlertDialogProps,
    AlertDialogTitle, AlertDialogTitleProps, Variant,
};
use super::items::command::{
    CommandDialog, CommandDialogProps, CommandEmpty, CommandEmptyProps, CommandGroup,
    CommandGroupProps, CommandInput, CommandInputProps, CommandItem, CommandItemProps, CommandList,
    CommandListProps, CommandShortcut, CommandShortcutProps,
};
use super::items::dialog::{
    Dialog, DialogContent, DialogContentProps, DialogDescription, DialogDescriptionProps,
    DialogFooter, DialogFooterProps, DialogHeader, DialogHeaderProps, DialogOverlay,
    DialogOverlayProps, DialogProps, DialogTitle, DialogTitleProps,
};
use super::sidebar::folder_name;
use crate::AppState;
use crate::git::Action;

pub(crate) fn overlays(state: AppState) -> impl View {
    view! {
        <>
            {error_dialog(state.clone())}
            {confirm_dialog(state.clone())}
            {branch_dialog(state.clone())}
            {palette(state.clone())}
        </>
    }
}

fn error_dialog(state: AppState) -> impl View {
    let error = state.ui.error;
    view! {
        <Dialog
            open={move || error.with(Option::is_some)}
            on_open_change={move |open: bool| if !open { error.set(None) }}
        >
            <DialogOverlay/>
            <DialogContent class="max-w-[560px]" content={move || {
                let report = error.get_untracked().unwrap_or_else(|| crate::state::ErrorReport {
                    title: String::new(),
                    hint: String::new(),
                    detail: String::new(),
                });
                view! {
                    <div class="flex w-full min-w-0 flex-col gap-4" test_id="error-dialog">
                        <DialogHeader>
                            <DialogTitle>{report.title.clone()}</DialogTitle>
                            <DialogDescription>{report.hint.clone()}</DialogDescription>
                        </DialogHeader>
                        <div class="max-h-[240px] w-full overflow-auto rounded-md bg-muted p-3" tabindex="0" label="Output of git">
                            <span class="whitespace-pre-wrap font-mono text-xs select-text" test_id="error-detail">{report.detail.clone()}</span>
                        </div>
                        <DialogFooter>
                            <Button test_id="error-close" on_press={move |()| error.set(None)}>"Close"</Button>
                        </DialogFooter>
                    </div>
                }
            }}/>
        </Dialog>
    }
}

fn confirm_dialog(state: AppState) -> impl View {
    let confirm = state.ui.confirm;
    view! {
        <AlertDialog
            open={move || confirm.with(Option::is_some)}
            on_open_change={move |open: bool| if !open { confirm.set(None) }}
        >
            <AlertDialogOverlay/>
            <AlertDialogContent content={move || {
                let question = confirm.get_untracked();
                let title = question.as_ref().map(|q| q.title.clone()).unwrap_or_default();
                let body = question.as_ref().map(|q| q.body.clone()).unwrap_or_default();
                let label = question.as_ref().map_or("Confirm", |q| q.confirm);
                let action = question.map(|q| q.action);
                let state = state.clone();
                view! {
                    <>
                        <AlertDialogHeader>
                            <AlertDialogTitle>{title}</AlertDialogTitle>
                            <AlertDialogDescription>{body}</AlertDialogDescription>
                        </AlertDialogHeader>
                        <AlertDialogFooter>
                            <AlertDialogCancel label="Cancel">"Cancel"</AlertDialogCancel>
                            <AlertDialogAction
                                variant={Variant::Destructive}
                                label={label}
                                on_action={move |()| {
                                    if let Some(action) = action.clone() {
                                        state.perform(action);
                                    }
                                }}
                            >
                                {label}
                            </AlertDialogAction>
                        </AlertDialogFooter>
                    </>
                }
            }}/>
        </AlertDialog>
    }
}

/// Why `name` cannot be used for a branch, before git is asked.
fn branch_problem(name: &str) -> Option<&'static str> {
    if name.starts_with('-') {
        Some("A branch name cannot start with a dash.")
    } else if name.contains(char::is_whitespace) {
        Some("A branch name cannot contain spaces.")
    } else {
        None
    }
}

fn branch_dialog(state: AppState) -> impl View {
    let open = state.ui.branch_dialog;
    view! {
        <Dialog open={open} on_open_change={move |value: bool| open.set(value)}>
            <DialogOverlay/>
            <DialogContent content={move || {
                let name = signal(String::new());
                let create = {
                    let state = state.clone();
                    move || {
                        let value = name.get_untracked();
                        if value.is_empty() || branch_problem(&value).is_some() {
                            return;
                        }
                        open.set(false);
                        state.perform(Action::CreateBranch { name: value, switch: true });
                    }
                };
                let submit = create.clone();
                let from = state.ui.snapshot.get_untracked().status.head.name();
                view! {
                    <div class="flex w-full min-w-0 flex-col gap-4" test_id="branch-dialog">
                        <DialogHeader>
                            <DialogTitle>"New branch"</DialogTitle>
                            <DialogDescription>{format!("Starts at {from} and switches to it.")}</DialogDescription>
                        </DialogHeader>
                        <TextInput
                            label="Branch name"
                            placeholder="feature/short-name"
                            test_id="branch-name"
                            class={FIELD}
                            value={name}
                            on:change={move |value: String| name.set(value)}
                            on:submit={move |()| submit()}
                        />
                        <span class="text-xs text-destructive-text" role="status">
                            {move || name.with(|name| branch_problem(name).unwrap_or_default().to_string())}
                        </span>
                        <DialogFooter>
                            <Button variant={ButtonVariant::Outline} on_press={move |()| open.set(false)}>"Cancel"</Button>
                            <Button
                                test_id="create-branch"
                                disabled={move || name.with(|name| name.is_empty() || branch_problem(name).is_some())}
                                on_press={move |()| create()}
                            >
                                "Create branch"
                            </Button>
                        </DialogFooter>
                    </div>
                }
            }}/>
        </Dialog>
    }
}

/// One entry of the palette.
fn command_item(
    state: &AppState,
    id: &'static str,
    title: &'static str,
    glyph: Icon,
    keys: Option<&'static str>,
) -> impl View + use<> {
    let state = state.clone();
    let keys = keys.and_then(super::common::shortcut);
    let keys = keys.map(|keys| view! { <CommandShortcut shortcut={Some(keys)}/> });
    view! {
        <CommandItem
            value={title.to_string()}
            icon={Some(glyph)}
            on_select={move |_: String| {
                state.ui.palette.set(false);
                state.command(id);
            }}
        >
            <span>{title}</span>
            {keys}
        </CommandItem>
    }
}

fn palette_entries(state: &AppState) -> impl View + use<> {
    let snapshot = state.ui.snapshot.get_untracked();
    let branches: Vec<_> = snapshot
        .branches
        .iter()
        .filter(|branch| !branch.current)
        .map(|branch| {
            let state = state.clone();
            let name = branch.name.clone();
            let title = format!("Switch to {name}");
            view! {
                <CommandItem
                    value={title.clone()}
                    keywords={vec![String::from("branch"), String::from("checkout")]}
                    icon={Some(icons::GIT_BRANCH)}
                    on_select={move |_: String| {
                        state.ui.palette.set(false);
                        state.switch_to(&name);
                    }}
                >
                    <span class="truncate">{title}</span>
                </CommandItem>
            }
        })
        .collect();
    let current = state.ui.root.get_untracked();
    let recent: Vec<_> = state
        .recent
        .get_untracked()
        .into_iter()
        .filter(|path| Some(path) != current.as_ref())
        .map(|path| {
            let state = state.clone();
            let full = path.display().to_string();
            let title = format!("Open {}", folder_name(Path::new(&full)));
            view! {
                <CommandItem
                    value={format!("{title} {full}")}
                    icon={Some(icons::FOLDER)}
                    on_select={move |_: String| {
                        state.ui.palette.set(false);
                        state.open(path.clone());
                    }}
                >
                    <span class="truncate">{title}</span>
                </CommandItem>
            }
        })
        .collect();
    let repository = current.is_some().then(|| {
        view! {
            <>
                <CommandGroup heading="Actions">
                    {command_item(state, "commit", "Commit", icons::GIT_COMMIT_HORIZONTAL, Some("CmdOrCtrl+Enter"))}
                    {command_item(state, "stage-all", "Stage all changes", icons::PLUS, Some("CmdOrCtrl+Shift+A"))}
                    {command_item(state, "unstage-all", "Unstage all changes", icons::MINUS, Some("CmdOrCtrl+Shift+U"))}
                    {command_item(state, "discard-all", "Discard all changes…", icons::TRASH_2, None)}
                    {command_item(state, "new-branch", "New branch…", icons::GIT_BRANCH, Some("CmdOrCtrl+Shift+N"))}
                    {command_item(state, "fetch", "Fetch", icons::DOWNLOAD, Some("CmdOrCtrl+Shift+F"))}
                    {command_item(state, "pull", "Pull", icons::ARROW_DOWN_TO_LINE, Some("CmdOrCtrl+Shift+L"))}
                    {command_item(state, "push", "Push", icons::ARROW_UP_FROM_LINE, Some("CmdOrCtrl+Shift+P"))}
                    {command_item(state, "refresh", "Refresh", icons::REFRESH_CW, Some("CmdOrCtrl+R"))}
                </CommandGroup>
                <CommandGroup heading="View">
                    {command_item(state, "changes", "Show changes", icons::FILE_DIFF, Some("CmdOrCtrl+1"))}
                    {command_item(state, "history", "Show history", icons::HISTORY, Some("CmdOrCtrl+2"))}
                    {command_item(state, "search", "Search history", icons::SEARCH, Some("CmdOrCtrl+F"))}
                    {command_item(state, "sidebar", "Toggle sidebar", icons::PANEL_LEFT, Some("CmdOrCtrl+B"))}
                </CommandGroup>
                <CommandGroup heading="Branches">{branches}</CommandGroup>
            </>
        }
    });
    view! {
        <>
            {repository}
            <CommandGroup heading="Repository">
                {command_item(state, "open", "Open repository…", icons::FOLDER_OPEN, Some("CmdOrCtrl+O"))}
                {command_item(state, "theme", "Switch theme", icons::SUN, Some("CmdOrCtrl+Shift+D"))}
                {recent}
            </CommandGroup>
        </>
    }
}

fn palette(state: AppState) -> impl View {
    let open = state.ui.palette;
    let entries = state;
    view! {
        <CommandDialog
            open={open}
            title="Command palette"
            description="Run an action, switch a branch or open a repository."
            on_open_change={move |value: bool| open.set(value)}
            content={move || {
                let entries = palette_entries(&entries);
                view! {
                    <>
                        <CommandInput label="Command" placeholder="Type a command or a branch"/>
                        <CommandList label="Commands">
                            <CommandEmpty>"Nothing matches."</CommandEmpty>
                            {entries}
                        </CommandList>
                    </>
                }
            }}
        />
    }
}
