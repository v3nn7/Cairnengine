//! Opt-in HDR bloom between scene rendering (including water) and PostFx.
//! Record exposure metering first. See INTEGRATION.md for ordering and cost.

mod plan;
pub use plan::{Budget, MAX_LEVELS, Plan, Settings, Skip};

use crate::experimental_postfx::{SCENE_FORMAT, Settings as PostSettings};
use wgpu::util::DeviceExt;

const SHADER: &str = include_str!("bloom.wgsl");
const UNIFORM_BYTES: u64 = size_of::<[[f32; 4]; 2]>() as u64;

fn supported(l: &wgpu::Limits) -> bool {
    l.max_bind_groups >= 1
        && l.max_bindings_per_bind_group >= 4
        && l.max_sampled_textures_per_shader_stage >= 2
        && l.max_samplers_per_shader_stage >= 1
        && l.max_uniform_buffers_per_shader_stage >= 1
        && l.max_uniform_buffer_binding_size >= UNIFORM_BYTES
        && l.max_buffer_size >= UNIFORM_BYTES
        && l.max_color_attachments >= 1
        && l.max_color_attachment_bytes_per_sample >= 8
}

fn validate_scene(scene: &wgpu::Texture) -> Result<(), Skip> {
    let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
    if scene.format() != SCENE_FORMAT
        || scene.dimension() != wgpu::TextureDimension::D2
        || scene.size().depth_or_array_layers != 1
        || scene.sample_count() != 1
        || scene.mip_level_count() != 1
        || !scene.usage().contains(usage)
    {
        return Err(Skip::UnsupportedTexture);
    }
    Ok(())
}

/// Own one instance per device and viewport. No queue writes or submissions.
pub struct HdrBloom {
    device: wgpu::Device,
    max_dimension: u32,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    prefilter: wgpu::RenderPipeline,
    reduce: wgpu::RenderPipeline,
    reconstruct: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
    frame: Option<Frame>,
}

struct Frame {
    levels: Vec<wgpu::TextureView>,
    output: wgpu::TextureView,
    scene: wgpu::Texture,
    settings: Settings,
    // Entry 0 samples the scene. Entry i+1 samples pyramid level i.
    inputs: Vec<wgpu::BindGroup>,
}

impl Frame {
    fn new(device: &wgpu::Device, scene: &wgpu::Texture, count: u8, settings: Settings) -> Self {
        let make_view = |label, [width, height]: [u32; 2], usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: SCENE_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let mut size = [scene.width(), scene.height()];
        let output = make_view("Bloom composite", size, wgpu::TextureUsages::COPY_SRC);
        let levels = (0..count)
            .map(|_| {
                size = plan::half(size);
                make_view("Bloom level", size, wgpu::TextureUsages::TEXTURE_BINDING)
            })
            .collect();
        Self {
            levels,
            output,
            scene: scene.clone(),
            settings,
            inputs: Vec::new(),
        }
    }

    fn bind(
        &mut self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        scene: &wgpu::Texture,
        settings: Settings,
    ) {
        if !self.inputs.is_empty() && &self.scene == scene && self.settings == settings {
            return;
        }
        // Immutable uniforms let different views be recorded in one encoder.
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Bloom settings"),
            contents: bytemuck::bytes_of(&settings.uniform()),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let original = scene.create_view(&Default::default());
        self.inputs.clear();
        for source in std::iter::once(&original).chain(&self.levels) {
            let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
            self.inputs
                .push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Bloom input"),
                    layout,
                    entries: &[
                        entry(0, wgpu::BindingResource::TextureView(source)),
                        entry(1, wgpu::BindingResource::Sampler(sampler)),
                        entry(2, uniform.as_entire_binding()),
                        entry(3, wgpu::BindingResource::TextureView(&original)),
                    ],
                }));
        }
        self.scene = scene.clone();
        self.settings = settings;
    }
}

impl HdrBloom {
    pub fn new(device: &wgpu::Device) -> Result<Self, Skip> {
        let limits = device.limits();
        if !supported(&limits) {
            return Err(Skip::DeviceLimits);
        }
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let texture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Bloom bindings"),
            entries: &[
                entry(0, texture),
                entry(
                    1,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                entry(
                    2,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(UNIFORM_BYTES),
                    },
                ),
                entry(3, texture),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Bloom layout"),
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Bloom linear clamp"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cairn HDR bloom"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = |name, blend: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("fullscreen"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(name),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: SCENE_FORMAT,
                        blend: blend.then_some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: if blend {
                            wgpu::ColorWrites::COLOR
                        } else {
                            wgpu::ColorWrites::ALL
                        },
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        Ok(Self {
            device: device.clone(),
            max_dimension: limits.max_texture_dimension_2d,
            layout,
            sampler,
            prefilter: pipeline("prefilter", false),
            reduce: pipeline("reduce", false),
            reconstruct: pipeline("reconstruct", true),
            composite: pipeline("composite", false),
            frame: None,
        })
    }

    /// Record once after the last HDR draw and any histogram pass. Supply the
    /// full texture from PostFx::prepare and the same PostFx settings. A skip
    /// records nothing, releases cached targets and leaves the scene untouched.
    pub fn record(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        scene: &wgpu::Texture,
        post: PostSettings,
        settings: Settings,
        budget: Budget,
    ) -> Result<Plan, Skip> {
        let settings = settings.sanitized();
        let plan = post
            .exposure_ev
            .ok_or(Skip::NonHdr)
            .and_then(|_| validate_scene(scene))
            .and_then(|_| {
                Plan::new(
                    [scene.width(), scene.height()],
                    self.max_dimension,
                    settings,
                    budget,
                )
            })
            .inspect_err(|_| self.frame = None)?;

        if self.frame.as_ref().is_some_and(|f| {
            f.scene.size() != scene.size() || f.levels.len() != usize::from(plan.levels)
        }) {
            self.frame = None;
        }
        let frame = self
            .frame
            .get_or_insert_with(|| Frame::new(&self.device, scene, plan.levels, settings));
        frame.bind(&self.device, &self.layout, &self.sampler, scene, settings);

        let mut draw = |label,
                        pipeline: &wgpu::RenderPipeline,
                        input: usize,
                        target: &wgpu::TextureView,
                        load| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &frame.inputs[input], &[]);
            pass.draw(0..3, 0..1);
        };
        let clear = wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT);
        draw(
            "Bloom extraction",
            &self.prefilter,
            0,
            &frame.levels[0],
            clear,
        );
        for (i, level) in frame.levels.iter().enumerate().skip(1) {
            draw("Bloom reduction", &self.reduce, i, level, clear);
        }
        for i in (1..frame.levels.len()).rev() {
            draw(
                "Bloom reconstruction",
                &self.reconstruct,
                i + 1,
                &frame.levels[i - 1],
                wgpu::LoadOp::Load,
            );
        }
        draw("Bloom composite", &self.composite, 1, &frame.output, clear);
        // PostFx owns a bind group referencing this exact scene texture.
        // A separate output avoids simultaneous sampling and rendering.
        encoder.copy_texture_to_texture(
            frame.output.texture().as_image_copy(),
            scene.as_image_copy(),
            scene.size(),
        );
        Ok(plan)
    }
}

#[cfg(test)]
mod tests;
