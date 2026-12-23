use std::ops::Range;

use super::FoliageChunk;
use crate::depth::DepthTexture;
use crate::foliage_wind::FoliageWindConfig;
use crate::instancing::{BatchKey, CullingFrustum};
use crate::mesh::{InstanceRaw, Vertex};

/// Borrow a part directly from the host's mesh/material cache.
pub struct FoliageMesh<'a> {
    pub vertices: &'a wgpu::Buffer,
    pub indices: &'a wgpu::Buffer,
    pub index_format: wgpu::IndexFormat,
    pub range: Range<u32>,
    pub uv_tangents: &'a wgpu::Buffer,
    pub material: &'a wgpu::BindGroup,
}

pub enum FoliagePass<'a> {
    Shadow,
    SunTile(&'a wgpu::BindGroup),
    Mrt {
        shadows: &'a wgpu::BindGroup,
        contacts: &'a wgpu::BindGroup,
    },
    Contact,
    Scene {
        shadows: &'a wgpu::BindGroup,
        contacts: &'a wgpu::BindGroup,
    },
}

/// A foliage-only group 0 leaves the existing camera and all material layouts intact.
pub struct FoliageRenderer {
    scene: wgpu::RenderPipeline,
    mrt: Option<wgpu::RenderPipeline>,
    shadow: wgpu::RenderPipeline,
    contact: wgpu::RenderPipeline,
    globals: wgpu::BindGroup,
    wind: wgpu::Buffer,
    padding: f32,
}

pub(super) fn wind_rows(config: &FoliageWindConfig, time: f32) -> [[f32; 4]; 4] {
    let u = config.to_gpu_uniform(time);
    [u.wind_dir_strength, u.gust_params, u.freq_amp, u.misc]
}

impl FoliageRenderer {
    /// Build once alongside SceneRenderer. Append WGSL to the host shader before compiling it.
    pub fn new(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        camera: &wgpu::Buffer,
        shadows: &wgpu::BindGroupLayout,
        materials: &wgpu::BindGroupLayout,
        contacts: &wgpu::BindGroupLayout,
        scene_format: wgpu::TextureFormat,
    ) -> Self {
        Self::new_with_mrt(
            device,
            shader,
            camera,
            shadows,
            materials,
            contacts,
            scene_format,
            None,
        )
    }
    pub fn new_with_mrt(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        camera: &wgpu::Buffer,
        shadows: &wgpu::BindGroupLayout,
        materials: &wgpu::BindGroupLayout,
        contacts: &wgpu::BindGroupLayout,
        scene_format: wgpu::TextureFormat,
        mrt: Option<(&wgpu::ShaderModule, &[Option<wgpu::ColorTargetState>])>,
    ) -> Self {
        let uniform = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Foliage camera and wind"),
            entries: &[
                uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                uniform(1, wgpu::ShaderStages::VERTEX),
            ],
        });
        let wind = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Foliage wind"),
            size: 64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Foliage camera and wind"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wind.as_entire_binding(),
                },
            ],
        });
        let depth_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Foliage depth"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let scene_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Foliage scene"),
            bind_group_layouts: &[
                Some(&layout),
                Some(shadows),
                Some(materials),
                Some(contacts),
            ],
            immediate_size: 0,
        });

        let contact_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Contact normals"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../contact_visibility.wgsl").into()),
        });
        let slots = [
            Some(Vertex::layout()),
            Some(InstanceRaw::layout()),
            Some(wgpu::VertexBufferLayout {
                array_stride: 24,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![8 => Float32x2, 9 => Float32x4],
            }),
        ];
        let make = |vs,
                    layout: &wgpu::PipelineLayout,
                    buffers: &[Option<wgpu::VertexBufferLayout>],
                    fragment: Option<(&wgpu::ShaderModule, &str, wgpu::TextureFormat)>,
                    multi: bool| {
            let shadow = fragment.is_none();
            let targets = [fragment.map(|(_, _, format)| wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(vs),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers,
                },
                fragment: fragment.map(|(module, fs, _)| wgpu::FragmentState {
                    module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: if multi { mrt.unwrap().1 } else { &targets },
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DepthTexture::FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(if shadow {
                        wgpu::CompareFunction::LessEqual
                    } else {
                        wgpu::CompareFunction::Less
                    }),
                    stencil: Default::default(),
                    bias: if shadow {
                        wgpu::DepthBiasState {
                            constant: 2,
                            slope_scale: 2.0,
                            clamp: 0.0,
                        }
                    } else {
                        Default::default()
                    },
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            scene: make(
                "vs_foliage",
                &scene_layout,
                &slots,
                Some((shader, "fs_main", scene_format)),
                false,
            ),
            mrt: mrt.map(|(s, _)| {
                make(
                    "vs_foliage",
                    &scene_layout,
                    &slots,
                    Some((s, "fs_main", scene_format)),
                    true,
                )
            }),
            shadow: make("vs_foliage_shadow", &depth_layout, &slots[..2], None, false),
            contact: make(
                "vs_foliage_contact",
                &depth_layout,
                &slots[..2],
                Some((&contact_shader, "geom_fs", wgpu::TextureFormat::Rgba8Unorm)),
                false,
            ),
            globals,
            wind,
            padding: 0.0,
        }
    }

    pub fn camera_binding(&self, device: &wgpu::Device, camera: &wgpu::Buffer) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Cairn wind caster camera"),
            layout: &self.shadow.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.wind.as_entire_binding(),
                },
            ],
        })
    }
    /// Call once before recording passes for a frame. Never overwrite between passes.
    pub fn update(&mut self, queue: &wgpu::Queue, config: &FoliageWindConfig, time: f32) {
        let rows = wind_rows(config, time);
        self.padding = rows[3][2];
        queue.write_buffer(&self.wind, 0, bytemuck::bytes_of(&rows));
    }

    /// One draw per visible (chunk, key). Use the light frustum for Shadow.
    /// Unresolved cache entries are skipped. Returns the number of recorded draws.
    pub fn draw<'c, 'm>(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        kind: FoliagePass<'_>,
        frustum: &CullingFrustum,
        chunks: impl IntoIterator<Item = &'c FoliageChunk>,
        mut resolve: impl FnMut(BatchKey) -> Option<FoliageMesh<'m>>,
    ) -> usize {
        let scene = matches!(kind, FoliagePass::Scene { .. } | FoliagePass::Mrt { .. });
        let camera = if let FoliagePass::SunTile(g) = kind {
            g
        } else {
            &self.globals
        };
        match kind {
            FoliagePass::Shadow | FoliagePass::SunTile(_) => pass.set_pipeline(&self.shadow),
            FoliagePass::Mrt { shadows, contacts } => {
                let Some(p) = &self.mrt else {
                    return 0;
                };
                pass.set_pipeline(p);
                pass.set_bind_group(1, shadows, &[]);
                pass.set_bind_group(3, contacts, &[]);
            }
            FoliagePass::Contact => pass.set_pipeline(&self.contact),
            FoliagePass::Scene { shadows, contacts } => {
                pass.set_pipeline(&self.scene);
                pass.set_bind_group(1, shadows, &[]);
                pass.set_bind_group(3, contacts, &[]);
            }
        }
        pass.set_bind_group(0, camera, &[]);
        let mut draws = 0;
        for chunk in chunks {
            if !chunk.bounds.visible(frustum, self.padding) {
                continue;
            }
            pass.set_vertex_buffer(1, chunk.buffer.slice(..));
            for batch in &chunk.batches {
                let Some(mesh) = resolve(batch.key) else {
                    continue;
                };
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.set_index_buffer(mesh.indices.slice(..), mesh.index_format);
                if scene {
                    pass.set_bind_group(2, mesh.material, &[]);
                    pass.set_vertex_buffer(2, mesh.uv_tangents.slice(..));
                }
                let start = batch.first_instance;
                pass.draw_indexed(mesh.range, 0, start..start + batch.instance_count);
                draws += 1;
            }
        }
        draws
    }
}
