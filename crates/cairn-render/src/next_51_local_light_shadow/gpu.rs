use super::plan::{Budget, Cache, Light, MAX_JOBS, Report, Table};
use crate::depth::DepthTexture;
use crate::mesh::{InstanceRaw, Vertex};
use crate::shadow_atlas::{ShadowAtlasConfig, ShadowAtlasError, ShadowTileKey};

const ATLAS: u32 = 8;
const TABLE: u32 = 9;
const MATRIX_BYTES: u32 = 64;

/// Append these to the existing group 1. Reuse its linear LessEqual sampler.
pub fn layout_entries() -> [wgpu::BindGroupLayoutEntry; 2] {
    [
        wgpu::BindGroupLayoutEntry {
            binding: ATLAS,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: TABLE,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: wgpu::BufferSize::new(size_of::<Table>() as u64),
            },
            count: None,
        },
    ]
}

/// One instance per independently submitted view. All resources persist across frames.
pub struct LocalShadows {
    cache: Cache,
    atlas: DepthTexture,
    table: wgpu::Buffer,
    previous: Option<Table>,
    matrices: wgpu::Buffer,
    stride: u32,
    group: wgpu::BindGroup,
    clear: wgpu::RenderPipeline,
    depth: wgpu::RenderPipeline,
}

impl LocalShadows {
    pub fn new(device: &wgpu::Device, config: ShadowAtlasConfig) -> Result<Self, ShadowAtlasError> {
        let cache = Cache::new(config)?;
        if config.atlas_size > device.limits().max_texture_dimension_2d {
            return Err(ShadowAtlasError::InvalidConfig(
                "local atlas exceeds the device limit",
            ));
        }
        let atlas = DepthTexture::new(
            device,
            config.atlas_size,
            config.atlas_size,
            "Local light atlas",
        );
        let stride = MATRIX_BYTES
            .next_multiple_of(device.limits().min_uniform_buffer_offset_alignment.max(1));
        let buffer = |label, size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let table = buffer("Local receivers", size_of::<Table>() as u64);
        let matrices = buffer("Local caster matrices", u64::from(stride) * MAX_JOBS as u64);
        let matrix_size = wgpu::BufferSize::new(u64::from(MATRIX_BYTES));
        let matrix_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Local caster layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: matrix_size,
                },
                count: None,
            }],
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Local caster matrix"),
            layout: &matrix_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &matrices,
                    offset: 0,
                    size: matrix_size,
                }),
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Local depth layout"),
            bind_group_layouts: &[Some(&matrix_layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Local depth shader"),
            source: wgpu::ShaderSource::Wgsl(super::CASTER_WGSL.into()),
        });
        let pipeline = |entry, compare, buffers: &[Option<wgpu::VertexBufferLayout<'_>>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    buffers,
                },
                fragment: None,
                // Keep thin and mirrored geometry. Bias lives on the receiver.
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DepthTexture::FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(compare),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let clear = pipeline("local_clear", wgpu::CompareFunction::Always, &[]);
        let depth = pipeline(
            "local_depth",
            wgpu::CompareFunction::Less,
            &[Some(Vertex::layout()), Some(InstanceRaw::layout())],
        );
        Ok(Self {
            cache,
            atlas,
            table,
            previous: None,
            matrices,
            stride,
            group,
            clear,
            depth,
        })
    }

    pub fn entries(&self) -> [wgpu::BindGroupEntry<'_>; 2] {
        [
            wgpu::BindGroupEntry {
                binding: ATLAS,
                resource: wgpu::BindingResource::TextureView(&self.atlas.view),
            },
            wgpu::BindGroupEntry {
                binding: TABLE,
                resource: self.table.as_entire_binding(),
            },
        ]
    }

    /// Call if a recorded encoder is abandoned, or the caster set is replaced.
    pub fn invalidate(&mut self) {
        self.cache.invalidate();
        self.previous = None;
    }

    /// Encode before the forward pass. The callback binds mesh/instance/index
    /// buffers and draws casters for this face. It may frustum-cull using clip.
    /// Submit this encoder before recording the next frame on the same instance.
    pub fn record(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        lights: &[Light],
        budget: Budget,
        mut draw: impl FnMut(&mut wgpu::RenderPass<'_>, ShadowTileKey, glam::Mat4),
    ) -> Report {
        let plan = self.cache.plan(lights, budget);
        if self.previous.as_ref() != Some(&plan.table) {
            queue.write_buffer(
                &self.table,
                0,
                bytemuck::cast_slice(plan.table.as_flattened()),
            );
            self.previous = Some(plan.table);
        }
        if plan.jobs.is_empty() {
            return plan.report;
        }

        // Separate aligned offsets: queue writes to a single matrix would
        // otherwise make all draws observe only the last face.
        let mut data = vec![0_u8; self.stride as usize * plan.jobs.len()];
        for (chunk, job) in data.chunks_exact_mut(self.stride as usize).zip(&plan.jobs) {
            chunk[..MATRIX_BYTES as usize].copy_from_slice(bytemuck::bytes_of(&job.clip));
        }
        queue.write_buffer(&self.matrices, 0, &data);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Dirty local shadow tiles"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.atlas.view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        for (i, job) in plan.jobs.iter().enumerate() {
            let r = job.rect;
            pass.set_scissor_rect(r.x, r.y, r.size, r.size);
            pass.set_viewport(
                r.x as f32,
                r.y as f32,
                r.size as f32,
                r.size as f32,
                0.0,
                1.0,
            );
            pass.set_pipeline(&self.clear);
            pass.set_bind_group(0, &self.group, &[i as u32 * self.stride]);
            pass.draw(0..3, 0..1);
            pass.set_pipeline(&self.depth);
            draw(
                &mut pass,
                job.key,
                glam::Mat4::from_cols_array_2d(&job.clip),
            );
        }
        drop(pass);
        self.cache.recorded(&plan);
        plan.report
    }
}
