//! Depth of field, camera motion blur, lens distortion and chromatic aberration.
//! Each active effect draws into a scratch target and copies back into the HDR scene.
use crate::experimental_postfx::SCENE_FORMAT;
use cairn_components::comp_post_process::PostProcessSettings;
use cairn_scene::FlyCamera;
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

const SHADER: &str = include_str!("lens_post.wgsl");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    DepthOfField,
    MotionBlur,
    Geometry,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    clip_to_world: [[f32; 4]; 4],
    world_to_previous: [[f32; 4]; 4],
    eye: [f32; 4],
    forward: [f32; 4],
    focus: [f32; 4],
}

/// Effects of one frame, sampled from the active volumes.
pub(crate) struct Frame {
    uniform: Uniform,
    dof: bool,
    motion: bool,
    geometry: bool,
}

impl Frame {
    /// `previous` is the last frame's view-projection, or `None` after a camera cut.
    pub fn plan(
        settings: &PostProcessSettings,
        camera: &FlyCamera,
        [width, height]: [u32; 2],
        previous: Option<Mat4>,
    ) -> Self {
        let mut s = *settings;
        s.sanitize();
        let aspect = width.max(1) as f32 / height.max(1) as f32;
        let current = camera.view_projection_matrix(aspect);
        let motion = previous.filter(|p| s.motion_blur > 0.0 && *p != current);
        // Relative to image height, so dynamic resolution keeps the look.
        let radius = s.dof_strength * height as f32 * 0.018;
        let eye = camera.position.extend(radius);
        let forward = camera.forward().extend(s.motion_blur);
        Self {
            dof: radius >= 0.5 && !camera.is_2d,
            motion: motion.is_some(),
            geometry: s.lens_distortion != 0.0 || s.chromatic_aberration > 0.0,
            uniform: Uniform {
                clip_to_world: current.inverse().to_cols_array_2d(),
                world_to_previous: motion.unwrap_or(current).to_cols_array_2d(),
                eye: eye.to_array(),
                forward: forward.to_array(),
                focus: [
                    s.focus_distance,
                    s.focus_range,
                    s.lens_distortion,
                    s.chromatic_aberration,
                ],
            },
        }
    }

    pub fn active(&self) -> bool {
        self.dof || self.motion || self.geometry
    }

    fn enabled(&self, effect: Effect) -> bool {
        match effect {
            Effect::DepthOfField => self.dof,
            Effect::MotionBlur => self.motion,
            Effect::Geometry => self.geometry,
        }
    }
}

/// Last view, used to derive camera motion.
#[derive(Default)]
pub(crate) struct ViewHistory(Option<(Mat4, Vec3, Vec3)>);

impl ViewHistory {
    /// Returns the previous view-projection unless the camera jumped.
    pub fn advance(&mut self, camera: &FlyCamera, aspect: f32) -> Option<Mat4> {
        let now = (
            camera.view_projection_matrix(aspect),
            camera.position,
            camera.forward(),
        );
        let old = self.0.replace(now)?;
        let cut = old.1.distance_squared(now.1) > 9.0 || old.2.dot(now.2) < 0.866;
        (!cut).then_some(old.0)
    }
}

pub(crate) struct LensPost {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pipelines: [(Effect, wgpu::RenderPipeline); 3],
    scratch: Option<wgpu::Texture>,
}

impl LensPost {
    pub fn supported(scene: &wgpu::Texture, depth: &wgpu::TextureView) -> bool {
        use wgpu::TextureUsages as U;
        scene.format() == SCENE_FORMAT
            && scene.usage().contains(U::TEXTURE_BINDING | U::COPY_DST)
            && depth.texture().usage().contains(U::TEXTURE_BINDING)
            && depth.texture().sample_count() == 1
            && depth.texture().size() == scene.size()
    }

    pub fn new(device: &wgpu::Device) -> Self {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let texture = |sample_type| wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Lens effects"),
            entries: &[
                entry(
                    0,
                    texture(wgpu::TextureSampleType::Float { filterable: true }),
                ),
                entry(
                    1,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                entry(
                    2,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                entry(3, texture(wgpu::TextureSampleType::Depth)),
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Lens effects"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Lens effects"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipelines = [
            (Effect::DepthOfField, "depth_of_field"),
            (Effect::MotionBlur, "motion_blur"),
            (Effect::Geometry, "lens_geometry"),
        ]
        .map(|(effect, entry_point)| {
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry_point),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry_point),
                    compilation_options: Default::default(),
                    targets: &[Some(SCENE_FORMAT.into())],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });
            (effect, pipeline)
        });
        Self {
            layout,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Lens effects"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            pipelines,
            scratch: None,
        }
    }

    /// Runs the active ones of `effects` in the given order.
    pub fn record(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        scene: &wgpu::Texture,
        depth: &wgpu::TextureView,
        frame: &Frame,
        effects: &[Effect],
    ) {
        if !effects.iter().any(|&e| frame.enabled(e)) {
            return;
        }
        if self
            .scratch
            .as_ref()
            .is_none_or(|t| t.size() != scene.size())
        {
            self.scratch = Some(device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Lens effects scratch"),
                size: scene.size(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: SCENE_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            }));
        }
        let scratch = self.scratch.as_ref().expect("created above");
        let target = scratch.create_view(&Default::default());
        let source = scene.create_view(&Default::default());
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Lens effects"),
            contents: bytemuck::bytes_of(&frame.uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Lens effects"),
            layout: &self.layout,
            entries: &[
                entry(0, wgpu::BindingResource::TextureView(&source)),
                entry(1, wgpu::BindingResource::Sampler(&self.sampler)),
                entry(2, uniform.as_entire_binding()),
                entry(3, wgpu::BindingResource::TextureView(depth)),
            ],
        });
        for &effect in effects.iter().filter(|&&e| frame.enabled(e)) {
            let pipeline = self.pipelines.iter().find(|(e, _)| *e == effect);
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Cairn lens effect"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                pass.set_pipeline(&pipeline.expect("one pipeline per effect").1);
                pass.set_bind_group(0, &group, &[]);
                pass.draw(0..3, 0..1);
            }
            encoder.copy_texture_to_texture(
                scratch.as_image_copy(),
                scene.as_image_copy(),
                scene.size(),
            );
        }
    }
}

#[cfg(test)]
#[path = "lens_post_tests.rs"]
mod tests;
