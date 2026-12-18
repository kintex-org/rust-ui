//! Contract tests for reactive properties, tree handles, components, and event services.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use rui_core::FrameServices;
use rui_core::events::{Event, InputEvent, Key, KeyEvent, KeyState, NamedKey};
use rui_core::geom::{Rect, Size};
use rui_core::reactive::{
    Callback, IntoCallback, IntoProp, Prop, effect, flush_effects, on_cleanup, provide_context,
    signal, use_context,
};
use rui_core::traits::{
    FontId, GlyphBitmap, GlyphRasterRequest, LayoutEngine, LayoutId, LayoutOutput, MeasureInput,
    ParagraphStyle, TextEditor, TextError, TextLayout, TextSpan, TextSystem, WindowCommand,
};
use rui_core::tree::{BuildCx, DirtyFlags, NodeKind, UiTree};
use rui_core::view::{AnyView, For, NodeRef, Show, SourceLocation, View, component, div, text};
use rui_style::{Class, ComputedStyle};

struct StubLayout {
    next: u64,
}

impl LayoutEngine for StubLayout {
    fn create_node(&mut self, _style: &ComputedStyle) -> LayoutId {
        self.next += 1;
        LayoutId(self.next)
    }

    fn update_node(&mut self, _id: LayoutId, _style: &ComputedStyle) {}

    fn remove_node(&mut self, _id: LayoutId) {}

    fn set_children(&mut self, _parent: LayoutId, _children: &[LayoutId]) {}

    fn mark_dirty(&mut self, _id: LayoutId) {}

    fn mark_measured(&mut self, _id: LayoutId, _measured: bool) {}

    fn compute(
        &mut self,
        _root: LayoutId,
        _available: Size,
        _scale: f32,
        _measure: &mut dyn FnMut(MeasureInput) -> Size,
    ) -> LayoutOutput {
        LayoutOutput::default()
    }
}

struct StubText;

impl TextSystem for StubText {
    fn register_font(&mut self, _name: &str, _data: Vec<u8>) -> Result<FontId, TextError> {
        Err(TextError::Unsupported(String::from("stub")))
    }

    fn layout(
        &mut self,
        _spans: &[TextSpan],
        _paragraph: &ParagraphStyle,
        _max_width: Option<f32>,
        _scale: f32,
    ) -> Result<Rc<dyn TextLayout>, TextError> {
        Err(TextError::Unsupported(String::from("stub")))
    }

    fn rasterize_glyph(&mut self, _request: &GlyphRasterRequest<'_>) -> Option<GlyphBitmap> {
        None
    }

    fn create_editor(&mut self) -> Box<dyn TextEditor> {
        unimplemented!("stub text system creates no editors")
    }
}

fn frame_tree(tree: &mut UiTree, size: Size) {
    let mut layout = StubLayout { next: 0 };
    let mut text = StubText;
    let mut services = FrameServices::new(&mut layout, &mut text);
    let _ = tree.frame(&mut services, size, 1.0, Instant::now());
}

fn text_contents(tree: &UiTree) -> Vec<String> {
    tree.nodes()
        .filter_map(|node| match node.kind() {
            NodeKind::Text { content } => Some(content.get()),
            _ => None,
        })
        .collect()
}

#[test]
fn into_prop_accepts_values_signals_memos_props_and_closures() {
    let plain: Prop<u32> = 1_u32.into_prop();
    let source = signal(2_u32);
    let from_signal: Prop<u32> = source.into_prop();
    let derived = rui_core::reactive::memo(move || source.get() + 1);
    let from_memo: Prop<u32> = derived.into_prop();
    let stored = Prop::Value(5_u32);
    let from_prop: Prop<u32> = stored.into_prop();
    let from_closure: Prop<u32> = (|| 7_u32).into_prop();
    assert_eq!(plain.get(), 1);
    assert_eq!(from_signal.get(), 2);
    assert_eq!(from_memo.get(), 3);
    assert_eq!(from_prop.get(), 5);
    assert_eq!(from_closure.get(), 7);

    let attr_plain: Prop<Option<String>> = "open".into_prop();
    assert_eq!(attr_plain.get().as_deref(), Some("open"));
    let attr_bool: Prop<Option<String>> = true.into_prop();
    assert_eq!(attr_bool.get().as_deref(), Some("true"));
    let attr_false: Prop<Option<String>> = false.into_prop();
    assert_eq!(attr_false.get(), None);
    let attr_signal: Prop<Option<String>> = signal(true).into_prop();
    assert_eq!(attr_signal.get().as_deref(), Some("true"));
    let attr_closure: Prop<Option<String>> = (|| String::from("x")).into_prop();
    assert_eq!(attr_closure.get().as_deref(), Some("x"));
}

#[test]
fn element_bindings_are_evaluated_lazily() {
    let active = signal(true);
    let label = signal(String::from("One"));
    let state = signal(false);
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class_if(active, Class::EMPTY)
            .attr("disabled", state)
            .attr("data-mode", "static")
            .label(label),
    );

    let node = tree.node(root).expect("root");
    assert_eq!(node.classes().len(), 1);
    assert!(
        node.attributes().is_empty()
            || node.attributes().iter().all(|(name, _)| name != "disabled")
    );
    assert_eq!(node.attributes().len(), 1);
    assert_eq!(node.label().as_deref(), Some("One"));

    active.set(false);
    state.set(true);
    label.set(String::from("Two"));
    let node = tree.node(root).expect("root");
    assert!(node.classes().is_empty());
    let attrs = node.attributes();
    let disabled = attrs
        .iter()
        .find(|(name, _)| name == "disabled")
        .map(|(_, value)| value.to_string());
    assert_eq!(disabled.as_deref(), Some("true"));
    assert_eq!(node.label().as_deref(), Some("Two"));
}

#[test]
fn text_view_tracks_signal_and_memo() {
    let message = signal(String::from("Hello"));
    let memo = rui_core::reactive::memo(move || message.get().to_uppercase());
    let mut tree = UiTree::new();
    let _root = tree.mount_view(div().child(text(message)).child(text(memo)));
    assert_eq!(text_contents(&tree), vec!["Hello", "HELLO"]);

    message.set(String::from("World"));
    assert_eq!(text_contents(&tree), vec!["World", "WORLD"]);

    let mut tree = UiTree::new();
    let root = tree.mount_view(_unused_signal_view(message));
    assert_eq!(text_contents(&tree), vec!["World"]);
    assert!(tree.node(root).is_some());
}

fn _unused_signal_view(message: rui_core::reactive::Signal<String>) -> impl View {
    message
}

#[test]
fn dynamic_views_mount_expected_children() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(move || div().child(text("dynamic")));
    assert!(tree.node(root).expect("fragment").is_fragment());
    assert_eq!(tree.node(root).expect("fragment").children().len(), 1);

    let mut tree = UiTree::new();
    let root = tree.mount_view(Some(div()));
    assert_eq!(tree.node(root).expect("fragment").children().len(), 1);
    let mut tree = UiTree::new();
    let root = tree.mount_view(Option::<AnyView>::None);
    assert!(tree.node(root).expect("fragment").children().is_empty());

    let mut tree = UiTree::new();
    let root = tree.mount_view(vec![div(), div()]);
    assert_eq!(tree.node(root).expect("fragment").children().len(), 2);
}

#[test]
fn for_and_show_render_items_and_branches() {
    let items = signal(vec![1_u32, 2_u32, 3_u32]);
    let list = For::new(items, |item| *item, |item| text(format!("#{item}")));
    let mut tree = UiTree::new();
    let root = tree.mount_view(list);
    assert_eq!(tree.node(root).expect("fragment").children().len(), 3);
    assert_eq!(text_contents(&tree), vec!["#1", "#2", "#3"]);

    let mut tree = UiTree::new();
    let root = tree.mount_view(Show::new(true, || text("yes"), || text("no")));
    assert_eq!(tree.node(root).expect("fragment").children().len(), 1);
    assert_eq!(text_contents(&tree), vec!["yes"]);

    let mut tree = UiTree::new();
    let root = tree.mount_view(Show::new(signal(false), || text("yes"), || text("no")));
    assert_eq!(tree.node(root).expect("fragment").children().len(), 1);
    assert_eq!(text_contents(&tree), vec!["no"]);
}

#[derive(Clone)]
struct ThemeName(&'static str);

#[test]
fn component_body_is_deferred_and_children_read_parent_context() {
    let called = Rc::new(Cell::new(false));
    let flag = called.clone();
    let mut tree = UiTree::new();
    let view = component("Parent", SourceLocation::new("app.rs", 4, 1), move || {
        flag.set(true);
        provide_context(ThemeName("dark"));
        component("Child", SourceLocation::new("app.rs", 6, 5), || {
            let theme = use_context::<ThemeName>().unwrap_or(ThemeName("missing"));
            text(theme.0)
        })
    });
    assert!(!called.get());
    let root = tree.mount_view(view);
    assert!(called.get());
    assert!(tree.node(root).expect("component fragment").is_fragment());
    assert_eq!(text_contents(&tree), vec!["dark"]);
}

#[test]
fn removing_subtree_disposes_component_owner() {
    let disposed = Rc::new(Cell::new(false));
    let flag = disposed.clone();
    let mut tree = UiTree::new();
    let root = tree.mount_view(component(
        "Owner",
        SourceLocation::new("app.rs", 9, 1),
        move || {
            let flag = flag.clone();
            on_cleanup(move || flag.set(true));
            div()
        },
    ));
    assert!(!disposed.get());
    tree.remove_subtree(root);
    assert!(disposed.get());
}

#[test]
fn tree_handle_requests_are_applied_by_frame() {
    let mut tree = UiTree::new();
    let element_ref = NodeRef::new();
    let root = tree.mount_view(div().node_ref(element_ref.clone()));
    let handle = tree.handle();
    assert_eq!(handle.bounds(root), None);
    assert_eq!(element_ref.bounds(), None);

    handle.invalidate(root, DirtyFlags::STYLE | DirtyFlags::LAYOUT);
    handle.scroll_into_view(root);
    handle.request_frame();
    handle.request_focus(root, true);
    frame_tree(&mut tree, Size::new(320.0, 200.0));
    assert_eq!(tree.focus().focused(), Some(root));
    assert!(tree.focus().focus_visible());
    assert_eq!(handle.bounds(root), Some(Rect::ZERO));
    assert_eq!(element_ref.bounds(), Some(Rect::ZERO));

    handle.blur();
    frame_tree(&mut tree, Size::new(320.0, 200.0));
    assert_eq!(tree.focus().focused(), None);

    element_ref.focus();
    frame_tree(&mut tree, Size::new(320.0, 200.0));
    assert_eq!(tree.focus().focused(), Some(root));
}

#[test]
fn build_cx_exposes_tree_handle() {
    let mut tree = UiTree::new();
    let root = {
        let mut cx = BuildCx::new(&mut tree);
        let root = cx.create_node(NodeKind::Fragment);
        cx.handle().request_focus(root, true);
        root
    };
    tree.focus_mut().blur();
    frame_tree(&mut tree, Size::new(10.0, 10.0));
    assert_eq!(tree.focus().focused(), Some(root));
}

#[test]
fn event_handler_services_reach_tree_and_platform() {
    let mut tree = UiTree::new();
    let child_ref = NodeRef::new();
    let focus_target = child_ref.clone();
    let root = tree.mount_view(
        div()
            .on(Event::KeyDown, move |cx| {
                cx.clipboard().write("copied");
                if let Some(id) = focus_target.id() {
                    cx.focus(id);
                }
                cx.capture_pointer();
                cx.window_command(WindowCommand::SetTitle(String::from("Next")));
            })
            .on(Event::KeyUp, |cx| {
                cx.release_pointer();
            })
            .child(div().node_ref(child_ref.clone())),
    );
    let child = child_ref.id().expect("child bound");
    let effects_seen = Rc::new(Cell::new(0_u32));
    let change = signal(0_u32);
    let log = effects_seen.clone();
    let _effect = effect(move || {
        let _ = change.get();
        log.set(log.get() + 1);
    });
    assert_eq!(effects_seen.get(), 1);
    flush_effects();
    assert_eq!(effects_seen.get(), 1);

    tree.focus_mut().focus(root, false);
    let down = InputEvent::Key(KeyEvent::new(
        Key::Named(NamedKey::Enter),
        KeyState::Pressed,
    ));
    assert!(tree.handle_event(down));
    assert_eq!(tree.clipboard().read().as_deref(), Some("copied"));
    assert_eq!(tree.focus().focused(), Some(child));
    assert_eq!(tree.pointer_capture(), Some(root));
    assert_eq!(
        tree.take_window_commands(),
        vec![WindowCommand::SetTitle(String::from("Next"))]
    );
    assert!(tree.take_window_commands().is_empty());

    tree.focus_mut().focus(root, false);
    let up = InputEvent::Key(KeyEvent::new(
        Key::Named(NamedKey::Enter),
        KeyState::Released,
    ));
    assert!(tree.handle_event(up));
    assert_eq!(tree.pointer_capture(), None);
}

#[test]
fn event_dispatch_runs_effects_after_outer_batch() {
    let count = signal(0_u32);
    let seen = Rc::new(Cell::new(0_u32));
    let log = seen.clone();
    let _effect = effect(move || {
        log.set(count.get());
    });
    assert_eq!(seen.get(), 0);

    let mut tree = UiTree::new();
    let source = count;
    let root = tree.mount_view(div().on(Event::KeyDown, move |_cx| {
        source.set(source.get() + 1);
    }));
    tree.focus_mut().focus(root, false);
    let event = InputEvent::Key(KeyEvent::new(
        Key::Named(NamedKey::Space),
        KeyState::Pressed,
    ));
    assert!(tree.handle_event(event));
    assert_eq!(seen.get(), 1);
}

#[test]
fn flush_effects_is_public_and_idempotent() {
    let count = signal(0_u32);
    let seen = Rc::new(Cell::new(0_u32));
    let log = seen.clone();
    let _effect = effect(move || {
        log.set(count.get());
    });
    flush_effects();
    flush_effects();
    assert_eq!(seen.get(), 0);
    count.set(4);
    flush_effects();
    assert_eq!(seen.get(), 4);
}

#[derive(Clone)]
struct ButtonProps {
    class: Prop<Class>,
    label: Prop<String>,
    on_press: Callback<()>,
}

#[derive(Default)]
struct ButtonPropsBuilder {
    class: Option<Prop<Class>>,
    label: Option<Prop<String>>,
    on_press: Option<Callback<()>>,
}

impl ButtonProps {
    fn builder() -> ButtonPropsBuilder {
        ButtonPropsBuilder::default()
    }
}

impl ButtonPropsBuilder {
    fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    fn on_press<M>(mut self, on_press: impl IntoCallback<(), M>) -> Self {
        self.on_press = Some(on_press.into_callback());
        self
    }

    fn build(self) -> ButtonProps {
        ButtonProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            label: self.label.unwrap_or(Prop::Value(String::new())),
            on_press: self.on_press.unwrap_or_else(|| Callback::from_fn(|| {})),
        }
    }
}

#[allow(non_snake_case)]
fn Button(props: ButtonProps) -> impl View {
    let ButtonProps {
        class,
        label,
        on_press,
    } = props;
    div()
        .class(class)
        .label(label)
        .on(Event::Click, move |_cx| on_press.invoke())
}

#[test]
fn handwritten_component_props_work_without_macros() {
    let pressed = Rc::new(Cell::new(false));
    let flag = pressed.clone();
    let props = ButtonProps::builder()
        .class(Class::EMPTY)
        .label("Save")
        .on_press(move || flag.set(true))
        .build();
    props.on_press.invoke();
    assert!(pressed.get());

    let with_arg: Callback<u32> = (|value: u32| assert_eq!(value, 4)).into_callback();
    with_arg.call(4);

    let mut tree = UiTree::new();
    let root = tree.mount_view(component(
        "Button",
        SourceLocation::new("button.rs", 12, 1),
        || {
            Button(
                ButtonProps::builder()
                    .class(Class::EMPTY)
                    .label("OK")
                    .on_press(|| {})
                    .build(),
            )
        },
    ));
    assert!(tree.node(root).expect("component fragment").is_fragment());
    let element = tree.node(root).expect("component fragment").children()[0];
    assert_eq!(
        tree.node(element).expect("button").label().as_deref(),
        Some("OK")
    );
}
