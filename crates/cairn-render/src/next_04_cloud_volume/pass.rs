#[path = "half.rs"]
mod half;
use super::{CLOUD_WGSL, CloudFrame, NOISE_WGSL};
use crate::experimental_postfx::SCENE_FORMAT;
use wgpu::BindingResource::{Sampler, TextureView};

/// One instance per camera buffer. The depth binding follows viewport changes.
pub struct CloudVolumePass {
    pipeline: wgpu::RenderPipeline,
    camera: wgpu::Buffer,
    shader: wgpu::ShaderModule,
    half: Option<half::HalfSky>,
    params: wgpu::Buffer,
    reflected_params: wgpu::Buffer,
    inputs: wgpu::BindGroup,
    noise: wgpu::TextureView,
    sampler: wgpu::Sampler,
    mirror: Option<(wgpu::Buffer, wgpu::BindGroup)>,
    mirror_depth: Option<(wgpu::TextureView, wgpu::BindGroup)>,
    projection: wgpu::ComputePipeline,
    projection_inputs: wgpu::BindGroup,
    output: Option<(wgpu::TextureView, wgpu::BindGroup)>,
    depth: Option<(wgpu::TextureView, wgpu::BindGroup)>,
}

impl CloudVolumePass {
    /// Record a one-time 64³ periodic noise bake. Submit this encoder before
    /// using the pass again, or record the first draw into the same encoder.
    pub fn new(
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        camera: &wgpu::Buffer,
    ) -> Self {
        let noise = bake_noise(device, encoder);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Cloud volume trilinear filter"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cloud volume"),
            source: wgpu::ShaderSource::Wgsl(CLOUD_WGSL.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Cloud volume HDR composition"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_clouds"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_clouds"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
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
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Cloud volume frame"),
            size: size_of::<CloudFrame>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let reflected_params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Reflected cloud frame"),
            size: size_of::<CloudFrame>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let entries = &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: params.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: TextureView(&noise),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: Sampler(&sampler),
            },
        ];
        let inputs = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Cloud volume inputs"),
            layout: &pipeline.get_bind_group_layout(0),
            entries,
        });
        let projection = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Cloud transmission"),
            layout: None,
            module: &shader,
            entry_point: Some("project_clouds"),
            compilation_options: Default::default(),
            cache: None,
        });
        let projection_inputs = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Cloud transmission inputs"),
            layout: &projection.get_bind_group_layout(0),
            entries,
        });
        Self {
            pipeline,
            camera: camera.clone(),
            shader,
            half: None,
            params,
            reflected_params,
            inputs,
            noise,
            sampler,
            mirror: None,
            mirror_depth: None,
            projection,
            projection_inputs,
            output: None,
            depth: None,
        }
    }

    pub(crate) fn upload(&mut self, queue: &wgpu::Queue, frame: &CloudFrame) {
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(frame));
        if frame.landscape[0] > 0. {
            queue.write_buffer(
                &self.reflected_params,
                0,
                bytemuck::bytes_of(&frame.for_water()),
            );
        } else {
            self.output = None;
        }
    }

    /// Use the same uploaded weather, noise and clock as the later sky pass.
    pub(crate) fn project(
        &mut self,
        device: &wgpu::Device,
        profile: &mut crate::next_47_gpu_timestamps::ProfiledFrame<'_>,
        view: &wgpu::TextureView,
    ) {
        if self.output.as_ref().is_none_or(|(old, _)| old != view) {
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Cloud transmission output"),
                layout: &self.projection.get_bind_group_layout(1),
                entries: &[wgpu::BindGroupEntry {
                    binding: 1,
                    resource: TextureView(view),
                }],
            });
            self.output = Some((view.clone(), group));
        }
        let mut pass = profile.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Cloud shadows"),
            timestamp_writes: None,
        });
        let size = view.texture().size();
        pass.set_pipeline(&self.projection);
        pass.set_bind_group(0, &self.projection_inputs, &[]);
        pass.set_bind_group(1, &self.output.as_ref().unwrap().1, &[]);
        pass.dispatch_workgroups(size.width.div_ceil(8), size.height.div_ceil(8), 1);
    }

    /// Once per queue submission, after opaque geometry and before water and
    /// post FX. Both views must be single-sampled and have the same extent.
    pub fn record(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        scene: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        frame: &CloudFrame,
    ) {
        self.upload(queue, frame);
        self.compose(device, encoder, scene, depth, None);
    }

    pub(crate) fn distant_sky(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        scene: &wgpu::TextureView,
        depth: &wgpu::TextureView,
    ) {
        self.depth = None;
        let mut sky = self
            .half
            .take()
            .unwrap_or_else(|| half::HalfSky::new(device, &self.shader));
        sky.record(device, encoder, scene, depth, self);
        self.half = Some(sky);
    }

    pub(crate) fn clear_mirror(&mut self) {
        self.mirror = None;
        self.mirror_depth = None;
    }

    pub(crate) fn compose(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        scene: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        reflected_camera: Option<(&wgpu::Buffer, std::ops::Range<u32>)>,
    ) {
        debug_assert_eq!(scene.texture().size(), depth.texture().size());
        let (inputs, depth_cache) = if let Some((camera, _)) = reflected_camera {
            if self.mirror.as_ref().is_none_or(|(old, _)| old != camera) {
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Reflected cloud inputs"),
                    layout: &self.pipeline.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: camera.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: self.reflected_params.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: TextureView(&self.noise),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: Sampler(&self.sampler),
                        },
                    ],
                });
                self.mirror = Some((camera.clone(), group));
            }
            (&self.mirror.as_ref().unwrap().1, &mut self.mirror_depth)
        } else {
            if let Some(sky) = &mut self.half {
                sky.release_targets();
            }
            (&self.inputs, &mut self.depth)
        };
        if depth_cache.as_ref().is_none_or(|(old, _)| old != depth) {
            let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Cloud volume opaque depth"),
                layout: &self.pipeline.get_bind_group_layout(1),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: TextureView(depth),
                }],
            });
            *depth_cache = Some((depth.clone(), binding));
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Cloud volume"),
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
        if let Some((_, rows)) = reflected_camera {
            pass.set_scissor_rect(
                0,
                rows.start,
                scene.texture().width(),
                rows.end - rows.start,
            );
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, inputs, &[]);
        pass.set_bind_group(1, &depth_cache.as_ref().unwrap().1, &[]);
        pass.draw(0..3, 0..1);
    }
}

fn bake_noise(device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder) -> wgpu::TextureView {
    const SIDE: u32 = 64;
    let tile = device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("Cloud noise tile"),
            size: wgpu::Extent3d {
                width: SIDE,
                height: SIDE,
                depth_or_array_layers: SIDE,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default());
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Cloud noise generation"),
        source: wgpu::ShaderSource::Wgsl(NOISE_WGSL.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("Cloud noise generation"),
        layout: None,
        module: &shader,
        entry_point: Some("bake_cloud_noise"),
        compilation_options: Default::default(),
        cache: None,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Cloud noise output"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: TextureView(&tile),
        }],
    });
    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
        label: Some("Cloud noise bake"),
        ..Default::default()
    });
    pass.set_pipeline(&pipeline);
    pass.set_bind_group(0, &group, &[]);
    pass.dispatch_workgroups(SIDE / 4, SIDE / 4, SIDE / 4);
    tile
}
