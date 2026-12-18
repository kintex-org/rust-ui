use rui::prelude::*;

#[story]
pub fn transition_dark() -> impl View {
    view! {
        <div class="flex h-full w-full items-center justify-center bg-zinc-100 transition-colors duration-200 dark:bg-zinc-950">
            <div class="h-10 w-10 bg-red-500 transition-colors duration-200 dark:bg-blue-500"></div>
        </div>
    }
}

#[story]
pub fn fade_in() -> impl View {
    view! {
        <div class="flex h-full w-full items-center justify-center bg-white">
            <div class="animate-fade-in h-10 w-10 bg-zinc-900"></div>
        </div>
    }
}

#[story]
pub fn spin() -> impl View {
    view! {
        <div class="flex h-full w-full items-center justify-center bg-white">
            <div class="animate-spin h-10 w-10 bg-zinc-900"></div>
        </div>
    }
}

#[story]
pub fn plain() -> impl View {
    view! {
        <div class="flex h-full w-full items-start justify-start">
            <div class="p-2 text-zinc-900">"Plain"</div>
        </div>
    }
}
