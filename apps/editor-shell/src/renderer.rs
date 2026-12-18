//! wgpu renderer for the editor scene: one pipeline draw for all objects.
//!
//! Like `apps/cube`, the renderer shares device and queue with the
//! UI renderer and registers its color texture as an external surface. Unlike
//! the cube, the scene math (model matrices, camera) is evaluated on the CPU:
//! per frame the world positions and colors of all visible objects are created
//! in a dynamic vertex buffer; a single indexed draw renders everything with
//! depth testing. The scene itself comes from `scene.rs` and is tested there
//! without a GPU.

use std::sync::Arc;

use rui::gpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, BindingResource, BindingType, Buffer, BufferBinding, BufferBindingType,
    BufferDescriptor, BufferUsages, Color, ColorTargetState, ColorWrites, CommandEncoderDescriptor,
    CompareFunction, DepthBiasState, DepthStencilState, Device, Extent3d, FragmentState,
    IndexFormat, LoadOp, MultisampleState, Operations, PipelineCompilationOptions,
    PipelineLayoutDescriptor, PrimitiveState, PrimitiveTopology, Queue, RenderPassColorAttachment,
    RenderPassDepthStencilAttachment, RenderPassDescriptor, RenderPipeline,
    RenderPipelineDescriptor, ShaderModuleDescriptor, ShaderSource, ShaderStages, StencilState,
    StoreOp, Texture, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
    TextureViewDescriptor, VertexAttribute, VertexBufferLayout, VertexFormat, VertexState,
    VertexStepMode,
};

use crate::scene::{Mat4, Scene, model_matrix, transform_point};

/// Clear color of the viewport texture as exact unorm byte fractions, so that
/// tests can compare pixels exactly.
pub(crate) const CLEAR_COLOR: Color = Color {
    r: 17.0 / 255.0,
    g: 24.0 / 255.0,
    b: 39.0 / 255.0,
    a: 1.0,
};

/// Maximum number of objects drawn at once.
const MAX_OBJECTS: usize = 64;

/// Vertices per object (6 faces with 4 corners each).
const VERTICES_PER_OBJECT: usize = 24;

/// Indices per object (6 faces with 6 indices each).
const INDICES_PER_OBJECT: usize = 36;

/// One vertex: world position followed by color, 24 bytes.
const VERTEX_STRIDE: u64 = 24;

/// Half edge length of the floor grid in units; lines lie on every whole
/// coordinate.
const GRID_HALF: i32 = 10;

/// Half width of a grid line in world units.
const GRID_LINE_HALF_WIDTH: f32 = 0.012;

/// Height of the grid above the floor; just above zero so that object
/// undersides do not cover it.
const GRID_Y: f32 = 0.0005;

/// Color of the grid lines: slightly brighter than the background.
const GRID_LINE: [f32; 3] = [0.15, 0.20, 0.29];

/// Color of the x axis (red) and the z axis (blue), as common in 3D editors.
const GRID_AXIS_X: [f32; 3] = [0.62, 0.25, 0.28];
const GRID_AXIS_Z: [f32; 3] = [0.25, 0.37, 0.68];

/// Number of grid line rectangles: one line per coordinate and axis.
const GRID_QUADS: usize = ((GRID_HALF * 2 + 1) * 2) as usize;

/// First vertex of the grid in the vertex buffer, directly after the objects.
const GRID_FIRST_VERTEX: usize = MAX_OBJECTS * VERTICES_PER_OBJECT;

/// First index of the grid in the index buffer, directly after the objects.
const GRID_FIRST_INDEX: u32 = (MAX_OBJECTS * INDICES_PER_OBJECT) as u32;

/// Number of grid indices (two triangles per line).
const GRID_INDEX_COUNT: u32 = (GRID_QUADS * 6) as u32;

const VERTEX_ATTRIBUTES: [VertexAttribute; 2] = [
    VertexAttribute {
        format: VertexFormat::Float32x3,
        offset: 0,
        shader_location: 0,
    },
    VertexAttribute {
        format: VertexFormat::Float32x3,
        offset: 12,
        shader_location: 1,
    },
];

const SHADER: &str = "
struct Uniforms {
    vp: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> uniforms: Uniforms;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) color: vec3<f32>,
};

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec3<f32>,
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    output.position = uniforms.vp * vec4<f32>(input.position, 1.0);
    output.color = input.color;
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(input.color, 1.0);
}
";

/// A cube face: normal and four corners of the unit cube (±0.5).
struct Face {
    normal: [f32; 3],
    corners: [[f32; 3]; 4],
}

/// The six faces of the unit cube.
const FACES: [Face; 6] = [
    Face {
        normal: [1.0, 0.0, 0.0],
        corners: [
            [0.5, -0.5, -0.5],
            [0.5, 0.5, -0.5],
            [0.5, 0.5, 0.5],
            [0.5, -0.5, 0.5],
        ],
    },
    Face {
        normal: [-1.0, 0.0, 0.0],
        corners: [
            [-0.5, -0.5, 0.5],
            [-0.5, 0.5, 0.5],
            [-0.5, 0.5, -0.5],
            [-0.5, -0.5, -0.5],
        ],
    },
    Face {
        normal: [0.0, 1.0, 0.0],
        corners: [
            [-0.5, 0.5, 0.5],
            [-0.5, 0.5, -0.5],
            [0.5, 0.5, -0.5],
            [0.5, 0.5, 0.5],
        ],
    },
    Face {
        normal: [0.0, -1.0, 0.0],
        corners: [
            [-0.5, -0.5, -0.5],
            [-0.5, -0.5, 0.5],
            [0.5, -0.5, 0.5],
            [0.5, -0.5, -0.5],
        ],
    },
    Face {
        normal: [0.0, 0.0, 1.0],
        corners: [
            [-0.5, -0.5, 0.5],
            [0.5, -0.5, 0.5],
            [0.5, 0.5, 0.5],
            [-0.5, 0.5, 0.5],
        ],
    },
    Face {
        normal: [0.0, 0.0, -1.0],
        corners: [
            [0.5, -0.5, -0.5],
            [-0.5, -0.5, -0.5],
            [-0.5, 0.5, -0.5],
            [0.5, 0.5, -0.5],
        ],
    },
];

/// Direction of the directional light for face brightness.
const LIGHT: [f32; 3] = [0.35, 0.8, 0.5];

/// Brightness of a face: ambient plus diffuse portion.
fn brightness(normal: [f32; 3]) -> f32 {
    let length = (LIGHT[0] * LIGHT[0] + LIGHT[1] * LIGHT[1] + LIGHT[2] * LIGHT[2]).sqrt();
    let dot = (normal[0] * LIGHT[0] + normal[1] * LIGHT[1] + normal[2] * LIGHT[2]) / length;
    0.45 + 0.55 * dot.max(0.0)
}

/// Mixes the selection marker into a color (45 % toward white).
fn selected_color(color: [f32; 3]) -> [f32; 3] {
    [
        color[0] + (1.0 - color[0]) * 0.45,
        color[1] + (1.0 - color[1]) * 0.45,
        color[2] + (1.0 - color[2]) * 0.45,
    ]
}

/// Builds the vertex data of all visible objects and returns the bytes as well
/// as the number of visible objects. The camera matrix `vp` remains in the
/// uniform buffer; only world positions and colors are created here. The indices
/// lie statically in the index buffer as a repeated cube pattern.
fn build_vertices(scene: &Scene) -> (Vec<u8>, usize) {
    let selected = scene.selected_id();
    let mut vertices = Vec::new();
    let mut visible = 0;
    for object in scene
        .objects()
        .iter()
        .filter(|object| object.visible)
        .take(MAX_OBJECTS)
    {
        let model = model_matrix(object);
        let base = object.material.color();
        let base = if selected == Some(object.id) {
            selected_color(base)
        } else {
            base
        };
        for face in &FACES {
            let shade = brightness(face.normal);
            let color = [
                (base[0] * shade).clamp(0.0, 1.0),
                (base[1] * shade).clamp(0.0, 1.0),
                (base[2] * shade).clamp(0.0, 1.0),
            ];
            for corner in &face.corners {
                let world = transform_point(&model, *corner);
                for value in [world[0], world[1], world[2]].into_iter().chain(color) {
                    vertices.extend_from_slice(&value.to_le_bytes());
                }
            }
        }
        visible += 1;
    }
    (vertices, visible)
}

/// Appends a vertex of position and color as little-endian bytes.
fn push_vertex(bytes: &mut Vec<u8>, position: [f32; 3], color: [f32; 3]) {
    for value in position.into_iter().chain(color) {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
}

/// Builds the vertex data of the floor grid. The grid does not depend on the
/// scene and is uploaded only once when the renderer is created.
fn grid_vertices() -> Vec<u8> {
    let extent = GRID_HALF as f32;
    let mut bytes = Vec::new();
    // Lines parallel to the z axis (fixed x coordinate).
    for index in -GRID_HALF..=GRID_HALF {
        let offset = index as f32;
        let half = GRID_LINE_HALF_WIDTH * if index == 0 { 2.0 } else { 1.0 };
        let color = if index == 0 { GRID_AXIS_Z } else { GRID_LINE };
        for (x, z) in [
            (offset - half, -extent),
            (offset + half, -extent),
            (offset + half, extent),
            (offset - half, extent),
        ] {
            push_vertex(&mut bytes, [x, GRID_Y, z], color);
        }
    }
    // Lines parallel to the x axis (fixed z coordinate).
    for index in -GRID_HALF..=GRID_HALF {
        let offset = index as f32;
        let half = GRID_LINE_HALF_WIDTH * if index == 0 { 2.0 } else { 1.0 };
        let color = if index == 0 { GRID_AXIS_X } else { GRID_LINE };
        for (x, z) in [
            (-extent, offset - half),
            (extent, offset - half),
            (extent, offset + half),
            (-extent, offset + half),
        ] {
            push_vertex(&mut bytes, [x, GRID_Y, z], color);
        }
    }
    bytes
}

/// Static index pattern: per object the 36 cube indices on its
/// 24 vertices, then the rectangles of the floor grid.
fn static_indices() -> Vec<u8> {
    let mut bytes = Vec::new();
    for object in 0..MAX_OBJECTS {
        let base = (object * VERTICES_PER_OBJECT) as u16;
        for face in 0..6 {
            let corner = base + (face * 4) as u16;
            for index in [
                corner,
                corner + 1,
                corner + 2,
                corner,
                corner + 2,
                corner + 3,
            ] {
                bytes.extend_from_slice(&index.to_le_bytes());
            }
        }
    }
    for quad in 0..GRID_QUADS {
        let corner = (GRID_FIRST_VERTEX + quad * 4) as u16;
        for index in [
            corner,
            corner + 1,
            corner + 2,
            corner,
            corner + 2,
            corner + 3,
        ] {
            bytes.extend_from_slice(&index.to_le_bytes());
        }
    }
    bytes
}

/// Renders the editor scene into an offscreen texture with depth testing.
pub(crate) struct SceneRenderer {
    texture: Arc<Texture>,
    depth: Texture,
    pipeline: RenderPipeline,
    vertex_buffer: Buffer,
    index_buffer: Buffer,
    uniform_buffer: Buffer,
    bind_group: BindGroup,
    width: u32,
    height: u32,
}

impl SceneRenderer {
    /// Creates the renderer with color texture and depth buffer in physical pixels.
    pub(crate) fn new(device: &Device, queue: &Queue, width: u32, height: u32) -> Self {
        let texture = Arc::new(device.create_texture(&TextureDescriptor {
            label: Some("editor color"),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        }));
        let depth = device.create_texture(&TextureDescriptor {
            label: Some("editor depth"),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Depth24Plus,
            usage: TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("editor shader"),
            source: ShaderSource::Wgsl(SHADER.into()),
        });
        let bind_group_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("editor uniforms"),
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::VERTEX,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("editor pipeline layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("editor pipeline"),
            layout: Some(&pipeline_layout),
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: PipelineCompilationOptions::default(),
                buffers: &[Some(VertexBufferLayout {
                    array_stride: VERTEX_STRIDE,
                    step_mode: VertexStepMode::Vertex,
                    attributes: &VERTEX_ATTRIBUTES,
                })],
            },
            primitive: PrimitiveState {
                topology: PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(DepthStencilState {
                format: TextureFormat::Depth24Plus,
                depth_write_enabled: Some(true),
                depth_compare: Some(CompareFunction::Less),
                stencil: StencilState::default(),
                bias: DepthBiasState::default(),
            }),
            multisample: MultisampleState::default(),
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: PipelineCompilationOptions::default(),
                targets: &[Some(ColorTargetState {
                    format: TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let vertex_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("editor vertices"),
            size: ((GRID_FIRST_VERTEX + GRID_QUADS * 4) as u64) * VERTEX_STRIDE,
            usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(
            &vertex_buffer,
            GRID_FIRST_VERTEX as u64 * VERTEX_STRIDE,
            &grid_vertices(),
        );
        let index_bytes = static_indices();
        let index_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("editor indices"),
            size: index_bytes.len() as u64,
            usage: BufferUsages::INDEX | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&index_buffer, 0, &index_bytes);
        let uniform_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("editor uniforms"),
            size: 64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("editor uniforms bind group"),
            layout: &bind_group_layout,
            entries: &[BindGroupEntry {
                binding: 0,
                resource: BindingResource::Buffer(BufferBinding {
                    buffer: &uniform_buffer,
                    offset: 0,
                    size: None,
                }),
            }],
        });
        Self {
            texture,
            depth,
            pipeline,
            vertex_buffer,
            index_buffer,
            uniform_buffer,
            bind_group,
            width,
            height,
        }
    }

    /// Physical pixel size of the color texture.
    pub(crate) fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Color texture for registration as an external surface.
    pub(crate) fn texture(&self) -> Arc<Texture> {
        Arc::clone(&self.texture)
    }

    /// Renders the scene once into the color texture.
    pub(crate) fn render(&mut self, device: &Device, queue: &Queue, scene: &Scene) {
        let aspect = self.width as f32 / self.height.max(1) as f32;
        let vp: Mat4 = scene.view_proj(aspect);
        let uniform_bytes: Vec<u8> = vp.iter().flat_map(|value| value.to_le_bytes()).collect();
        queue.write_buffer(&self.uniform_buffer, 0, &uniform_bytes);

        let (vertices, visible) = build_vertices(scene);
        let index_count = (visible * INDICES_PER_OBJECT) as u32;
        if index_count == 0 {
            // Without objects the viewport shows only background and grid.
            self.submit_pass(device, queue, 0);
            return;
        }
        queue.write_buffer(&self.vertex_buffer, 0, &vertices);
        self.submit_pass(device, queue, index_count);
    }

    /// Submits a render pass with `index_count` indices.
    fn submit_pass(&mut self, device: &Device, queue: &Queue, index_count: u32) {
        let color_view = self.texture.create_view(&TextureViewDescriptor::default());
        let depth_view = self.depth.create_view(&TextureViewDescriptor::default());
        let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
            label: Some("editor frame"),
        });
        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("editor pass"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(CLEAR_COLOR),
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(Operations {
                        load: LoadOp::Clear(1.0),
                        store: StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            pass.set_index_buffer(self.index_buffer.slice(..), IndexFormat::Uint16);
            if index_count > 0 {
                pass.draw_indexed(0..index_count, 0, 0..1);
            }
            // The grid comes after the objects: the depth test hides it
            // behind them.
            pass.draw_indexed(
                GRID_FIRST_INDEX..GRID_FIRST_INDEX + GRID_INDEX_COUNT,
                0,
                0..1,
            );
        }
        queue.submit([encoder.finish()]);
    }
}
