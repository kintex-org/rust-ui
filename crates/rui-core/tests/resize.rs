//! Tests for resize event dispatch: first layout, changes, and loop safety.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use rui_core::FrameServices;
use rui_core::canvas::CanvasDraw;
use rui_core::events::{Event, EventCtx, InputEvent, ResizeEvent, WindowEvent};
use rui_core::geom::{Insets, Point, Rect, Size};
use rui_core::reactive::{effect, signal};
use rui_core::scene::SurfaceId;
use rui_core::traits::{
    FontId, GlyphBitmap, GlyphRasterRequest, LayoutEngine, LayoutId, LayoutOutput, MeasureInput,
    NodeLayout, ParagraphStyle, TextEditor, TextError, TextLayout, TextSpan, TextSystem,
};
use rui_core::tree::UiTree;
use rui_core::view::{View, canvas, div, img, surface};
use rui_style::{Class, ComputedStyle, Theme, parse_class};

/// Layout stub that stretches the root box to the available window size,
/// like a real root element; the content box equals the border box.
#[derive(Default)]
struct StretchLayout {
    computes: Rc<Cell<u64>>,
}

impl LayoutEngine for StretchLayout {
    fn create_node(&mut self, _style: &ComputedStyle) -> LayoutId {
        LayoutId(1)
    }

    fn update_node(&mut self, _id: LayoutId, _style: &ComputedStyle) {}

    fn remove_node(&mut self, _id: LayoutId) {}

    fn set_children(&mut self, _parent: LayoutId, _children: &[LayoutId]) {}

    fn mark_dirty(&mut self, _id: LayoutId) {}

    fn mark_measured(&mut self, _id: LayoutId, _measured: bool) {}

    fn compute(
        &mut self,
        root: LayoutId,
        available: Size,
        _scale: f32,
        _measure: &mut dyn FnMut(MeasureInput) -> Size,
    ) -> LayoutOutput {
        self.computes.set(self.computes.get() + 1);
        let mut output = LayoutOutput::new(available);
        output.insert(
            root,
            NodeLayout::with_parts(
                Rect::from_origin_size(Point::ZERO, available),
                available,
                Insets::all(0.0),
                Insets::all(0.0),
            ),
        );
        output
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

struct Harness {
    tree: UiTree,
    layout: StretchLayout,
    text: StubText,
    events: Rc<RefCell<Vec<ResizeEvent>>>,
}

impl Harness {
    /// Mounts a div whose resize handler records every notification.
    fn new(request_frames: bool) -> Self {
        let events: Rc<RefCell<Vec<ResizeEvent>>> = Rc::new(RefCell::new(Vec::new()));
        let record = Rc::clone(&events);
        let handler = move |cx: &mut EventCtx<'_>| {
            if let Some(event) = cx.resize() {
                record.borrow_mut().push(event);
            }
            if request_frames {
                cx.request_frame();
            }
        };
        let mut harness = Self::mount(div().on(Event::Resize, handler));
        harness.events = events;
        harness
    }

    fn mount(root: impl View) -> Self {
        let mut tree = UiTree::new();
        tree.mount_view(root);
        Self {
            tree,
            layout: StretchLayout::default(),
            text: StubText,
            events: Rc::new(RefCell::new(Vec::new())),
        }
    }

    fn frame(&mut self, window: Size, scale: f32) {
        let mut services = FrameServices::new(&mut self.layout, &mut self.text);
        let _ = self
            .tree
            .frame(&mut services, window, scale, Instant::now());
    }

    /// Delivers a window event like the platform would.
    fn window_event(&mut self, event: WindowEvent) {
        self.tree
            .handle_event_at(InputEvent::Window(event), Instant::now());
    }
}

#[test]
fn resize_fires_on_first_layout_with_size_and_scale() {
    let mut harness = Harness::new(false);
    harness.frame(Size::new(120.0, 80.0), 2.0);
    let events = harness.events.borrow();
    assert_eq!(events.len(), 1, "first layout notifies once");
    assert_eq!(events[0].size, Size::new(120.0, 80.0));
    assert_eq!(events[0].scale, 2.0);
}

#[test]
fn resize_does_not_refire_on_unchanged_frames() {
    let mut harness = Harness::new(false);
    harness.frame(Size::new(120.0, 80.0), 1.0);
    harness.frame(Size::new(120.0, 80.0), 1.0);
    harness.frame(Size::new(120.0, 80.0), 1.0);
    assert_eq!(harness.events.borrow().len(), 1);
}

#[test]
fn resize_fires_again_when_the_size_changes() {
    let mut harness = Harness::new(false);
    harness.frame(Size::new(120.0, 80.0), 1.0);
    harness.window_event(WindowEvent::Resized(Size::new(200.0, 100.0)));
    harness.frame(Size::new(200.0, 100.0), 1.0);
    let events = harness.events.borrow();
    assert_eq!(events.len(), 2);
    assert_eq!(events[1].size, Size::new(200.0, 100.0));
}

#[test]
fn resize_fires_when_the_scale_factor_changes() {
    let mut harness = Harness::new(false);
    harness.frame(Size::new(120.0, 80.0), 1.0);
    harness.window_event(WindowEvent::ScaleFactorChanged(2.0));
    harness.frame(Size::new(120.0, 80.0), 2.0);
    let events = harness.events.borrow();
    assert_eq!(events.len(), 2);
    assert_eq!(events[1].scale, 2.0);
    assert_eq!(events[1].size, Size::new(120.0, 80.0));
}

#[test]
fn resize_handler_requesting_frames_does_not_loop() {
    let mut harness = Harness::new(true);
    harness.frame(Size::new(120.0, 80.0), 1.0);
    // The handler requested another frame on its notification; the frame is
    // pending, but the unchanged size must not notify again.
    assert!(harness.tree.needs_frame());
    harness.frame(Size::new(120.0, 80.0), 1.0);
    harness.frame(Size::new(120.0, 80.0), 1.0);
    assert_eq!(
        harness.events.borrow().len(),
        1,
        "unchanged size must not notify again"
    );
}

fn recording_resize_handler(
    events: &Rc<RefCell<Vec<ResizeEvent>>>,
) -> impl FnMut(&mut EventCtx<'_>) + 'static {
    let record = Rc::clone(events);
    move |cx: &mut EventCtx<'_>| {
        if let Some(event) = cx.resize() {
            record.borrow_mut().push(event);
        }
    }
}

fn cls(source: &str) -> Class {
    parse_class(source, &Theme::default())
        .unwrap_or_else(|diagnostic| panic!("parse failed for `{source}`: {diagnostic:?}"))
}

fn class_wide_when(wide: rui_core::reactive::Signal<bool>) -> impl Fn() -> Class + 'static {
    move || {
        if wide.get() {
            cls("w-[150px]")
        } else {
            cls("w-[50px]")
        }
    }
}

fn assert_resize_once_after_multiple_passes(
    root: impl View,
    wide: rui_core::reactive::Signal<bool>,
    events: &Rc<RefCell<Vec<ResizeEvent>>>,
) {
    let mut harness = Harness::mount(root);
    let root_id = harness.tree.root().expect("root");
    let handle = harness.tree.handle();
    let size_signal = handle.size_signal(root_id);
    let widened = Rc::new(Cell::new(false));
    let widened_for_effect = Rc::clone(&widened);
    let _effect = effect(move || {
        if size_signal.get().width > 0.0 && !widened_for_effect.replace(true) {
            wide.set(true);
        }
    });

    harness.frame(Size::new(120.0, 80.0), 1.0);
    assert!(
        harness.layout.computes.get() >= 2,
        "expected the layout loop to run multiple passes"
    );
    {
        let events = events.borrow();
        assert_eq!(events.len(), 1, "resize fires once per frame, not per pass");
        assert_eq!(events[0].size, Size::new(120.0, 80.0));
        assert_eq!(events[0].scale, 1.0);
    }
    // The reactive class binding that forced the second pass also requested
    // a follow-up frame by contract; that frame must not notify resize again
    // and must settle.
    harness.frame(Size::new(120.0, 80.0), 1.0);
    assert_eq!(events.borrow().len(), 1, "settled frame stays silent");
    assert!(!harness.tree.needs_frame());

    harness.frame(Size::new(120.0, 80.0), 1.0);
    assert_eq!(events.borrow().len(), 1, "unchanged frame stays silent");
    assert!(!harness.tree.needs_frame());

    harness.frame(Size::new(200.0, 100.0), 1.0);
    let events = events.borrow();
    assert_eq!(events.len(), 2, "real size change notifies once");
    assert_eq!(events[1].size, Size::new(200.0, 100.0));
    assert!(!harness.tree.needs_frame(), "resized frame settles too");
}

#[test]
fn resize_fires_once_across_layout_passes_for_image_node() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let wide = signal(false);
    let root = img("image.png", "image")
        .class(class_wide_when(wide))
        .on(Event::Resize, recording_resize_handler(&events));
    assert_resize_once_after_multiple_passes(root, wide, &events);
}

#[test]
fn resize_fires_once_across_layout_passes_for_canvas_node() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let wide = signal(false);
    let root = canvas(CanvasDraw::new(|_ctx, _size| {}))
        .class(class_wide_when(wide))
        .on(Event::Resize, recording_resize_handler(&events));
    assert_resize_once_after_multiple_passes(root, wide, &events);
}

#[test]
fn resize_fires_once_across_layout_passes_for_surface_node() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let wide = signal(false);
    let root = surface(SurfaceId(1))
        .class(class_wide_when(wide))
        .on(Event::Resize, recording_resize_handler(&events));
    assert_resize_once_after_multiple_passes(root, wide, &events);
}

/// Layout stub with a fixed content size and test-controlled padding, border,
/// and origin: the border box moves while the content size stays constant.
#[derive(Default)]
struct BoxLayout {
    content: Size,
    padding: Insets,
    border: Insets,
    origin: Point,
}

impl LayoutEngine for BoxLayout {
    fn create_node(&mut self, _style: &ComputedStyle) -> LayoutId {
        LayoutId(1)
    }

    fn update_node(&mut self, _id: LayoutId, _style: &ComputedStyle) {}

    fn remove_node(&mut self, _id: LayoutId) {}

    fn set_children(&mut self, _parent: LayoutId, _children: &[LayoutId]) {}

    fn mark_dirty(&mut self, _id: LayoutId) {}

    fn mark_measured(&mut self, _id: LayoutId, _measured: bool) {}

    fn compute(
        &mut self,
        root: LayoutId,
        _available: Size,
        _scale: f32,
        _measure: &mut dyn FnMut(MeasureInput) -> Size,
    ) -> LayoutOutput {
        let border_box = Size::new(
            self.content.width + self.padding.horizontal() + self.border.horizontal(),
            self.content.height + self.padding.vertical() + self.border.vertical(),
        );
        let mut output = LayoutOutput::new(border_box);
        output.insert(
            root,
            NodeLayout::with_parts(
                Rect::from_origin_size(self.origin, border_box),
                self.content,
                self.padding,
                self.border,
            ),
        );
        output
    }
}

/// Harness around [`BoxLayout`] whose resize handler records both the event
/// and the node's published bounds at dispatch time.
struct BoxHarness {
    tree: UiTree,
    layout: BoxLayout,
    text: StubText,
    events: Rc<RefCell<Vec<ResizeEvent>>>,
    boxes: Rc<RefCell<Vec<Rect>>>,
}

impl BoxHarness {
    fn new() -> Self {
        let events: Rc<RefCell<Vec<ResizeEvent>>> = Rc::new(RefCell::new(Vec::new()));
        let boxes: Rc<RefCell<Vec<Rect>>> = Rc::new(RefCell::new(Vec::new()));
        let record_events = Rc::clone(&events);
        let record_boxes = Rc::clone(&boxes);
        let node = rui_core::view::NodeRef::new();
        let handler_node = node.clone();
        let handler = move |cx: &mut EventCtx<'_>| {
            if let Some(event) = cx.resize() {
                record_events.borrow_mut().push(event);
                // NodeRef::bounds is published before the dispatch.
                record_boxes
                    .borrow_mut()
                    .push(handler_node.bounds().unwrap_or(Rect::ZERO));
            }
        };
        let mut tree = UiTree::new();
        tree.mount_view(div().node_ref(node).on(Event::Resize, handler));
        Self {
            tree,
            layout: BoxLayout {
                content: Size::new(100.0, 50.0),
                ..BoxLayout::default()
            },
            text: StubText,
            events,
            boxes,
        }
    }

    /// Runs a frame with a new window size so layout re-runs; the stub ignores
    /// the available size and uses its knobs instead.
    fn relayout(&mut self, window: Size) {
        self.tree.handle_event_at(
            InputEvent::Window(WindowEvent::Resized(window)),
            Instant::now(),
        );
        let mut services = FrameServices::new(&mut self.layout, &mut self.text);
        let _ = self.tree.frame(&mut services, window, 1.0, Instant::now());
    }
}

#[test]
fn resize_fires_when_padding_grows_the_border_box_with_constant_content() {
    let mut harness = BoxHarness::new();
    harness.relayout(Size::new(120.0, 80.0));
    assert_eq!(harness.events.borrow().len(), 1, "first layout notifies");
    // Padding grows the border box to 120x70 while the content stays 100x50.
    harness.layout.padding = Insets::all(10.0);
    harness.relayout(Size::new(200.0, 100.0));
    let events = harness.events.borrow();
    assert_eq!(
        events.len(),
        2,
        "a border-box change with constant content size must notify"
    );
    assert_eq!(
        events[1].size,
        Size::new(100.0, 50.0),
        "the event still carries the content size"
    );
    drop(events);
    let boxes = harness.boxes.borrow();
    assert_eq!(boxes.len(), 2);
    assert_eq!(
        boxes[1],
        Rect::from_origin_size(Point::ZERO, Size::new(120.0, 70.0)),
        "the handler sees the new border box through NodeRef::bounds"
    );
}

#[test]
fn resize_fires_when_the_border_grows_with_constant_content() {
    let mut harness = BoxHarness::new();
    harness.relayout(Size::new(120.0, 80.0));
    harness.layout.border = Insets::all(2.0);
    harness.relayout(Size::new(200.0, 100.0));
    assert_eq!(
        harness.events.borrow().len(),
        2,
        "a border change with constant content size must notify"
    );
}

#[test]
fn resize_does_not_fire_when_only_the_position_changes() {
    let mut harness = BoxHarness::new();
    harness.relayout(Size::new(120.0, 80.0));
    harness.layout.origin = Point::new(50.0, 30.0);
    harness.relayout(Size::new(200.0, 100.0));
    harness.relayout(Size::new(300.0, 120.0));
    assert_eq!(
        harness.events.borrow().len(),
        1,
        "moving a node without resizing it must not notify"
    );
}
