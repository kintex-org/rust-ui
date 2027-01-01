---
title: "Custom drawing"
order: 12
---

# Custom drawing

rust-ui offers three ways for custom content: `Canvas` draws 2D paths and
text into the scene, `Surface` lets the application paint a wgpu texture via
a registration callback, and `Viewport` shows a texture that the
application itself rendered and registered with the shared wgpu device.
`App::on_frame` drives continuous custom rendering.

## Canvas

`Canvas` mounts a canvas node; the frame pipeline calls the draw closure
`Fn(&mut CanvasContext, Size)` after the layout with the content size. The
context draws paths (`begin_path`, `move_to`,
`line_to`, `quad_to`, `cubic_to`, `close_path`) with fill and
stroke state (`set_fill`, `set_stroke(color, width)`, `set_line_cap`,
`set_line_join`, `fill`, `stroke`, `fill_and_stroke`) and text
(`fill_text(text, origin, TextStyle)`). The commands become scene paths
and glyph runs that are clipped (including `rounded-*`) and
transformed like other content.

Signals that the closure reads are tracked: if one changes, only the
canvas is redrawn, without layout. Without a signal or size change the
closure does not run again.

```rust
use rui::prelude::*;
use rui::canvas::{Canvas, CanvasContext, CanvasProps};
use rui::Rgba;

fn main() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <Canvas
            draw={|ctx: &mut CanvasContext, size| {
                ctx.set_fill(Rgba::new(0.2, 0.4, 0.8, 1.0));
                ctx.begin_path();
                ctx.move_to(Point::new(0.0, 0.0));
                ctx.line_to(Point::new(size.width, 0.0));
                ctx.line_to(Point::new(size.width / 2.0, size.height));
                ctx.close_path();
                ctx.fill();
                ctx.fill_text(
                    "Hello",
                    Point::new(12.0, 24.0),
                    rui::TextStyle::new(14.0, Rgba::new(0.0, 0.0, 0.0, 1.0)),
                );
            }}
            class="h-40 w-60 rounded-lg bg-background"
            test_id="shape"
        />
    });
    assert!(tree.node(root).is_some());
}
```

## Surface

`Surface` shows a texture managed by the renderer that is painted by a
paint function `FnMut(&mut SurfacePaintCx) -> Result<(), String>`. The
renderer creates the target texture in the physical size of the element
and calls the function before the UI pass when the surface is first
needed, the physical element size changes, a signal read in the
function changes, or `request_surface_repaint(id)` is called. Errors and
panics from the function are caught; the registration remains for the
next attempt. The registration is released when the mount owner is
disposed (e.g. by `Show`).

`SurfacePaintCx` provides `device`, `queue`, `encoder`, `target`, `format`,
`width` and `height`. The `SurfaceId` is statically bound to the
registration; to switch the displayed texture you use `Viewport` with a
reactive `surface` prop.

```rust,no_run
use rui::gpu as wgpu;
use rui::prelude::*;
use rui::surface::{Surface, SurfacePaintCx, SurfaceProps};
use rui::test::HeadlessApp;

fn main() -> Result<(), rui::test::TestError> {
    let mut app = HeadlessApp::new(Size::new(200.0, 200.0), 1.0, view! {
        <Surface
            surface={rui::SurfaceId(1)}
            class="h-24 w-24"
            paint={|cx: &mut SurfacePaintCx<'_>| {
                let _pass = cx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("surface"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: cx.target,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::RED),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                Ok(())
            }}
        />
    })?;
    let image = app.screenshot()?;
    assert_eq!((image.width, image.height), (200, 200));
    Ok(())
}
```

Registration can also happen directly via
`rui::render::surface_paint::register_surface_paint(id, paint, on_change)`;
an id is either paint-managed or set manually via
`WgpuRenderer::register_surface`, not both.

## Image streams

For video and other streams of large images, show each frame with
`ImageSrc::from(Arc<Image>)`. Two calls on the thread that decodes the frames
keep the UI thread free:

- `Image::new_opaque` promises that no pixel is translucent, so the pixels need
  no conversion.
- `ImageUploader::prepare` copies the pixels into upload memory. Without it, the
  renderer copies them on the UI thread when it draws the image.

Get the uploader from the renderer in `on_frame` and call `prepare` before you
hand the image to the UI:

```rust,no_run
use std::sync::Arc;

use rui::app::App;
use rui::prelude::*;
use rui::scene::Image;

fn main() -> Result<(), rui::PlatformError> {
    let (sender, images) = std::sync::mpsc::sync_channel(1);
    let mut decoder = None;
    App::window("Video", Size::new(640.0, 360.0))
        .on_frame(move |renderer, handle, _elapsed| {
            decoder.get_or_insert_with(|| {
                let uploader = renderer.image_uploader();
                let sender = sender.clone();
                std::thread::spawn(move || {
                    loop {
                        // Decode the next frame here.
                        let pixels = vec![255; 1920 * 1080 * 4];
                        let image = Arc::new(Image::new_opaque(1920, 1080, pixels));
                        uploader.prepare(&image);
                        if sender.send(image).is_err() {
                            break;
                        }
                    }
                })
            });
            if let Ok(image) = images.try_recv() {
                // Store `image` in the signal that the `ImageSrc` reads.
                let _ = image;
            }
            handle.request_frame();
        })
        .run(|| view! { <div class="size-full" /> })
}
```

`prepare` returns false when it did nothing, for example for images below
256 KiB or when several prepared images already wait. The image still renders
correctly.

## Viewport

`Viewport` shows a texture that was created with the same wgpu device and
registered via `WgpuRenderer::register_surface(SurfaceId, Arc<wgpu::Texture>)`.
The texture must have `TEXTURE_BINDING` in its usage flags, use a
filterable format, and be a single-sampled 2D texture with one array layer;
the renderer holds it until it is replaced or
`remove_surface` is called. Colors are written as premultiplied sRGB (color
channels already multiplied by alpha), because the image pipeline samples the
texture directly. For sRGB texture formats the non-sRGB format must be listed
in the texture's `view_formats`, or the non-sRGB format is used directly.
The application must submit its rendering to the shared queue before the
UI frame; wgpu executes submissions in order. Upon new texture content
the application calls `TreeHandle::request_frame` (or
`EventCtx::request_frame`), so that the scene is redrawn without new
layout.

`on:resize` runs at the first layout and when the logical content size, the
border-box size, or the scale factor changes; the handler reads content size
and scale via `EventCtx::resize()` and the border box from the node's
published bounds. Pointer events are delivered through the normal
capture/bubble phases; `EventCtx::capture_pointer()` keeps
move/release events even outside the bounds (e.g. for camera dragging).
Supported events are `on:press`, `release`, `click`, `double-click`,
`pointer-enter`, `pointer-leave`, `move`, `drag-start`, `drag`,
`drag-end`, `scroll`, `key-down`, `key-up`, `focus`, `blur` and
`resize`.

```rust,no_run
use rui::app::App;
use rui::prelude::*;
use rui::render::{GpuContext, WgpuRenderer};
use rui::viewport::{Viewport, ViewportProps};

const SCENE: rui::SurfaceId = rui::SurfaceId(1);

fn main() -> Result<(), rui::PlatformError> {
    let context = GpuContext::new()
        .map_err(|error| rui::PlatformError::Other(error.to_string()))?;
    App::window("Viewport", Size::new(400.0, 400.0))
        .with_gpu_context(context)
        .on_frame(|renderer: &mut WgpuRenderer, handle, _elapsed| {
            // Render your own scene with renderer.device()/renderer.queue(),
            // then call renderer.register_surface(SCENE, texture) and
            // request the next frame:
            let _ = renderer;
            handle.request_frame();
        })
        .run(|| {
            view! {
                <Viewport
                    surface={SCENE}
                    class="h-64 w-64 rounded-lg border border-border"
                    on:resize={|cx: &mut EventCtx<'_>| {
                        let _ = cx.resize();
                    }}
                    on:press={|cx: &mut EventCtx<'_>| cx.capture_pointer()}
                />
            }
        })
}
```

A complete, runnable example is [fixtures/cube](https://github.com/kintex-org/rust-ui/blob/main/fixtures/cube/src/lib.rs)
with the entry point [fixtures/cube/src/main.rs](https://github.com/kintex-org/rust-ui/blob/main/fixtures/cube/src/main.rs):
`main` opens a `GpuContext`, passes it to `App` with `with_gpu_context`
and calls `Cube::render_frame` in `on_frame`, which uses
`renderer.device()`/`renderer.queue()` to render a cube with depth test
into its own texture and registers it under `CUBE_SURFACE`; afterwards it
requests the next frame with `handle.request_frame()`. The view shows
`<Viewport surface={CUBE_SURFACE} ...>` and records size as well as
drag movements in event handlers (`on:resize`, `on:press` with
`cx.capture_pointer()`, `on:move`, `on:release`). The frame handler runs
after the UI frame; a newly registered texture appears from the next
frame on.

## App::on_frame

`App::on_frame` registers a handler
`FnMut(&mut WgpuRenderer, &TreeHandle, Duration)` that runs after every
drawn frame with the time elapsed since the app start. In the handler you
render with the renderer or the shared `GpuContext`, register the
texture and request the next frame with `TreeHandle::request_frame`
(otherwise the app sleeps when inactive). `App` only draws when the tree
requests work; that keeps an idle window still.
