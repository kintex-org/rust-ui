//! Small pieces several views share.

use rui::events::{InputEvent, MouseButton};
use rui::icons::Icon;
use rui::prelude::*;

use super::items::kbd::{Kbd, KbdProps};
use crate::state::commands::Action;

/// Whether a press came from something else than the primary button, which
/// elements receive too.
pub(super) fn secondary_press(cx: &EventCtx<'_>) -> bool {
    matches!(
        cx.input(),
        InputEvent::Pointer(pointer)
            if pointer.button.is_some_and(|button| button != MouseButton::Left)
    )
}

/// An icon drawn in the current text color.
pub(super) fn glyph(icon: Icon, class: Class) -> impl View {
    view! { <svg src={icon.svg()} class={class} aria-hidden="true" /> }
}

/// A square button that only shows an icon; `label` names it.
pub(super) fn icon_button(
    label: &'static str,
    icon: Icon,
    test_id: &'static str,
    on_press: impl Fn() + 'static,
) -> impl View {
    view! {
        <button
            class="inline-flex size-7 shrink-0 items-center justify-center rounded-md text-muted-foreground outline-none hover:bg-accent hover:text-accent-foreground focus-visible:ring-2 focus-visible:ring-ring"
            label={label}
            test_id={test_id}
            on:press={move |cx: &mut EventCtx<'_>| {
                if !secondary_press(cx) {
                    on_press();
                }
            }}
        >
            {glyph(icon, tw!("size-4"))}
        </button>
    }
}

/// The keys of an action, when it has some.
pub(super) fn keys(action: Action) -> AnyView {
    match action.shortcut() {
        Some(shortcut) => AnyView::new(view! { <Kbd shortcut={Some(shortcut)} /> }),
        None => AnyView::new(()),
    }
}

/// The class chosen by a condition that may change.
pub(super) fn when(
    condition: impl Fn() -> bool + 'static,
    yes: Class,
    no: Class,
) -> impl Fn() -> Class + 'static {
    move || if condition() { yes.clone() } else { no.clone() }
}
