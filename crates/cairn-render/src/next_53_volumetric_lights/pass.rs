use super::{Frame, VOLUME_WGSL, plan::Uniform};
use crate::experimental_postfx::SCENE_FORMAT;

/// Optional specialization. Use exactly the values applied to sky and surface.
#[derive(Clone, Copy, Debug)]
pub struct Mist {
    pub base_m: f32,
    pub height_m: f32,
    pub extinction_per_m: f32,
    pub range_m: f32,
}

impl Mist {
    pub fn overrides(self) -> Option<[(&'static str, f64); 4]> {
        let constants = [
            ("CA_MIST_BASE_M", self.base_m as f64),
            ("CA_MIST_HEIGHT_M", self.height_m as f64),
            ("CA_MIST_EXTINCTION", self.extinction_per_m as f64),
            ("CA_MIST_RANGE_M", self.range_m as f64),
        ];
        (constants.iter().all(|(_, n)| n.is_finite())
            && self.height_m > 0.0
            && self.extinction_per_m >= 0.0
            && self.range_m >= 0.0)
            .then_some(constants)
    }
}

/// One persistent instance per view. No intermediate color or history texture.
pub struct VolumePass {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    occluders: Option<wgpu::BindGroup>,
    bindings: Option<(wgpu::TextureView, wgpu::BindGroup)>,
}

impl VolumePass {
    /// None for mist inherits the shared shader's defaults. Invalid overrides
    /// return None before allocating resources.
    pub fn new(device: &wgpu::Device, mist: Option<Mist>) -> Option<Self> {
        Self::new_with_visibility(device, mist, None)
    }
    pub fn new_with_visibility(
        device: &wgpu::Device,
        mist: Option<Mist>,
        visibility: Option<(&str, &[wgpu::BindGroupEntry])>,
    ) -> Option<Self> {
        let overrides = match mist {
            Some(m) => Some(m.overrides()?),
            None => None,
        };
        let shader_source = visibility.map(|(recv, _)| {
            let mut s = VOLUME_WGSL
                .replace(
                    "fn vl_integrate(source:",
                    "fn vl_integrate(slot:u32,source:",
                )
                .replace(
                    "vl_integrate(vl.lamps[in.slot]",
                    "vl_integrate(in.slot,vl.lamps[in.slot]",
                )
                .replace(
                    "let weight = lit * cone * window",
                    "let weight = vl_visibility(slot,from_plate) * lit * cone * window",
                );
            s.push_str(recv);
            s.push_str(
                r#"
@group(1) @binding(1) var vl_cmp: sampler_comparison;
fn vl_visibility(slot:u32,delta:vec3f)->f32{
    let l=lls_lights[slot];if l.mode.z<0.0 {return 1.0;}
    let d=length(delta);if d<=l.lens.x{return 1.0;}
    let p=lls_project(slot,delta/d);let z=d*p.z;if z<=l.lens.x{return 1.0;}
    let shadow_z=l.lens.y/(l.lens.y-l.lens.x)*(1.0-l.lens.x/z);
    return textureSampleCompareLevel(lls_atlas,vl_cmp,p.xy,shadow_z-0.00012);
}"#,
            );
            s
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cairn local single scattering"),
            source: wgpu::ShaderSource::Wgsl(
                shader_source.as_deref().unwrap_or(VOLUME_WGSL).into(),
            ),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Cairn additive volumetric lights"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_volume"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_volume"),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: overrides.as_ref().map_or(&[], |c| c.as_slice()),
                    ..Default::default()
                },
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent::REPLACE,
                    }),
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Cairn volumetric light frame"),
            size: size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let occluders = visibility.map(|(_, entries)| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Cairn mist shadow atlas"),
                layout: &pipeline.get_bind_group_layout(1),
                entries,
            })
        });
        Some(Self {
            occluders,
            pipeline,
            uniform,
            bindings: None,
        })
    }

    /// Record once per queue submission, using full, single-mip texture views.
    /// Returns false for stale extents or incompatible attachments.
    #[must_use]
    pub fn record(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        scene: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        frame: &Frame,
    ) -> bool {
        let color = scene.texture();
        let z = depth.texture();
        if [color.width(), color.height()] != frame.size
            || color.size() != z.size()
            || color.sample_count() != 1
            || z.sample_count() != 1
            || color.format() != SCENE_FORMAT
            || z.format() != crate::depth::DepthTexture::FORMAT
            || !color
                .usage()
                .contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
            || !z.usage().contains(wgpu::TextureUsages::TEXTURE_BINDING)
        {
            return false;
        }
        if self.bindings.as_ref().is_none_or(|(old, _)| old != depth) {
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Cairn volumetric light inputs"),
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(depth),
                    },
                ],
            });
            self.bindings = Some((depth.clone(), group));
        }
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&frame.uniform));
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Cairn volumetric lights"),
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
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bindings.as_ref().unwrap().1, &[]);
        if let Some(g) = &self.occluders {
            pass.set_bind_group(1, g, &[]);
        }
        for draw in &frame.draws[..frame.report().draws as usize] {
            let [x, y, w, h] = draw.rect;
            pass.set_scissor_rect(x, y, w, h);
            pass.draw(0..3, draw.slot..draw.slot + 1);
        }
        true
    }
}
