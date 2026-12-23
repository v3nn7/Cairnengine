//! Linear blend skinning for Cairn's existing shadow and material vertex layouts.
//! See README.md for the import and per-frame contract.

mod gltf;
#[cfg(test)]
mod tests;

use crate::{
    gltf_mesh_builder::GpuVertex,
    mesh::Vertex,
    skinning::{
        MAX_BONE_INFLUENCES, normalize_weights, validate_bone_count, validate_skin_influence,
    },
};
use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};
use cairn_scene::Skeleton;
use glam::Mat4;
use wgpu::{Buffer, BufferUsages as Usage, util::DeviceExt};

pub use gltf::{SkinGeometry, decode_skin_geometry};

pub const WGSL: &str = include_str!("skin.wgsl");
const WORKGROUP_SIZE: u32 = 64;

/// Indices refer to skin.joints, never node IDs. Unused slots may have any index.
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct Influence {
    pub joints: [u32; MAX_BONE_INFLUENCES],
    pub weights: [f32; MAX_BONE_INFLUENCES],
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct BindVertex {
    position: [f32; 3],
    u: f32,
    normal: [f32; 3],
    v: f32,
    tangent: [f32; 4],
    influence: Influence,
}

const _: () = {
    assert!(size_of::<BindVertex>() == 80);
    assert!(size_of::<Mat4>() == 64);
    assert!(size_of::<Vertex>() == 24);
};

impl BindVertex {
    fn pack(src: &GpuVertex, mut influence: Influence, joints: usize) -> Result<Self> {
        validate_skin_influence(&influence.joints, &influence.weights, joints)?;
        ensure!(
            influence.weights.iter().sum::<f32>().is_finite(),
            "weight sum overflow"
        );
        // Weights never change with the pose. Normalize once, including the
        // engine's epsilon cutoff for unweighted vertices.
        influence.weights = normalize_weights(influence.weights);
        let length_squared = glam::Vec3::from(src.normal).length_squared();
        ensure!(
            src.position
                .iter()
                .chain(&src.uv)
                .chain(&src.tangent)
                .all(|x| x.is_finite())
                && length_squared.is_finite()
                && length_squared > 1e-20,
            "invalid bind-pose vertex or normal"
        );
        Ok(Self {
            position: src.position,
            u: src.uv[0],
            normal: src.normal,
            v: src.uv[1],
            tangent: src.tangent,
            influence,
        })
    }
}

/// Shared across all skins on one device.
#[derive(Clone)]
pub struct SkinPipeline {
    device: wgpu::Device,
    compute: wgpu::ComputePipeline,
}

/// Immutable bind pose shared by instances of this mesh and skin.
pub struct SkinMesh {
    pipeline: SkinPipeline,
    rest: Buffer,
    layout: Layout,
}

#[derive(Clone, Copy)]
struct Layout {
    joints: usize,
    stream_bytes: u64,
    groups: u32,
}

impl Layout {
    fn checked(limits: &wgpu::Limits, vertices: usize, joints: usize) -> Result<Self> {
        validate_bone_count(joints)?;
        ensure!(joints != 0 && vertices != 0, "empty skin or mesh");
        let count = u32::try_from(vertices).context("skin vertex count exceeds u32")?;
        let groups = count.div_ceil(WORKGROUP_SIZE);
        ensure!(
            groups <= limits.max_compute_workgroups_per_dimension,
            "skin exceeds device dispatch limit"
        );
        let max_bytes = limits
            .max_buffer_size
            .min(limits.max_storage_buffer_binding_size);
        // The rest buffer is the largest per-vertex allocation.
        ensure!(
            u64::from(count) * size_of::<BindVertex>() as u64 <= max_bytes
                && (joints * size_of::<Mat4>()) as u64 <= max_bytes,
            "skin exceeds device storage buffer limits"
        );
        Ok(Self {
            joints,
            stream_bytes: u64::from(count) * size_of::<Vertex>() as u64,
            groups,
        })
    }

    fn palette_bytes<'a>(&self, palette: &'a [Mat4]) -> Result<&'a [u8]> {
        ensure!(
            palette.len() == self.joints,
            "expected {} joint matrices, got {}",
            self.joints,
            palette.len()
        );
        ensure!(
            palette.iter().all(|m| m.is_finite()),
            "non-finite skin palette"
        );
        Ok(bytemuck::cast_slice(palette))
    }
}

impl SkinPipeline {
    pub fn new(device: &wgpu::Device) -> Result<Self> {
        let limits = device.limits();
        ensure!(
            limits.max_storage_buffers_per_shader_stage >= 4
                && limits.max_bindings_per_bind_group >= 4
                && limits.max_compute_invocations_per_workgroup >= WORKGROUP_SIZE
                && limits.max_compute_workgroup_size_x >= WORKGROUP_SIZE,
            "GPU skinning requires four compute storage buffers and 64 lanes"
        );
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cairn skinning"),
            source: wgpu::ShaderSource::Wgsl(WGSL.into()),
        });
        let compute = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Cairn skinning"),
            layout: None,
            module: &shader,
            entry_point: Some("skin"),
            compilation_options: Default::default(),
            cache: None,
        });
        Ok(Self {
            device: device.clone(),
            compute,
        })
    }

    /// Upload once. Both slices are in the same mesh-local, pre-index vertex order.
    pub fn upload(
        &self,
        rig: &Skeleton,
        vertices: &[GpuVertex],
        influences: &[Influence],
    ) -> Result<SkinMesh> {
        ensure!(
            vertices.len() == influences.len(),
            "skin attribute count mismatch"
        );
        let layout = Layout::checked(&self.device.limits(), vertices.len(), rig.joint_count())?;
        let mut packed = Vec::with_capacity(vertices.len());
        for (i, (vertex, &influence)) in vertices.iter().zip(influences).enumerate() {
            packed.push(
                BindVertex::pack(vertex, influence, layout.joints)
                    .with_context(|| format!("skin vertex {i}"))?,
            );
        }
        let rest = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Cairn skin bind pose"),
                usage: Usage::STORAGE,
                contents: bytemuck::cast_slice(&packed),
            });
        Ok(SkinMesh {
            pipeline: self.clone(),
            rest,
            layout,
        })
    }
}

/// Each independently animated pose needs its own palette and output buffers.
pub struct SkinInstance {
    pipeline: wgpu::ComputePipeline,
    layout: Layout,
    palette: Buffer,
    bindings: wgpu::BindGroup,
    output: SkinOutput,
}

/// Both streams have a 24-byte stride. Index ranges and material bindings stay unchanged.
pub struct SkinOutput {
    /// Slot 0 in the shadow and main passes, matching crate::mesh::Vertex.
    pub vertices: Buffer,
    /// Slot 2 in the main pass, two UV floats followed by four tangent floats.
    pub uv: Buffer,
}

impl SkinMesh {
    pub fn instantiate(&self) -> SkinInstance {
        let SkinPipeline { device, compute } = &self.pipeline;
        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: Usage::STORAGE | usage,
                mapped_at_creation: false,
            })
        };
        let palette = buffer(
            "Cairn skin palette",
            (self.layout.joints * size_of::<Mat4>()) as u64,
            Usage::COPY_DST,
        );
        let stream = |name| {
            buffer(
                name,
                self.layout.stream_bytes,
                Usage::VERTEX | Usage::COPY_SRC,
            )
        };
        let output = SkinOutput {
            vertices: stream("Cairn skinned positions and normals"),
            uv: stream("Cairn skinned UVs and tangents"),
        };
        let entries = [&palette, &self.rest, &output.vertices, &output.uv];
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Cairn skinning"),
            layout: &compute.get_bind_group_layout(0),
            entries: &std::array::from_fn::<_, 4, _>(|i| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: entries[i].as_entire_binding(),
            }),
        });
        SkinInstance {
            pipeline: compute.clone(),
            layout: self.layout,
            palette,
            bindings,
            output,
        }
    }
}

impl SkinInstance {
    /// Pass SkinSampler::sample_at(seconds)? directly. Encode before any shadow
    /// or color draws, at most once per instance per queue submission.
    pub fn encode(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        palette: &[Mat4],
    ) -> Result<&SkinOutput> {
        let bytes = self.layout.palette_bytes(palette)?;
        queue.write_buffer(&self.palette, 0, bytes);
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Cairn mesh skinning"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bindings, &[]);
        pass.dispatch_workgroups(self.layout.groups, 1, 1);
        Ok(&self.output)
    }
}
