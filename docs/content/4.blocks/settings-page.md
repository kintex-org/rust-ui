---
title: "Settings Page"
description: "Settings page with general, notification, and account tabs, form fields, switches, and save/cancel actions"
name: "settings-page"
module: "src/ui/settings_page.rs"
order: 1
categories: ["layout","form"]
dependencies: ["button","card","input","switch","tabs"]
---

::component-preview{name="settings-page" story="default"}
```rust
// Settings page — reference registry block.
//
// Copied into projects by `cargo rui add settings-page`; from then on the
// code belongs to the project. The block composes the button, card, input,
// switch, and tabs components, which `registry_dependencies` copies into the
// same directory, and imports them from its sibling modules. Styled after
// shadcn/ui with semantic theme tokens; `destructive-text` keeps error
// messages above 4.5:1 in both themes.

use rui::prelude::*;

use super::{button, card, input, switch, tabs};

const PAGE_CLASS: Class =
    tw!("mx-auto flex w-full max-w-2xl flex-col gap-6 bg-background p-6 text-foreground");
const HEADER_CLASS: Class = tw!("flex flex-col gap-1");
const TITLE_CLASS: Class = tw!("text-2xl font-semibold tracking-tight");
const LEAD_CLASS: Class = tw!("text-sm text-muted-foreground");
const DIVIDER_CLASS: Class = tw!("h-px w-full bg-border");
const STACK_CLASS: Class = tw!("flex flex-col gap-4");
const FIELD_CLASS: Class = tw!("flex flex-col gap-1.5");
const FIELD_LABEL_CLASS: Class = tw!("text-sm font-medium leading-none");
const FIELD_ERROR_CLASS: Class = tw!("text-xs font-medium text-destructive-text");
const ROW_CLASS: Class =
    tw!("flex items-center justify-between gap-4 rounded-lg border border-border p-4");
const ROW_TEXT_CLASS: Class = tw!("flex flex-col gap-0.5");
const ROW_HINT_CLASS: Class = tw!("text-xs text-muted-foreground");
const ACTIONS_CLASS: Class = tw!("flex items-center justify-end gap-2");

/// The name shown in the profile form before the first save.
const DEFAULT_NAME: &str = "Ada Lovelace";

/// The email address shown in the profile form before the first save.
const DEFAULT_EMAIL: &str = "ada@example.com";

/// Checks that an email address has a local part and a dotted domain.
fn email_is_valid(value: &str) -> bool {
    match value.split_once('@') {
        Some((local, domain)) => {
            !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
        }
        None => false,
    }
}

/// A full settings page with general, notification, and account tabs.
///
/// The block owns its state: the selected tab, the profile fields, the
/// notification switches, and the email error live in signals. `on_save`
/// fires only when the email address passes the built-in check; otherwise
/// the email field turns invalid and shows its error text. `on_cancel`
/// restores the defaults. `class` is reactive and merges over the page
/// style.
#[component]
pub fn SettingsPage(
    class: Prop<Class>,
    on_save: rui::Callback,
    on_cancel: rui::Callback,
) -> impl View {
    let merged = {
        let user = class;
        move || PAGE_CLASS.merge(user.get())
    };
    let section = signal(String::from("general"));
    let name = signal(String::from(DEFAULT_NAME));
    let email = signal(String::from(DEFAULT_EMAIL));
    let email_invalid = signal(false);
    let product_updates = signal(true);
    let security_alerts = signal(true);
    let two_factor = signal(false);

    let save = move || {
        if email_is_valid(&email.get_untracked()) {
            email_invalid.set(false);
            on_save.invoke();
        } else {
            section.set(String::from("general"));
            email_invalid.set(true);
        }
    };
    let cancel = move || {
        section.set(String::from("general"));
        name.set(String::from(DEFAULT_NAME));
        email.set(String::from(DEFAULT_EMAIL));
        email_invalid.set(false);
        on_cancel.invoke();
    };

    view! {
        <div class={merged}>
            <div class={HEADER_CLASS}>
                <h1 class={TITLE_CLASS}>"Settings"</h1>
                <p class={LEAD_CLASS}>
                    "Manage your profile, notifications and account."
                </p>
            </div>
            <div class={DIVIDER_CLASS} />
            <tabs::Tabs
                default_value="general"
                value={section}
                on:change={move |next: String| section.set(next)}
            >
                <tabs::TabsList label="Settings sections">
                    <tabs::TabsTrigger value="general">"General"</tabs::TabsTrigger>
                    <tabs::TabsTrigger value="notifications">"Notifications"</tabs::TabsTrigger>
                    <tabs::TabsTrigger value="account">"Account"</tabs::TabsTrigger>
                </tabs::TabsList>
                <tabs::TabsContent value="general">
                    <card::Card>
                        <card::CardHeader>
                            <card::CardTitle>"Profile"</card::CardTitle>
                            <card::CardDescription>
                                "The name and email address others see."
                            </card::CardDescription>
                        </card::CardHeader>
                        <card::CardContent class={STACK_CLASS}>
                            <div class={FIELD_CLASS}>
                                <span class={FIELD_LABEL_CLASS}>"Display name"</span>
                                <input::Input
                                    label="Display name"
                                    placeholder="Ada Lovelace"
                                    value={name}
                                    on:change={move |text: String| name.set(text)}
                                />
                            </div>
                            <div class={FIELD_CLASS}>
                                <span class={FIELD_LABEL_CLASS}>"Email"</span>
                                <input::Input
                                    label="Email"
                                    placeholder="email@example.com"
                                    value={email}
                                    invalid={email_invalid}
                                    on:change={move |text: String| {
                                        email.set(text);
                                        email_invalid.set(false);
                                    }}
                                />
                                <Show when={email_invalid}>
                                    <p class={FIELD_ERROR_CLASS}>
                                        "Enter a valid email address."
                                    </p>
                                </Show>
                            </div>
                        </card::CardContent>
                    </card::Card>
                </tabs::TabsContent>
                <tabs::TabsContent value="notifications">
                    <card::Card>
                        <card::CardHeader>
                            <card::CardTitle>"Notifications"</card::CardTitle>
                            <card::CardDescription>
                                "Choose which updates to receive."
                            </card::CardDescription>
                        </card::CardHeader>
                        <card::CardContent class={STACK_CLASS}>
                            <div class={ROW_CLASS}>
                                <div class={ROW_TEXT_CLASS}>
                                    <span class={FIELD_LABEL_CLASS}>"Product updates"</span>
                                    <span class={ROW_HINT_CLASS}>"New features and tips."</span>
                                </div>
                                <switch::Switch
                                    label="Product updates"
                                    checked={product_updates}
                                    on:change={move |next: bool| product_updates.set(next)}
                                />
                            </div>
                            <div class={ROW_CLASS}>
                                <div class={ROW_TEXT_CLASS}>
                                    <span class={FIELD_LABEL_CLASS}>"Security alerts"</span>
                                    <span class={ROW_HINT_CLASS}>
                                        "Sign-in alerts and new devices."
                                    </span>
                                </div>
                                <switch::Switch
                                    label="Security alerts"
                                    checked={security_alerts}
                                    on:change={move |next: bool| security_alerts.set(next)}
                                />
                            </div>
                        </card::CardContent>
                    </card::Card>
                </tabs::TabsContent>
                <tabs::TabsContent value="account">
                    <card::Card>
                        <card::CardHeader>
                            <card::CardTitle>"Account"</card::CardTitle>
                            <card::CardDescription>"Security and sessions."</card::CardDescription>
                        </card::CardHeader>
                        <card::CardContent class={STACK_CLASS}>
                            <div class={ROW_CLASS}>
                                <div class={ROW_TEXT_CLASS}>
                                    <span class={FIELD_LABEL_CLASS}>
                                        "Two-factor authentication"
                                    </span>
                                    <span class={ROW_HINT_CLASS}>
                                        "Require a code at sign-in."
                                    </span>
                                </div>
                                <switch::Switch
                                    label="Two-factor authentication"
                                    checked={two_factor}
                                    on:change={move |next: bool| two_factor.set(next)}
                                />
                            </div>
                            <p class={ROW_HINT_CLASS}>
                                {move || format!("Sign-in alerts go to {}.", email.get())}
                            </p>
                        </card::CardContent>
                    </card::Card>
                </tabs::TabsContent>
            </tabs::Tabs>
            <div class={ACTIONS_CLASS}>
                <button::Button variant={button::Variant::Outline} on_press={cancel}>"Cancel"</button::Button>
                <button::Button on_press={save}>"Save"</button::Button>
            </div>
        </div>
    }
}

/// The default settings page story.
#[story]
pub fn default() -> impl View {
    view! { <SettingsPage /> }
}
```
::

## Installation

:cli-command{command="add settings-page"}

## Included Components

- [Button](/components/button)
- [Card](/components/card)
- [Input](/components/input)
- [Switch](/components/switch)
- [Tabs](/components/tabs)

This block is copied to `src/ui/settings_page.rs`. Edit it freely in your project.
