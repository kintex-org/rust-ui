//! Rotating 3D cube rendered into a Viewport.
//!
//! The application shares its wgpu device with the UI renderer through
//! `App::with_gpu_context`, renders the cube into its own texture with a
//! depth test, registers the texture as an external surface, and displays it
//! through a `Viewport`. The cube spins continuously (time arrives as a
//! parameter of [`Cube::render_frame`]) and can be dragged with the pointer.
//!
//! Run with `cargo run -p cube`.

mod renderer;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use renderer::CubeRenderer;
use rui::SurfaceId;
use rui::prelude::*;
use rui::render::WgpuRenderer;
use rui::viewport::{Viewport, ViewportProps};

/// The surface id the cube texture is registered under.
pub const CUBE_SURFACE: SurfaceId = SurfaceId(1);

/// Shared cube state: the renderer, the viewport size, and the drag angles.
///
/// The view handlers record the viewport size and the pointer drag;
/// [`Cube::render_frame`] turns them into GPU work when the app's frame
/// handler runs.
pub struct Cube {
    renderer: RefCell<Option<CubeRenderer>>,
    size: Cell<(u32, u32)>,
    yaw_offset: Cell<f32>,
    pitch_offset: Cell<f32>,
    dragging: Cell<bool>,
    last_pointer: Cell<Point>,
}

impl Default for Cube {
    fn default() -> Self {
        Self {
            renderer: RefCell::new(None),
            size: Cell::new((0, 0)),
            yaw_offset: Cell::new(0.0),
            pitch_offset: Cell::new(0.0),
            dragging: Cell::new(false),
            last_pointer: Cell::new(Point::new(0.0, 0.0)),
        }
    }
}

impl Cube {
    /// Creates an empty cube state.
    ///
    /// # Example
    ///
    /// ```rust
    /// use cube::Cube;
    ///
    /// let cube = Cube::new();
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Renders the cube for `elapsed` and registers the texture.
    ///
    /// Recreates the renderer when the viewport's physical size changed,
    /// renders one depth-tested frame at the current rotation (continuous
    /// spin plus the drag offsets), and registers the color texture under
    /// [`CUBE_SURFACE`]. Does nothing before the first layout reported a
    /// size.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use std::rc::Rc;
    /// use std::time::Duration;
    /// use cube::Cube;
    /// use rui::render::WgpuRenderer;
    ///
    /// let cube = Rc::new(Cube::new());
    /// let mut renderer = WgpuRenderer::new();
    /// cube.render_frame(&mut renderer, Duration::ZERO);
    /// ```
    pub fn render_frame(&self, renderer: &mut WgpuRenderer, elapsed: Duration) {
        let (width, height) = self.size.get();
        if width == 0 || height == 0 {
            return;
        }
        let time = elapsed.as_secs_f32();
        let yaw = self.yaw_offset.get() + time * 0.6;
        let pitch = self.pitch_offset.get() + 0.45;
        let mut slot = self.renderer.borrow_mut();
        let recreate = slot
            .as_ref()
            .is_none_or(|cube| cube.size() != (width, height));
        if recreate {
            *slot = Some(CubeRenderer::new(
                renderer.device(),
                renderer.queue(),
                width,
                height,
            ));
        }
        let Some(cube) = slot.as_mut() else {
            return;
        };
        cube.render(renderer.device(), renderer.queue(), yaw, pitch);
        if let Err(error) = renderer.register_surface(CUBE_SURFACE, cube.texture()) {
            eprintln!("cube: failed to register surface: {error}");
        }
    }

    /// Records the viewport's physical size from a resize event.
    fn record_resize(&self, size: Size, scale: f32) {
        let width = (size.width * scale).round().max(1.0) as u32;
        let height = (size.height * scale).round().max(1.0) as u32;
        self.size.set((width, height));
    }

    /// Starts a pointer drag at `position`.
    fn begin_drag(&self, position: Point) {
        self.dragging.set(true);
        self.last_pointer.set(position);
    }

    /// Updates the drag angles from a pointer move.
    fn drag_to(&self, position: Point) {
        if !self.dragging.get() {
            return;
        }
        let last = self.last_pointer.get();
        self.yaw_offset
            .set(self.yaw_offset.get() + (position.x - last.x) * 0.01);
        self.pitch_offset
            .set((self.pitch_offset.get() + (position.y - last.y) * 0.01).clamp(-1.2, 1.2));
        self.last_pointer.set(position);
    }

    /// Ends the pointer drag.
    fn end_drag(&self) {
        self.dragging.set(false);
    }
}

/// Builds the cube demo view.
///
/// The viewport displays the texture registered under [`CUBE_SURFACE`]; its
/// handlers record resizes and pointer drags into the shared [`Cube`] state.
/// The binary entry point drives [`Cube::render_frame`] from `App::on_frame`.
///
/// # Example
///
/// ```rust
/// use std::rc::Rc;
/// use cube::{Cube, cube_view};
/// use rui::prelude::*;
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(cube_view(Rc::new(Cube::new())));
/// assert!(tree.node(root).is_some());
/// ```
pub fn cube_view(cube: Rc<Cube>) -> impl View {
    let resize_cube = Rc::clone(&cube);
    let press_cube = Rc::clone(&cube);
    let move_cube = Rc::clone(&cube);
    let release_cube = Rc::clone(&cube);
    view! {
        <div class="flex min-h-screen flex-col items-center justify-center gap-6 bg-linear-to-br from-zinc-950 via-zinc-950 to-indigo-950 p-8">
            <div class="flex flex-col items-center gap-1">
                <h1 class="text-2xl font-semibold tracking-tight text-zinc-50">"Rotating Cube"</h1>
                <p class="text-sm text-zinc-400">"Rendered with wgpu into a shared texture"</p>
            </div>
            <Viewport
                surface={CUBE_SURFACE}
                class="h-[400px] w-[400px] overflow-hidden rounded-2xl border border-zinc-700/70 bg-zinc-900 shadow-2xl"
                test_id="cube-viewport"
                on:resize={move |cx: &mut EventCtx<'_>| {
                    if let Some(event) = cx.resize() {
                        resize_cube.record_resize(event.size, event.scale);
                    }
                }}
                on:press={move |cx: &mut EventCtx<'_>| {
                    if let Some(position) = cx.pointer_position() {
                        press_cube.begin_drag(position);
                    }
                    cx.capture_pointer();
                }}
                on:move={move |cx: &mut EventCtx<'_>| {
                    if let Some(position) = cx.pointer_position() {
                        move_cube.drag_to(position);
                    }
                }}
                on:release={move |_cx: &mut EventCtx<'_>| release_cube.end_drag()}
            />
            <span class="rounded-full bg-indigo-500/15 px-3 py-1 text-xs font-medium text-indigo-200">"Drag to rotate"</span>
        </div>
    }
}
