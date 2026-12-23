//! Full-resolution, single-frame screen-space reflections for the opaque HDR pass.
//! The existing forward lighting, including its indirect specular term, is the
//! fallback. See README.md for the four outputs required only by the SSR variant.

use crate::{DepthTexture, experimental_postfx::SCENE_FORMAT, ssr::SsrSettings};
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

const SHADER: &str = include_str!("reflect.wgsl");
/// Append to the opaque shader variant and return ssr_surface(...) from its shaded path.
pub const FORWARD_WGSL: &str = include_str!("surface.wgsl");
const CAMERA_PREFIX: u64 = 3 * 64 + 16;

mod forward;
pub use forward::opaque_variant;

/// Matching formats for the sky and mesh pipelines in the same render pass.
pub fn color_targets(sky: bool) -> [Option<wgpu::ColorTargetState>; 4] {
    std::array::from_fn(|i| {
        Some(wgpu::ColorTargetState {
            format: SCENE_FORMAT,
            blend: None,
            write_mask: if sky && i != 0 {
                wgpu::ColorWrites::empty()
            } else {
                wgpu::ColorWrites::ALL
            },
        })
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
#[repr(C, align(16))]
struct Params {
    march: [f32; 4],
    fade: [f32; 4],
    angles: [f32; 4],
    steps: u32,
    bisections: u32,
    jitter: f32,
    _padding: u32,
}

impl Params {
    fn new(settings: &SsrSettings) -> Option<Self> {
        settings.validate().ok()?;
        let s = settings.sanitized();
        if !s.enabled
            || s.max_steps == 0
            || s.max_roughness == 0.0
            || s.intensity == 0.0
            || s.depth_bias >= s.max_distance
        {
            return None;
        }
        Some(Self {
            march: [s.max_distance, s.stride, s.stride_growth, s.depth_bias],
            fade: [
                s.thickness,
                s.edge_fade_margin,
                s.roughness_fade_start,
                s.max_roughness,
            ],
            angles: [
                s.grazing_fade_start,
                s.facing_camera_fade_start,
                s.facing_camera_fade_end,
                s.intensity,
            ],
            // Cap user-edited settings at the Ultra tier. Stable spatial jitter only.
            steps: s.max_steps.min(128),
            bisections: s.binary_search_steps.min(10),
            jitter: s.jitter,
            _padding: 0,
        })
    }
}

struct Inputs {
    views: [wgpu::TextureView; 4],
    camera: wgpu::Buffer,
    depth: wgpu::TextureView,
    params: Params,
    group: wgpu::BindGroup,
}

impl Inputs {
    fn new(
        device: &wgpu::Device,
        pipeline: &wgpu::RenderPipeline,
        camera: &wgpu::Buffer,
        depth: &wgpu::TextureView,
        params: Params,
        previous: Option<Self>,
    ) -> Self {
        let size = depth.texture().size();
        let views = if let Some(old) = previous.filter(|old| old.views[0].texture().size() == size)
        {
            old.views
        } else {
            [
                "SSR opaque HDR",
                "SSR normal and roughness",
                "SSR fallback radiance",
                "SSR specular response",
            ]
            .map(|label| {
                device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some(label),
                        size,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: SCENE_FORMAT,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    })
                    .create_view(&Default::default())
            })
        };
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Cairn SSR settings"),
            usage: wgpu::BufferUsages::UNIFORM,
            contents: bytemuck::bytes_of(&params),
        });
        let texture = |binding, view| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Cairn SSR inputs"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: camera,
                        offset: 0,
                        size: wgpu::BufferSize::new(CAMERA_PREFIX),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: uniform.as_entire_binding(),
                },
                texture(2, depth),
                texture(3, &views[0]),
                texture(4, &views[1]),
                texture(5, &views[2]),
                texture(6, &views[3]),
            ],
        });
        Self {
            views,
            camera: camera.clone(),
            depth: depth.clone(),
            params,
            group,
        }
    }
}

/// Keep one per viewport. Skipping prepare/encode leaves the original renderer intact.
pub struct ScreenReflectPass {
    pipeline: wgpu::RenderPipeline,
    inputs: Option<Inputs>,
}

impl ScreenReflectPass {
    /// Check this before creating the two additional sky/mesh pipeline variants.
    pub fn supported(device: &wgpu::Device) -> bool {
        let limits = device.limits();
        limits.max_color_attachments >= 4 && limits.max_color_attachment_bytes_per_sample >= 32
    }

    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cairn SSR"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Cairn SSR resolve"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("fullscreen"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("resolve"),
                targets: &color_targets(false)[..1],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            multisample: Default::default(),
            depth_stencil: None,
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            inputs: None,
        }
    }

    /// Call before drawing. On None use the unmodified single-target sky and mesh paths.
    /// Supply full, base-mip views. The camera is the renderer's CameraUniform buffer.
    pub fn prepare<'a>(
        &'a mut self,
        device: &wgpu::Device,
        camera: &wgpu::Buffer,
        depth: &wgpu::TextureView,
        destination: &'a wgpu::TextureView,
        settings: &SsrSettings,
    ) -> Option<Frame<'a>> {
        let params = Params::new(settings)?;
        let z = depth.texture();
        let dst = destination.texture();
        if !Self::supported(device)
            || z.size() != dst.size()
            || z.dimension() != wgpu::TextureDimension::D2
            || dst.dimension() != wgpu::TextureDimension::D2
            || z.size().depth_or_array_layers != 1
            || z.sample_count() != 1
            || dst.sample_count() != 1
            || z.format() != DepthTexture::FORMAT
            || dst.format() != SCENE_FORMAT
            || !z.usage().contains(
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            )
            || !dst.usage().contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
            || !camera.usage().contains(wgpu::BufferUsages::UNIFORM)
            || camera.size() < CAMERA_PREFIX
        {
            return None;
        }
        if !self
            .inputs
            .as_ref()
            .is_some_and(|i| i.params == params && &i.depth == depth && &i.camera == camera)
        {
            self.inputs = Some(Inputs::new(
                device,
                &self.pipeline,
                camera,
                depth,
                params,
                self.inputs.take(),
            ));
        }
        Some(Frame {
            pipeline: &self.pipeline,
            inputs: self.inputs.as_ref()?,
            destination,
        })
    }
}

/// One opaque pass followed by a single fullscreen draw into the post-FX scene view.
#[must_use = "render the opaque attachments, end the pass and call encode"]
pub struct Frame<'a> {
    pipeline: &'a wgpu::RenderPipeline,
    inputs: &'a Inputs,
    destination: &'a wgpu::TextureView,
}

impl Frame<'_> {
    pub fn color_attachments(
        &self,
        clear: wgpu::Color,
    ) -> [Option<wgpu::RenderPassColorAttachment<'_>>; 4] {
        std::array::from_fn(|i| {
            Some(wgpu::RenderPassColorAttachment {
                view: &self.inputs.views[i],
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(if i == 0 {
                        clear
                    } else {
                        wgpu::Color::TRANSPARENT
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })
        })
    }

    /// End the opaque pass first. This never reads the destination or writes scene depth.
    pub fn encode(self, encoder: &mut wgpu::CommandEncoder) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Cairn SSR"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: self.destination,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(self.pipeline);
        pass.set_bind_group(0, &self.inputs.group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests;
