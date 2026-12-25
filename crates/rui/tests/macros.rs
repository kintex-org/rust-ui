//! Runtime and expansion integration tests for the procedural macros against rui-core.

use std::cell::Cell;
use std::rc::Rc;

use rui::__rt::reactive::Store as StoreTrait;
use rui::events::Event;
use rui::tree::{NodeKind, UiTree};
use rui::view::{NodeRef, SourceLocation, text};
use rui::{
    Class, Condition, Display, Rgba, StyleDecl, StyleProp, ThemeColor, View, component, div,
    signal, story, tw, variants, view,
};

fn text_contents(tree: &UiTree) -> Vec<String> {
    tree.nodes()
        .filter_map(|node| match node.kind() {
            NodeKind::Text { content } => Some(content.get()),
            _ => None,
        })
        .collect()
}

fn find_by_role(tree: &UiTree, role: rui::AccessRole) -> Option<rui::NodeId> {
    tree.nodes()
        .find(|node| node.role() == Some(role))
        .map(|node| node.id())
}

#[test]
fn tw_expression_has_static_class_and_resolves() {
    const FLEX: Class = tw!("flex");
    assert_eq!(FLEX.source(), "flex");
    let class: Class = tw!("flex p-4 rounded-md");
    assert_eq!(class.source(), "flex p-4 rounded-md");
    let style = rui::style::resolve(&[&class], &Default::default(), &Default::default());
    assert_eq!(style.display, Display::Flex);
    assert_eq!(style.padding_left, rui::Length::Px(16.0));
}

#[test]
fn dynamic_role_attribute_replaces_the_tag_role() {
    let role = signal(String::from("link"));
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <button role={role}>"B"</button>
    });
    let node = tree.node(root).expect("button is mounted");
    assert_eq!(
        node.role(),
        None,
        "the tag role must not be emitted as the explicit role"
    );
    assert_eq!(
        node.attributes(),
        vec![(
            std::borrow::Cow::Borrowed("role"),
            std::borrow::Cow::Borrowed("link")
        )],
        "the dynamic value lives in the role attribute"
    );
    role.set(String::from("dialog"));
    assert_eq!(
        tree.node(root).unwrap().attributes(),
        vec![(
            std::borrow::Cow::Borrowed("role"),
            std::borrow::Cow::Borrowed("dialog")
        )],
        "the role attribute stays reactive"
    );
}

#[test]
fn literal_role_attribute_wins_over_the_tag_role() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <button role="link">"B"</button>
    });
    assert_eq!(
        tree.node(root).unwrap().role(),
        Some(rui::AccessRole::Link),
        "a known role literal becomes the explicit role"
    );
    let plain = tree.mount_view(view! {
        <button>"B"</button>
    });
    assert_eq!(
        tree.node(plain).unwrap().role(),
        Some(rui::AccessRole::Button),
        "without a role attribute the tag role stays explicit"
    );
}

#[test]
fn tw_covers_new_prop_variants_in_const_context() {
    const CLASSES: &[(&str, Class)] = &[
        ("tracking-wide", tw!("tracking-wide")),
        ("leading-[1.5rem]", tw!("leading-[1.5rem]")),
        ("text-sm", tw!("text-sm")),
        ("text-2xl", tw!("text-2xl")),
        ("text-5xl", tw!("text-5xl")),
        ("aspect-auto", tw!("aspect-auto")),
        ("line-clamp-none", tw!("line-clamp-none")),
        ("bg-none", tw!("bg-none")),
        ("animate-none", tw!("animate-none")),
        ("col-auto", tw!("col-auto")),
        ("row-auto", tw!("row-auto")),
        ("col-start-auto", tw!("col-start-auto")),
        ("col-end-auto", tw!("col-end-auto")),
        ("row-start-auto", tw!("row-start-auto")),
        ("row-end-auto", tw!("row-end-auto")),
        ("border-[0.125rem]", tw!("border-[0.125rem]")),
        ("border-t-[0.125rem]", tw!("border-t-[0.125rem]")),
        ("border-r-[0.125rem]", tw!("border-r-[0.125rem]")),
        ("border-b-[0.125rem]", tw!("border-b-[0.125rem]")),
        ("border-l-[0.125rem]", tw!("border-l-[0.125rem]")),
        ("outline-[0.125rem]", tw!("outline-[0.125rem]")),
        (
            "outline-offset-[0.125rem]",
            tw!("outline-offset-[0.125rem]"),
        ),
        ("ring-[0.125rem]", tw!("ring-[0.125rem]")),
        ("ring-offset-[0.125rem]", tw!("ring-offset-[0.125rem]")),
        ("blur-[1rem]", tw!("blur-[1rem]")),
        ("backdrop-blur-[1rem]", tw!("backdrop-blur-[1rem]")),
    ];
    let theme = rui::Theme::default();
    for (source, class) in CLASSES {
        let runtime = rui::parse_class(source, &theme).expect("runtime class parses");
        assert_eq!(class.decls(), runtime.decls(), "declarations for {source}");
    }
    let prop_of = |source: &str| {
        CLASSES
            .iter()
            .find(|(candidate, _)| *candidate == source)
            .map(|(_, class)| class.decls())
            .unwrap_or_else(|| panic!("missing class {source}"))
    };
    assert!(matches!(
        prop_of("tracking-wide")[0].prop,
        StyleProp::LetterSpacingEm(_)
    ));
    assert!(matches!(
        prop_of("leading-[1.5rem]")[0].prop,
        StyleProp::ExplicitLineHeight(rui::LineHeight::Rem(_))
    ));
    for (source, expected) in [
        ("aspect-auto", StyleProp::ClearAspectRatio),
        ("line-clamp-none", StyleProp::ClearLineClamp),
        ("bg-none", StyleProp::ClearGradient),
        ("animate-none", StyleProp::ClearAnimation),
        ("col-start-auto", StyleProp::ClearGridColumnStart),
        ("col-end-auto", StyleProp::ClearGridColumnEnd),
        ("row-start-auto", StyleProp::ClearGridRowStart),
        ("row-end-auto", StyleProp::ClearGridRowEnd),
    ] {
        assert_eq!(prop_of(source)[0].prop, expected, "{source}");
    }
    let col_auto: Vec<_> = prop_of("col-auto").iter().map(|decl| decl.prop).collect();
    assert!(col_auto.contains(&StyleProp::ClearGridColumnStart));
    assert!(col_auto.contains(&StyleProp::ClearGridColumnEnd));
    let row_auto: Vec<_> = prop_of("row-auto").iter().map(|decl| decl.prop).collect();
    assert!(row_auto.contains(&StyleProp::ClearGridRowStart));
    assert!(row_auto.contains(&StyleProp::ClearGridRowEnd));
    let rem = rui::Length::Rem(0.125);
    assert_eq!(
        prop_of("border-[0.125rem]")
            .iter()
            .filter(|decl| matches!(
                decl.prop,
                StyleProp::BorderTopWidth(rui::Length::Rem(_))
                    | StyleProp::BorderRightWidth(rui::Length::Rem(_))
                    | StyleProp::BorderBottomWidth(rui::Length::Rem(_))
                    | StyleProp::BorderLeftWidth(rui::Length::Rem(_))
            ))
            .count(),
        4
    );
    for (source, expected) in [
        ("border-t-[0.125rem]", StyleProp::BorderTopWidth(rem)),
        ("border-r-[0.125rem]", StyleProp::BorderRightWidth(rem)),
        ("border-b-[0.125rem]", StyleProp::BorderBottomWidth(rem)),
        ("border-l-[0.125rem]", StyleProp::BorderLeftWidth(rem)),
        ("outline-[0.125rem]", StyleProp::OutlineWidth(rem)),
        ("outline-offset-[0.125rem]", StyleProp::OutlineOffset(rem)),
        ("ring-[0.125rem]", StyleProp::RingWidth(rem)),
        ("ring-offset-[0.125rem]", StyleProp::RingOffset(rem)),
    ] {
        assert_eq!(prop_of(source)[0].prop, expected, "{source}");
    }
    assert_eq!(
        prop_of("blur-[1rem]")[0].prop,
        StyleProp::Blur(rui::Length::Rem(1.0))
    );
    assert_eq!(
        prop_of("backdrop-blur-[1rem]")[0].prop,
        StyleProp::BackdropBlur(rui::Length::Rem(1.0))
    );
}

#[test]
fn tw_expands_spring_easing_classes() {
    // The macro expansion must match the runtime parser for spring classes.
    for (source, class) in [
        ("ease-spring", tw!("ease-spring")),
        ("ease-[spring(300,30,1)]", tw!("ease-[spring(300,30,1)]")),
    ] {
        let runtime = rui::parse_class(source, &rui::Theme::default()).expect("runtime parses");
        assert_eq!(class.decls(), runtime.decls(), "declarations for {source}");
    }
    let style = rui::style::resolve(
        &[&tw!("ease-[spring(300,30,1)] transition-opacity")],
        &Default::default(),
        &Default::default(),
    );
    assert_eq!(
        style.transition.easing,
        rui::Easing::Spring(rui::Spring::new(300.0, 30.0, 1.0))
    );
}

#[test]
fn tw_expands_transition_layout_classes() {
    for (source, class) in [
        ("transition-layout", tw!("transition-layout")),
        (
            "transition-[layout,opacity]",
            tw!("transition-[layout,opacity]"),
        ),
    ] {
        let runtime = rui::parse_class(source, &rui::Theme::default()).expect("runtime parses");
        assert_eq!(class.decls(), runtime.decls(), "declarations for {source}");
    }
    let style = rui::style::resolve(
        &[&tw!("transition-layout duration-100")],
        &Default::default(),
        &Default::default(),
    );
    assert!(
        style
            .transition
            .properties
            .contains(rui::TransitionProperties::LAYOUT)
    );
}

#[test]
fn view_builds_intrinsics_attributes_classes_and_location() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <div class="flex p-4" data-state="open" disabled>
            <span class="text-sm">"Hello"</span>
            <button class="px-2">"Go"</button>
        </div>
    });
    let node = tree.node(root).expect("root");
    assert_eq!(node.classes().len(), 1);
    assert_eq!(node.classes()[0].source(), "flex p-4");
    let attrs = node.attributes();
    assert!(
        attrs
            .iter()
            .any(|(name, value)| name == "data-state" && value == "open")
    );
    assert!(
        attrs
            .iter()
            .any(|(name, value)| name == "disabled" && value == "true")
    );
    let location = node.source_location().expect("source location");
    assert!(location.file.ends_with("macros.rs"));
    assert!(location.line > 0);
    assert_eq!(text_contents(&tree), vec!["Hello", "Go"]);
    assert!(find_by_role(&tree, rui::AccessRole::Button).is_some());
}

#[test]
fn view_class_condition_and_reactive_attributes() {
    let active = signal(false);
    let title = signal(String::from("First"));
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <div class:bg-red-500=active title={title} />
    });
    let node = tree.node(root).expect("root");
    assert!(node.classes().is_empty());
    assert!(
        node.attributes()
            .iter()
            .any(|(name, value)| name == "title" && value == "First")
    );

    active.set(true);
    title.set(String::from("Second"));
    let node = tree.node(root).expect("root");
    let classes = node.classes();
    assert_eq!(classes.len(), 1);
    assert_eq!(classes[0].source(), "bg-red-500");
    assert!(
        node.attributes()
            .iter()
            .any(|(name, value)| name == "title" && value == "Second")
    );
}

#[test]
fn view_supports_dynamic_class_expression_and_closure_children() {
    const FLEX: Class = Class::from_static(
        "flex",
        &[StyleDecl::new(
            Condition::Always,
            StyleProp::Display(Display::Flex),
        )],
    );
    let class = signal(FLEX);
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <div class={class}>
            {move || div().child("dynamic")}
        </div>
    });
    assert_eq!(tree.node(root).unwrap().classes()[0].source(), "flex");
    assert_eq!(text_contents(&tree), vec!["dynamic"]);
}

#[test]
fn view_element_specific_builders_and_html_mapping() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <>
            <text class="text-sm">"Glyphs"</text>
            <img src="logo.png" alt="Logo" class="rounded" />
            <svg class="size-4">"<svg viewBox=\"0 0 1 1\"></svg>"</svg>
            <h1 role="dialog" label="Title">"Heading"</h1>
        </>
    });
    let children: Vec<rui::NodeId> = tree.node(root).unwrap().children().to_vec();
    assert_eq!(children.len(), 4);
    assert!(matches!(
        tree.node(children[0]).unwrap().kind(),
        NodeKind::Text { .. }
    ));
    assert!(matches!(
        tree.node(children[1]).unwrap().kind(),
        NodeKind::Image { .. }
    ));
    assert!(matches!(
        tree.node(children[2]).unwrap().kind(),
        NodeKind::Svg { .. }
    ));
    assert_eq!(
        tree.node(children[3]).unwrap().role(),
        Some(rui::AccessRole::Dialog)
    );
    assert_eq!(
        tree.node(children[3]).unwrap().label().as_deref(),
        Some("Title")
    );
}

#[test]
fn view_for_show_and_fragments() {
    let items = signal(vec![1_u32, 2_u32, 3_u32]);
    let show = signal(false);
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <>
            <For each=items key=|item| *item>
                <div class="flex">{format!("#{item}")}</div>
            </For>
            <Show when=show fallback={text("closed")}>
                <div>"open"</div>
            </Show>
            <For each=items key=|item| *item>
                {|item| text(format!("<{item}>"))}
            </For>
        </>
    });
    assert_eq!(
        text_contents(&tree),
        vec!["#1", "#2", "#3", "closed", "<1>", "<2>", "<3>"]
    );
    let children: Vec<_> = tree.node(root).unwrap().children().to_vec();
    assert_eq!(children.len(), 3);
    assert!(tree.node(children[0]).unwrap().is_fragment());

    let mut open_tree = UiTree::new();
    open_tree.mount_view(view! {
        <Show when=true fallback={text("closed")}><div>"open"</div></Show>
    });
    assert_eq!(text_contents(&open_tree), vec!["open"]);
}

#[test]
fn view_img_requires_alt_and_supports_node_ref() {
    let node_ref = NodeRef::new();
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <img src="a.png" alt="A" node_ref=node_ref.clone() class="size-4" />
    });
    assert!(matches!(
        tree.node(root).unwrap().kind(),
        NodeKind::Image { .. }
    ));
    assert_eq!(node_ref.id(), Some(root));
    assert!(tree.node(root).unwrap().source_location().is_some());
}

#[test]
fn view_as_child_patches_the_child_element() {
    let node_ref = NodeRef::new();
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <div as_child class="p-2" data-state="open" node_ref=node_ref.clone()>
            <button>"Child"</button>
        </div>
    });
    assert_eq!(node_ref.id(), Some(root));
    let node = tree.node(root).unwrap();
    assert_eq!(node.role(), Some(rui::AccessRole::Button));
    assert_eq!(node.classes()[0].source(), "p-2");
    assert!(
        node.attributes()
            .iter()
            .any(|(name, value)| name == "data-state" && value == "open")
    );
    assert_eq!(text_contents(&tree), vec!["Child"]);
}

#[component]
fn Card(
    label: String,
    class: Class,
    #[prop(optional)] active: bool,
    #[prop(default = String::from("v1"))] version: String,
    children: rui::Children,
) -> impl View {
    let _ = version;
    view! {
        <div class={class} class:bg-red-500=active>
            <span>{label}</span>
            {children}
        </div>
    }
}

#[component]
fn Clicker(on_press: Callback) -> impl View {
    on_press.invoke();
    view! { <div class="flex" /> }
}

#[component]
fn Plain() -> impl View {
    div().child("plain")
}

#[test]
fn component_builder_accepts_props_defaults_callbacks_and_children() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <Card label="Title" class="p-2" active>
            {text("Body")}
        </Card>
    });
    assert!(tree.node(root).is_some());
    assert_eq!(text_contents(&tree), vec!["Title", "Body"]);
    let card_div = tree
        .nodes()
        .find(|node| node.classes().iter().any(|class| class.source() == "p-2"))
        .expect("card div");
    assert!(
        card_div
            .classes()
            .iter()
            .any(|class| class.source() == "bg-red-500")
    );

    let props = CardProps::builder().label("Direct").build();
    assert_eq!(props.label, "Direct");
    let direct = CardProps::builder().label("Direct").active(true).build();
    assert!(direct.active);
    assert_eq!(direct.version, "v1");
    assert!(direct.children.is_empty());

    let mut tree = UiTree::new();
    tree.mount_view(Plain(PlainProps::builder().build()));
    assert_eq!(text_contents(&tree), vec!["plain"]);
}

#[test]
fn component_callback_prop_maps_on_event_and_runs_on_mount() {
    let called = Rc::new(Cell::new(false));
    let flag = called.clone();
    let view = view! {
        <Clicker on:press=move || flag.set(true) />
    };
    assert!(!called.get(), "component body must be deferred until mount");
    let mut tree = UiTree::new();
    tree.mount_view(view);
    assert!(called.get());
}

#[test]
fn component_supports_prop_signal_binding() {
    #[component]
    fn Labeled(label: rui::Prop<String>) -> impl View {
        view! { <span>{label.get()}</span> }
    }
    let label = signal(String::from("one"));
    let mut tree = UiTree::new();
    tree.mount_view(view! { <Labeled label=label /> });
    assert_eq!(text_contents(&tree), vec!["one"]);
    label.set(String::from("two"));
    // Mounting again evaluates the updated prop.
    let mut tree = UiTree::new();
    tree.mount_view(view! { <Labeled label=label /> });
    assert_eq!(text_contents(&tree), vec!["two"]);
}

variants! {
    ButtonStyle {
        base: "inline-flex items-center rounded-md text-sm font-medium",
        variant: {
            default: "bg-primary text-primary-foreground",
            outline: "border border-input",
            ghost: "hover:bg-accent",
        },
        size: { sm: "h-8 px-3", md: "h-9 px-4", lg: "h-10 px-6" },
    }
}

variants! {
    Badge {
        base: "inline-flex",
        r#type: {
            small: "p-2",
            large: "p-4",
        },
    }
}

#[test]
fn variants_raw_identifier_axis_keeps_its_field_name() {
    let class = Badge::new(Type::Large);
    assert!(class.source().contains("inline-flex"));
    assert!(class.source().contains("p-4"));
    let styled = Badge::default().class();
    assert!(
        styled.source().contains("p-2"),
        "the first entry is the default"
    );
    let badge = Badge {
        r#type: Type::Small,
    };
    assert!(badge.class().source().contains("p-2"));
}

#[test]
fn variants_generate_default_enums_class_and_merge() {
    assert_eq!(Variant::default(), Variant::Default);
    assert_eq!(Size::default(), Size::Sm);
    let class = ButtonStyle::new(Variant::Outline, Size::Md);
    assert!(class.source().contains("inline-flex"));
    assert!(class.source().contains("border"));
    assert!(class.source().contains("h-9"));

    let style = rui::style::resolve(&[&class], &Default::default(), &Default::default());
    assert_eq!(style.display, Display::InlineFlex);

    let merged = ButtonStyle::new(Variant::Default, Size::Sm).merge(tw!("block"));
    let style = rui::style::resolve(&[&merged], &Default::default(), &Default::default());
    assert_eq!(style.display, Display::Block);

    let styled = ButtonStyle::default().class();
    assert!(styled.source().contains("bg-primary"));
}

#[derive(rui::Store)]
struct Counter {
    count: i32,
    label: String,
}

#[derive(rui::Store)]
struct Wrapper<T> {
    value: T,
    label: String,
}

#[allow(dead_code)]
struct OpaquePayload(u8);

#[derive(rui::Store)]
struct OpaqueGeneric<T> {
    #[store(opaque)]
    payload: T,
}

mod store_visibility {
    use rui::__rt::reactive::Store as _;

    #[derive(rui::Store)]
    pub struct VisibleState {
        pub shown: u32,
        pub(crate) shared: String,
        hidden: u8,
    }

    #[derive(rui::Store)]
    pub(crate) struct CrateState {
        value: u32,
    }

    pub fn exercise() -> usize {
        let store = VisibleStateStore::new(1, String::from("s"), 2);
        assert_eq!(store.shown().get(), 1);
        assert_eq!(store.shared().get(), "s");
        assert_eq!(store.hidden().get(), 2);
        store.shown.set(9);
        let crate_store = CrateStateStore::new(4);
        store.signals().len() + crate_store.signals().len()
    }
}

#[derive(rui::Store)]
struct WithOpaque {
    #[store(opaque)]
    secret: Opaque,
    value: u8,
}

struct Opaque;

#[derive(rui::Store)]
struct Nested {
    #[store(nested)]
    counter: Counter,
    name: String,
}

#[test]
fn derive_store_creates_named_signals_accessors_and_from() {
    let store = CounterStore::new(1, String::from("clicks"));
    assert_eq!(store.count().get(), 1);
    store.count.set(4);
    assert_eq!(store.signals().len(), 2);
    let signals = store.signals();
    assert_eq!(signals[0].name.as_deref(), Some("Counter.count"));
    assert_eq!(signals[0].debug_value.as_deref(), Some("4"));
    assert_eq!(signals[1].debug_value.as_deref(), Some("\"clicks\""));

    let from_state = CounterStore::from(Counter {
        count: 9,
        label: String::from("x"),
    });
    assert_eq!(from_state.count.get(), 9);

    let opaque = WithOpaqueStore::new(Opaque, 7);
    let signals = opaque.signals();
    assert_eq!(signals[0].name.as_deref(), Some("WithOpaque.secret"));
    assert_eq!(signals[0].debug_value, None);
    assert_eq!(signals[1].debug_value.as_deref(), Some("7"));

    let nested = NestedStore::from(Nested {
        counter: Counter {
            count: 3,
            label: String::from("nested"),
        },
        name: String::from("outer"),
    });
    let signals = nested.signals();
    let names: Vec<_> = signals
        .iter()
        .filter_map(|info| info.name.as_deref())
        .collect();
    assert!(names.contains(&"Counter.count"));
    assert!(names.contains(&"Nested.name"));
}

#[test]
fn derive_store_supports_generics_and_field_visibility() {
    let store = WrapperStore::<u32>::new(5, String::from("generic"));
    assert_eq!(store.value().get(), 5);
    assert_eq!(store.label().get(), "generic");
    let signals = store.signals();
    assert_eq!(signals.len(), 2);
    assert_eq!(signals[0].name.as_deref(), Some("Wrapper.value"));
    assert_eq!(signals[0].debug_value.as_deref(), Some("5"));

    let opaque = OpaqueGenericStore::<OpaquePayload>::new(OpaquePayload(3));
    let signals = opaque.signals();
    assert_eq!(signals[0].name.as_deref(), Some("OpaqueGeneric.payload"));
    assert_eq!(signals[0].debug_value, None);

    assert_eq!(store_visibility::exercise(), 4);
    let visible = store_visibility::VisibleStateStore::new(1, String::from("shared"), 2);
    assert_eq!(visible.shown.get(), 1);
    assert_eq!(visible.shared.get(), "shared");
    visible.shown.set(8);
    assert_eq!(visible.shown.get(), 8);
}

#[story]
fn outline() -> impl View {
    view! {
        <StoryButton label="Outline" />
    }
}

#[component]
fn StoryButton(label: String) -> impl View {
    view! { <div class="p-2">{label}</div> }
}

#[story(name = "named_story")]
fn named() -> impl View {
    div().child("named")
}

#[test]
fn story_functions_remain_callable_and_mount() {
    let mut tree = UiTree::new();
    tree.mount_view(outline());
    assert_eq!(text_contents(&tree), vec!["Outline"]);
    let mut tree = UiTree::new();
    tree.mount_view(named());
    assert_eq!(text_contents(&tree), vec!["named"]);
}

#[test]
fn source_location_type_and_props_are_available_from_core() {
    let location = SourceLocation::new("test.rs", 1, 1);
    assert_eq!(location.to_string(), "test.rs:1:1");
    const BG_PRIMARY: Class = Class::from_static(
        "bg-primary",
        &[StyleDecl::new(
            Condition::Always,
            StyleProp::BackgroundColor(ThemeColor::same(Rgba::BLACK)),
        )],
    );
    let class = BG_PRIMARY;
    assert_eq!(class.source(), "bg-primary");
    let view = component("X", location, div);
    assert_eq!(view.name(), "X");
    let _ = Event::Press;
}

#[test]
fn view_source_locations_track_element_lines() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <div class="flex">
            <span class="text-sm">"A"</span>
        </div>
    });
    let root_location = tree
        .node(root)
        .and_then(|node| node.source_location())
        .expect("root location");
    let child = tree.node(root).expect("root").children()[0];
    let child_location = tree
        .node(child)
        .and_then(|node| node.source_location())
        .expect("child location");
    assert!(root_location.line > 0);
    assert!(
        child_location.line > root_location.line,
        "root {root_location:?} child {child_location:?}"
    );
}

mod ui_parts {
    use rui::{View, component, view};

    #[component]
    pub fn Root(open: bool, children: Children) -> impl View {
        let _ = open;
        view! { <div class="flex flex-col">{children}</div> }
    }

    #[component]
    pub fn Trigger(#[prop(optional)] as_child: bool, children: Children) -> impl View {
        let label = if as_child { "patched" } else { "plain" };
        view! {
            <div class="p-2" label=label>{children}</div>
        }
    }

    #[component]
    pub fn Counter(count: u32) -> impl View {
        view! { <span>{count.to_string()}</span> }
    }
}

#[test]
fn view_component_paths_numeric_props_and_as_child_builder() {
    let mut tree = UiTree::new();
    let _root = tree.mount_view(view! {
        <ui_parts::Root open=true>
            <ui_parts::Trigger as_child>
                <ui_parts::Counter count=42 />
            </ui_parts::Trigger>
        </ui_parts::Root>
    });
    assert_eq!(text_contents(&tree), vec!["42"]);
    let trigger = tree
        .nodes()
        .find(|node| node.classes().iter().any(|class| class.source() == "p-2"))
        .expect("trigger element");
    assert_eq!(trigger.label().as_deref(), Some("patched"));
}

#[test]
fn view_boolean_attribute_false_is_removed() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <div hidden={false} data-active=true />
    });
    let attrs = tree.node(root).expect("root").attributes();
    assert!(!attrs.iter().any(|(name, _)| name == "hidden"));
    assert!(
        attrs
            .iter()
            .any(|(name, value)| name == "data-active" && value == "true")
    );
}

#[test]
fn view_show_accepts_text_literal_fallback() {
    let mut tree = UiTree::new();
    tree.mount_view(view! {
        <Show when=false fallback="closed"><div>"open"</div></Show>
    });
    assert_eq!(text_contents(&tree), vec!["closed"]);
}

#[test]
fn component_class_if_builder_combines_conditional_classes() {
    #[component]
    fn Styled(class: Class, children: rui::Children) -> impl View {
        view! { <div class={class}>{children}</div> }
    }
    let mut tree = UiTree::new();
    tree.mount_view(view! {
        <Styled class="p-2" class:bg-red-500=true>"Body"</Styled>
    });
    let styled = tree
        .nodes()
        .find(|node| !node.classes().is_empty())
        .expect("styled div");
    let classes = styled.classes();
    let sources: Vec<_> = classes.iter().map(|class| class.source()).collect();
    assert!(
        sources.iter().any(|source| source.contains("p-2")),
        "{sources:?}"
    );
    assert!(
        sources.iter().any(|source| source.contains("bg-red-500")),
        "{sources:?}"
    );
}

#[test]
fn component_callback_with_argument_converts_from_closure() {
    #[component]
    fn Bump(on_change: rui::Callback<u32>) -> impl View {
        let _ = on_change;
        rui::div()
    }
    let seen = Rc::new(Cell::new(0_u32));
    let target = seen.clone();
    let props = BumpProps::builder()
        .on_change(move |value: u32| target.set(value))
        .build();
    props.on_change.call(7);
    assert_eq!(seen.get(), 7);
}

#[test]
fn component_supports_impl_into_prop_and_fn_parameters() {
    #[component]
    fn IntoLabel(label: impl rui::IntoProp<String>) -> impl View {
        view! { <text>{label}</text> }
    }

    #[component]
    fn FnCall(on_press: impl Fn()) -> impl View {
        on_press();
        rui::div()
    }

    #[component]
    fn FnArg(on_change: impl Fn(u32)) -> impl View {
        on_change(5);
        rui::div()
    }

    let mut tree = UiTree::new();
    tree.mount_view(view! { <IntoLabel label="Hello" /> });
    assert_eq!(text_contents(&tree), vec!["Hello"]);

    let called = Rc::new(Cell::new(false));
    let target = called.clone();
    let mutate = Rc::new(Cell::new(0_u32));
    let mutate_target = mutate.clone();
    let mut tree = UiTree::new();
    tree.mount_view(view! {
        <>
            <FnCall on:press=move || target.set(true) />
            <FnArg on:change=move |value: u32| mutate_target.set(value) />
        </>
    });
    assert!(called.get());
    assert_eq!(mutate.get(), 5);
}

#[test]
fn view_component_props_are_evaluated_eagerly() {
    let name = String::from("Save");
    let mut tree = UiTree::new();
    tree.mount_view(view! {
        <>
            <StoryButton label={name.clone()} />
            <StoryButton label={name.clone()} />
        </>
    });
    assert_eq!(text_contents(&tree), vec!["Save", "Save"]);

    let shown = String::from("Shown");
    let mut tree = UiTree::new();
    tree.mount_view(view! {
        <Show when=true>
            <>
                <StoryButton label={shown.clone()} />
                <StoryButton label={shown.clone()} />
            </>
        </Show>
    });
    assert_eq!(text_contents(&tree), vec!["Shown", "Shown"]);

    let items = vec![1_u32, 2_u32];
    let outer = String::from("Row");
    let mut tree = UiTree::new();
    tree.mount_view(view! {
        <For each=items key=|item| *item>
            <StoryButton label={format!("{}-{item}", outer.clone())} />
        </For>
    });
    assert_eq!(text_contents(&tree), vec!["Row-1", "Row-2"]);
}

#[test]
fn component_prop_bindings_update_in_the_same_tree() {
    #[component]
    fn ReactiveText(label: rui::Prop<String>) -> impl View {
        view! { <text>{label}</text> }
    }

    #[component]
    fn IntoText(label: impl rui::IntoProp<String>) -> impl View {
        view! { <text>{label}</text> }
    }

    #[component]
    fn ReactiveBox(class: rui::Prop<Class>) -> impl View {
        view! { <div class={class} /> }
    }

    let label = signal(String::from("one"));
    let class = signal(Class::EMPTY);
    let active = signal(false);
    let mut tree = UiTree::new();
    tree.mount_view(view! {
        <>
            <ReactiveText label={label} />
            <IntoText label={label} />
            <ReactiveBox class={class} class:bg-red-500={active} />
        </>
    });
    assert_eq!(text_contents(&tree), vec!["one", "one"]);
    let boxed = tree
        .nodes()
        .find(|node| matches!(node.kind(), NodeKind::Element { .. }))
        .expect("reactive box element")
        .id();
    assert!(
        tree.node(boxed)
            .expect("boxed")
            .classes()
            .iter()
            .all(|class| class.source().is_empty())
    );

    label.set(String::from("two"));
    class.set(tw!("p-2"));
    active.set(true);
    assert_eq!(text_contents(&tree), vec!["two", "two"]);
    let classes = tree.node(boxed).expect("boxed").classes();
    let sources: Vec<_> = classes.iter().map(|class| class.source()).collect();
    assert!(
        sources.iter().any(|source| source.contains("p-2")),
        "{sources:?}"
    );
    assert!(
        sources.iter().any(|source| source.contains("bg-red-500")),
        "{sources:?}"
    );
}

#[test]
fn component_optional_props_accept_values_callbacks_and_option_passthrough() {
    #[component]
    fn OptionalCard(title: Option<String>, on_pick: Option<rui::Callback<u32>>) -> impl View {
        if let Some(callback) = &on_pick {
            callback.call(5);
        }
        let title = title.unwrap_or_else(|| String::from("none"));
        view! { <div>{title}</div> }
    }

    let seen = Rc::new(Cell::new(0_u32));
    let target = seen.clone();
    let mut tree = UiTree::new();
    tree.mount_view(view! {
        <OptionalCard title="x" on_pick=move |value: u32| target.set(value) />
    });
    assert_eq!(text_contents(&tree), vec!["x"]);
    assert_eq!(seen.get(), 5);

    let passed_title = Some(String::from("passed"));
    let seen_option = Rc::new(Cell::new(0_u32));
    let option_target = seen_option.clone();
    let passed_callback = Some(rui::Callback::new(move |value: u32| {
        option_target.set(value);
    }));
    let mut tree = UiTree::new();
    tree.mount_view(view! {
        <OptionalCard title=passed_title on_pick=passed_callback />
    });
    assert_eq!(text_contents(&tree), vec!["passed"]);
    assert_eq!(seen_option.get(), 5);

    let title_none: Option<String> = None;
    let callback_none: Option<rui::Callback<u32>> = None;
    let mut tree = UiTree::new();
    tree.mount_view(view! {
        <OptionalCard title=title_none on_pick=callback_none />
    });
    assert_eq!(text_contents(&tree), vec!["none"]);
}

#[component]
fn Button(
    #[prop(default)] variant: Variant,
    #[prop(default)] size: Size,
    class: Class,
    on_press: rui::Callback,
    children: rui::Children,
) -> impl View {
    let _ = (variant, size, on_press);
    view! { <div class={class}>{children}</div> }
}

#[test]
fn component_button_defaults_mount_with_only_variant() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! { <Button variant=Variant::Outline /> });
    assert!(tree.node(root).is_some());
    assert!(
        tree.nodes()
            .any(|node| matches!(node.kind(), NodeKind::Element { .. }))
    );
}

mod scope_parts {
    use rui::reactive::{IntoProp, Prop};
    use rui::{View, component, div, text, view};

    pub const CARD_DEF_LINE: u32 = line!() + 2;
    #[component]
    pub fn Card(label: String) -> impl View {
        view! { <div class="p-2">{label}</div> }
    }

    #[component]
    pub fn Outer(children: rui::view::Children) -> impl View {
        view! { <section>{children}</section> }
    }

    /// Hand-written component without `#[component]`: props struct, builder, fn.
    pub struct PlainProps {
        label: Prop<String>,
    }

    #[derive(Default)]
    pub struct PlainPropsBuilder {
        label: Option<Prop<String>>,
    }

    impl PlainProps {
        pub fn builder() -> PlainPropsBuilder {
            PlainPropsBuilder::default()
        }
    }

    impl PlainPropsBuilder {
        pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
            self.label = Some(label.into_prop());
            self
        }

        pub fn build(self) -> PlainProps {
            PlainProps {
                label: self.label.unwrap_or(Prop::Value(String::new())),
            }
        }
    }

    #[allow(non_snake_case)]
    pub fn Plain(props: PlainProps) -> impl View {
        div().child(text(props.label.get()))
    }
}

/// Component scopes are fragment nodes carrying a source location.
fn component_scopes(tree: &UiTree) -> Vec<(Option<&'static str>, Option<SourceLocation>)> {
    tree.nodes()
        .filter(|node| node.is_fragment() && node.source_location().is_some())
        .map(|node| (node.component_name(), node.source_location()))
        .collect()
}

#[test]
fn view_component_call_creates_exactly_one_scope_with_call_site_location() {
    let mut tree = UiTree::new();
    let expected_line = line!() + 1;
    let _root = tree.mount_view(view! { <scope_parts::Card label="Hello" /> });
    let scopes = component_scopes(&tree);
    assert_eq!(
        scopes.len(),
        1,
        "a view! component call must create exactly one scope, got {scopes:?}"
    );
    assert_eq!(scopes[0].0, Some("Card"));
    assert_eq!(
        scopes[0].1.map(|location| location.line),
        Some(expected_line),
        "the scope must carry the call-site location"
    );
    assert!(text_contents(&tree).contains(&String::from("Hello")));
}

#[test]
fn direct_component_call_keeps_one_scope_with_definition_location() {
    let mut tree = UiTree::new();
    let props = scope_parts::CardProps::builder().label("Hi").build();
    let _root = tree.mount_view(scope_parts::Card(props));
    let scopes = component_scopes(&tree);
    assert_eq!(scopes.len(), 1, "got {scopes:?}");
    assert_eq!(scopes[0].0, Some("Card"));
    assert_eq!(
        scopes[0].1.map(|location| location.line),
        Some(scope_parts::CARD_DEF_LINE),
        "a direct call keeps the definition-site location"
    );
}

#[test]
fn handwritten_component_in_view_gets_one_call_site_scope() {
    let mut tree = UiTree::new();
    let expected_line = line!() + 1;
    let _root = tree.mount_view(view! { <scope_parts::Plain label="Hi" /> });
    let scopes = component_scopes(&tree);
    assert_eq!(
        scopes.len(),
        1,
        "a hand-written component in view! must keep working with one scope, got {scopes:?}"
    );
    assert_eq!(scopes[0].0, Some("scope_parts::Plain"));
    assert_eq!(
        scopes[0].1.map(|location| location.line),
        Some(expected_line)
    );
    assert!(text_contents(&tree).contains(&String::from("Hi")));
}

#[test]
fn nested_view_components_create_one_scope_each() {
    let mut tree = UiTree::new();
    let _root = tree.mount_view(view! {
        <scope_parts::Outer>
            <scope_parts::Card label="Inner" />
        </scope_parts::Outer>
    });
    let scopes = component_scopes(&tree);
    assert_eq!(
        scopes.len(),
        2,
        "each nested component creates exactly one scope, got {scopes:?}"
    );
    let names: Vec<_> = scopes.iter().map(|scope| scope.0).collect();
    assert!(names.contains(&Some("Outer")), "{names:?}");
    assert!(names.contains(&Some("Card")), "{names:?}");
}

#[test]
fn view_macro_accepts_layout_id() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <div layout_id="cover">"Content"</div>
    });
    let node = tree.node(root).expect("div is mounted");
    assert_eq!(node.layout_id(), Some("cover"));

    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <div layout_id={"dynamic"}>"Content"</div>
    });
    let node = tree.node(root).expect("div is mounted");
    assert_eq!(node.layout_id(), Some("dynamic"));
}

#[test]
fn tw_expands_exit_variant_classes() {
    for source in ["exit:opacity-0", "dark:exit:opacity-0"] {
        let class = match source {
            "exit:opacity-0" => tw!("exit:opacity-0"),
            _ => tw!("dark:exit:opacity-0"),
        };
        let runtime = rui::parse_class(source, &rui::Theme::default()).expect("runtime parses");
        assert_eq!(class.decls(), runtime.decls(), "declarations for {source}");
    }
}
