macro_rules! registry_item {
    ($module:ident, $file:literal) => {
        /// Included verbatim from the registry.
        pub(super) mod $module {
            include!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../registry/items/",
                $file
            ));
        }
    };
}

registry_item!(button, "button.rs");
registry_item!(card, "card.rs");
registry_item!(input, "input.rs");
registry_item!(switch, "switch.rs");
registry_item!(tabs, "tabs.rs");
registry_item!(settings_page, "settings-page.rs");
registry_item!(dialog, "dialog.rs");
registry_item!(dropdown_menu, "dropdown-menu.rs");
registry_item!(select, "select.rs");
registry_item!(tooltip, "tooltip.rs");
registry_item!(toast, "toast.rs");
registry_item!(app_shell, "app-shell.rs");
registry_item!(badge, "badge.rs");
registry_item!(separator, "separator.rs");
registry_item!(label, "label.rs");
registry_item!(checkbox, "checkbox.rs");
registry_item!(radio_group, "radio-group.rs");
registry_item!(slider, "slider.rs");
registry_item!(textarea, "textarea.rs");
registry_item!(alert_dialog, "alert-dialog.rs");
registry_item!(popover, "popover.rs");
registry_item!(context_menu, "context-menu.rs");
registry_item!(combobox, "combobox.rs");
registry_item!(command, "command.rs");
registry_item!(scroll_area, "scroll-area.rs");
registry_item!(kbd, "kbd.rs");
registry_item!(spinner, "spinner.rs");
registry_item!(skeleton, "skeleton.rs");
registry_item!(progress, "progress.rs");
registry_item!(alert, "alert.rs");
registry_item!(avatar, "avatar.rs");
registry_item!(empty, "empty.rs");
registry_item!(icon, "icon.rs");
registry_item!(collapsible, "collapsible.rs");
registry_item!(toggle, "toggle.rs");
registry_item!(toggle_group, "toggle-group.rs");
registry_item!(field, "field.rs");
registry_item!(input_group, "input-group.rs");
registry_item!(table, "table.rs");
registry_item!(resizable, "resizable.rs");
registry_item!(sheet, "sheet.rs");
registry_item!(code_block, "code-block.rs");
registry_item!(markdown, "markdown.rs");
registry_item!(sidebar, "sidebar.rs");
registry_item!(window_controls, "window-controls.rs");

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
            {dialog::scrollable()}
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
    let show = |toast: fn() -> toast::ToastData| {
        let queue = queue.clone();
        move || queue.push(toast())
    };
    let info = show(|| {
        toast::ToastData::info("Version 2.1 is available")
            .description("Restart the app to install it.")
    });
    let success = show(|| {
        toast::ToastData::success("Changes saved")
            .description("Your workspace configuration is up to date.")
    });
    let warning = show(|| {
        toast::ToastData::warning("Storage almost full").description("1.2 GB of 50 GB left.")
    });
    let error = show(|| {
        toast::ToastData::error("Upload failed").description("Check your connection and try again.")
    });
    let action = show(|| {
        toast::ToastData::success("Thread archived")
            .cancel("Open archive", |_| {})
            .action("Undo", |_| {})
    });
    let upload = signal(None::<u64>);
    let start = queue.clone();
    let finish = queue.clone();
    view! {
        <toast::ToastProvider queue={queue.clone()}>
            <div class="flex flex-wrap items-center justify-center gap-3">
                <button::Button variant={button::Variant::Outline} on_press={info}>"Info"</button::Button>
                <button::Button variant={button::Variant::Outline} on_press={success}>"Success"</button::Button>
                <button::Button variant={button::Variant::Outline} on_press={warning}>"Warning"</button::Button>
                <button::Button variant={button::Variant::Outline} on_press={error}>"Error"</button::Button>
                <button::Button variant={button::Variant::Outline} on_press={action}>"With actions"</button::Button>
                <button::Button
                    variant={button::Variant::Outline}
                    on_press={move || {
                        let toast = toast::ToastData::loading("Uploading 3 files");
                        upload.set(Some(toast.id));
                        start.push(toast);
                    }}
                >
                    "Start upload"
                </button::Button>
                <button::Button
                    variant={button::Variant::Outline}
                    disabled={move || upload.get().is_none()}
                    on_press={move || {
                        if let Some(id) = upload.get_untracked() {
                            finish.update(id, toast::ToastData::success("3 files uploaded"));
                            upload.set(None);
                        }
                    }}
                >
                    "Finish upload"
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

pub(super) fn progress_demo() -> impl View {
    let value = signal(40.0_f64);
    view! {
        <div class="flex w-96 flex-col gap-8">
            <div class="flex flex-col gap-3">
                <div class="flex items-center justify-between text-sm">
                    <label::Label>"Uploading files"</label::Label>
                    <span class="text-muted-foreground">{move || format!("{} %", value.get())}</span>
                </div>
                <progress::Progress label="Uploading files" value={value} />
                <div class="flex gap-2">
                    <button::Button
                        size={button::Size::Sm}
                        variant={button::Variant::Outline}
                        on_press={move || value.update(|v| *v = (*v - 20.0).max(0.0))}
                    >
                        "Back"
                    </button::Button>
                    <button::Button
                        size={button::Size::Sm}
                        on_press={move || value.update(|v| *v = (*v + 20.0).min(100.0))}
                    >
                        "Advance"
                    </button::Button>
                </div>
            </div>
            <div class="flex flex-col gap-3">
                <label::Label>"Connecting"</label::Label>
                <progress::Progress label="Connecting" indeterminate=true />
            </div>
        </div>
    }
}

const FOLDER_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z\"/></svg>";

pub(super) fn empty_demo() -> impl View {
    let status = signal(String::from("No project selected."));
    view! {
        <empty::Empty class="w-full border">
            <empty::EmptyHeader>
                <empty::EmptyMedia variant={empty::Variant::Icon}>
                    <svg src={FOLDER_SVG} class="pointer-events-none size-6 shrink-0" />
                </empty::EmptyMedia>
                <empty::EmptyTitle>"No projects yet"</empty::EmptyTitle>
                <empty::EmptyDescription>
                    "You have not created any projects yet. Create your first project to get started."
                </empty::EmptyDescription>
            </empty::EmptyHeader>
            <empty::EmptyContent>
                <div class="flex gap-2">
                    <button::Button on_press={move || status.set(String::from("Project created."))}>
                        "Create project"
                    </button::Button>
                    <button::Button
                        variant={button::Variant::Outline}
                        on_press={move || status.set(String::from("Project imported."))}
                    >
                        "Import project"
                    </button::Button>
                </div>
                <span class="text-xs text-muted-foreground">{move || status.get()}</span>
            </empty::EmptyContent>
        </empty::Empty>
    }
}

/// Every control inside a field, with live validation of the email address.
pub(super) fn field_demo() -> impl View {
    use field::*;
    let email = signal(String::from("ada@example"));
    let invalid = move || !email.with(|email| email.contains('@') && email.contains('.'));
    let plan = |value: &'static str, title: &'static str, hint: &'static str| {
        view! {
            <FieldLabel>
                <Field orientation={Orientation::Horizontal}>
                    <FieldContent>
                        <FieldTitle>{title}</FieldTitle>
                        <FieldDescription>{hint}</FieldDescription>
                    </FieldContent>
                    <radio_group::RadioGroupItem value={value} />
                </Field>
            </FieldLabel>
        }
    };
    view! {
        <FieldGroup class="max-w-md">
            <FieldSet>
                <FieldLegend>"Account"</FieldLegend>
                <FieldDescription>"Used for sign-in and invoices."</FieldDescription>
                <FieldGroup>
                    <Field invalid={invalid}>
                        <FieldLabel>"Email"</FieldLabel>
                        <input::Input
                            value={email}
                            on:change={move |next: String| email.set(next)}
                        />
                        <Show when={invalid}>
                            <FieldError>"Enter a complete email address."</FieldError>
                        </Show>
                    </Field>
                    <Field>
                        <FieldLabel>"Region"</FieldLabel>
                        <select::Select value="eu">
                            <select::SelectTrigger class="w-full"><select::SelectValue /></select::SelectTrigger>
                            <select::SelectContent>
                                <select::SelectItem value="eu" label="Europe" />
                                <select::SelectItem value="us" label="North America" />
                            </select::SelectContent>
                        </select::Select>
                        <FieldDescription>"Where your data is stored."</FieldDescription>
                    </Field>
                </FieldGroup>
            </FieldSet>
            <FieldSeparator>"Plan"</FieldSeparator>
            <FieldSet compact=true>
                <FieldLegend variant={Variant::Label}>"Billing period"</FieldLegend>
                <radio_group::RadioGroup value="year">
                    {plan("month", "Monthly", "Cancel at the end of any month.")}
                    {plan("year", "Yearly", "Two months free.")}
                </radio_group::RadioGroup>
            </FieldSet>
            <FieldSeparator />
            <FieldGroup compact=true>
                <Field orientation={Orientation::Horizontal}>
                    <checkbox::Checkbox checked={checkbox::CheckState::Checked} />
                    <FieldLabel>"Send a receipt by email"</FieldLabel>
                </Field>
                <Field orientation={Orientation::Horizontal} disabled=true>
                    <checkbox::Checkbox />
                    <FieldLabel>"Send a paper invoice"</FieldLabel>
                </Field>
            </FieldGroup>
            <Field orientation={Orientation::Horizontal}>
                <FieldContent>
                    <FieldLabel>"Two-factor login"</FieldLabel>
                    <FieldDescription>"Asks for a code on every new device."</FieldDescription>
                </FieldContent>
                <switch::Switch />
            </Field>
        </FieldGroup>
    }
}

/// Responsive fields in a group of the given width, for the snapshots.
#[cfg(test)]
pub(super) fn responsive_fields(width: f32) -> impl View {
    use field::*;
    let width = Class::from_static("", &[]).merge(rui::style::Class {
        decls: vec![rui::StyleDecl::new(
            Condition::Always,
            StyleProp::Width(rui::Length::Px(width)),
        )]
        .into(),
        source: "width".into(),
        group: false,
    });
    view! {
        <div class={width}>
            <FieldGroup>
                <Field orientation={Orientation::Responsive}>
                    <FieldContent>
                        <FieldLabel>"Name"</FieldLabel>
                        <FieldDescription>"As on your passport."</FieldDescription>
                    </FieldContent>
                    <input::Input class="max-w-60" placeholder="Ada Lovelace" />
                </Field>
                <FieldSeparator />
                <Field orientation={Orientation::Responsive} invalid=true>
                    <FieldContent>
                        <FieldLabel>"Message"</FieldLabel>
                        <FieldError errors={vec![
                            String::from("At least 10 characters."),
                            String::from("No links."),
                            String::from("No links."),
                        ]} />
                    </FieldContent>
                    <textarea::Textarea class="max-w-60" />
                </Field>
            </FieldGroup>
        </div>
    }
}
