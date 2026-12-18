use rui::{View, component, view};

#[component]
pub fn Card(label: String) -> impl View {
    view! { <div>{label}</div> }
}

pub fn card() {
    let _ = view! {
        <Card label="Title" bogus=true />
    };
}
//~ no method named `bogus` found
