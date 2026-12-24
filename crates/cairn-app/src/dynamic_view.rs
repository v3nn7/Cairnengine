//! Desktop-only DRS MVP. All existing scene passes run at the actual render extent;
//! the final LDR result is sampled once into the native-size surface. Existing TAA,
//! if available for that scene, remains at render resolution. This is spatial,
//! not AMD FSR or temporal super resolution.
use cairn_base::dynamic_resolution::{
    Config, Controller, Decision, Extent, Plan, TimingSample, TimingScope,
};
use cairn_render::{DepthTexture, GpuContext, OffscreenTarget, SceneRenderer};
use cairn_scene::{FlyCamera, Scene};
use std::collections::VecDeque;
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

const RING: usize = 4;
const TICKS_BYTES: u64 = 2 * wgpu::QUERY_SIZE as u64;
const UPSCALE: &str = r#"
struct Vertex { @builtin(position) position:vec4f, @location(0) uv:vec2f };
@vertex fn vs(@builtin(vertex_index) i:u32)->Vertex {
    let uv=vec2f(f32((i<<1u)&2u),f32(i&2u));
    return Vertex(vec4f(uv*vec2f(2.0,-2.0)+vec2f(-1.0,1.0),0.0,1.0),uv);
}
@group(0) @binding(0) var source:texture_2d<f32>;
@group(0) @binding(1) var linear_sampler:sampler;
@fragment fn fs(v:Vertex)->@location(0) vec4f {
    return textureSample(source,linear_sampler,v.uv);
}
"#;

fn supported_format(format: wgpu::TextureFormat) -> bool {
    matches!(
        format,
        wgpu::TextureFormat::Bgra8Unorm
            | wgpu::TextureFormat::Bgra8UnormSrgb
            | wgpu::TextureFormat::Rgba8Unorm
            | wgpu::TextureFormat::Rgba8UnormSrgb
    )
}
struct ScaledTarget {
    target: OffscreenTarget,
    group: wgpu::BindGroup,
}
struct Upscale {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    target: Option<ScaledTarget>,
    format: wgpu::TextureFormat,
}
impl Upscale {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("DRS sample layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("DRS linear sample"),
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("DRS spatial resolve"),
            source: wgpu::ShaderSource::Wgsl(UPSCALE.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("DRS pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("DRS native-size output"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            layout,
            sampler,
            target: None,
            format,
        }
    }
    fn prepare(&mut self, device: &wgpu::Device, render: Extent) {
        if self
            .target
            .as_ref()
            .is_some_and(|t| t.target.width == render.width && t.target.height == render.height)
        {
            return;
        }
        let target = OffscreenTarget::new(device, render.width, render.height, self.format);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("DRS render attachment sample"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&target.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        self.target = Some(ScaledTarget { target, group });
    }
    fn resolve(&self, encoder: &mut wgpu::CommandEncoder, output: &wgpu::TextureView) {
        let t = self.target.as_ref().expect("prepared DRS target");
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("DRS native presentation"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: output,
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
        pass.set_bind_group(0, &t.group, &[]);
        pass.draw(0..3, 0..1);
    }
}

struct Pending {
    frame: u64,
    generation: u64,
    complete: Arc<AtomicU8>,
}
struct Slot {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    staging: wgpu::Buffer,
    pending: Option<Pending>,
}
fn staging(device: &wgpu::Device) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("DRS timing staging"),
        size: TICKS_BYTES,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    })
}
impl Slot {
    fn new(device: &wgpu::Device) -> Self {
        Self {
            queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("DRS whole frame queries"),
                ty: wgpu::QueryType::Timestamp,
                count: 2,
            }),
            resolve: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("DRS timing resolve"),
                size: TICKS_BYTES,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            staging: staging(device),
            pending: None,
        }
    }
    fn boundary(&self, encoder: &mut wgpu::CommandEncoder, start: bool) {
        // Empty timestamped compute passes bracket all GPU rendering and spatial
        // resolve commands. TIMESTAMP_QUERY suffices; no raw HAL or CPU fallback.
        let _pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some(if start {
                "DRS frame begin"
            } else {
                "DRS frame end"
            }),
            timestamp_writes: Some(wgpu::ComputePassTimestampWrites {
                query_set: &self.queries,
                beginning_of_pass_write_index: start.then_some(0),
                end_of_pass_write_index: (!start).then_some(1),
            }),
        });
    }
    fn end(&mut self, encoder: &mut wgpu::CommandEncoder, frame: u64, generation: u64) {
        self.boundary(encoder, false);
        encoder.resolve_query_set(&self.queries, 0..2, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.staging, 0, TICKS_BYTES);
        let complete = Arc::new(AtomicU8::new(0));
        let callback = complete.clone();
        encoder.map_buffer_on_submit(
            &self.staging,
            wgpu::MapMode::Read,
            0..TICKS_BYTES,
            move |result| callback.store(if result.is_ok() { 1 } else { 2 }, Ordering::Release),
        );
        self.pending = Some(Pending {
            frame,
            generation,
            complete,
        });
    }
    /// None means still pending; Some(None) means dropped, invalid or failed.
    fn consume(&mut self, device: &wgpu::Device, period: f32) -> Option<Option<TimingSample>> {
        let pending = self.pending.as_ref()?;
        let status = pending.complete.load(Ordering::Acquire);
        if status == 0 && Arc::strong_count(&pending.complete) > 1 {
            return None;
        }
        let pending = self.pending.take().expect("slot pending");
        if status != 1 {
            self.staging = staging(device);
            return Some(None);
        }
        let sample = self
            .staging
            .get_mapped_range(0..TICKS_BYTES)
            .ok()
            .and_then(|bytes| {
                let begin = u64::from_le_bytes(bytes.get(0..8)?.try_into().ok()?);
                let end = u64::from_le_bytes(bytes.get(8..16)?.try_into().ok()?);
                let ms = (end.checked_sub(begin)? as f64 * f64::from(period) / 1.0e6) as f32;
                (ms.is_finite() && ms > 0.).then_some(TimingSample {
                    frame: pending.frame,
                    generation: pending.generation,
                    gpu_ms: ms,
                    scope: TimingScope::WholeGpuFrame,
                })
            });
        self.staging.unmap();
        Some(sample)
    }
}
struct Timings {
    slots: [Slot; RING],
    pending: VecDeque<usize>,
    period: f32,
}
impl Timings {
    fn new(gpu: &GpuContext) -> Option<Self> {
        let period = gpu.queue.get_timestamp_period();
        if !gpu
            .device
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY)
            || !period.is_finite()
            || period <= 0.
        {
            return None;
        }
        Some(Self {
            slots: std::array::from_fn(|_| Slot::new(&gpu.device)),
            pending: VecDeque::new(),
            period,
        })
    }
    fn start(&self, encoder: &mut wgpu::CommandEncoder) -> Option<usize> {
        let index = self.slots.iter().position(|s| s.pending.is_none())?;
        self.slots[index].boundary(encoder, true);
        Some(index)
    }
    fn end(
        &mut self,
        index: usize,
        encoder: &mut wgpu::CommandEncoder,
        frame: u64,
        generation: u64,
    ) {
        self.slots[index].end(encoder, frame, generation);
        self.pending.push_back(index);
    }
    fn collect(&mut self, device: &wgpu::Device) -> Vec<TimingSample> {
        if !self.pending.is_empty() {
            let _ = device.poll(wgpu::PollType::Poll);
        }
        let mut ready = Vec::new();
        while let Some(&index) = self.pending.front() {
            let Some(result) = self.slots[index].consume(device, self.period) else {
                break;
            };
            self.pending.pop_front();
            if let Some(s) = result {
                ready.push(s);
            }
        }
        ready
    }
}

pub(super) struct DynamicView {
    controller: Controller,
    upscale: Upscale,
    timings: Timings,
    frame: u64,
    last_gpu_ms: Option<f32>,
}
impl DynamicView {
    /// Returns None (native fallback) before allocating any resources on unsupported hardware.
    pub(super) fn new(gpu: &GpuContext, config: Config, output: Extent) -> Option<Self> {
        if !supported_format(gpu.surface_format()) {
            return None;
        }
        let controller = Controller::new(config, output).ok()?;
        let timings = Timings::new(gpu)?;
        Some(Self {
            controller,
            upscale: Upscale::new(&gpu.device, gpu.surface_format()),
            timings,
            frame: 0,
            last_gpu_ms: None,
        })
    }
    pub(super) fn plan(&self) -> Plan {
        self.controller.plan()
    }
    pub(super) fn invalidate(&mut self) {
        self.controller.invalidate_samples();
        self.last_gpu_ms = None;
    }
    fn poll(&mut self, device: &wgpu::Device) {
        for sample in self.timings.collect(device) {
            let result = self.controller.observe(sample);
            if result != Decision::Ignored {
                self.last_gpu_ms = Some(sample.gpu_ms);
            }
            if let Decision::Changed(plan) = result {
                log::info!(
                    "DRS render {}x{} at {}% -> output {}x{} (GPU {:.2} ms)",
                    plan.render.width,
                    plan.render.height,
                    plan.percent,
                    plan.output.width,
                    plan.output.height,
                    sample.gpu_ms
                );
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut SceneRenderer,
        encoder: &mut wgpu::CommandEncoder,
        output: &wgpu::TextureView,
        depth: &DepthTexture,
        camera: &FlyCamera,
        scene: &Scene,
    ) {
        let extent = Extent::new(gpu.surface_config.width, gpu.surface_config.height);
        if !extent.valid() {
            return;
        }
        if self.controller.resize_output(extent) {
            self.last_gpu_ms = None;
        }
        self.poll(&gpu.device);
        let plan = self.controller.plan();
        let sample = self.timings.start(encoder);
        if plan.render == plan.output {
            // No intermediate color, resample, or duplicate depth allocation at native.
            self.upscale.target = None;
            renderer.render_to_view(
                &gpu.device,
                &gpu.queue,
                encoder,
                output,
                &depth.view,
                plan.output.width,
                plan.output.height,
                camera,
                scene,
            );
        } else {
            self.upscale.prepare(&gpu.device, plan.render);
            {
                let t = &self
                    .upscale
                    .target
                    .as_ref()
                    .expect("render attachment")
                    .target;
                // Existing renderer gets matching real low-resolution color+depth; it
                // derives projection/jitter/history from those physical dimensions.
                renderer.render_to_view(
                    &gpu.device,
                    &gpu.queue,
                    encoder,
                    &t.view,
                    &t.depth.view,
                    t.width,
                    t.height,
                    camera,
                    scene,
                );
            }
            self.upscale.resolve(encoder, output);
        }
        if let Some(slot) = sample {
            self.timings.end(slot, encoder, self.frame, plan.generation);
        }
        self.frame = self.frame.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compatible_formats_only() {
        assert!(supported_format(wgpu::TextureFormat::Bgra8UnormSrgb));
        assert!(supported_format(wgpu::TextureFormat::Rgba8UnormSrgb));
        assert!(!supported_format(wgpu::TextureFormat::Rgba16Float));
    }
    #[test]
    #[ignore = "explicit real GPU smoke, do not contend with live editor"]
    fn real_native_output_low_resolution_and_gpu_timestamps() {
        let size = Extent::new(320, 180);
        let gpu = GpuContext::new_headless(size.width, size.height).unwrap();
        let mut renderer = SceneRenderer::new(&gpu.device, gpu.surface_format());
        renderer.configure_adapter(&gpu.adapter);
        renderer.set_show_grid(false);
        renderer.set_temporal_aa(true);
        let scene = Scene::default_demo();
        let camera = FlyCamera::default();
        let target =
            OffscreenTarget::new(&gpu.device, size.width, size.height, gpu.surface_format());
        let Some(mut drs) = DynamicView::new(
            &gpu,
            Config {
                target_gpu_ms: 16.67,
                min_percent: 65,
                max_percent: 65,
            },
            size,
        ) else {
            panic!("GPU timestamp query or target format unavailable");
        };
        for _ in 0..5 {
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            drs.render(
                &gpu,
                &mut renderer,
                &mut encoder,
                &target.view,
                &target.depth,
                &camera,
                &scene,
            );
            let ticket = renderer.sun_shadow_submission_ticket();
            gpu.queue.submit(Some(encoder.finish()));
            renderer.confirm_sun_shadow_submission(ticket);
            gpu.device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
        }
        drs.poll(&gpu.device);
        assert!(
            drs.last_gpu_ms.is_some_and(|ms| ms > 0.0),
            "full frame GPU timing did not resolve"
        );
        assert_eq!(drs.plan().render, Extent::new(208, 117));
        let small = &drs.upscale.target.as_ref().unwrap().target;
        assert_eq!((small.texture.width(), small.texture.height()), (208, 117));
        assert_eq!(
            (target.texture.width(), target.texture.height()),
            (320, 180)
        );
        let bytes = target.readback_bytes(&gpu.device, &gpu.queue);
        assert_eq!(bytes.len(), 320 * 180 * 4);
        assert!(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0] != bytes[0] || p[1] != bytes[1] || p[2] != bytes[2])
        );
        println!(
            "DRS GPU sample {:.3}ms; render 208x117; native output 320x180",
            drs.last_gpu_ms.unwrap()
        );
        // Deterministic budget pressure exercises the real resize path separately
        // from the real timing check above (do not depend on GPU benchmark speed).
        drs.controller = Controller::new(
            Config {
                target_gpu_ms: 16.67,
                min_percent: 50,
                max_percent: 65,
            },
            size,
        )
        .unwrap();
        let generation = drs.plan().generation;
        for frame in 100..103 {
            drs.controller.observe(TimingSample {
                frame,
                generation,
                gpu_ms: 45.0,
                scope: TimingScope::WholeGpuFrame,
            });
        }
        assert_eq!(drs.plan().percent, 60);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        drs.render(
            &gpu,
            &mut renderer,
            &mut encoder,
            &target.view,
            &target.depth,
            &camera,
            &scene,
        );
        let ticket = renderer.sun_shadow_submission_ticket();
        gpu.queue.submit(Some(encoder.finish()));
        renderer.confirm_sun_shadow_submission(ticket);
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        let small = &drs.upscale.target.as_ref().unwrap().target;
        assert_eq!((small.texture.width(), small.texture.height()), (192, 108));
        assert_eq!(
            (target.texture.width(), target.texture.height()),
            (320, 180)
        );
        assert_eq!(
            target.readback_bytes(&gpu.device, &gpu.queue).len(),
            320 * 180 * 4
        );
    }
}
