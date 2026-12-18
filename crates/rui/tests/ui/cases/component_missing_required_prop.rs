use rui::{View, component, view};

#[component]
pub fn Card(label: String) -> impl View {
    view! { <div>{label}</div> }
}

pub fn from_view() {
    let _ = view! { <Card /> };
}

pub fn from_builder() {
    let _ = CardProps::builder().build();
}
//~ RUI3005: missing required prop `label` for component `Card`
//~ required prop `label` was not set
//~ call `.label(..)` on `CardProps` before `.build()`
