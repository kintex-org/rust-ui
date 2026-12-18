use rui::prelude::*;

#[story]
pub fn outline() -> impl View {
    view! {
        <div class="flex h-full w-full items-center justify-center bg-zinc-100">
            <div class="rounded-lg bg-zinc-900 px-4 py-2 text-zinc-50">"Outline"</div>
        </div>
    }
}

#[story(name = "filled")]
pub fn filled() -> impl View {
    view! {
        <div class="flex h-full w-full items-center justify-center bg-zinc-800">
            <div class="rounded-lg bg-zinc-50 px-4 py-2 text-zinc-900">"Filled"</div>
        </div>
    }
}
