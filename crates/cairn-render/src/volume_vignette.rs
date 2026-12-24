//! Camera-volume vignette as a destination multiply after the existing resolve.
//! Uses the render-target blend unit; no sampled texture, auxiliary target,
//! depth buffer, or change to the metered PostFx uniform ABI.
use wgpu::util::DeviceExt;
const SHADER: &str = include_str!("volume_vignette.wgsl");
pub(crate) struct VignettePass {
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    cached: Option<([f32; 4], wgpu::BindGroup)>,
}
impl VignettePass {
    pub fn supported(format: wgpu::TextureFormat) -> bool {
        matches!(
            format,
            wgpu::TextureFormat::Rgba8Unorm
                | wgpu::TextureFormat::Rgba8UnormSrgb
                | wgpu::TextureFormat::Bgra8Unorm
                | wgpu::TextureFormat::Bgra8UnormSrgb
                | wgpu::TextureFormat::Rgba16Float
        )
    }
    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cairn volume vignette"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Cairn volume vignette multiply"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::Dst,
                            dst_factor: wgpu::BlendFactor::Zero,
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
        Self {
            format,
            pipeline,
            cached: None,
        }
    }
    pub fn record(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        intensity: f32,
        smoothness: f32,
    ) {
        let size = target.texture().size();
        let data = uniform(intensity, smoothness, size.width, size.height, self.format);
        if data[0] == 0.0 {
            return;
        }
        if self.cached.as_ref().is_none_or(|(old, _)| *old != data) {
            // Immutable buffer per distinct setting, safe across recorded frames
            // and multiple resolves sharing one command submission.
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Volume vignette constants"),
                contents: bytemuck::bytes_of(&data),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Volume vignette controls"),
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            });
            self.cached = Some((data, group));
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Cairn global/local vignette"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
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
        pass.set_bind_group(0, &self.cached.as_ref().unwrap().1, &[]);
        pass.draw(0..3, 0..1);
    }
}
fn uniform(
    intensity: f32,
    smoothness: f32,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
) -> [f32; 4] {
    let v = if intensity.is_finite() {
        intensity.clamp(0., 1.)
    } else {
        0.
    };
    let soft = if smoothness.is_finite() {
        smoothness.clamp(0.01, 1.)
    } else {
        0.5
    };
    let aspect = width.max(1) as f32 / height.max(1) as f32;
    let manual_srgb = if matches!(
        format,
        wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm
    ) {
        1.
    } else {
        0.
    };
    [v, soft, aspect, manual_srgb]
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vignette_shader_valid_and_inputs_bounded() {
        let m = naga::front::wgsl::parse_str(SHADER).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&m)
        .unwrap();
        assert_eq!(
            uniform(
                f32::NAN,
                f32::INFINITY,
                0,
                0,
                wgpu::TextureFormat::Rgba8UnormSrgb
            ),
            [0., 0.5, 1., 0.]
        );
        assert_eq!(
            uniform(9., -3., 1280, 720, wgpu::TextureFormat::Bgra8Unorm),
            [1., 0.01, 1280. / 720., 1.]
        );
    }
    #[test]
    fn vignette_matches_cpu_curve_convention() {
        let settings = crate::tonemap_pass::VignetteSettings {
            enabled: true,
            intensity: 0.6,
            smoothness: 0.5,
            roundness: 1.0,
        };
        use crate::tonemap_pass::compute_vignette_factor as factor;
        assert_eq!(factor(0.5, 0.5, 16. / 9., &settings), 1.0);
        assert!(factor(0., 0., 16. / 9., &settings) < 0.41);
        assert!(factor(0.75, 0.5, 16. / 9., &settings) < factor(0.65, 0.5, 16. / 9., &settings));
    }
}
