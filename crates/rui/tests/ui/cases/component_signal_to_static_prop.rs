use rui::{View, component, signal, view};

#[component]
pub fn Counter(count: u32) -> impl View {
    view! { <div>{count.to_string()}</div> }
}

pub fn from_view() {
    let count = signal(1_u32);
    let _ = view! { <Counter count=count /> };
}
//~ RUI3005
//~ only accepts a static `u32` value
//~ reactive values require `Prop<u32>`
