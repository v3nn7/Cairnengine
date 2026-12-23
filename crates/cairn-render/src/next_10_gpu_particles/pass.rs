use super::emitter::{Clock, PackedEmitter};
use super::{
    BILLBOARD_WGSL, Budget, Counters, Emitter, MAX_EMITTERS, MAX_PARTICLES, SIMULATION_WGSL,
};
use anyhow::{Result, ensure};
use wgpu::BufferUsages as Usage;
use wgpu::util::{DeviceExt, StagingBelt};

const STRIDE: u64 = 64;
const HEADER: usize = 16;
const EMITTER_BYTES: usize = size_of::<PackedEmitter>();
const SPAWN_OFFSET: u64 = 12;

struct Pool {
    particles: wgpu::Buffer,
    counters: wgpu::Buffer,
}

struct Bindings {
    update: wgpu::BindGroup,
    allocate: wgpu::BindGroup,
    spawn: wgpu::BindGroup,
}

/// Persistent buffers and pipelines for one set of stable emitter slots.
/// Submit recorded commands in order. No GPU readback is required to advance or draw.
pub struct GpuParticles {
    budget: Budget,
    first: u32,
    clocks: Vec<Clock>,
    staging: StagingBelt,
    frame: wgpu::Buffer,
    dispatches: wgpu::Buffer,
    pools: [Pool; 2],
    current: usize,
    bindings: [Bindings; 2],
    update: wgpu::ComputePipeline,
    allocate: wgpu::ComputePipeline,
    spawn: wgpu::ComputePipeline,
    render: wgpu::RenderPipeline,
    camera: wgpu::BindGroup,
}

impl Budget {
    pub(super) fn validate(self, slots: usize, limits: &wgpu::Limits) -> Result<()> {
        ensure!(
            (1..=MAX_EMITTERS).contains(&slots),
            "invalid particle slot count"
        );
        ensure!(
            (1..=MAX_PARTICLES).contains(&self.capacity),
            "invalid particle capacity"
        );
        let largest =
            (u64::from(self.capacity) * STRIDE).max((HEADER + slots * EMITTER_BYTES) as u64);
        ensure!(
            largest
                <= limits
                    .max_storage_buffer_binding_size
                    .min(limits.max_buffer_size)
                && limits.max_storage_buffers_per_shader_stage >= 5
                && limits.max_bindings_per_bind_group >= 6
                && limits.max_compute_workgroup_size_x >= 64
                && limits.max_compute_invocations_per_workgroup >= 64
                && self.capacity.div_ceil(64) <= limits.max_compute_workgroups_per_dimension,
            "insufficient device limits for GPU particle budget"
        );
        Ok(())
    }
}

impl GpuParticles {
    /// Uses the existing CameraUniform buffer and the single-sample HDR scene pass.
    /// Unsupported adapters or budgets return an error before allocating the pool.
    pub fn new(
        adapter: &wgpu::Adapter,
        device: &wgpu::Device,
        camera: &wgpu::Buffer,
        slots: usize,
        budget: Budget,
    ) -> Result<Self> {
        use wgpu::DownlevelFlags as Flags;
        ensure!(
            adapter
                .get_downlevel_capabilities()
                .flags
                .contains(Flags::COMPUTE_SHADERS | Flags::INDIRECT_EXECUTION),
            "GPU particles need compute and indirect execution"
        );
        budget.validate(slots, &device.limits())?;
        ensure!(
            camera.usage().contains(Usage::UNIFORM) && camera.size() >= 128,
            "expected CameraUniform buffer"
        );
        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let frame = buffer(
            "Particle emitter inputs",
            (HEADER + slots * EMITTER_BYTES) as u64,
            Usage::STORAGE | Usage::COPY_DST,
        );
        let dispatches = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Particle dispatch arguments"),
            contents: bytemuck::cast_slice(&[0u32, 1, 1, 0, 1, 1]),
            usage: Usage::STORAGE | Usage::INDIRECT,
        });
        let pools: [Pool; 2] = std::array::from_fn(|_| Pool {
            particles: buffer(
                "Dense particle instances",
                u64::from(budget.capacity) * STRIDE,
                Usage::STORAGE | Usage::VERTEX | Usage::COPY_SRC,
            ),
            counters: buffer(
                "Particle draw arguments and slot counters",
                (size_of::<Counters>() + 8 * slots) as u64,
                Usage::STORAGE | Usage::INDIRECT | Usage::COPY_DST | Usage::COPY_SRC,
            ),
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Particle simulation"),
            source: wgpu::ShaderSource::Wgsl(SIMULATION_WGSL.into()),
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
        let update = compute("update");
        let allocate = compute("allocate");
        let spawn = compute("spawn");
        let groups = |pipeline: &wgpu::ComputePipeline, buffers: &[(u32, &wgpu::Buffer)]| {
            let entries: Vec<_> = buffers
                .iter()
                .map(|&(binding, b)| wgpu::BindGroupEntry {
                    binding,
                    resource: b.as_entire_binding(),
                })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Particle compute bindings"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            })
        };
        // Index by destination. Bind only buffers actually used in each dispatch,
        // so indirect arguments never alias storage in the same usage scope.
        let bindings = std::array::from_fn(|dst| {
            let old = &pools[1 - dst];
            let new = &pools[dst];
            Bindings {
                update: groups(
                    &update,
                    &[
                        (0, &frame),
                        (1, &old.particles),
                        (2, &old.counters),
                        (3, &new.particles),
                        (4, &new.counters),
                    ],
                ),
                allocate: groups(
                    &allocate,
                    &[(0, &frame), (4, &new.counters), (5, &dispatches)],
                ),
                spawn: groups(
                    &spawn,
                    &[(0, &frame), (3, &new.particles), (4, &new.counters)],
                ),
            }
        });
        let render = render_pipeline(device);
        let camera = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Particle camera"),
            layout: &render.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: camera,
                    offset: 0,
                    size: wgpu::BufferSize::new(128),
                }),
            }],
        });
        Ok(Self {
            budget,
            first: 0,
            clocks: vec![Clock::default(); slots],
            staging: StagingBelt::new(device.clone(), frame.size()),
            frame,
            dispatches,
            pools,
            current: 0,
            bindings,
            update,
            allocate,
            spawn,
            render,
            camera,
        })
    }

    /// Record one positive simulation step. Returns false for invalid dt without
    /// advancing state. Commands (burst/restart) are consumed only on success.
    pub fn step(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        dt: f32,
        emitters: &mut [Emitter],
    ) -> Result<bool> {
        ensure!(
            emitters.len() == self.clocks.len(),
            "particle slot count changed"
        );
        if !dt.is_finite() || dt <= 0.0 {
            return Ok(false);
        }
        let header = [
            dt.to_bits(),
            self.budget.max_spawns_per_step,
            self.first,
            self.budget.capacity,
        ];
        // Encode a copy per substep. Multiple steps before one submission cannot
        // overwrite one another as they would with repeated queue.write_buffer.
        let size = wgpu::BufferSize::new(self.frame.size()).unwrap();
        let mut view = self.staging.write_buffer(encoder, &self.frame, 0, size);
        view.slice(..HEADER)
            .copy_from_slice(bytemuck::bytes_of(&header));
        for (i, (clock, emitter)) in self.clocks.iter_mut().zip(emitters).enumerate() {
            let offset = HEADER + i * EMITTER_BYTES;
            view.slice(offset..offset + EMITTER_BYTES)
                .copy_from_slice(bytemuck::bytes_of(&clock.pack(emitter, dt)));
            emitter.burst = 0;
            emitter.restart = super::Restart::Continue;
        }
        drop(view);
        self.staging.finish_and_recall_on_submit(encoder);
        self.first = (self.first + 1) % self.clocks.len() as u32;
        self.current = 1 - self.current;
        let bindings = &self.bindings[self.current];
        encoder.clear_buffer(self.counters(), 0, None);
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Particle update, recycle and spawn"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.update);
        pass.set_bind_group(0, &bindings.update, &[]);
        pass.dispatch_workgroups_indirect(&self.dispatches, 0);
        pass.set_pipeline(&self.allocate);
        pass.set_bind_group(0, &bindings.allocate, &[]);
        pass.dispatch_workgroups(1, 1, 1);
        pass.set_pipeline(&self.spawn);
        pass.set_bind_group(0, &bindings.spawn, &[]);
        pass.dispatch_workgroups_indirect(&self.dispatches, SPAWN_OFFSET);
        Ok(true)
    }

    /// Call after opaque objects in the scene render pass. Leaves particle state bound.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.render);
        pass.set_bind_group(0, &self.camera, &[]);
        pass.set_vertex_buffer(0, self.pools[self.current].particles.slice(..));
        pass.draw_indirect(self.counters(), 0);
    }

    /// Optional diagnostics. Copy the current prefix into a staging buffer before
    /// the next step. Simulation and drawing never wait for these counts on the CPU.
    pub fn counters(&self) -> &wgpu::Buffer {
        &self.pools[self.current].counters
    }

    #[cfg(test)]
    pub(super) fn instances(&self) -> &wgpu::Buffer {
        &self.pools[self.current].particles
    }
}

fn render_pipeline(device: &wgpu::Device) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Particle HDR billboards"),
        source: wgpu::ShaderSource::Wgsl(BILLBOARD_WGSL.into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Particle indirect draw"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("billboard"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: STRIDE,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4],
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("disc"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: crate::experimental_postfx::SCENE_FORMAT,
                blend: Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent::REPLACE,
                }),
                write_mask: wgpu::ColorWrites::RED
                    | wgpu::ColorWrites::GREEN
                    | wgpu::ColorWrites::BLUE,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: crate::DepthTexture::FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
