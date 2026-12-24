//! Compiles the reference registry components from `registry/items/` against
//! the real macros, and exercises the prop kinds registry code relies on:
//! `#[prop(default)]` for plain value props, static props, and reactive
//! `Prop<T>` props.
//!
//! The components are included verbatim from the registry, so this crate
//! fails to build when a registry component stops compiling — the same
//! proof a copied component gives in a user project.

// Copied components offer more variants and parts than one crate uses.
#![allow(dead_code)]

macro_rules! registry_item {
    ($module:ident, $file:literal) => {
        /// Included verbatim from the registry.
        mod $module {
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

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::time::Duration;

    use rui::core::events::{
        InputEvent, Key, KeyEvent, KeyState, MouseButton, MouseButtons, NamedKey, PointerEvent,
        PointerKind, PointerPhase,
    };
    use rui::core::geom::{Point, Rect};
    use rui::prelude::*;
    use rui::style::Rgba;
    use rui::test::{HeadlessApp, Query};
    use rui::tree::NodeId;
    use rui::tree::UiTree;
    use rui::{AccessRole, Callback};

    use super::{
        alert, alert_dialog, app_shell, avatar, badge, button, card, checkbox, code_block,
        collapsible, combobox, command, context_menu, dialog, dropdown_menu, empty, field, icon,
        input, input_group, kbd, label, markdown, popover, progress, radio_group, resizable,
        scroll_area, select, separator, settings_page, sheet, sidebar, skeleton, slider, spinner,
        switch, table, tabs, textarea, toast, toggle, toggle_group, tooltip, window_controls,
    };

    fn headless_app(root: impl View) -> Option<HeadlessApp> {
        match HeadlessApp::new(rui::Size::new(640.0, 480.0), 1.0, root) {
            Ok(app) => Some(app),
            Err(error) => {
                if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some()
                {
                    panic!("registry fixture headless test requires a wgpu adapter: {error}");
                }
                eprintln!("skipping headless test: {error}");
                None
            }
        }
    }

    fn command_modifiers() -> rui::events::Modifiers {
        rui::events::Modifiers {
            meta: cfg!(target_os = "macos"),
            control: !cfg!(target_os = "macos"),
            ..Default::default()
        }
    }

    fn alt_modifiers() -> rui::events::Modifiers {
        rui::events::Modifiers {
            alt: true,
            ..Default::default()
        }
    }

    fn theme() -> rui::style::Theme {
        rui::style::Theme::from_toml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/theme.toml"
        )))
        .expect("fixture theme")
    }

    fn token_rgba(name: &str, dark: bool) -> [u8; 4] {
        theme()
            .get_color(name)
            .unwrap_or_else(|| panic!("missing theme token {name}"))
            .resolve(dark)
            .to_u8()
    }

    fn token_color(name: &str, dark: bool) -> Rgba {
        let [r, g, b, a] = token_rgba(name, dark);
        Rgba::from_u8(r, g, b, a)
    }

    fn over(top: Rgba, bottom: Rgba) -> Rgba {
        let a = top.a.clamp(0.0, 1.0);
        Rgba::new(
            top.r * a + bottom.r * (1.0 - a),
            top.g * a + bottom.g * (1.0 - a),
            top.b * a + bottom.b * (1.0 - a),
            1.0,
        )
    }

    fn check(label: &str, fg: Rgba, bg: Rgba, page: Rgba, failures: &mut Vec<String>) {
        let base = over(bg, page);
        let ratio = fg.contrast_ratio(&base);
        let rendered = over(fg, base);
        let text = rendered.to_u8();
        let background = base.to_u8();
        eprintln!(
            "{label}: #{:02x}{:02x}{:02x} on #{:02x}{:02x}{:02x} = {ratio:.2}:1",
            text[0], text[1], text[2], background[0], background[1], background[2]
        );
        if ratio < 4.5 {
            failures.push(format!("{label}: {ratio:.2}:1"));
        }
    }

    fn node_with_class(app: &HeadlessApp, needle: &str) -> NodeId {
        app.tree()
            .nodes()
            .find(|node| {
                node.classes()
                    .iter()
                    .any(|class| class.source().contains(needle))
            })
            .unwrap_or_else(|| panic!("no node with class {needle}"))
            .id()
    }

    fn attr(app: &HeadlessApp, node: NodeId, name: &str) -> Option<String> {
        app.tree().node(node).and_then(|node| {
            node.attributes()
                .into_iter()
                .find(|(key, _)| key.as_ref() == name)
                .map(|(_, value)| value.to_string())
        })
    }

    /// Bounds of the first node that carries the attribute.
    fn bounds_with_attr(app: &HeadlessApp, name: &str) -> Rect {
        app.tree()
            .nodes()
            .find(|node| attr(app, node.id(), name).is_some())
            .unwrap_or_else(|| panic!("no node with {name}"))
            .bounds()
    }

    fn focused(app: &mut HeadlessApp) -> Option<rui::test::Element> {
        app.query(&Query::new())
            .expect("query all")
            .into_iter()
            .find(|element| element.focused)
    }

    fn app_class_sources(app: &HeadlessApp) -> Vec<String> {
        app.tree()
            .nodes()
            .flat_map(|node| node.classes())
            .map(|class| class.source().to_string())
            .collect()
    }

    fn class_sources(tree: &UiTree) -> Vec<String> {
        let mut sources = Vec::new();
        for node in tree.nodes() {
            for class in node.classes() {
                sources.push(class.source().to_string());
            }
        }
        sources
    }

    #[test]
    fn registry_button_mounts_with_defaults_and_props() {
        // Defaults only: variant/size fall back to their #[prop(default)].
        let mut tree = UiTree::new();
        let root = tree.mount_view(rui::view! {
            <button::Button>"Ok"</button::Button>
        });
        assert!(tree.node(root).is_some());
        let sources = class_sources(&tree);
        assert!(
            sources.iter().any(|source| source.contains("bg-primary")),
            "{sources:?}"
        );

        // All props set: static class prop, callback, children.
        let pressed = std::rc::Rc::new(std::cell::Cell::new(false));
        let flag = pressed.clone();
        let on_press = Callback::new(move |()| flag.set(true));
        let mut tree = UiTree::new();
        let root = tree.mount_view(rui::view! {
            <button::Button
                variant=button::Variant::Outline
                size=button::Size::Lg
                class="mt-4"
                on_press=on_press
            >
                {rui::text("Click")}
            </button::Button>
        });
        assert!(tree.node(root).is_some());
        let sources = class_sources(&tree);
        assert!(
            sources.iter().any(|source| source.contains("border")),
            "{sources:?}"
        );
        assert!(
            sources.iter().any(|source| source.contains("h-10")),
            "{sources:?}"
        );
        assert!(
            sources.iter().any(|source| source.contains("mt-4")),
            "{sources:?}"
        );

        // The remaining generated variants compile and mount, too.
        let mut tree = UiTree::new();
        let root = tree.mount_view(rui::view! {
            <button::Button variant=button::Variant::Ghost size=button::Size::Md />
        });
        assert!(tree.node(root).is_some());
        let sources = class_sources(&tree);
        assert!(
            sources
                .iter()
                .any(|source| source.contains("hover:bg-accent")),
            "{sources:?}"
        );
        assert!(
            sources.iter().any(|source| source.contains("h-9")),
            "{sources:?}"
        );
    }

    #[test]
    fn registry_card_mounts_with_slots() {
        let mut tree = UiTree::new();
        let root = tree.mount_view(rui::view! {
            <card::Card class="w-64">
                <card::CardHeader>"Title"</card::CardHeader>
                <card::CardContent>"Body"</card::CardContent>
                <card::CardFooter>"Foot"</card::CardFooter>
            </card::Card>
        });
        assert!(tree.node(root).is_some());
        let sources = class_sources(&tree);
        assert!(
            sources.iter().any(|source| source.contains("bg-card")),
            "{sources:?}"
        );
        assert!(
            sources.iter().any(|source| source.contains("w-64")),
            "{sources:?}"
        );
    }

    /// A plain prop is static: it takes a plain value, not a signal.
    #[component]
    fn StaticLabel(label: String) -> impl View {
        rui::view! { <span>{label}</span> }
    }

    /// A `Prop<T>` prop is reactive: it accepts a signal.
    #[component]
    fn ReactiveLabel(label: Prop<String>) -> impl View {
        rui::view! { <span>{label.get()}</span> }
    }

    #[test]
    fn plain_props_are_static_and_prop_props_are_reactive() {
        let mut tree = UiTree::new();
        tree.mount_view(rui::view! { <StaticLabel label="static" /> });
        let texts: Vec<String> = tree
            .nodes()
            .filter_map(|node| match node.kind() {
                rui::tree::NodeKind::Text { content } => Some(content.get()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec!["static"]);

        let label = signal(String::from("one"));
        let mut tree = UiTree::new();
        tree.mount_view(rui::view! { <ReactiveLabel label=label /> });
        label.set(String::from("two"));
        let mut tree = UiTree::new();
        tree.mount_view(rui::view! { <ReactiveLabel label=label /> });
        let texts: Vec<String> = tree
            .nodes()
            .filter_map(|node| match node.kind() {
                rui::tree::NodeKind::Text { content } => Some(content.get()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec!["two"]);
    }

    #[test]
    fn component_children_prop_defaults_to_empty() {
        #[component]
        fn Empty(children: rui::Children) -> impl View {
            rui::view! { <div>{children}</div> }
        }
        let mut tree = UiTree::new();
        let root = tree.mount_view(rui::view! { <Empty /> });
        assert!(tree.node(root).is_some());
    }

    #[test]
    fn registry_button_click_keyboard_and_disabled() {
        let presses = Rc::new(Cell::new(0_u32));
        let target = presses.clone();
        let on_press = Callback::new(move |()| target.set(target.get() + 1));
        let Some(mut app) = headless_app(view! {
            <div class="p-4">
                <button::Button on_press=on_press>"Save"</button::Button>
            </div>
        }) else {
            return;
        };
        let button = app
            .query_one(&Query::by_role(AccessRole::Button).name("Save"))
            .expect("button role and name");
        assert_eq!(button.name.as_deref(), Some("Save"));
        app.click(Query::by_role(AccessRole::Button).name("Save"))
            .expect("click");
        assert_eq!(presses.get(), 1);
        assert_eq!(
            focused(&mut app).and_then(|element| element.name),
            Some(String::from("Save"))
        );
        app.key("Enter").expect("enter");
        assert_eq!(presses.get(), 2);
        app.key("Space").expect("space");
        assert_eq!(presses.get(), 3);

        // A static disabled button blocks pointer and keyboard activation.
        let presses = Rc::new(Cell::new(0_u32));
        let target = presses.clone();
        let on_press = Callback::new(move |()| target.set(target.get() + 1));
        let Some(mut app) = headless_app(view! {
            <div class="p-4">
                <button::Button disabled={true} on_press=on_press>"Blocked"</button::Button>
            </div>
        }) else {
            return;
        };
        let disabled = app
            .query_one(&Query::by_role(AccessRole::Button).name("Blocked"))
            .expect("disabled button");
        assert!(disabled.disabled);
        app.click(Query::by_role(AccessRole::Button).name("Blocked"))
            .expect("click");
        app.key("Enter").expect("enter");
        app.key("Space").expect("space");
        assert_eq!(presses.get(), 0);

        // The disabled prop is reactive.
        let presses = Rc::new(Cell::new(0_u32));
        let target = presses.clone();
        let on_press = Callback::new(move |()| target.set(target.get() + 1));
        let disabled = signal(false);
        let Some(mut app) = headless_app(view! {
            <div class="p-4">
                <button::Button disabled={disabled} on_press=on_press>"Toggle"</button::Button>
            </div>
        }) else {
            return;
        };
        app.click(Query::by_role(AccessRole::Button).name("Toggle"))
            .expect("click");
        assert_eq!(presses.get(), 1);
        disabled.set(true);
        app.advance_time(Duration::ZERO).expect("frame");
        let element = app
            .query_one(&Query::by_role(AccessRole::Button).name("Toggle"))
            .expect("button");
        assert!(element.disabled);
        app.click(Query::by_role(AccessRole::Button).name("Toggle"))
            .expect("click");
        app.key("Enter").expect("enter");
        app.key("Space").expect("space");
        assert_eq!(presses.get(), 1, "disabled blocks after the signal flips");
    }

    #[test]
    fn registry_input_types_into_bound_value_and_reports_invalid() {
        let value = signal(String::new());
        let write = value;
        let invalid = signal(false);
        let Some(mut app) = headless_app(view! {
            <div class="w-64 p-4">
                <input::Input
                    label="Email"
                    placeholder="you@example.com"
                    value={value}
                    invalid={invalid}
                    on:change={move |text: String| write.set(text)}
                />
            </div>
        }) else {
            return;
        };
        let field = app
            .query_one(&Query::by_role(AccessRole::TextInput).name("Email"))
            .expect("textbox role and accessible label");
        assert!(field.bounds.size.width > 100.0);
        let id = field.node_id();
        assert_eq!(attr(&app, id, "aria-invalid").as_deref(), Some("false"));
        app.click(Query::by_role(AccessRole::TextInput).name("Email"))
            .expect("click");
        app.type_text("ada@example.com").expect("type");
        assert_eq!(value.get(), "ada@example.com");
        let field = app
            .query_one(&Query::by_role(AccessRole::TextInput).name("Email"))
            .expect("field");
        assert_eq!(field.value.as_deref(), Some("ada@example.com"));
        invalid.set(true);
        app.advance_time(Duration::ZERO).expect("frame");
        assert_eq!(attr(&app, id, "aria-invalid").as_deref(), Some("true"));
        assert_eq!(attr(&app, id, "data-invalid").as_deref(), Some("true"));
        let style = app.tree().node(id).expect("field node").computed_style();
        assert_eq!(
            style.border_color.to_u8(),
            token_rgba("destructive", false),
            "invalid switches the border to the destructive token"
        );

        // A disabled input ignores clicks and typing.
        let value = signal(String::from("locked"));
        let write = value;
        let Some(mut app) = headless_app(view! {
            <div class="w-64 p-4">
                <input::Input
                    label="Locked"
                    disabled={true}
                    value={value}
                    on:change={move |text: String| write.set(text)}
                />
            </div>
        }) else {
            return;
        };
        let field = app
            .query_one(&Query::by_role(AccessRole::TextInput).name("Locked"))
            .expect("disabled field");
        assert!(field.disabled);
        app.click(Query::by_role(AccessRole::TextInput).name("Locked"))
            .expect("click");
        app.type_text("nope").expect("type");
        assert_eq!(value.get(), "locked");
    }

    #[test]
    fn registry_fields_expose_password_readonly_and_max_length() {
        let sent = Rc::new(Cell::new(0));
        let count = Rc::clone(&sent);
        let secret = signal(String::new());
        let Some(mut app) = headless_app(view! {
            <div class="flex w-64 flex-col gap-4 p-4">
                <input::Input
                    label="Secret"
                    password=true
                    max_length={4}
                    value={secret}
                    on:change={move |text: String| secret.set(text)}
                />
                <input::Input label="Fixed input" value="kept" readonly={true} />
                <textarea::Textarea label="Fixed area" value="kept" readonly={true} />
                <textarea::Textarea
                    label="Short"
                    max_length={3}
                    submit_on_enter=true
                    on:submit={move || count.set(count.get() + 1)}
                />
            </div>
        }) else {
            return;
        };
        let input = |name: &str| Query::by_role(AccessRole::TextInput).name(name);
        let area = |name: &str| Query::by_role(AccessRole::MultilineTextInput).name(name);

        app.click(input("Secret")).expect("click");
        app.type_text("geheim").expect("type");
        assert_eq!(secret.get_untracked(), "gehe");
        let shown = app.query_one(&input("Secret")).expect("password");
        assert!(!shown.value.unwrap_or_default().contains("gehe"));

        for query in [input("Fixed input"), area("Fixed area")] {
            app.click(query.clone()).expect("click");
            app.type_text("x").expect("type");
            let field = app.query_one(&query).expect("field");
            assert!(field.focused, "a read-only field keeps the focus");
            assert_eq!(field.value.as_deref(), Some("kept"));
        }

        app.click(area("Short")).expect("click");
        app.type_text("a").expect("type");
        app.key_with("Enter", Modifiers::new(true, false, false, false))
            .expect("shift enter");
        app.type_text("bcd").expect("type");
        app.key("Enter").expect("enter");
        let short = app.query_one(&area("Short")).expect("area");
        assert_eq!(short.value.as_deref(), Some("a\nb"));
        assert_eq!(sent.get(), 1);
    }

    fn pointer_with_button(phase: PointerPhase, point: Point, left: bool) -> InputEvent {
        let mut event = PointerEvent::new(phase, point);
        event.button = match phase {
            PointerPhase::Down | PointerPhase::Up => Some(MouseButton::Left),
            _ => None,
        };
        event.buttons = MouseButtons {
            left,
            ..MouseButtons::default()
        };
        InputEvent::Pointer(event)
    }

    fn drag_primary(app: &mut HeadlessApp, from: Point, to: Point) {
        app.input(pointer_with_button(PointerPhase::Down, from, true))
            .expect("press");
        for step in 1..=4 {
            let t = step as f32 / 4.0;
            let point = Point::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
            app.input(pointer_with_button(PointerPhase::Move, point, true))
                .expect("move");
        }
        app.input(pointer_with_button(PointerPhase::Up, to, false))
            .expect("release");
    }

    /// Runs the frames a window would draw for pending requests.
    fn settle(app: &mut HeadlessApp) {
        for _ in 0..6 {
            app.advance_time(Duration::from_millis(1)).expect("frame");
        }
    }

    #[test]
    fn slash_menu_opens_at_the_caret_and_replaces_the_command() {
        let Some(mut app) = headless_app(view! {
            <div class="flex p-20">{textarea::slash_menu()}</div>
        }) else {
            return;
        };
        let field = Query::by_role(AccessRole::MultilineTextInput).name("Message");
        let menu = Query::by_role(AccessRole::ListBox).name("Commands");
        let options = |app: &mut HeadlessApp| {
            app.query(&Query::by_role(AccessRole::Option))
                .expect("options")
                .len()
        };
        let highlighted = |app: &mut HeadlessApp| {
            let rows = app
                .query(&Query::by_role(AccessRole::Option))
                .expect("options");
            rows.iter().position(|row| {
                attr(app, row.node_id(), "data-highlighted").as_deref() == Some("true")
            })
        };
        let value = |app: &mut HeadlessApp| {
            let field = app.query_one(&field).expect("field");
            assert!(field.focused, "the focus stays in the field");
            field.value.unwrap_or_default()
        };

        app.click(field.clone()).expect("focus");
        app.type_text("a/b ").expect("type");
        settle(&mut app);
        assert_eq!(options(&mut app), 0, "a slash inside a word opens nothing");

        app.type_text("/").expect("type");
        settle(&mut app);
        assert_eq!(options(&mut app), 4);
        let caret = app.ime_area().expect("caret");
        let bounds = app.query_one(&menu).expect("menu").bounds;
        assert!(
            (bounds.left() - caret.left()).abs() < 1.5
                && (bounds.top() - caret.bottom() - 4.0).abs() < 1.5,
            "the menu {bounds:?} sits below the caret {caret:?}"
        );

        // The menu follows the caret while the query narrows the commands.
        app.type_text("s").expect("type");
        settle(&mut app);
        assert_eq!(options(&mut app), 2);
        let moved = app.query_one(&menu).expect("menu").bounds;
        assert!(moved.left() > bounds.left());

        assert_eq!(highlighted(&mut app), Some(0));
        app.key("ArrowDown").expect("down");
        assert_eq!(highlighted(&mut app), Some(1));
        app.key("ArrowDown").expect("down");
        assert_eq!(highlighted(&mut app), Some(0), "the list wraps");
        app.key("ArrowUp").expect("up");
        assert_eq!(highlighted(&mut app), Some(1));
        app.key("Enter").expect("choose");
        settle(&mut app);
        assert_eq!(options(&mut app), 0);
        assert_eq!(value(&mut app), "a/b Make this shorter: ");

        // Escape closes the menu for this word only and keeps the text.
        app.type_text("/t").expect("type");
        settle(&mut app);
        assert_eq!(options(&mut app), 1);
        app.key("Escape").expect("close");
        app.type_text("r").expect("type");
        settle(&mut app);
        assert_eq!(options(&mut app), 0);
        app.type_text(" /").expect("type");
        settle(&mut app);
        assert_eq!(options(&mut app), 4);

        // A click chooses too, without taking the focus away.
        app.click(Query::by_role(AccessRole::Option).name("/summarize"))
            .expect("click");
        settle(&mut app);
        assert_eq!(options(&mut app), 0);
        assert_eq!(
            value(&mut app),
            "a/b Make this shorter: /tr Summarize the conversation so far."
        );

        // With the menu closed, Enter sends again.
        app.key("Enter").expect("send");
        settle(&mut app);
        assert_eq!(value(&mut app), "");
    }

    #[test]
    fn registry_switch_click_space_and_disabled() {
        let checked = signal(false);
        let write = checked;
        let Some(mut app) = headless_app(view! {
            <div class="p-4">
                <switch::Switch
                    label="Wi-Fi"
                    checked={checked}
                    on:change={move |next: bool| write.set(next)}
                />
            </div>
        }) else {
            return;
        };
        let element = app
            .query_one(&Query::by_role(AccessRole::Switch).name("Wi-Fi"))
            .expect("switch role and label");
        let id = element.node_id();
        assert_eq!(attr(&app, id, "aria-checked").as_deref(), Some("false"));
        assert_eq!(attr(&app, id, "data-state").as_deref(), Some("unchecked"));
        app.click(Query::by_role(AccessRole::Switch).name("Wi-Fi"))
            .expect("click");
        assert!(checked.get());
        assert_eq!(attr(&app, id, "aria-checked").as_deref(), Some("true"));
        assert_eq!(attr(&app, id, "data-state").as_deref(), Some("checked"));
        app.key("Space").expect("space");
        assert!(!checked.get());
        assert_eq!(attr(&app, id, "aria-checked").as_deref(), Some("false"));
        let sources = app_class_sources(&app);
        assert!(
            sources
                .iter()
                .any(|source| source.contains("data-[state=checked]:bg-primary")),
            "{sources:?}"
        );
        assert!(
            sources.iter().any(|source| {
                source.contains("transition-all")
                    && source.contains("motion-reduce:transition-none")
            }),
            "transitions must respect motion-reduce: {sources:?}"
        );

        let checked = signal(false);
        let write = checked;
        let Some(mut app) = headless_app(view! {
            <div class="p-4">
                <switch::Switch
                    label="Locked switch"
                    disabled={true}
                    checked={checked}
                    on:change={move |next: bool| write.set(next)}
                />
            </div>
        }) else {
            return;
        };
        let element = app
            .query_one(&Query::by_role(AccessRole::Switch).name("Locked switch"))
            .expect("disabled switch");
        assert!(element.disabled);
        app.click(Query::by_role(AccessRole::Switch).name("Locked switch"))
            .expect("click");
        app.key("Space").expect("space");
        assert!(!checked.get(), "disabled switch does not toggle");
    }

    #[test]
    fn registry_switch_thumb_keeps_the_same_gap_on_both_sides() {
        for on in [false, true] {
            let Some(mut app) = headless_app(view! {
                <div class="p-4">
                    <switch::Switch label="Wi-Fi" checked={on} />
                </div>
            }) else {
                return;
            };
            let track = app
                .query_one(&Query::by_role(AccessRole::Switch).name("Wi-Fi"))
                .expect("switch");
            // Component wrappers have no attributes; the thumb carries the state.
            let mut node = app.tree().node(track.node_id()).expect("track");
            loop {
                node = app.tree().node(node.children()[0]).expect("thumb");
                if attr(&app, node.id(), "data-state").is_some() {
                    break;
                }
            }
            let bounds = node.bounds();
            let rui::Length::Px(shift) = node.computed_style().transform.translate_x else {
                panic!("thumb offset in pixels");
            };
            let before = bounds.left() + shift - track.bounds.left();
            let after = track.bounds.right() - bounds.right() - shift;
            let expected = if on { (15.0, 1.0) } else { (1.0, 15.0) };
            assert_eq!((before, after), expected, "checked: {on}");
            let above = bounds.top() - track.bounds.top();
            let below = track.bounds.bottom() - bounds.bottom();
            assert!((above - below).abs() < 0.01, "{above} above, {below} below");
        }
    }

    #[test]
    fn registry_scroll_thumb_stays_inside_the_scrollbar() {
        let Some(mut app) = headless_app(view! {
            <div class="bg-background p-4 text-foreground">{scroll_area::default()}</div>
        }) else {
            return;
        };
        app.advance_time(Duration::ZERO).expect("measured frame");
        let bar = bounds_with_attr(&app, "data-scroll-area-scrollbar");
        let thumb = bounds_with_attr(&app, "data-scroll-area-thumb");
        assert!(thumb.left() > bar.left(), "{thumb:?} in {bar:?}");
        assert!(thumb.right() < bar.right(), "{thumb:?} in {bar:?}");
        assert!(thumb.size.width >= 7.0, "{thumb:?}");
    }

    fn scroll_part(app: &HeadlessApp, attribute: &str) -> NodeId {
        app.tree()
            .nodes()
            .find(|node| attr(app, node.id(), attribute).is_some())
            .unwrap_or_else(|| panic!("no node with {attribute}"))
            .id()
    }

    fn node_has_class(app: &HeadlessApp, id: NodeId, needle: &str) -> bool {
        app.tree()
            .node(id)
            .expect("node")
            .classes()
            .iter()
            .any(|class| class.source().contains(needle))
    }

    #[test]
    fn registry_scroll_area_applies_reactive_classes() {
        let root_class = signal(tw!("bg-red-500"));
        let view_class = signal(tw!("bg-blue-500"));
        let Some(mut app) = headless_app(view! {
            <div class="bg-background p-4 text-foreground">
                <scroll_area::ScrollArea class={root_class} viewport_class={view_class}>
                    <div>"Content"</div>
                </scroll_area::ScrollArea>
            </div>
        }) else {
            return;
        };
        let root = scroll_part(&app, "data-scroll-area-root");
        let viewport = scroll_part(&app, "data-scroll-area-viewport");
        assert!(node_has_class(&app, root, "bg-red-500"));
        assert!(node_has_class(&app, viewport, "bg-blue-500"));

        root_class.set(tw!("bg-green-500"));
        view_class.set(tw!("bg-yellow-500"));
        app.advance_time(Duration::ZERO).expect("frame");
        assert!(node_has_class(&app, root, "bg-green-500"));
        assert!(!node_has_class(&app, root, "bg-red-500"));
        assert!(node_has_class(&app, viewport, "bg-yellow-500"));
        assert!(!node_has_class(&app, viewport, "bg-blue-500"));
    }

    #[test]
    fn registry_scroll_area_label_makes_the_overflowing_viewport_a_tab_stop() {
        let Some(mut app) = headless_app(view! {
            <div class="bg-background p-4 text-foreground">
                <scroll_area::ScrollArea class="h-40 w-56" label="Version tags">
                    <div class="h-[1000px] shrink-0">"Tall content"</div>
                </scroll_area::ScrollArea>
            </div>
        }) else {
            return;
        };
        app.advance_time(Duration::ZERO).expect("measured frame");
        let viewport = scroll_part(&app, "data-scroll-area-viewport");
        assert_eq!(attr(&app, viewport, "tabindex").as_deref(), Some("0"));
        app.query_one(&Query::by_role(AccessRole::Group).name("Version tags"))
            .expect("named viewport");
        app.key("Tab").expect("tab into the scroll area");
        let focused = focused(&mut app).expect("focused viewport");
        assert_eq!(focused.role, AccessRole::Group);
        assert_eq!(focused.name.as_deref(), Some("Version tags"));
    }

    #[test]
    fn registry_scroll_area_label_adds_no_tab_stop_when_the_content_fits() {
        let Some(mut app) = headless_app(view! {
            <div class="bg-background p-4 text-foreground">
                <scroll_area::ScrollArea class="h-40 w-56" label="Version tags">
                    <div>"Short content"</div>
                </scroll_area::ScrollArea>
            </div>
        }) else {
            return;
        };
        app.advance_time(Duration::ZERO).expect("measured frame");
        let viewport = scroll_part(&app, "data-scroll-area-viewport");
        assert_eq!(attr(&app, viewport, "tabindex"), None);
    }

    #[test]
    fn registry_focus_ring_follows_the_input_like_in_a_browser() {
        let Some(mut app) = headless_app(view! {
            <div class="flex flex-col gap-4 bg-background p-4 text-foreground">
                {input::default()}
                {alert_dialog::default()}
                {select::default()}
            </div>
        }) else {
            return;
        };
        app.click(Query::by_role(AccessRole::TextInput))
            .expect("click field");
        assert!(app.tree().focus().focus_visible(), "clicked text field");

        app.click(Query::by_role(AccessRole::ComboBox))
            .expect("open select");
        app.advance_time(Duration::ZERO).expect("open frame");
        assert!(!app.tree().focus().focus_visible(), "clicked select");
        app.key("Escape").expect("close select");
        app.advance_time(Duration::from_millis(500))
            .expect("settle select");

        let trigger = Query::by_role(AccessRole::Button);
        app.click(trigger.clone()).expect("open alert dialog");
        app.advance_time(Duration::ZERO).expect("dialog frame");
        assert!(
            !app.tree().focus().focus_visible(),
            "dialog opened by pointer"
        );
        app.key("Escape").expect("close alert dialog");
        app.advance_time(Duration::from_millis(500))
            .expect("settle dialog");
        app.key("Enter").expect("reopen from the trigger");
        app.advance_time(Duration::ZERO).expect("dialog frame");
        app.query_one(&Query::by_role(AccessRole::Button).name("Cancel"))
            .expect("dialog is open again");
        assert!(
            app.tree().focus().focus_visible(),
            "dialog opened by keyboard"
        );
    }

    #[test]
    fn registry_tabs_arrow_keys_and_roles() {
        let Some(mut app) = headless_app(view! {
            <div class="w-96 p-4">
                <tabs::Tabs default_value="account">
                    <tabs::TabsList label="Settings">
                        <tabs::TabsTrigger value="account">"Account"</tabs::TabsTrigger>
                        <tabs::TabsTrigger value="password">"Password"</tabs::TabsTrigger>
                    </tabs::TabsList>
                    <tabs::TabsContent value="account">"Account content"</tabs::TabsContent>
                    <tabs::TabsContent value="password">"Password content"</tabs::TabsContent>
                </tabs::Tabs>
            </div>
        }) else {
            return;
        };
        app.query_one(&Query::by_role(AccessRole::TabList).name("Settings"))
            .expect("tablist role and label");
        let account = app
            .query_one(&Query::by_role(AccessRole::Tab).name("Account"))
            .expect("account tab");
        let password = app
            .query_one(&Query::by_role(AccessRole::Tab).name("Password"))
            .expect("password tab");
        assert_eq!(
            attr(&app, account.node_id(), "data-state").as_deref(),
            Some("active")
        );
        assert_eq!(
            attr(&app, password.node_id(), "data-state").as_deref(),
            Some("inactive")
        );
        assert_eq!(
            app.query(&Query::by_text("Account content"))
                .expect("query")
                .len(),
            1
        );
        assert_eq!(
            app.query(&Query::by_text("Password content"))
                .expect("query")
                .len(),
            0
        );
        let sources = app_class_sources(&app);
        assert!(
            sources
                .iter()
                .any(|source| source.contains("data-[state=active]:bg-background")),
            "{sources:?}"
        );

        app.click(Query::by_role(AccessRole::Tab).name("Account"))
            .expect("focus account");
        app.key("ArrowRight").expect("arrow right");
        let password = app
            .query_one(&Query::by_role(AccessRole::Tab).name("Password"))
            .expect("password tab");
        assert!(password.focused, "arrow key moves focus");
        assert_eq!(
            attr(&app, password.node_id(), "data-state").as_deref(),
            Some("active")
        );
        assert_eq!(
            app.query(&Query::by_text("Password content"))
                .expect("query")
                .len(),
            1
        );
        assert_eq!(
            app.query(&Query::by_text("Account content"))
                .expect("query")
                .len(),
            0
        );
        app.key("ArrowLeft").expect("arrow left");
        let account = app
            .query_one(&Query::by_role(AccessRole::Tab).name("Account"))
            .expect("account tab");
        assert!(account.focused);
        assert_eq!(
            attr(&app, account.node_id(), "aria-selected").as_deref(),
            Some("true")
        );
        app.query_one(&Query::by_role(AccessRole::TabPanel))
            .expect("active panel role");
    }

    #[test]
    fn registry_focus_order_with_tab() {
        let Some(mut app) = headless_app(view! {
            <div class="flex flex-col gap-4 p-4">
                <button::Button>"Go"</button::Button>
                <input::Input label="Name" value="" />
                <switch::Switch label="Enabled" />
                <tabs::Tabs default_value="one">
                    <tabs::TabsList label="Sections">
                        <tabs::TabsTrigger value="one">"One"</tabs::TabsTrigger>
                        <tabs::TabsTrigger value="two">"Two"</tabs::TabsTrigger>
                    </tabs::TabsList>
                    <tabs::TabsContent value="one">"One content"</tabs::TabsContent>
                    <tabs::TabsContent value="two">"Two content"</tabs::TabsContent>
                </tabs::Tabs>
                <button::Button disabled={true}>"Skipped"</button::Button>
            </div>
        }) else {
            return;
        };
        let mut order = Vec::new();
        for _ in 0..4 {
            app.key("Tab").expect("tab");
            let element = focused(&mut app).expect("focus moves");
            order.push((element.role, element.name));
        }
        assert_eq!(
            order,
            vec![
                (AccessRole::Button, Some(String::from("Go"))),
                (AccessRole::TextInput, Some(String::from("Name"))),
                (AccessRole::Switch, Some(String::from("Enabled"))),
                (AccessRole::Tab, Some(String::from("One"))),
            ]
        );
    }

    #[test]
    fn registry_components_render_readable_theme_colors_in_light_and_dark() {
        let Some(mut app) = headless_app(view! {
            <div class="flex flex-col gap-4 bg-background p-4">
                <button::Button>"Default Action"</button::Button>
                <card::Card>
                    <card::CardHeader>
                        <card::CardTitle>"Card title"</card::CardTitle>
                        <card::CardDescription>"Card description"</card::CardDescription>
                    </card::CardHeader>
                </card::Card>
                <input::Input label="Email" placeholder="you@example.com" />
                <switch::Switch label="Notify" checked={true} />
                <tabs::Tabs default_value="account">
                    <tabs::TabsList label="Settings">
                        <tabs::TabsTrigger value="account">"Account"</tabs::TabsTrigger>
                        <tabs::TabsTrigger value="password">"Password"</tabs::TabsTrigger>
                    </tabs::TabsList>
                    <tabs::TabsContent value="account">"Account content"</tabs::TabsContent>
                    <tabs::TabsContent value="password">"Password content"</tabs::TabsContent>
                </tabs::Tabs>
            </div>
        }) else {
            return;
        };
        app.query_one(&Query::by_role(AccessRole::Heading).name("Card title"))
            .expect("card title heading");
        let button_id = app
            .query_one(&Query::by_role(AccessRole::Button).name("Default Action"))
            .expect("button")
            .node_id();
        let card_id = node_with_class(&app, "bg-card");
        let description_id = node_with_class(&app, "text-muted-foreground");
        let input_id = app
            .query_one(&Query::by_role(AccessRole::TextInput).name("Email"))
            .expect("input")
            .node_id();
        let switch_id = app
            .query_one(&Query::by_role(AccessRole::Switch).name("Notify"))
            .expect("switch")
            .node_id();
        let tab_id = app
            .query_one(&Query::by_role(AccessRole::Tab).name("Account"))
            .expect("active tab")
            .node_id();

        let node_style = |app: &HeadlessApp, id: NodeId| {
            app.tree().node(id).expect("node").computed_style().clone()
        };
        let light_button = node_style(&app, button_id);
        assert_eq!(
            light_button.background_color.to_u8(),
            token_rgba("primary", false)
        );
        assert_eq!(
            light_button.foreground.to_u8(),
            token_rgba("primary-foreground", false)
        );
        assert!(
            light_button
                .foreground
                .contrast_ratio(&light_button.background_color)
                >= 4.5
        );

        let light_card = node_style(&app, card_id);
        assert_eq!(
            light_card.background_color.to_u8(),
            token_rgba("card", false)
        );
        assert_eq!(light_card.border_color.to_u8(), token_rgba("border", false));
        assert_ne!(
            light_card.border_color.to_u8(),
            light_card.foreground.to_u8(),
            "border-border must not follow the text color"
        );
        let light_description = node_style(&app, description_id);
        assert_eq!(
            light_description.foreground.to_u8(),
            token_rgba("muted-foreground", false)
        );
        assert!(
            light_description
                .foreground
                .contrast_ratio(&light_card.background_color)
                >= 4.5
        );

        let light_input = node_style(&app, input_id);
        assert_eq!(
            light_input.background_color.a, 0.0,
            "the page shows through the field"
        );
        assert_eq!(
            light_input.foreground.to_u8(),
            token_rgba("foreground", false)
        );
        assert_eq!(light_input.border_color.to_u8(), token_rgba("input", false));
        assert!(
            light_input
                .foreground
                .contrast_ratio(&token_color("background", false))
                >= 4.5
        );

        let light_switch = node_style(&app, switch_id);
        assert_eq!(
            light_switch.background_color.to_u8(),
            token_rgba("primary", false)
        );
        let light_tab = node_style(&app, tab_id);
        assert_eq!(
            light_tab.background_color.to_u8(),
            token_rgba("background", false)
        );
        assert_eq!(
            light_tab.foreground.to_u8(),
            token_rgba("foreground", false)
        );
        assert!(
            light_tab
                .foreground
                .contrast_ratio(&light_tab.background_color)
                >= 4.5
        );

        let sources = app_class_sources(&app);
        for source in &sources {
            assert!(
                !source.contains('#') && !source.contains("rgb(") && !source.contains("oklch("),
                "registry classes must not contain fixed colors: {source}"
            );
        }

        app.set_dark_mode(true).expect("dark mode");
        let dark_button = node_style(&app, button_id);
        assert_eq!(
            dark_button.background_color.to_u8(),
            token_rgba("primary", true)
        );
        assert_ne!(
            dark_button.background_color.to_u8(),
            light_button.background_color.to_u8()
        );
        assert!(
            dark_button
                .foreground
                .contrast_ratio(&dark_button.background_color)
                >= 4.5
        );

        let dark_card = node_style(&app, card_id);
        assert_eq!(dark_card.background_color.to_u8(), token_rgba("card", true));
        assert_eq!(dark_card.border_color.to_u8(), token_rgba("border", true));
        assert_ne!(
            dark_card.background_color.to_u8(),
            light_card.background_color.to_u8()
        );
        let dark_description = node_style(&app, description_id);
        assert_eq!(
            dark_description.foreground.to_u8(),
            token_rgba("muted-foreground", true)
        );
        assert!(
            dark_description
                .foreground
                .contrast_ratio(&dark_card.background_color)
                >= 4.5
        );

        let dark_input = node_style(&app, input_id);
        assert_eq!(
            dark_input.background_color.to_u8()[..3],
            token_rgba("input", true)[..3],
            "a translucent layer of the input token"
        );
        assert_ne!(
            dark_input.background_color.to_u8(),
            light_input.background_color.to_u8()
        );
        assert!(
            dark_input.foreground.contrast_ratio(&over(
                dark_input.background_color,
                token_color("background", true)
            )) >= 4.5
        );

        let dark_switch = node_style(&app, switch_id);
        assert_eq!(
            dark_switch.background_color.to_u8(),
            token_rgba("primary", true)
        );
        assert_ne!(
            dark_switch.background_color.to_u8(),
            light_switch.background_color.to_u8()
        );
        let dark_tab = node_style(&app, tab_id);
        assert_eq!(
            dark_tab.background_color.to_u8()[..3],
            token_rgba("input", true)[..3],
            "a translucent layer of the input token"
        );
        assert_ne!(
            dark_tab.background_color.to_u8(),
            light_tab.background_color.to_u8()
        );
        assert!(
            dark_tab
                .foreground
                .contrast_ratio(&over(dark_tab.background_color, token_color("muted", true)))
                >= 4.5
        );

        app.set_dark_mode(false).expect("light mode");
        assert_eq!(
            node_style(&app, button_id).background_color.to_u8(),
            token_rgba("primary", false),
            "switching the theme back restores the light colors"
        );
    }

    #[test]
    fn registry_contrast_for_button_variants_tabs_and_placeholder() {
        let mut failures = Vec::new();
        for dark in [false, true] {
            let mode = if dark { "dark" } else { "light" };
            let Some(mut app) = headless_app(view! {
                <div class="flex flex-col gap-4 bg-background p-4 text-foreground">
                    <div class="flex gap-2">
                        <button::Button>"Default"</button::Button>
                        <button::Button variant={button::Variant::Outline}>"Outline"</button::Button>
                        <button::Button variant={button::Variant::Ghost}>"Ghost"</button::Button>
                        <button::Button variant={button::Variant::Destructive}>"Destructive"</button::Button>
                    </div>
                    <tabs::Tabs default_value="account">
                        <tabs::TabsList label="Settings">
                            <tabs::TabsTrigger value="account">"Account"</tabs::TabsTrigger>
                            <tabs::TabsTrigger value="password">"Password"</tabs::TabsTrigger>
                        </tabs::TabsList>
                        <tabs::TabsContent value="account">"Account content"</tabs::TabsContent>
                        <tabs::TabsContent value="password">"Password content"</tabs::TabsContent>
                    </tabs::Tabs>
                    <input::Input label="Email" placeholder="you@example.com" />
                </div>
            }) else {
                return;
            };
            if dark {
                app.set_dark_mode(true).expect("dark mode");
            }
            let page = token_color("background", dark);
            let node_style = |app: &HeadlessApp, id: NodeId| {
                app.tree().node(id).expect("node").computed_style().clone()
            };

            let buttons: Vec<(&str, NodeId)> = ["Default", "Outline", "Ghost", "Destructive"]
                .into_iter()
                .map(|name| {
                    let element = app
                        .query_one(&Query::by_role(AccessRole::Button).name(name))
                        .unwrap_or_else(|_| panic!("missing button {name}"));
                    (name, element.node_id())
                })
                .collect();
            for (name, id) in &buttons {
                let style = node_style(&app, *id);
                check(
                    &format!("{mode} button {} normal", name.to_lowercase()),
                    style.foreground,
                    style.background_color,
                    page,
                    &mut failures,
                );
            }

            let list_id = app
                .query_one(&Query::by_role(AccessRole::TabList).name("Settings"))
                .expect("tab list")
                .node_id();
            let active_id = app
                .query_one(&Query::by_role(AccessRole::Tab).name("Account"))
                .expect("active tab")
                .node_id();
            let inactive_id = app
                .query_one(&Query::by_role(AccessRole::Tab).name("Password"))
                .expect("inactive tab")
                .node_id();
            let list_style = node_style(&app, list_id);
            let list_bg = over(list_style.background_color, page);
            for (label, id) in [("active", active_id), ("inactive", inactive_id)] {
                let style = node_style(&app, id);
                check(
                    &format!("{mode} tabs {label} on muted"),
                    style.foreground,
                    style.background_color,
                    list_bg,
                    &mut failures,
                );
            }

            let input_id = app
                .query_one(&Query::by_role(AccessRole::TextInput).name("Email"))
                .expect("input")
                .node_id();
            let input = node_style(&app, input_id);
            // The editor paints placeholders as foreground at 60% alpha
            // (crates/rui-core/src/pipeline.rs, `paint_editor_content`).
            let placeholder = Rgba::new(
                input.foreground.r,
                input.foreground.g,
                input.foreground.b,
                input.foreground.a * 0.60,
            );
            check(
                &format!("{mode} input placeholder"),
                placeholder,
                input.background_color,
                page,
                &mut failures,
            );

            for (name, id) in &buttons {
                app.hover(Query::by_role(AccessRole::Button).name(*name))
                    .expect("hover");
                let style = node_style(&app, *id);
                check(
                    &format!("{mode} button {} hover", name.to_lowercase()),
                    style.foreground,
                    style.background_color,
                    page,
                    &mut failures,
                );
            }
        }
        assert!(
            failures.is_empty(),
            "contrast below 4.5:1:\n{}",
            failures.join("\n")
        );
    }
    #[test]
    fn registry_user_classes_win_and_stay_reactive() {
        let button_class = signal(tw!("bg-red-500"));
        let card_class = signal(tw!("border-red-500"));
        let input_class = signal(tw!("bg-orange-500"));
        let switch_class = signal(tw!("data-[state=unchecked]:bg-green-500"));
        let tab_class = signal(tw!("px-8"));
        let Some(mut app) = headless_app(view! {
            <div class="flex flex-col gap-4 p-4">
                <button::Button class={button_class}>"Styled"</button::Button>
                <card::Card class={card_class}>
                    <card::CardContent>"Styled card"</card::CardContent>
                </card::Card>
                <input::Input label="Styled input" class={input_class} />
                <switch::Switch label="Styled switch" class={switch_class} />
                <tabs::Tabs default_value="one">
                    <tabs::TabsList label="Styled tabs">
                        <tabs::TabsTrigger value="one" class={tab_class}>"One"</tabs::TabsTrigger>
                    </tabs::TabsList>
                    <tabs::TabsContent value="one">"One content"</tabs::TabsContent>
                </tabs::Tabs>
            </div>
        }) else {
            return;
        };
        let button_id = app
            .query_one(&Query::by_role(AccessRole::Button).name("Styled"))
            .expect("button")
            .node_id();
        let card_id = node_with_class(&app, "border-red-500");
        let input_id = app
            .query_one(&Query::by_role(AccessRole::TextInput).name("Styled input"))
            .expect("input")
            .node_id();
        let switch_id = app
            .query_one(&Query::by_role(AccessRole::Switch).name("Styled switch"))
            .expect("switch")
            .node_id();
        let tab_id = app
            .query_one(&Query::by_role(AccessRole::Tab).name("One"))
            .expect("tab")
            .node_id();

        let style = |app: &HeadlessApp, id: NodeId| {
            app.tree().node(id).expect("node").computed_style().clone()
        };
        assert_eq!(
            style(&app, button_id).background_color.to_u8(),
            token_rgba("red-500", false)
        );
        assert_eq!(
            style(&app, card_id).border_color.to_u8(),
            token_rgba("red-500", false)
        );
        assert_eq!(
            style(&app, input_id).background_color.to_u8(),
            token_rgba("orange-500", false)
        );
        assert_eq!(
            style(&app, switch_id).background_color.to_u8(),
            token_rgba("green-500", false)
        );
        assert_eq!(style(&app, tab_id).padding_left, rui::px(32.0));

        button_class.set(tw!("bg-blue-500"));
        card_class.set(tw!("border-blue-500"));
        input_class.set(tw!("bg-purple-500"));
        switch_class.set(tw!("data-[state=unchecked]:bg-yellow-500"));
        tab_class.set(tw!("px-2"));
        app.advance_time(Duration::ZERO).expect("frame");

        assert_eq!(
            style(&app, button_id).background_color.to_u8(),
            token_rgba("blue-500", false)
        );
        assert_eq!(
            style(&app, card_id).border_color.to_u8(),
            token_rgba("blue-500", false)
        );
        assert_eq!(
            style(&app, input_id).background_color.to_u8(),
            token_rgba("purple-500", false)
        );
        assert_eq!(
            style(&app, switch_id).background_color.to_u8(),
            token_rgba("yellow-500", false)
        );
        assert_eq!(style(&app, tab_id).padding_left, rui::px(8.0));
    }

    #[test]
    fn registry_settings_page_renders_tabs_fields_switches_and_actions() {
        let Some(mut app) = headless_app(view! {
            <div class="w-full bg-background p-4">
                <settings_page::SettingsPage />
            </div>
        }) else {
            return;
        };
        app.query_one(&Query::by_role(AccessRole::Heading).name("Settings"))
            .expect("page title");
        app.query_one(&Query::by_role(AccessRole::TabList).name("Settings sections"))
            .expect("tab list");
        let general = app
            .query_one(&Query::by_role(AccessRole::Tab).name("General"))
            .expect("general tab");
        assert_eq!(
            attr(&app, general.node_id(), "data-state").as_deref(),
            Some("active")
        );
        app.query_one(&Query::by_role(AccessRole::Heading).name("Profile"))
            .expect("profile card title");
        let email = app
            .query_one(&Query::by_role(AccessRole::TextInput).name("Email"))
            .expect("email field");
        assert_eq!(email.value.as_deref(), Some("ada@example.com"));
        assert_eq!(
            attr(&app, email.node_id(), "aria-invalid").as_deref(),
            Some("false")
        );
        app.query_one(&Query::by_role(AccessRole::TextInput).name("Display name"))
            .expect("name field");
        assert_eq!(
            app.query(&Query::by_role(AccessRole::Switch))
                .expect("query")
                .len(),
            0,
            "the notification switches live in their own panel"
        );

        app.click(Query::by_role(AccessRole::Tab).name("Notifications"))
            .expect("notification tab");
        let product = app
            .query_one(&Query::by_role(AccessRole::Switch).name("Product updates"))
            .expect("product switch");
        assert_eq!(
            attr(&app, product.node_id(), "aria-checked").as_deref(),
            Some("true")
        );
        app.click(Query::by_role(AccessRole::Switch).name("Product updates"))
            .expect("toggle");
        assert_eq!(
            attr(&app, product.node_id(), "aria-checked").as_deref(),
            Some("false")
        );

        app.click(Query::by_role(AccessRole::Tab).name("Account"))
            .expect("account tab");
        app.query_one(&Query::by_role(AccessRole::Switch).name("Two-factor authentication"))
            .expect("two-factor switch");
        app.query_one(&Query::by_text("Sign-in alerts go to ada@example.com."))
            .expect("reactive account hint");
        app.query_one(&Query::by_role(AccessRole::Button).name("Cancel"))
            .expect("cancel button");
        app.query_one(&Query::by_role(AccessRole::Button).name("Save"))
            .expect("save button");
    }

    #[test]
    fn registry_settings_page_validates_saves_and_cancels() {
        let saves = Rc::new(Cell::new(0_u32));
        let target = saves.clone();
        let on_save = Callback::new(move |()| target.set(target.get() + 1));
        let cancels = Rc::new(Cell::new(0_u32));
        let target = cancels.clone();
        let on_cancel = Callback::new(move |()| target.set(target.get() + 1));
        let Some(mut app) = headless_app(view! {
            <div class="w-full bg-background p-4">
                <settings_page::SettingsPage on_save=on_save on_cancel=on_cancel />
            </div>
        }) else {
            return;
        };

        // The default address is valid, so saving reports directly.
        app.click(Query::by_role(AccessRole::Button).name("Save"))
            .expect("save");
        assert_eq!(saves.get(), 1);

        // A trailing dot breaks the domain and blocks the save.
        app.click(Query::by_role(AccessRole::TextInput).name("Email"))
            .expect("focus email");
        app.key("End").expect("end");
        app.type_text(".").expect("type");
        app.click(Query::by_role(AccessRole::Button).name("Save"))
            .expect("save");
        assert_eq!(saves.get(), 1, "an invalid address does not save");
        let email = app
            .query_one(&Query::by_role(AccessRole::TextInput).name("Email"))
            .expect("email field");
        let id = email.node_id();
        assert_eq!(email.value.as_deref(), Some("ada@example.com."));
        assert_eq!(attr(&app, id, "aria-invalid").as_deref(), Some("true"));
        assert_eq!(attr(&app, id, "data-invalid").as_deref(), Some("true"));
        let errors = app
            .query(&Query::by_text("Enter a valid email address."))
            .expect("query");
        assert_eq!(errors.len(), 1, "the error text is shown");
        let style = app
            .tree()
            .node(errors[0].node_id())
            .expect("error node")
            .computed_style();
        assert_eq!(
            style.foreground.to_u8(),
            token_rgba("destructive-text", false)
        );

        // Editing clears the error, cancelling restores the defaults.
        // Clicking save moved focus to the button, so refocus the field.
        app.click(Query::by_role(AccessRole::TextInput).name("Email"))
            .expect("focus email");
        app.key("End").expect("end");
        app.key("Backspace").expect("backspace");
        assert_eq!(
            app.query(&Query::by_text("Enter a valid email address.",))
                .expect("query")
                .len(),
            0
        );
        app.click(Query::by_role(AccessRole::Button).name("Cancel"))
            .expect("cancel");
        assert_eq!(cancels.get(), 1);
        let email = app
            .query_one(&Query::by_role(AccessRole::TextInput).name("Email"))
            .expect("email field");
        assert_eq!(email.value.as_deref(), Some("ada@example.com"));
        assert_eq!(
            attr(&app, email.node_id(), "aria-invalid").as_deref(),
            Some("false")
        );
    }

    #[test]
    fn registry_settings_page_text_meets_contrast_in_light_and_dark() {
        let mut failures = Vec::new();
        for dark in [false, true] {
            let mode = if dark { "dark" } else { "light" };
            let Some(mut app) = headless_app(view! {
                <div class="w-full bg-background p-4">
                    <settings_page::SettingsPage />
                </div>
            }) else {
                return;
            };
            if dark {
                app.set_dark_mode(true).expect("dark mode");
            }
            let page = token_color("background", dark);
            let node_style = |app: &HeadlessApp, id: NodeId| {
                app.tree().node(id).expect("node").computed_style().clone()
            };

            let title = app
                .query_one(&Query::by_role(AccessRole::Heading).name("Settings"))
                .expect("title")
                .node_id();
            let style = node_style(&app, title);
            check(
                &format!("{mode} page title"),
                style.foreground,
                style.background_color,
                page,
                &mut failures,
            );
            let lead = app
                .query_one(&Query::by_text(
                    "Manage your profile, notifications and account.",
                ))
                .expect("lead text")
                .node_id();
            let style = node_style(&app, lead);
            check(
                &format!("{mode} page lead"),
                style.foreground,
                style.background_color,
                page,
                &mut failures,
            );

            let card = node_style(&app, node_with_class(&app, "bg-card"));
            let card_bg = over(card.background_color, page);
            let card_title = app
                .query_one(&Query::by_role(AccessRole::Heading).name("Profile"))
                .expect("card title")
                .node_id();
            let style = node_style(&app, card_title);
            check(
                &format!("{mode} card title"),
                style.foreground,
                style.background_color,
                card_bg,
                &mut failures,
            );
            let description = app
                .query_one(&Query::by_text("The name and email address others see."))
                .expect("card description")
                .node_id();
            let style = node_style(&app, description);
            check(
                &format!("{mode} card description"),
                style.foreground,
                style.background_color,
                card_bg,
                &mut failures,
            );
            let label = app
                .query_one(&Query::by_text("Email"))
                .expect("field label")
                .node_id();
            let style = node_style(&app, label);
            check(
                &format!("{mode} field label"),
                style.foreground,
                style.background_color,
                card_bg,
                &mut failures,
            );
            let input = app
                .query_one(&Query::by_role(AccessRole::TextInput).name("Email"))
                .expect("email field")
                .node_id();
            let style = node_style(&app, input);
            check(
                &format!("{mode} input text"),
                style.foreground,
                style.background_color,
                card_bg,
                &mut failures,
            );

            // The error text is the element that depends on a token pair
            // other than foreground on background.
            app.click(Query::by_role(AccessRole::TextInput).name("Email"))
                .expect("focus email");
            app.key("End").expect("end");
            app.type_text(".").expect("type");
            app.click(Query::by_role(AccessRole::Button).name("Save"))
                .expect("save");
            let error = app
                .query_one(&Query::by_text("Enter a valid email address."))
                .expect("error text")
                .node_id();
            let style = node_style(&app, error);
            assert_eq!(
                style.foreground.to_u8(),
                token_rgba("destructive-text", dark),
                "{mode} error text must use the destructive-text token"
            );
            check(
                &format!("{mode} field error"),
                style.foreground,
                style.background_color,
                card_bg,
                &mut failures,
            );

            // The hint of a notification row and the save button.
            app.click(Query::by_role(AccessRole::Tab).name("Notifications"))
                .expect("notification tab");
            let hint = app
                .query_one(&Query::by_text("New features and tips."))
                .expect("row hint")
                .node_id();
            let style = node_style(&app, hint);
            let card = node_style(&app, node_with_class(&app, "bg-card"));
            let tab_card_bg = over(card.background_color, page);
            check(
                &format!("{mode} row hint"),
                style.foreground,
                style.background_color,
                tab_card_bg,
                &mut failures,
            );
            let save = app
                .query_one(&Query::by_role(AccessRole::Button).name("Save"))
                .expect("save button")
                .node_id();
            let style = node_style(&app, save);
            check(
                &format!("{mode} save button"),
                style.foreground,
                style.background_color,
                page,
                &mut failures,
            );
        }
        assert!(
            failures.is_empty(),
            "contrast below 4.5:1:\n{}",
            failures.join("\n")
        );
    }

    /// Mounts a dialog with a controlled open signal.
    fn dialog_app(open: Signal<bool>) -> impl View {
        view! {
            <div class="p-4">
                <dialog::Dialog open={open} on_open_change={move |next: bool| open.set(next)}>
                    <dialog::DialogTrigger label="Open dialog">"Open"</dialog::DialogTrigger>
                    <dialog::DialogOverlay />
                    <dialog::DialogContent content={move || view! {
                        <>
                            <dialog::DialogTitle>"Delete project"</dialog::DialogTitle>
                            <dialog::DialogDescription>
                                "Cannot be undone."
                            </dialog::DialogDescription>
                            <dialog::DialogClose label="Cancel">"Cancel"</dialog::DialogClose>
                        </>
                    }} />
                </dialog::Dialog>
            </div>
        }
    }

    #[test]
    fn registry_dialog_opens_closes_and_returns_focus() {
        let open = signal(false);
        let Some(mut app) = headless_app(dialog_app(open)) else {
            return;
        };
        assert_eq!(
            app.query(&Query::by_role(AccessRole::Dialog))
                .expect("query")
                .len(),
            0,
            "no dialog while closed"
        );
        app.click(Query::by_role(AccessRole::Button).name("Open dialog"))
            .expect("click trigger");
        app.advance_time(Duration::ZERO).expect("open frame");
        let dialog = app
            .query_one(&Query::by_role(AccessRole::Dialog))
            .expect("dialog open");
        let id = dialog.node_id();
        assert_eq!(attr(&app, id, "aria-modal").as_deref(), Some("true"));
        assert_eq!(attr(&app, id, "data-state").as_deref(), Some("open"));
        let labelled = attr(&app, id, "aria-labelledby").expect("labelledby");
        assert!(!labelled.is_empty(), "title is linked");
        let described = attr(&app, id, "aria-describedby").expect("describedby");
        assert!(!described.is_empty(), "description is linked");

        // Escape closes the dialog; the exit fade is declared with
        // `data-[state=closed]:` and respects `motion-reduce:`.
        let sources = app_class_sources(&app);
        assert!(
            sources.iter().any(|source| {
                source.contains("data-[state=closed]:animate-out")
                    && source.contains("motion-reduce:animate-none")
            }),
            "the exit fade respects motion-reduce: {sources:?}"
        );
        app.key("Escape").expect("escape");
        app.advance_time(Duration::from_millis(500))
            .expect("settle frame");
        assert_eq!(
            app.query(&Query::by_role(AccessRole::Dialog))
                .expect("query")
                .len(),
            0,
            "dialog unmounts after Escape"
        );
        let focused = focused(&mut app).expect("focus returns");
        assert_eq!(focused.name.as_deref(), Some("Open dialog"));

        // The close button closes, too.
        app.click(Query::by_role(AccessRole::Button).name("Open dialog"))
            .expect("reopen");
        app.advance_time(Duration::ZERO).expect("open frame");
        app.query_one(&Query::by_role(AccessRole::Dialog))
            .expect("dialog open again");
        app.click(Query::by_role(AccessRole::Button).name("Cancel"))
            .expect("click close");
        app.advance_time(Duration::from_millis(500))
            .expect("settle frame");
        assert_eq!(
            app.query(&Query::by_role(AccessRole::Dialog))
                .expect("query")
                .len(),
            0,
            "close button closes the dialog"
        );
    }

    #[test]
    fn registry_dropdown_menu_opens_selects_and_toggles() {
        let selected = Rc::new(RefCell::new(String::new()));
        let target = selected.clone();
        let on_select = Callback::new(move |value: String| *target.borrow_mut() = value);
        let wrap = signal(false);
        let theme = signal(String::from("system"));
        let Some(mut app) = headless_app(view! {
            <div class="p-4">
                <dropdown_menu::DropdownMenu>
                    <dropdown_menu::DropdownMenuTrigger label="Open menu">
                        "Options"
                    </dropdown_menu::DropdownMenuTrigger>
                    <dropdown_menu::DropdownMenuContent>
                        <dropdown_menu::DropdownMenuLabel>"Account"</dropdown_menu::DropdownMenuLabel>
                        <dropdown_menu::DropdownMenuSeparator />
                        <dropdown_menu::DropdownMenuItem
                            value="profile"
                            label="Profile"
                            on_select={on_select}
                        />
                        <dropdown_menu::DropdownMenuCheckboxItem
                            value="wrap"
                            label="Word wrap"
                            checked={wrap}
                            on_checked_change={move |next: bool| wrap.set(next)}
                        />
                        <dropdown_menu::DropdownMenuRadioGroup
                            label="Theme"
                            value={theme}
                            on_value_change={move |next: String| theme.set(next)}
                        >
                            <dropdown_menu::DropdownMenuRadioItem value="light" label="Light" />
                            <dropdown_menu::DropdownMenuRadioItem value="dark" label="Dark" />
                        </dropdown_menu::DropdownMenuRadioGroup>
                    </dropdown_menu::DropdownMenuContent>
                </dropdown_menu::DropdownMenu>
            </div>
        }) else {
            return;
        };
        let trigger = app
            .query_one(&Query::by_role(AccessRole::Button).name("Open menu"))
            .expect("trigger");
        assert_eq!(
            attr(&app, trigger.node_id(), "aria-expanded").as_deref(),
            Some("false")
        );
        app.click(Query::by_role(AccessRole::Button).name("Open menu"))
            .expect("open menu");
        app.advance_time(Duration::ZERO).expect("open frame");
        let trigger = app
            .query_one(&Query::by_role(AccessRole::Button).name("Open menu"))
            .expect("trigger");
        assert_eq!(
            attr(&app, trigger.node_id(), "aria-expanded").as_deref(),
            Some("true"),
            "trigger reports the open menu"
        );
        app.query_one(&Query::by_role(AccessRole::Menu))
            .expect("menu role");

        // Activating an item fires on_select with its value and closes.
        app.click(Query::by_role(AccessRole::MenuItem).name("Profile"))
            .expect("click item");
        app.advance_time(Duration::ZERO).expect("select frame");
        assert_eq!(selected.borrow().as_str(), "profile");
        let trigger = app
            .query_one(&Query::by_role(AccessRole::Button).name("Open menu"))
            .expect("trigger");
        assert_eq!(
            attr(&app, trigger.node_id(), "aria-expanded").as_deref(),
            Some("false"),
            "selecting an item closes the menu"
        );

        // The checkbox item toggles its checked state.
        app.click(Query::by_role(AccessRole::Button).name("Open menu"))
            .expect("reopen");
        app.advance_time(Duration::ZERO).expect("open frame");
        let checkbox = app
            .query_one(&Query::by_role(AccessRole::MenuItemCheckbox).name("Word wrap"))
            .expect("checkbox item");
        assert_eq!(
            attr(&app, checkbox.node_id(), "aria-checked").as_deref(),
            Some("false")
        );
        app.click(Query::by_role(AccessRole::MenuItemCheckbox).name("Word wrap"))
            .expect("toggle");
        app.advance_time(Duration::ZERO).expect("toggle frame");
        assert!(wrap.get(), "checkbox item toggles the bound signal");

        // The radio item selects its value in the group.
        app.click(Query::by_role(AccessRole::Button).name("Open menu"))
            .expect("reopen");
        app.advance_time(Duration::ZERO).expect("open frame");
        app.click(Query::by_role(AccessRole::MenuItemRadio).name("Dark"))
            .expect("select radio");
        app.advance_time(Duration::ZERO).expect("radio frame");
        assert_eq!(theme.get(), "dark");
    }

    #[test]
    fn registry_select_changes_value_and_marks_the_option() {
        let value = signal(String::from("personal"));
        let Some(mut app) = headless_app(view! {
            <div class="w-64 p-4">
                <select::Select
                    placeholder="Pick a workspace"
                    value={value}
                    on_change={move |next: String| value.set(next)}
                >
                    <select::SelectTrigger label="Workspace">
                        <select::SelectValue />
                    </select::SelectTrigger>
                    <select::SelectContent>
                        <select::SelectItem value="personal" label="Personal" />
                        <select::SelectItem value="team" label="Team" />
                    </select::SelectContent>
                </select::Select>
            </div>
        }) else {
            return;
        };
        let trigger = app
            .query_one(&Query::by_role(AccessRole::ComboBox).name("Workspace"))
            .expect("trigger");
        assert_eq!(
            attr(&app, trigger.node_id(), "aria-expanded").as_deref(),
            Some("false")
        );
        // The options stay out of the accessibility tree while the list is
        // closed; opening the list exposes them with their checked state.
        assert_eq!(
            app.query(&Query::by_role(AccessRole::Option))
                .expect("query")
                .len(),
            0,
            "options are hidden while the list is closed"
        );
        app.click(Query::by_role(AccessRole::ComboBox).name("Workspace"))
            .expect("open list");
        app.advance_time(Duration::ZERO).expect("open frame");
        app.query_one(&Query::by_role(AccessRole::ListBox))
            .expect("listbox open");
        let personal = app
            .query_one(&Query::by_role(AccessRole::Option).name("Personal"))
            .expect("selected option");
        assert_eq!(
            attr(&app, personal.node_id(), "data-state").as_deref(),
            Some("checked")
        );
        let team = app
            .query_one(&Query::by_role(AccessRole::Option).name("Team"))
            .expect("option");
        assert_eq!(
            attr(&app, team.node_id(), "data-state").as_deref(),
            Some("unchecked")
        );

        app.click(Query::by_role(AccessRole::Option).name("Team"))
            .expect("pick team");
        app.advance_time(Duration::ZERO).expect("select frame");
        assert_eq!(value.get(), "team", "selecting an option changes the value");
        let trigger = app
            .query_one(&Query::by_role(AccessRole::ComboBox).name("Workspace"))
            .expect("trigger");
        assert_eq!(
            attr(&app, trigger.node_id(), "aria-expanded").as_deref(),
            Some("false"),
            "the list closes after selection"
        );
        // Reopening shows the new option as checked.
        app.click(Query::by_role(AccessRole::ComboBox).name("Workspace"))
            .expect("reopen list");
        app.advance_time(Duration::ZERO).expect("open frame");
        let team = app
            .query_one(&Query::by_role(AccessRole::Option).name("Team"))
            .expect("option");
        assert_eq!(
            attr(&app, team.node_id(), "data-state").as_deref(),
            Some("checked"),
            "the new option is checked"
        );
    }

    #[test]
    fn registry_tooltip_opens_on_keyboard_focus_and_closes_on_escape() {
        let Some(mut app) = headless_app(view! {
            <div class="p-4">
                <tooltip::TooltipProvider>
                    <tooltip::Tooltip>
                        <tooltip::TooltipTrigger label="Help">"Help"</tooltip::TooltipTrigger>
                        <tooltip::TooltipContent content={move || view! {
                            <span>"Opens the help panel"</span>
                        }} />
                    </tooltip::Tooltip>
                </tooltip::TooltipProvider>
            </div>
        }) else {
            return;
        };
        assert_eq!(
            app.query(&Query::by_role(AccessRole::Tooltip))
                .expect("query")
                .len(),
            0,
            "no tooltip before focus"
        );
        // Keyboard focus opens the tooltip without the hover delay.
        app.key("Tab").expect("tab");
        app.advance_time(Duration::ZERO).expect("focus frame");
        let tooltip = app
            .query_one(&Query::by_role(AccessRole::Tooltip))
            .expect("tooltip open on focus");
        assert_eq!(
            attr(&app, tooltip.node_id(), "data-state").as_deref(),
            Some("open")
        );
        let trigger = app
            .query_one(&Query::by_role(AccessRole::Button).name("Help"))
            .expect("trigger");
        let described = attr(&app, trigger.node_id(), "aria-describedby").expect("describedby");
        assert!(!described.is_empty(), "trigger points at the tooltip");
        app.key("Escape").expect("escape");
        app.advance_time(Duration::from_millis(500))
            .expect("settle frame");
        assert_eq!(
            app.query(&Query::by_role(AccessRole::Tooltip))
                .expect("query")
                .len(),
            0,
            "Escape closes the tooltip"
        );
    }

    #[test]
    fn registry_toast_appears_in_variants_and_dismisses() {
        let queue = toast::Queue::new();
        let push = queue.clone();
        let Some(mut app) = headless_app(view! {
            <div class="p-4">
                <toast::ToastProvider queue={queue.clone()}>
                    <button
                        class="rounded-md bg-primary px-3 py-2 text-sm text-primary-foreground"
                        on:click={move |_cx: &mut EventCtx<'_>| {
                            push.push(toast::ToastData::info("Saved"));
                        }}
                    >
                        "Notify"
                    </button>
                    <toast::ToastViewport />
                </toast::ToastProvider>
            </div>
        }) else {
            return;
        };
        assert_eq!(
            app.query(&Query::by_role(AccessRole::Status))
                .expect("query")
                .len(),
            0
        );
        app.click(Query::by_role(AccessRole::Button).name("Notify"))
            .expect("notify");
        app.advance_time(Duration::ZERO).expect("toast frame");
        app.query_one(&Query::by_role(AccessRole::Status))
            .expect("info toast with status role");
        app.query_one(&Query::by_text("Saved"))
            .expect("toast title");

        // An error toast takes the alert role and the destructive variant.
        queue.push(toast::ToastData::error("Upload failed"));
        app.advance_time(Duration::from_millis(500))
            .expect("toasts slid in");
        let alert = app
            .query_one(&Query::by_role(AccessRole::Alert))
            .expect("error toast with alert role");
        assert_eq!(
            attr(&app, alert.node_id(), "data-kind").as_deref(),
            Some("error")
        );

        // The close button dismisses the oldest toast; both toasts carry one,
        // so click the first one's center directly.
        let buttons = app
            .query(&Query::by_role(AccessRole::Button).name("Dismiss"))
            .expect("query");
        assert_eq!(buttons.len(), 2, "each toast has a close button");
        let first = buttons.first().expect("one close button");
        let center = Point::new(
            first.bounds.origin.x + first.bounds.size.width / 2.0,
            first.bounds.origin.y + first.bounds.size.height / 2.0,
        );
        app.click(center).expect("dismiss");
        app.advance_time(Duration::ZERO).expect("dismiss frame");
        assert_eq!(
            app.query(&Query::by_role(AccessRole::Status))
                .expect("query")
                .len(),
            0,
            "the close button removes the toast"
        );
        assert_eq!(
            app.query(&Query::by_role(AccessRole::Alert))
                .expect("query")
                .len(),
            1,
            "the error toast remains"
        );
    }

    #[test]
    fn registry_app_shell_runs_dialog_select_and_toast() {
        let Some(mut app) = headless_app(view! {
            <div class="w-full">
                <app_shell::AppShell />
            </div>
        }) else {
            return;
        };
        app.query_one(&Query::by_role(AccessRole::Heading).name("Overview"))
            .expect("section title");
        app.query_one(&Query::by_text("Workspace: personal"))
            .expect("workspace in header");

        // The workspace select changes the header.
        app.click(Query::by_role(AccessRole::ComboBox).name("Workspace"))
            .expect("open workspace select");
        app.advance_time(Duration::ZERO).expect("open frame");
        app.click(Query::by_role(AccessRole::Option).name("Team"))
            .expect("pick team");
        app.advance_time(Duration::ZERO).expect("select frame");
        app.query_one(&Query::by_text("Workspace: team"))
            .expect("header follows the workspace");

        // The new-project dialog opens, takes a name, and creates a toast.
        app.click(Query::by_role(AccessRole::Button).name("New project"))
            .expect("open dialog");
        app.advance_time(Duration::ZERO).expect("open frame");
        app.query_one(&Query::by_role(AccessRole::Dialog))
            .expect("dialog open");
        app.click(Query::by_role(AccessRole::TextInput).name("Project name"))
            .expect("focus name");
        app.type_text("Demo").expect("type name");
        app.click(Query::by_role(AccessRole::Button).name("Create"))
            .expect("create");
        app.advance_time(Duration::from_millis(500))
            .expect("settle frame");
        assert_eq!(
            app.query(&Query::by_role(AccessRole::Dialog))
                .expect("query")
                .len(),
            0,
            "creating closes the dialog"
        );
        app.query_one(&Query::by_role(AccessRole::Status))
            .expect("toast after creating");
        app.query_one(&Query::by_text("Project \"Demo\" created"))
            .expect("toast names the project");

        // The user menu opens from the header.
        app.click(Query::by_role(AccessRole::Button).name("User menu"))
            .expect("open user menu");
        app.advance_time(Duration::ZERO).expect("open frame");
        app.query_one(&Query::by_role(AccessRole::Menu))
            .expect("user menu open");
        app.query_one(&Query::by_role(AccessRole::MenuItem).name("Log out"))
            .expect("user menu item");
    }

    #[test]
    fn registry_app_shell_navigation_is_keyboard_operable() {
        let Some(mut app) = headless_app(view! {
            <div class="w-full">
                <app_shell::AppShell />
            </div>
        }) else {
            return;
        };
        let nav = |name: &str| Query::by_role(AccessRole::Button).name(name);
        // The nav entries are buttons with accessible names, and the active
        // entry exposes aria-current.
        let overview = app
            .query_one(&nav("Overview"))
            .expect("overview button")
            .node_id();
        assert_eq!(
            attr(&app, overview, "aria-current").as_deref(),
            Some("page")
        );
        assert_eq!(attr(&app, overview, "data-active").as_deref(), Some("true"));
        let projects = app
            .query_one(&nav("Projects"))
            .expect("projects button")
            .node_id();
        assert_eq!(attr(&app, projects, "aria-current"), None);
        assert_eq!(attr(&app, projects, "data-active"), None);

        // Tab reaches the nav entries.
        let mut reached = false;
        for _ in 0..16 {
            app.key("Tab").expect("tab");
            let Some(focused) = focused(&mut app) else {
                continue;
            };
            if focused.role == AccessRole::Button && focused.name.as_deref() == Some("Projects") {
                reached = true;
                break;
            }
        }
        assert!(reached, "Tab reaches the Projects nav entry");

        // Enter activates the focused entry and moves aria-current.
        app.key("Enter").expect("activate with Enter");
        app.advance_time(Duration::ZERO).expect("frame");
        app.query_one(&Query::by_role(AccessRole::Heading).name("Projects"))
            .expect("section title follows the nav entry");
        let projects = app
            .query_one(&nav("Projects"))
            .expect("projects button")
            .node_id();
        assert_eq!(
            attr(&app, projects, "aria-current").as_deref(),
            Some("page")
        );
        assert_eq!(attr(&app, projects, "data-active").as_deref(), Some("true"));
        let overview = app
            .query_one(&nav("Overview"))
            .expect("overview button")
            .node_id();
        assert_eq!(attr(&app, overview, "aria-current"), None);
        assert_eq!(attr(&app, overview, "data-active"), None);

        // Space activates the next entry as well.
        app.key("Tab").expect("tab to settings");
        let focused = focused(&mut app).expect("focused nav entry");
        assert_eq!(focused.name.as_deref(), Some("Settings"));
        app.key("Space").expect("activate with Space");
        app.advance_time(Duration::ZERO).expect("frame");
        app.query_one(&Query::by_role(AccessRole::Heading).name("Settings"))
            .expect("section title follows the nav entry");
        let settings = app
            .query_one(&nav("Settings"))
            .expect("settings button")
            .node_id();
        assert_eq!(
            attr(&app, settings, "aria-current").as_deref(),
            Some("page")
        );
        let projects = app
            .query_one(&nav("Projects"))
            .expect("projects button")
            .node_id();
        assert_eq!(attr(&app, projects, "aria-current"), None);
    }

    #[test]
    fn registry_app_shell_toggles_the_sidebar() {
        let Some(mut app) = headless_app(view! {
            <div class="w-full">
                <app_shell::AppShell />
            </div>
        }) else {
            return;
        };
        let shortcut = command_modifiers();
        let toggle = Query::by_role(AccessRole::Button).name("Toggle sidebar");
        let brand = Query::by_text("Acme Inc");
        let workspace = Query::by_role(AccessRole::ComboBox).name("Workspace");
        let expect = |app: &mut HeadlessApp, open: bool, step: &str| {
            app.advance_time(Duration::ZERO).expect("toggle frame");
            let shown = app.query(&brand).expect("query sidebar").len();
            assert_eq!(shown, usize::from(open), "{step}");
            let id = app.query_one(&toggle).expect("toggle stays").node_id();
            assert_eq!(app.access_map()[&id].expanded, Some(open), "{step}");
            app.query_one(&toggle).expect("toggle").bounds.origin.x
        };
        let open_x = expect(&mut app, true, "open at first");

        // The selected workspace survives hiding the sidebar.
        app.click(workspace.clone()).expect("open select");
        app.advance_time(Duration::ZERO).expect("open frame");
        app.click(Query::by_role(AccessRole::Option).name("Team"))
            .expect("pick team");
        app.advance_time(Duration::from_millis(500))
            .expect("select frame");

        app.click(toggle.clone()).expect("hide");
        let closed_x = expect(&mut app, false, "click hides the sidebar");
        assert!(
            (open_x - closed_x - 240.0).abs() < 1.0,
            "the content takes the space: {open_x} -> {closed_x}"
        );
        app.key("Enter").expect("show by keyboard");
        expect(&mut app, true, "Enter on the toggle shows the sidebar");
        app.query_one(&Query::by_text("Workspace: team"))
            .expect("workspace kept");

        // With the focus inside the sidebar the shortcut still works twice.
        app.click(Query::by_text("Settings"))
            .expect("focus a navigation item");
        app.key_with("b", shortcut).expect("shortcut");
        expect(&mut app, false, "shortcut hides the sidebar");
        app.key_with("b", shortcut).expect("shortcut");
        expect(&mut app, true, "shortcut shows the sidebar again");
        app.key("b").expect("plain key");
        expect(&mut app, true, "a plain b does nothing");
    }

    #[test]
    fn registry_app_shell_shortcut_is_app_wide_and_modal_blocked() {
        let Some(mut app) = headless_app(view! {
            <div class="w-full">
                <app_shell::AppShell />
            </div>
        }) else {
            return;
        };
        let shortcut = command_modifiers();
        let sidebar_mounted = |app: &HeadlessApp| {
            app.tree().nodes().any(|node| {
                node.classes()
                    .iter()
                    .any(|class| class.source().contains("w-60"))
            })
        };
        let shown = |app: &mut HeadlessApp| {
            app.advance_time(Duration::ZERO).expect("frame");
            sidebar_mounted(app)
        };
        assert!(shown(&mut app), "sidebar starts open");
        assert!(focused(&mut app).is_none(), "nothing is focused");

        // The shortcut is app-wide, not limited to focus inside the shell.
        app.key_with("b", shortcut).expect("shortcut");
        assert!(!shown(&mut app), "the shortcut hides without focus");
        assert_eq!(
            focused(&mut app).and_then(|element| element.name),
            Some(String::from("Toggle sidebar")),
            "hiding moves focus to the toggle"
        );
        app.key_with("b", shortcut).expect("shortcut");
        assert!(shown(&mut app), "the shortcut shows the sidebar again");

        // The modal new-project dialog blocks the app-wide shortcut.
        app.click(Query::by_role(AccessRole::Button).name("New project"))
            .expect("open dialog");
        app.advance_time(Duration::ZERO).expect("open frame");
        app.query_one(&Query::by_role(AccessRole::Dialog))
            .expect("dialog open");
        app.key_with("b", shortcut).expect("blocked shortcut");
        assert!(shown(&mut app), "the modal keeps the sidebar open");
        app.query_one(&Query::by_role(AccessRole::Dialog))
            .expect("dialog stays open");

        app.click(Query::by_role(AccessRole::Button).name("Cancel"))
            .expect("close dialog");
        app.advance_time(Duration::from_millis(500))
            .expect("close frame");
        app.key_with("b", shortcut).expect("shortcut after dialog");
        assert!(!shown(&mut app), "shortcut works after the dialog closes");
    }

    #[test]
    fn registry_toast_viewport_focuses_notifications_with_alt_t() {
        let queue = toast::Queue::new();
        queue.push(toast::ToastData::info("Saved"));
        let Some(mut app) = headless_app(view! {
            <div class="h-full w-full bg-background text-foreground">
                <toast::ToastProvider queue={queue}>
                    <button class="h-8 rounded-md border border-border px-3 text-sm">"Notify"</button>
                    <toast::ToastViewport />
                </toast::ToastProvider>
            </div>
        }) else {
            return;
        };
        app.advance_time(Duration::ZERO).expect("frame");
        app.query_one(&Query::by_role(AccessRole::Region).name("Notifications"))
            .expect("notification region");
        app.key_with("t", alt_modifiers()).expect("alt+t");
        app.advance_time(Duration::ZERO).expect("focus frame");
        let focused = focused(&mut app).expect("focused element");
        assert_eq!(
            focused.name.as_deref(),
            Some("Notifications"),
            "Alt+T focuses the notification region"
        );
    }

    #[test]
    fn registry_toast_shortcut_works_inside_a_modal_dialog() {
        let queue = toast::Queue::new();
        queue.push(toast::ToastData::info("Uploaded"));
        let dialog_open = signal(true);
        let Some(mut app) = headless_app(view! {
            <div class="h-full w-full bg-background text-foreground">
                <toast::ToastProvider queue={queue}>
                    <dialog::Dialog open={dialog_open}>
                        <dialog::DialogOverlay />
                        <dialog::DialogContent content={move || view! {
                            <>
                                <dialog::DialogHeader>
                                    <dialog::DialogTitle>"Modal"</dialog::DialogTitle>
                                    <dialog::DialogDescription>"A modal dialog."</dialog::DialogDescription>
                                </dialog::DialogHeader>
                                <button class="h-8 rounded-md border border-border px-3 text-sm">
                                    "Dialog action"
                                </button>
                            </>
                        }} />
                    </dialog::Dialog>
                    <toast::ToastViewport />
                </toast::ToastProvider>
            </div>
        }) else {
            return;
        };
        app.advance_time(Duration::ZERO).expect("open frame");
        app.query_one(&Query::by_role(AccessRole::Dialog))
            .expect("modal open");
        app.key_with("t", alt_modifiers()).expect("alt+t");
        app.advance_time(Duration::ZERO).expect("focus frame");
        assert_eq!(
            focused(&mut app).and_then(|element| element.name),
            Some(String::from("Notifications")),
            "Alt+T focuses notifications even while a modal is open"
        );
        app.query_one(&Query::by_role(AccessRole::Dialog))
            .expect("the modal stays open");
    }

    #[test]
    fn registry_overlay_text_meets_contrast_in_light_and_dark() {
        let mut failures = Vec::new();
        for dark in [false, true] {
            let mode = if dark { "dark" } else { "light" };
            let queue = toast::Queue::new();
            queue.push(toast::ToastData::info("Saved"));
            queue.push(toast::ToastData::error("Upload failed"));
            let Some(mut app) = headless_app(view! {
                <div class="bg-background p-4 text-foreground">
                    <dialog::Dialog open={true}>
                        <dialog::DialogOverlay />
                        <dialog::DialogContent content={move || view! {
                            <>
                                <dialog::DialogTitle>"Delete project"</dialog::DialogTitle>
                                <dialog::DialogDescription>
                                    "Cannot be undone."
                                </dialog::DialogDescription>
                            </>
                        }} />
                    </dialog::Dialog>
                    <dropdown_menu::DropdownMenu open={true}>
                        <dropdown_menu::DropdownMenuTrigger label="Open menu">
                            "Options"
                        </dropdown_menu::DropdownMenuTrigger>
                        <dropdown_menu::DropdownMenuContent>
                            <dropdown_menu::DropdownMenuLabel>
                                "Account"
                            </dropdown_menu::DropdownMenuLabel>
                            <dropdown_menu::DropdownMenuItem value="profile" label="Profile" />
                        </dropdown_menu::DropdownMenuContent>
                    </dropdown_menu::DropdownMenu>
                    <tooltip::TooltipProvider>
                        <tooltip::Tooltip open={true}>
                            <tooltip::TooltipTrigger label="Help">"Help"</tooltip::TooltipTrigger>
                            <tooltip::TooltipContent content={move || view! {
                                <span>"Opens the help panel"</span>
                            }} />
                        </tooltip::Tooltip>
                    </tooltip::TooltipProvider>
                    <toast::ToastProvider queue={queue.clone()}>
                        <toast::ToastViewport />
                    </toast::ToastProvider>
                </div>
            }) else {
                return;
            };
            if dark {
                app.set_dark_mode(true).expect("dark mode");
                app.advance_time(Duration::ZERO).expect("dark frame");
            }
            let page = token_color("background", dark);
            let node_style = |app: &HeadlessApp, id: NodeId| {
                app.tree().node(id).expect("node").computed_style().clone()
            };

            // Dialog box: foreground on background.
            let box_id = node_with_class(&app, "max-w-lg");
            let style = node_style(&app, box_id);
            check(
                &format!("{mode} dialog box text"),
                style.foreground,
                style.background_color,
                page,
                &mut failures,
            );
            let description = app
                .query_one(&Query::by_text("Cannot be undone."))
                .expect("dialog description");
            let style = node_style(&app, description.node_id());
            let box_bg = over(node_style(&app, box_id).background_color, page);
            check(
                &format!("{mode} dialog description"),
                style.foreground,
                style.background_color,
                box_bg,
                &mut failures,
            );

            // Menu panel: popover-foreground on popover, label in
            // muted-foreground on popover.
            let panel_id = node_with_class(&app, "bg-popover");
            let style = node_style(&app, panel_id);
            assert_eq!(
                style.background_color.to_u8(),
                token_rgba("popover", dark),
                "{mode} menu panel uses the popover token"
            );
            assert_eq!(
                style.foreground.to_u8(),
                token_rgba("popover-foreground", dark),
                "{mode} menu panel uses the popover-foreground token"
            );
            let panel_bg = over(style.background_color, page);
            check(
                &format!("{mode} menu item text"),
                style.foreground,
                style.background_color,
                page,
                &mut failures,
            );
            // The menu label inherits the panel foreground; it is
            // aria-hidden, so find it by its class instead of a query.
            let label_id = node_with_class(&app, "px-2 py-1.5 text-sm font-medium");
            let style = node_style(&app, label_id);
            assert_eq!(
                style.foreground.to_u8(),
                token_rgba("popover-foreground", dark),
                "{mode} menu label inherits the panel foreground"
            );
            check(
                &format!("{mode} menu label"),
                style.foreground,
                style.background_color,
                panel_bg,
                &mut failures,
            );

            // Tooltip: background on foreground.
            let tooltip = app
                .query_one(&Query::by_role(AccessRole::Tooltip))
                .expect("tooltip");
            let style = node_style(&app, tooltip.node_id());
            assert_eq!(
                style.background_color.to_u8(),
                token_rgba("foreground", dark),
                "{mode} tooltip uses the foreground token"
            );
            check(
                &format!("{mode} tooltip text"),
                style.foreground,
                style.background_color,
                page,
                &mut failures,
            );

            // Toasts: popover-foreground on popover for every kind.
            let status = app
                .query_one(&Query::by_role(AccessRole::Status))
                .expect("info toast");
            let style = node_style(&app, status.node_id());
            check(
                &format!("{mode} info toast text"),
                style.foreground,
                style.background_color,
                page,
                &mut failures,
            );
            let alert = app
                .query_one(&Query::by_role(AccessRole::Alert))
                .expect("error toast");
            let style = node_style(&app, alert.node_id());
            assert_eq!(
                style.background_color.to_u8(),
                token_rgba("popover", dark),
                "{mode} error toast uses the popover token"
            );
            assert_eq!(
                style.foreground.to_u8(),
                token_rgba("popover-foreground", dark),
                "{mode} error toast uses the popover-foreground token"
            );
            check(
                &format!("{mode} error toast text"),
                style.foreground,
                style.background_color,
                page,
                &mut failures,
            );
        }
        assert!(
            failures.is_empty(),
            "contrast below 4.5:1:\n{}",
            failures.join("\n")
        );
    }

    #[test]
    fn registry_tooltip_arrow_points_at_the_trigger() {
        let Some(mut app) = headless_app(view! {
            <div class="flex items-center justify-center bg-background p-20 text-foreground">
                <tooltip::Tooltip open={true}>
                    <tooltip::TooltipTrigger label="Help">"Help"</tooltip::TooltipTrigger>
                    <tooltip::TooltipContent content={move || view! {
                        <span>"Opens the help panel"</span>
                    }} />
                </tooltip::Tooltip>
            </div>
        }) else {
            return;
        };
        app.advance_time(Duration::from_millis(500))
            .expect("opened");
        let trigger = named_bounds(&mut app, AccessRole::Button, "Help");
        let content = app
            .query_one(&Query::by_role(AccessRole::Tooltip))
            .expect("tooltip")
            .bounds;
        let arrow = bounds_with_attr(&app, "data-popper-arrow");
        assert_eq!(trigger.top() - content.bottom(), 10.0);
        assert!((arrow.center().x - trigger.center().x).abs() < 0.5);
        assert!((arrow.bottom() - content.bottom()).abs() < 0.5);
    }

    #[test]
    fn registry_additional_shadcn_components_mount_and_interact() {
        let mut tree = UiTree::new();
        let root = tree.mount_view(view! {
            <div class="flex flex-col gap-4 bg-background p-4 text-foreground">
                {badge::default()}
                {label::default()}
                {separator::default()}
                {checkbox::default()}
                {radio_group::default()}
                {slider::default()}
                {textarea::default()}
                {alert_dialog::default()}
                {popover::default()}
                {context_menu::default()}
                {combobox::default()}
                {scroll_area::default()}
            </div>
        });
        assert!(tree.node(root).is_some());

        // Interactive headless verification for checkbox, radio group, slider, and popover.
        let checked = signal(checkbox::CheckState::Unchecked);
        let density = signal(String::from("default"));
        let volume = signal(slider::SliderValue::Single(40.0));
        let Some(mut app) = headless_app(view! {
            <div class="flex flex-col gap-4 bg-background p-4 text-foreground">
                <checkbox::Checkbox
                    label="Accept terms"
                    checked={checked}
                    on:change={move |next: checkbox::CheckState| checked.set(next)}
                />
                <radio_group::RadioGroup
                    label="Density"
                    value={density}
                    on:change={move |next: String| density.set(next)}
                >
                    <radio_group::RadioGroupItem value="default" label="Default" />
                    <radio_group::RadioGroupItem value="compact" label="Compact" />
                </radio_group::RadioGroup>
                <slider::Slider
                    label="Volume"
                    value={volume}
                    on:change={move |next: slider::SliderValue| volume.set(next)}
                />
                {popover::default()}
                {alert_dialog::default()}
                {combobox::default()}
            </div>
        }) else {
            return;
        };

        app.click(Query::by_role(AccessRole::Checkbox).name("Accept terms"))
            .expect("toggle checkbox");
        assert_eq!(checked.get(), checkbox::CheckState::Checked);

        app.click(Query::by_role(AccessRole::Radio).name("Compact"))
            .expect("pick radio");
        assert_eq!(density.get(), "compact");

        app.click(Query::by_name("Volume")).expect("focus slider");
        app.key("ArrowRight").expect("step slider");
        assert_eq!(volume.get().thumb(0), 41.0);

        app.click(Query::by_role(AccessRole::Button).name("Open popover"))
            .expect("open popover");
        app.advance_time(Duration::ZERO).expect("popover frame");
        app.query_one(&Query::by_text("Dimensions"))
            .expect("popover body visible");
        app.key("Escape").expect("close popover");
        app.advance_time(Duration::from_millis(500))
            .expect("settle popover");
    }

    fn move_to(app: &mut HeadlessApp, point: Point) {
        app.pointer_event(PointerPhase::Move, point, None, PointerKind::Mouse)
            .expect("move pointer");
    }

    fn named_bounds(app: &mut HeadlessApp, role: AccessRole, name: &str) -> Rect {
        app.query_one(&Query::by_role(role).name(name))
            .unwrap_or_else(|error| panic!("{name}: {error}"))
            .bounds
    }

    fn is_highlighted(app: &mut HeadlessApp, role: AccessRole, name: &str) -> bool {
        let node = app
            .query_one(&Query::by_role(role).name(name))
            .unwrap_or_else(|error| panic!("{name}: {error}"))
            .node_id();
        attr(app, node, "data-highlighted").as_deref() == Some("true")
    }

    #[test]
    fn registry_dropdown_submenu_survives_a_diagonal_pointer_path() {
        let Some(mut app) = headless_app(view! {
            <div class="p-4">
                <dropdown_menu::DropdownMenu>
                    <dropdown_menu::DropdownMenuTrigger label="Open menu">
                        "Options"
                    </dropdown_menu::DropdownMenuTrigger>
                    <dropdown_menu::DropdownMenuContent>
                        <dropdown_menu::DropdownMenuSub>
                            <dropdown_menu::DropdownMenuSubTrigger label="More">
                                "More"
                            </dropdown_menu::DropdownMenuSubTrigger>
                            <dropdown_menu::DropdownMenuSubContent>
                                <dropdown_menu::DropdownMenuItem value="one" label="One" />
                                <dropdown_menu::DropdownMenuItem value="two" label="Two" />
                                <dropdown_menu::DropdownMenuItem value="three" label="Three" />
                            </dropdown_menu::DropdownMenuSubContent>
                        </dropdown_menu::DropdownMenuSub>
                        <dropdown_menu::DropdownMenuItem value="copy" label="Copy" />
                        <dropdown_menu::DropdownMenuItem value="paste" label="Paste" />
                    </dropdown_menu::DropdownMenuContent>
                </dropdown_menu::DropdownMenu>
            </div>
        }) else {
            return;
        };
        let item = AccessRole::MenuItem;
        app.click(Query::by_role(AccessRole::Button).name("Open menu"))
            .expect("open menu");
        app.advance_time(Duration::from_millis(200))
            .expect("menu opened");
        let more = named_bounds(&mut app, item, "More");
        let copy = named_bounds(&mut app, item, "Copy");
        let paste = named_bounds(&mut app, item, "Paste");
        let start = Point::new(more.right() - 30.0, more.bottom() - 2.0);

        move_to(&mut app, start);
        app.advance_time(Duration::from_millis(150))
            .expect("open submenu");
        app.advance_time(Duration::from_millis(200))
            .expect("submenu opened");
        let two = named_bounds(&mut app, item, "Two");
        assert!(two.left() > copy.right(), "the submenu opens to the right");

        // Diagonally across "Copy" to "Two": the submenu stays, and "Copy"
        // does not flash up on the way.
        let end = Point::new(two.left() + 8.0, two.center().y);
        for step in 1..=10 {
            let t = step as f32 / 10.0;
            let point = Point::new(
                start.x + (end.x - start.x) * t,
                start.y + (end.y - start.y) * t,
            );
            move_to(&mut app, point);
            app.advance_time(Duration::from_millis(10)).expect("step");
            assert!(!is_highlighted(&mut app, item, "Copy"), "step {step}");
        }
        app.advance_time(Duration::from_millis(500)).expect("rest");
        assert!(is_highlighted(&mut app, item, "Two"));
        assert!(is_highlighted(&mut app, item, "More"));

        // Back to a sibling: the submenu closes at once.
        move_to(&mut app, paste.center());
        app.advance_time(Duration::ZERO).expect("sibling frame");
        assert!(is_highlighted(&mut app, item, "Paste"));
        assert!(!is_highlighted(&mut app, item, "More"));
        assert!(
            app.query_one(&Query::by_role(item).name("Two")).is_err(),
            "the submenu is closed"
        );

        // Resting on a sibling inside the path hands the highlight over when
        // the submenu closes.
        move_to(&mut app, start);
        app.advance_time(Duration::from_millis(150))
            .expect("reopen submenu");
        move_to(&mut app, Point::new(start.x + 8.0, copy.top() + 2.0));
        assert!(!is_highlighted(&mut app, item, "Copy"));
        app.advance_time(Duration::from_millis(350)).expect("close");
        app.advance_time(Duration::ZERO).expect("closed frame");
        assert!(is_highlighted(&mut app, item, "Copy"));
        assert!(app.query_one(&Query::by_role(item).name("Two")).is_err());
    }

    fn background(app: &HeadlessApp, node: NodeId) -> Rgba {
        app.tree()
            .node(node)
            .expect("node")
            .computed_style()
            .background_color
    }

    #[test]
    fn registry_list_highlights_switch_without_a_trailing_fade() {
        let Some(mut app) = headless_app(view! {
            <div class="flex flex-col gap-4 bg-background p-4 text-foreground">
                {combobox::default()}
            </div>
        }) else {
            return;
        };
        app.click(Query::by_role(AccessRole::ComboBox))
            .expect("open combobox");
        app.advance_time(Duration::ZERO).expect("open frame");
        let option = AccessRole::Option;
        let names = ["Berlin", "Bremen", "Hamburg", "Leipzig", "Munich"];
        // Let the field's own hover transition end before watching the list.
        let first = named_bounds(&mut app, option, "Berlin").center();
        move_to(&mut app, first);
        app.advance_time(Duration::from_millis(500))
            .expect("settle");
        app.advance_time(Duration::ZERO).expect("settled frame");
        for name in names.iter().chain(names.iter().rev()) {
            let center = named_bounds(&mut app, option, name).center();
            move_to(&mut app, center);
            app.advance_time(Duration::from_millis(8)).expect("frame");
            assert!(app.animations_idle(), "{name} must switch at once");
            for other in names {
                let node = app
                    .query_one(&Query::by_role(option).name(other))
                    .expect("option")
                    .node_id();
                assert_eq!(
                    background(&app, node).a > 0.0,
                    other == *name,
                    "{other} while hovering {name}"
                );
            }
        }
    }

    #[test]
    fn registry_combobox_shows_every_option_when_it_opens_again() {
        let Some(mut app) = headless_app(view! {
            <div class="bg-background p-4 text-foreground">{combobox::default()}</div>
        }) else {
            return;
        };
        let options = |app: &mut HeadlessApp| {
            app.advance_time(Duration::from_secs(1)).expect("settle");
            app.query(&Query::by_role(AccessRole::Option))
                .expect("options")
                .len()
        };
        let field = Query::by_role(AccessRole::ComboBox);
        app.click(field.clone()).expect("open combobox");
        assert_eq!(options(&mut app), 5);
        app.type_text("br").expect("filter");
        assert_eq!(options(&mut app), 1);
        app.key("ArrowDown").expect("highlight Bremen");
        app.key("Enter").expect("commit");
        assert_eq!(options(&mut app), 0, "closed after the choice");
        let value = app.query_one(&field).expect("field").value;
        assert_eq!(value.as_deref(), Some("Bremen"));

        app.click(Query::by_name("Show options"))
            .expect("open again");
        assert_eq!(options(&mut app), 5, "the choice is no filter");
        app.type_text("xyz").expect("no match");
        assert_eq!(options(&mut app), 0);
        app.query_one(&Query::by_text("No city found."))
            .expect("empty message");
    }

    #[test]
    fn registry_combobox_keeps_the_highlight_when_filtering_moves_the_list() {
        let Some(mut app) = headless_app(view! {
            <div class="flex flex-col gap-4 bg-background p-4 text-foreground">
                {combobox::default()}
            </div>
        }) else {
            return;
        };
        let option = AccessRole::Option;
        app.click(Query::by_role(AccessRole::ComboBox))
            .expect("open combobox");
        app.type_text("br").expect("filter");
        app.advance_time(Duration::ZERO).expect("filtered frame");
        let bremen = named_bounds(&mut app, option, "Bremen");
        move_to(&mut app, bremen.center());
        assert!(is_highlighted(&mut app, option, "Bremen"));

        // The shorter text brings Berlin back, which lands under the pointer.
        app.key("Backspace").expect("widen the filter");
        app.advance_time(Duration::ZERO).expect("widened frame");
        let berlin = named_bounds(&mut app, option, "Berlin");
        assert!(berlin.contains(bremen.center()), "Berlin took the place");
        assert!(
            is_highlighted(&mut app, option, "Bremen"),
            "only a pointer move may move the highlight"
        );
    }

    /// Whether the option subtree shows the selection checkmark.
    fn option_has_checkmark(app: &HeadlessApp, option: NodeId) -> bool {
        let mut stack = vec![option];
        while let Some(id) = stack.pop() {
            let Some(node) = app.tree().node(id) else {
                continue;
            };
            if let rui::tree::NodeKind::Svg { markup } = node.kind()
                && markup.get().contains("M20 6 9 17l-5-5")
            {
                return true;
            }
            stack.extend(node.children());
        }
        false
    }

    /// `(aria-selected, checkmark)` of the named option.
    fn option_selection(app: &mut HeadlessApp, name: &str) -> (bool, bool) {
        let node = app
            .query_one(&Query::by_role(AccessRole::Option).name(name))
            .expect("option")
            .node_id();
        (
            attr(app, node, "aria-selected").as_deref() == Some("true"),
            option_has_checkmark(app, node),
        )
    }

    #[test]
    fn registry_combobox_checkmark_follows_a_controlled_value() {
        let value = signal(String::from("Bremen"));
        let forward = value;
        let Some(mut app) = headless_app(view! {
            <div class="bg-background p-4 text-foreground">
                <combobox::Combobox
                    value={value}
                    on_value_change={move |next: String| forward.set(next)}
                >
                    <combobox::ComboboxInput label="City" placeholder="Select city..." />
                    <combobox::ComboboxContent>
                        <combobox::ComboboxItem value="berlin" label="Berlin" />
                        <combobox::ComboboxItem value="bremen" label="Bremen" />
                        <combobox::ComboboxItem value="hamburg" label="Hamburg" />
                    </combobox::ComboboxContent>
                </combobox::Combobox>
            </div>
        }) else {
            return;
        };
        app.click(Query::by_role(AccessRole::ComboBox))
            .expect("open combobox");
        app.advance_time(Duration::from_secs(1))
            .expect("open frame");
        assert_eq!(
            option_selection(&mut app, "Bremen"),
            (true, true),
            "the controlled value shows the checkmark like aria-selected"
        );
        assert_eq!(option_selection(&mut app, "Berlin"), (false, false));
        assert_eq!(option_selection(&mut app, "Hamburg"), (false, false));

        // Clearing the text clears the checkmark exactly when aria-selected
        // clears; the options stay visible while the text matches them.
        for _ in 0.."Bremen".len() {
            app.key("Backspace").expect("clear the text");
        }
        app.advance_time(Duration::ZERO).expect("cleared frame");
        for name in ["Bremen", "Berlin", "Hamburg"] {
            assert_eq!(
                option_selection(&mut app, name),
                (false, false),
                "{name} with an empty value"
            );
        }
        app.type_text("B").expect("type a partial match");
        app.advance_time(Duration::ZERO).expect("typed frame");
        assert_eq!(option_selection(&mut app, "Berlin"), (false, false));
        assert_eq!(option_selection(&mut app, "Bremen"), (false, false));
    }

    #[test]
    fn registry_combobox_checkmark_tracks_default_value_and_selection() {
        let Some(mut app) = headless_app(view! {
            <div class="bg-background p-4 text-foreground">
                <combobox::Combobox value="Bremen">
                    <combobox::ComboboxInput label="City" placeholder="Select city..." />
                    <combobox::ComboboxContent>
                        <combobox::ComboboxItem value="berlin" label="Berlin" />
                        <combobox::ComboboxItem value="bremen" label="Bremen" />
                    </combobox::ComboboxContent>
                </combobox::Combobox>
            </div>
        }) else {
            return;
        };
        app.click(Query::by_role(AccessRole::ComboBox))
            .expect("open combobox");
        app.advance_time(Duration::from_secs(1))
            .expect("open frame");
        assert_eq!(
            option_selection(&mut app, "Bremen"),
            (true, true),
            "the default value shows the checkmark like aria-selected"
        );
        assert_eq!(option_selection(&mut app, "Berlin"), (false, false));

        // Committing another option moves the checkmark with aria-selected.
        app.click(Query::by_role(AccessRole::Option).name("Berlin"))
            .expect("choose Berlin");
        app.advance_time(Duration::ZERO).expect("committed frame");
        app.click(Query::by_role(AccessRole::ComboBox))
            .expect("reopen combobox");
        app.advance_time(Duration::from_secs(1))
            .expect("reopen frame");
        assert_eq!(option_selection(&mut app, "Berlin"), (true, true));
        assert_eq!(option_selection(&mut app, "Bremen"), (false, false));

        // Editing the text away from the committed label clears the
        // checkmark together with aria-selected instead of leaving it on the
        // last chosen option.
        for _ in 0.."Berlin".len() {
            app.key("Backspace").expect("clear the text");
        }
        app.advance_time(Duration::ZERO).expect("cleared frame");
        assert_eq!(option_selection(&mut app, "Berlin"), (false, false));
        assert_eq!(option_selection(&mut app, "Bremen"), (false, false));
        app.type_text("B").expect("type a partial match");
        app.advance_time(Duration::ZERO).expect("typed frame");
        assert_eq!(option_selection(&mut app, "Berlin"), (false, false));
        assert_eq!(option_selection(&mut app, "Bremen"), (false, false));
    }

    fn sized_app(height: f32, root: impl View) -> Option<HeadlessApp> {
        match HeadlessApp::new(rui::Size::new(640.0, height), 1.0, root) {
            Ok(app) => Some(app),
            Err(error) => {
                if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some()
                {
                    panic!("registry fixture headless test requires a wgpu adapter: {error}");
                }
                eprintln!("skipping headless test: {error}");
                None
            }
        }
    }

    fn bounds(app: &mut HeadlessApp, role: AccessRole, name: &str) -> Rect {
        app.query_one(&Query::by_role(role).name(name))
            .unwrap_or_else(|error| panic!("{name}: {error}"))
            .bounds
    }

    /// Visible rectangle of the scrolling part.
    fn body_rect(app: &HeadlessApp) -> Rect {
        bounds_with_attr(app, "data-scroll-area-viewport")
    }

    fn body_offset(app: &HeadlessApp) -> f32 {
        let body = app
            .tree()
            .nodes()
            .find(|node| attr(app, node.id(), "data-scroll-area-viewport").is_some())
            .expect("body")
            .id();
        app.tree().scroll_offset(body).y
    }

    #[test]
    fn registry_dialog_body_scrolls_between_header_and_footer_at_every_height() {
        for height in [260.0, 360.0, 480.0, 720.0] {
            let Some(mut app) = sized_app(height, dialog::scrollable()) else {
                return;
            };
            app.click(Query::by_name("Read terms")).expect("open");
            app.advance_time(Duration::from_secs(1)).expect("settle");

            let panel = app
                .tree()
                .node(node_with_class(&app, "sm:max-w-lg"))
                .expect("box")
                .bounds();
            assert!(panel.origin.y >= 16.0, "{height}: {panel:?}");
            assert!(
                panel.origin.y + panel.size.height <= height - 16.0,
                "{height}: {panel:?}"
            );
            let title = bounds(&mut app, AccessRole::Heading, "Terms of service");
            let accept = bounds(&mut app, AccessRole::Button, "Accept");
            let body = body_rect(&app);
            assert!(body.size.height >= 64.0, "{height}: {body:?}");
            assert!(title.origin.y >= panel.origin.y, "{height}");
            assert!(title.origin.y + title.size.height <= body.origin.y);
            assert!(body.origin.y + body.size.height <= accept.origin.y);
            assert!(
                accept.origin.y + accept.size.height <= panel.origin.y + panel.size.height,
                "{height}: the footer is visible"
            );
            let thumb = bounds_with_attr(&app, "data-scroll-area-thumb");
            assert!(thumb.size.height > 0.0, "{height}: the thumb is visible");

            // The body is a named tab stop and takes the scrolling keys.
            for _ in 0..6 {
                if focused(&mut app)
                    .and_then(|element| element.name)
                    .as_deref()
                    == Some("Terms of service")
                {
                    break;
                }
                app.key("Tab").expect("tab");
            }
            assert_eq!(
                focused(&mut app)
                    .and_then(|element| element.name)
                    .as_deref(),
                Some("Terms of service")
            );
            app.key("ArrowDown").expect("arrow");
            assert_eq!(body_offset(&app), 40.0, "{height}");
            app.key("PageDown").expect("page");
            assert!(body_offset(&app) > 40.0, "{height}");
            app.key("End").expect("end");
            let end = body_offset(&app);
            app.key("PageDown").expect("page at the end");
            assert_eq!(body_offset(&app), end, "{height}");
            app.key("Home").expect("home");
            assert_eq!(body_offset(&app), 0.0, "{height}");

            assert_eq!(
                bounds(&mut app, AccessRole::Heading, "Terms of service"),
                title,
                "{height}: the header stays"
            );
            assert_eq!(bounds(&mut app, AccessRole::Button, "Accept"), accept);
        }
    }

    #[test]
    fn registry_dialog_body_scrolls_the_focused_field_into_view() {
        let open = signal(true);
        let view = view! {
            <dialog::Dialog open={open} on_open_change={move |next: bool| open.set(next)}>
                <dialog::DialogOverlay />
                <dialog::DialogContent content={|| view! {
                    <>
                        <dialog::DialogHeader>
                            <dialog::DialogTitle>"Address"</dialog::DialogTitle>
                        </dialog::DialogHeader>
                        <dialog::DialogBody>
                            <div class="flex flex-col gap-4">
                                <For each={(1..=12).collect::<Vec<u32>>()} key={|field: &u32| *field}>
                                    <input::Input label={format!("Field {item}")} />
                                </For>
                            </div>
                        </dialog::DialogBody>
                        <dialog::DialogFooter>
                            <dialog::DialogClose label="Save">"Save"</dialog::DialogClose>
                        </dialog::DialogFooter>
                    </>
                }} />
            </dialog::Dialog>
        };
        let Some(mut app) = sized_app(320.0, view) else {
            return;
        };
        app.advance_time(Duration::from_secs(1)).expect("settle");
        assert_eq!(
            focused(&mut app)
                .and_then(|element| element.name)
                .as_deref(),
            Some("Field 1"),
            "a form still starts in its first field"
        );
        for field in 2..=12 {
            app.key("Tab").expect("tab");
            app.advance_time(Duration::ZERO).expect("frame");
            let name = format!("Field {field}");
            let element = focused(&mut app).expect("focused field");
            assert_eq!(element.name.as_deref(), Some(name.as_str()));
            let body = body_rect(&app);
            let field = element.bounds;
            assert!(
                field.origin.y >= body.origin.y - 0.5
                    && field.origin.y + field.size.height <= body.origin.y + body.size.height + 0.5,
                "{name}: {field:?} in {body:?}"
            );
        }
        assert!(body_offset(&app) > 0.0);
    }

    #[test]
    fn registry_dialog_body_with_short_content_does_not_scroll() {
        let open = signal(true);
        let view = view! {
            <dialog::Dialog open={open} on_open_change={move |next: bool| open.set(next)}>
                <dialog::DialogOverlay />
                <dialog::DialogContent content={|| view! {
                    <>
                        <dialog::DialogTitle>"Short"</dialog::DialogTitle>
                        <dialog::DialogBody><div class="h-24" /></dialog::DialogBody>
                        <dialog::DialogFooter>
                            <dialog::DialogClose label="Save">"Save"</dialog::DialogClose>
                        </dialog::DialogFooter>
                    </>
                }} />
            </dialog::Dialog>
        };
        let Some(mut app) = sized_app(480.0, view) else {
            return;
        };
        app.advance_time(Duration::from_secs(1)).expect("settle");
        assert_eq!(body_rect(&app).size.height, 96.0);
        let body = app
            .query_one(&Query::by_role(AccessRole::Group).name("Dialog content"))
            .expect("body")
            .node_id();
        assert_eq!(attr(&app, body, "tabindex"), None);
    }

    #[test]
    fn registry_toast_actions_work_with_the_keyboard() {
        let queue = toast::Queue::new();
        let undone = Rc::new(Cell::new(0_u32));
        let count = undone.clone();
        queue.push(
            toast::ToastData::success("Thread archived")
                .cancel("Keep open", |event| event.prevent_dismiss())
                .action("Undo", move |_| count.set(count.get() + 1)),
        );
        let Some(mut app) = headless_app(view! {
            <toast::ToastProvider queue={queue.clone()}>
                <toast::ToastViewport />
            </toast::ToastProvider>
        }) else {
            return;
        };
        app.advance_time(Duration::from_millis(500))
            .expect("slide in");
        app.key("Tab").expect("cancel");
        app.key("Enter").expect("keep open");
        assert_eq!(queue.len(), 1);
        app.key("Tab").expect("action");
        assert_eq!(
            focused(&mut app)
                .and_then(|element| element.name)
                .as_deref(),
            Some("Undo")
        );
        app.key("Enter").expect("undo");
        assert_eq!((undone.get(), queue.len()), (1, 0));
    }

    #[test]
    fn registry_toast_spins_while_loading_and_changes_its_icon() {
        let queue = toast::Queue::new();
        queue.push(toast::ToastData::loading("Uploading").id(1));
        let mut tree = UiTree::new();
        tree.mount_view(view! {
            <toast::ToastProvider queue={queue.clone()}>
                <toast::ToastViewport />
            </toast::ToastProvider>
        });
        let spinner = class_sources(&tree)
            .into_iter()
            .find(|source| source.contains("animate-spin"))
            .expect("spinner");
        assert!(spinner.contains("motion-reduce:animate-none"));

        let Some(mut app) = headless_app(view! {
            <toast::ToastProvider queue={queue.clone()}>
                <toast::ToastViewport />
            </toast::ToastProvider>
        }) else {
            return;
        };
        app.advance_time(Duration::from_secs(60)).expect("wait");
        assert!(queue.update(1, toast::ToastData::success("Uploaded")));
        app.advance_time(Duration::ZERO).expect("update");
        app.query_one(&Query::by_text("Uploaded")).expect("title");
        assert!(
            !app_class_sources(&app)
                .iter()
                .any(|source| source.contains("animate-spin"))
        );
        app.advance_time(Duration::from_secs(5)).expect("timeout");
        assert!(queue.is_empty());
    }

    #[test]
    fn registry_toast_kinds_and_buttons_meet_contrast_in_light_and_dark() {
        let mut failures = Vec::new();
        for dark in [false, true] {
            let mode = if dark { "dark" } else { "light" };
            for toast in [
                toast::ToastData::info("Title"),
                toast::ToastData::success("Title"),
                toast::ToastData::warning("Title"),
                toast::ToastData::error("Title"),
                toast::ToastData::loading("Title"),
            ] {
                let kind = toast.kind.as_str();
                let queue = toast::Queue::new();
                queue.push(
                    toast
                        .id(1)
                        .description("Description")
                        .cancel("Cancel", |_| {})
                        .action("Action", |_| {}),
                );
                let Some(mut app) = headless_app(view! {
                    <toast::ToastProvider queue={queue}><toast::ToastViewport /></toast::ToastProvider>
                }) else {
                    return;
                };
                app.set_dark_mode(dark).expect("mode");
                app.advance_time(Duration::from_secs(1)).expect("settle");
                let surface = over(
                    token_color("popover", dark),
                    token_color("background", dark),
                );
                for part in ["", "-title", "-description", "-cancel", "-action", "-close"] {
                    let node = app
                        .query_one(&Query::by_test_id(format!("toast-1{part}")))
                        .expect("toast part")
                        .node_id();
                    let style = app.tree().node(node).expect("node").computed_style();
                    check(
                        &format!("{mode} {kind} toast{part}"),
                        style.foreground,
                        style.background_color,
                        surface,
                        &mut failures,
                    );
                }
            }
        }
        assert!(
            failures.is_empty(),
            "contrast below 4.5:1:\n{}",
            failures.join("\n")
        );
    }

    #[test]
    fn registry_kbd_shows_its_keys_and_merges_classes() {
        let Some(mut app) = headless_app(view! {
            <kbd::KbdGroup>
                <kbd::Kbd>"Ctrl"</kbd::Kbd>
                <kbd::Kbd class="h-8">"B"</kbd::Kbd>
            </kbd::KbdGroup>
        }) else {
            return;
        };
        let ctrl = app.query_one(&Query::by_text("Ctrl")).expect("Ctrl").bounds;
        let key = app.query_one(&Query::by_text("B")).expect("B").bounds;
        assert!(ctrl.origin.x + ctrl.size.width < key.origin.x);
        let heights: Vec<f32> = app
            .tree()
            .nodes()
            .filter(|node| {
                node.classes()
                    .iter()
                    .any(|class| class.source().contains("min-w-5"))
            })
            .map(|node| node.bounds().size.height)
            .collect();
        assert_eq!(heights, [20.0, 32.0]);
    }

    #[test]
    fn registry_shortcuts_render_platform_labels_and_keep_children() {
        let shortcut = Shortcut::parse("CmdOrCtrl+Shift+P").expect("valid shortcut");
        let label = shortcut.label();
        let spoken = shortcut.spoken_label();
        let parts = shortcut.parts();
        let Some(mut app) = headless_app(view! {
            <div class="flex flex-col gap-2">
                <kbd::Kbd shortcut={shortcut} />
                <kbd::KbdGroup shortcut={shortcut} />
                <kbd::Kbd>"Esc"</kbd::Kbd>
                <dropdown_menu::DropdownMenuShortcut shortcut={shortcut} />
                <context_menu::ContextMenuShortcut shortcut={shortcut} />
                <command::CommandShortcut shortcut={shortcut} />
                <dropdown_menu::DropdownMenuShortcut>"Ctrl+Q"</dropdown_menu::DropdownMenuShortcut>
                <context_menu::ContextMenuShortcut>"Ctrl+["</context_menu::ContextMenuShortcut>
                <command::CommandShortcut>"Ctrl+O"</command::CommandShortcut>
            </div>
        }) else {
            return;
        };
        app.advance_time(Duration::ZERO).expect("frame");
        let labels = app
            .query(&Query::by_text(&label))
            .expect("shortcut labels")
            .len();
        assert_eq!(
            labels, 4,
            "Kbd and the three menu shortcut parts show {label}"
        );
        for part in &parts {
            app.query_one(&Query::by_text(part))
                .unwrap_or_else(|error| panic!("missing shortcut part {part:?}: {error}"));
        }
        for child in ["Esc", "Ctrl+Q", "Ctrl+[", "Ctrl+O"] {
            app.query_one(&Query::by_text(child))
                .unwrap_or_else(|error| panic!("missing child key {child:?}: {error}"));
        }
        let spoken_count = app
            .tree()
            .nodes()
            .filter(|node| node.label().as_deref() == Some(spoken.as_str()))
            .count();
        assert_eq!(
            spoken_count, 5,
            "Kbd, KbdGroup and the three menu shortcuts expose the spoken label {spoken:?}"
        );
    }

    #[test]
    fn registry_spinner_is_a_named_status_and_stays_visible_without_motion() {
        let Some(mut app) = headless_app(view! {
            <div class="flex gap-2">
                <spinner::Spinner />
                <spinner::Spinner label="Saving" class="size-6" />
            </div>
        }) else {
            return;
        };
        let status = |name| Query::by_role(AccessRole::Status).name(name);
        app.query_one(&status("Loading")).expect("default label");
        let saving = app.query_one(&status("Saving")).expect("own label");
        assert_eq!(saving.bounds.size, rui::Size::new(24.0, 24.0));
        let first = app.screenshot().expect("first frame");
        app.advance_time(Duration::from_millis(250)).expect("turn");
        assert_ne!(first.data, app.screenshot().expect("turned").data);

        app.tree_mut().set_reduced_motion(true);
        app.advance_time(Duration::from_millis(16)).expect("settle");
        let still = app.screenshot().expect("still");
        assert!(
            still
                .data
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel != &still.data[..4]),
            "the ring must stay visible"
        );
        app.advance_time(Duration::from_millis(250)).expect("wait");
        assert_eq!(still.data, app.screenshot().expect("later").data);
        app.query_one(&status("Saving")).expect("still announced");
    }

    #[test]
    fn registry_skeleton_is_hidden_from_accessibility() {
        let Some(app) = headless_app(view! {
            <div class="flex"><skeleton::Skeleton class="h-4 w-40" /></div>
        }) else {
            return;
        };
        let node = node_with_class(&app, "animate-pulse");
        let size = app.tree().node(node).expect("skeleton").bounds().size;
        assert_eq!(size, rui::Size::new(160.0, 16.0));
        assert!(!app.access_map().contains_key(&node));
    }

    #[test]
    fn registry_progress_publishes_and_sanitizes_its_value() {
        let value = signal(40.0_f64);
        let max = signal(200.0_f64);
        let indeterminate = signal(false);
        let Some(mut app) = headless_app(view! {
            <div class="w-80">
                <progress::Progress
                    label="Upload"
                    value={value}
                    max={max}
                    indeterminate={indeterminate}
                />
            </div>
        }) else {
            return;
        };
        let bar = Query::by_role(AccessRole::ProgressIndicator).name("Upload");
        // (value, max, indeterminate) -> (published value, published maximum)
        let cases = [
            ((40.0, 200.0, false), (Some(40.0), 200.0)),
            ((500.0, 200.0, false), (Some(200.0), 200.0)),
            ((-5.0, 200.0, false), (Some(0.0), 200.0)),
            ((f64::NAN, 200.0, false), (None, 200.0)),
            ((f64::INFINITY, 200.0, false), (None, 200.0)),
            ((50.0, 0.0, false), (Some(50.0), 100.0)),
            ((50.0, f64::NAN, false), (Some(50.0), 100.0)),
            ((50.0, -1.0, false), (Some(50.0), 100.0)),
            ((50.0, 100.0, true), (None, 100.0)),
            ((25.0, 100.0, false), (Some(25.0), 100.0)),
        ];
        for (input, (now, top)) in cases {
            value.set(input.0);
            max.set(input.1);
            indeterminate.set(input.2);
            app.advance_time(Duration::from_secs(1)).expect("settle");
            let id = app.query_one(&bar).expect("bar").node_id();
            let access = &app.access_map()[&id];
            assert_eq!(access.numeric_value, now, "{input:?}");
            assert_eq!(access.min_numeric_value, Some(0.0), "{input:?}");
            assert_eq!(access.max_numeric_value, Some(top), "{input:?}");

            let state = match now {
                None => "indeterminate",
                Some(now) if now >= top => "complete",
                Some(_) => "loading",
            };
            assert_eq!(attr(&app, id, "data-state").as_deref(), Some(state));
            let indicator = app.tree().node(id).expect("bar").children()[0];
            let shift = app
                .tree()
                .node(indicator)
                .expect("indicator")
                .computed_style()
                .transform
                .translate_x;
            let expected = now.map_or(75.0, |now| (now / top * 100.0 - 100.0) as f32);
            assert_eq!(shift, rui::Length::Percent(expected), "{input:?}");
        }
    }

    #[test]
    fn registry_progress_indeterminate_moves_and_rests_without_motion() {
        let Some(mut app) = headless_app(view! {
            <div class="w-80"><progress::Progress label="Connecting" indeterminate=true /></div>
        }) else {
            return;
        };
        app.advance_time(Duration::from_millis(500)).expect("start");
        let first = app.screenshot().expect("first");
        app.advance_time(Duration::from_millis(250)).expect("move");
        assert_ne!(first.data, app.screenshot().expect("moved").data);
        app.tree_mut().set_reduced_motion(true);
        app.advance_time(Duration::from_millis(16)).expect("settle");
        let still = app.screenshot().expect("still");
        app.advance_time(Duration::from_millis(250)).expect("wait");
        assert_eq!(still.data, app.screenshot().expect("later").data);
    }

    #[test]
    fn registry_alert_has_its_role_and_aligns_the_icon_column() {
        const ICON: &str = "<svg viewBox=\"0 0 8 8\"><path d=\"M0 0h8v8H0z\"/></svg>";
        let icon = signal(String::new());
        let Some(mut app) = headless_app(view! {
            <alert::Alert icon={icon}>
                <alert::AlertTitle>"Title"</alert::AlertTitle>
                <alert::AlertDescription>"Description"</alert::AlertDescription>
            </alert::Alert>
        }) else {
            return;
        };
        app.query_one(&Query::by_role(AccessRole::Alert))
            .expect("alert role");
        let left = |app: &mut HeadlessApp, text: &str| {
            let bounds = app.query_one(&Query::by_text(text)).expect("text").bounds;
            bounds.origin.x
        };
        // Border (1) and padding (16), then the icon (16) and its gap (12).
        assert_eq!(left(&mut app, "Title"), 17.0);
        assert_eq!(left(&mut app, "Description"), 17.0);
        icon.set(String::from(ICON));
        app.advance_time(Duration::from_millis(16)).expect("update");
        assert_eq!(left(&mut app, "Title"), 45.0);
        assert_eq!(left(&mut app, "Description"), 45.0);
        icon.set(String::new());
        app.advance_time(Duration::from_millis(16)).expect("update");
        assert_eq!(left(&mut app, "Title"), 17.0);
    }

    #[test]
    fn registry_avatar_shows_the_fallback_without_a_usable_source() {
        const PORTRAIT: &str = "<svg viewBox=\"0 0 8 8\"><path d=\"M0 0h8v8H0z\"/></svg>";
        let dir = std::env::temp_dir().join(format!("rui-avatar-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let file = |name: &str, content: &[u8]| {
            let path = dir.join(name);
            std::fs::write(&path, content).expect("write image");
            path.to_string_lossy().into_owned()
        };
        let png =
            rui::render::context::image_to_png(&rui::scene::Image::new(2, 2, vec![255; 2 * 2 * 4]))
                .expect("png");
        let cases = [
            (String::new(), false),
            (String::from(PORTRAIT), true),
            (
                dir.join("missing.png").to_string_lossy().into_owned(),
                false,
            ),
            (file("portrait.svg", PORTRAIT.as_bytes()), true),
            (file("photo.jpg", &[0xff, 0xd8, 0xff, 0xe0]), false),
            (file("photo.png", &png), true),
            (String::from("https://example.com/photo.png"), false),
        ];
        let src = signal(String::new());
        let Some(mut app) = headless_app(view! {
            <avatar::Avatar>
                <avatar::AvatarImage src={src} alt="Ada Lovelace" />
                <avatar::AvatarFallback>"AL"</avatar::AvatarFallback>
            </avatar::Avatar>
        }) else {
            return;
        };
        for (source, usable) in cases {
            src.set(source.clone());
            app.advance_time(Duration::from_millis(16)).expect("update");
            let images = app
                .query(&Query::by_role(AccessRole::Image).name("Ada Lovelace"))
                .expect("images");
            let fallbacks = app.query(&Query::by_text("AL")).expect("fallbacks");
            assert_eq!(images.len(), usize::from(usable), "{source}");
            assert_eq!(fallbacks.len(), usize::from(!usable), "{source}");
            if let Some(image) = images.first() {
                assert_eq!(image.bounds.size, rui::Size::new(32.0, 32.0), "{source}");
            }
        }
        std::fs::remove_dir_all(&dir).expect("remove temp dir");
    }

    #[test]
    fn registry_avatar_sizes_badge_and_group() {
        for (size, edge, badge) in [
            (avatar::Size::Sm, 24.0, 8.0),
            (avatar::Size::Default, 32.0, 10.0),
            (avatar::Size::Lg, 40.0, 12.0),
        ] {
            let Some(app) = headless_app(view! {
                <div class="flex">
                    <avatar::Avatar size={size}>
                        <avatar::AvatarFallback>"AL"</avatar::AvatarFallback>
                        <avatar::AvatarBadge />
                    </avatar::Avatar>
                </div>
            }) else {
                return;
            };
            let bounds = |needle| {
                let node = node_with_class(&app, needle);
                app.tree().node(node).expect("node").bounds()
            };
            let root = bounds("relative flex shrink-0");
            let mark = bounds("absolute right-0");
            assert_eq!(root.size, rui::Size::new(edge, edge));
            assert_eq!(mark.size, rui::Size::new(badge, badge));
            assert_eq!(mark.origin.x + badge, root.origin.x + edge);
            assert_eq!(mark.origin.y + badge, root.origin.y + edge);
        }

        let Some(mut app) = headless_app(view! {
            <avatar::AvatarGroup>
                <avatar::Avatar><avatar::AvatarFallback>"AL"</avatar::AvatarFallback></avatar::Avatar>
                <avatar::Avatar><avatar::AvatarFallback>"GH"</avatar::AvatarFallback></avatar::Avatar>
                <avatar::AvatarGroupCount>"+3"</avatar::AvatarGroupCount>
            </avatar::AvatarGroup>
        }) else {
            return;
        };
        app.query_one(&Query::by_text("+3")).expect("count");
        let circles: Vec<(f32, f32)> = app
            .tree()
            .nodes()
            .filter(|node| {
                node.classes()
                    .iter()
                    .any(|class| class.source().contains("ring-background"))
            })
            .map(|node| (node.bounds().origin.x, node.computed_style().ring_width))
            .collect();
        assert_eq!(circles, [(0.0, 2.0), (24.0, 2.0), (48.0, 2.0)]);
    }

    #[test]
    fn registry_empty_keeps_its_parts_in_order_and_its_actions_usable() {
        let presses = Rc::new(Cell::new(0_u32));
        let count = presses.clone();
        let on_press = Callback::new(move |()| count.set(count.get() + 1));
        let Some(mut app) = headless_app(view! {
            <empty::Empty class="border">
                <empty::EmptyHeader>
                    <empty::EmptyMedia variant={empty::Variant::Icon}>"M"</empty::EmptyMedia>
                    <empty::EmptyTitle>"No projects"</empty::EmptyTitle>
                    <empty::EmptyDescription>"Create one to start."</empty::EmptyDescription>
                </empty::EmptyHeader>
                <empty::EmptyContent>
                    <button::Button on_press={on_press}>"Create"</button::Button>
                </empty::EmptyContent>
            </empty::Empty>
        }) else {
            return;
        };
        let mut bottom = 0.0;
        for text in ["M", "No projects", "Create one to start.", "Create"] {
            let bounds = app.query_one(&Query::by_text(text)).expect(text).bounds;
            assert!(bounds.origin.y >= bottom, "{text}");
            bottom = bounds.origin.y + bounds.size.height;
        }
        app.click(Query::by_role(AccessRole::Button).name("Create"))
            .expect("click");
        assert_eq!(presses.get(), 1);
        // `border` draws a solid line in the border token.
        let root = node_with_class(&app, "min-w-0 flex-1 flex-col");
        let style = app.tree().node(root).expect("root").computed_style();
        assert_eq!(style.border_color.to_u8(), token_rgba("border", false));
    }

    #[test]
    fn registry_display_and_feedback_text_meets_contrast_in_light_and_dark() {
        let mut failures = Vec::new();
        for dark in [false, true] {
            let mode = if dark { "dark" } else { "light" };
            let Some(mut app) = headless_app(view! {
                <div class="flex flex-col bg-background text-foreground">
                    <kbd::Kbd>"Kbd"</kbd::Kbd>
                    <alert::Alert>
                        <alert::AlertTitle>"Alert title"</alert::AlertTitle>
                        <alert::AlertDescription>"Alert description"</alert::AlertDescription>
                    </alert::Alert>
                    <alert::Alert variant={alert::Variant::Destructive}>
                        <alert::AlertTitle>"Destructive title"</alert::AlertTitle>
                        <alert::AlertDescription>"Destructive description"</alert::AlertDescription>
                    </alert::Alert>
                    <avatar::Avatar>
                        <avatar::AvatarFallback>"Fallback"</avatar::AvatarFallback>
                        <avatar::AvatarBadge>"Badge"</avatar::AvatarBadge>
                    </avatar::Avatar>
                    <avatar::AvatarGroupCount>"Count"</avatar::AvatarGroupCount>
                    <input_group::InputGroup>
                        <input_group::InputGroupInput />
                        <input_group::InputGroupAddon>"Addon text"</input_group::InputGroupAddon>
                    </input_group::InputGroup>
                    <field::FieldSet>
                        <field::FieldLegend>"Legend"</field::FieldLegend>
                        <field::FieldGroup>
                            <field::Field invalid=true>
                                <field::FieldLabel>"Invalid label"</field::FieldLabel>
                                <field::FieldDescription>"Field description"</field::FieldDescription>
                                <field::FieldError>"Field error"</field::FieldError>
                            </field::Field>
                            <field::FieldSeparator>"Separator text"</field::FieldSeparator>
                        </field::FieldGroup>
                    </field::FieldSet>
                    <empty::Empty>
                        <empty::EmptyMedia variant={empty::Variant::Icon}>"Media"</empty::EmptyMedia>
                        <empty::EmptyTitle>"Empty title"</empty::EmptyTitle>
                        <empty::EmptyDescription>"Empty description"</empty::EmptyDescription>
                        <empty::EmptyContent>"Empty content"</empty::EmptyContent>
                    </empty::Empty>
                </div>
            }) else {
                return;
            };
            app.set_dark_mode(dark).expect("mode");
            for (text, surface) in [
                ("Kbd", "muted"),
                ("Alert title", "card"),
                ("Alert description", "card"),
                ("Destructive title", "card"),
                ("Destructive description", "card"),
                ("Fallback", "muted"),
                ("Badge", "primary"),
                ("Count", "muted"),
                ("Media", "muted"),
                ("Empty title", "background"),
                ("Empty description", "background"),
                ("Empty content", "background"),
                ("Addon text", "background"),
                ("Legend", "background"),
                ("Invalid label", "background"),
                ("Field description", "background"),
                ("Field error", "background"),
                ("Separator text", "background"),
            ] {
                let node = app.query_one(&Query::by_text(text)).expect(text).node_id();
                let style = app.tree().node(node).expect("node").computed_style();
                check(
                    &format!("{mode} {text}"),
                    style.foreground,
                    token_color(surface, dark),
                    token_color("background", dark),
                    &mut failures,
                );
            }
        }
        assert!(
            failures.is_empty(),
            "contrast below 4.5:1:\n{}",
            failures.join("\n")
        );
    }

    #[test]
    fn registry_icon_is_decoration_without_a_label_and_an_image_with_one() {
        use rui::icons::{CHECK, SEARCH, X};
        let label = signal(String::new());
        let Some(mut app) = headless_app(view! {
            <div class="flex gap-2">
                <icon::Icon icon={CHECK} />
                <icon::Icon icon={SEARCH} size={16.0} label="Search" />
                <icon::Icon icon={SEARCH} size={16.0} class="size-10" label="Large" />
                <icon::Icon icon={X} label={label} />
            </div>
        }) else {
            return;
        };
        let images = |app: &mut HeadlessApp| {
            app.query(&Query::by_role(AccessRole::Image))
                .expect("images")
                .into_iter()
                .map(|image| (image.name.unwrap_or_default(), image.bounds.size.width))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            images(&mut app),
            [("Search".into(), 16.0), ("Large".into(), 40.0)]
        );

        label.set(String::from("Close"));
        app.advance_time(Duration::ZERO).expect("label appears");
        assert_eq!(images(&mut app)[2], ("Close".into(), 24.0));
        label.set(String::new());
        app.advance_time(Duration::ZERO).expect("label disappears");
        assert_eq!(images(&mut app).len(), 2);
    }

    #[test]
    fn registry_icon_follows_the_text_color_and_reactive_props() {
        use rui::icons::{MINUS, PLUS};
        let current = signal(MINUS);
        let stroke = signal(2.0_f32);
        let Some(mut app) = headless_app(view! {
            <div class="flex text-[#ff0000]">
                <icon::Icon icon={current} stroke_width={stroke} size={48.0} />
                <icon::Icon icon={MINUS} size={48.0} class="text-[#0000ff]" />
            </div>
        }) else {
            return;
        };
        // Pixels per channel: red is the inherited color, blue the own one.
        let count = |app: &mut HeadlessApp| {
            let image = app.screenshot().expect("screenshot");
            let mut counts = (0_usize, 0_usize);
            for pixel in image.data.as_chunks::<4>().0 {
                match pixel {
                    [255, 0, 0, _] => counts.0 += 1,
                    [0, 0, 255, _] => counts.1 += 1,
                    _ => {}
                }
            }
            counts
        };
        let (red, blue) = count(&mut app);
        assert!(red > 0 && red == blue, "red {red}, blue {blue}");

        stroke.set(4.0);
        app.advance_time(Duration::ZERO).expect("thicker");
        let (thick, _) = count(&mut app);
        assert!(thick > red, "{thick} > {red}");

        current.set(PLUS);
        app.advance_time(Duration::ZERO).expect("other icon");
        assert!(count(&mut app).0 > thick);
    }

    #[test]
    fn registry_collapsible_shows_hidden_content_from_every_trigger() {
        for as_child in [false, true] {
            let Some(mut app) = headless_app(view! {
                <collapsible::Collapsible class="flex flex-col gap-2">
                    <Show when={as_child}>
                        <collapsible::CollapsibleTrigger as_child=true>
                            <button::Button variant={button::Variant::Ghost}>"Details"</button::Button>
                        </collapsible::CollapsibleTrigger>
                    </Show>
                    <Show when={!as_child}>
                        <collapsible::CollapsibleTrigger label="Details">"+"</collapsible::CollapsibleTrigger>
                    </Show>
                    <collapsible::CollapsibleContent class="flex">
                        <button::Button>"Inside"</button::Button>
                    </collapsible::CollapsibleContent>
                </collapsible::Collapsible>
            }) else {
                return;
            };
            let trigger = Query::by_role(AccessRole::Button).name("Details");
            let inside = Query::by_role(AccessRole::Button).name("Inside");
            for open in [false, true, false] {
                let node = app.query_one(&trigger).expect("trigger").node_id();
                assert_eq!(app.access_map()[&node].expanded, Some(open));
                assert_eq!(app.query(&inside).expect("query").len(), usize::from(open));
                app.click(trigger.clone()).expect("toggle");
                settle(&mut app);
            }
            // One focus stop for the trigger, then the content.
            for name in ["Inside", "Details", "Inside"] {
                app.key("Tab").expect("tab");
                let name = Some(String::from(name));
                assert_eq!(focused(&mut app).expect("focus").name, name);
            }
        }
    }

    #[test]
    fn registry_collapsible_follows_its_owner_and_disabled() {
        let open = signal(false);
        let disabled = signal(false);
        let Some(mut app) = headless_app(view! {
            <collapsible::Collapsible
                open={open}
                disabled={disabled}
                on_open_change={move |next: bool| open.set(next)}
            >
                <collapsible::CollapsibleTrigger>"More"</collapsible::CollapsibleTrigger>
                <collapsible::CollapsibleContent>"Hidden text"</collapsible::CollapsibleContent>
            </collapsible::Collapsible>
        }) else {
            return;
        };
        let trigger = Query::by_role(AccessRole::Button).name("More");
        app.click(trigger.clone()).expect("open");
        assert!(open.get());
        settle(&mut app);
        app.query_one(&Query::by_text("Hidden text")).expect("open");
        disabled.set(true);
        settle(&mut app);
        assert!(app.query_one(&trigger).expect("trigger").disabled);
        app.click(trigger).expect("click");
        assert!(open.get());
    }

    #[test]
    fn registry_toggle_reports_its_pressed_state_in_every_size() {
        for (size, height) in [
            (toggle::Size::Md, 36.0),
            (toggle::Size::Sm, 32.0),
            (toggle::Size::Lg, 40.0),
        ] {
            let pressed = signal(false);
            let Some(mut app) = headless_app(view! {
                <div class="flex">
                    <toggle::Toggle
                        label="Bold"
                        variant={toggle::Variant::Outline}
                        size={size}
                        pressed={pressed}
                        on:change={move |next: bool| pressed.set(next)}
                    >
                        "B"
                    </toggle::Toggle>
                </div>
            }) else {
                return;
            };
            let bold = Query::by_role(AccessRole::Button).name("Bold");
            let node = app.query_one(&bold).expect("toggle").node_id();
            let bounds = app.tree().node(node).expect("node").bounds();
            assert_eq!((bounds.size.width, bounds.size.height), (height, height));
            for (action, on, token) in [("click", true, "accent"), ("Space", false, "")] {
                match action {
                    "click" => app.click(bold.clone()).expect("click"),
                    key => app.key(key).expect("key"),
                }
                move_to(&mut app, Point::new(600.0, 400.0));
                settle(&mut app);
                assert_eq!(pressed.get(), on);
                let checked = app.access_map()[&node].checked;
                assert_eq!(checked == Some(rui::core::access::AccessChecked::True), on);
                if on {
                    assert_eq!(background(&app, node).to_u8(), token_rgba(token, false));
                } else {
                    assert_eq!(background(&app, node).a, 0.0);
                }
            }
        }
    }

    #[test]
    fn registry_toggle_starts_pressed_and_stays_while_disabled() {
        let Some(mut app) = headless_app(view! {
            <toggle::Toggle pressed=true disabled=true>"Bold"</toggle::Toggle>
        }) else {
            return;
        };
        let bold = Query::by_role(AccessRole::Button).name("Bold");
        assert!(app.query_one(&bold).expect("toggle").disabled);
        app.click(bold.clone()).expect("click");
        let node = app.query_one(&bold).expect("toggle").node_id();
        assert_eq!(attr(&app, node, "data-state").as_deref(), Some("on"));
    }

    fn days(props: toggle_group::ToggleGroupProps) -> impl View {
        view! { <div class="flex">{toggle_group::ToggleGroup(props)}</div> }
    }

    fn day_items() -> rui::Children {
        ["Day", "Week", "Month"]
            .into_iter()
            .fold(rui::Children::new(), |items, day| {
                items.child(view! {
                    <toggle_group::ToggleGroupItem value={day}>{day}</toggle_group::ToggleGroupItem>
                })
            })
    }

    #[test]
    fn registry_toggle_group_selects_one_or_several_with_the_keyboard() {
        for (multiple, role, expected) in [
            (false, AccessRole::Radio, vec!["Month"]),
            (true, AccessRole::Button, vec!["Day", "Month"]),
        ] {
            let value = signal(vec![String::from("Day")]);
            let Some(mut app) = headless_app(days(
                toggle_group::ToggleGroupProps::builder()
                    .label("Range")
                    .multiple(multiple)
                    .value(value)
                    .on_change(Callback::new(move |next: Vec<String>| value.set(next)))
                    .children(day_items())
                    .build(),
            )) else {
                return;
            };
            app.query_one(&Query::by_role(AccessRole::Group).name("Range"))
                .expect("named group");
            for (key, name) in [("Tab", "Day"), ("ArrowRight", "Week"), ("End", "Month")] {
                app.key(key).expect(key);
                let element = focused(&mut app).expect("focus");
                assert_eq!((element.role, element.name.as_deref()), (role, Some(name)));
            }
            app.key("Space").expect("press");
            assert_eq!(value.get(), expected);
        }
    }

    #[test]
    fn registry_toggle_group_joins_or_spaces_its_items() {
        use toggle_group::Orientation::{Horizontal, Vertical};
        for (orientation, spacing, gap) in [
            (Horizontal, 0, 0.0),
            (Horizontal, 2, 8.0),
            (Vertical, 0, 0.0),
        ] {
            let Some(mut app) = headless_app(days(
                toggle_group::ToggleGroupProps::builder()
                    .variant(toggle::Variant::Outline)
                    .orientation(orientation)
                    .spacing(spacing)
                    .children(day_items())
                    .build(),
            )) else {
                return;
            };
            let [day, week, month] = ["Day", "Week", "Month"].map(|name| {
                let item = app
                    .query_one(&Query::by_role(AccessRole::Radio).name(name))
                    .expect(name);
                let node = app.tree().node(item.node_id()).expect("node");
                (item.bounds, node.computed_style().clone())
            });
            let distance = match orientation {
                Horizontal => week.0.origin.x - day.0.origin.x - day.0.size.width,
                Vertical => week.0.origin.y - day.0.origin.y - day.0.size.height,
            };
            // Corners at the start and the end of the group's axis.
            let radii = [&day, &week, &month].map(|(_, style)| {
                let start = style.border_top_left_radius;
                match orientation {
                    Horizontal => (start, style.border_top_right_radius),
                    Vertical => (start, style.border_bottom_left_radius),
                }
            });
            assert!((distance - gap).abs() < 0.01, "{distance}");
            let round = radii[0].0;
            let none = rui::Length::Px(0.0);
            assert_ne!(round, none);
            if spacing == 0 {
                assert_eq!(radii, [(round, none), (none, none), (none, round)]);
            } else {
                assert_eq!(radii, [(round, round); 3]);
            }
        }
    }

    fn access(app: &mut HeadlessApp, query: &Query) -> rui::core::access::AccessNode {
        let node = app.query_one(query).expect("one match").node_id();
        app.access_map()[&node].clone()
    }

    /// A field around the control of the given kind.
    fn field_with(kind: &str, invalid: Signal<bool>, disabled: Signal<bool>) -> impl View {
        use field::*;
        let control = match kind {
            "input" => rui::AnyView::new(view! { <input::Input /> }),
            "textarea" => rui::AnyView::new(view! { <textarea::Textarea /> }),
            "checkbox" => rui::AnyView::new(view! { <checkbox::Checkbox /> }),
            "switch" => rui::AnyView::new(view! { <switch::Switch /> }),
            "combobox" => rui::AnyView::new(view! {
                <combobox::Combobox><combobox::ComboboxInput /></combobox::Combobox>
            }),
            "radio-group" => rui::AnyView::new(view! {
                <radio_group::RadioGroup>
                    <radio_group::RadioGroupItem value="a" label="A" />
                    <radio_group::RadioGroupItem value="b" label="B" />
                </radio_group::RadioGroup>
            }),
            _ => rui::AnyView::new(view! {
                <select::Select>
                    <select::SelectTrigger><select::SelectValue /></select::SelectTrigger>
                </select::Select>
            }),
        };
        view! {
            <Field invalid={invalid} disabled={disabled}>
                <FieldLabel>"Caption"</FieldLabel>
                {control}
                <FieldDescription>"Help."</FieldDescription>
                <Show when={invalid}>
                    <FieldError>"Wrong."</FieldError>
                </Show>
            </Field>
        }
    }

    #[test]
    fn registry_field_connects_every_control() {
        for (kind, role, focused_name) in [
            ("input", AccessRole::TextInput, "Caption"),
            ("textarea", AccessRole::MultilineTextInput, "Caption"),
            ("select", AccessRole::ComboBox, "Caption"),
            ("combobox", AccessRole::ComboBox, "Caption"),
            ("checkbox", AccessRole::Checkbox, "Caption"),
            ("switch", AccessRole::Switch, "Caption"),
            ("radio-group", AccessRole::RadioGroup, "A"),
        ] {
            let (invalid, disabled) = (signal(false), signal(false));
            let Some(mut app) = headless_app(field_with(kind, invalid, disabled)) else {
                return;
            };
            let control = Query::by_role(role).name("Caption");
            let node = access(&mut app, &control);
            assert_eq!(node.description.as_deref(), Some("Help."), "{kind}");
            assert_eq!(node.invalid, None, "{kind}");

            app.click(Query::by_text("Caption")).expect("label");
            let name = focused(&mut app).expect(kind).name;
            assert_eq!(name.as_deref(), Some(focused_name), "{kind}");
            if kind == "checkbox" {
                // The checked border wins over the invalid one.
                app.click(Query::by_text("Caption")).expect("uncheck");
            }

            invalid.set(true);
            settle(&mut app);
            let node = access(&mut app, &control);
            assert_eq!(node.description.as_deref(), Some("Help. Wrong."), "{kind}");
            assert!(node.invalid.is_some(), "{kind}");
            app.query_one(&Query::by_role(AccessRole::Alert))
                .expect("error");
            if !matches!(kind, "switch" | "radio-group" | "combobox") {
                let id = app.query_one(&control).expect("control").node_id();
                let style = app.tree().node(id).expect("node").computed_style();
                let border = style.border_color.to_u8();
                assert_eq!(border, token_rgba("destructive", false), "{kind}");
            }

            disabled.set(true);
            settle(&mut app);
            app.click(Query::by_text("Caption")).expect("label");
            assert!(focused(&mut app).is_none(), "{kind}");
        }
    }

    #[test]
    fn registry_field_label_around_a_field_is_a_card() {
        use field::*;
        let Some(mut app) = headless_app(view! {
            <radio_group::RadioGroup class="w-full">
                <For each={|| vec!["Monthly", "Yearly"]} key={|name: &&str| *name}>
                    <FieldLabel>
                        <Field orientation={Orientation::Horizontal}>
                            <FieldContent>
                                <FieldTitle>{*item}</FieldTitle>
                                <FieldDescription>"Cancel anytime."</FieldDescription>
                            </FieldContent>
                            <radio_group::RadioGroupItem value={item.to_string()} />
                        </Field>
                    </FieldLabel>
                </For>
            </radio_group::RadioGroup>
        }) else {
            return;
        };
        app.click(Query::by_text("Yearly")).expect("card");
        settle(&mut app);
        let yearly = access(&mut app, &Query::by_role(AccessRole::Radio).name("Yearly"));
        assert_eq!(yearly.checked, Some(rui::core::access::AccessChecked::True));
        assert_eq!(yearly.description.as_deref(), Some("Cancel anytime."));
        let cards: Vec<_> = app
            .tree()
            .nodes()
            .filter(|node| attr(&app, node.id(), "data-field").as_deref() == Some("true"))
            .map(|node| (node.bounds().size.width, node.computed_style().border_color))
            .collect();
        // Both cards fill the group, and only the checked one is highlighted.
        assert_eq!(
            cards.iter().map(|card| card.0).collect::<Vec<_>>(),
            [640.0; 2]
        );
        assert_eq!(
            cards.iter().map(|card| card.1.to_u8()).collect::<Vec<_>>(),
            [token_rgba("border", false), token_rgba("primary", false)]
        );
    }

    #[test]
    fn registry_field_follows_the_width_of_its_group() {
        use field::*;
        let wide = signal(false);
        let width = move || {
            if wide.get() {
                tw!("w-[448px]")
            } else {
                tw!("w-[447px]")
            }
        };
        let Some(mut app) = headless_app(view! {
            <div class={width}>
                <FieldGroup>
                    <Field orientation={Orientation::Responsive}>
                        <FieldLabel>"Name"</FieldLabel>
                        <input::Input class="max-w-60" />
                    </Field>
                </FieldGroup>
            </div>
        }) else {
            return;
        };
        for is_row in [false, true, false] {
            wide.set(is_row);
            settle(&mut app);
            settle(&mut app);
            let label = app
                .query_one(&Query::by_text("Name"))
                .expect("label")
                .bounds;
            let input = named_bounds(&mut app, AccessRole::TextInput, "Name");
            assert_eq!(input.origin.x > label.origin.x, is_row);
            assert_eq!(input.origin.y > label.origin.y, !is_row);
        }
    }

    #[test]
    fn registry_field_error_lists_each_text_once() {
        let errors = signal(Vec::<String>::new());
        let Some(mut app) = headless_app(view! {
            <field::Field>
                <input::Input label="Name" />
                <field::FieldError errors={errors} />
            </field::Field>
        }) else {
            return;
        };
        let alert = Query::by_role(AccessRole::Alert);
        for (texts, expected) in [
            (vec![], None),
            (vec!["Too short."], Some("Too short.")),
            (
                vec!["Too short.", "No digits.", "Too short."],
                Some("Too short. No digits."),
            ),
            (vec![""], None),
        ] {
            errors.set(texts.into_iter().map(String::from).collect());
            settle(&mut app);
            let shown = usize::from(expected.is_some());
            assert_eq!(app.query(&alert).expect("query").len(), shown);
            let input = access(&mut app, &Query::by_role(AccessRole::TextInput));
            assert_eq!(input.description.as_deref(), expected);
        }
    }

    #[test]
    fn registry_field_set_is_a_named_group_and_keeps_the_legend_close() {
        use field::*;
        for compact in [false, true] {
            let disabled = signal(false);
            let Some(mut app) = headless_app(view! {
                <FieldSet compact={compact} disabled={disabled}>
                    <FieldLegend variant={Variant::Label}>"Address"</FieldLegend>
                    <Field><FieldLabel>"City"</FieldLabel><input::Input /></Field>
                </FieldSet>
            }) else {
                return;
            };
            app.query_one(&Query::by_role(AccessRole::Group).name("Address"))
                .expect("named by the legend");
            let legend = app.query_one(&Query::by_text("Address")).expect("legend");
            let city = node_with_class(&app, "data-[in-label=true]");
            let city = app.tree().node(city).expect("field").bounds();
            let bottom = legend.bounds.origin.y + legend.bounds.size.height;
            assert!((city.origin.y - bottom - 12.0).abs() < 0.01);
            disabled.set(true);
            settle(&mut app);
            let input = Query::by_role(AccessRole::TextInput).name("City");
            assert!(app.query_one(&input).expect("input").disabled);
        }
    }

    #[test]
    fn registry_input_group_frames_its_field_and_addons() {
        use input_group::*;
        let presses = Rc::new(Cell::new(0_u32));
        let count = presses.clone();
        let on_press = Callback::new(move |()| count.set(count.get() + 1));
        for multiline in [false, true] {
            presses.set(0);
            let (invalid, disabled) = (signal(false), signal(false));
            let role = if multiline {
                AccessRole::MultilineTextInput
            } else {
                AccessRole::TextInput
            };
            let on_press = on_press.clone();
            let Some(mut app) = headless_app(view! {
                <field::Field invalid={invalid} disabled={disabled}>
                    <field::FieldLabel>"Address"</field::FieldLabel>
                    <InputGroup label="Address group">
                        <Show when={multiline}><InputGroupTextarea /></Show>
                        <Show when={!multiline}><InputGroupInput /></Show>
                        <InputGroupAddon><InputGroupText>"https://"</InputGroupText></InputGroupAddon>
                        <InputGroupAddon align={Align::InlineEnd}>
                            <InputGroupButton label="Copy" on_press={on_press.clone()}>"C"</InputGroupButton>
                        </InputGroupAddon>
                    </InputGroup>
                </field::Field>
            }) else {
                return;
            };
            let field = Query::by_role(role).name("Address");
            let group = Query::by_role(AccessRole::Group).name("Address group");
            let frame = app.query_one(&group).expect("group");
            if !multiline {
                assert_eq!(frame.bounds.size.height, 36.0);
            }
            let border = |app: &HeadlessApp| {
                let node = app.tree().node(frame.node_id()).expect("group");
                node.computed_style().border_color.to_u8()
            };

            app.click(Query::by_role(AccessRole::Button).name("Copy"))
                .expect("button");
            assert_eq!(presses.get(), 1);
            assert!(!app.query_one(&field).expect("field").focused);
            settle(&mut app);
            assert_eq!(border(&app), token_rgba("input", false));

            // The addon sits left of the field although it follows in the tree.
            let addon = app.query_one(&Query::by_text("https://")).expect("addon");
            let bounds = app.query_one(&field).expect("field").bounds;
            assert!(addon.bounds.origin.x < bounds.origin.x);
            for part in ["https://", "Address"] {
                app.click(Query::by_text(part)).expect(part);
                settle(&mut app);
                assert!(app.query_one(&field).expect("field").focused, "{part}");
                assert_eq!(border(&app), token_rgba("ring", false));
            }
            app.type_text("example.com").expect("type");
            assert_eq!(
                access(&mut app, &field).value.as_deref(),
                Some("example.com")
            );

            invalid.set(true);
            settle(&mut app);
            assert_eq!(border(&app), token_rgba("destructive", false));
            disabled.set(true);
            settle(&mut app);
            assert!(app.query_one(&field).expect("field").disabled);
        }
    }
    #[test]
    fn registry_table_aligns_columns_and_tracks_selection_hover_and_scroll() {
        let selected = signal(true);
        let long = "A very long workspace description that should truncate inside its column";
        let Some(mut app) = headless_app(view! {
            <div class="w-80 bg-background text-foreground">
                <table::Table
                    label="Invoices"
                    columns={tw!("grid-cols-[10rem_6rem_6rem]")}
                    class="rounded-lg border border-border"
                >
                    <table::TableHeader>
                        <table::TableRow>
                            <table::TableHead>"Invoice"</table::TableHead>
                            <table::TableHead>"Status"</table::TableHead>
                            <table::TableHead>"Method"</table::TableHead>
                        </table::TableRow>
                    </table::TableHeader>
                    <table::TableBody>
                        <table::TableRow selected={selected}>
                            <table::TableCell>"INV001"</table::TableCell>
                            <table::TableCell>{long}</table::TableCell>
                            <table::TableCell>"Card"</table::TableCell>
                        </table::TableRow>
                        <table::TableRow>
                            <table::TableCell>"INV002"</table::TableCell>
                            <table::TableCell>"Pending"</table::TableCell>
                            <table::TableCell>"PayPal"</table::TableCell>
                        </table::TableRow>
                    </table::TableBody>
                    <table::TableFooter>
                        <table::TableRow>
                            <table::TableCell class="col-span-2">"Total"</table::TableCell>
                            <table::TableCell>"$1.00"</table::TableCell>
                        </table::TableRow>
                    </table::TableFooter>
                    <table::TableCaption>"Invoices from this month."</table::TableCaption>
                </table::Table>
            </div>
        }) else {
            return;
        };

        // Roles: table, column headers, rows, and cells.
        let table = Query::by_role(AccessRole::Table).name("Invoices");
        let table_id = app
            .query_one(&table)
            .expect("table role and label")
            .node_id();
        assert_eq!(app.access_map()[&table_id].role, AccessRole::Table);
        let headers = app
            .query(&Query::by_role(AccessRole::ColumnHeader))
            .expect("headers");
        assert_eq!(headers.len(), 3);
        assert_eq!(headers[0].name.as_deref(), Some("Invoice"));
        assert_eq!(
            app.access_map()[&headers[0].node_id()].role,
            AccessRole::ColumnHeader
        );
        let rows = app.query(&Query::by_role(AccessRole::Row)).expect("rows");
        assert_eq!(rows.len(), 4);
        for row in &rows {
            assert_eq!(app.access_map()[&row.node_id()].role, AccessRole::Row);
        }
        let row_for = |app: &mut HeadlessApp, bounds: Rect| {
            app.query(&Query::by_role(AccessRole::Row))
                .expect("rows")
                .into_iter()
                .find(|row| {
                    row.bounds.origin.y <= bounds.origin.y
                        && row.bounds.origin.y + row.bounds.size.height
                            >= bounds.origin.y + bounds.size.height
                })
                .expect("row containing bounds")
                .node_id()
        };
        let cell = Query::by_role(AccessRole::Cell).name("INV001");
        let first_cell_id = app
            .query_one(&cell)
            .expect("cell role and contents")
            .node_id();
        assert_eq!(app.access_map()[&first_cell_id].role, AccessRole::Cell);

        // The header and body cells of a column share the same grid tracks.
        let header = app
            .query_one(&Query::by_role(AccessRole::ColumnHeader).name("Invoice"))
            .expect("first header")
            .bounds;
        let first = app.query_one(&cell).expect("first cell").bounds;
        let status_header = app
            .query_one(&Query::by_role(AccessRole::ColumnHeader).name("Status"))
            .expect("second header")
            .bounds;
        let second = app
            .query_one(&Query::by_role(AccessRole::Cell).name(long))
            .expect("long cell")
            .bounds;
        assert!(
            (header.origin.x - first.origin.x).abs() < 0.5,
            "{header:?} {first:?}"
        );
        assert!((status_header.origin.x - second.origin.x).abs() < 0.5);
        assert!((header.size.width - first.size.width).abs() < 0.5);
        assert!((status_header.size.width - second.size.width).abs() < 0.5);

        // Rows without `selected` publish no selection state.
        let header_row = row_for(&mut app, header);
        assert_eq!(attr(&app, header_row, "aria-selected"), None);
        assert_eq!(attr(&app, header_row, "data-state"), None);
        assert_eq!(app.access_map()[&header_row].selected, None);
        let footer_bounds = app
            .query_one(&Query::by_role(AccessRole::Cell).name("$1.00"))
            .expect("footer cell")
            .bounds;
        let footer_row = row_for(&mut app, footer_bounds);
        assert_eq!(attr(&app, footer_row, "aria-selected"), None);
        assert_eq!(app.access_map()[&footer_row].selected, None);
        // The footer row omits its bottom border so it does not double the table border.
        let footer_style = app
            .tree()
            .node(footer_row)
            .expect("footer row")
            .computed_style();
        assert_eq!(
            footer_style.border_bottom_width, 0.0,
            "footer row has no bottom border"
        );
        let body_row = row_for(&mut app, first);
        let body_style = app
            .tree()
            .node(body_row)
            .expect("body row")
            .computed_style();
        assert_eq!(body_style.border_bottom_width, 1.0);

        // Long text truncates inside its column instead of widening the grid.
        assert!(second.size.width <= 96.5, "{second:?}");
        let long_node = app
            .query_one(&Query::by_role(AccessRole::Cell).name(long))
            .expect("long")
            .node_id();
        let style = app.tree().node(long_node).expect("cell").computed_style();
        assert_eq!(style.text_overflow, rui::style::TextOverflow::Ellipsis);
        assert_eq!(style.overflow_x, rui::style::Overflow::Hidden);

        // Selected row state drives data-state and aria-selected.
        let row_bounds = app.query_one(&cell).expect("cell").bounds;
        let row = row_for(&mut app, row_bounds);
        assert_eq!(attr(&app, row, "data-state").as_deref(), Some("selected"));
        assert_eq!(attr(&app, row, "aria-selected").as_deref(), Some("true"));
        assert_eq!(app.access_map()[&row].selected, Some(true));
        assert_eq!(
            background(&app, row).to_u8(),
            token_rgba("muted", false),
            "selected row uses bg-muted"
        );
        selected.set(false);
        settle(&mut app);
        assert_eq!(attr(&app, row, "data-state"), None);
        assert_eq!(attr(&app, row, "aria-selected").as_deref(), Some("false"));
        assert_eq!(app.access_map()[&row].selected, Some(false));
        assert_eq!(background(&app, row).a, 0.0);

        // Hover highlights an unselected row.
        let second_bounds = app
            .query_one(&Query::by_role(AccessRole::Cell).name("INV002"))
            .expect("second")
            .bounds;
        let second_row = row_for(&mut app, second_bounds);
        assert_eq!(attr(&app, second_row, "aria-selected"), None);
        assert_eq!(attr(&app, second_row, "data-state"), None);
        assert_eq!(app.access_map()[&second_row].selected, None);
        let center = app.tree().node(second_row).expect("row").bounds().center();
        move_to(&mut app, center);
        app.advance_time(Duration::from_millis(300))
            .expect("hover settle");
        let hover = background(&app, second_row);
        assert!(hover.a > 0.0, "hovered row gets a background");

        // The outer container scrolls horizontally when the tracks overflow.
        let container = node_with_class(&app, "overflow-x-auto");
        assert_eq!(
            app.tree()
                .node(container)
                .expect("container")
                .computed_style()
                .overflow_x,
            rui::style::Overflow::Auto
        );
        let center = app.query_one(&table).expect("table").center();
        app.scroll(center, 80.0, 0.0).expect("scroll table");
        settle(&mut app);
        assert!(app.tree().scroll_offset(container).x > 0.0);
    }

    #[test]
    fn registry_table_header_centers_text_and_keeps_right_alignment() {
        let Some(mut app) = headless_app(view! {
            <div class="w-80 bg-background text-foreground">
                <table::Table
                    label="Centered headers"
                    columns={tw!("grid-cols-[10rem_6rem_6rem]")}
                >
                    <table::TableHeader>
                        <table::TableRow>
                            <table::TableHead>"Invoice"</table::TableHead>
                            <table::TableHead class="text-right">"Amount"</table::TableHead>
                            <table::TableHead>"A very long header that should truncate inside its column"</table::TableHead>
                        </table::TableRow>
                    </table::TableHeader>
                    <table::TableBody>
                        <table::TableRow>
                            <table::TableCell>"INV001"</table::TableCell>
                            <table::TableCell class="text-right">"$5.00"</table::TableCell>
                            <table::TableCell>"Value"</table::TableCell>
                        </table::TableRow>
                    </table::TableBody>
                </table::Table>
            </div>
        }) else {
            return;
        };
        for (label, right_aligned) in [("Invoice", false), ("Amount", true)] {
            let cell = app
                .query_one(&Query::by_role(AccessRole::ColumnHeader).name(label))
                .expect("header cell")
                .bounds;
            let text = app
                .query_one(&Query::by_text(label))
                .expect("header text")
                .bounds;
            let cell_center = cell.origin.y + cell.size.height * 0.5;
            let text_center = text.origin.y + text.size.height * 0.5;
            assert!(
                (cell_center - text_center).abs() <= 1.0,
                "{label}: text center {text_center} vs cell center {cell_center} ({cell:?} {text:?})"
            );
            if right_aligned {
                let right_gap = cell.origin.x + cell.size.width - (text.origin.x + text.size.width);
                assert!(
                    (right_gap - 8.0).abs() <= 1.5,
                    "{label}: text stays right aligned with px-2 padding, gap {right_gap}"
                );
            }
        }
        // Header and body columns still share the same grid tracks.
        let header = app
            .query_one(&Query::by_role(AccessRole::ColumnHeader).name("Amount"))
            .expect("second header")
            .bounds;
        let body = app
            .query_one(&Query::by_role(AccessRole::Cell).name("$5.00"))
            .expect("second cell")
            .bounds;
        assert!((header.origin.x - body.origin.x).abs() < 0.5);
        assert!((header.size.width - body.size.width).abs() < 0.5);

        // Long header text still truncates inside its column.
        let long = "A very long header that should truncate inside its column";
        let long_cell = app
            .query_one(&Query::by_role(AccessRole::ColumnHeader).name(long))
            .expect("long header")
            .node_id();
        let long_bounds = app.tree().node(long_cell).expect("long header").bounds();
        assert!(long_bounds.size.width <= 96.5, "{long_bounds:?}");
        let style = app
            .tree()
            .node(long_cell)
            .expect("long header")
            .computed_style();
        assert_eq!(style.text_overflow, rui::style::TextOverflow::Ellipsis);
        assert_eq!(style.overflow_x, rui::style::Overflow::Hidden);
    }

    fn resizable_group(sizes: Signal<Vec<f64>>) -> impl View {
        view! {
            <div class="h-40 w-[640px] bg-background text-foreground">
                <resizable::ResizablePanelGroup
                    label="Layout"
                    sizes={sizes}
                    on_sizes_change={move |next: Vec<f64>| sizes.set(next)}
                >
                    <resizable::ResizablePanel default_size=50.0 min_size=20.0 max_size=80.0 collapsible=true>
                        <div class="h-full">"Left"</div>
                    </resizable::ResizablePanel>
                    <resizable::ResizableHandle with_handle=true label="Resize panel" />
                    <resizable::ResizablePanel default_size=50.0 min_size=20.0>
                        <div class="h-full">"Right"</div>
                    </resizable::ResizablePanel>
                </resizable::ResizablePanelGroup>
            </div>
        }
    }

    fn splitter_node(app: &mut HeadlessApp) -> NodeId {
        app.query_one(&Query::by_role(AccessRole::Separator).name("Resize panel"))
            .expect("separator")
            .node_id()
    }

    #[test]
    fn registry_resizable_drags_with_capture_clamps_and_resizes_with_keys() {
        let sizes = signal(vec![50.0, 50.0]);
        let Some(mut app) = headless_app(resizable_group(sizes)) else {
            return;
        };
        let handle = splitter_node(&mut app);
        let access = &app.access_map()[&handle];
        assert_eq!(access.role, AccessRole::Separator);
        assert_eq!(access.value.as_deref(), Some("50"));
        assert_eq!(access.numeric_value, Some(50.0));
        assert_eq!(access.min_numeric_value, Some(0.0));
        assert_eq!(access.max_numeric_value, Some(80.0));
        let style = app.tree().node(handle).expect("handle").computed_style();
        assert_eq!(style.cursor, rui::CursorStyle::ResizeHorizontal);
        assert_eq!(
            attr(&app, handle, "aria-orientation").as_deref(),
            Some("vertical")
        );

        // Dragging captures the pointer and updates both adjacent panels.
        let center = app.tree().node(handle).expect("handle").bounds().center();
        app.pointer_event(
            PointerPhase::Down,
            center,
            Some(rui::events::MouseButton::Left),
            PointerKind::Mouse,
        )
        .expect("press");
        assert_eq!(app.tree().pointer_capture(), Some(handle));
        let moved = Point::new(center.x + 64.0, center.y);
        app.pointer_event(PointerPhase::Move, moved, None, PointerKind::Mouse)
            .expect("move");
        app.pointer_event(
            PointerPhase::Up,
            moved,
            Some(rui::events::MouseButton::Left),
            PointerKind::Mouse,
        )
        .expect("release");
        settle(&mut app);
        assert_eq!(app.tree().pointer_capture(), None);
        let left = sizes.get()[0];
        assert!(left > 50.0 && left < 80.0, "dragged left size {left}");
        assert!((sizes.get()[0] + sizes.get()[1] - 100.0).abs() < 1e-6);
        let left_bounds = app
            .tree()
            .nodes()
            .find(|node| {
                node.classes()
                    .iter()
                    .any(|class| class.source().contains("resizable-panel-size"))
            })
            .expect("left panel")
            .bounds();
        let right_bounds = app
            .tree()
            .nodes()
            .filter(|node| {
                node.classes()
                    .iter()
                    .any(|class| class.source().contains("resizable-panel-size"))
            })
            .nth(1)
            .expect("right panel")
            .bounds();
        assert!((left_bounds.size.width - 640.0 * sizes.get()[0] as f32 / 100.0).abs() < 6.0);
        assert!(right_bounds.origin.x > left_bounds.origin.x);

        // Clamping never goes past max/min, and NaN/negative input is projected.
        app.click(Query::by_role(AccessRole::Separator).name("Resize panel"))
            .expect("focus handle");
        app.key("End").expect("end");
        settle(&mut app);
        assert!((sizes.get()[0] - 80.0).abs() < 1e-6, "{:?}", sizes.get());
        app.key("Home").expect("home");
        settle(&mut app);
        assert!(
            (sizes.get()[0] - 0.0).abs() < 1e-6,
            "collapsible min: {:?}",
            sizes.get()
        );
        app.key("ArrowRight").expect("step");
        settle(&mut app);
        assert!(
            (sizes.get()[0] - 20.0).abs() < 1e-6,
            "expands to min: {:?}",
            sizes.get()
        );

        // Enter collapses and expands the adjacent collapsible panel.
        app.key("Enter").expect("collapse");
        settle(&mut app);
        assert!(sizes.get()[0].abs() < 1e-6, "{:?}", sizes.get());
        let handle = splitter_node(&mut app);
        assert_eq!(app.access_map()[&handle].numeric_value, Some(0.0));
        app.key("Enter").expect("expand");
        settle(&mut app);
        assert!((sizes.get()[0] - 20.0).abs() < 1e-6, "{:?}", sizes.get());

        sizes.set(vec![f64::NAN, -10.0, 50.0]);
        settle(&mut app);
        let handle = splitter_node(&mut app);
        let value = app.access_map()[&handle]
            .numeric_value
            .expect("finite value");
        assert!(
            value.is_finite() && (0.0..=100.0).contains(&value),
            "{value}"
        );
        for bounds in app
            .tree()
            .nodes()
            .filter(|node| {
                node.classes()
                    .iter()
                    .any(|class| class.source().contains("resizable-panel-size"))
            })
            .map(|node| node.bounds())
        {
            assert!(bounds.size.width.is_finite() && bounds.size.width >= 0.0);
        }
    }

    #[test]
    fn registry_resizable_enter_restores_collapsed_panel_without_default_size() {
        let last = signal(vec![50.0, 50.0]);
        let Some(mut app) = headless_app(view! {
            <div class="h-40 w-[640px] bg-background text-foreground">
                <resizable::ResizablePanelGroup
                    label="No defaults"
                    on_sizes_change={move |next: Vec<f64>| last.set(next)}
                >
                    <resizable::ResizablePanel min_size=0.0 collapsible=true>
                        <div class="h-full">"Left"</div>
                    </resizable::ResizablePanel>
                    <resizable::ResizableHandle label="Resize no defaults" />
                    <resizable::ResizablePanel min_size=0.0>
                        <div class="h-full">"Right"</div>
                    </resizable::ResizablePanel>
                </resizable::ResizablePanelGroup>
            </div>
        }) else {
            return;
        };
        let query = Query::by_role(AccessRole::Separator).name("Resize no defaults");
        let handle = app.query_one(&query).expect("separator").node_id();
        let center = app.tree().node(handle).expect("handle").bounds().center();
        app.drag(center, Point::new(center.x - 320.0, center.y))
            .expect("drag collapse");
        settle(&mut app);
        assert!(last.get()[0] < 0.5, "dragged collapsed: {:?}", last.get());
        app.click(query.clone()).expect("focus separator");
        app.key("Enter").expect("restore after drag");
        settle(&mut app);
        assert!(
            last.get()[0] > 10.0,
            "Enter expands to a visible size after drag collapse: {:?}",
            last.get()
        );

        // Arrow keys also remember the last expanded size before collapsing.
        let Some(mut app) = headless_app(view! {
            <div class="h-40 w-[640px] bg-background text-foreground">
                <resizable::ResizablePanelGroup
                    label="Arrow memory"
                    on_sizes_change={move |next: Vec<f64>| last.set(next)}
                >
                    <resizable::ResizablePanel min_size=0.0 collapsible=true>
                        <div class="h-full">"Left"</div>
                    </resizable::ResizablePanel>
                    <resizable::ResizableHandle label="Resize arrow memory" />
                    <resizable::ResizablePanel min_size=0.0>
                        <div class="h-full">"Right"</div>
                    </resizable::ResizablePanel>
                </resizable::ResizablePanelGroup>
            </div>
        }) else {
            return;
        };
        let query = Query::by_role(AccessRole::Separator).name("Resize arrow memory");
        app.click(query.clone()).expect("focus separator");
        for _ in 0..5 {
            app.key("ArrowLeft").expect("arrow left");
            settle(&mut app);
        }
        let expanded = last.get()[0];
        assert!((expanded - 45.0).abs() < 1.0, "{:?}", last.get());
        app.key("Home").expect("home collapse");
        settle(&mut app);
        assert!(last.get()[0] < 0.5, "Home collapses: {:?}", last.get());
        app.key("Enter").expect("restore after arrow collapse");
        settle(&mut app);
        assert!(
            (last.get()[0] - expanded).abs() < 1.0,
            "Enter restores the last arrow-expanded size {expanded}: {:?}",
            last.get()
        );
    }

    #[test]
    fn registry_resizable_separator_formats_values_with_two_decimals() {
        let sizes = signal(vec![1.0, 2.0]);
        let Some(mut app) = headless_app(view! {
            <div class="h-40 w-[640px] bg-background text-foreground">
                <resizable::ResizablePanelGroup
                    label="Fractional"
                    sizes={sizes}
                    on_sizes_change={move |next: Vec<f64>| sizes.set(next)}
                >
                    <resizable::ResizablePanel min_size=0.0>
                        <div class="h-full">"Left"</div>
                    </resizable::ResizablePanel>
                    <resizable::ResizableHandle label="Resize fractional" />
                    <resizable::ResizablePanel min_size=0.0>
                        <div class="h-full">"Right"</div>
                    </resizable::ResizablePanel>
                </resizable::ResizablePanelGroup>
            </div>
        }) else {
            return;
        };
        let handle = app
            .query_one(&Query::by_role(AccessRole::Separator).name("Resize fractional"))
            .expect("separator")
            .node_id();
        assert_eq!(
            attr(&app, handle, "aria-valuenow").as_deref(),
            Some("33.33")
        );
        assert_eq!(attr(&app, handle, "aria-valuemin").as_deref(), Some("0"));
        assert_eq!(attr(&app, handle, "aria-valuemax").as_deref(), Some("100"));

        let Some(mut app) = headless_app(view! {
            <div class="h-40 w-[640px] bg-background text-foreground">
                <resizable::ResizablePanelGroup label="Decimal bounds">
                    <resizable::ResizablePanel default_size=50.0 min_size=33.333333 max_size=66.666666>
                        <div class="h-full">"Left"</div>
                    </resizable::ResizablePanel>
                    <resizable::ResizableHandle label="Resize decimal bounds" />
                    <resizable::ResizablePanel default_size=50.0 min_size=33.333333 max_size=66.666666>
                        <div class="h-full">"Right"</div>
                    </resizable::ResizablePanel>
                </resizable::ResizablePanelGroup>
            </div>
        }) else {
            return;
        };
        let handle = app
            .query_one(&Query::by_role(AccessRole::Separator).name("Resize decimal bounds"))
            .expect("separator")
            .node_id();
        assert_eq!(attr(&app, handle, "aria-valuenow").as_deref(), Some("50"));
        assert_eq!(
            attr(&app, handle, "aria-valuemin").as_deref(),
            Some("33.33")
        );
        assert_eq!(
            attr(&app, handle, "aria-valuemax").as_deref(),
            Some("66.67")
        );
    }

    #[test]
    fn registry_resizable_limits_and_separator_accessibility() {
        let sizes = signal(vec![50.0, 50.0]);
        let Some(mut app) = headless_app(view! {
            <div class="h-40 w-[640px] bg-background text-foreground">
                <resizable::ResizablePanelGroup
                    sizes={sizes}
                    on_sizes_change={move |next: Vec<f64>| sizes.set(next)}
                >
                    <resizable::ResizablePanel default_size=50.0 min_size=20.0 max_size=70.0>
                        <div class="h-full">"Left"</div>
                    </resizable::ResizablePanel>
                    <resizable::ResizableHandle label="Resize limits" />
                    <resizable::ResizablePanel default_size=50.0 min_size=20.0>
                        <div class="h-full">"Right"</div>
                    </resizable::ResizablePanel>
                </resizable::ResizablePanelGroup>
            </div>
        }) else {
            return;
        };
        let handle = app
            .query_one(&Query::by_role(AccessRole::Separator).name("Resize limits"))
            .expect("separator")
            .node_id();
        let access = &app.access_map()[&handle];
        assert_eq!(access.role, AccessRole::Separator);
        assert_eq!(access.value.as_deref(), Some("50"));
        assert_eq!(access.numeric_value, Some(50.0));
        assert_eq!(access.min_numeric_value, Some(20.0));
        assert_eq!(access.max_numeric_value, Some(70.0));

        // Dragging past either bound stops at the panel's min and max.
        let center = app.tree().node(handle).expect("handle").bounds().center();
        app.drag(center, Point::new(center.x - 320.0, center.y))
            .expect("drag left");
        settle(&mut app);
        assert!((sizes.get()[0] - 20.0).abs() < 1e-6, "{:?}", sizes.get());
        let center = app.tree().node(handle).expect("handle").bounds().center();
        app.drag(center, Point::new(center.x + 320.0, center.y))
            .expect("drag right");
        settle(&mut app);
        assert!((sizes.get()[0] - 70.0).abs() < 1e-6, "{:?}", sizes.get());

        // Keyboard limits: Home/End reach the bounds and arrows stop there.
        app.click(Query::by_role(AccessRole::Separator).name("Resize limits"))
            .expect("focus separator");
        app.key("Home").expect("home");
        settle(&mut app);
        assert!((sizes.get()[0] - 20.0).abs() < 1e-6, "{:?}", sizes.get());
        app.key("ArrowLeft").expect("arrow at min");
        settle(&mut app);
        assert!((sizes.get()[0] - 20.0).abs() < 1e-6, "{:?}", sizes.get());
        app.key("ArrowRight").expect("arrow right");
        settle(&mut app);
        assert!((sizes.get()[0] - 21.0).abs() < 1e-6, "{:?}", sizes.get());
        app.key("End").expect("end");
        settle(&mut app);
        assert!((sizes.get()[0] - 70.0).abs() < 1e-6, "{:?}", sizes.get());
        app.key("ArrowRight").expect("arrow at max");
        settle(&mut app);
        assert!((sizes.get()[0] - 70.0).abs() < 1e-6, "{:?}", sizes.get());
        let access = &app.access_map()[&handle];
        assert_eq!(access.value.as_deref(), Some("70"));
        assert_eq!(access.numeric_value, Some(70.0));
    }

    #[test]
    fn registry_resizable_vertical_nested_and_window_resize() {
        let Some(mut app) = headless_app(view! {
            <div class="h-60 w-72 bg-background text-foreground">
                {resizable::nested_and_collapsible()}
            </div>
        }) else {
            return;
        };
        // The vertical group has top/bottom panels and a horizontal handle.
        let outer = app
            .query_one(&Query::by_role(AccessRole::Separator).name("Resize header"))
            .expect("outer handle");
        let outer_id = outer.node_id();
        assert_eq!(
            attr(&app, outer_id, "aria-orientation").as_deref(),
            Some("horizontal")
        );
        let style = app.tree().node(outer_id).expect("handle").computed_style();
        assert_eq!(style.cursor, rui::CursorStyle::ResizeVertical);
        let before = app.access_map()[&outer_id].numeric_value.expect("value");
        let center = app.tree().node(outer_id).expect("handle").bounds().center();
        app.drag(center, Point::new(center.x, center.y + 18.0))
            .expect("drag down");
        settle(&mut app);
        let after = app.access_map()[&outer_id].numeric_value.expect("value");
        assert!(after > before, "{before} -> {after}");

        // The nested horizontal group keeps its own sizes.
        let inner = app
            .query_one(&Query::by_role(AccessRole::Separator).name("Resize columns"))
            .expect("inner handle");
        let inner_id = inner.node_id();
        assert_eq!(
            attr(&app, inner_id, "aria-orientation").as_deref(),
            Some("vertical")
        );
        assert_eq!(app.access_map()[&inner_id].numeric_value, Some(50.0));

        // Sizes are percentages, so a larger window keeps the ratio.
        use rui::core::FrameServices;
        use rui::test::Harness;
        let sizes = signal(vec![30.0, 70.0]);
        let mut harness = Harness::new();
        harness.mount(view! {
            <div class="h-40 w-full bg-background text-foreground">
                <resizable::ResizablePanelGroup
                    sizes={sizes}
                    on_sizes_change={move |next: Vec<f64>| sizes.set(next)}
                >
                    <resizable::ResizablePanel default_size=30.0><div>"A"</div></resizable::ResizablePanel>
                    <resizable::ResizableHandle label="Resize" />
                    <resizable::ResizablePanel default_size=70.0><div>"B"</div></resizable::ResizablePanel>
                </resizable::ResizablePanelGroup>
            </div>
        });
        let mut layout = rui::backend::TaffyLayoutEngine::new();
        let mut text = rui::text_backend::ParleyTextSystem::without_system_fonts();
        for width in [400.0_f32, 800.0] {
            let mut services = FrameServices::new(&mut layout, &mut text);
            harness.frame(
                &mut services,
                Size::new(width, 200.0),
                1.0,
                std::time::Instant::now(),
            );
            let widths: Vec<f32> = harness
                .tree()
                .nodes()
                .filter(|node| {
                    node.classes()
                        .iter()
                        .any(|class| class.source().contains("resizable-panel-size"))
                })
                .map(|node| node.bounds().size.width)
                .collect();
            assert_eq!(widths.len(), 2);
            let ratio = widths[0] / (widths[0] + widths[1]);
            assert!((ratio - 0.30).abs() < 0.02, "{width}: {widths:?}");
            assert!(widths.iter().all(|width| width.is_finite() && *width > 0.0));
        }
    }

    fn sheet_app(open: Signal<bool>) -> impl View {
        view! {
            <div class="p-4">
                <sheet::Sheet open={open} on_open_change={move |next: bool| open.set(next)}>
                    <sheet::SheetTrigger label="Open sheet">"Open sheet"</sheet::SheetTrigger>
                    <sheet::SheetOverlay />
                    <sheet::SheetContent content={move || view! {
                        <>
                            <sheet::SheetHeader>
                                <sheet::SheetTitle>"Edit profile"</sheet::SheetTitle>
                                <sheet::SheetDescription>"Update your details."</sheet::SheetDescription>
                            </sheet::SheetHeader>
                            <sheet::SheetBody label="Sheet content">
                                <For each={(1..=14).collect::<Vec<u32>>()} key={|item: &u32| *item}>
                                    <p class="mb-4 text-sm leading-normal">
                                        {format!("Line {item}: Some sheet body content that needs to scroll.")}
                                    </p>
                                </For>
                            </sheet::SheetBody>
                            <sheet::SheetFooter>
                                <sheet::SheetClose label="Cancel">"Cancel"</sheet::SheetClose>
                            </sheet::SheetFooter>
                        </>
                    }} />
                </sheet::Sheet>
            </div>
        }
    }

    #[test]
    fn registry_sheet_opens_from_all_sides_scrolls_and_closes() {
        let open = signal(false);
        let Some(mut app) = headless_app(sheet_app(open)) else {
            return;
        };
        app.click(Query::by_role(AccessRole::Button).name("Open sheet"))
            .expect("open");
        app.advance_time(Duration::ZERO).expect("open frame");
        settle(&mut app);
        // Let the 500ms slide-in finish: query bounds are painted, so mid-
        // animation they still show the off-screen start position.
        app.advance_time(Duration::from_millis(600))
            .expect("entrance animation");
        let dialog = app
            .query_one(&Query::by_role(AccessRole::Dialog))
            .expect("sheet panel");
        let id = dialog.node_id();
        assert_eq!(attr(&app, id, "aria-modal").as_deref(), Some("true"));
        assert_eq!(attr(&app, id, "data-state").as_deref(), Some("open"));
        let labelled = attr(&app, id, "aria-labelledby").expect("labelledby");
        let described = attr(&app, id, "aria-describedby").expect("describedby");
        assert!(!labelled.is_empty() && !described.is_empty());
        let sources = app_class_sources(&app);
        assert!(
            sources.iter().any(|source| {
                source.contains("slide-in-from-right")
                    && source.contains("slide-out-to-right")
                    && source.contains("data-[state=open]:duration-500")
                    && source.contains("motion-reduce:animate-none")
            }),
            "side animation and motion-reduce: {sources:?}"
        );

        // Focus stays inside the sheet while tabbing.
        let dialog_id = id;
        for step in 0..12 {
            app.key("Tab").expect("tab within sheet");
            let focused_node = app
                .tree()
                .focus()
                .focused()
                .unwrap_or_else(|| panic!("focus stays in sheet at tab {step}"));
            let mut current = Some(focused_node);
            let mut inside = false;
            while let Some(node) = current {
                if node == dialog_id {
                    inside = true;
                    break;
                }
                current = app.tree().node(node).and_then(|node| node.parent());
            }
            assert!(
                inside,
                "focus escaped the sheet at tab {step}: {focused_node:?}"
            );
        }

        // Right side: the panel is flush to the right edge and capped by sm:max-w-sm.
        let panel = dialog.bounds;
        assert!(
            (panel.origin.x + panel.size.width - 640.0).abs() < 1.0,
            "{panel:?}"
        );
        assert!(
            panel.size.width > 100.0 && panel.size.width <= 384.5,
            "{panel:?}"
        );
        assert_eq!(panel.origin.y, 0.0);
        assert!((panel.size.height - 480.0).abs() < 1.0);

        // The body scrolls between a fixed header and footer.
        let title = app
            .query_one(&Query::by_role(AccessRole::Heading).name("Edit profile"))
            .expect("title")
            .bounds;
        let footer = app
            .query_one(&Query::by_role(AccessRole::Button).name("Cancel"))
            .expect("footer")
            .bounds;
        assert!(title.origin.y >= panel.origin.y);
        assert!(footer.origin.y + footer.size.height <= panel.origin.y + panel.size.height);
        let viewport_id = app
            .tree()
            .nodes()
            .find(|node| attr(&app, node.id(), "data-scroll-area-viewport").is_some())
            .expect("body viewport")
            .id();
        let viewport_bounds = app.tree().node(viewport_id).expect("viewport").bounds();
        assert!(viewport_bounds.size.height >= 64.0, "{viewport_bounds:?}");
        for _ in 0..8 {
            if focused(&mut app)
                .and_then(|element| element.name)
                .as_deref()
                == Some("Sheet content")
            {
                break;
            }
            app.key("Tab").expect("tab");
        }
        assert_eq!(
            focused(&mut app).and_then(|element| element.name),
            Some(String::from("Sheet content"))
        );
        app.key("PageDown").expect("scroll body");
        settle(&mut app);
        assert!(app.tree().scroll_offset(viewport_id).y > 0.0);

        // Escape closes and returns focus to the trigger.
        app.key("Escape").expect("escape");
        app.advance_time(Duration::from_millis(500))
            .expect("settle");
        assert!(
            app.query(&Query::by_role(AccessRole::Dialog))
                .expect("query")
                .is_empty()
        );
        assert_eq!(
            focused(&mut app).and_then(|element| element.name),
            Some(String::from("Open sheet"))
        );

        // The corner close button closes too.
        app.click(Query::by_role(AccessRole::Button).name("Open sheet"))
            .expect("reopen");
        app.advance_time(Duration::ZERO).expect("open frame");
        // Let the 500ms slide-in finish so the painted close button is inside
        // the window before clicking it.
        app.advance_time(Duration::from_millis(600))
            .expect("entrance animation");
        app.click(Query::by_role(AccessRole::Button).name("Close"))
            .expect("close");
        app.advance_time(Duration::from_millis(500))
            .expect("settle");
        assert!(
            app.query(&Query::by_role(AccessRole::Dialog))
                .expect("query")
                .is_empty()
        );
    }

    #[test]
    fn registry_sheet_reduced_motion_opens_at_the_end_state() {
        let open = signal(false);
        let Some(mut app) = headless_app(sheet_app(open)) else {
            return;
        };
        app.tree_mut().set_reduced_motion(true);
        app.click(Query::by_role(AccessRole::Button).name("Open sheet"))
            .expect("open");
        app.advance_time(Duration::ZERO).expect("open frame");
        assert!(
            app.animations_idle(),
            "sheet must skip animations under reduced motion"
        );
        let panel = app
            .query_one(&Query::by_role(AccessRole::Dialog))
            .expect("panel")
            .bounds;
        assert!(
            (panel.origin.x + panel.size.width - 640.0).abs() < 1.0,
            "panel starts at its final position: {panel:?}"
        );
        let first = app.screenshot().expect("first");
        app.advance_time(Duration::from_millis(200)).expect("wait");
        let second = app.screenshot().expect("second");
        assert_eq!(first.data, second.data);

        app.key("Escape").expect("escape");
        app.advance_time(Duration::ZERO).expect("close frame");
        assert!(
            app.query(&Query::by_role(AccessRole::Dialog))
                .expect("query")
                .is_empty(),
            "sheet closes without an exit animation under reduced motion"
        );
    }

    #[test]
    fn registry_sheet_sides_anchor_to_the_four_edges() {
        for (side, class_needle) in [
            (sheet::Side::Top, "slide-in-from-top"),
            (sheet::Side::Bottom, "slide-in-from-bottom"),
            (sheet::Side::Left, "slide-in-from-left"),
            (sheet::Side::Right, "slide-in-from-right"),
        ] {
            let Some(mut app) = headless_app(view! {
                <div class="h-full w-full bg-background">
                    <sheet::Sheet open={true}>
                        <sheet::SheetOverlay />
                        <sheet::SheetContent side={side} content={move || view! {
                            <>
                                <sheet::SheetHeader>
                                    <sheet::SheetTitle>"Panel"</sheet::SheetTitle>
                                    <sheet::SheetDescription>"Side panel"</sheet::SheetDescription>
                                </sheet::SheetHeader>
                            </>
                        }} />
                    </sheet::Sheet>
                </div>
            }) else {
                return;
            };
            app.advance_time(Duration::ZERO).expect("frame");
            // Let the 500ms slide-in finish: query bounds are painted, so
            // mid-animation they still show the off-screen start position.
            app.advance_time(Duration::from_millis(600))
                .expect("entrance animation");
            let panel = app
                .query_one(&Query::by_role(AccessRole::Dialog))
                .expect("panel")
                .bounds;
            assert!(
                app_class_sources(&app)
                    .iter()
                    .any(|source| source.contains(class_needle)),
                "{side:?}: {class_needle}"
            );
            match side {
                sheet::Side::Top => {
                    assert_eq!(panel.origin.y, 0.0);
                    assert_eq!(panel.size.width, 640.0);
                }
                sheet::Side::Bottom => {
                    assert!(
                        (panel.origin.y + panel.size.height - 480.0).abs() < 1.0,
                        "{panel:?}"
                    );
                    assert_eq!(panel.size.width, 640.0);
                }
                sheet::Side::Left => {
                    assert_eq!(panel.origin.x, 0.0);
                    assert_eq!(panel.origin.y, 0.0);
                }
                sheet::Side::Right => {
                    assert!(
                        (panel.origin.x + panel.size.width - 640.0).abs() < 1.0,
                        "{panel:?}"
                    );
                    assert_eq!(panel.origin.y, 0.0);
                }
            }
        }
    }

    #[component]
    fn SidebarShortcutProbe() -> impl View {
        let sidebar = sidebar::use_sidebar();
        view! {
            <button
                class="h-8 rounded-md border border-border px-3 text-sm"
                on:click={move |_cx: &mut EventCtx<'_>| sidebar.toggle()}
            >
                "Toggle from context"
            </button>
        }
    }

    fn sidebar_frame(open: Prop<bool>, collapsible: sidebar::Collapsible) -> impl View {
        view! {
            <div class="flex h-full w-full bg-background text-foreground">
                <sidebar::SidebarProvider open={open} class="h-full">
                    <sidebar::Sidebar collapsible={collapsible}>
                        <sidebar::SidebarHeader>
                            <span>"Sidebar header"</span>
                        </sidebar::SidebarHeader>
                        <sidebar::SidebarContent>
                            <sidebar::SidebarGroup>
                                <sidebar::SidebarGroupLabel>"Platform"</sidebar::SidebarGroupLabel>
                                <sidebar::SidebarGroupContent>
                                    <sidebar::SidebarMenu>
                                        <sidebar::SidebarMenuItem>
                                            <sidebar::SidebarMenuButton
                                                icon={rui::icons::HOUSE}
                                                tooltip="Home"
                                                label="Home"
                                                active=true
                                            >
                                                "Home"
                                            </sidebar::SidebarMenuButton>
                                            <sidebar::SidebarMenuBadge>"3"</sidebar::SidebarMenuBadge>
                                        </sidebar::SidebarMenuItem>
                                        <sidebar::SidebarMenuItem>
                                            <sidebar::SidebarMenuButton
                                                icon={rui::icons::INBOX}
                                                tooltip="Inbox"
                                                label="Inbox"
                                            >
                                                "Inbox"
                                            </sidebar::SidebarMenuButton>
                                        </sidebar::SidebarMenuItem>
                                    </sidebar::SidebarMenu>
                                </sidebar::SidebarGroupContent>
                            </sidebar::SidebarGroup>
                        </sidebar::SidebarContent>
                        <sidebar::SidebarRail />
                    </sidebar::Sidebar>
                    <sidebar::SidebarInset>
                        <div class="flex h-12 items-center gap-2 px-3">
                            <sidebar::SidebarTrigger label="Toggle navigation" />
                            <span>"Main content"</span>
                        </div>
                    </sidebar::SidebarInset>
                </sidebar::SidebarProvider>
            </div>
        }
    }

    #[test]
    fn registry_sidebar_trigger_and_rail_toggle() {
        let Some(mut app) = headless_app(sidebar_frame(
            Prop::Value(true),
            sidebar::Collapsible::Offcanvas,
        )) else {
            return;
        };
        let trigger = Query::by_role(AccessRole::Button).name("Toggle navigation");
        let rail = Query::by_role(AccessRole::Button).name("Toggle sidebar");
        let content = Query::by_text("Inbox");
        let state = |app: &HeadlessApp| {
            app.tree()
                .nodes()
                .find(|node| attr(app, node.id(), "data-slot").as_deref() == Some("sidebar"))
                .and_then(|node| attr(app, node.id(), "data-state"))
        };
        assert_eq!(state(&app).as_deref(), Some("expanded"));
        app.query_one(&content).expect("content visible");

        app.click(trigger.clone()).expect("trigger closes");
        settle(&mut app);
        assert_eq!(state(&app).as_deref(), Some("collapsed"));
        assert!(app.query(&content).expect("query").is_empty());
        app.click(trigger.clone()).expect("trigger opens");
        settle(&mut app);
        assert_eq!(state(&app).as_deref(), Some("expanded"));
        app.query_one(&content).expect("content visible again");

        app.click(rail).expect("rail closes");
        settle(&mut app);
        assert_eq!(state(&app).as_deref(), Some("collapsed"));
        assert!(app.query(&content).expect("query").is_empty());
        app.click(trigger).expect("trigger opens again");
        settle(&mut app);
        app.query_one(&content).expect("content visible");
    }

    #[test]
    fn registry_sidebar_controlled_state_and_context_toggle() {
        let open = signal(true);
        let changes = Rc::new(RefCell::new(Vec::<bool>::new()));
        let recorded = changes.clone();
        let Some(mut app) = headless_app(view! {
            <div class="flex h-full w-full bg-background text-foreground">
                <sidebar::SidebarProvider
                    open={open}
                    class="h-full"
                    on_open_change={move |next: bool| recorded.borrow_mut().push(next)}
                >
                    <sidebar::Sidebar>
                        <sidebar::SidebarContent>
                            <span>"Controlled content"</span>
                        </sidebar::SidebarContent>
                        <sidebar::SidebarRail />
                    </sidebar::Sidebar>
                    <sidebar::SidebarInset>
                        <div class="flex h-12 items-center gap-2 px-3">
                            <sidebar::SidebarTrigger label="Toggle navigation" />
                            <SidebarShortcutProbe />
                        </div>
                    </sidebar::SidebarInset>
                </sidebar::SidebarProvider>
            </div>
        }) else {
            return;
        };
        let content = Query::by_text("Controlled content");
        app.query_one(&content).expect("initially open");
        app.click(Query::by_role(AccessRole::Button).name("Toggle navigation"))
            .expect("toggle request");
        settle(&mut app);
        // The callback fires, but the controlled binding stays open.
        assert_eq!(*changes.borrow(), vec![false]);
        app.query_one(&content)
            .expect("controlled state does not change alone");
        assert_eq!(
            app.query(&Query::by_text("Controlled content"))
                .expect("query")
                .len(),
            1
        );

        // The context toggle can be called from another handler.
        app.click(Query::by_role(AccessRole::Button).name("Toggle from context"))
            .expect("context toggle");
        settle(&mut app);
        assert_eq!(*changes.borrow(), vec![false, false]);

        // The owner's binding changes the sidebar.
        open.set(false);
        settle(&mut app);
        assert!(
            app.query(&content).expect("query").is_empty(),
            "offcanvas content leaves the tree"
        );
        assert!(
            app.query(&Query::by_role(AccessRole::Button).name("Home"))
                .expect("query")
                .is_empty()
        );
    }

    #[test]
    fn registry_sidebar_provider_shortcut_toggles_once_and_cleans_up() {
        let visible = signal(true);
        let open = signal(true);
        let changes = Rc::new(RefCell::new(Vec::<bool>::new()));
        let recorded = changes.clone();
        let Some(mut app) = headless_app(view! {
            <div class="flex h-full w-full bg-background text-foreground">
                <Show when={visible}>
                    <sidebar::SidebarProvider
                        open={open}
                        class="h-full"
                        on_open_change={{
                            let recorded = recorded.clone();
                            move |next: bool| {
                                recorded.borrow_mut().push(next);
                                open.set(next);
                            }
                        }}
                    >
                        <sidebar::Sidebar>
                            <sidebar::SidebarContent>
                                <span>"Sidebar shortcut content"</span>
                            </sidebar::SidebarContent>
                        </sidebar::Sidebar>
                    </sidebar::SidebarProvider>
                </Show>
            </div>
        }) else {
            return;
        };
        let content = Query::by_text("Sidebar shortcut content");
        let state = |app: &HeadlessApp| {
            app.tree()
                .nodes()
                .find(|node| attr(app, node.id(), "data-slot").as_deref() == Some("sidebar"))
                .and_then(|node| attr(app, node.id(), "data-state"))
        };
        let shortcut = command_modifiers();
        settle(&mut app);
        assert_eq!(state(&app).as_deref(), Some("expanded"));

        // One press toggles once, even without focus inside the sidebar.
        app.key_with("b", shortcut).expect("shortcut");
        settle(&mut app);
        assert_eq!(changes.borrow().as_slice(), [false]);
        assert_eq!(state(&app).as_deref(), Some("collapsed"));
        assert!(app.query(&content).expect("query").is_empty());

        app.key_with("b", shortcut).expect("shortcut");
        settle(&mut app);
        assert_eq!(changes.borrow().as_slice(), [false, true]);
        assert_eq!(state(&app).as_deref(), Some("expanded"));
        app.query_one(&content).expect("content visible again");

        app.key("b").expect("plain key");
        settle(&mut app);
        assert_eq!(changes.borrow().as_slice(), [false, true]);

        // Disposing the provider removes its shortcut.
        visible.set(false);
        settle(&mut app);
        app.key_with("b", shortcut).expect("unmounted shortcut");
        settle(&mut app);
        assert_eq!(
            changes.borrow().as_slice(),
            [false, true],
            "the unmounted provider no longer reacts"
        );

        visible.set(true);
        settle(&mut app);
        app.key_with("b", shortcut).expect("remounted shortcut");
        settle(&mut app);
        assert_eq!(changes.borrow().as_slice(), [false, true, false]);
    }

    #[test]
    fn registry_sidebar_offcanvas_content_is_inert_and_focusable_when_open() {
        let open = signal(true);
        let Some(mut app) = headless_app(view! {
            <div class="flex h-full w-full bg-background text-foreground">
                <sidebar::SidebarProvider open={open} on_open_change={move |next: bool| open.set(next)} class="h-full">
                    <sidebar::Sidebar>
                        <sidebar::SidebarContent>
                            <sidebar::SidebarInput label="Search" placeholder="Search..." />
                            <sidebar::SidebarMenu>
                                <sidebar::SidebarMenuItem>
                                    <sidebar::SidebarMenuButton label="Home">"Home"</sidebar::SidebarMenuButton>
                                </sidebar::SidebarMenuItem>
                            </sidebar::SidebarMenu>
                        </sidebar::SidebarContent>
                        <sidebar::SidebarRail />
                    </sidebar::Sidebar>
                    <sidebar::SidebarInset>
                        <div class="flex h-12 items-center gap-2 px-3">
                            <sidebar::SidebarTrigger label="Toggle navigation" />
                        </div>
                    </sidebar::SidebarInset>
                </sidebar::SidebarProvider>
            </div>
        }) else {
            return;
        };
        let search = Query::by_role(AccessRole::TextInput).name("Search");
        let home = Query::by_role(AccessRole::Button).name("Home");
        app.query_one(&search).expect("search visible");
        app.click(Query::by_role(AccessRole::Button).name("Toggle navigation"))
            .expect("close");
        settle(&mut app);
        assert!(app.query(&search).expect("query").is_empty());
        assert!(app.query(&home).expect("query").is_empty());
        // Tabbing never reaches the closed offcanvas content.
        for _ in 0..4 {
            app.key("Tab").expect("tab");
            if let Some(element) = focused(&mut app) {
                assert_ne!(element.name.as_deref(), Some("Home"));
                assert_ne!(element.name.as_deref(), Some("Search"));
            }
        }
        open.set(true);
        settle(&mut app);
        app.query_one(&search).expect("search focusable again");
        app.click(search).expect("focus search");
        assert_eq!(
            focused(&mut app).and_then(|element| element.name),
            Some(String::from("Search"))
        );
    }

    #[test]
    fn registry_sidebar_icon_mode_keeps_names_and_shows_tooltips_only_collapsed() {
        let open = signal(true);
        let Some(mut app) = headless_app(view! {
            <div class="flex h-full w-full bg-background text-foreground">
                <sidebar::SidebarProvider open={open} on_open_change={move |next: bool| open.set(next)} class="h-full">
                    <sidebar::Sidebar collapsible={sidebar::Collapsible::Icon}>
                        <sidebar::SidebarContent>
                            <sidebar::SidebarGroup>
                                <sidebar::SidebarGroupLabel>"Platform"</sidebar::SidebarGroupLabel>
                                <sidebar::SidebarGroupContent>
                                    <sidebar::SidebarMenu>
                                        <sidebar::SidebarMenuItem>
                                            <sidebar::SidebarMenuButton icon={rui::icons::HOUSE} tooltip="Home">
                                                "Home"
                                            </sidebar::SidebarMenuButton>
                                            <sidebar::SidebarMenuBadge>"9"</sidebar::SidebarMenuBadge>
                                        </sidebar::SidebarMenuItem>
                                        <sidebar::SidebarMenuItem>
                                            <sidebar::SidebarMenuButton icon={rui::icons::INBOX} tooltip="Inbox" label="Inbox">
                                                "Inbox"
                                            </sidebar::SidebarMenuButton>
                                        </sidebar::SidebarMenuItem>
                                    </sidebar::SidebarMenu>
                                </sidebar::SidebarGroupContent>
                            </sidebar::SidebarGroup>
                            <sidebar::SidebarMenuSub>
                                <sidebar::SidebarMenuSubItem>
                                    <sidebar::SidebarMenuSubButton label="Nested">"Nested"</sidebar::SidebarMenuSubButton>
                                </sidebar::SidebarMenuSubItem>
                            </sidebar::SidebarMenuSub>
                        </sidebar::SidebarContent>
                        <sidebar::SidebarRail />
                    </sidebar::Sidebar>
                    <sidebar::SidebarInset>
                        <div class="flex h-12 items-center gap-2 px-3">
                            <sidebar::SidebarTrigger label="Toggle navigation" />
                        </div>
                    </sidebar::SidebarInset>
                </sidebar::SidebarProvider>
            </div>
        }) else {
            return;
        };
        let home = Query::by_role(AccessRole::Button).name("Home");
        let inbox = Query::by_role(AccessRole::Button).name("Inbox");
        app.query_one(&home).expect("Home accessible when expanded");
        app.query_one(&inbox)
            .expect("Inbox accessible when expanded");
        // Expanded: hover shows no tooltip, labels and badges are visible.
        app.hover(home.clone()).expect("hover expanded");
        app.advance_time(Duration::ZERO).expect("hover frame");
        assert!(
            app.query(&Query::by_role(AccessRole::Tooltip))
                .expect("query")
                .is_empty(),
            "tooltip stays closed while expanded"
        );
        app.query_one(&Query::by_text("9")).expect("badge visible");
        app.query_one(&Query::by_text("Platform"))
            .expect("group label visible");
        app.query_one(&Query::by_text("Nested"))
            .expect("sub menu visible");

        // Collapsed icon mode: labels, badges, sub menus, and group labels hide,
        // buttons keep their names, and the tooltip opens on hover.
        open.set(false);
        settle(&mut app);
        app.query_one(&home)
            .expect("Home keeps its name in icon mode");
        app.query_one(&inbox)
            .expect("Inbox keeps its name in icon mode");
        assert!(app.query(&Query::by_text("9")).expect("query").is_empty());
        assert!(
            app.query(&Query::by_text("Platform"))
                .expect("query")
                .is_empty()
        );
        assert!(
            app.query(&Query::by_text("Nested"))
                .expect("query")
                .is_empty()
        );
        let home_node = app.query_one(&home).expect("Home").node_id();
        let home_bounds = app.tree().node(home_node).expect("home").bounds();
        assert!(
            (home_bounds.size.width - 32.0).abs() < 0.5,
            "{home_bounds:?}"
        );
        app.hover(home).expect("hover collapsed");
        app.advance_time(Duration::ZERO)
            .expect("tooltip timer frame");
        let tooltip = app
            .query_one(&Query::by_role(AccessRole::Tooltip))
            .expect("tooltip opens while collapsed");
        assert_eq!(
            attr(&app, tooltip.node_id(), "data-state").as_deref(),
            Some("open")
        );
        assert!(
            app.query(&Query::by_text("Home")).expect("query").len() >= 2,
            "tooltip text"
        );

        open.set(true);
        settle(&mut app);
        assert!(
            app.query(&Query::by_role(AccessRole::Tooltip))
                .expect("query")
                .is_empty(),
            "tooltip closes when expanded again"
        );
        app.query_one(&Query::by_text("9")).expect("badge back");
    }

    #[test]
    fn registry_sidebar_drag_and_keyboard_resize_limits_and_report_width() {
        let open = signal(true);
        let reported = Rc::new(Cell::new(0.0_f64));
        let sink = reported.clone();
        let Some(mut app) = headless_app(view! {
            <div class="flex h-full w-full bg-background text-foreground">
                <sidebar::SidebarProvider
                    open={open}
                    width={256.0}
                    on_open_change={move |next: bool| open.set(next)}
                    on_width_change={move |next: f64| sink.set(next)}
                    class="h-full"
                >
                    <sidebar::Sidebar resizable=true min_width=200.0 max_width=320.0>
                        <sidebar::SidebarContent>
                            <sidebar::SidebarMenu>
                                <sidebar::SidebarMenuItem>
                                    <sidebar::SidebarMenuButton label="Home">"Home"</sidebar::SidebarMenuButton>
                                </sidebar::SidebarMenuItem>
                            </sidebar::SidebarMenu>
                        </sidebar::SidebarContent>
                        <sidebar::SidebarRail />
                    </sidebar::Sidebar>
                    <sidebar::SidebarInset>
                        <div class="flex h-12 items-center gap-2 px-3">
                            <sidebar::SidebarTrigger label="Toggle navigation" />
                        </div>
                    </sidebar::SidebarInset>
                </sidebar::SidebarProvider>
            </div>
        }) else {
            return;
        };
        let sidebar_width = |app: &HeadlessApp| {
            app.tree()
                .nodes()
                .find(|node| attr(app, node.id(), "data-slot").as_deref() == Some("sidebar"))
                .expect("sidebar root")
                .bounds()
                .size
                .width
        };
        let rail = Query::by_role(AccessRole::Separator).name("Resize sidebar");
        let rail_id = app.query_one(&rail).expect("resizable rail").node_id();
        assert_eq!(app.access_map()[&rail_id].numeric_value, Some(256.0));
        assert_eq!(app.access_map()[&rail_id].min_numeric_value, Some(200.0));
        assert_eq!(app.access_map()[&rail_id].max_numeric_value, Some(320.0));
        assert_eq!(
            attr(&app, rail_id, "aria-orientation").as_deref(),
            Some("vertical")
        );

        // Drag right past max clamps at 320 and reports the width.
        let center = app.tree().node(rail_id).expect("rail").bounds().center();
        drag_primary(&mut app, center, Point::new(center.x + 300.0, center.y));
        settle(&mut app);
        assert_eq!(reported.get(), 320.0);
        assert!(open.get(), "drag must not toggle");
        assert!((sidebar_width(&app) - 320.0).abs() < 0.5);
        let rail_id = app.query_one(&rail).expect("rail").node_id();
        assert_eq!(app.access_map()[&rail_id].numeric_value, Some(320.0));

        // Drag left past min clamps at 200.
        let center = app.tree().node(rail_id).expect("rail").bounds().center();
        drag_primary(&mut app, center, Point::new(center.x - 400.0, center.y));
        settle(&mut app);
        assert_eq!(reported.get(), 200.0);
        assert!(open.get(), "drag release must not toggle");
        assert!((sidebar_width(&app) - 200.0).abs() < 0.5);

        // Clicking the separator focuses it without toggling.
        app.click(rail.clone()).expect("focus rail");
        settle(&mut app);
        assert!(open.get(), "click in resizable mode must not toggle");
        assert_eq!(
            focused(&mut app).map(|element| element.role),
            Some(AccessRole::Separator)
        );
        app.key("End").expect("end");
        settle(&mut app);
        assert_eq!(reported.get(), 320.0);
        app.key("ArrowRight").expect("arrow at max");
        settle(&mut app);
        assert_eq!(reported.get(), 320.0);
        app.key("Home").expect("home");
        settle(&mut app);
        assert_eq!(reported.get(), 200.0);
        app.key("ArrowLeft").expect("arrow at min");
        settle(&mut app);
        assert_eq!(reported.get(), 200.0);
        app.key("ArrowRight").expect("arrow right");
        settle(&mut app);
        assert_eq!(reported.get(), 216.0);
        let rail_id = app.query_one(&rail).expect("rail").node_id();
        assert_eq!(app.access_map()[&rail_id].numeric_value, Some(216.0));
        assert_eq!(app.access_map()[&rail_id].value.as_deref(), Some("216"));
    }

    #[test]
    fn registry_sidebar_right_side_mirrors_drag_direction() {
        let reported = Rc::new(Cell::new(0.0_f64));
        let sink = reported.clone();
        let Some(mut app) = headless_app(view! {
            <div class="flex h-full w-full bg-background text-foreground">
                <sidebar::SidebarProvider
                    width={256.0}
                    on_width_change={move |next: f64| sink.set(next)}
                    class="h-full"
                >
                    <sidebar::Sidebar side={sidebar::Side::Right} resizable=true min_width=200.0 max_width=320.0>
                        <sidebar::SidebarContent>
                            <span>"Right sidebar"</span>
                        </sidebar::SidebarContent>
                        <sidebar::SidebarRail />
                    </sidebar::Sidebar>
                    <sidebar::SidebarInset>
                        <span>"Main"</span>
                    </sidebar::SidebarInset>
                </sidebar::SidebarProvider>
            </div>
        }) else {
            return;
        };
        let rail = Query::by_role(AccessRole::Separator).name("Resize sidebar");
        let rail_id = app.query_one(&rail).expect("rail").node_id();
        let center = app.tree().node(rail_id).expect("rail").bounds().center();
        drag_primary(&mut app, center, Point::new(center.x - 40.0, center.y));
        settle(&mut app);
        assert_eq!(reported.get(), 296.0);
        let sidebar_root = app
            .tree()
            .nodes()
            .find(|node| attr(&app, node.id(), "data-slot").as_deref() == Some("sidebar"))
            .expect("root")
            .bounds();
        assert!(
            (sidebar_root.size.width - 296.0).abs() < 0.5,
            "{sidebar_root:?}"
        );
        assert!(
            (sidebar_root.origin.x - (640.0 - 296.0)).abs() < 0.5,
            "{sidebar_root:?}"
        );
        assert_eq!(
            attr(&app, rail_id, "data-slot").as_deref(),
            Some("sidebar-rail")
        );
        let rail_id = app.query_one(&rail).expect("rail").node_id();
        let center = app.tree().node(rail_id).expect("rail").bounds().center();
        drag_primary(&mut app, center, Point::new(center.x + 400.0, center.y));
        settle(&mut app);
        assert_eq!(reported.get(), 200.0);
        let main = app
            .tree()
            .nodes()
            .find(|node| attr(&app, node.id(), "data-slot").as_deref() == Some("sidebar-inset"))
            .expect("inset")
            .bounds();
        assert!((main.origin.x - 0.0).abs() < 0.5, "{main:?}");
    }

    #[test]
    fn registry_sidebar_nested_group_opens_and_closes() {
        let Some(mut app) = headless_app(view! {
            <div class="flex h-full w-full bg-background text-foreground">
                <sidebar::SidebarProvider class="h-full">
                    <sidebar::Sidebar>
                        <sidebar::SidebarContent>
                            <sidebar::SidebarMenu>
                                <sidebar::SidebarMenuItem>
                                    <collapsible::Collapsible open=false class="w-full">
                                        <collapsible::CollapsibleTrigger as_child=true>
                                            <sidebar::SidebarMenuButton
                                                icon={rui::icons::FOLDERS}
                                                tooltip="Projects"
                                                label="Projects"
                                            >
                                                "Projects"
                                            </sidebar::SidebarMenuButton>
                                        </collapsible::CollapsibleTrigger>
                                        <collapsible::CollapsibleContent>
                                            <sidebar::SidebarMenuSub>
                                                <sidebar::SidebarMenuSubItem>
                                                    <sidebar::SidebarMenuSubButton label="Design System">
                                                        "Design System"
                                                    </sidebar::SidebarMenuSubButton>
                                                </sidebar::SidebarMenuSubItem>
                                            </sidebar::SidebarMenuSub>
                                        </collapsible::CollapsibleContent>
                                    </collapsible::Collapsible>
                                </sidebar::SidebarMenuItem>
                            </sidebar::SidebarMenu>
                        </sidebar::SidebarContent>
                    </sidebar::Sidebar>
                    <sidebar::SidebarInset><span>"Main"</span></sidebar::SidebarInset>
                </sidebar::SidebarProvider>
            </div>
        }) else {
            return;
        };
        let trigger = Query::by_role(AccessRole::Button).name("Projects");
        let sub = Query::by_role(AccessRole::Link).name("Design System");
        assert!(app.query(&sub).expect("query").is_empty());
        app.click(trigger.clone()).expect("open nested group");
        settle(&mut app);
        app.query_one(&sub).expect("nested item visible");
        let trigger_node = app.query_one(&trigger).expect("trigger").node_id();
        assert_eq!(
            attr(&app, trigger_node, "aria-expanded").as_deref(),
            Some("true")
        );
        assert_eq!(
            attr(&app, trigger_node, "data-state").as_deref(),
            Some("open")
        );
        app.click(trigger).expect("close nested group");
        settle(&mut app);
        assert!(app.query(&sub).expect("query").is_empty());
    }

    #[test]
    fn registry_sidebar_active_and_disabled_items() {
        let presses = Rc::new(Cell::new(0_u32));
        let active_press = {
            let presses = presses.clone();
            move || presses.set(presses.get() + 1)
        };
        let disabled_press = {
            let presses = presses.clone();
            move || presses.set(presses.get() + 1)
        };
        let sub_presses = Rc::new(Cell::new(0_u32));
        let active_sub_press = {
            let sub_presses = sub_presses.clone();
            move || sub_presses.set(sub_presses.get() + 1)
        };
        let disabled_sub_press = {
            let sub_presses = sub_presses.clone();
            move || sub_presses.set(sub_presses.get() + 1)
        };
        let Some(mut app) = headless_app(view! {
            <div class="flex h-full w-full bg-background text-foreground">
                <sidebar::SidebarProvider class="h-full">
                    <sidebar::Sidebar>
                        <sidebar::SidebarContent>
                            <sidebar::SidebarMenu>
                                <sidebar::SidebarMenuItem>
                                    <sidebar::SidebarMenuButton
                                        label="Active"
                                        active=true
                                        on_press={active_press}
                                    >
                                        "Active"
                                    </sidebar::SidebarMenuButton>
                                </sidebar::SidebarMenuItem>
                                <sidebar::SidebarMenuItem>
                                    <sidebar::SidebarMenuButton
                                        label="Disabled"
                                        disabled=true
                                        on_press={disabled_press}
                                    >
                                        "Disabled"
                                    </sidebar::SidebarMenuButton>
                                </sidebar::SidebarMenuItem>
                                <sidebar::SidebarMenuItem>
                                    <sidebar::SidebarMenuSub>
                                        <sidebar::SidebarMenuSubItem>
                                            <sidebar::SidebarMenuSubButton
                                                label="Active sub"
                                                active=true
                                                on_press={active_sub_press}
                                            >
                                                "Active sub"
                                            </sidebar::SidebarMenuSubButton>
                                        </sidebar::SidebarMenuSubItem>
                                        <sidebar::SidebarMenuSubItem>
                                            <sidebar::SidebarMenuSubButton
                                                label="Disabled sub"
                                                disabled=true
                                                on_press={disabled_sub_press}
                                            >
                                                "Disabled sub"
                                            </sidebar::SidebarMenuSubButton>
                                        </sidebar::SidebarMenuSubItem>
                                    </sidebar::SidebarMenuSub>
                                </sidebar::SidebarMenuItem>
                            </sidebar::SidebarMenu>
                        </sidebar::SidebarContent>
                    </sidebar::Sidebar>
                    <sidebar::SidebarInset><span>"Main"</span></sidebar::SidebarInset>
                </sidebar::SidebarProvider>
            </div>
        }) else {
            return;
        };
        let active = app
            .query_one(&Query::by_role(AccessRole::Button).name("Active"))
            .expect("active");
        let active_id = active.node_id();
        assert_eq!(
            attr(&app, active_id, "data-active").as_deref(),
            Some("true")
        );
        let style = app
            .tree()
            .node(active_id)
            .expect("active node")
            .computed_style();
        assert_eq!(
            style.background_color.to_u8(),
            token_rgba("sidebar-accent", false)
        );
        assert_eq!(
            style.foreground.to_u8(),
            token_rgba("sidebar-accent-foreground", false)
        );
        app.click(Query::by_role(AccessRole::Button).name("Active"))
            .expect("press active");
        assert_eq!(presses.get(), 1);
        let disabled = app
            .query_one(&Query::by_role(AccessRole::Button).name("Disabled"))
            .expect("disabled");
        assert!(disabled.disabled);
        app.click(Query::by_role(AccessRole::Button).name("Disabled"))
            .expect("click disabled");
        assert_eq!(presses.get(), 1, "disabled item ignores clicks");

        let active_sub = app
            .query_one(&Query::by_role(AccessRole::Link).name("Active sub"))
            .expect("active sub");
        let active_sub_id = active_sub.node_id();
        assert_eq!(
            attr(&app, active_sub_id, "data-active").as_deref(),
            Some("true")
        );
        let style = app
            .tree()
            .node(active_sub_id)
            .expect("active sub node")
            .computed_style();
        assert_eq!(
            style.background_color.to_u8(),
            token_rgba("sidebar-accent", false)
        );
        app.click(Query::by_role(AccessRole::Link).name("Active sub"))
            .expect("press active sub");
        assert_eq!(sub_presses.get(), 1);
        let disabled_sub = app
            .query_one(&Query::by_role(AccessRole::Link).name("Disabled sub"))
            .expect("disabled sub");
        assert!(disabled_sub.disabled);
        app.click(Query::by_role(AccessRole::Link).name("Disabled sub"))
            .expect("click disabled sub");
        assert_eq!(sub_presses.get(), 1, "disabled sub item ignores clicks");
    }

    #[test]
    fn registry_sidebar_content_scrolls() {
        let Some(mut app) = headless_app(view! {
            <div class="flex h-48 w-full bg-background text-foreground">
                <sidebar::SidebarProvider class="h-full">
                    <sidebar::Sidebar>
                        <sidebar::SidebarContent>
                            <For each={(1..=20).collect::<Vec<u32>>()} key={|item: &u32| *item}>
                                <div class="h-8 shrink-0 text-sm">{format!("Row {item}")}</div>
                            </For>
                        </sidebar::SidebarContent>
                    </sidebar::Sidebar>
                    <sidebar::SidebarInset><span>"Main"</span></sidebar::SidebarInset>
                </sidebar::SidebarProvider>
            </div>
        }) else {
            return;
        };
        let content = app
            .tree()
            .nodes()
            .find(|node| attr(&app, node.id(), "data-slot").as_deref() == Some("sidebar-content"))
            .expect("sidebar content")
            .id();
        let center = app.tree().node(content).expect("content").bounds().center();
        app.scroll(center, 0.0, 120.0).expect("scroll content");
        settle(&mut app);
        assert!(
            app.tree().scroll_offset(content).y > 0.0,
            "sidebar content scrolls"
        );
    }

    #[test]
    fn registry_sidebar_text_meets_contrast_in_light_and_dark() {
        let mut failures = Vec::new();
        for dark in [false, true] {
            let mode = if dark { "dark" } else { "light" };
            let Some(mut app) = headless_app(view! {
                <div class="flex h-full w-full bg-background text-foreground">
                    <sidebar::SidebarProvider class="h-full">
                        <sidebar::Sidebar class="w-64">
                            <sidebar::SidebarHeader>
                                <div class="flex items-center gap-2 p-2">
                                    <span class="flex size-6 items-center justify-center rounded-md bg-sidebar-primary text-xs font-bold text-sidebar-primary-foreground">
                                        "A"
                                    </span>
                                    <span class="text-sm font-semibold text-sidebar-foreground">"Acme Inc"</span>
                                </div>
                            </sidebar::SidebarHeader>
                            <sidebar::SidebarContent>
                                <sidebar::SidebarGroup>
                                    <sidebar::SidebarGroupLabel>"Platform"</sidebar::SidebarGroupLabel>
                                    <sidebar::SidebarGroupContent>
                                        <sidebar::SidebarMenu>
                                            <sidebar::SidebarMenuItem>
                                                <sidebar::SidebarMenuButton label="Home">"Home"</sidebar::SidebarMenuButton>
                                            </sidebar::SidebarMenuItem>
                                            <sidebar::SidebarMenuItem>
                                                <sidebar::SidebarMenuButton label="Inbox" active=true>
                                                    "Inbox"
                                                </sidebar::SidebarMenuButton>
                                                <sidebar::SidebarMenuBadge>"24"</sidebar::SidebarMenuBadge>
                                            </sidebar::SidebarMenuItem>
                                            <sidebar::SidebarMenuItem>
                                                <sidebar::SidebarMenuSub>
                                                    <sidebar::SidebarMenuSubItem>
                                                        <sidebar::SidebarMenuSubButton label="Design" active=true>
                                                            "Design"
                                                        </sidebar::SidebarMenuSubButton>
                                                    </sidebar::SidebarMenuSubItem>
                                                </sidebar::SidebarMenuSub>
                                            </sidebar::SidebarMenuItem>
                                        </sidebar::SidebarMenu>
                                    </sidebar::SidebarGroupContent>
                                </sidebar::SidebarGroup>
                            </sidebar::SidebarContent>
                        </sidebar::Sidebar>
                        <sidebar::SidebarInset><span>"Main"</span></sidebar::SidebarInset>
                    </sidebar::SidebarProvider>
                </div>
            }) else {
                return;
            };
            if dark {
                app.set_dark_mode(true).expect("dark mode");
                app.advance_time(Duration::ZERO).expect("dark frame");
            }
            let sidebar_bg = token_color("sidebar", dark);
            let accent_bg = token_color("sidebar-accent", dark);
            let node_style = |app: &HeadlessApp, id: NodeId| {
                app.tree().node(id).expect("node").computed_style().clone()
            };
            let group_label = app
                .query_one(&Query::by_text("Platform"))
                .expect("group label")
                .node_id();
            let style = node_style(&app, group_label);
            check(
                &format!("{mode} sidebar group label"),
                style.foreground,
                style.background_color,
                sidebar_bg,
                &mut failures,
            );
            let home = app
                .query_one(&Query::by_role(AccessRole::Button).name("Home"))
                .expect("home")
                .node_id();
            let style = node_style(&app, home);
            check(
                &format!("{mode} sidebar menu button"),
                style.foreground,
                style.background_color,
                sidebar_bg,
                &mut failures,
            );
            let inbox = app
                .query_one(&Query::by_role(AccessRole::Button).name("Inbox"))
                .expect("inbox")
                .node_id();
            let style = node_style(&app, inbox);
            assert_eq!(
                style.background_color.to_u8(),
                token_rgba("sidebar-accent", dark)
            );
            check(
                &format!("{mode} sidebar active item"),
                style.foreground,
                style.background_color,
                sidebar_bg,
                &mut failures,
            );
            let badge = app
                .query_one(&Query::by_text("24"))
                .expect("badge")
                .node_id();
            let style = node_style(&app, badge);
            check(
                &format!("{mode} sidebar active badge"),
                style.foreground,
                style.background_color,
                accent_bg,
                &mut failures,
            );
            let sub = app
                .query_one(&Query::by_role(AccessRole::Link).name("Design"))
                .expect("sub")
                .node_id();
            let style = node_style(&app, sub);
            check(
                &format!("{mode} sidebar active sub item"),
                style.foreground,
                style.background_color,
                sidebar_bg,
                &mut failures,
            );
            let mark = node_with_class(&app, "bg-sidebar-primary");
            let style = node_style(&app, mark);
            check(
                &format!("{mode} sidebar primary mark"),
                style.foreground,
                style.background_color,
                sidebar_bg,
                &mut failures,
            );
        }
        assert!(
            failures.is_empty(),
            "contrast below 4.5:1:\n{}",
            failures.join("\n")
        );
    }
    #[test]
    fn registry_input_clips_text_to_narrow_bounds() {
        let Some(mut app) = headless_app(view! {
            <div class="flex flex-col gap-4 bg-background p-4 text-foreground">
                <input::Input
                    label="Placeholder"
                    placeholder="A very long placeholder that overflows"
                    class="w-8"
                />
                <input::Input
                    label="Value"
                    value="A very long value that overflows"
                    class="w-8"
                />
            </div>
        }) else {
            return;
        };
        let placeholder = app
            .query_one(&Query::by_role(AccessRole::TextInput).name("Placeholder"))
            .expect("placeholder input");
        let value = app
            .query_one(&Query::by_role(AccessRole::TextInput).name("Value"))
            .expect("value input");
        assert_eq!(placeholder.bounds.size.width, 32.0);
        assert_eq!(value.bounds.size.width, 32.0);
        let image = app.screenshot().expect("screenshot");
        let background = token_rgba("background", false);
        let ink_right_of = |bounds: Rect| -> bool {
            let start_x = (bounds.right() + 5.0).ceil() as u32;
            let end_x = image.width.min(bounds.right() as u32 + 160);
            let top = bounds.top().max(0.0) as u32;
            let bottom = bounds.bottom().min(image.height as f32) as u32;
            let mut found = false;
            for y in top..bottom {
                for x in start_x..end_x {
                    let at = ((y * image.width + x) * 4) as usize;
                    if image.data[at..at + 4] != background {
                        found = true;
                    }
                }
            }
            found
        };
        assert!(
            !ink_right_of(placeholder.bounds),
            "long placeholder must not paint outside the 32 px field"
        );
        assert!(
            !ink_right_of(value.bounds),
            "long value must not paint outside the 32 px field"
        );

        // Focusing keeps the focus ring outside the clipped content and the
        // caret inside the field.
        app.click(Query::by_role(AccessRole::TextInput).name("Placeholder"))
            .expect("focus placeholder input");
        app.click(Query::by_role(AccessRole::TextInput).name("Value"))
            .expect("focus value input");
        app.key("End").expect("caret at end");
        settle(&mut app);
        let field = app
            .query_one(&Query::by_role(AccessRole::TextInput).name("Value"))
            .expect("value input")
            .bounds;
        let image = app.screenshot().expect("focused screenshot");
        let left = field.left().max(0.0) as u32;
        let top = field.top().max(0.0) as u32;
        let bottom = field.bottom().min(image.height as f32) as u32;
        let mut ring = false;
        let foreground = token_rgba("foreground", false);
        for y in top..bottom {
            for x in 0..left {
                if x + 4 < left {
                    continue;
                }
                let at = ((y * image.width + x) * 4) as usize;
                if image.data[at..at + 4] != background {
                    ring = true;
                }
            }
        }
        fn has_caret(items: &[rui::scene::SceneItem], field: Rect, foreground: [u8; 4]) -> bool {
            use rui::scene::{Brush, SceneItem};
            items.iter().any(|item| match item {
                SceneItem::Quad(quad) => {
                    let solid = matches!(
                        &quad.fill,
                        Brush::Solid(color) if color.to_u8() == foreground
                    );
                    solid
                        && quad.rect.size.width <= 2.0
                        && quad.rect.size.height >= 8.0
                        && quad.rect.left() >= field.left()
                        && quad.rect.right() <= field.right()
                        && quad.rect.top() >= field.top()
                        && quad.rect.bottom() <= field.bottom()
                }
                SceneItem::Layer(layer) => has_caret(&layer.items, field, foreground),
                _ => false,
            })
        }
        let local = Rect::new(0.0, 0.0, field.size.width, field.size.height);
        let caret = app
            .scene()
            .layers()
            .iter()
            .any(|layer| has_caret(&layer.items, local, foreground));
        assert!(ring, "focus ring stays visible outside the clipped field");
        assert!(caret, "caret stays inside the clipped field");
        assert!(
            !ink_right_of(field),
            "focused long value must not paint outside the field"
        );
    }

    #[test]
    fn registry_sidebar_icon_skeleton_keeps_icon_and_hides_text() {
        let open = signal(false);
        let Some(app) = headless_app(view! {
            <div class="flex h-full w-full bg-background text-foreground">
                <sidebar::SidebarProvider
                    open={open}
                    on_open_change={move |next: bool| open.set(next)}
                    class="h-full"
                >
                    <sidebar::Sidebar collapsible={sidebar::Collapsible::Icon}>
                        <sidebar::SidebarContent>
                            <sidebar::SidebarGroup>
                                <sidebar::SidebarGroupContent>
                                    <sidebar::SidebarMenuSkeleton show_icon=true />
                                </sidebar::SidebarGroupContent>
                            </sidebar::SidebarGroup>
                        </sidebar::SidebarContent>
                    </sidebar::Sidebar>
                    <sidebar::SidebarInset><span>"Main"</span></sidebar::SidebarInset>
                </sidebar::SidebarProvider>
            </div>
        }) else {
            return;
        };
        let skeletons: Vec<NodeId> = app
            .tree()
            .nodes()
            .filter(|node| {
                node.computed_style().display != rui::Display::None
                    && node
                        .classes()
                        .iter()
                        .any(|class| class.source().contains("animate-pulse"))
            })
            .map(|node| node.id())
            .collect();
        assert_eq!(skeletons.len(), 1, "text skeleton hidden in icon mode");
        let bounds = app.tree().node(skeletons[0]).expect("skeleton").bounds();
        assert!((bounds.size.width - 16.0).abs() < 0.5, "{bounds:?}");
        assert!((bounds.size.height - 16.0).abs() < 0.5, "{bounds:?}");
    }

    #[test]
    fn registry_sidebar_menu_action_shows_on_keyboard_focus() {
        let Some(mut app) = headless_app(view! {
            <div class="flex h-full w-full bg-background text-foreground">
                <sidebar::SidebarProvider class="h-full">
                    <sidebar::Sidebar>
                        <sidebar::SidebarContent>
                            <sidebar::SidebarMenu>
                                <sidebar::SidebarMenuItem>
                                    <sidebar::SidebarMenuButton label="Settings">
                                        "Settings"
                                    </sidebar::SidebarMenuButton>
                                    <sidebar::SidebarMenuAction
                                        show_on_hover=true
                                        label="More settings"
                                    >
                                        <svg src={rui::icons::MORE_HORIZONTAL.svg()} class="size-4 shrink-0" />
                                    </sidebar::SidebarMenuAction>
                                </sidebar::SidebarMenuItem>
                            </sidebar::SidebarMenu>
                        </sidebar::SidebarContent>
                    </sidebar::Sidebar>
                    <sidebar::SidebarInset><span>"Main"</span></sidebar::SidebarInset>
                </sidebar::SidebarProvider>
            </div>
        }) else {
            return;
        };
        let action = Query::by_role(AccessRole::Button).name("More settings");
        let action_id = app.query_one(&action).expect("action").node_id();
        assert_eq!(
            app.tree()
                .node(action_id)
                .expect("action")
                .computed_style()
                .opacity,
            0.0,
            "action starts hidden"
        );
        app.key("Tab").expect("focus menu button");
        app.key("Tab").expect("focus action");
        settle(&mut app);
        assert_eq!(
            focused(&mut app).and_then(|element| element.name),
            Some(String::from("More settings"))
        );
        let opacity = app
            .tree()
            .node(action_id)
            .expect("action")
            .computed_style()
            .opacity;
        assert_eq!(opacity, 1.0, "keyboard focus reveals the action");
    }

    #[test]
    fn registry_sidebar_resizable_draws_clamped_width() {
        let width = signal(100.0_f64);
        let reported = Rc::new(Cell::new(0.0_f64));
        let sink = reported.clone();
        let Some(mut app) = headless_app(view! {
            <div class="flex h-full w-full bg-background text-foreground">
                <sidebar::SidebarProvider
                    width={width}
                    on_width_change={move |next: f64| {
                        sink.set(next);
                        width.set(next);
                    }}
                    class="h-full"
                >
                    <sidebar::Sidebar resizable=true min_width=200.0 max_width=320.0>
                        <sidebar::SidebarContent><span>"Clamped"</span></sidebar::SidebarContent>
                        <sidebar::SidebarRail />
                    </sidebar::Sidebar>
                    <sidebar::SidebarInset><span>"Main"</span></sidebar::SidebarInset>
                </sidebar::SidebarProvider>
            </div>
        }) else {
            return;
        };
        let widths = |app: &HeadlessApp| {
            let root = app
                .tree()
                .nodes()
                .find(|node| attr(app, node.id(), "data-slot").as_deref() == Some("sidebar"))
                .expect("root")
                .bounds()
                .size
                .width;
            let container = app
                .tree()
                .nodes()
                .find(|node| {
                    attr(app, node.id(), "data-slot").as_deref() == Some("sidebar-container")
                })
                .expect("container")
                .bounds()
                .size
                .width;
            (root, container)
        };
        let rail = Query::by_role(AccessRole::Separator).name("Resize sidebar");
        assert_eq!(widths(&app), (200.0, 200.0));
        let rail_id = app.query_one(&rail).expect("rail").node_id();
        assert_eq!(app.access_map()[&rail_id].numeric_value, Some(200.0));
        width.set(1000.0);
        settle(&mut app);
        assert_eq!(widths(&app), (320.0, 320.0));
        let rail_id = app.query_one(&rail).expect("rail").node_id();
        assert_eq!(app.access_map()[&rail_id].numeric_value, Some(320.0));
        width.set(100.0);
        settle(&mut app);
        assert_eq!(widths(&app), (200.0, 200.0));
        let rail_id = app.query_one(&rail).expect("rail").node_id();
        let center = app.tree().node(rail_id).expect("rail").bounds().center();
        drag_primary(&mut app, center, Point::new(center.x + 40.0, center.y));
        settle(&mut app);
        assert_eq!(reported.get(), 240.0);
        assert_eq!(widths(&app), (240.0, 240.0));
    }

    #[test]
    fn registry_sidebar_resizable_rail_toggles_in_icon_mode() {
        let open = signal(true);
        let width = signal(256.0_f64);
        let changes = Rc::new(Cell::new(0_u32));
        let count = changes.clone();
        let Some(mut app) = headless_app(view! {
            <div class="flex h-full w-full bg-background text-foreground">
                <sidebar::SidebarProvider
                    open={open}
                    width={width}
                    on_open_change={move |next: bool| open.set(next)}
                    on_width_change={move |next: f64| {
                        count.set(count.get() + 1);
                        width.set(next);
                    }}
                    class="h-full"
                >
                    <sidebar::Sidebar collapsible={sidebar::Collapsible::Icon} resizable=true min_width=200.0 max_width=320.0>
                        <sidebar::SidebarContent><span>"Icons"</span></sidebar::SidebarContent>
                        <sidebar::SidebarRail />
                    </sidebar::Sidebar>
                    <sidebar::SidebarInset><span>"Main"</span></sidebar::SidebarInset>
                </sidebar::SidebarProvider>
            </div>
        }) else {
            return;
        };
        let separator = Query::by_role(AccessRole::Separator).name("Resize sidebar");
        app.query_one(&separator)
            .expect("expanded rail is separator");
        open.set(false);
        settle(&mut app);
        assert!(
            app.query(&separator).expect("query").is_empty(),
            "icon-collapsed rail is not an adjustable separator"
        );
        let toggle = Query::by_role(AccessRole::Button).name("Toggle sidebar");
        app.click(toggle).expect("collapsed rail toggles");
        settle(&mut app);
        assert!(open.get());
        assert_eq!(changes.get(), 0, "toggle does not resize");
        assert_eq!(width.get(), 256.0);
        app.query_one(&separator).expect("separator returns");
    }

    #[test]
    fn registry_sidebar_drag_ends_when_primary_button_is_up() {
        let reported = Rc::new(Cell::new(0.0_f64));
        let sink = reported.clone();
        let Some(mut app) = headless_app(view! {
            <div class="flex h-full w-full bg-background text-foreground">
                <sidebar::SidebarProvider
                    width={256.0}
                    on_width_change={move |next: f64| sink.set(next)}
                    class="h-full"
                >
                    <sidebar::Sidebar resizable=true min_width=200.0 max_width=320.0>
                        <sidebar::SidebarContent><span>"Resizable"</span></sidebar::SidebarContent>
                        <sidebar::SidebarRail />
                    </sidebar::Sidebar>
                    <sidebar::SidebarInset><span>"Main"</span></sidebar::SidebarInset>
                </sidebar::SidebarProvider>
            </div>
        }) else {
            return;
        };
        let rail = Query::by_role(AccessRole::Separator).name("Resize sidebar");
        let rail_id = app.query_one(&rail).expect("rail").node_id();
        let start = app.tree().node(rail_id).expect("rail").bounds().center();
        app.input(pointer_with_button(PointerPhase::Down, start, true))
            .expect("press");
        assert_eq!(app.tree().pointer_capture(), Some(rail_id));
        let moved = Point::new(start.x + 32.0, start.y);
        app.input(pointer_with_button(PointerPhase::Move, moved, true))
            .expect("move with button");
        settle(&mut app);
        assert_eq!(reported.get(), 288.0);
        // Releasing never arrived; a hover move without the primary button
        // must end the drag instead of resizing further.
        let hover = Point::new(start.x + 120.0, start.y);
        app.input(pointer_with_button(PointerPhase::Move, hover, false))
            .expect("move without button");
        settle(&mut app);
        assert_eq!(reported.get(), 288.0, "hover must not resize");
        assert_eq!(app.tree().pointer_capture(), None, "drag capture ended");
        let farther = Point::new(start.x + 200.0, start.y);
        app.input(pointer_with_button(PointerPhase::Move, farther, false))
            .expect("later hover");
        settle(&mut app);
        assert_eq!(reported.get(), 288.0, "later hover must not resize");

        // Pointer cancel sends a Release to the captured target and also ends
        // the drag.
        let start = app.tree().node(rail_id).expect("rail").bounds().center();
        app.input(pointer_with_button(PointerPhase::Down, start, true))
            .expect("press again");
        app.input(pointer_with_button(
            PointerPhase::Move,
            Point::new(start.x + 16.0, start.y),
            true,
        ))
        .expect("move again");
        settle(&mut app);
        assert_eq!(reported.get(), 304.0);
        app.input(InputEvent::Pointer(PointerEvent::new(
            PointerPhase::Cancel,
            Point::new(start.x + 16.0, start.y),
        )))
        .expect("cancel");
        settle(&mut app);
        assert_eq!(app.tree().pointer_capture(), None);
        app.input(pointer_with_button(
            PointerPhase::Move,
            Point::new(start.x + 100.0, start.y),
            false,
        ))
        .expect("hover after cancel");
        settle(&mut app);
        assert_eq!(reported.get(), 304.0);
    }

    #[test]
    fn registry_sidebar_inset_follows_mounted_inset_sidebar() {
        let show_inset = signal(true);
        let show_normal = signal(false);
        let Some(mut app) = headless_app(view! {
            <div class="flex h-full w-full bg-background text-foreground">
                <sidebar::SidebarProvider class="h-full">
                    <Show when={show_inset}>
                        <sidebar::Sidebar variant={sidebar::Variant::Inset}>
                            <sidebar::SidebarContent><span>"Inset"</span></sidebar::SidebarContent>
                        </sidebar::Sidebar>
                    </Show>
                    <Show when={show_normal}>
                        <sidebar::Sidebar side={sidebar::Side::Right}>
                            <sidebar::SidebarContent><span>"Normal"</span></sidebar::SidebarContent>
                        </sidebar::Sidebar>
                    </Show>
                    <sidebar::SidebarInset><span>"Main"</span></sidebar::SidebarInset>
                </sidebar::SidebarProvider>
            </div>
        }) else {
            return;
        };
        let margin = |app: &HeadlessApp| {
            let id = app
                .tree()
                .nodes()
                .find(|node| attr(app, node.id(), "data-slot").as_deref() == Some("sidebar-inset"))
                .expect("inset")
                .id();
            let style = app.tree().node(id).expect("inset").computed_style();
            (style.margin_top, style.margin_left)
        };
        assert_eq!(margin(&app), (rui::Length::Px(8.0), rui::Length::Px(0.0)));
        show_inset.set(false);
        settle(&mut app);
        assert_eq!(
            margin(&app),
            (rui::Length::Px(0.0), rui::Length::Px(0.0)),
            "removing the inset sidebar clears the inset margins"
        );
        show_inset.set(true);
        show_normal.set(true);
        settle(&mut app);
        assert_eq!(
            margin(&app),
            (rui::Length::Px(8.0), rui::Length::Px(0.0)),
            "another normal sidebar does not clear the inset variant"
        );
        show_inset.set(false);
        settle(&mut app);
        assert_eq!(margin(&app), (rui::Length::Px(0.0), rui::Length::Px(0.0)));
    }

    #[test]
    fn registry_sidebar_menu_button_without_label_uses_text() {
        let open = signal(true);
        let Some(mut app) = headless_app(view! {
            <div class="flex h-full w-full bg-background text-foreground">
                <sidebar::SidebarProvider
                    open={open}
                    on_open_change={move |next: bool| open.set(next)}
                    class="h-full"
                >
                    <sidebar::Sidebar collapsible={sidebar::Collapsible::Icon}>
                        <sidebar::SidebarContent>
                            <sidebar::SidebarMenu>
                                <sidebar::SidebarMenuItem>
                                    <sidebar::SidebarMenuButton icon={rui::icons::HOUSE}>
                                        "Documents"
                                    </sidebar::SidebarMenuButton>
                                </sidebar::SidebarMenuItem>
                            </sidebar::SidebarMenu>
                        </sidebar::SidebarContent>
                        <sidebar::SidebarRail />
                    </sidebar::Sidebar>
                    <sidebar::SidebarInset><span>"Main"</span></sidebar::SidebarInset>
                </sidebar::SidebarProvider>
            </div>
        }) else {
            return;
        };
        let documents = Query::by_role(AccessRole::Button).name("Documents");
        app.query_one(&documents)
            .expect("named by its text while expanded");
        open.set(false);
        settle(&mut app);
        let named = app
            .query_one(&documents)
            .expect("named by its hidden text in icon mode");
        assert!((named.bounds.size.width - 32.0).abs() < 0.5);
    }

    fn command_sample(log: Rc<RefCell<Vec<String>>>) -> impl View {
        let log_open = Rc::clone(&log);
        let log_delete = Rc::clone(&log);
        let log_copy = Rc::clone(&log);
        let log_settings = Rc::clone(&log);
        let log_theme = Rc::clone(&log);
        view! {
            <div class="bg-background p-4 text-foreground">
                <command::Command class="w-[440px]">
                    <command::CommandInput
                        label="Search commands"
                        placeholder="Type a command or search..."
                    />
                    <command::CommandList label="Commands">
                        <command::CommandEmpty>"No commands found."</command::CommandEmpty>
                        <command::CommandGroup heading="Suggestions">
                            <command::CommandItem
                                value="open"
                                keywords={vec![String::from("file"), String::from("recent")]}
                                icon={rui::icons::FOLDER}
                                on_select={move |value: String| log_open.borrow_mut().push(value)}
                            >
                                "Open project"
                                <command::CommandShortcut>"⌘O"</command::CommandShortcut>
                            </command::CommandItem>
                            <command::CommandItem
                                value="delete"
                                keywords={vec![String::from("remove")]}
                                icon={rui::icons::TRASH_2}
                                disabled=true
                                on_select={move |value: String| log_delete.borrow_mut().push(value)}
                            >
                                "Delete project"
                            </command::CommandItem>
                            <command::CommandItem
                                value="copy"
                                keywords={vec![String::from("clipboard"), String::from("url")]}
                                icon={rui::icons::COPY}
                                on_select={move |value: String| log_copy.borrow_mut().push(value)}
                            >
                                "Copy link"
                                <command::CommandShortcut>"⌘C"</command::CommandShortcut>
                            </command::CommandItem>
                        </command::CommandGroup>
                        <command::CommandSeparator />
                        <command::CommandGroup heading="Settings">
                            <command::CommandItem
                                value="settings"
                                icon={rui::icons::SETTINGS}
                                on_select={move |value: String| log_settings.borrow_mut().push(value)}
                            >
                                "Settings"
                                <command::CommandShortcut>"⌘,"</command::CommandShortcut>
                            </command::CommandItem>
                            <command::CommandItem
                                value="theme"
                                keywords={vec![String::from("dark"), String::from("light")]}
                                icon={rui::icons::MOON}
                                on_select={move |value: String| log_theme.borrow_mut().push(value)}
                            >
                                "Toggle theme"
                            </command::CommandItem>
                        </command::CommandGroup>
                    </command::CommandList>
                </command::Command>
            </div>
        }
    }

    fn command_options(app: &mut HeadlessApp) -> Vec<rui::test::Element> {
        app.advance_time(Duration::ZERO).expect("frame");
        app.query(&Query::by_role(AccessRole::Option))
            .expect("options")
    }

    fn command_option_named(app: &mut HeadlessApp, needle: &str) -> bool {
        command_options(app).iter().any(|option| {
            option
                .name
                .as_deref()
                .is_some_and(|name| name.contains(needle))
        })
    }

    fn highlighted_command_option(app: &mut HeadlessApp) -> Option<rui::test::Element> {
        let options = command_options(app);
        let selected: Vec<_> = options
            .into_iter()
            .filter(|option| {
                attr(app, option.node_id(), "aria-selected").as_deref() == Some("true")
            })
            .collect();
        assert!(selected.len() <= 1, "at most one highlighted option");
        selected.into_iter().next()
    }

    fn focus_command_input(app: &mut HeadlessApp) {
        app.click(Query::by_role(AccessRole::ComboBox))
            .expect("focus command input");
        app.advance_time(Duration::ZERO).expect("frame");
        let input = app
            .query_one(&Query::by_role(AccessRole::ComboBox))
            .expect("combobox input");
        assert!(input.focused, "the command input has focus");
    }

    fn clear_command_input(app: &mut HeadlessApp) {
        loop {
            let value = app
                .query_one(&Query::by_role(AccessRole::ComboBox))
                .expect("combobox input")
                .value
                .unwrap_or_default();
            if value.is_empty() {
                break;
            }
            app.key("Backspace").expect("backspace");
        }
    }

    #[test]
    fn registry_command_filters_highlights_and_selects() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let Some(mut app) = headless_app(command_sample(Rc::clone(&log))) else {
            return;
        };
        focus_command_input(&mut app);
        assert!(command_option_named(&mut app, "Open project"));
        assert!(command_option_named(&mut app, "Delete project"));
        assert!(command_option_named(&mut app, "Copy link"));
        assert!(command_option_named(&mut app, "Settings"));
        assert!(command_option_named(&mut app, "Toggle theme"));
        assert_eq!(
            highlighted_command_option(&mut app)
                .and_then(|option| option.name)
                .as_deref(),
            Some("Open project ⌘O")
        );

        app.type_text("cop").expect("type a search");
        app.advance_time(Duration::ZERO).expect("frame");
        let options = command_options(&mut app);
        assert_eq!(options.len(), 1, "only the copy command matches");
        assert!(
            options[0]
                .name
                .as_deref()
                .is_some_and(|name| name.contains("Copy link"))
        );
        let highlighted = highlighted_command_option(&mut app).expect("highlighted option");
        let combo = app
            .query_one(&Query::by_role(AccessRole::ComboBox))
            .expect("combobox input");
        assert_eq!(
            attr(&app, combo.node_id(), "aria-activedescendant"),
            attr(&app, highlighted.node_id(), "id"),
            "typing highlights the first match and points at it"
        );
        app.query_one(&Query::by_text("⌘C"))
            .expect("the shortcut is visible");
        app.key("Enter").expect("select");
        assert_eq!(log.borrow().as_slice(), ["copy"]);
    }

    #[test]
    fn registry_command_arrows_skip_disabled_and_enter_selects() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let Some(mut app) = headless_app(command_sample(Rc::clone(&log))) else {
            return;
        };
        focus_command_input(&mut app);
        assert!(
            highlighted_command_option(&mut app)
                .and_then(|option| option.name)
                .as_deref()
                == Some("Open project ⌘O")
        );
        app.key("ArrowDown").expect("down to copy");
        assert_eq!(
            highlighted_command_option(&mut app)
                .and_then(|option| option.name)
                .as_deref(),
            Some("Copy link ⌘C"),
            "the disabled delete entry is skipped"
        );
        app.key("ArrowDown").expect("down to settings");
        assert_eq!(
            highlighted_command_option(&mut app)
                .and_then(|option| option.name)
                .as_deref(),
            Some("Settings ⌘,")
        );
        app.key("ArrowUp").expect("up to copy");
        app.key("Enter").expect("select copy");
        assert_eq!(log.borrow().as_slice(), ["copy"]);
    }

    #[test]
    fn registry_command_empty_hides_groups_and_matches_keywords() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let Some(mut app) = headless_app(command_sample(Rc::clone(&log))) else {
            return;
        };
        focus_command_input(&mut app);
        app.type_text("clipboard").expect("search a keyword");
        app.advance_time(Duration::ZERO).expect("frame");
        assert_eq!(command_options(&mut app).len(), 1);
        assert!(command_option_named(&mut app, "Copy link"));

        clear_command_input(&mut app);
        app.type_text("zzz").expect("search without matches");
        app.advance_time(Duration::ZERO).expect("frame");
        assert!(command_options(&mut app).is_empty());
        app.query_one(&Query::by_text("No commands found."))
            .expect("the empty message appears");
        assert!(
            app.query(&Query::by_role(AccessRole::Heading).name("Suggestions"))
                .expect("headings")
                .is_empty(),
            "a hidden group hides its heading"
        );
        assert!(
            app.query(&Query::by_role(AccessRole::Heading).name("Settings"))
                .expect("headings")
                .is_empty()
        );
        assert!(
            app.query(&Query::by_role(AccessRole::Separator))
                .expect("separators")
                .is_empty()
        );

        clear_command_input(&mut app);
        app.type_text("set").expect("search settings");
        app.advance_time(Duration::ZERO).expect("frame");
        assert!(command_option_named(&mut app, "Settings"));
        assert!(!command_option_named(&mut app, "Open project"));
        assert!(
            app.query(&Query::by_role(AccessRole::Heading).name("Settings"))
                .expect("headings")
                .len()
                == 1
        );
        assert!(
            app.query(&Query::by_role(AccessRole::Heading).name("Suggestions"))
                .expect("headings")
                .is_empty()
        );
    }

    #[test]
    fn registry_command_force_mount_keeps_items_and_groups() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let log_apple = Rc::clone(&log);
        let log_pinned = Rc::clone(&log);
        let log_hidden = Rc::clone(&log);
        let Some(mut app) = headless_app(view! {
            <div class="bg-background p-4 text-foreground">
                <command::Command class="w-[440px]">
                    <command::CommandInput label="Search commands" />
                    <command::CommandList label="Commands">
                        <command::CommandGroup heading="Fruit">
                            <command::CommandItem
                                value="apple"
                                on_select={move |value: String| log_apple.borrow_mut().push(value)}
                            >
                                "Apple"
                            </command::CommandItem>
                            <command::CommandItem
                                value="pinned"
                                force_mount=true
                                on_select={move |value: String| log_pinned.borrow_mut().push(value)}
                            >
                                "Pinned"
                            </command::CommandItem>
                        </command::CommandGroup>
                        <command::CommandGroup heading="Pinned group" force_mount=true>
                            <command::CommandItem
                                value="hidden"
                                on_select={move |value: String| log_hidden.borrow_mut().push(value)}
                            >
                                "Hidden"
                            </command::CommandItem>
                        </command::CommandGroup>
                    </command::CommandList>
                </command::Command>
            </div>
        }) else {
            return;
        };
        focus_command_input(&mut app);
        app.type_text("zzz").expect("search without matches");
        app.advance_time(Duration::ZERO).expect("frame");
        assert!(command_option_named(&mut app, "Pinned"));
        assert!(!command_option_named(&mut app, "Apple"));
        assert!(!command_option_named(&mut app, "Hidden"));
        app.query_one(&Query::by_role(AccessRole::Heading).name("Pinned group"))
            .expect("a force-mounted group keeps its heading");
    }

    #[test]
    fn registry_command_custom_filter_and_controlled_state() {
        let custom: command::FilterFn =
            Rc::new(|value: &str, search: &str, _keywords: &[String]| {
                if search == "special" && value == "tea" {
                    1.0
                } else {
                    0.0
                }
            });
        let log = Rc::new(RefCell::new(Vec::new()));
        let log_apple = Rc::clone(&log);
        let log_tea = Rc::clone(&log);
        let Some(mut app) = headless_app(view! {
            <div class="bg-background p-4 text-foreground">
                <command::Command class="w-[440px]" filter={custom}>
                    <command::CommandInput label="Search commands" />
                    <command::CommandList label="Commands">
                        <command::CommandItem
                            value="apple"
                            on_select={move |value: String| log_apple.borrow_mut().push(value)}
                        >
                            "Apple"
                        </command::CommandItem>
                        <command::CommandItem
                            value="tea"
                            on_select={move |value: String| log_tea.borrow_mut().push(value)}
                        >
                            "Tea"
                        </command::CommandItem>
                    </command::CommandList>
                </command::Command>
            </div>
        }) else {
            return;
        };
        focus_command_input(&mut app);
        assert!(command_option_named(&mut app, "Apple"));
        assert!(command_option_named(&mut app, "Tea"));
        app.type_text("special").expect("search with custom filter");
        app.advance_time(Duration::ZERO).expect("frame");
        assert!(!command_option_named(&mut app, "Apple"));
        assert!(command_option_named(&mut app, "Tea"));

        let search = signal(String::new());
        let highlight = signal(Some(String::from("beta")));
        let Some(mut app) = headless_app(view! {
            <div class="bg-background p-4 text-foreground">
                <command::Command
                    class="w-[440px]"
                    value={search}
                    on_value_change={move |next: String| search.set(next)}
                    highlighted_value={highlight}
                    on_highlighted_value_change={move |next: Option<String>| highlight.set(next)}
                >
                    <command::CommandInput label="Search commands" />
                    <command::CommandList label="Commands list">
                        <command::CommandItem value="alpha">"Alpha"</command::CommandItem>
                        <command::CommandItem value="beta">"Beta"</command::CommandItem>
                        <command::CommandItem value="gamma">"Gamma"</command::CommandItem>
                    </command::CommandList>
                </command::Command>
            </div>
        }) else {
            return;
        };
        focus_command_input(&mut app);
        assert!(
            highlighted_command_option(&mut app)
                .and_then(|option| option.name)
                .as_deref()
                == Some("Beta")
        );
        let list = app
            .query_one(&Query::by_role(AccessRole::ListBox))
            .expect("listbox");
        assert_eq!(list.name.as_deref(), Some("Commands list"));
        app.type_text("g").expect("type into controlled search");
        app.advance_time(Duration::ZERO).expect("frame");
        assert_eq!(search.get(), "g");
        assert_eq!(highlight.get().as_deref(), Some("gamma"));
        assert!(command_option_named(&mut app, "Gamma"));
        search.set(String::from("b"));
        app.advance_time(Duration::from_millis(16)).expect("frame");
        assert_eq!(
            app.query_one(&Query::by_role(AccessRole::ComboBox))
                .expect("combobox")
                .value
                .as_deref(),
            Some("b")
        );
        assert!(command_option_named(&mut app, "Beta"));
        assert_eq!(highlight.get().as_deref(), Some("beta"));
    }

    fn async_command_item(
        value: String,
        label: String,
        log: Rc<RefCell<Vec<String>>>,
    ) -> impl View {
        view! {
            <command::CommandItem
                value={value}
                on_select={move |selected: String| log.borrow_mut().push(selected)}
            >
                {label}
            </command::CommandItem>
        }
    }

    #[test]
    fn registry_command_async_items_loading_and_filtering_off() {
        let loading = signal(true);
        let items = signal(Vec::<String>::new());
        let search = signal(String::new());
        let log = Rc::new(RefCell::new(Vec::new()));
        let log_for_items = Rc::clone(&log);
        let Some(mut app) = headless_app(view! {
            <div class="bg-background p-4 text-foreground">
                <command::Command
                    class="w-[440px]"
                    value={search}
                    on_value_change={move |next: String| search.set(next)}
                    filtering={false}
                >
                    <command::CommandInput label="Search commands" placeholder="Search..." />
                    <command::CommandList label="Commands">
                        <Show when={move || loading.get()}>
                            <command::CommandLoading>"Searching..."</command::CommandLoading>
                        </Show>
                        <Show when={move || !loading.get() && items.with(|values| values.is_empty())}>
                            <command::CommandEmpty>"No results."</command::CommandEmpty>
                        </Show>
                        <For each={move || items.get()} key={|value: &String| value.clone()}>
                            {async_command_item(
                                item.clone(),
                                format!("Result {}", item),
                                Rc::clone(&log_for_items),
                            )}
                        </For>
                    </command::CommandList>
                </command::Command>
            </div>
        }) else {
            return;
        };
        focus_command_input(&mut app);
        app.query_one(&Query::by_text("Searching..."))
            .expect("the loading state appears");
        assert!(command_options(&mut app).is_empty());
        app.type_text("alp").expect("type while loading");
        assert_eq!(search.get(), "alp");
        loading.set(false);
        app.advance_time(Duration::from_millis(16)).expect("frame");
        app.query_one(&Query::by_text("No results."))
            .expect("the empty state appears without results");
        items.set(vec![String::from("alpha"), String::from("beta")]);
        app.advance_time(Duration::from_millis(32)).expect("frames");
        assert!(command_option_named(&mut app, "Result alpha"));
        assert!(
            command_option_named(&mut app, "Result beta"),
            "filtering(false) keeps async results visible under a search"
        );
        assert!(
            app.query(&Query::by_text("No results."))
                .expect("query")
                .is_empty()
        );
        assert!(
            app.query(&Query::by_text("Searching..."))
                .expect("query")
                .is_empty()
        );
        app.key("Enter").expect("select the first result");
        assert_eq!(log.borrow().as_slice(), ["alpha"]);
    }

    fn command_dialog_view(open: Signal<bool>, selected: Rc<RefCell<Vec<String>>>) -> impl View {
        view! {
            <div class="bg-background p-4 text-foreground">
                <button::Button on_press={move || open.set(true)}>
                    "Open command palette"
                </button::Button>
                <command::CommandDialog
                    open={open}
                    on_open_change={move |next: bool| open.set(next)}
                    content={move || {
                        let selected_copy = Rc::clone(&selected);
                        let selected_settings = Rc::clone(&selected);
                        view! {
                            <>
                                <command::CommandInput
                                    label="Search commands"
                                    placeholder="Type a command..."
                                />
                                <command::CommandList label="Commands">
                                    <command::CommandEmpty>"No commands found."</command::CommandEmpty>
                                    <command::CommandGroup heading="Actions">
                                        <command::CommandItem
                                            value="copy"
                                            on_select={move |value: String| {
                                                selected_copy.borrow_mut().push(value);
                                                open.set(false);
                                            }}
                                        >
                                            "Copy link"
                                        </command::CommandItem>
                                        <command::CommandItem
                                            value="settings"
                                            on_select={move |value: String| {
                                                selected_settings.borrow_mut().push(value);
                                                open.set(false);
                                            }}
                                        >
                                            "Settings"
                                        </command::CommandItem>
                                    </command::CommandGroup>
                                </command::CommandList>
                            </>
                        }
                    }}
                />
            </div>
        }
    }

    #[test]
    fn registry_command_dialog_story_toggles_with_cmd_k() {
        let Some(mut app) = headless_app(view! {
            <div class="h-full w-full bg-background p-6 text-foreground">
                {command::dialog()}
            </div>
        }) else {
            return;
        };
        let shortcut = command_modifiers();
        let dialog = Query::by_role(AccessRole::Dialog).name("Command Palette");
        assert!(app.query(&dialog).expect("query").is_empty());

        app.key_with("k", shortcut).expect("shortcut");
        app.advance_time(Duration::ZERO).expect("open frame");
        app.query_one(&dialog)
            .expect("CmdOrCtrl+K opens the command palette");
        assert!(
            focused(&mut app)
                .is_some_and(|element| element.name.as_deref() != Some("Open command palette")),
            "focus moves into the palette"
        );

        // The palette toggle stays available from its modal search field.
        app.key_with("k", shortcut).expect("shortcut in the modal");
        app.advance_time(Duration::from_millis(500))
            .expect("close frame");
        assert!(
            app.query(&dialog).expect("query").is_empty(),
            "CmdOrCtrl+K closes the palette while its dialog is open"
        );

        app.click(Query::by_role(AccessRole::Button).name("Open command palette"))
            .expect("button still opens");
        app.advance_time(Duration::ZERO).expect("open frame");
        app.query_one(&dialog)
            .expect("palette open from the button");
        app.key("Escape").expect("escape closes");
        app.advance_time(Duration::from_millis(500))
            .expect("close frame");
        app.query(&dialog).expect("closed");
        app.key_with("k", shortcut).expect("shortcut after unmount");
        app.advance_time(Duration::ZERO).expect("open frame");
        app.query_one(&dialog)
            .expect("the shortcut stays registered while the story is mounted");
    }

    #[test]
    fn registry_command_dialog_focuses_escapes_and_closes_on_select() {
        let open = signal(false);
        let selected = Rc::new(RefCell::new(Vec::new()));
        let Some(mut app) = headless_app(command_dialog_view(open, Rc::clone(&selected))) else {
            return;
        };
        assert!(
            app.query(&Query::by_role(AccessRole::Heading).name("Command Palette"))
                .expect("headings")
                .is_empty(),
            "the title is not in the accessibility tree while closed"
        );
        assert!(
            app.query(&Query::by_text("Search for a command to run..."))
                .expect("text")
                .is_empty(),
            "the description is not in the accessibility tree while closed"
        );
        let trigger = Query::by_role(AccessRole::Button).name("Open command palette");
        app.click(trigger.clone()).expect("open the palette");
        app.advance_time(Duration::ZERO).expect("open frame");
        let dialog = app
            .query_one(&Query::by_role(AccessRole::Dialog).name("Command Palette"))
            .expect("the dialog has its accessible title");
        let id = dialog.node_id();
        assert_eq!(attr(&app, id, "aria-modal").as_deref(), Some("true"));
        assert!(
            attr(&app, id, "aria-describedby").is_some(),
            "the description is linked"
        );
        assert_eq!(
            app.access_map()
                .get(&id)
                .and_then(|node| node.description.as_deref()),
            Some("Search for a command to run..."),
            "the hidden description names the dialog"
        );
        assert!(
            app_class_sources(&app)
                .iter()
                .any(|source| source.contains("h-12")),
            "the dialog applies its input and item sizes"
        );
        let input = app
            .query_one(&Query::by_role(AccessRole::ComboBox))
            .expect("command input");
        assert!(input.focused, "focus goes to the search field on open");
        app.query_one(&Query::by_role(AccessRole::Button).name("Close"))
            .expect("the corner close button is shown");

        app.key("Escape").expect("escape");
        app.advance_time(Duration::from_millis(500))
            .expect("settle close");
        assert!(
            app.query(&Query::by_role(AccessRole::Dialog))
                .expect("query")
                .is_empty()
        );
        assert!(
            app.query(&Query::by_role(AccessRole::Heading).name("Command Palette"))
                .expect("headings")
                .is_empty(),
            "the title leaves the accessibility tree after close"
        );
        assert!(
            app.query(&Query::by_text("Search for a command to run..."))
                .expect("text")
                .is_empty(),
            "the description leaves the accessibility tree after close"
        );
        assert_eq!(
            focused(&mut app).and_then(|element| element.name),
            Some(String::from("Open command palette")),
            "Escape returns focus to the trigger"
        );

        app.click(trigger.clone()).expect("reopen the palette");
        app.advance_time(Duration::ZERO).expect("open frame");
        assert!(
            app.query_one(&Query::by_role(AccessRole::ComboBox))
                .expect("command input")
                .focused
        );
        app.type_text("settings").expect("filter");
        app.advance_time(Duration::ZERO).expect("frame");
        assert_eq!(command_options(&mut app).len(), 1);
        app.key("Enter").expect("select settings");
        app.advance_time(Duration::from_millis(500))
            .expect("settle close");
        assert_eq!(selected.borrow().as_slice(), ["settings"]);
        assert!(
            app.query(&Query::by_role(AccessRole::Dialog))
                .expect("query")
                .is_empty(),
            "selecting an item closes the dialog through controlled open"
        );
        assert_eq!(
            focused(&mut app).and_then(|element| element.name),
            Some(String::from("Open command palette")),
            "selection also returns focus to the trigger"
        );
    }

    #[test]
    fn registry_command_dialog_forwards_controlled_search_and_filtering() {
        let open = signal(true);
        let search = signal(String::from("zzz"));
        let Some(mut app) = headless_app(view! {
            <div class="h-full w-full bg-background text-foreground">
                <command::CommandDialog
                    open={open}
                    on_open_change={move |next: bool| open.set(next)}
                    value={search}
                    on_value_change={move |next: String| search.set(next)}
                    filtering={false}
                    content={move || view! {
                        <>
                            <command::CommandInput label="Search commands" />
                            <command::CommandList label="Commands">
                                <command::CommandGroup heading="Results">
                                    <command::CommandItem value="alpha">"Alpha"</command::CommandItem>
                                    <command::CommandItem value="beta">"Beta"</command::CommandItem>
                                    <command::CommandItem value="gamma">"Gamma"</command::CommandItem>
                                </command::CommandGroup>
                            </command::CommandList>
                        </>
                    }}
                />
            </div>
        }) else {
            return;
        };
        app.advance_time(Duration::ZERO).expect("open frame");
        let input = app
            .query_one(&Query::by_role(AccessRole::ComboBox))
            .expect("command input");
        assert_eq!(input.value.as_deref(), Some("zzz"));
        assert!(
            command_option_named(&mut app, "Alpha")
                && command_option_named(&mut app, "Beta")
                && command_option_named(&mut app, "Gamma"),
            "filtering(false) keeps every entry visible in the dialog"
        );
        focus_command_input(&mut app);
        app.type_text("alp").expect("edit controlled search");
        app.advance_time(Duration::ZERO).expect("frame");
        assert_eq!(search.get(), "zzzalp");
        let input = app
            .query_one(&Query::by_role(AccessRole::ComboBox))
            .expect("command input");
        assert_eq!(input.value.as_deref(), Some("zzzalp"));
        assert!(
            command_option_named(&mut app, "Gamma"),
            "asynchronous results stay visible under the controlled search"
        );
        search.set(String::from("beta"));
        app.advance_time(Duration::from_millis(16)).expect("frame");
        let input = app
            .query_one(&Query::by_role(AccessRole::ComboBox))
            .expect("command input");
        assert_eq!(input.value.as_deref(), Some("beta"));
        assert!(command_option_named(&mut app, "Alpha"));
    }

    #[test]
    fn registry_command_dialog_uncontrolled_search_resets_on_reopen() {
        let open = signal(false);
        let selected = Rc::new(RefCell::new(Vec::new()));
        let Some(mut app) = headless_app(command_dialog_view(open, Rc::clone(&selected))) else {
            return;
        };
        let trigger = Query::by_role(AccessRole::Button).name("Open command palette");
        app.click(trigger.clone()).expect("open the palette");
        app.advance_time(Duration::ZERO).expect("open frame");
        app.type_text("settings").expect("type a search");
        app.advance_time(Duration::ZERO).expect("frame");
        let input = app
            .query_one(&Query::by_role(AccessRole::ComboBox))
            .expect("command input");
        assert_eq!(input.value.as_deref(), Some("settings"));
        app.key("Escape").expect("close");
        app.advance_time(Duration::from_millis(500))
            .expect("settle close");
        app.click(trigger).expect("reopen the palette");
        app.advance_time(Duration::ZERO).expect("open frame");
        let input = app
            .query_one(&Query::by_role(AccessRole::ComboBox))
            .expect("command input");
        assert!(
            input.value.as_deref().unwrap_or_default().is_empty(),
            "the uncontrolled search starts again from its initial value: {:?}",
            input.value
        );
        assert!(command_option_named(&mut app, "Copy link"));
        assert!(command_option_named(&mut app, "Settings"));
    }

    #[test]
    fn registry_command_dialog_custom_filter_and_loops() {
        let open = signal(true);
        let filter: command::FilterFn =
            Rc::new(|value: &str, search: &str, _keywords: &[String]| {
                if search == "special" && value == "tea" {
                    1.0
                } else {
                    0.0
                }
            });
        let Some(mut app) = headless_app(view! {
            <div class="h-full w-full bg-background text-foreground">
                <command::CommandDialog
                    open={open}
                    filter={filter}
                    loops={true}
                    content={move || view! {
                        <>
                            <command::CommandInput label="Search commands" />
                            <command::CommandList label="Commands">
                                <command::CommandGroup heading="Drinks">
                                    <command::CommandItem value="apple">"Apple"</command::CommandItem>
                                    <command::CommandItem value="tea">"Tea"</command::CommandItem>
                                </command::CommandGroup>
                            </command::CommandList>
                        </>
                    }}
                />
            </div>
        }) else {
            return;
        };
        app.advance_time(Duration::ZERO).expect("open frame");
        focus_command_input(&mut app);
        app.key("ArrowUp").expect("wrap to the last entry");
        assert_eq!(
            highlighted_command_option(&mut app)
                .and_then(|option| option.name)
                .as_deref(),
            Some("Tea"),
            "loops wraps inside the dialog"
        );
        app.type_text("special")
            .expect("type a custom-filter search");
        app.advance_time(Duration::ZERO).expect("frame");
        assert!(!command_option_named(&mut app, "Apple"));
        assert!(command_option_named(&mut app, "Tea"));
    }

    #[test]
    fn registry_command_dialog_can_hide_the_close_button() {
        let Some(mut app) = headless_app(view! {
            <div class="bg-background p-4 text-foreground">
                <command::CommandDialog
                    open={true}
                    show_close_button={false}
                    content={move || view! {
                        <command::CommandInput label="Search commands" />
                    }}
                />
            </div>
        }) else {
            return;
        };
        app.advance_time(Duration::ZERO).expect("frame");
        app.query_one(&Query::by_role(AccessRole::Dialog))
            .expect("the palette opens");
        assert!(
            app.query(&Query::by_role(AccessRole::Button).name("Close"))
                .expect("buttons")
                .is_empty(),
            "show_close_button=false removes the corner close"
        );
    }

    #[test]
    fn registry_command_dialog_list_shrinks_in_a_low_window() {
        let Some(mut app) = low_window_command_app() else {
            return;
        };
        app.advance_time(Duration::ZERO).expect("open frame");
        // Let the 200ms zoom-in finish: query bounds are painted, so bounds
        // taken at different animation times would not compare consistently.
        app.advance_time(Duration::from_millis(250))
            .expect("entrance animation");
        let box_id = node_with_class(&app, "max-w-lg");
        let dialog_box = app.tree().node(box_id).expect("dialog box").bounds();
        let list = app
            .query_one(&Query::by_role(AccessRole::ListBox).name("Commands"))
            .expect("list");
        let list_bounds = list.bounds;
        assert!(
            list_bounds.size.height < 300.0,
            "the list shrinks in a low window: {list_bounds:?}"
        );
        assert!(
            list_bounds.origin.y + list_bounds.size.height
                <= dialog_box.origin.y + dialog_box.size.height + 0.5,
            "the list stays inside the dialog box: list {list_bounds:?}, box {dialog_box:?}"
        );
        focus_command_input(&mut app);
        for step in 0..5 {
            app.key("ArrowDown").expect("next entry");
            app.advance_time(Duration::from_millis(16)).expect("frame");
            assert!(
                highlighted_command_option(&mut app).is_some(),
                "an entry is highlighted at step {step}"
            );
        }
        let last = app
            .query_one(&Query::by_role(AccessRole::Option).name("Entry six"))
            .expect("the last entry");
        let last_bounds = last.bounds;
        assert!(
            last_bounds.origin.y >= list_bounds.origin.y - 0.5
                && last_bounds.origin.y + last_bounds.size.height
                    <= list_bounds.origin.y + list_bounds.size.height + 0.5,
            "the last entry is fully visible in the list: {last_bounds:?} in {list_bounds:?}"
        );
        assert!(
            last_bounds.origin.y + last_bounds.size.height
                <= dialog_box.origin.y + dialog_box.size.height + 0.5,
            "the last entry stays inside the dialog box: {last_bounds:?} in {dialog_box:?}"
        );
        assert!(
            app.tree().scroll_offset(list.node_id()).y > 0.0,
            "the list scrolled to reach the last entry"
        );
    }

    fn low_window_command_app() -> Option<HeadlessApp> {
        let open = signal(true);
        let view = view! {
            <div class="h-full w-full bg-background">
                <command::CommandDialog
                    open={open}
                    content={move || view! {
                        <>
                            <command::CommandInput label="Search commands" />
                            <command::CommandList label="Commands">
                                <command::CommandGroup heading="Actions">
                                    <command::CommandItem value="one">"Entry one"</command::CommandItem>
                                    <command::CommandItem value="two">"Entry two"</command::CommandItem>
                                    <command::CommandItem value="three">"Entry three"</command::CommandItem>
                                    <command::CommandItem value="four">"Entry four"</command::CommandItem>
                                    <command::CommandItem value="five">"Entry five"</command::CommandItem>
                                    <command::CommandItem value="six">"Entry six"</command::CommandItem>
                                </command::CommandGroup>
                            </command::CommandList>
                        </>
                    }}
                />
            </div>
        };
        match HeadlessApp::new(rui::Size::new(640.0, 260.0), 1.0, view) {
            Ok(app) => Some(app),
            Err(error) => {
                if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some()
                {
                    panic!("registry fixture headless test requires a wgpu adapter: {error}");
                }
                eprintln!("skipping headless test: {error}");
                None
            }
        }
    }

    #[test]
    fn registry_command_accessibility_roles() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let Some(mut app) = headless_app(command_sample(Rc::clone(&log))) else {
            return;
        };
        focus_command_input(&mut app);
        let combo = app
            .query_one(&Query::by_role(AccessRole::ComboBox))
            .expect("combobox");
        assert_eq!(
            attr(&app, combo.node_id(), "aria-haspopup").as_deref(),
            Some("listbox")
        );
        assert_eq!(
            attr(&app, combo.node_id(), "aria-expanded").as_deref(),
            Some("true")
        );
        let list = app
            .query_one(&Query::by_role(AccessRole::ListBox))
            .expect("listbox");
        assert_eq!(list.name.as_deref(), Some("Commands"));
        assert_eq!(
            attr(&app, combo.node_id(), "aria-controls"),
            attr(&app, list.node_id(), "id")
        );
        let highlighted = highlighted_command_option(&mut app).expect("highlighted option");
        assert_eq!(
            attr(&app, combo.node_id(), "aria-activedescendant"),
            attr(&app, highlighted.node_id(), "id")
        );
        let disabled = app
            .query_one(&Query::by_role(AccessRole::Option).name("Delete project"))
            .expect("disabled option");
        assert_eq!(
            attr(&app, disabled.node_id(), "aria-disabled").as_deref(),
            Some("true")
        );
        let group = app
            .query(&Query::by_role(AccessRole::Group))
            .expect("groups");
        assert!(group.len() >= 2);
    }

    #[test]
    fn registry_command_text_meets_contrast_in_light_and_dark() {
        let mut failures = Vec::new();
        for dark in [false, true] {
            let mode = if dark { "dark" } else { "light" };
            let Some(mut app) = headless_app(view! {
                <div class="bg-background p-4 text-foreground">
                    <command::Command class="w-[440px]">
                        <command::CommandInput label="Search commands" placeholder="Search..." />
                        <command::CommandList label="Commands">
                            <command::CommandEmpty>"No commands found."</command::CommandEmpty>
                            <command::CommandGroup heading="Suggestions">
                                <command::CommandItem value="copy" icon={rui::icons::COPY}>
                                    "Copy link"
                                </command::CommandItem>
                                <command::CommandItem value="settings" icon={rui::icons::SETTINGS}>
                                    "Settings"
                                    <command::CommandShortcut>"⌘,"</command::CommandShortcut>
                                </command::CommandItem>
                            </command::CommandGroup>
                            <command::CommandLoading>"Loading commands..."</command::CommandLoading>
                        </command::CommandList>
                    </command::Command>
                </div>
            }) else {
                return;
            };
            if dark {
                app.set_dark_mode(true).expect("dark mode");
                app.advance_time(Duration::ZERO).expect("frame");
            }
            let page = token_color("background", dark);
            let popover = token_color("popover", dark);
            let accent = token_color("accent", dark);
            let style_of = |app: &HeadlessApp, id: NodeId| {
                app.tree().node(id).expect("node").computed_style().clone()
            };
            let text_style = |app: &mut HeadlessApp, text: &str| {
                let node = app
                    .query_one(&Query::by_text(text))
                    .unwrap_or_else(|error| panic!("{mode} {text}: {error}"))
                    .node_id();
                style_of(app, node)
            };
            let selected = text_style(&mut app, "Copy link");
            check(
                &format!("{mode} command selected item"),
                selected.foreground,
                accent,
                page,
                &mut failures,
            );
            let item = text_style(&mut app, "Settings");
            check(
                &format!("{mode} command item"),
                item.foreground,
                popover,
                page,
                &mut failures,
            );
            let shortcut = text_style(&mut app, "⌘,");
            check(
                &format!("{mode} command shortcut"),
                shortcut.foreground,
                popover,
                page,
                &mut failures,
            );
            let heading = app
                .query_one(&Query::by_role(AccessRole::Heading).name("Suggestions"))
                .expect("group heading");
            let heading_style = style_of(&app, heading.node_id());
            check(
                &format!("{mode} command group heading"),
                heading_style.foreground,
                popover,
                page,
                &mut failures,
            );
            let loading = text_style(&mut app, "Loading commands...");
            check(
                &format!("{mode} command loading"),
                loading.foreground,
                popover,
                page,
                &mut failures,
            );
            focus_command_input(&mut app);
            app.type_text("zzz").expect("show empty state");
            app.advance_time(Duration::ZERO).expect("frame");
            let empty = text_style(&mut app, "No commands found.");
            check(
                &format!("{mode} command empty"),
                empty.foreground,
                popover,
                page,
                &mut failures,
            );
        }
        assert!(
            failures.is_empty(),
            "contrast below 4.5:1:\n{}",
            failures.join("\n")
        );
    }
    #[test]
    fn registry_command_input_clips_long_text() {
        let placeholder = signal(String::new());
        let Some(mut app) = headless_app(view! {
            <div class="bg-background p-4 text-foreground">
                <command::Command class="w-[160px]">
                    <command::CommandInput
                        label="Search commands"
                        placeholder={placeholder}
                    />
                    <command::CommandList label="Commands">
                        <command::CommandItem value="alpha">"Alpha"</command::CommandItem>
                    </command::CommandList>
                </command::Command>
            </div>
        }) else {
            return;
        };
        let bounds = app
            .query_one(&Query::by_role(AccessRole::ComboBox).name("Search commands"))
            .expect("command input")
            .bounds;
        let outside = |app: &mut HeadlessApp, baseline: &[u8]| -> bool {
            let image = app.screenshot().expect("screenshot");
            let start_x = (bounds.right() + 1.0).ceil() as u32;
            let top = bounds.top().max(0.0) as u32;
            // Keep to the 36 px input wrapper; the input node itself is 40 px
            // high and its bottom edge overlaps the command list below.
            let bottom = (bounds.top() + 36.0)
                .min(bounds.bottom())
                .min(image.height as f32) as u32;
            for y in top..bottom {
                for x in start_x..image.width {
                    let at = ((y * image.width + x) * 4) as usize;
                    if image.data[at..at + 4] != baseline[at..at + 4] {
                        return true;
                    }
                }
            }
            false
        };
        let baseline = app.screenshot().expect("baseline").data;
        placeholder.set(String::from(
            "A very long command search placeholder that overflows",
        ));
        settle(&mut app);
        assert!(
            !outside(&mut app, &baseline),
            "long placeholder paints outside input bounds {bounds:?}"
        );
        placeholder.set(String::new());
        settle(&mut app);
        app.click(Query::by_role(AccessRole::ComboBox).name("Search commands"))
            .expect("focus command input");
        settle(&mut app);
        let baseline = app.screenshot().expect("focused baseline").data;
        app.type_text("A very long command search value that overflows")
            .expect("type long search");
        settle(&mut app);
        assert!(
            !outside(&mut app, &baseline),
            "long search value paints outside input bounds {bounds:?}"
        );
    }

    #[test]
    fn registry_window_controls_emit_commands_and_do_not_drag_in_a_region() {
        let Some(mut app) = headless_app(view! {
            <div class="flex h-full w-full flex-col bg-background">
                <div class="flex h-10 items-center" data-rui-drag-region>
                    <window_controls::WindowControls />
                </div>
            </div>
        }) else {
            return;
        };
        let minimize = app
            .query_one(&Query::by_name("Minimize"))
            .expect("minimize");
        let point = minimize.bounds.center();
        app.pointer_event(
            PointerPhase::Down,
            point,
            Some(MouseButton::Left),
            PointerKind::Mouse,
        )
        .unwrap();
        assert!(
            app.tree_mut().take_window_commands().is_empty(),
            "a press on a control inside a drag region must not start a window drag"
        );
        app.pointer_event(
            PointerPhase::Up,
            point,
            Some(MouseButton::Left),
            PointerKind::Mouse,
        )
        .unwrap();
        assert_eq!(
            app.tree_mut().take_window_commands(),
            vec![rui::WindowCommand::Minimize]
        );

        app.click(Query::by_name("Maximize")).unwrap();
        assert_eq!(
            app.tree_mut().take_window_commands(),
            vec![rui::WindowCommand::ToggleMaximize]
        );
        app.tree_mut().set_window_maximized(true);
        app.advance_time(Duration::ZERO).unwrap();
        assert!(
            app.query(&Query::by_name("Maximize")).unwrap().is_empty(),
            "the maximized button is labelled Restore"
        );
        app.query_one(&Query::by_name("Restore")).unwrap();
        app.click(Query::by_name("Restore")).unwrap();
        assert_eq!(
            app.tree_mut().take_window_commands(),
            vec![rui::WindowCommand::ToggleMaximize]
        );

        app.click(Query::by_name("Close")).unwrap();
        assert_eq!(
            app.tree_mut().take_window_commands(),
            vec![rui::WindowCommand::Close]
        );
        let close_id = app
            .query_one(&Query::by_name("Close"))
            .expect("close")
            .node_id();
        assert!(
            app.tree()
                .node(close_id)
                .expect("close node")
                .classes()
                .iter()
                .any(|class| class.source().contains("hover:bg-destructive")),
            "close uses the destructive token on hover"
        );
    }

    #[test]
    fn registry_window_controls_accept_a_subset_and_custom_order() {
        let Some(mut app) = headless_app(view! {
            <div class="h-full w-full bg-background">
                <window_controls::WindowControls order={vec![
                    window_controls::WindowControl::Close,
                    window_controls::WindowControl::Minimize,
                ]} />
            </div>
        }) else {
            return;
        };
        assert!(app.query(&Query::by_name("Maximize")).unwrap().is_empty());
        assert!(app.query(&Query::by_name("Restore")).unwrap().is_empty());
        let close = app.query_one(&Query::by_name("Close")).unwrap();
        let minimize = app.query_one(&Query::by_name("Minimize")).unwrap();
        assert!(
            close.bounds.origin.x < minimize.bounds.origin.x,
            "custom order puts close before minimize"
        );
        app.click(Query::by_name("Close")).unwrap();
        assert_eq!(
            app.tree_mut().take_window_commands(),
            vec![rui::WindowCommand::Close]
        );
    }
    fn send_key_event(
        app: &mut HeadlessApp,
        key: Key,
        state: KeyState,
        repeat: bool,
        is_composing: bool,
    ) {
        let mut event = KeyEvent::new(key, state);
        event.repeat = repeat;
        event.is_composing = is_composing;
        app.input(InputEvent::Key(event)).unwrap();
    }

    #[test]
    fn registry_window_controls_apply_class_only_to_the_panel() {
        let panel_class = signal(tw!("gap-2"));
        let Some(mut app) = headless_app(view! {
            <div class="flex h-full w-full items-center bg-background">
                <window_controls::WindowControls class={panel_class} />
            </div>
        }) else {
            return;
        };
        let before = app
            .query_one(&Query::by_name("Minimize"))
            .expect("minimize")
            .bounds;
        let panel_before = app
            .query_one(&Query::by_test_id("window-controls"))
            .expect("panel")
            .bounds;
        panel_class.set(tw!("gap-4 p-4 w-80 h-20"));
        app.advance_time(Duration::ZERO).unwrap();
        let after = app
            .query_one(&Query::by_name("Minimize"))
            .expect("minimize")
            .bounds;
        assert_eq!(
            (after.size.width, after.size.height),
            (before.size.width, before.size.height),
            "panel layout classes must not resize the control buttons"
        );
        let panel_after = app
            .query_one(&Query::by_test_id("window-controls"))
            .expect("panel")
            .bounds;
        assert!(
            panel_after.size.width > panel_before.size.width
                && panel_after.size.height > panel_before.size.height,
            "the reactive class applies to the panel: {panel_before:?} -> {panel_after:?}"
        );
    }

    #[test]
    fn registry_window_controls_keyboard_activates_once_and_cancels_space() {
        let Some(mut app) = headless_app(view! {
            <div class="flex h-full w-full items-center bg-background">
                <window_controls::WindowControls />
            </div>
        }) else {
            return;
        };
        let minimize = Query::by_name("Minimize");
        let maximize = Query::by_name("Maximize");
        let close = Query::by_name("Close");

        app.key("Tab").unwrap();
        assert!(
            app.query_one(&minimize).unwrap().focused,
            "Tab focuses the first control"
        );
        app.key("Enter").unwrap();
        assert_eq!(
            app.tree_mut().take_window_commands(),
            vec![rui::WindowCommand::Minimize]
        );
        send_key_event(
            &mut app,
            Key::Named(NamedKey::Enter),
            KeyState::Pressed,
            true,
            false,
        );
        send_key_event(
            &mut app,
            Key::Named(NamedKey::Enter),
            KeyState::Pressed,
            false,
            true,
        );
        assert!(
            app.tree_mut().take_window_commands().is_empty(),
            "repeat and composing Enters do nothing"
        );

        send_key_event(
            &mut app,
            Key::Named(NamedKey::Space),
            KeyState::Pressed,
            false,
            false,
        );
        assert!(
            app.tree_mut().take_window_commands().is_empty(),
            "Space activates on release"
        );
        send_key_event(
            &mut app,
            Key::Named(NamedKey::Space),
            KeyState::Pressed,
            true,
            false,
        );
        app.key("Tab").unwrap();
        assert!(app.query_one(&maximize).unwrap().focused, "Tab moves on");
        send_key_event(
            &mut app,
            Key::Named(NamedKey::Space),
            KeyState::Released,
            false,
            false,
        );
        assert!(
            app.tree_mut().take_window_commands().is_empty(),
            "blur cancels an armed Space press"
        );

        app.key("Space").unwrap();
        assert_eq!(
            app.tree_mut().take_window_commands(),
            vec![rui::WindowCommand::ToggleMaximize]
        );
        app.key("Tab").unwrap();
        assert!(app.query_one(&close).unwrap().focused, "Tab reaches Close");
        send_key_event(
            &mut app,
            Key::Named(NamedKey::Space),
            KeyState::Pressed,
            false,
            false,
        );
        send_key_event(
            &mut app,
            Key::Named(NamedKey::Space),
            KeyState::Pressed,
            true,
            false,
        );
        assert!(
            app.tree_mut().take_window_commands().is_empty(),
            "Space and its repeat do not close on key down"
        );
        send_key_event(
            &mut app,
            Key::Named(NamedKey::Space),
            KeyState::Released,
            false,
            false,
        );
        assert_eq!(
            app.tree_mut().take_window_commands(),
            vec![rui::WindowCommand::Close]
        );

        // An IME-composed Space never arms and never closes.
        send_key_event(
            &mut app,
            Key::Named(NamedKey::Space),
            KeyState::Pressed,
            false,
            true,
        );
        send_key_event(
            &mut app,
            Key::Named(NamedKey::Space),
            KeyState::Released,
            false,
            false,
        );
        assert!(app.tree_mut().take_window_commands().is_empty());
    }
    fn has_class_source(app: &HeadlessApp, needle: &str) -> bool {
        app.tree().nodes().any(|node| {
            node.classes()
                .iter()
                .any(|class| class.source().contains(needle))
        })
    }

    fn wait_for_code_class(app: &mut HeadlessApp, needle: &str, timeout: Duration) {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            if has_class_source(app, needle) {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for class containing {needle}"
            );
            app.advance_time(Duration::ZERO).expect("frame");
            std::thread::yield_now();
        }
    }

    /// Node id of the code block root, the element carrying `data-state`.
    fn code_block_root(app: &HeadlessApp) -> NodeId {
        let content = app
            .tree()
            .nodes()
            .find(|node| attr(app, node.id(), "data-code-block-content").is_some())
            .expect("code block content")
            .id();
        app.tree()
            .node(content)
            .and_then(|node| node.parent())
            .expect("code block root")
    }

    /// Node ids of the rendered code lines inside the code block, in order.
    fn code_line_ids(app: &HeadlessApp) -> Vec<NodeId> {
        fn collect(app: &HeadlessApp, id: NodeId, out: &mut Vec<NodeId>) {
            let Some(node) = app.tree().node(id) else {
                return;
            };
            if matches!(node.kind(), rui::tree::NodeKind::RichText) {
                out.push(id);
            }
            for child in node.children() {
                collect(app, *child, out);
            }
        }
        let mut ids = Vec::new();
        collect(app, code_block_root(app), &mut ids);
        ids
    }

    fn text_contents(app: &HeadlessApp) -> Vec<String> {
        app.tree()
            .nodes()
            .filter_map(|node| match node.kind() {
                rui::tree::NodeKind::Text { content } => Some(content.get()),
                _ => None,
            })
            .collect()
    }

    fn svg_markups(app: &HeadlessApp) -> Vec<String> {
        app.tree()
            .nodes()
            .filter_map(|node| match node.kind() {
                rui::tree::NodeKind::Svg { markup } => Some(markup.get()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn registry_code_block_copy_copies_exact_source_and_switches_feedback() {
        let text = "fn main() {\r\n\tlet s = \"😀\";  \r\n}\r\n";
        let source = signal(String::from(text));
        let Some(mut app) = headless_app(view! {
            <div class="w-full bg-background p-4 text-foreground">
                <code_block::CodeBlock
                    source={source}
                    language="rs"
                    title="src/main.rs"
                    line_numbers=true
                />
            </div>
        }) else {
            return;
        };
        app.query_one(&Query::by_text("Rust"))
            .expect("language label");
        app.query_one(&Query::by_text("src/main.rs"))
            .expect("title");
        let copy = Query::by_role(AccessRole::Button).name("Copy");
        app.click(copy.clone()).expect("copy by pointer");
        assert_eq!(app.tree().clipboard().read().as_deref(), Some(text));
        app.query_one(&Query::by_role(AccessRole::Button).name("Copied"))
            .expect("copied accessible name");
        let check = String::from(rui::icons::CHECK.svg());
        let copy_icon = String::from(rui::icons::COPY.svg());
        let markups = svg_markups(&app);
        assert!(markups.iter().any(|markup| markup.contains(&check)));
        assert!(!markups.iter().any(|markup| markup.contains(&copy_icon)));
        app.advance_time(Duration::from_millis(1000))
            .expect("still copied");
        app.query_one(&Query::by_role(AccessRole::Button).name("Copied"))
            .expect("feedback lasts");
        app.advance_time(Duration::from_millis(600))
            .expect("feedback resets");
        app.query_one(&Query::by_role(AccessRole::Button).name("Copy"))
            .expect("copy label returns");
        let markups = svg_markups(&app);
        assert!(markups.iter().any(|markup| markup.contains(&copy_icon)));

        // The copy button is focused after the click; Enter and Space copy
        // the current source, including an update while the block is open.
        source.set(String::from("let updated = 1;\r\n"));
        app.advance_time(Duration::ZERO).expect("source update");
        app.key("Enter").expect("copy with Enter");
        assert_eq!(
            app.tree().clipboard().read().as_deref(),
            Some("let updated = 1;\r\n")
        );
        source.set(String::from("let second = 2;"));
        app.advance_time(Duration::ZERO).expect("source update");
        app.key("Space").expect("copy with Space");
        assert_eq!(
            app.tree().clipboard().read().as_deref(),
            Some("let second = 2;")
        );
        app.query_one(&Query::by_role(AccessRole::Button).name("Copied"))
            .expect("keyboard copy shows feedback");
    }

    #[test]
    fn registry_code_block_copies_while_the_source_is_streaming() {
        let source = signal(String::from("fn main() {\r\n"));
        let Some(mut app) = headless_app(view! {
            <div class="w-full bg-background p-4 text-foreground">
                <code_block::CodeBlock source={source} language="rs" />
            </div>
        }) else {
            return;
        };
        app.click(Query::by_test_id("code-block-copy"))
            .expect("copy initial chunk");
        assert_eq!(
            app.tree().clipboard().read().as_deref(),
            Some("fn main() {\r\n")
        );
        source.update(|text| text.push_str("\tlet x = 1;  \r\n"));
        app.advance_time(Duration::ZERO).expect("streamed chunk");
        app.click(Query::by_test_id("code-block-copy"))
            .expect("copy while streaming");
        assert_eq!(
            app.tree().clipboard().read().as_deref(),
            Some("fn main() {\r\n\tlet x = 1;  \r\n")
        );
    }

    #[test]
    fn registry_code_block_labels_known_and_unknown_languages() {
        let Some(mut app) = headless_app(view! {
            <div class="flex w-full flex-col gap-4 bg-background p-4 text-foreground">
                <code_block::CodeBlock source="fn main() {}" language="rs" />
                <code_block::CodeBlock source="graph TD\n A --> B" language="mermaid" />
            </div>
        }) else {
            return;
        };
        app.query_one(&Query::by_text("Rust")).expect("known label");
        app.query_one(&Query::by_text("mermaid"))
            .expect("raw unknown label");
        assert!(has_class_source(&app, "text-code-keyword"));
        let plain_nodes = app
            .tree()
            .nodes()
            .filter(|node| {
                node.classes()
                    .iter()
                    .any(|class| class.source().contains("text-code-plain"))
            })
            .count();
        assert!(plain_nodes > 0, "unknown language falls back to plain text");
        let unknown_text = text_contents(&app);
        assert!(unknown_text.iter().any(|text| text.contains("A --> B")));
    }

    #[test]
    fn registry_code_block_selection_copies_without_line_numbers() {
        let source = "fn main() {\n\tlet x = 1;  \n\n    let y = \"😀\";\n}";
        let Some(mut app) = headless_app(view! {
            <div class="w-full bg-background p-4 text-foreground">
                <code_block::CodeBlock source={source} language="rs" line_numbers=true />
            </div>
        }) else {
            return;
        };
        let rows: Vec<Rect> = app
            .tree()
            .nodes()
            .filter(|node| matches!(node.kind(), rui::tree::NodeKind::RichText))
            .map(|node| node.bounds())
            .collect();
        assert_eq!(rows.len(), 5, "five code lines");
        let start = Point::new(rows[0].left() + 0.5, rows[0].center().y);
        let end = Point::new(rows[4].right() + 20.0, rows[4].center().y);
        app.drag(start, end).expect("drag over code");
        app.advance_time(Duration::ZERO).expect("selection frame");
        let selected = app.tree().selected_text().expect("selection text");
        assert_eq!(selected, source);
        assert!(!selected.contains('1') || source.contains('1'));
        assert!(
            !selected
                .lines()
                .any(|line| line.trim_start().starts_with("2\t")),
            "line numbers must not be part of the selection: {selected:?}"
        );
        use rui::core::events::Modifiers;
        let command = Modifiers {
            meta: cfg!(target_os = "macos"),
            control: !cfg!(target_os = "macos"),
            ..Modifiers::NONE
        };
        app.key_with("c", command).expect("copy selection");
        assert_eq!(app.tree().clipboard().read().as_deref(), Some(source));
    }

    #[test]
    fn registry_code_block_append_rebuilds_only_changed_lines() {
        let source = signal(String::from("let a = 1;\nlet b = 2;\n"));
        let Some(mut app) = headless_app(view! {
            <div class="w-full bg-background p-4 text-foreground">
                <code_block::CodeBlock source={source} language="rs" />
            </div>
        }) else {
            return;
        };
        let line_ids = |app: &HeadlessApp| -> Vec<NodeId> {
            app.tree()
                .nodes()
                .filter(|node| matches!(node.kind(), rui::tree::NodeKind::RichText))
                .map(|node| node.id())
                .collect()
        };
        let before = line_ids(&app);
        assert_eq!(before.len(), 2);
        source.set(String::from("let a = 1;\nlet b = 2;\nlet c = 3;\n"));
        app.advance_time(Duration::ZERO).expect("append line");
        let after = line_ids(&app);
        assert_eq!(after.len(), 3);
        assert_eq!(after[..2], before[..]);
        assert_ne!(after[2], before[1]);
        source.set(String::from(
            "let a = 1;\nlet b = 2;\nlet c = 3; let d = 4;\n",
        ));
        app.advance_time(Duration::ZERO)
            .expect("append to last line");
        let after = line_ids(&app);
        assert_eq!(after.len(), 3);
        assert_eq!(after[..2], before[..]);
        assert_ne!(after[2], before[1]);
    }

    #[test]
    fn registry_code_block_highlights_large_sources_off_thread_and_drops_stale_results() {
        let first = format!("// {}\n", "comment ".repeat(100)).repeat(40);
        let second = format!("let value = \"{}\";\n", "text ".repeat(180)).repeat(20);
        assert!(first.len() > rui::code_view::LARGE_SOURCE_THRESHOLD);
        assert!(second.len() > rui::code_view::LARGE_SOURCE_THRESHOLD);
        let source = signal(first.clone());
        let Some(mut app) = headless_app(view! {
            <div class="w-full bg-background p-4 text-foreground">
                <code_block::CodeBlock source={source} language="rs" />
            </div>
        }) else {
            return;
        };
        // The first worker starts while mounting; replace the source before
        // its queued result is applied.
        source.set(second.clone());
        app.advance_time(Duration::ZERO)
            .expect("start second worker");
        wait_for_code_class(&mut app, "text-code-keyword", Duration::from_secs(10));
        // The stale first result (comments, no keywords) must not replace the
        // fresh second result even when it finishes later.
        for _ in 0..32 {
            app.advance_time(Duration::ZERO).expect("pump stale result");
            assert!(has_class_source(&app, "text-code-keyword"));
            std::thread::yield_now();
        }
        assert!(!has_class_source(&app, "text-code-comment"));
    }

    #[test]
    fn registry_code_block_unmounts_while_highlighting_large_source() {
        let large = format!("let value = \"{}\";\n", "text ".repeat(180)).repeat(20);
        let mounted = signal(true);
        let source = signal(large);
        let Some(mut app) = headless_app(view! {
            <div class="w-full bg-background p-4 text-foreground">
                <Show when={mounted}>
                    <code_block::CodeBlock source={source} language="rs" />
                </Show>
            </div>
        }) else {
            return;
        };
        mounted.set(false);
        app.advance_time(Duration::ZERO).expect("unmount frame");
        assert!(
            app.tree()
                .nodes()
                .all(|node| !matches!(node.kind(), rui::tree::NodeKind::RichText))
        );
        drop(app);
        std::thread::yield_now();
    }

    #[test]
    fn registry_code_block_growing_large_source_keeps_the_highlighted_prefix() {
        let mut code = String::new();
        for index in 0..2000 {
            code.push_str(&format!("let value_{index} = {index};\n"));
        }
        assert!(code.len() > rui::code_view::LARGE_SOURCE_THRESHOLD);
        let source = signal(code);
        let Some(mut app) = headless_app(view! {
            <div class="w-full bg-background p-4 text-foreground">
                <code_block::CodeBlock source={source} language="rs" />
            </div>
        }) else {
            return;
        };
        wait_for_code_class(&mut app, "text-code-keyword", Duration::from_secs(10));
        let before = code_line_ids(&app);
        assert_eq!(before.len(), 2000);

        // Appending grows the block: the highlighted prefix keeps its styles
        // and its nodes while the worker highlights the new source.
        source.update(|text| text.push_str("let appended = 1;\n"));
        app.advance_time(Duration::ZERO).expect("append frame");
        assert!(
            has_class_source(&app, "text-code-keyword"),
            "the unchanged prefix keeps its highlight while the worker runs"
        );
        let after = code_line_ids(&app);
        assert_eq!(after.len(), 2001);
        assert_eq!(&after[..2000], &before[..]);

        // Further chunks arrive while the worker runs; the latest source is
        // highlighted once the worker finishes, still keeping the prefix.
        source.update(|text| text.push_str("let second = 2;\n"));
        source.update(|text| text.push_str("let marker = \"final-marker\";\n"));
        app.advance_time(Duration::ZERO).expect("chunk frames");
        assert!(has_class_source(&app, "text-code-keyword"));
        wait_for_code_class(&mut app, "text-code-string", Duration::from_secs(10));
        assert_eq!(
            attr(&app, code_block_root(&app), "data-state").as_deref(),
            Some("ready")
        );
        let final_lines = code_line_ids(&app);
        assert_eq!(&final_lines[..2000], &before[..]);

        // The copy button copies the exact current source.
        app.click(Query::by_test_id("code-block-copy"))
            .expect("copy");
        assert_eq!(
            app.tree().clipboard().read().as_deref(),
            Some(source.get_untracked().as_str())
        );
    }

    /// A small highlighted source just below the threshold.
    fn small_highlighted_source() -> String {
        let mut source = String::new();
        while source.len() < rui::code_view::LARGE_SOURCE_THRESHOLD - 512 {
            let n = source.len();
            source.push_str(&format!("let value_{n} = {n};\n"));
        }
        assert!(source.len() <= rui::code_view::LARGE_SOURCE_THRESHOLD);
        assert!(source.ends_with('\n'));
        source
    }

    #[test]
    fn registry_code_block_crossing_the_threshold_keeps_the_highlight() {
        let small = small_highlighted_source();
        let source = signal(small.clone());
        let Some(mut app) = headless_app(view! {
            <div class="w-full bg-background p-4 text-foreground">
                <code_block::CodeBlock source={source} language="rs" />
            </div>
        }) else {
            return;
        };
        app.advance_time(Duration::ZERO).expect("small frame");
        assert!(
            has_class_source(&app, "text-code-keyword"),
            "the small source is highlighted synchronously"
        );
        assert_eq!(
            attr(&app, code_block_root(&app), "data-state").as_deref(),
            Some("ready")
        );

        // Growing across the threshold: the complete lines keep their styles
        // in the very next frame, also when the worker for the crossed source
        // is not done yet.
        source.update(|text| {
            text.push_str(&"let pad = 0;\n".repeat(64));
            text.push_str("let crossed = 1;\n");
        });
        assert!(source.get_untracked().len() > rui::code_view::LARGE_SOURCE_THRESHOLD);
        app.advance_time(Duration::ZERO).expect("crossing frame");
        assert!(
            has_class_source(&app, "text-code-keyword"),
            "the complete lines keep their highlight at the crossing"
        );
    }

    /// Lets the result for one source arrive after the source grew. Returns
    /// whether a frame showed that result while the block was not ready, or
    /// `None` without a GPU adapter.
    fn outdated_result_shows_its_prefix() -> Option<bool> {
        let small = small_highlighted_source();
        let mut large = small.clone();
        large.push_str(&"let pad = 0;\n".repeat(64));
        large.push_str("let marker_a = \"aaa\";\n");
        assert!(large.len() > rui::code_view::LARGE_SOURCE_THRESHOLD);
        let source = signal(small);
        let mut app = headless_app(view! {
            <div class="w-full bg-background p-4 text-foreground">
                <code_block::CodeBlock source={source} language="rs" />
            </div>
        })?;
        app.advance_time(Duration::ZERO).expect("small frame");
        assert!(has_class_source(&app, "text-code-keyword"));

        // The worker for `large` starts in this frame; then the source grows.
        source.set(large.clone());
        app.advance_time(Duration::ZERO).expect("crossing frame");
        let mut larger = large;
        larger.push_str("let marker_b = \"bbb\";\n");
        source.set(larger);

        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            app.advance_time(Duration::ZERO).expect("frame");
            let ready = attr(&app, code_block_root(&app), "data-state").as_deref() == Some("ready");
            // Only the highlight of `large` or `larger` has string tokens.
            if has_class_source(&app, "text-code-string") {
                return Some(!ready);
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for the highlight"
            );
            std::thread::yield_now();
        }
    }

    #[test]
    fn registry_code_block_outdated_result_highlights_its_prefix() {
        // The workers race with the frames: on a slow machine both results can
        // arrive within one frame, which hides the state in between. A dropped
        // result never shows that state, so one round that shows it is enough.
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            match outdated_result_shows_its_prefix() {
                None | Some(true) => return,
                Some(false) => assert!(
                    std::time::Instant::now() < deadline,
                    "the outdated result highlights its prefix while the block is not ready"
                ),
            }
        }
    }

    #[test]
    fn registry_code_block_tokens_meet_contrast_in_light_and_dark() {
        let tokens = [
            "code-plain",
            "code-keyword",
            "code-type",
            "code-function",
            "code-string",
            "code-number",
            "code-comment",
            "code-operator",
            "code-punctuation",
            "code-property",
            "code-attribute",
            "code-constant",
            "code-tag",
            "code-regexp",
            "code-heading",
            "code-link",
            "code-emphasis",
            "code-lifetime",
            "code-variable",
            "code-inserted",
            "code-deleted",
            "code-meta",
        ];
        let mut failures = Vec::new();
        for dark in [false, true] {
            let mode = if dark { "dark" } else { "light" };
            let background = token_color("muted", dark);
            for token in tokens {
                let foreground = token_color(token, dark);
                let ratio = foreground.contrast_ratio(&background);
                eprintln!("{mode} {token}: {ratio:.2}:1");
                if ratio < 4.5 {
                    failures.push(format!("{mode} {token}: {ratio:.2}:1"));
                }
            }
        }
        assert!(
            failures.is_empty(),
            "code token contrast below 4.5:1 on muted:\n{}",
            failures.join("\n")
        );
    }

    #[test]
    fn registry_code_block_diff_marks_lines_with_signs_and_backgrounds() {
        let patch = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,2 @@\n context\n-old line\n+new line";
        let Some(app) = headless_app(view! {
            <div class="w-full bg-background p-4 text-foreground">
                <code_block::CodeBlock source={patch} language="diff" line_numbers=true />
            </div>
        }) else {
            return;
        };
        let added = app
            .tree()
            .nodes()
            .find(|node| attr(&app, node.id(), "data-diff").as_deref() == Some("added"))
            .expect("added row");
        let removed = app
            .tree()
            .nodes()
            .find(|node| attr(&app, node.id(), "data-diff").as_deref() == Some("removed"))
            .expect("removed row");
        assert!(
            added
                .classes()
                .iter()
                .any(|class| class.source().contains("bg-foreground/5"))
        );
        assert!(
            removed
                .classes()
                .iter()
                .any(|class| class.source().contains("bg-code-deleted/10"))
        );
        let texts = text_contents(&app);
        assert!(texts.iter().any(|text| text.contains("+new line")));
        assert!(texts.iter().any(|text| text.contains("-old line")));
        assert!(
            !added
                .classes()
                .iter()
                .any(|class| class.source().contains("text-code-inserted")),
            "inserted token is on the text span, not the row"
        );
    }

    #[test]
    fn registry_code_block_scrolls_long_lines_inside_and_wraps_when_asked() {
        let long = format!("const text = \"{}\";", "x".repeat(160));
        let Some(app) = headless_app(view! {
            <div class="w-64 bg-background p-4 text-foreground">
                <code_block::CodeBlock source={long.clone()} language="ts" />
            </div>
        }) else {
            return;
        };
        let content = app
            .tree()
            .nodes()
            .find(|node| attr(&app, node.id(), "data-code-block-content").is_some())
            .expect("content")
            .bounds();
        let row = app
            .tree()
            .nodes()
            .find(|node| matches!(node.kind(), rui::tree::NodeKind::RichText))
            .expect("line text")
            .bounds();
        let root = app
            .tree()
            .nodes()
            .find(|node| {
                node.classes()
                    .iter()
                    .any(|class| class.source().contains("rounded-lg"))
            })
            .expect("root")
            .bounds();
        assert!(
            row.size.width > content.size.width,
            "row {row:?} content {content:?}"
        );
        assert!(
            root.size.width <= 256.0,
            "page must not grow sideways: {root:?}"
        );
        assert!(content.origin.x + content.size.width <= 256.0);

        let Some(wrapped) = headless_app(view! {
            <div class="w-64 bg-background p-4 text-foreground">
                <code_block::CodeBlock source={long} language="ts" wrap=true />
            </div>
        }) else {
            return;
        };
        let wrapped_content = wrapped
            .tree()
            .nodes()
            .find(|node| attr(&wrapped, node.id(), "data-code-block-content").is_some())
            .expect("wrapped content")
            .bounds();
        let wrapped_row = wrapped
            .tree()
            .nodes()
            .find(|node| matches!(node.kind(), rui::tree::NodeKind::RichText))
            .expect("wrapped line")
            .bounds();
        assert!(wrapped_row.size.width <= wrapped_content.size.width);
        assert!(wrapped_row.size.height > content.size.height - 1.0);
    }

    fn markdown_block_nodes(app: &HeadlessApp) -> Vec<(u64, NodeId)> {
        app.tree()
            .nodes()
            .filter_map(|node| {
                let id = attr(app, node.id(), "data-block-id")?;
                Some((id.parse::<u64>().ok()?, node.id()))
            })
            .collect()
    }

    fn markdown_content_node(app: &HeadlessApp, wrapper: NodeId) -> NodeId {
        fn descend(tree: &UiTree, id: NodeId) -> Option<NodeId> {
            let node = tree.node(id)?;
            if !node.is_fragment() {
                return Some(id);
            }
            for child in node.children().iter().copied() {
                if let Some(found) = descend(tree, child) {
                    return Some(found);
                }
            }
            None
        }
        let children = app.tree().node(wrapper).expect("wrapper").children();
        descend(app.tree(), children[0]).expect("content node")
    }

    fn markdown_block_content_nodes(app: &HeadlessApp) -> Vec<(u64, NodeId, NodeId)> {
        markdown_block_nodes(app)
            .into_iter()
            .map(|(id, wrapper)| (id, wrapper, markdown_content_node(app, wrapper)))
            .collect()
    }

    #[test]
    fn registry_markdown_renders_blocks_inline_spans_and_raw_html_as_text() {
        let source = "# Title\n\nA paragraph with **bold**, *em*, ~~gone~~, `code`, a [link](https://example.test/docs), an autolink https://bare.example.test.\n\n> quote text\n\n- one\n  - nested\n3. three\n\n- [ ] todo\n- [x] done\n\n| Left | Center | Right |\n| :--- | :---: | ---: |\n| a | **b** | `c` |\n\n---\n\n```rust\nfn main() {}\n```\n\n    indented\n\n<div>raw html</div> and an image ![Alt text](https://example.test/remote.png)";
        let Some(mut app) = headless_app(view! {
            <div class="w-full max-w-2xl bg-background p-6 text-foreground">
                <markdown::Markdown source={source} />
            </div>
        }) else {
            return;
        };
        app.query_one(&Query::by_role(AccessRole::Heading).name("Title"))
            .expect("heading role and name");
        let heading = app
            .query_one(&Query::by_role(AccessRole::Heading).name("Title"))
            .unwrap()
            .node_id();
        let heading_node = app.tree().node(heading).expect("heading node");
        assert_eq!(
            attr(&app, heading, "aria-level").as_deref(),
            Some("1"),
            "heading level attribute"
        );
        assert!(
            heading_node
                .classes()
                .iter()
                .any(|class| class.source().contains("text-2xl"))
        );
        let lists = app.query(&Query::by_role(AccessRole::List)).unwrap();
        assert_eq!(lists.len(), 4, "unordered, nested, ordered, task lists");
        assert_eq!(
            app.query(&Query::by_role(AccessRole::ListItem))
                .unwrap()
                .len(),
            5
        );
        let table = app
            .query_one(&Query::by_role(AccessRole::Table).name("Markdown table"))
            .expect("table role");
        assert_eq!(app.access_map()[&table.node_id()].role, AccessRole::Table);
        let header = app
            .query_one(&Query::by_role(AccessRole::ColumnHeader).name("Center"))
            .expect("centered header");
        assert!(
            app.tree()
                .node(header.node_id())
                .unwrap()
                .classes()
                .iter()
                .any(|class| class.source().contains("text-center"))
        );
        let cell = app
            .query_one(&Query::by_role(AccessRole::Cell).name("c"))
            .expect("right cell");
        assert!(
            app.tree()
                .node(cell.node_id())
                .unwrap()
                .classes()
                .iter()
                .any(|class| class.source().contains("text-right"))
        );
        let texts = text_contents(&app);
        assert!(
            texts
                .iter()
                .any(|text| text.contains("<div>raw html</div>"))
        );
        assert!(texts.iter().any(|text| text.contains("Alt text")));
        assert!(
            app.tree()
                .nodes()
                .all(|node| !matches!(node.kind(), rui::tree::NodeKind::Image { .. })),
            "remote image targets must not load as images"
        );

        app.query_one(&Query::by_text("Rust"))
            .expect("fence language reaches CodeBlock");
        assert!(has_class_source(&app, "text-code-keyword"));
        let link = app
            .query_one(&Query::by_role(AccessRole::Link).name("link"))
            .expect("explicit link");
        assert_eq!(
            attr(&app, link.node_id(), "href").as_deref(),
            Some("https://example.test/docs")
        );
        assert!(
            text_contents(&app)
                .iter()
                .any(|text| text.contains("https://bare.example.test"))
        );
        assert!(
            app.query(&Query::by_role(AccessRole::Link).name("https://bare.example.test"))
                .unwrap()
                .len()
                == 1
        );
        assert!(has_class_source(&app, "font-semibold"));
        assert!(has_class_source(&app, "italic"));
        assert!(has_class_source(&app, "line-through"));
        assert!(has_class_source(&app, "font-mono"));
        assert_eq!(
            app.query(&Query::by_role(AccessRole::Separator))
                .unwrap()
                .len(),
            1
        );
        app.query_one(&Query::by_role(AccessRole::Checkbox).name("todo"))
            .expect("unchecked task checkbox");
        app.query_one(&Query::by_role(AccessRole::Checkbox).name("done"))
            .expect("checked task checkbox");
    }

    #[test]
    fn registry_markdown_link_and_task_callbacks_are_app_owned() {
        let links = Rc::new(RefCell::new(Vec::<String>::new()));
        let tasks = Rc::new(RefCell::new(Vec::<(usize, bool)>::new()));
        let link_target = Rc::clone(&links);
        let task_target = Rc::clone(&tasks);
        let source = "Read [docs](https://example.test/docs) and [bad](javascript:alert(1)) and https://bare.example.test.\n\n- [ ] First\n- [x] Second";
        let Some(mut app) = headless_app(view! {
            <div class="w-full max-w-2xl bg-background p-6 text-foreground">
                <markdown::Markdown
                    source={source}
                    on_link={move |url: String| link_target.borrow_mut().push(url)}
                    on_task_toggle={move |(index, checked): (usize, bool)| {
                        task_target.borrow_mut().push((index, checked));
                    }}
                />
            </div>
        }) else {
            return;
        };
        app.click(Query::by_role(AccessRole::Link).name("docs"))
            .expect("pointer link click");
        assert_eq!(
            links.borrow().as_slice(),
            &["https://example.test/docs".to_string()]
        );
        assert!(
            app.tree_mut().take_window_commands().is_empty(),
            "the item must never open a link itself"
        );
        let bad = Query::by_role(AccessRole::Link).name("bad");
        app.click(bad.clone()).expect("click javascript link");
        assert_eq!(
            links.borrow().last().map(String::as_str),
            Some("javascript:alert(1)"),
            "target arrives exactly as written"
        );
        assert!(
            app.tree_mut().take_window_commands().is_empty(),
            "javascript link is only passed to the callback"
        );

        // Pointer click on a task invokes the callback without changing the model.
        let first = Query::by_role(AccessRole::Checkbox).name("First");
        let second = Query::by_role(AccessRole::Checkbox).name("Second");
        app.click(first.clone()).expect("toggle first task");
        assert_eq!(tasks.borrow().as_slice(), &[(0, true)]);
        let checked = app.query_one(&first).expect("first checkbox").node_id();
        assert_eq!(
            attr(&app, checked, "aria-checked").as_deref(),
            Some("false")
        );
        app.click(first.clone())
            .expect("second callback uses same state");
        assert_eq!(tasks.borrow().as_slice(), &[(0, true), (0, true)]);
        app.click(second.clone()).expect("toggle checked task");
        assert_eq!(
            tasks.borrow().last().copied(),
            Some((1, false)),
            "index follows document order"
        );
        let second_id = app.query_one(&second).unwrap().node_id();
        assert_eq!(
            attr(&app, second_id, "aria-checked").as_deref(),
            Some("true")
        );

        // Focus and keyboard: Tab reaches the first link, Enter activates it.
        app.key("Tab").expect("focus first link");
        let focused_link = focused(&mut app).expect("focused link");
        assert_eq!(focused_link.role, AccessRole::Link);
        assert_eq!(focused_link.name.as_deref(), Some("docs"));
        app.key("Enter").expect("activate link with Enter");
        assert_eq!(
            links.borrow().last().map(String::as_str),
            Some("https://example.test/docs")
        );
        assert!(app.tree_mut().take_window_commands().is_empty());

        // Task checkboxes join the tab order and toggle with Space through the
        // checkbox primitive, still only reporting to the application.
        for _ in 0..3 {
            app.key("Tab").expect("tab to first task");
        }
        let focused_task = focused(&mut app).expect("focused task checkbox");
        assert_eq!(focused_task.role, AccessRole::Checkbox);
        assert_eq!(focused_task.name.as_deref(), Some("First"));
        let before = tasks.borrow().len();
        app.key("Space").expect("toggle task with Space");
        assert_eq!(tasks.borrow().len(), before + 1);
        assert_eq!(tasks.borrow().last().copied(), Some((0, true)));
    }

    #[test]
    fn registry_markdown_task_toggle_keeps_the_keyboard_focus() {
        // The application owns the task state and applies toggles to the
        // source, which remounts the changed list block.
        let states = Rc::new(RefCell::new(vec![false, false]));
        let source = signal(String::from("- [ ] First\n- [ ] Second"));
        let on_task = {
            let states = Rc::clone(&states);
            move |(index, checked): (usize, bool)| {
                states.borrow_mut()[index] = checked;
                let names = ["First", "Second"];
                let text = states
                    .borrow()
                    .iter()
                    .enumerate()
                    .map(|(i, done)| {
                        format!("- [{}] {}\n", if *done { "x" } else { " " }, names[i])
                    })
                    .collect::<String>();
                source.set(text);
            }
        };
        let Some(mut app) = headless_app(view! {
            <div class="w-full max-w-xl bg-background p-6 text-foreground">
                <markdown::Markdown source={source} on_task_toggle={on_task} />
            </div>
        }) else {
            return;
        };
        app.advance_time(Duration::ZERO).expect("settle");
        app.key("Tab").expect("tab to the first task");
        let focused_el = focused(&mut app).expect("focused task");
        assert_eq!(focused_el.role, AccessRole::Checkbox);
        assert_eq!(focused_el.name.as_deref(), Some("First"));

        // Toggling with Space remounts the list block; the remounted checkbox
        // of the same task takes the focus back.
        app.key("Space").expect("toggle the first task");
        let mut refocused = false;
        for _ in 0..8 {
            app.advance_time(Duration::ZERO).expect("frame");
            if let Some(focused) = focused(&mut app)
                && focused.role == AccessRole::Checkbox
                && focused.name.as_deref() == Some("First")
            {
                refocused = true;
                break;
            }
        }
        assert!(refocused, "the toggled task keeps the keyboard focus");
        let first = app
            .query_one(&Query::by_role(AccessRole::Checkbox).name("First"))
            .expect("first checkbox");
        assert_eq!(
            attr(&app, first.node_id(), "aria-checked").as_deref(),
            Some("true"),
            "the application applied the toggle"
        );

        // The next task behaves the same.
        app.key("Tab").expect("tab to the second task");
        let focused_el = focused(&mut app).expect("focused task");
        assert_eq!(focused_el.name.as_deref(), Some("Second"));
        app.key("Space").expect("toggle the second task");
        let mut refocused = false;
        for _ in 0..8 {
            app.advance_time(Duration::ZERO).expect("frame");
            if let Some(focused) = focused(&mut app)
                && focused.role == AccessRole::Checkbox
                && focused.name.as_deref() == Some("Second")
            {
                refocused = true;
                break;
            }
        }
        assert!(refocused, "the second toggled task keeps the focus");
    }

    #[test]
    fn registry_markdown_ignored_toggle_does_not_steal_the_focus_later() {
        // A read-only streamed document: on_task_toggle defaults to a no-op,
        // so the toggle is ignored and the source only changes when the
        // stream appends.
        let text = signal(String::new());
        let source = signal(String::from("- [ ] First\n- [ ] Second"));
        let Some(mut app) = headless_app(view! {
            <div class="flex w-full max-w-xl flex-col gap-4 bg-background p-6 text-foreground">
                <markdown::Markdown source={source} />
                <input::Input
                    label="Notes"
                    value={text}
                    on:change={move |next: String| text.set(next)}
                />
            </div>
        }) else {
            return;
        };
        app.advance_time(Duration::ZERO).expect("settle");
        app.key("Tab").expect("tab to the first task");
        let focused_el = focused(&mut app).expect("focused task");
        assert_eq!(focused_el.role, AccessRole::Checkbox);
        assert_eq!(focused_el.name.as_deref(), Some("First"));
        app.key("Space").expect("toggle the task");

        // Move on to the text field and type.
        app.click(Query::by_role(AccessRole::TextInput).name("Notes"))
            .expect("focus the text field");
        app.type_text("abc").expect("type");

        // The stream changes the list block, which remounts it. The focus
        // must stay in the text field: the blur when the focus moved there
        // cleared the pending restore.
        source.update(|text| text.push_str("- [ ] Third\n"));
        for _ in 0..4 {
            app.advance_time(Duration::ZERO).expect("stream frame");
        }
        let focused_el = focused(&mut app).expect("focused element");
        assert_eq!(focused_el.role, AccessRole::TextInput);
        assert_eq!(focused_el.name.as_deref(), Some("Notes"));
        assert_eq!(text.get_untracked(), "abc");
    }

    #[test]
    fn registry_markdown_ignored_toggle_leaves_no_pending_restore() {
        let source = signal(String::from("- [ ] First\n- [ ] Second"));
        let Some(mut app) = headless_app(view! {
            <div class="w-full max-w-xl bg-background p-6 text-foreground">
                <markdown::Markdown source={source} />
            </div>
        }) else {
            return;
        };
        app.advance_time(Duration::ZERO).expect("settle");
        app.key("Tab").expect("tab to the first task");
        app.key("Space").expect("toggle the task");

        // Move the focus away and come back.
        app.key("Tab").expect("tab away");
        let focused_el = focused(&mut app).expect("focused task");
        assert_eq!(focused_el.name.as_deref(), Some("Second"));
        app.key_with(
            "Tab",
            rui::events::Modifiers {
                shift: true,
                ..rui::events::Modifiers::NONE
            },
        )
        .expect("tab back");
        let focused_el = focused(&mut app).expect("focused task");
        assert_eq!(focused_el.name.as_deref(), Some("First"));

        // A stream update remounts the list. The blur when the focus moved
        // away cleared the pending restore, so the remounted checkbox must
        // not pull the focus back.
        source.update(|text| text.push_str("- [ ] Third\n"));
        for _ in 0..4 {
            app.advance_time(Duration::ZERO).expect("stream frame");
        }
        let stolen = focused(&mut app).is_some_and(|element| element.role == AccessRole::Checkbox);
        assert!(!stolen, "no pending restore pulls the focus back");
    }

    #[test]
    fn registry_markdown_supplied_images_render_and_remote_alts_do_not_fetch() {
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 10\"><rect width=\"20\" height=\"10\" fill=\"#2255aa\"/></svg>";
        let mut images = std::collections::HashMap::new();
        images.insert(String::from("local.svg"), String::from(svg));
        let images = signal(images);
        let source =
            "Before ![Local alt](local.svg) after ![Remote alt](https://example.test/remote.png)";
        let Some(app) = headless_app(view! {
            <div class="w-full max-w-xl bg-background p-6 text-foreground">
                <markdown::Markdown source={source} images={images} />
            </div>
        }) else {
            return;
        };
        assert!(
            app.tree()
                .nodes()
                .any(|node| matches!(node.kind(), rui::tree::NodeKind::Image { .. })),
            "an app-supplied source renders with the image view"
        );

        let texts = text_contents(&app);
        assert!(texts.iter().any(|text| text.contains("Before ")));
        assert!(texts.iter().any(|text| text.contains(" after ")));
    }

    #[test]
    fn registry_markdown_streaming_updates_blocks_and_finishes() {
        let source = signal(String::from("# Title\n\nParagraph one"));
        let streaming = signal(true);
        let Some(mut app) = headless_app(view! {
            <div class="w-full max-w-xl bg-background p-6 text-foreground">
                <markdown::Markdown source={source} streaming={streaming} />
            </div>
        }) else {
            return;
        };
        app.advance_time(Duration::ZERO).expect("settle");
        let before = markdown_block_content_nodes(&app);
        assert_eq!(before.len(), 2, "heading and paragraph");
        let heading_wrapper = before[0].1;
        let heading_id = before[0].2;
        let paragraph_wrapper = before[1].1;
        let paragraph_content = before[1].2;
        source.update(|text| text.push_str(" plus more"));
        app.advance_time(Duration::ZERO).expect("append");
        let after = markdown_block_content_nodes(&app);
        assert_eq!(after[0].1, heading_wrapper, "heading wrapper stays mounted");
        assert_eq!(after[0].2, heading_id, "heading content keeps its node");
        assert_eq!(
            after[1].1, paragraph_wrapper,
            "paragraph wrapper keeps its block id node"
        );
        assert_eq!(after[1].0, before[1].0, "same block id");
        assert_ne!(
            after[1].2, paragraph_content,
            "changed block content updates"
        );
        assert!(
            text_contents(&app)
                .iter()
                .any(|text| text.contains("plus more"))
        );

        source.update(|text| text.push_str("\n\nThird block"));
        app.advance_time(Duration::ZERO).expect("new block");
        let third = markdown_block_content_nodes(&app);
        assert_eq!(third.len(), 3);
        assert_eq!(third[0].1, heading_wrapper);
        assert_eq!(third[0].2, heading_id);
        assert_eq!(third[1].1, paragraph_wrapper);
        assert_eq!(third[1].2, after[1].2, "unchanged paragraph keeps its node");
        assert_ne!(third[2].1, paragraph_wrapper);

        // Unfinished syntax is repaired while streaming; finish restores the
        // canonical full parse.
        streaming.set(true);
        source.set(String::from("**bold"));
        app.advance_time(Duration::ZERO).expect("unfinished syntax");
        let texts = text_contents(&app);
        assert!(texts.iter().any(|text| text == "bold"), "{texts:?}");
        assert!(
            texts.iter().all(|text| !text.contains('*')),
            "repair hides the open marker: {texts:?}"
        );
        streaming.set(false);
        app.advance_time(Duration::ZERO).expect("finish");
        let texts = text_contents(&app);
        assert!(
            texts.iter().any(|text| text.contains("**bold")),
            "finish turns repair off: {texts:?}"
        );

        // A non-prefix source resets the stream.
        source.set(String::from("# Reset"));
        app.advance_time(Duration::ZERO).expect("reset");
        let reset = markdown_block_nodes(&app);
        assert_eq!(reset.len(), 1);
        assert_ne!(reset[0].0, before[0].0);
        assert!(
            text_contents(&app)
                .iter()
                .any(|text| text.contains("Reset"))
        );
        let all_old_ids = [heading_id, paragraph_content, after[1].2];
        assert!(all_old_ids.iter().all(|id| app.tree().node(*id).is_none()));
    }

    #[test]
    fn registry_markdown_code_fence_streams_through_code_block() {
        let source = signal(String::from("```rust\nfn main() {\n"));
        let Some(mut app) = headless_app(view! {
            <div class="w-full max-w-xl bg-background p-6 text-foreground">
                <markdown::Markdown source={source} />
            </div>
        }) else {
            return;
        };
        app.advance_time(Duration::ZERO).expect("settle");
        let code_root = |app: &HeadlessApp| -> NodeId {
            app.tree()
                .nodes()
                .find(|node| {
                    node.classes().iter().any(|class| {
                        class
                            .source()
                            .contains("overflow-hidden rounded-lg border border-border bg-muted")
                    })
                })
                .expect("code block root")
                .id()
        };
        let root_before = code_root(&app);
        assert_eq!(
            markdown_content_node(&app, markdown_block_nodes(&app)[0].1),
            root_before
        );
        let wrapper_before = markdown_block_nodes(&app);
        assert_eq!(wrapper_before.len(), 1);
        app.query_one(&Query::by_text("Rust"))
            .expect("fence language");
        source.update(|text| text.push_str("    let value = 1;\n}\n```"));
        app.advance_time(Duration::ZERO).expect("append code");
        assert_eq!(code_root(&app), root_before, "CodeBlock node stays mounted");
        assert_eq!(
            markdown_block_nodes(&app)[0].1,
            wrapper_before[0].1,
            "block wrapper stays mounted"
        );
        assert_eq!(
            markdown_content_node(&app, markdown_block_nodes(&app)[0].1),
            root_before,
            "code block content keeps its node"
        );
        let joined: String = text_contents(&app).concat();
        assert!(joined.contains("let value = 1;"), "{joined:?}");
        assert!(has_class_source(&app, "text-code-keyword"));
    }

    #[test]
    fn registry_markdown_update_after_a_large_code_block_keeps_its_highlight() {
        let mut code = String::new();
        for index in 0..2000 {
            code.push_str(&format!("let value_{index} = {index};\n"));
        }
        assert!(code.len() > rui::code_view::LARGE_SOURCE_THRESHOLD);
        let source = signal(format!("```rust\n{code}```\n"));
        let Some(mut app) = headless_app(view! {
            <div class="w-full max-w-2xl bg-background p-6 text-foreground">
                <markdown::Markdown source={source} />
            </div>
        }) else {
            return;
        };
        wait_for_code_class(&mut app, "text-code-keyword", Duration::from_secs(10));
        let root = code_block_root(&app);
        assert_eq!(attr(&app, root, "data-state").as_deref(), Some("ready"));
        let before = code_line_ids(&app);
        assert_eq!(before.len(), 2000);

        // Appending a paragraph after the fence leaves the block source
        // unchanged: no new highlight starts, the block stays ready, and the
        // highlighted lines keep their nodes and styles.
        source.update(|text| text.push_str("\nAfter the block.\n"));
        app.advance_time(Duration::ZERO).expect("frame");
        app.query_one(&Query::by_text("After the block."))
            .expect("appended paragraph renders");
        assert_eq!(code_block_root(&app), root, "code block node stays mounted");
        assert_eq!(attr(&app, root, "data-state").as_deref(), Some("ready"));
        assert!(
            has_class_source(&app, "text-code-keyword"),
            "the block keeps its highlight styles"
        );
        assert_eq!(code_line_ids(&app), before, "line nodes are kept");
    }

    #[test]
    fn registry_markdown_deep_nesting_and_selection_stay_safe() {
        let deep = format!("{}deep text\n", "> ".repeat(2_000));
        let Some(mut app) = headless_app(view! {
            <div class="w-full max-w-xl bg-background p-6 text-foreground">
                <markdown::Markdown source={deep} />
            </div>
        }) else {
            return;
        };
        app.advance_time(Duration::ZERO).expect("deep frame");
        assert!(
            text_contents(&app)
                .iter()
                .any(|text| text.contains("deep text"))
        );

        let source = "# Title\n\nSome body **bold** text and a [link](https://example.test).";
        let Some(mut app) = headless_app(view! {
            <div class="w-full max-w-2xl bg-background p-6 text-foreground">
                <markdown::Markdown source={source} />
            </div>
        }) else {
            return;
        };
        app.advance_time(Duration::ZERO).expect("settle");
        let rich: Vec<Rect> = app
            .tree()
            .nodes()
            .filter(|node| matches!(node.kind(), rui::tree::NodeKind::RichText))
            .map(|node| node.bounds())
            .collect();
        assert!(rich.len() >= 2);
        let paragraph = rich[1];
        let start = Point::new(paragraph.left() + 0.5, paragraph.center().y);
        let end = Point::new(paragraph.right() - 0.5, paragraph.center().y);
        app.drag(start, end).expect("drag select paragraph");
        app.advance_time(Duration::ZERO).expect("selection frame");
        let selected = app.tree().selected_text().expect("selected text");
        assert!(selected.contains("Some body"), "{selected:?}");
        assert!(selected.contains("bold"), "{selected:?}");
        assert!(selected.contains("link"), "{selected:?}");
        assert!(!selected.contains("**"), "{selected:?}");
        assert!(!selected.contains("]("), "{selected:?}");
        let command = rui::events::Modifiers {
            meta: cfg!(target_os = "macos"),
            control: !cfg!(target_os = "macos"),
            ..Default::default()
        };
        app.key_with("c", command).expect("copy selection");
        assert_eq!(
            app.tree().clipboard().read().as_deref(),
            Some(selected.as_str())
        );
    }

    #[test]
    fn registry_markdown_streaming_reshapes_only_the_changed_block() {
        use rui::core::traits::{
            FontId, GlyphBitmap, GlyphRasterRequest, InlineSpanPadding, ParagraphStyle, TextEditor,
            TextError, TextLayout, TextSpan, TextSystem,
        };
        use rui::text_backend::ParleyTextSystem;
        use rui::{FrameServices, UiTree};
        use std::cell::Cell;
        use std::rc::Rc;
        use std::time::{Duration, Instant};

        struct CountingText {
            inner: ParleyTextSystem,
            layouts: Rc<Cell<usize>>,
            rich_layouts: Rc<Cell<usize>>,
        }

        impl CountingText {
            fn new() -> Self {
                Self {
                    inner: ParleyTextSystem::without_system_fonts(),
                    layouts: Rc::new(Cell::new(0)),
                    rich_layouts: Rc::new(Cell::new(0)),
                }
            }

            fn reset(&self) {
                self.layouts.set(0);
                self.rich_layouts.set(0);
            }

            fn total(&self) -> usize {
                self.layouts.get() + self.rich_layouts.get()
            }
        }

        impl TextSystem for CountingText {
            fn register_font(&mut self, name: &str, data: Vec<u8>) -> Result<FontId, TextError> {
                self.inner.register_font(name, data)
            }

            fn layout(
                &mut self,
                spans: &[TextSpan],
                paragraph: &ParagraphStyle,
                max_width: Option<f32>,
                scale: f32,
            ) -> Result<Rc<dyn TextLayout>, TextError> {
                self.layouts.set(self.layouts.get() + 1);
                self.inner.layout(spans, paragraph, max_width, scale)
            }

            fn layout_with_inline_padding(
                &mut self,
                spans: &[TextSpan],
                padding: &[InlineSpanPadding],
                paragraph: &ParagraphStyle,
                max_width: Option<f32>,
                scale: f32,
            ) -> Result<Rc<dyn TextLayout>, TextError> {
                self.rich_layouts.set(self.rich_layouts.get() + 1);
                self.inner
                    .layout_with_inline_padding(spans, padding, paragraph, max_width, scale)
            }

            fn rasterize_glyph(&mut self, request: &GlyphRasterRequest<'_>) -> Option<GlyphBitmap> {
                self.inner.rasterize_glyph(request)
            }

            fn create_editor(&mut self) -> Box<dyn TextEditor> {
                self.inner.create_editor()
            }
        }

        let source = signal(String::from("# Heading\n\nParagraph one"));
        let mut tree = UiTree::new();
        tree.mount_view(view! {
            <div class="w-[480px] bg-background text-foreground">
                <markdown::Markdown source={source} />
            </div>
        });
        let mut layout = rui::layout::TaffyLayoutEngine::new();
        let mut text = CountingText::new();
        let now = Instant::now();
        let render = |tree: &mut UiTree,
                      layout: &mut rui::layout::TaffyLayoutEngine,
                      text: &mut CountingText| {
            for step in 0..4 {
                rui::reactive::run_ready_tasks();
                let mut services = FrameServices::new(layout, text);
                tree.frame(
                    &mut services,
                    rui::Size::new(480.0, 320.0),
                    1.0,
                    now + Duration::from_millis(step * 16),
                );
            }
        };
        render(&mut tree, &mut layout, &mut text);
        let initial_layouts = text.total();
        assert!(
            initial_layouts >= 2,
            "expected heading and paragraph shapes: {initial_layouts}"
        );
        text.reset();
        source.update(|value| value.push_str(" plus more"));
        render(&mut tree, &mut layout, &mut text);
        let appended_layouts = text.total();
        assert!(
            appended_layouts >= 1 && appended_layouts < initial_layouts + 1,
            "only the changed block should be shaped: initial {initial_layouts}, appended {appended_layouts}"
        );
        assert_eq!(
            appended_layouts, 1,
            "one changed paragraph block is shaped once"
        );
        let paragraph = tree
            .nodes()
            .find(|node| {
                matches!(node.kind(), rui::tree::NodeKind::Text { content }
                    if content.get().contains("plus more"))
            })
            .expect("updated paragraph text");
        assert!(tree.node(paragraph.id()).is_some());
    }

    #[test]
    fn registry_markdown_soft_and_hard_breaks_render_differently() {
        let soft = "# Soft\n\nsoft\nbreak";
        let hard = "# Hard\n\nhard  \nbreak";
        let Some(soft_app) = headless_app(view! {
            <div class="w-72 bg-background p-4 text-foreground">
                <markdown::Markdown source={soft} />
            </div>
        }) else {
            return;
        };
        let Some(hard_app) = headless_app(view! {
            <div class="w-72 bg-background p-4 text-foreground">
                <markdown::Markdown source={hard} />
            </div>
        }) else {
            return;
        };
        let paragraph_height = |app: &HeadlessApp| {
            app.tree()
                .nodes()
                .filter(|node| matches!(node.kind(), rui::tree::NodeKind::RichText))
                .map(|node| node.bounds().size.height)
                .nth(1)
                .expect("paragraph rich text")
        };
        let soft_height = paragraph_height(&soft_app);
        let hard_height = paragraph_height(&hard_app);
        assert!(
            hard_height > soft_height * 1.5,
            "hard break adds a line: soft {soft_height}, hard {hard_height}"
        );
    }

    #[test]
    fn registry_markdown_nested_lists_indent_through_recursion() {
        let source = "- outer\n  - inner\n    - deep\n\n1. ordered\n   - nested ordered";
        let Some(mut app) = headless_app(view! {
            <div class="w-full max-w-xl bg-background p-6 text-foreground">
                <markdown::Markdown source={source} />
            </div>
        }) else {
            return;
        };
        app.advance_time(Duration::ZERO).expect("settle");
        let lists: Vec<NodeId> = app
            .access_map()
            .values()
            .filter(|node| node.role == AccessRole::List)
            .map(|node| node.id)
            .collect();
        assert_eq!(lists.len(), 5, "two outer lists and three nested lists");
        let nested: Vec<NodeId> = lists
            .iter()
            .copied()
            .filter(|id| {
                app.tree()
                    .node(*id)
                    .expect("list node")
                    .classes()
                    .iter()
                    .any(|class| class.source().contains("mt-1"))
            })
            .collect();
        assert_eq!(nested.len(), 3, "every nested list receives mt-1");
        assert_eq!(lists.len() - nested.len(), 2, "two outer lists");
        let outer = lists
            .iter()
            .copied()
            .find(|id| !nested.contains(id))
            .expect("outer list");
        let outer_left = app.tree().node(outer).expect("outer").bounds().left();
        for id in &nested {
            let left = app.tree().node(*id).expect("nested").bounds().left();
            assert!(
                left > outer_left,
                "nested list {id:?} at {left} must indent beyond outer {outer_left}"
            );
            // The marker column of the parent item is the whole indentation, so
            // a nested list starts where the text of its parent starts.
            let item = app.tree().node(*id).expect("nested").parent();
            let item = item.expect("item content");
            let text = app.tree().node(item).expect("item content").bounds().left();
            assert_eq!(left, text, "nested list {id:?} aligns with its parent text");
        }
    }

    #[test]
    fn registry_markdown_nested_supplied_images_follow_the_images_map() {
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 10\"><rect width=\"20\" height=\"10\" fill=\"#2255aa\"/></svg>";
        let images = signal(std::collections::HashMap::<String, String>::new());
        let links = Rc::new(RefCell::new(Vec::<String>::new()));
        let link_target = Rc::clone(&links);
        let source = "**bold ![Bold alt](a.svg) tail** and *![Em alt](b.svg)* and ~~![Strike alt](c.svg)~~ and [![Linked alt](d.svg)](https://example.test/nested)";
        let Some(mut app) = headless_app(view! {
            <div class="w-full max-w-2xl bg-background p-6 text-foreground">
                <markdown::Markdown
                    source={source}
                    images={images}
                    on_link={move |url: String| link_target.borrow_mut().push(url)}
                />
            </div>
        }) else {
            return;
        };
        app.advance_time(Duration::ZERO).expect("settle");
        let image_nodes = |app: &HeadlessApp| -> usize {
            app.tree()
                .nodes()
                .filter(|node| matches!(node.kind(), rui::tree::NodeKind::Image { .. }))
                .count()
        };
        assert_eq!(
            image_nodes(&app),
            0,
            "empty map keeps alt text placeholders"
        );
        let texts = text_contents(&app);
        assert!(texts.iter().any(|text| text.contains("Bold alt")));
        assert!(texts.iter().any(|text| text.contains("Linked alt")));

        let mut all = std::collections::HashMap::new();
        for target in ["a.svg", "b.svg", "c.svg", "d.svg"] {
            all.insert(String::from(target), String::from(svg));
        }
        images.set(all);
        app.advance_time(Duration::ZERO).expect("map update");
        assert_eq!(
            image_nodes(&app),
            4,
            "supplied images inside strong, emphasis, strikethrough and link render"
        );
        let texts = text_contents(&app);
        assert!(texts.iter().all(|text| !text.contains("Bold alt")));
        let link = app
            .query_one(&Query::by_role(AccessRole::Link))
            .expect("link wrapping the supplied image");
        app.click(Query::by_role(AccessRole::Link))
            .expect("click nested image link");
        assert_eq!(
            links.borrow().as_slice(),
            &[String::from("https://example.test/nested")]
        );
        assert_eq!(link.role, AccessRole::Link);

        let mut only_first = std::collections::HashMap::new();
        only_first.insert(String::from("a.svg"), String::from(svg));
        images.set(only_first);
        app.advance_time(Duration::ZERO).expect("narrow map update");
        assert_eq!(image_nodes(&app), 1);
        let texts = text_contents(&app);
        assert!(texts.iter().all(|text| !text.contains("Bold alt")));
        assert!(texts.iter().any(|text| text.contains("Em alt")));
        assert!(texts.iter().any(|text| text.contains("Linked alt")));

        images.set(std::collections::HashMap::new());
        app.advance_time(Duration::ZERO).expect("clear map");
        assert_eq!(image_nodes(&app), 0);
        assert!(
            text_contents(&app)
                .iter()
                .any(|text| text.contains("Bold alt"))
        );
    }

    #[test]
    fn registry_markdown_stale_task_node_is_a_safe_noop() {
        let toggles = Rc::new(RefCell::new(Vec::<(usize, bool)>::new()));
        let target = Rc::clone(&toggles);
        let source = signal(String::from("- [ ] First\n- [x] Second"));
        let Some(mut app) = headless_app(view! {
            <div class="w-full max-w-xl bg-background p-6 text-foreground">
                <markdown::Markdown
                    source={source}
                    on_task_toggle={move |(index, checked): (usize, bool)| {
                        target.borrow_mut().push((index, checked));
                    }}
                />
            </div>
        }) else {
            return;
        };
        app.advance_time(Duration::ZERO).expect("settle");
        let first = app
            .query_one(&Query::by_role(AccessRole::Checkbox).name("First"))
            .expect("first checkbox");
        let center = first.bounds.center();
        // Update the source so the task disappears from the model and its
        // marker mapping, but the frame that removes the old node has not run.
        source.set(String::from("plain paragraph"));
        rui::reactive::flush_effects();
        let now = app.now();
        let move_event = pointer_with_button(PointerPhase::Move, center, false);
        let down_event = pointer_with_button(PointerPhase::Down, center, true);
        let up_event = pointer_with_button(PointerPhase::Up, center, false);
        app.tree_mut().handle_event_at(move_event, now);
        app.tree_mut().handle_event_at(down_event, now);
        app.tree_mut().handle_event_at(up_event, now);
        assert!(
            toggles.borrow().is_empty(),
            "a stale task checkbox must not report task 0: {:?}",
            toggles.borrow()
        );
        app.advance_time(Duration::ZERO).expect("remove old task");
        assert!(
            app.query(&Query::by_role(AccessRole::Checkbox))
                .expect("query")
                .is_empty()
        );

        source.set(String::from("- [ ] Replacement"));
        app.advance_time(Duration::ZERO).expect("new task");
        app.click(Query::by_role(AccessRole::Checkbox).name("Replacement"))
            .expect("toggle replacement");
        assert_eq!(toggles.borrow().as_slice(), &[(0, true)]);
    }
}
