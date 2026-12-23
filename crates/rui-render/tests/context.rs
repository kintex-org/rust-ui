//! Context and device-limit tests for the renderer.

mod common;

use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Wake, Waker};
use std::thread;

use common::{DummyText, assert_pixel, expect_ok, gpu_required, pixel, quad, scene};
use rui_core::geom::Size;
use rui_core::scene::SceneItem;
use rui_core::traits::Renderer;
use rui_render::wgpu;
use rui_render::{GpuContext, WgpuRenderer};
use rui_style::Rgba;

const RED: Rgba = Rgba::new(1.0, 0.0, 0.0, 1.0);
const OPAQUE_RED: [u8; 4] = [255, 0, 0, 255];

fn block_on<F: Future>(future: F) -> F::Output {
    struct ThreadWaker(thread::Thread);
    impl Wake for ThreadWaker {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
        fn wake_by_ref(self: &Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut cx = TaskContext::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(output) => return output,
            Poll::Pending => thread::park(),
        }
    }
}

#[test]
fn from_parts_keeps_instance_adapter_and_device_limits() {
    let _guard = common::renderer_init_guard();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = match block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::default(),
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    })) {
        Ok(adapter) => adapter,
        Err(error) => {
            if gpu_required() {
                panic!("GPU adapter required but unavailable: {error}");
            }
            eprintln!("skipping context test: no GPU adapter ({error})");
            return;
        }
    };
    let required_limits = adapter.limits();
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("rui-render from_parts test"),
        required_features: wgpu::Features::empty(),
        required_limits,
        ..Default::default()
    }))
    .expect("device request on the test adapter succeeds");

    let context = GpuContext::from_parts(instance, adapter, device, queue);
    let max = context.device().limits().max_texture_dimension_2d;
    assert_eq!(max, context.adapter().limits().max_texture_dimension_2d);

    let mut renderer = WgpuRenderer::with_context(context);
    assert_eq!(renderer.device().limits().max_texture_dimension_2d, max);
    let mut text = DummyText::new();
    let image = expect_ok(Renderer::capture(
        &mut renderer,
        &scene(vec![SceneItem::Quad(quad(0.0, 0.0, 8.0, 8.0, RED))]),
        Size::new(8.0, 8.0),
        1.0,
        &mut text,
    ));
    assert_pixel(
        pixel(&image, 4, 4),
        OPAQUE_RED,
        0,
        "renderer on shared context",
    );
}

#[test]
fn new_context_requests_the_adapter_limits() {
    let Some(renderer) = common::renderer() else {
        return;
    };
    assert_eq!(
        renderer
            .context()
            .device()
            .limits()
            .max_texture_dimension_2d,
        renderer
            .context()
            .adapter()
            .limits()
            .max_texture_dimension_2d
    );
}

#[test]
fn device_destroy_sets_lost_flag_and_render_returns_device_lost() {
    let _guard = common::renderer_init_guard();
    let context = match GpuContext::new() {
        Ok(context) => context,
        Err(error) => {
            if gpu_required() {
                panic!("GPU adapter required but unavailable: {error}");
            }
            eprintln!("skipping device-lost test: no GPU adapter ({error})");
            return;
        }
    };
    assert!(!context.is_device_lost(), "device starts healthy");
    assert!(context.owns_device(), "GpuContext::new owns the device");

    let mut renderer = WgpuRenderer::with_context(context.clone());
    assert!(!renderer.is_device_lost());
    assert!(renderer.owns_device());

    // Destroying the device triggers wgpu's device-lost callback, which sets
    // the shared flag. Poll so the callback has fired before we assert.
    context.device().destroy();
    let _ = context.device().poll(wgpu::PollType::wait_indefinitely());

    assert!(context.is_device_lost(), "destroy sets the lost flag");
    assert!(renderer.is_device_lost(), "renderer sees the lost flag");

    // Rendering on a lost device returns DeviceLost instead of panicking.
    let mut text = DummyText::new();
    let result = Renderer::capture(
        &mut renderer,
        &scene(vec![SceneItem::Quad(quad(0.0, 0.0, 8.0, 8.0, RED))]),
        Size::new(8.0, 8.0),
        1.0,
        &mut text,
    );
    assert!(
        matches!(result, Err(rui_core::traits::RenderError::DeviceLost)),
        "capture on a lost device returns DeviceLost, got {result:?}"
    );
}

#[test]
fn from_parts_context_reports_owns_device_false() {
    let _guard = common::renderer_init_guard();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = match block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::default(),
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    })) {
        Ok(adapter) => adapter,
        Err(error) => {
            if gpu_required() {
                panic!("GPU adapter required but unavailable: {error}");
            }
            eprintln!("skipping from_parts owns_device test: no GPU adapter ({error})");
            return;
        }
    };
    let required_limits = adapter.limits();
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("rui-render from_parts owns_device test"),
        required_features: wgpu::Features::empty(),
        required_limits,
        ..Default::default()
    }))
    .expect("device request on the test adapter succeeds");

    let context = GpuContext::from_parts(instance, adapter, device, queue);
    assert!(
        !context.owns_device(),
        "from_parts wraps an application-owned device"
    );
    assert!(!context.is_device_lost());
}
