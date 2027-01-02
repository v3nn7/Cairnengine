//! Streaks and short-lived ballistic spray share one depth-tested pass.
use crate::cover::{Grid, OPEN};
use crate::experimental_water::WaterUniform;
use bytemuck::Zeroable;
use glam::{Vec2, Vec3};
use wgpu::{BindGroupEntry as Entry, BindingResource as Resource};

pub(crate) struct Rain {
    pipeline: wgpu::RenderPipeline,
    shadow: wgpu::BindGroup,
    water: wgpu::Buffer,
    cover: wgpu::Texture,
    /// Fingerprint of the objects in `cover`. Zero: none.
    covered: u64,
}

// The second draw enumerates two nested grids, four quads per site.
// Keep the first instance beyond the highest possible free-falling drop.
const SPRAY_START: u32 = 100_000;
const SPRAY_COUNT: u32 = (40 * 40 + 60 * 60) * 4;
/// Bursting drops on objects follow the spray, three quads each.
const BURST_START: u32 = 200_000;
const BURST_COUNT: u32 = 4200 * 3;
/// Cells of the map of objects around the viewer.
const COVER_SIDE: usize = 320;
const COVER_CELL: f32 = 0.11;

impl Rain {
    pub fn new(
        d: &wgpu::Device,
        module: &wgpu::ShaderModule,
        layout: &wgpu::BindGroupLayout,
        atlas: &wgpu::TextureView,
        comparison: &wgpu::Sampler,
        cascades: &wgpu::Buffer,
    ) -> Self {
        let binding = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            ty,
            visibility: wgpu::ShaderStages::VERTEX,
            count: None,
        };
        let uniform = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let sun = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Rain shadow and impact inputs"),
            entries: &[
                binding(
                    0,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                binding(
                    1,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                ),
                binding(crate::next_05_cascade_shadow::BINDING, uniform),
                binding(17, uniform),
                binding(
                    18,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
            ],
        });
        let water = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Rain receiving surface"),
            size: size_of::<WaterUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cover = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("Objects below the rain"),
            size: wgpu::Extent3d {
                width: COVER_SIDE as u32,
                height: COVER_SIDE as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let shadow = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Sunlit rain"),
            layout: &sun,
            entries: &[
                Entry {
                    binding: 0,
                    resource: Resource::TextureView(atlas),
                },
                Entry {
                    binding: 1,
                    resource: Resource::Sampler(comparison),
                },
                Entry {
                    binding: crate::next_05_cascade_shadow::BINDING,
                    resource: cascades.as_entire_binding(),
                },
                Entry {
                    binding: 17,
                    resource: water.as_entire_binding(),
                },
                Entry {
                    binding: 18,
                    resource: Resource::TextureView(&cover.create_view(&Default::default())),
                },
            ],
        });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Rain"),
            bind_group_layouts: &[Some(layout), Some(&sun)],
            immediate_size: 0,
        });
        let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Woodland rain and river spray"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some("rain_vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some("rain_fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: crate::experimental_postfx::SCENE_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: crate::DepthTexture::FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            shadow,
            water,
            cover,
            covered: 0,
        }
    }

    /// The part of the scene whose objects stop the rain, in steps of a meter.
    pub fn grid(eye: Vec3) -> Grid {
        Grid {
            center: Vec2::new(eye.x, eye.z).round(),
            cell: Vec2::splat(COVER_CELL),
            side: COVER_SIDE,
            top: f32::MAX,
        }
    }

    /// Updates the map if `key` is new. `fill` raises the cells that an object covers.
    pub fn shelter(
        &mut self,
        queue: &wgpu::Queue,
        grid: &Grid,
        key: u64,
        fill: impl FnOnce(&mut [f32]),
    ) {
        let key = key.max(1);
        if self.covered == key {
            return;
        }
        self.covered = key;
        let mut map = vec![OPEN; COVER_SIDE * COVER_SIDE];
        fill(&mut map);
        map[..4].copy_from_slice(&[grid.center.x, grid.center.y, COVER_CELL, COVER_SIDE as f32]);
        let layout = wgpu::TexelCopyBufferLayout {
            bytes_per_row: Some(4 * COVER_SIDE as u32),
            ..Default::default()
        };
        let data = bytemuck::cast_slice(&map);
        queue.write_texture(self.cover.as_image_copy(), data, layout, self.cover.size());
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        view: &wgpu::BindGroup,
        rain: f32,
        surface: Option<&WaterUniform>,
        spray: bool,
    ) {
        let count = (rain * 80_000.) as u32;
        if count == 0 {
            return;
        }
        // Clear all patch extents on a wet frame without a water marker.
        queue.write_buffer(
            &self.water,
            0,
            bytemuck::bytes_of(surface.unwrap_or(&WaterUniform::zeroed())),
        );
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Rain over woodland"),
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
                view: depth,
                depth_ops: None,
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, view, &[]);
        pass.set_bind_group(1, &self.shadow, &[]);
        pass.draw(0..4, 0..count);
        if surface.is_some() && spray {
            pass.draw(0..4, SPRAY_START..SPRAY_START + SPRAY_COUNT);
        }
        if self.covered > 0 {
            let count = (BURST_COUNT as f32 * rain.min(1.0)) as u32;
            pass.draw(0..4, BURST_START..BURST_START + count);
        }
    }
}
