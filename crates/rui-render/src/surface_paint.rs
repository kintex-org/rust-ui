//! Surface paint registry for application-rendered textures.
//!
//! A `Surface` component mounts a node that knows only a `SurfaceId`. The
//! paint function behind that id lives in this thread-local registry, which
//! the renderer queries at `SceneItem::Surface` before the UI pass: it paints
//! into a renderer-owned texture at the element's physical size and registers
//! that texture for display. Window rendering and headless capture share this
//! path, so neither needs extra wiring. The painted texture is displayed
//! through the image pipeline, so paint functions must produce **premultiplied**
//! sRGB values (blend with `One` / `OneMinusSrcAlpha` or write color channels
//! already multiplied by alpha).
//!
//! The paint function runs inside a signal observer (`SignalObserver` from
//! `rui_core::reactive`): signals it reads are
//! tracked, and a change marks the surface dirty and runs the `on_change`
//! callback given at registration (typically to request a frame). A surface
//! repaints only when its size changed, a tracked signal changed, or
//! `request_surface_repaint` was called. Panics and errors in the paint
//! function are caught, reported, and leave the registration active, so the
//! next trigger retries.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use rui_core::geom::Rect;
use rui_core::reactive::SignalObserver;
use rui_core::scene::{Layer, Scene, SceneItem, SurfaceId};

use crate::wgpu;

/// The paint function signature for a registered surface.
///
/// Returns `Err` to report a failure without panicking; the renderer keeps
/// the previous texture and retries on the next trigger.
pub type SurfacePaintFn =
    dyn for<'a, 'b> FnMut(&'a mut SurfacePaintCx<'b>) -> Result<(), String> + 'static;

/// The context a surface paint function receives.
///
/// The renderer creates the encoder and the target view; the function records
/// its commands into the encoder, and the renderer submits it after the
/// function returns. `width` and `height` are the physical pixel size of the
/// target texture.
pub struct SurfacePaintCx<'a> {
    /// The shared wgpu device.
    pub device: &'a wgpu::Device,
    /// The shared wgpu queue.
    pub queue: &'a wgpu::Queue,
    /// The encoder to record commands into.
    pub encoder: &'a mut wgpu::CommandEncoder,
    /// The target texture view to render into.
    pub target: &'a wgpu::TextureView,
    /// The format of the target texture.
    pub format: wgpu::TextureFormat,
    /// Target width in physical pixels, clamped to the device texture limit
    /// when the element's physical size is larger.
    pub width: u32,
    /// Target height in physical pixels, clamped like [`Self::width`].
    pub height: u32,
}

struct PaintEntry {
    paint: RefCell<Box<SurfacePaintFn>>,
    observer: SignalObserver,
    dirty: Rc<Cell<bool>>,
}

thread_local! {
    static PAINT_REGISTRY: RefCell<HashMap<SurfaceId, PaintEntry>> =
        RefCell::new(HashMap::new());
}

/// Registers a paint function for a surface id on the UI thread.
///
/// The renderer invokes the function before the UI pass whenever the surface
/// needs a repaint: on first use, when the physical element size changes,
/// when a signal read inside the function changes, or after
/// `request_surface_repaint`. `on_change` runs synchronously when a tracked
/// signal changes; typical implementations mark the surface dirty and request
/// a frame. Registering the same id again replaces the previous entry.
///
/// An id is either paint-managed or registered manually through
/// `WgpuRenderer::register_surface`, not both.
///
/// # Example
///
/// ```rust
/// use rui_core::scene::SurfaceId;
/// use rui_render::surface_paint::{SurfacePaintCx, is_registered, register_surface_paint, unregister_surface_paint};
///
/// let id = SurfaceId(1);
/// register_surface_paint(
///     id,
///     |cx: &mut SurfacePaintCx<'_>| {
///         let _ = (cx.width, cx.height, cx.format);
///         Ok(())
///     },
///     || {},
/// );
/// assert!(is_registered(id));
/// assert!(unregister_surface_paint(id));
/// ```
pub fn register_surface_paint(
    id: SurfaceId,
    paint: impl for<'a, 'b> FnMut(&'a mut SurfacePaintCx<'b>) -> Result<(), String> + 'static,
    on_change: impl Fn() + 'static,
) {
    PAINT_REGISTRY.with(|registry| {
        let dirty = Rc::new(Cell::new(true));
        let trigger = Rc::clone(&dirty);
        let observer = SignalObserver::new(move || {
            trigger.set(true);
            on_change();
        });
        registry.borrow_mut().insert(
            id,
            PaintEntry {
                paint: RefCell::new(Box::new(paint)),
                observer,
                dirty,
            },
        );
    });
}

/// Removes the paint function registered for `id`.
///
/// Returns `true` when an entry was removed. The renderer frees the painted
/// texture on its next frame.
///
/// # Example
///
/// ```rust
/// use rui_core::scene::SurfaceId;
/// use rui_render::surface_paint::{register_surface_paint, unregister_surface_paint};
///
/// let id = SurfaceId(2);
/// register_surface_paint(id, |_cx| Ok(()), || {});
/// assert!(unregister_surface_paint(id));
/// assert!(!unregister_surface_paint(id));
/// ```
pub fn unregister_surface_paint(id: SurfaceId) -> bool {
    PAINT_REGISTRY.with(|registry| registry.borrow_mut().remove(&id).is_some())
}

/// Marks a registered surface for repaint on the renderer's next frame.
///
/// No-op when no paint function is registered for `id`. This is the explicit
/// repaint trigger; signal changes inside the paint function also mark the
/// surface dirty through the registration's `on_change` callback.
///
/// # Example
///
/// ```rust
/// use rui_core::scene::SurfaceId;
/// use rui_render::surface_paint::{register_surface_paint, request_surface_repaint, unregister_surface_paint};
///
/// let id = SurfaceId(3);
/// register_surface_paint(id, |_cx| Ok(()), || {});
/// request_surface_repaint(id);
/// unregister_surface_paint(id);
/// ```
pub fn request_surface_repaint(id: SurfaceId) {
    PAINT_REGISTRY.with(|registry| {
        if let Some(entry) = registry.borrow().get(&id) {
            entry.dirty.set(true);
        }
    });
}

/// Returns whether a paint function is registered for `id`.
///
/// # Example
///
/// ```rust
/// use rui_core::scene::SurfaceId;
/// use rui_render::surface_paint::is_registered;
///
/// assert!(!is_registered(SurfaceId(99)));
/// ```
pub fn is_registered(id: SurfaceId) -> bool {
    PAINT_REGISTRY.with(|registry| registry.borrow().contains_key(&id))
}

/// What a frame needs to know about a scene before the damage is computed.
#[derive(Default)]
pub(crate) struct SceneContents {
    /// Surface items with their logical rects.
    pub(crate) surfaces: Vec<(SurfaceId, Rect)>,
    /// Whether an item blurs what lies behind it.
    pub(crate) backdrop_blur: bool,
}

impl SceneContents {
    pub(crate) fn of(scene: &Scene) -> Self {
        let mut contents = Self::default();
        for layer in scene.layers() {
            contents.add_layer(layer);
        }
        contents
    }

    fn add_layer(&mut self, layer: &Layer) {
        for item in &layer.items {
            match item {
                SceneItem::Surface(surface) => self.surfaces.push((surface.id, surface.rect)),
                SceneItem::Blur(blur) if blur.backdrop => self.backdrop_blur = true,
                SceneItem::Layer(child) => self.add_layer(child),
                _ => {}
            }
        }
    }
}

/// Takes the pending repaint request for `id`, returning whether one was set.
///
/// A fresh registration starts with a pending request so the first frame
/// paints.
pub(crate) fn take_repaint_request(id: SurfaceId) -> bool {
    PAINT_REGISTRY.with(|registry| {
        registry
            .borrow()
            .get(&id)
            .is_some_and(|entry| entry.dirty.replace(false))
    })
}

/// Invokes the registered paint function for `id` inside its signal observer.
///
/// Returns `None` when no function is registered. Panics in the function are
/// caught and returned as `Err`, so a panicking paint function neither takes
/// down the renderer nor locks the registration; the next trigger retries.
///
/// Do not register or unregister surfaces from inside a paint function; the
/// registry is borrowed while the function runs.
pub(crate) fn paint_surface(
    id: SurfaceId,
    cx: &mut SurfacePaintCx<'_>,
) -> Option<Result<(), String>> {
    PAINT_REGISTRY.with(|registry| {
        let registry = registry.borrow();
        let entry = registry.get(&id)?;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            entry.observer.run(|| {
                let mut paint = entry.paint.borrow_mut();
                paint(cx)
            })
        }));
        Some(match result {
            Ok(result) => result,
            Err(payload) => Err(panic_message(payload)),
        })
    })
}

fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_string()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        String::from("surface paint panicked")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_and_unregister() {
        let id = SurfaceId(101);
        assert!(!is_registered(id));
        register_surface_paint(id, |_cx| Ok(()), || {});
        assert!(is_registered(id));
        assert!(unregister_surface_paint(id));
        assert!(!is_registered(id));
        assert!(!unregister_surface_paint(id));
    }

    #[test]
    fn fresh_registration_requests_first_paint() {
        let id = SurfaceId(102);
        register_surface_paint(id, |_cx| Ok(()), || {});
        assert!(take_repaint_request(id), "first paint is requested");
        assert!(!take_repaint_request(id), "request is consumed");
        request_surface_repaint(id);
        assert!(take_repaint_request(id), "explicit request marks dirty");
        unregister_surface_paint(id);
        assert!(!take_repaint_request(id));
    }

    #[test]
    fn untracked_signal_change_does_not_run_on_change() {
        let id = SurfaceId(103);
        let count = rui_core::reactive::signal(0);
        let fires = Rc::new(Cell::new(0));
        let seen = Rc::clone(&fires);
        register_surface_paint(
            id,
            move |_cx| {
                let _ = count.get();
                Ok(())
            },
            move || seen.set(seen.get() + 1),
        );
        // The paint function has not run yet, so nothing is tracked.
        count.set(1);
        assert_eq!(fires.get(), 0);
        unregister_surface_paint(id);
    }
}
