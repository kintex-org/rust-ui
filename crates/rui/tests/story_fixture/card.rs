use rui::prelude::*;

#[story]
pub fn card() -> impl View {
    view! {
        <div class="flex h-full w-full items-center justify-center bg-blue-100">
            <div class="rounded-lg border border-blue-500 bg-white px-6 py-4 text-blue-900">"Card"</div>
        </div>
    }
}
