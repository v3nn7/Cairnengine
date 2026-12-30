//! Depth-aware lower resolution integration for near-ground perspective views.
use super::CloudVolumePass;
use wgpu::{BindGroupEntry as Entry, BindingResource::TextureView};

pub(super) struct HalfSky {
    trace: wgpu::ComputePipeline,
    resolve: wgpu::RenderPipeline,
    // Both groups include the full depth view, even on a same-size replacement.
    cached: Option<(wgpu::TextureView, wgpu::BindGroup, wgpu::BindGroup)>,
}

impl HalfSky {
    pub fn new(device: &wgpu::Device, module: &wgpu::ShaderModule) -> Self {
        let trace = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Distant sky trace"),
            layout: None,
            module,
            entry_point: Some("distant_sky"),
            compilation_options: Default::default(),
            cache: None,
        });
        let resolve = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Distant sky resolve"),
            layout: None,
            vertex: wgpu::VertexState {
                module,
                entry_point: Some("vs_clouds"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some("resolve_sky"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: crate::experimental_postfx::SCENE_FORMAT,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            trace,
            resolve,
            cached: None,
        }
    }

    pub fn release_targets(&mut self) {
        self.cached = None;
    }

    pub fn record(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        scene: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        clouds: &CloudVolumePass,
    ) {
        let size = depth.texture().size();
        let width = size.width.div_ceil(2);
        let height = size.height.div_ceil(2);
        if self.cached.as_ref().is_none_or(|(old, _, _)| old != depth) {
            let view = device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("Distant sky radiance"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba16Float,
                    usage: wgpu::TextureUsages::STORAGE_BINDING
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default());
            let rays = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Distant sky rays"),
                layout: &self.trace.get_bind_group_layout(0),
                entries: &[
                    Entry {
                        binding: 0,
                        resource: clouds.camera.as_entire_binding(),
                    },
                    Entry {
                        binding: 1,
                        resource: clouds.params.as_entire_binding(),
                    },
                    Entry {
                        binding: 2,
                        resource: TextureView(&clouds.noise),
                    },
                    Entry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&clouds.sampler),
                    },
                    Entry {
                        binding: 4,
                        resource: TextureView(depth),
                    },
                    Entry {
                        binding: 5,
                        resource: TextureView(&view),
                    },
                ],
            });
            let color = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Distant sky color"),
                layout: &self.resolve.get_bind_group_layout(0),
                entries: &[
                    Entry {
                        binding: 4,
                        resource: TextureView(depth),
                    },
                    Entry {
                        binding: 6,
                        resource: TextureView(&view),
                    },
                ],
            });
            self.cached = Some((depth.clone(), rays, color));
        }
        let (_, rays, color) = self.cached.as_ref().unwrap();
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Distant sky"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.trace);
            pass.set_bind_group(0, rays, &[]);
            pass.dispatch_workgroups(width.div_ceil(8), height.div_ceil(8), 1);
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Cloud depth resolve"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: scene,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.resolve);
        pass.set_bind_group(0, color, &[]);
        pass.draw(0..3, 0..1);
    }
}
