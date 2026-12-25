//! Keeps the last picture of a window so that a frame with a small change
//! draws only that change.
//!
//! The textures of a surface rotate, and what an acquired one holds is not
//! defined. A partial frame therefore draws into a texture the renderer owns
//! and then copies the whole picture to the surface. That copy only pays off
//! while the changes stay small, so [`WindowHistory`] decides per frame.

use std::collections::HashMap;

use rui_core::hash::FastSet;
use rui_core::scene::{Scene, SurfaceId};
use wgpu::{
    BindGroup, Device, RenderPass, RenderPipeline, TextureDescriptor, TextureDimension,
    TextureFormat, TextureUsages, TextureView, TextureViewDescriptor,
};

use crate::context::OFFSCREEN_FORMAT;
use crate::damage::{Damage, scene_damage};

/// Largest share of the window, in percent, a partial frame may redraw.
const MAX_DAMAGE_PERCENT: u64 = 50;

/// Small changes in a row before the picture is kept. A single one, such as a
/// hover, is drawn directly and pays for no copy.
const FRAMES_BEFORE_KEEPING: u32 = 2;

/// How the next frame of a window is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Redraw {
    /// Everything, straight into the target.
    Direct,
    /// Everything into the kept picture, which is then copied to the target.
    Keep,
    /// Only the damage into the kept picture, which is then copied.
    Partial(Damage),
}

/// Everything besides the scene that decides how a frame looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FrameInputs {
    pub(crate) width_px: u32,
    pub(crate) height_px: u32,
    pub(crate) scale: f32,
    /// Version of the image availability; an image can finish loading or be
    /// evicted without a change to the scene. Counted before planning, not
    /// hashed from the planned images.
    pub(crate) images: u64,
    /// Version summary of the surfaces in the scene. A painted surface bumps
    /// its version when it repaints, is resized, or is removed. Manually
    /// registered textures cannot be compared by the renderer and damage
    /// their own bounds every frame instead.
    pub(crate) surfaces: u64,
}

/// What the renderer remembers about the frames of one window.
#[derive(Default)]
pub(crate) struct WindowHistory {
    last: Option<(Scene, FrameInputs)>,
    small_changes: u32,
    picture: Option<Picture>,
}

impl WindowHistory {
    /// Decides how to draw `scene` and says whether little changed. The answer
    /// holds for the frame drawn next; call [`WindowHistory::drawn`] once it is.
    pub(crate) fn plan(
        &self,
        scene: &Scene,
        inputs: FrameInputs,
        manual: &FastSet<SurfaceId>,
    ) -> (Redraw, bool) {
        let Some(damage) = self.damage(scene, inputs, manual) else {
            return (Redraw::Direct, false);
        };
        let redraw = if self.picture.is_some() {
            Redraw::Partial(damage)
        } else if self.small_changes + 1 >= FRAMES_BEFORE_KEEPING {
            Redraw::Keep
        } else {
            Redraw::Direct
        };
        (redraw, true)
    }

    /// Damage since the last frame, or `None` when it is large or unknown.
    fn damage(
        &self,
        scene: &Scene,
        inputs: FrameInputs,
        manual: &FastSet<SurfaceId>,
    ) -> Option<Damage> {
        let (last_scene, last_inputs) = self.last.as_ref()?;
        if *last_inputs != inputs {
            return None;
        }
        let (width, height) = (inputs.width_px, inputs.height_px);
        let damage = scene_damage(last_scene, scene, width, height, inputs.scale, manual)?;
        let limit = u64::from(width) * u64::from(height) * MAX_DAMAGE_PERCENT / 100;
        (damage.area() <= limit).then_some(damage)
    }

    /// Records that `scene` was drawn the way [`WindowHistory::plan`] said.
    pub(crate) fn drawn(
        &mut self,
        scene: &Scene,
        inputs: FrameInputs,
        redraw: &Redraw,
        small_change: bool,
    ) {
        if *redraw == Redraw::Direct {
            self.small_changes = if small_change {
                self.small_changes + 1
            } else {
                0
            };
            // The picture no longer shows the last frame.
            self.picture = None;
        }
        self.last = Some((scene.clone(), inputs));
    }

    pub(crate) fn set_picture(&mut self, picture: Picture) {
        self.picture = Some(picture);
    }

    pub(crate) fn picture(&self) -> Option<&Picture> {
        self.picture.as_ref()
    }
}

/// The kept picture of a window.
pub(crate) struct Picture {
    pub(crate) texture: wgpu::Texture,
    pub(crate) view: TextureView,
    source: BindGroup,
}

/// Pipelines that clear damaged rectangles and copy the kept picture.
pub(crate) struct RetainedPipelines {
    module: wgpu::ShaderModule,
    source_layout: wgpu::BindGroupLayout,
    clear: RenderPipeline,
    copy: HashMap<TextureFormat, RenderPipeline>,
}

const WGSL: &str = r#"
@group(0) @binding(0) var picture: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    // One triangle that covers the whole target.
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_clear() -> @location(0) vec4<f32> {
    return vec4<f32>(0.0);
}

@fragment
fn fs_copy(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(picture, vec2<i32>(position.xy), 0);
}
"#;

impl RetainedPipelines {
    pub(crate) fn new(device: &Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rui retained"),
            source: wgpu::ShaderSource::Wgsl(WGSL.into()),
        });
        let source_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rui-render kept picture layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let clear = pipeline(device, &module, None, OFFSCREEN_FORMAT, "fs_clear");
        Self {
            module,
            source_layout,
            clear,
            copy: HashMap::new(),
        }
    }

    /// Creates the copy pipeline for a target format on first use.
    pub(crate) fn ensure_copy(&mut self, device: &Device, format: TextureFormat) {
        let (module, layout) = (&self.module, &self.source_layout);
        self.copy
            .entry(format)
            .or_insert_with(|| pipeline(device, module, Some(layout), format, "fs_copy"));
    }

    /// Creates a texture that keeps the picture of a window.
    pub(crate) fn create_picture(&self, device: &Device, width: u32, height: u32) -> Picture {
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("rui-render kept picture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: OFFSCREEN_FORMAT,
            usage: TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&TextureViewDescriptor::default());
        let source = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rui-render kept picture"),
            layout: &self.source_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        Picture {
            texture,
            view,
            source,
        }
    }

    /// Makes the rectangles transparent, like the clear of a full frame.
    pub(crate) fn clear(&self, pass: &mut RenderPass<'_>, rects: &[[u32; 4]]) {
        pass.set_pipeline(&self.clear);
        for rect in rects {
            pass.set_scissor_rect(rect[0], rect[1], rect[2], rect[3]);
            pass.draw(0..3, 0..1);
        }
    }

    /// Copies the picture pixel by pixel into a target of the same size.
    pub(crate) fn copy(&self, pass: &mut RenderPass<'_>, picture: &Picture, format: TextureFormat) {
        let pipeline = self
            .copy
            .get(&format)
            .expect("the copy pipeline is created before recording");
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &picture.source, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// Creates a pipeline that replaces the target without blending.
fn pipeline(
    device: &Device,
    module: &wgpu::ShaderModule,
    source: Option<&wgpu::BindGroupLayout>,
    format: TextureFormat,
    entry_point: &str,
) -> RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("rui-render retained"),
        bind_group_layouts: &[source],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(entry_point),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(entry_point),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Returns whether the kept picture reaches a target of this format unchanged.
pub(crate) fn supports_format(format: TextureFormat) -> bool {
    matches!(
        format,
        TextureFormat::Rgba8Unorm | TextureFormat::Bgra8Unorm
    )
}
