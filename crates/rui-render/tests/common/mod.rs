//! Shared helpers for headless renderer tests.

#![allow(dead_code)]

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};

use rui_core::geom::{Corners, Insets, Point, Rect};
use rui_core::scene::{Brush, Gradient, GradientStop, Image, Layer, LayerId, Quad, Scene};
use rui_core::traits::{
    FontId, GlyphBitmap, GlyphRasterRequest, ParagraphStyle, RenderError, TextEditor, TextError,
    TextLayout, TextSpan, TextSystem,
};
use rui_render::{GpuContext, ImageLoadingMode, WgpuRenderer};
use rui_style::Rgba;

/// Whether a missing GPU adapter must fail instead of skipping.
///
/// Set `RUI_REQUIRE_GPU=1` (any non-empty value other than `0`) or run under CI
/// (the `CI` environment variable is set) to require an adapter.
pub fn gpu_required() -> bool {
    if let Ok(value) = std::env::var("RUI_REQUIRE_GPU")
        && !value.is_empty()
        && value != "0"
    {
        return true;
    }
    std::env::var_os("CI").is_some()
}

// lavapipe can crash in the Vulkan loader when independent headless renderers
// create devices and pipelines concurrently. Share one device per test binary
// and serialize renderer construction; tests and rendering still run in parallel.
static RENDERER_INIT: Mutex<()> = Mutex::new(());
static SHARED_GPU_CONTEXT: OnceLock<Result<GpuContext, String>> = OnceLock::new();

fn shared_gpu_context() -> Result<GpuContext, String> {
    SHARED_GPU_CONTEXT
        .get_or_init(|| GpuContext::new().map_err(|error| error.to_string()))
        .clone()
}

/// Serializes independent renderer setup with the shared test renderers.
pub fn renderer_init_guard() -> std::sync::MutexGuard<'static, ()> {
    RENDERER_INIT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Returns a renderer, or `None` with a clear message when no adapter exists.
///
/// Fails the test when [`gpu_required`] is true.
pub fn renderer() -> Option<WgpuRenderer> {
    let _guard = renderer_init_guard();
    let result = shared_gpu_context().map(WgpuRenderer::with_context);
    match result {
        Ok(mut renderer) => {
            renderer.set_image_loading_mode(ImageLoadingMode::Sync);
            Some(renderer)
        }
        Err(error) => {
            if gpu_required() {
                panic!("GPU adapter required but unavailable: {error}");
            }
            eprintln!("skipping headless renderer test: no GPU adapter ({error})");
            None
        }
    }
}

/// Returns a renderer with asynchronous image loading for worker tests.
pub fn async_renderer() -> Option<WgpuRenderer> {
    renderer().map(|mut renderer| {
        renderer.set_image_loading_mode(ImageLoadingMode::Async);
        renderer
    })
}

/// Read one RGBA pixel from an image.
pub fn pixel(image: &Image, x: u32, y: u32) -> [u8; 4] {
    assert!(
        x < image.width && y < image.height,
        "pixel ({x}, {y}) out of bounds"
    );
    let offset = ((y * image.width + x) * 4) as usize;
    [
        image.data[offset],
        image.data[offset + 1],
        image.data[offset + 2],
        image.data[offset + 3],
    ]
}

/// Asserts that each channel of `actual` is within `tolerance` of `expected`.
pub fn assert_pixel(actual: [u8; 4], expected: [u8; 4], tolerance: i32, label: &str) {
    for channel in 0..4 {
        let delta = i32::from(actual[channel]) - i32::from(expected[channel]);
        assert!(
            delta.abs() <= tolerance,
            "{label}: channel {channel} actual {actual:?} expected {expected:?} (tolerance {tolerance})"
        );
    }
}

/// Solid color quad.
pub fn quad(x: f32, y: f32, w: f32, h: f32, color: Rgba) -> Quad {
    Quad {
        rect: Rect::new(x, y, w, h),
        radii: Corners::ZERO,
        fill: Brush::Solid(color),
        border: None,
    }
}

/// Solid rounded quad.
pub fn rounded_quad(x: f32, y: f32, w: f32, h: f32, radii: Corners, color: Rgba) -> Quad {
    Quad {
        rect: Rect::new(x, y, w, h),
        radii,
        fill: Brush::Solid(color),
        border: None,
    }
}

/// Scene with a single layer holding the given items.
pub fn scene(items: Vec<rui_core::scene::SceneItem>) -> Scene {
    let mut layer = Layer::new(LayerId::ROOT);
    layer.items = items.into();
    let mut scene = Scene::new();
    scene.push_layer(layer);
    scene
}

/// Layer whose items cover the whole target in `color`.
pub fn background_layer(id: u64, width: f32, height: f32, color: Rgba) -> Layer {
    let mut layer = Layer::new(LayerId(id));
    layer.items.push(rui_core::scene::SceneItem::Quad(quad(
        0.0, 0.0, width, height, color,
    )));
    layer
}

/// Horizontal two-stop gradient starting at `x` and ending at `x + width`.
pub fn horizontal_gradient(x: f32, y: f32, width: f32, height: f32, from: Rgba, to: Rgba) -> Quad {
    Quad {
        rect: Rect::new(x, y, width, height),
        radii: Corners::ZERO,
        fill: Brush::LinearGradient(Gradient {
            start: Point::new(x, y),
            end: Point::new(x + width, y),
            stops: vec![
                GradientStop {
                    offset: 0.0,
                    color: from,
                },
                GradientStop {
                    offset: 1.0,
                    color: to,
                },
            ],
        }),
        border: None,
    }
}

/// Border helper.
pub fn border(widths: Insets, color: Rgba) -> rui_core::scene::Border {
    rui_core::scene::Border { widths, color }
}

/// Raster call recorded by the dummy text system.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RasterCall {
    pub font: FontId,
    pub size_px: f32,
    pub glyph_id: u32,
    pub subpixel_x: f32,
}

/// Text system stub returning pre-registered bitmaps and recording requests.
pub struct DummyText {
    pub templates: HashMap<u32, GlyphBitmap>,
    pub requests: Vec<RasterCall>,
}

impl DummyText {
    pub fn new() -> Self {
        Self {
            templates: HashMap::new(),
            requests: Vec::new(),
        }
    }

    pub fn with_glyph(mut self, glyph_id: u32, bitmap: GlyphBitmap) -> Self {
        self.templates.insert(glyph_id, bitmap);
        self
    }
}

impl Default for DummyText {
    fn default() -> Self {
        Self::new()
    }
}

impl TextSystem for DummyText {
    fn register_font(&mut self, _name: &str, _data: Vec<u8>) -> Result<FontId, TextError> {
        Ok(FontId(0))
    }

    fn layout(
        &mut self,
        _spans: &[TextSpan],
        _paragraph: &ParagraphStyle,
        _max_width: Option<f32>,
        _scale: f32,
    ) -> Result<Rc<dyn TextLayout>, TextError> {
        Err(TextError::Unsupported(String::from(
            "layout is not implemented by the renderer test stub",
        )))
    }

    fn rasterize_glyph(&mut self, request: &GlyphRasterRequest<'_>) -> Option<GlyphBitmap> {
        self.requests.push(RasterCall {
            font: request.font,
            size_px: request.size_px,
            glyph_id: request.glyph_id,
            subpixel_x: request.subpixel_x,
        });
        self.templates.get(&request.glyph_id).cloned()
    }

    fn create_editor(&mut self) -> Box<dyn TextEditor> {
        unimplemented!("text editors are not used by renderer tests")
    }
}

/// Asserts that a captured image renders without a renderer error.
pub fn expect_ok<T>(result: Result<T, RenderError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("renderer returned an error: {error}"),
    }
}
