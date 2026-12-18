use rui::prelude::*;
use rui::view::Show;

pub fn panel(open: Signal<bool>) -> impl View {
    div()
        .class(tw!("flex flex-col gap-4"))
        .child(view! {
            <div class="grid gap-6 p-6">
                <span class="text-lg">"New"</span>
            </div>
        })
        .child(Show::new(
            open,
            || view! { <p class="text-base">"Branch"</p> },
            || text(""),
        ))
}
