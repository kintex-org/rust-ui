//! Hello World gate app: a card with text, a button, a counter, hover styling,
//! and dark mode.
//!
//! The root view is shared by the native binary and the headless tests so the
//! snapshot and interaction tests exercise exactly the same UI the window shows.

use rui::events::{InputEvent, KeyState};
use rui::prelude::*;

/// The spark icon in the card header; the stroke follows the text color.
const SPARK_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8z\"/><path d=\"M19 16v4M17 18h4\"/></svg>";

/// Builds the hello card view with its own counter signal.
///
/// Clicking the button or pressing Enter or Space while it is focused
/// increments the counter. The card uses hover and dark-mode variants from the
/// built-in theme.
///
/// # Example
///
/// ```rust
/// use hello::hello_view;
/// use rui::prelude::*;
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(hello_view());
/// assert!(tree.node(root).is_some());
/// ```
pub fn hello_view() -> impl View {
    let count = signal(0_i32);
    let count_text = memo(move || format!("Count: {}", count.get()));
    let on_click = move |_cx: &mut EventCtx<'_>| {
        count.update(|value| *value += 1);
    };
    let on_key = move |cx: &mut EventCtx<'_>| {
        let activate = match cx.input() {
            InputEvent::Key(key) if key.state == KeyState::Pressed => matches!(
                &key.key,
                Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Space)
            ),
            _ => false,
        };
        if activate {
            count.update(|value| *value += 1);
            cx.prevent_default();
        }
    };
    view! {
        <div class="flex min-h-screen items-center justify-center bg-linear-to-br from-indigo-50 via-zinc-50 to-violet-100 p-8 dark:from-zinc-950 dark:via-zinc-950 dark:to-indigo-950" test_id="hello-root">
            <div class="flex w-[420px] flex-col gap-5 rounded-2xl border border-zinc-200 bg-white p-8 shadow-xl dark:border-zinc-800 dark:bg-zinc-900" test_id="card">
                <div class="flex h-12 w-12 items-center justify-center rounded-xl bg-linear-to-br from-indigo-500 to-violet-600 text-white shadow-md">
                    <svg src={SPARK_SVG} class="h-6 w-6" />
                </div>
                <div class="flex flex-col gap-1.5">
                    <h1 class="text-2xl font-semibold tracking-tight text-zinc-900 dark:text-zinc-50">"Hello, rust-ui"</h1>
                    <p class="text-sm leading-6 text-zinc-600 dark:text-zinc-400">"A native card with a counter, hover, and dark mode."</p>
                </div>
                <div class="flex items-center rounded-xl bg-zinc-50 px-4 py-3 dark:bg-zinc-800/60">
                    <span class="text-lg font-medium text-zinc-900 dark:text-zinc-50" test_id="counter">{count_text}</span>
                </div>
                <button
                    class="flex items-center justify-center rounded-xl bg-indigo-600 px-4 py-2.5 text-sm font-medium text-white shadow-sm transition-colors hover:bg-indigo-500 active:bg-indigo-700 dark:bg-indigo-500 dark:hover:bg-indigo-400"
                    role="button"
                    label="Increment"
                    test_id="increment"
                    on:click=on_click
                    on:key-down=on_key
                >
                    "Increment"
                </button>
            </div>
        </div>
    }
}
