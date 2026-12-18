use rui::{Class, View, component, signal, view};

#[component]
pub fn Boxed(class: Class) -> impl View {
    view! { <div class={class} /> }
}

pub fn from_view() {
    let active = signal(true);
    let _ = view! { <Boxed class="p-2" class:bg-red-500=active /> };
}
//~ RUI3005
//~ requires a plain `bool` because `class` is `Class`
//~ Prop<Class>
