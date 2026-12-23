use super::{GRID_SEGMENTS, WATER_WGSL, WaterUniform};
use wgpu::util::DeviceExt;

/// The scene mode snapshots the color attachment before drawing.
/// Both modes depth-test against the opaque pass without modifying its depth.
pub enum WaterInput<'a> {
    /// No texture sampling. Useful for a render-attachment-only swapchain.
    Deep { format: wgpu::TextureFormat },
    /// Single-sample, sampleable Depth32Float plus a copyable color target.
    Scene {
        color: &'a wgpu::Texture,
        /// Optional clipped, mirrored scene, in the same color space as color.
        planar: Option<&'a wgpu::TextureView>,
    },
}

struct Snapshot {
    source: wgpu::Texture,
    copy: wgpu::Texture,
}

/// Reuse across frames. Recreate on attachment, camera buffer or mode changes.
pub struct WaterPass {
    pipeline: wgpu::RenderPipeline,
    bindings: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    indices: wgpu::Buffer,
    depth: wgpu::TextureView,
    snapshot: Option<Snapshot>,
}

pub(super) fn grid_indices() -> Vec<u16> {
    let n = GRID_SEGMENTS;
    let mut indices = Vec::with_capacity(6 * usize::from(n).pow(2));
    for z in 0..n {
        for x in 0..n {
            let a = z * (n + 1) + x;
            let b = a + n + 1;
            // +Z cross +X points toward +Y.
            indices.extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    indices
}

impl WaterPass {
    /// Camera is the renderer's existing CameraUniform buffer. The opaque depth
    /// view is read-only and must have TEXTURE_BINDING in Scene mode.
    pub fn new(
        device: &wgpu::Device,
        camera: &wgpu::Buffer,
        depth: &wgpu::TextureView,
        input: WaterInput<'_>,
    ) -> Self {
        let (format, entry_point, snapshot, planar) = match input {
            WaterInput::Deep { format } => (format, "fs_deep", None, None),
            WaterInput::Scene { color, planar } => {
                let copy = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("Water opaque color snapshot"),
                    size: color.size(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: color.format(),
                    usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                let entry = if planar.is_some() {
                    "fs_planar"
                } else {
                    "fs_scene"
                };
                (
                    color.format(),
                    entry,
                    Some(Snapshot {
                        source: color.clone(),
                        copy,
                    }),
                    planar,
                )
            }
        };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cairn water surface"),
            source: wgpu::ShaderSource::Wgsl(WATER_WGSL.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Cairn water surface"),
            // Infer only the resources statically used by this entry point.
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_water"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(entry_point),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Water parameters"),
            size: size_of::<WaterUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Water grid"),
            usage: wgpu::BufferUsages::INDEX,
            contents: bytemuck::cast_slice(&grid_indices()),
        });

        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: uniform.as_entire_binding(),
            },
        ];
        let scene_view;
        let sampler;
        if let Some(scene) = &snapshot {
            scene_view = scene.copy.create_view(&Default::default());
            entries.push(wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(depth),
            });
            entries.push(wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&scene_view),
            });
            if let Some(mirror) = planar {
                sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                    label: Some("Water reflection filter"),
                    mag_filter: wgpu::FilterMode::Linear,
                    min_filter: wgpu::FilterMode::Linear,
                    mipmap_filter: wgpu::MipmapFilterMode::Linear,
                    ..Default::default()
                });
                entries.push(wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(mirror),
                });
                entries.push(wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                });
            }
        }
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Water frame"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        Self {
            pipeline,
            bindings,
            uniform,
            indices,
            depth: depth.clone(),
            snapshot,
        }
    }

    /// Call once per frame before submitting the encoder that draws this patch.
    pub fn update(&self, queue: &wgpu::Queue, data: &WaterUniform) {
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(data));
    }

    /// Run after ending the opaque render pass. In Scene mode, color must be
    /// the view of the exact color texture supplied to new().
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, color: &wgpu::TextureView) {
        if let Some(scene) = &self.snapshot {
            encoder.copy_texture_to_texture(
                scene.source.as_image_copy(),
                scene.copy.as_image_copy(),
                scene.source.size(),
            );
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Water surface"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth,
                depth_ops: None, // Read-only: also valid as a sampled texture.
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bindings, &[]);
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint16);
        pass.draw_indexed(0..6 * u32::from(GRID_SEGMENTS).pow(2), 0, 0..1);
    }
}
