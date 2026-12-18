use rui::prelude::*;
use rui::view::Show;

pub fn panel(open: Signal<bool>) -> impl View {
    div()
        .class(tw!("flex flex-col gap-2"))
        .child(view! {
            <div class="flex items-center gap-2 p-2">
                <span class="text-sm">"Old"</span>
                {extra()}
            </div>
        })
        .child(Show::new(
            open,
            || view! { <p class="text-sm">"Branch"</p> },
            || text(""),
        ))
}
