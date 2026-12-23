//! Deterministic per-material GPU frustum culling for the scene's instance stream.
//! See README.md for ownership, fallback and command submission requirements.

mod plan;

use anyhow::{Result, ensure};
use plan::{Batch, Plan, Tile, View, WIDTH};
use wgpu::{BufferUsages as Usage, util::DrawIndexedIndirectArgs};

use crate::{gpu_culling::Frustum, mesh::InstanceRaw};
pub use plan::{Draw, MAX_DRAWS, MAX_INSTANCES};

const SHADER: &str = include_str!("cull.wgsl");
const INSTANCE_SIZE: u64 = size_of::<InstanceRaw>() as u64;
const COMMAND_SIZE: u64 = size_of::<DrawIndexedIndirectArgs>() as u64;
const _: () = {
    assert!(INSTANCE_SIZE == 96);
    assert!(COMMAND_SIZE == 20);
};

/// Persistent resources for a single source buffer and one view per submission.
pub struct GpuCull {
    plan: Plan,
    view: wgpu::Buffer,
    batches: wgpu::Buffer,
    tiles: wgpu::Buffer,
    commands: wgpu::Buffer,
    visible: wgpu::Buffer,
    bindings: wgpu::BindGroup,
    classify: wgpu::ComputePipeline,
    prepare: wgpu::ComputePipeline,
    scatter: wgpu::ComputePipeline,
}

fn check_limits(
    limits: &wgpu::Limits,
    flags: wgpu::DownlevelFlags,
    sizes: [u64; 5],
    tiles: u32,
) -> Result<()> {
    use wgpu::DownlevelFlags as Flags;
    ensure!(
        flags.contains(Flags::COMPUTE_SHADERS | Flags::INDIRECT_EXECUTION)
            && limits.max_bind_groups >= 1
            && limits.max_bindings_per_bind_group >= 6
            && limits.max_storage_buffers_per_shader_stage >= 5
            && limits.max_uniform_buffers_per_shader_stage >= 1
            && limits.max_buffers_and_acceleration_structures_per_shader_stage >= 6
            && limits.max_compute_workgroup_storage_size >= 16
            && limits.max_compute_workgroup_size_x >= WIDTH
            && limits.max_compute_workgroup_size_y >= 1
            && limits.max_compute_workgroup_size_z >= 1
            && limits.max_compute_invocations_per_workgroup >= WIDTH
            && limits.max_compute_workgroups_per_dimension >= tiles,
        "device lacks compute, indirect execution or required bindings/dispatch size"
    );
    let storage_limit = limits
        .max_storage_buffer_binding_size
        .min(limits.max_buffer_size);
    ensure!(
        sizes.iter().all(|&n| n <= storage_limit)
            && size_of::<View>() as u64
                <= limits
                    .max_uniform_buffer_binding_size
                    .min(limits.max_buffer_size),
        "culling buffers exceed device limits"
    );
    Ok(())
}

impl GpuCull {
    /// Bind an existing tightly packed InstanceRaw buffer. Recreate if source changes.
    /// Obtain flags from the device's adapter via get_downlevel_capabilities().
    pub fn new(
        device: &wgpu::Device,
        flags: wgpu::DownlevelFlags,
        source: &wgpu::Buffer,
        max_draws: u32,
    ) -> Result<Self> {
        ensure!(
            source.usage().contains(Usage::STORAGE) && source.size().is_multiple_of(INSTANCE_SIZE),
            "expected a STORAGE buffer of whole InstanceRaw records"
        );
        let plan = Plan::new(u32::try_from(source.size() / INSTANCE_SIZE)?, max_draws)?;
        let draw_count = plan.batches.capacity() as u64;
        let tile_count = plan.tiles.capacity() as u64;
        let batch_bytes = draw_count * size_of::<Batch>() as u64;
        let tile_bytes = tile_count * size_of::<Tile>() as u64;
        let command_bytes = draw_count * COMMAND_SIZE;
        check_limits(
            &device.limits(),
            flags,
            [
                source.size(),
                batch_bytes,
                tile_bytes,
                command_bytes,
                source.size(),
            ],
            tile_count as u32,
        )?;

        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let view = buffer(
            "Cull planes",
            size_of::<View>() as u64,
            Usage::UNIFORM | Usage::COPY_DST,
        );
        let batches = buffer(
            "Cull batches",
            batch_bytes,
            Usage::STORAGE | Usage::COPY_DST,
        );
        let tiles = buffer("Cull tiles", tile_bytes, Usage::STORAGE | Usage::COPY_DST);
        let commands = buffer(
            "Cull draws",
            command_bytes,
            Usage::STORAGE | Usage::INDIRECT | Usage::COPY_SRC,
        );
        let visible = buffer(
            "Visible instances",
            source.size(),
            Usage::STORAGE | Usage::VERTEX | Usage::COPY_SRC,
        );

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Cull layout"),
            entries: &[0, 1, 2, 3, 4, 5].map(|binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: match binding {
                        0 => wgpu::BufferBindingType::Uniform,
                        _ => wgpu::BufferBindingType::Storage {
                            read_only: binding <= 2,
                        },
                    },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }),
        });
        let resources = [&view, source, &batches, &tiles, &commands, &visible];
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Cull inputs and outputs"),
            layout: &layout,
            entries: &[0, 1, 2, 3, 4, 5].map(|binding| wgpu::BindGroupEntry {
                binding,
                resource: resources[binding as usize].as_entire_binding(),
            }),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Cull pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cairn frustum culling"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = |name| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Ok(Self {
            plan,
            view,
            batches,
            tiles,
            commands,
            visible,
            bindings,
            classify: pipeline("classify"),
            prepare: pipeline("prepare"),
            scatter: pipeline("scatter"),
        })
    }

    /// Record after uploading the source and before opening the scene render pass.
    /// Draw ranges must partition the uploaded prefix in order. Validation errors
    /// leave the encoder and queue untouched. Submit before reusing this culler.
    pub fn record(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        frustum: &Frustum,
        instance_count: usize,
        draws: impl IntoIterator<Item = Draw>,
    ) -> Result<Culled<'_>> {
        let view = self.plan.prepare(frustum, instance_count, draws)?;
        if !self.plan.batches.is_empty() {
            queue.write_buffer(&self.view, 0, bytemuck::bytes_of(&view));
            queue.write_buffer(&self.batches, 0, bytemuck::cast_slice(&self.plan.batches));
            queue.write_buffer(&self.tiles, 0, bytemuck::cast_slice(&self.plan.tiles));
            let tiles = self.plan.tiles.len() as u32;
            let draws = self.plan.batches.len() as u32;
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Frustum cull and prepare indexed draws"),
                timestamp_writes: None,
            });
            pass.set_bind_group(0, &self.bindings, &[]);
            pass.set_pipeline(&self.classify);
            pass.dispatch_workgroups(tiles, 1, 1);
            pass.set_pipeline(&self.prepare);
            pass.dispatch_workgroups(draws.div_ceil(WIDTH), 1, 1);
            pass.set_pipeline(&self.scatter);
            pass.dispatch_workgroups(tiles, 1, 1);
        }
        Ok(Culled(self))
    }
}

/// Draws available only after a successful record. The source remains unchanged.
pub struct Culled<'a>(&'a GpuCull);

impl Culled<'_> {
    /// Bind instance slot 1 and issue the indexed indirect draw. The caller sets
    /// the material, mesh, UVs and index buffer. Use the original draw's ordinal.
    /// Panics if the ordinal is outside the recorded draw list.
    pub fn draw_indexed(&self, pass: &mut wgpu::RenderPass<'_>, ordinal: usize) {
        let batch = &self.0.plan.batches[ordinal];
        let start = u64::from(batch.first) * INSTANCE_SIZE;
        let end = start + u64::from(batch.count) * INSTANCE_SIZE;
        pass.set_vertex_buffer(1, self.0.visible.slice(start..end));
        pass.draw_indexed_indirect(&self.0.commands, ordinal as u64 * COMMAND_SIZE);
    }
}

#[cfg(test)]
mod tests;
