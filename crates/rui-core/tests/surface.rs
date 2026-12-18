//! Tests for surface nodes: pipeline emission into the content box, corner
//! radii, and reactive surface ids without layout.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use rui_core::FrameServices;
use rui_core::geom::{Insets, Rect, Size};
use rui_core::reactive::signal;
use rui_core::scene::{SceneItem, SurfaceId};
use rui_core::traits::{
    FontId, GlyphBitmap, GlyphRasterRequest, LayoutEngine, LayoutId, LayoutOutput, MeasureInput,
    NodeLayout, ParagraphStyle, TextEditor, TextError, TextLayout, TextSpan, TextSystem,
};
use rui_core::tree::UiTree;
use rui_core::view::surface;
use rui_style::ComputedStyle;

/// Layout stub giving every node a fixed 120x80 border box with 10 logical
/// pixels of padding and a 2 pixel border, so the content box is 96x56 at
/// (12, 12).
struct FixedLayout {
    computes: Rc<Cell<u64>>,
}

impl LayoutEngine for FixedLayout {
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
                Rect::new(0.0, 0.0, 120.0, 80.0),
                Size::new(96.0, 56.0),
                Insets::all(10.0),
                Insets::all(2.0),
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
    layout: FixedLayout,
    text: StubText,
}

impl Harness {
    fn new(root: impl rui_core::view::View) -> Self {
        let mut tree = UiTree::new();
        tree.mount_view(root);
        Self {
            tree,
            layout: FixedLayout {
                computes: Rc::new(Cell::new(0)),
            },
            text: StubText,
        }
    }

    fn frame(&mut self) -> rui_core::FrameOutput {
        let mut services = FrameServices::new(&mut self.layout, &mut self.text);
        self.tree
            .frame(&mut services, Size::new(200.0, 200.0), 1.0, Instant::now())
    }
}

/// Returns the surface items of the root layer.
fn surface_items(output: &rui_core::FrameOutput) -> Vec<rui_core::scene::Surface> {
    let mut found = Vec::new();
    for layer in output.scene.layers() {
        for item in &layer.items {
            if let SceneItem::Surface(surface) = item {
                found.push(*surface);
            }
        }
    }
    found
}

#[test]
fn pipeline_emits_surface_in_content_box() {
    let mut harness = Harness::new(surface(SurfaceId(7)));
    let output = harness.frame();
    let surfaces = surface_items(&output);
    assert_eq!(surfaces.len(), 1, "expected one surface item");
    let surface = surfaces[0];
    assert_eq!(surface.id, SurfaceId(7));
    // Content box: 120x80 border box minus 2px border and 10px padding.
    assert_eq!(surface.rect, Rect::new(12.0, 12.0, 96.0, 56.0));
    assert_eq!(surface.opacity, 1.0);
}

#[test]
fn surface_id_change_repaints_without_layout() {
    let id = signal(SurfaceId(1));
    let mut harness = Harness::new(surface(id));
    let first = harness.frame();
    assert_eq!(surface_items(&first)[0].id, SurfaceId(1));
    let computes_after_first = harness.layout.computes.get();
    assert_eq!(computes_after_first, 1);

    id.set(SurfaceId(9));
    let second = harness.frame();
    let surfaces = surface_items(&second);
    assert_eq!(surfaces.len(), 1);
    assert_eq!(surfaces[0].id, SurfaceId(9), "new id is painted");
    assert_eq!(
        harness.layout.computes.get(),
        computes_after_first,
        "a surface id change must not re-run layout"
    );
}

#[test]
fn static_surface_id_needs_no_reactive_binding() {
    let mut harness = Harness::new(surface(SurfaceId(3)));
    let first = harness.frame();
    assert_eq!(surface_items(&first)[0].id, SurfaceId(3));
    // An unchanged frame returns the cached scene without new layout work.
    let computes = harness.layout.computes.get();
    let second = harness.frame();
    assert_eq!(surface_items(&second)[0].id, SurfaceId(3));
    assert_eq!(harness.layout.computes.get(), computes);
}

#[test]
fn request_frame_repaints_without_layout() {
    let mut harness = Harness::new(surface(SurfaceId(5)));
    let first = harness.frame();
    assert_eq!(surface_items(&first).len(), 1);
    assert_eq!(harness.layout.computes.get(), 1);
    assert!(!harness.tree.needs_frame());

    // The application rendered new texture content and asks for a repaint.
    harness.tree.handle().request_frame();
    assert!(
        harness.tree.needs_frame(),
        "request_frame schedules a frame"
    );

    let second = harness.frame();
    assert_eq!(
        surface_items(&second).len(),
        1,
        "the frame re-emits the scene"
    );
    assert_eq!(
        harness.layout.computes.get(),
        1,
        "a frame request must not re-run layout"
    );
    assert!(
        !harness.tree.needs_frame(),
        "the frame consumes the request"
    );
}
