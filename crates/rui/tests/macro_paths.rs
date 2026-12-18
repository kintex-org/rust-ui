//! Integration checks for the `::rui::__rt::` macro path surface and the M0
//! attribute macros.

#[test]
fn runtime_surface_is_reachable_through_extern_path() {
    let _element = ::rui::__rt::view::div();
    let _value = ::rui::__rt::signal(1_u32);
    let _class = ::rui::__rt::style::Class::EMPTY;
    let _prop = ::rui::__rt::style::Prop::Display(::rui::__rt::style::Display::Flex);
    let _handle = ::rui::__rt::TreeHandle::default();
    let _flags = ::rui::__rt::DirtyFlags::LAYOUT;
    let _view = ::rui::__rt::view::component(
        "Greeting",
        ::rui::__rt::SourceLocation::new("demo.rs", 1, 1),
        ::rui::__rt::div,
    );
    let _list = ::rui::__rt::view::For::new(
        vec![1_u32],
        |item| *item,
        |item| ::rui::__rt::text(format!("{item}")),
    );
    let _show = ::rui::__rt::view::Show::new(true, ::rui::__rt::div, || ::rui::__rt::text("no"));
    let _signal = ::rui::__rt::signal(1_u32);
}

#[rui::component]
fn greeting() -> impl rui::View {
    rui::div().child(rui::text("Hello"))
}

fn greeting_component() -> impl rui::View {
    greeting(GreetingProps::builder().build())
}

#[rui::story]
fn greeting_story() -> impl rui::View {
    rui::div().child(rui::text("Story"))
}

#[test]
fn component_attribute_builds_props_and_mounts() {
    let mut tree = rui::UiTree::new();
    let root = tree.mount_view(greeting_component());
    assert!(tree.node(root).is_some());
}

#[test]
fn story_attribute_passes_through() {
    let mut tree = rui::UiTree::new();
    let root = tree.mount_view(greeting_story());
    assert!(tree.node(root).is_some());
}
