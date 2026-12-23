//! Per-view automatic exposure for `experimental_postfx`.
//! See README.md for the integration point inside PostFx, before its draw.

mod meter;
pub use meter::{BIN_COUNT, ExposureHistory, Histogram, Settings};

const SHADER: &str = include_str!("exposure.wgsl");
const HISTORY_BYTES: u64 = 32;
const HISTOGRAM_BYTES: u64 = (BIN_COUNT * size_of::<u32>()) as u64;
type Frame = [[f32; 4]; 3];

struct Input {
    scene: wgpu::TextureView,
    histogram: wgpu::BindGroup,
    resolve: wgpu::BindGroup,
}

/// Keep one meter per camera/viewport and resolve pipeline. The only readback
/// in this module is in the opt-in GPU test.
pub struct AutoExposure {
    pub settings: Settings,
    histogram: wgpu::ComputePipeline,
    adapt: wgpu::ComputePipeline,
    adapt_binding: wgpu::BindGroup,
    resolve_layout: wgpu::BindGroupLayout,
    bins: wgpu::Buffer,
    frame: wgpu::Buffer,
    history: wgpu::Buffer,
    input: Option<Input>,
}

impl AutoExposure {
    /// Pass the exact pipeline owned by PostFx (it uses an inferred layout).
    pub fn new(device: &wgpu::Device, resolve: &wgpu::RenderPipeline) -> Self {
        use wgpu::BufferUsages as Usage;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cairn auto exposure"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let compute = |entry| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let histogram = compute("histogram");
        let adapt = compute("adapt");
        let alloc = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let storage = Usage::STORAGE | Usage::COPY_DST | Usage::COPY_SRC;
        let bins = alloc("Cairn log luminance", HISTOGRAM_BYTES, storage);
        let history = alloc(
            "Cairn exposure history",
            HISTORY_BYTES,
            storage | Usage::UNIFORM,
        );
        let frame = alloc(
            "Cairn exposure frame",
            size_of::<Frame>() as u64,
            Usage::UNIFORM | Usage::COPY_DST,
        );
        let adapt_binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Cairn exposure adaptation"),
            layout: &adapt.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: bins.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: frame.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: history.as_entire_binding(),
                },
            ],
        });
        Self {
            settings: Settings::default(),
            histogram,
            adapt,
            adapt_binding,
            resolve_layout: resolve.get_bind_group_layout(0),
            bins,
            frame,
            history,
            input: None,
        }
    }

    /// Record before metering a camera cut or a new scene. Resizing alone
    /// preserves adaptation. A newly created wgpu buffer starts zeroed.
    pub fn reset(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.clear_buffer(&self.history, 0, None);
    }

    fn bind_scene(&self, device: &wgpu::Device, scene: &wgpu::TextureView) -> Input {
        let bind = |label, layout: &wgpu::BindGroupLayout, resource| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(scene),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource,
                    },
                ],
            })
        };
        Input {
            scene: scene.clone(),
            histogram: bind(
                "Cairn histogram input",
                &self.histogram.get_bind_group_layout(0),
                self.bins.as_entire_binding(),
            ),
            resolve: bind(
                "Cairn auto-exposed PostFx input",
                &self.resolve_layout,
                wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &self.history,
                    offset: 0,
                    size: wgpu::BufferSize::new(16),
                }),
            ),
        }
    }

    /// Record after the HDR scene pass, at most once per meter per submission.
    /// Provide PostFx Input's scene and original [gain, aa, encode_srgb, pad].
    /// Bind the returned group at index 0 on the existing resolve draw.
    /// A zero gain (debug/already mapped) skips both dispatches and returns
    /// None so that the caller keeps its original bind group.
    #[must_use]
    pub fn record(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        scene: &wgpu::TextureView,
        post: [f32; 4],
        dt_seconds: f32,
    ) -> Option<&wgpu::BindGroup> {
        if !post[0].is_finite() || post[0] <= 0.0 {
            return None;
        }
        if self
            .input
            .as_ref()
            .is_none_or(|input| &input.scene != scene)
        {
            self.input = Some(self.bind_scene(device, scene));
        }
        let input = self.input.as_ref().unwrap();
        let s = self.settings.sanitized();
        let [brighten, darken] = s.weights(dt_seconds);
        let frame: Frame = [
            post,
            [s.low_percentile, s.high_percentile, s.min_ev, s.max_ev],
            [brighten, darken, s.middle_gray.log2(), 0.0],
        ];
        queue.write_buffer(&self.frame, 0, bytemuck::bytes_of(&frame));
        encoder.clear_buffer(&self.bins, 0, None);
        let size = scene.texture().size();
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Cairn auto exposure"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.histogram);
        pass.set_bind_group(0, &input.histogram, &[]);
        pass.dispatch_workgroups(size.width.div_ceil(16), size.height.div_ceil(16), 1);
        pass.set_pipeline(&self.adapt);
        pass.set_bind_group(0, &self.adapt_binding, &[]);
        pass.dispatch_workgroups(1, 1, 1);
        Some(&input.resolve)
    }
}

#[cfg(test)]
mod tests;
