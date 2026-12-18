/// The button component, included verbatim from the registry.
pub(super) mod button {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/button.rs"
    ));
}

/// The badge component, included verbatim from the registry.
pub(super) mod badge {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/badge.rs"
    ));
}

/// The card components, included verbatim from the registry.
pub(super) mod card {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/card.rs"
    ));
}

/// The label component, included verbatim from the registry.
pub(super) mod label {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/label.rs"
    ));
}

/// The separator component, included verbatim from the registry.
pub(super) mod separator {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/separator.rs"
    ));
}

/// The input component, included verbatim from the registry.
pub(super) mod input {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/input.rs"
    ));
}

/// The textarea component, included verbatim from the registry.
pub(super) mod textarea {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/textarea.rs"
    ));
}

/// The checkbox component, included verbatim from the registry.
pub(super) mod checkbox {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/checkbox.rs"
    ));
}

/// The radio group component, included verbatim from the registry.
pub(super) mod radio_group {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/radio-group.rs"
    ));
}

/// The switch component, included verbatim from the registry.
pub(super) mod switch {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/switch.rs"
    ));
}

/// The slider component, included verbatim from the registry.
pub(super) mod slider {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/slider.rs"
    ));
}

/// The tabs components, included verbatim from the registry.
pub(super) mod tabs {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/tabs.rs"
    ));
}

/// The scroll area component, included verbatim from the registry.
pub(super) mod scroll_area {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/scroll-area.rs"
    ));
}

/// The settings page block, included verbatim from the registry.
pub(super) mod settings_page {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/settings-page.rs"
    ));
}

/// The dialog component, included verbatim from the registry.
pub(super) mod dialog {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/dialog.rs"
    ));
}

/// The alert dialog component, included verbatim from the registry.
pub(super) mod alert_dialog {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/alert-dialog.rs"
    ));
}

/// The popover component, included verbatim from the registry.
pub(super) mod popover {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/popover.rs"
    ));
}

/// The dropdown menu component, included verbatim from the registry.
pub(super) mod dropdown_menu {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/dropdown-menu.rs"
    ));
}

/// The context menu component, included verbatim from the registry.
pub(super) mod context_menu {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/context-menu.rs"
    ));
}

/// The select component, included verbatim from the registry.
pub(super) mod select {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/select.rs"
    ));
}

/// The combobox component, included verbatim from the registry.
pub(super) mod combobox {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/combobox.rs"
    ));
}

/// The tooltip component, included verbatim from the registry.
pub(super) mod tooltip {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/tooltip.rs"
    ));
}

/// The toast component, included verbatim from the registry.
pub(super) mod toast {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/toast.rs"
    ));
}

/// The app shell block, included verbatim from the registry.
pub(super) mod app_shell {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/app-shell.rs"
    ));
}

use rui::prelude::*;

pub(super) fn buttons() -> impl View {
    let count = signal(0usize);
    let disabled = signal(false);
    view! {
        <div class="flex w-full flex-col gap-6">
            <div class="flex flex-col gap-2.5">
                <span class="text-xs font-medium text-muted-foreground">"Variants"</span>
                <div class="flex flex-wrap items-center gap-2.5">
                    <button::Button>"Default"</button::Button>
                    <button::Button variant={button::Variant::Secondary}>"Secondary"</button::Button>
                    <button::Button variant={button::Variant::Destructive}>"Destructive"</button::Button>
                    <button::Button variant={button::Variant::Outline}>"Outline"</button::Button>
                    <button::Button variant={button::Variant::Ghost}>"Ghost"</button::Button>
                    <button::Button variant={button::Variant::Link}>"Link"</button::Button>
                </div>
            </div>
            <separator::Separator />
            <div class="flex flex-col gap-2.5">
                <span class="text-xs font-medium text-muted-foreground">"Sizes"</span>
                <div class="flex flex-wrap items-center gap-2.5">
                    <button::Button size={button::Size::Xs} variant={button::Variant::Outline}>"Extra small"</button::Button>
                    <button::Button size={button::Size::Sm} variant={button::Variant::Outline}>"Small"</button::Button>
                    <button::Button size={button::Size::Md} variant={button::Variant::Outline}>"Default"</button::Button>
                    <button::Button size={button::Size::Lg} variant={button::Variant::Outline}>"Large"</button::Button>
                    <button::Button size={button::Size::Icon} variant={button::Variant::Outline}>"+"</button::Button>
                    <button::Button disabled=true>"Disabled"</button::Button>
                </div>
            </div>
            <separator::Separator />
            <div class="flex flex-wrap items-center justify-between gap-4 rounded-lg border border-border bg-card p-4">
                <div class="flex items-center gap-3">
                    <button::Button
                        disabled={disabled}
                        on_press={move || count.update(|n| *n += 1)}
                    >
                        "Count"
                    </button::Button>
                    <badge::Badge variant={badge::Variant::Secondary}>
                        {move || format!("Clicks {}", count.get())}
                    </badge::Badge>
                </div>
                <div class="flex items-center gap-2.5">
                    <switch::Switch
                        label="Disable"
                        checked={disabled}
                        on:change={move |v| disabled.set(v)}
                    />
                    <label::Label>"Disable button"</label::Label>
                </div>
            </div>
        </div>
    }
}

pub(super) fn cards() -> impl View {
    let project = signal(String::new());
    let framework = signal(String::from("rust-ui"));
    let status = signal(String::from("Ready to deploy."));
    view! {
        <card::Card class="w-96">
            <card::CardHeader>
                <card::CardTitle>"Create project"</card::CardTitle>
                <card::CardDescription>"Deploy your new project in one click."</card::CardDescription>
            </card::CardHeader>
            <card::CardContent class="flex flex-col gap-4">
                <div class="flex flex-col gap-1.5">
                    <label::Label>"Name"</label::Label>
                    <input::Input
                        label="Project name"
                        placeholder="Name of your project"
                        value={project}
                        on:change={move |s: String| project.set(s)}
                    />
                </div>
                <div class="flex flex-col gap-1.5">
                    <label::Label>"Framework"</label::Label>
                    <select::Select
                        placeholder="Select framework"
                        value={framework}
                        on_change={move |s: String| framework.set(s)}
                    >
                        <select::SelectTrigger label="Framework" class="w-full">
                            <select::SelectValue />
                        </select::SelectTrigger>
                        <select::SelectContent>
                            <select::SelectItem value="rust-ui" label="rust-ui" />
                            <select::SelectItem value="tauri" label="Tauri" />
                            <select::SelectItem value="egui" label="egui" />
                        </select::SelectContent>
                    </select::Select>
                </div>
                <span class="text-xs text-muted-foreground">{move || status.get()}</span>
            </card::CardContent>
            <card::CardFooter class="justify-between">
                <button::Button
                    variant={button::Variant::Outline}
                    on_press={move || {
                        project.set(String::new());
                        status.set(String::from("Form cleared."));
                    }}
                >
                    "Cancel"
                </button::Button>
                <button::Button
                    on_press={move || {
                        let name = project.get_untracked();
                        if name.trim().is_empty() {
                            status.set(String::from("Enter a project name first."));
                        } else {
                            status.set(format!("Created \"{name}\" ({}).", framework.get_untracked()));
                        }
                    }}
                >
                    "Deploy"
                </button::Button>
            </card::CardFooter>
        </card::Card>
    }
}

pub(super) fn inputs() -> impl View {
    let email = signal(String::new());
    view! {
        <div class="flex w-80 flex-col gap-5">
            <div class="flex flex-col gap-1.5">
                <label::Label>"Email"</label::Label>
                <input::Input
                    label="Email"
                    placeholder="email@example.com"
                    value={email}
                    on:change={move |s: String| email.set(s)}
                />
                <span class="text-xs text-muted-foreground">"We will never share your email."</span>
            </div>
            <div class="flex flex-col gap-1.5">
                <label::Label>"Validation error"</label::Label>
                <input::Input label="Error" invalid=true value="not-an-email" />
                <span class="text-xs font-medium text-destructive-text">
                    "Enter a valid email address."
                </span>
            </div>
            <div class="flex flex-col gap-1.5">
                <label::Label disabled=true>"Disabled"</label::Label>
                <input::Input label="Locked" disabled=true value="Read-only value" />
            </div>
        </div>
    }
}

pub(super) fn checkboxes() -> impl View {
    let terms = signal(checkbox::CheckState::Checked);
    let select_all = signal(checkbox::CheckState::Indeterminate);
    view! {
        <div class="flex w-96 flex-col gap-4">
            <div class="flex items-start gap-3">
                <checkbox::Checkbox
                    label="Accept terms and conditions"
                    checked={terms}
                    on:change={move |v| terms.set(v)}
                />
                <div class="flex flex-col gap-1">
                    <label::Label>"Accept terms and conditions"</label::Label>
                    <span class="text-xs text-muted-foreground">
                        "You agree to our terms of service and privacy policy."
                    </span>
                </div>
            </div>
            <div class="flex items-center gap-3">
                <checkbox::Checkbox
                    label="Select all items"
                    checked={select_all}
                    on:change={move |v| select_all.set(v)}
                />
                <label::Label>"Indeterminate state (click to check)"</label::Label>
            </div>
            <div class="flex items-center gap-3">
                <checkbox::Checkbox
                    label="Disabled option"
                    checked={checkbox::CheckState::Unchecked}
                    disabled=true
                />
                <label::Label disabled=true>"Disabled option"</label::Label>
            </div>
        </div>
    }
}

pub(super) fn switches() -> impl View {
    let airplane = signal(true);
    let marketing = signal(false);
    view! {
        <div class="flex w-96 flex-col gap-3">
            <div class="flex items-center justify-between gap-4 rounded-lg border border-border bg-card p-4">
                <div class="flex flex-col gap-0.5">
                    <label::Label>"Airplane mode"</label::Label>
                    <span class="text-xs text-muted-foreground">"Disable wireless connections."</span>
                </div>
                <switch::Switch
                    label="Airplane mode"
                    checked={airplane}
                    on:change={move |v| airplane.set(v)}
                />
            </div>
            <div class="flex items-center justify-between gap-4 rounded-lg border border-border bg-card p-4">
                <div class="flex flex-col gap-0.5">
                    <label::Label>"Product updates"</label::Label>
                    <span class="text-xs text-muted-foreground">"Receive release notes by email."</span>
                </div>
                <switch::Switch
                    label="Product updates"
                    checked={marketing}
                    on:change={move |v| marketing.set(v)}
                />
            </div>
            <div class="flex items-center justify-between gap-4 rounded-lg border border-border bg-card p-4">
                <div class="flex flex-col gap-0.5">
                    <label::Label disabled=true>"Locked"</label::Label>
                    <span class="text-xs text-muted-foreground">"Managed by workspace policy."</span>
                </div>
                <switch::Switch label="Locked" disabled=true />
            </div>
        </div>
    }
}

pub(super) fn sliders() -> impl View {
    let volume = signal(slider::SliderValue::Single(40.0));
    let range = signal(slider::SliderValue::Range(25.0, 75.0));
    view! {
        <div class="flex w-80 flex-col gap-6">
            <div class="flex flex-col gap-2.5">
                <div class="flex items-center justify-between text-sm">
                    <label::Label>"Volume"</label::Label>
                    <span class="font-mono text-xs text-muted-foreground">
                        {move || format!("{} %", volume.get().thumb(0))}
                    </span>
                </div>
                <slider::Slider
                    label="Volume"
                    value={volume}
                    on:change={move |v| volume.set(v)}
                />
            </div>
            <separator::Separator />
            <div class="flex flex-col gap-2.5">
                <div class="flex items-center justify-between text-sm">
                    <label::Label>"Price range"</label::Label>
                    <span class="font-mono text-xs text-muted-foreground">
                        {move || format!("${} - ${}", range.get().thumb(0), range.get().thumb(1))}
                    </span>
                </div>
                <slider::Slider
                    label="Price range"
                    value={range}
                    on:change={move |v| range.set(v)}
                />
            </div>
        </div>
    }
}

pub(super) fn labels() -> impl View {
    let accepted = signal(checkbox::CheckState::Checked);
    let disabled = signal(false);
    let email = signal(String::new());
    view! {
        <div class="flex w-80 flex-col gap-5">
            <div class="flex items-center gap-2.5">
                <checkbox::Checkbox
                    label="Accept terms and conditions"
                    checked={accepted}
                    on:change={move |v| accepted.set(v)}
                />
                <label::Label>"Accept terms and conditions"</label::Label>
            </div>
            <separator::Separator />
            <div class="flex flex-col gap-1.5">
                <label::Label disabled={disabled}>"Email address"</label::Label>
                <input::Input
                    label="Email address"
                    placeholder="name@example.com"
                    disabled={disabled}
                    value={email}
                    on:change={move |s: String| email.set(s)}
                />
                <span class="text-xs text-muted-foreground">"Used for account notifications."</span>
            </div>
            <div class="flex items-center justify-between rounded-lg border border-border bg-card px-3.5 py-2.5">
                <label::Label>"Disable field"</label::Label>
                <switch::Switch
                    label="Disable field"
                    checked={disabled}
                    on:change={move |v| disabled.set(v)}
                />
            </div>
        </div>
    }
}

pub(super) fn tabs_demo() -> impl View {
    let name = signal(String::from("Ada Lovelace"));
    let username = signal(String::from("@ada"));
    let current_pw = signal(String::new());
    let new_pw = signal(String::new());
    let status = signal(String::new());
    view! {
        <div class="flex w-96 flex-col gap-3">
            <tabs::Tabs default_value="account">
                <tabs::TabsList label="Account settings">
                    <tabs::TabsTrigger value="account">"Account"</tabs::TabsTrigger>
                    <tabs::TabsTrigger value="password">"Password"</tabs::TabsTrigger>
                </tabs::TabsList>
                <tabs::TabsContent value="account">
                    <card::Card>
                        <card::CardHeader>
                            <card::CardTitle>"Account"</card::CardTitle>
                            <card::CardDescription>
                                "Make changes to your account here. Click save when done."
                            </card::CardDescription>
                        </card::CardHeader>
                        <card::CardContent class="flex flex-col gap-3">
                            <div class="flex flex-col gap-1.5">
                                <label::Label>"Name"</label::Label>
                                <input::Input
                                    label="Name"
                                    value={name}
                                    on:change={move |s: String| name.set(s)}
                                />
                            </div>
                            <div class="flex flex-col gap-1.5">
                                <label::Label>"Username"</label::Label>
                                <input::Input
                                    label="Username"
                                    value={username}
                                    on:change={move |s: String| username.set(s)}
                                />
                            </div>
                        </card::CardContent>
                        <card::CardFooter class="justify-between">
                            <span class="text-xs text-muted-foreground">{move || status.get()}</span>
                            <button::Button
                                on_press={move || status.set(String::from("Account saved."))}
                            >
                                "Save changes"
                            </button::Button>
                        </card::CardFooter>
                    </card::Card>
                </tabs::TabsContent>
                <tabs::TabsContent value="password">
                    <card::Card>
                        <card::CardHeader>
                            <card::CardTitle>"Password"</card::CardTitle>
                            <card::CardDescription>
                                "Change your password here. Saving updates your session."
                            </card::CardDescription>
                        </card::CardHeader>
                        <card::CardContent class="flex flex-col gap-3">
                            <div class="flex flex-col gap-1.5">
                                <label::Label>"Current password"</label::Label>
                                <input::Input
                                    label="Current password"
                                    placeholder="Current password"
                                    value={current_pw}
                                    on:change={move |s: String| current_pw.set(s)}
                                />
                            </div>
                            <div class="flex flex-col gap-1.5">
                                <label::Label>"New password"</label::Label>
                                <input::Input
                                    label="New password"
                                    placeholder="New password"
                                    value={new_pw}
                                    on:change={move |s: String| new_pw.set(s)}
                                />
                            </div>
                        </card::CardContent>
                        <card::CardFooter class="justify-between">
                            <span class="text-xs text-muted-foreground">{move || status.get()}</span>
                            <button::Button
                                on_press={move || status.set(String::from("Password updated."))}
                            >
                                "Save password"
                            </button::Button>
                        </card::CardFooter>
                    </card::Card>
                </tabs::TabsContent>
            </tabs::Tabs>
        </div>
    }
}

pub(super) fn dialogs() -> impl View {
    let open = signal(false);
    let name = signal(String::from("Ada Lovelace"));
    let username = signal(String::from("@ada"));
    let saved = signal(String::from("Ada Lovelace (@ada)"));
    view! {
        <div class="flex flex-col items-center gap-3">
            <dialog::Dialog open={open} on_open_change={move |next: bool| open.set(next)}>
                <dialog::DialogTrigger label="Edit profile">"Edit profile"</dialog::DialogTrigger>
                <dialog::DialogOverlay />
                <dialog::DialogContent class="sm:max-w-[425px]" content={move || view! {
                    <>
                        <dialog::DialogHeader>
                            <dialog::DialogTitle>"Edit profile"</dialog::DialogTitle>
                            <dialog::DialogDescription>
                                "Make changes to your profile here. Click save when you are done."
                            </dialog::DialogDescription>
                        </dialog::DialogHeader>
                        <div class="flex flex-col gap-3 py-1">
                            <div class="flex flex-col gap-1.5">
                                <label::Label>"Name"</label::Label>
                                <input::Input
                                    label="Name"
                                    value={name}
                                    on:change={move |s: String| name.set(s)}
                                />
                            </div>
                            <div class="flex flex-col gap-1.5">
                                <label::Label>"Username"</label::Label>
                                <input::Input
                                    label="Username"
                                    value={username}
                                    on:change={move |s: String| username.set(s)}
                                />
                            </div>
                        </div>
                        <dialog::DialogFooter>
                            <dialog::DialogClose label="Cancel">"Cancel"</dialog::DialogClose>
                            <button::Button
                                on_press={move || {
                                    saved.set(format!(
                                        "{} ({})",
                                        name.get_untracked(),
                                        username.get_untracked()
                                    ));
                                    open.set(false);
                                }}
                            >
                                "Save changes"
                            </button::Button>
                        </dialog::DialogFooter>
                    </>
                }} />
            </dialog::Dialog>
            <span class="text-xs text-muted-foreground">
                {move || format!("Profile: {}", saved.get())}
            </span>
        </div>
    }
}

pub(super) fn app_shell_preview() -> impl View {
    view! {
        <div class="w-full overflow-hidden rounded-xl border border-border shadow-sm">
            {app_shell::default()}
        </div>
    }
}

pub(super) fn selects() -> impl View {
    view! {
        <div class="flex w-60 flex-col gap-5">
            <div class="flex flex-col gap-1.5">
                <label::Label>"Workspace"</label::Label>
                {select::default()}
            </div>
            <div class="flex flex-col gap-1.5">
                <label::Label>"Unselected placeholder"</label::Label>
                {select::placeholder()}
            </div>
        </div>
    }
}

pub(super) fn toasts() -> impl View {
    let queue = toast::Queue::new();
    let info_queue = queue.clone();
    let error_queue = queue.clone();
    view! {
        <toast::ToastProvider queue={queue.clone()}>
            <div class="flex flex-wrap items-center gap-3">
                <button::Button
                    variant={button::Variant::Outline}
                    on_press={move || {
                        info_queue.push(
                            toast::ToastData::info("Changes saved")
                                .description("Your workspace configuration is up to date."),
                        );
                    }}
                >
                    "Show toast"
                </button::Button>
                <button::Button
                    variant={button::Variant::Destructive}
                    on_press={move || {
                        error_queue.push(
                            toast::ToastData::error("Upload failed")
                                .description("Check your connection and try again."),
                        );
                    }}
                >
                    "Show error"
                </button::Button>
            </div>
            <toast::ToastViewport />
        </toast::ToastProvider>
    }
}

pub(super) fn motion() -> impl View {
    view! {
        <div class="flex w-96 flex-col gap-5">
            <div
                test_id="color-transition"
                class="group flex cursor-pointer items-center justify-between rounded-lg border border-border bg-card p-5 transition-colors duration-300 hover:border-primary hover:bg-primary hover:text-primary-foreground motion-reduce:transition-none"
            >
                <div class="flex flex-col gap-1">
                    <span class="text-sm font-medium">"Color transition"</span>
                    <span class="text-xs opacity-80">"Hover to preview 300 ms easing"</span>
                </div>
                <badge::Badge
                    variant={badge::Variant::Outline}
                    class="duration-300 group-hover:border-primary-foreground/30 group-hover:text-primary-foreground"
                >
                    "300 ms"
                </badge::Badge>
            </div>
            {switches()}
        </div>
    }
}
