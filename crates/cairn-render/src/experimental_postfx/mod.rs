//! One-pass HDR filmic resolve and spatial AA for Cairn's forward scene.
//! See README.md for integration, especially the two input conventions.
use cairn_components::comp_post_process::{PostProcessSettings, ToneCurve};
use wgpu::util::DeviceExt;

/// Alternative current-frame spatial filters; none runs when temporal AA is active.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpatialAaMode {
    Off,
    #[default]
    Tangent,
    /// Original fast approximate anti-aliasing; FXAA-inspired, not NVIDIA code.
    FastApproximate,
}
fn aa_uniform(value: f32, mode: SpatialAaMode) -> f32 {
    match mode {
        SpatialAaMode::Off => 0.0,
        SpatialAaMode::Tangent => value,
        SpatialAaMode::FastApproximate => -value,
    }
}

pub const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const SHADER: &str = include_str!("resolve.wgsl");

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// None accepts Cairn's existing, already tone-mapped linear output.
    /// Some(ev) requires unmapped scene-linear radiance from both sky and mesh.
    pub exposure_ev: Option<f32>,
    /// Strength of the spatial filter in [0, 1]. Zero reads only the center.
    pub aa: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            exposure_ev: None,
            aa: 1.0,
        }
    }
}

impl Settings {
    /// Preserve debug shading, still honoring the output transfer function.
    pub const BYPASS: Self = Self {
        exposure_ev: None,
        aa: 0.0,
    };

    /// Apply exposure and the filmic curve before spatial filtering.
    pub fn filmic(exposure_ev: f32) -> Self {
        Self {
            exposure_ev: Some(exposure_ev),
            ..Self::default()
        }
    }

    fn uniform(self, format: wgpu::TextureFormat) -> [f32; 4] {
        let gain = match self.exposure_ev {
            None => 0.0,
            Some(ev) if ev.is_finite() => ev.clamp(-16.0, 16.0).exp2(),
            Some(_) => 1.0,
        };
        let aa = if self.aa.is_finite() {
            self.aa.clamp(0.0, 1.0)
        } else {
            0.0
        };
        // Match the display transfer of Cairn's preferred sRGB surface on
        // plain 8-bit swapchains. Float destinations keep linear values.
        let manual_srgb = matches!(
            format,
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm
        );
        [gain, aa, if manual_srgb { 1.0 } else { 0.0 }, 0.0]
    }
}

fn sharpen_strength(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Color grading applied by the filmic resolve. `None` in [`PostFx::set_grade`] is a no-op.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grade {
    pub tone_curve: ToneCurve,
    /// Linear channel multipliers, white balance included.
    pub balance: [f32; 3],
    pub contrast: f32,
    pub saturation: f32,
    pub hue_degrees: f32,
    pub lift: f32,
    pub gamma: f32,
    pub gain: f32,
    pub grain: f32,
    /// Changes the grain pattern between frames.
    pub grain_seed: f32,
}

impl Grade {
    /// `None` when the settings do not change a single pixel.
    pub fn from_volume(v: &PostProcessSettings, grain_seed: f32) -> Option<Self> {
        let mut v = *v;
        v.sanitize();
        // Opposing red/blue and green/magenta gains, normalized to keep gray brightness.
        let white = [
            0.4 * v.temperature + 0.15 * v.tint,
            -0.3 * v.tint,
            -0.4 * v.temperature + 0.15 * v.tint,
        ]
        .map(f32::exp2);
        let luma = 0.2126 * white[0] + 0.7152 * white[1] + 0.0722 * white[2];
        let luma = if white == [1.0; 3] { 1.0 } else { luma };
        let grade = Self {
            tone_curve: v.tone_curve,
            balance: std::array::from_fn(|i| white[i] / luma * v.color_filter[i]),
            contrast: v.contrast.min(4.0),
            saturation: v.saturation.min(4.0),
            hue_degrees: v.hue_shift,
            lift: v.lift,
            gamma: v.gamma,
            gain: v.gain,
            grain: v.film_grain,
            grain_seed: if v.film_grain > 0.0 { grain_seed } else { 0.0 },
        };
        (grade != Self::NEUTRAL).then_some(grade)
    }

    const NEUTRAL: Self = Self {
        tone_curve: ToneCurve::Filmic,
        balance: [1.0; 3],
        contrast: 1.0,
        saturation: 1.0,
        hue_degrees: 0.0,
        lift: 0.0,
        gamma: 1.0,
        gain: 1.0,
        grain: 0.0,
        grain_seed: 0.0,
    };

    fn uniform(grade: Option<Self>) -> [[f32; 4]; 4] {
        let g = grade.unwrap_or(Self::NEUTRAL);
        let [r, gr, b] = g.balance;
        let curve = match g.tone_curve {
            ToneCurve::Filmic => 0.0,
            ToneCurve::Aces => 1.0,
            ToneCurve::Reinhard => 2.0,
            ToneCurve::AgX => 3.0,
            ToneCurve::Neutral => 4.0,
        };
        [
            [r, gr, b, if grade.is_some() { 1.0 } else { 0.0 }],
            [g.contrast, g.saturation, g.hue_degrees.to_radians(), curve],
            [g.lift, 1.0 / g.gamma, g.gain, g.grain],
            [g.grain_seed, 0.0, 0.0, 0.0],
        ]
    }

    fn bind(
        device: &wgpu::Device,
        pipeline: &wgpu::RenderPipeline,
        uniform: &[[f32; 4]; 4],
    ) -> wgpu::BindGroup {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Cairn color grade"),
            contents: bytemuck::bytes_of(uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Cairn color grade"),
            layout: &pipeline.get_bind_group_layout(1),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        })
    }
}

struct Input {
    view: wgpu::TextureView,
    uniform: [f32; 4],
    binding: wgpu::BindGroup,
}

impl Input {
    fn new(
        device: &wgpu::Device,
        pipeline: &wgpu::RenderPipeline,
        view: wgpu::TextureView,
        uniform: [f32; 4],
    ) -> Self {
        // Immutable settings let two views with different exposures share
        // one submission without a later queue write changing the first draw.
        let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Cairn post settings"),
            contents: bytemuck::bytes_of(&uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Cairn post input"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: params.as_entire_binding(),
                },
            ],
        });
        Self {
            view,
            uniform,
            binding,
        }
    }
}

/// Reuse one instance per device, destination format and viewport.
pub struct PostFx {
    pipeline: wgpu::RenderPipeline,
    format: wgpu::TextureFormat,
    input: Option<Input>,
    contrast_sharpen: f32,
    aa_mode: SpatialAaMode,
    grade: ([[f32; 4]; 4], wgpu::BindGroup),
}

impl PostFx {
    /// Pass the final view's format. Use SCENE_FORMAT for sky and mesh pipelines.
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cairn filmic and spatial AA"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Cairn post resolve"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("fullscreen"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("resolve"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let neutral = Grade::uniform(None);
        let binding = Grade::bind(device, &pipeline, &neutral);
        Self {
            pipeline,
            format,
            input: None,
            contrast_sharpen: 0.0,
            aa_mode: SpatialAaMode::Tangent,
            grade: (neutral, binding),
        }
    }

    /// Affects the scene-linear filmic path only, like sharpening.
    pub fn set_grade(&mut self, device: &wgpu::Device, grade: Option<Grade>) {
        self.set_scene_grade(device, grade, false);
    }

    pub(crate) fn set_scene_grade(
        &mut self,
        device: &wgpu::Device,
        grade: Option<Grade>,
        vegetation: bool,
    ) {
        let mut uniform = Grade::uniform(grade);
        uniform[3][1] = if vegetation { 1. } else { 0. };
        if self.grade.0 != uniform {
            self.grade = (uniform, Grade::bind(device, &self.pipeline, &uniform));
        }
    }

    /// Select a spatial fallback. Settings::aa == 0 always disables it, including TAA frames.
    pub fn set_spatial_aa_mode(&mut self, mode: SpatialAaMode) {
        self.aa_mode = mode;
    }

    /// Original contrast-adaptive detail enhancement, not AMD FidelityFX CAS.
    /// OFF at zero; strength is finite and clamped to [0,1]. It is applied only
    /// to the scene-linear filmic path, never diagnostic/already mapped views.
    pub fn set_contrast_sharpen(&mut self, strength: f32) {
        self.contrast_sharpen = sharpen_strength(strength);
    }

    /// Render the opaque scene to this single-sampled attachment with Store.
    /// Size changes replace the attachment. Stable frames allocate nothing.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        settings: Settings,
    ) -> &wgpu::TextureView {
        let size = wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        };
        let mut uniform = settings.uniform(self.format);
        uniform[1] = aa_uniform(uniform[1], self.aa_mode);
        if settings.exposure_ev.is_some() {
            uniform[3] = self.contrast_sharpen;
        }
        match &mut self.input {
            Some(input) if input.view.texture().size() == size => {
                if input.uniform != uniform {
                    *input = Input::new(device, &self.pipeline, input.view.clone(), uniform);
                }
            }
            _ => {
                let view = device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("Cairn post scene"),
                        size,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: SCENE_FORMAT,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING
                            | wgpu::TextureUsages::COPY_DST
                            | wgpu::TextureUsages::COPY_SRC,
                        view_formats: &[],
                    })
                    .create_view(&Default::default());
                self.input = Some(Input::new(device, &self.pipeline, view, uniform));
            }
        }
        &self.input.as_ref().unwrap().view
    }

    /// End the scene pass first. The destination must be distinct, single
    /// sampled and the same size. Draw grid and UI after this call.
    pub fn encode(&self, encoder: &mut wgpu::CommandEncoder, destination: &wgpu::TextureView) {
        self.resolve(encoder, destination, None);
    }
    pub(crate) fn resolve_pipeline(&self) -> &wgpu::RenderPipeline {
        &self.pipeline
    }
    pub(crate) fn meter_input(&self) -> Option<(&wgpu::TextureView, [f32; 4])> {
        self.input.as_ref().map(|i| (&i.view, i.uniform))
    }
    pub(crate) fn resolve(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        destination: &wgpu::TextureView,
        binding: Option<&wgpu::BindGroup>,
    ) {
        let input = self
            .input
            .as_ref()
            .expect("call PostFx::prepare before encode");
        debug_assert_eq!(destination.texture().size(), input.view.texture().size());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Cairn post resolve"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: destination,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, binding.unwrap_or(&input.binding), &[]);
        pass.set_bind_group(1, &self.grade.1, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests;
