//! Integrate a column per compute invocation. Slice zero is vacuum at the eye.
use crate::volumetric_fog::FroxelGridConfig;
use wgpu::{BindGroupEntry as Entry, BindingResource as Resource};

// Preserve the 40 near shadow intervals. Beyond 96 m, two samples per
// doubling reach past the farthest ridge even from a corner of the map.
const DISTANT_STEPS: u32 = 11;

#[cfg(test)]
mod probes;

fn near_grid() -> FroxelGridConfig {
    FroxelGridConfig::new(176, 100, 40, 4., 100., 1.)
}

fn frame_values(
    g: FroxelGridConfig,
    width: u32,
    height: u32,
    strength: f32,
    clouds: bool,
) -> [f32; 8] {
    [
        1. / width.max(1) as f32,
        1. / height.max(1) as f32,
        strength,
        g.depth as f32 / (g.far / g.near).log2(),
        g.near,
        g.far - g.near,
        g.depth as f32,
        u32::from(clouds) as f32,
    ]
}

pub(super) struct CanopyMist {
    pub view: wgpu::TextureView,
    pub sunlight: wgpu::TextureView,
    pub frame: wgpu::Buffer,
    pipeline: wgpu::ComputePipeline,
    inputs: wgpu::BindGroup,
    sun: wgpu::BindGroup,
    grid: FroxelGridConfig,
}

impl CanopyMist {
    pub fn new(
        d: &wgpu::Device,
        module: &wgpu::ShaderModule,
        camera: &wgpu::Buffer,
        weather: &wgpu::Buffer,
        receiver: &wgpu::Buffer,
        (atlas, sampler): (&wgpu::TextureView, &wgpu::Sampler),
        filter: &wgpu::Sampler,
    ) -> Self {
        // Offset exponential distances by -near for continuous coverage from 0 to 96 m.
        let grid = near_grid();
        let view = d
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Woodland inscatter and transmission"),
                size: wgpu::Extent3d {
                    width: grid.width,
                    height: grid.height,
                    depth_or_array_layers: grid.depth + DISTANT_STEPS + 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D3,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let sunlight = d
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Woodland sunlight"),
                size: wgpu::Extent3d {
                    width: 192,
                    height: 192,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let frame = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Canopy mist parameters"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Canopy scattering"),
            layout: None,
            module,
            entry_point: Some("canopy_air"),
            compilation_options: Default::default(),
            cache: None,
        });
        // Only the compute pass binds the volume as writable. It never reads it.
        let inputs = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Canopy rays"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                Entry {
                    binding: 0,
                    resource: camera.as_entire_binding(),
                },
                Entry {
                    binding: 3,
                    resource: weather.as_entire_binding(),
                },
                Entry {
                    binding: 4,
                    resource: Resource::Sampler(filter),
                },
                Entry {
                    binding: 9,
                    resource: Resource::TextureView(&sunlight),
                },
                Entry {
                    binding: 6,
                    resource: frame.as_entire_binding(),
                },
                Entry {
                    binding: 7,
                    resource: Resource::TextureView(&view),
                },
            ],
        });
        let sun = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Canopy shadow visibility"),
            layout: &pipeline.get_bind_group_layout(1),
            entries: &[
                Entry {
                    binding: 0,
                    resource: Resource::TextureView(atlas),
                },
                Entry {
                    binding: 1,
                    resource: Resource::Sampler(sampler),
                },
                Entry {
                    binding: 3,
                    resource: receiver.as_entire_binding(),
                },
            ],
        });
        Self {
            view,
            sunlight,
            frame,
            pipeline,
            inputs,
            sun,
            grid,
        }
    }

    pub fn prepare(
        &self,
        q: &wgpu::Queue,
        width: u32,
        height: u32,
        strength: f32,
        clouds: bool,
    ) -> bool {
        let g = self.grid;
        q.write_buffer(
            &self.frame,
            0,
            bytemuck::cast_slice(&frame_values(g, width, height, strength, clouds)),
        );
        strength > 0.
    }
    pub fn dispatch(&self, pass: &mut wgpu::ComputePass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.inputs, &[]);
        pass.set_bind_group(1, &self.sun, &[]);
        pass.dispatch_workgroups(self.grid.width.div_ceil(8), self.grid.height.div_ceil(8), 1);
    }
}
