//! Static terrain scatter, with wind evaluated by the vertex stage in every pass.
//! See README.md for the renderer hooks. Keep packed data out of the rigid-mesh pass.

mod gpu;

pub use gpu::{FoliageMesh, FoliagePass, FoliageRenderer};

use anyhow::{Result, ensure};
use glam::{Mat3, Mat4, Vec3, Vec4};
use wgpu::util::DeviceExt;

use crate::instancing::{
    BatchKey, CompactedInstances, CullingFrustum, InstanceBatch, InstanceBatchBuilder,
    InstanceBounds, InstanceInput, RenderQueue,
};
use crate::mesh::InstanceRaw;

/// Append to the same scene shader that defines VertexInput, InstanceInput and VertexOutput.
pub const WGSL: &str = include_str!("foliage.wgsl");

/// One mesh part of an already scattered plant. See FoliageScatterComponent in cairn-components.
/// All parts of a plant should share the same local bounds, phase and flexibility.
#[derive(Clone, Copy, Debug)]
pub struct Placement {
    /// One key must identify one mesh part, index range, material binding and LOD.
    pub key: BatchKey,
    /// Standard affine model, linear material color and [roughness, metal, AO, bump].
    pub instance: InstanceRaw,
    /// Full mesh bounds in mesh space. The minimum Y is the fixed root plane.
    pub min: Vec3,
    pub max: Vec3,
    /// Stable per-plant offset in cycles, independent of draw order.
    pub phase: f32,
    /// 0 = rigid, 1 = full response.
    pub flexibility: f32,
}

#[derive(Clone, Copy, Debug)]
struct Bounds {
    min: Vec3,
    max: Vec3,
}

impl Bounds {
    fn visible(self, frustum: &CullingFrustum, max_displacement: f32) -> bool {
        let pad = Vec3::splat(max_displacement);
        frustum.intersects_aabb(self.min - pad, self.max + pad)
    }
}

impl Placement {
    // Pack the *constant* bottom row of an affine matrix. This keeps the instance stride
    // identical to InstanceRaw::layout() and leaves material and vertex channels untouched.
    fn pack(self) -> Result<(InstanceRaw, Bounds)> {
        let key = self.key;
        ensure!(
            key.queue == RenderQueue::Opaque
                && key == BatchKey::new(key.queue, key.material_id, key.mesh_id, key.lod),
            "foliage requires a representable opaque batch key"
        );
        let mut raw = self.instance;
        let model = Mat4::from_cols_array_2d(&raw.model);
        ensure!(
            model.is_finite() && model.row(3) == Vec4::W,
            "expected an affine model"
        );
        let linear = Mat3::from_mat4(model);
        let volume = linear.x_axis.length() * linear.y_axis.length() * linear.z_axis.length();
        ensure!(
            volume.is_finite() && volume > 0.0 && linear.determinant().abs() > volume * 1e-5,
            "singular foliage transform"
        );
        ensure!(
            raw.color.iter().chain(&raw.pbr).all(|v| v.is_finite())
                && self.phase.is_finite()
                && (0.0..=1.0).contains(&self.flexibility),
            "invalid foliage material or wind response"
        );
        let size = self.max - self.min;
        ensure!(
            self.min.is_finite() && size.is_finite() && size.min_element() >= 0.0 && size.y > 1e-5,
            "expected ordered mesh bounds with positive height"
        );
        let half = size * 0.5;
        let center = model.transform_point3(self.min + half);
        let extent = linear.x_axis.abs() * half.x
            + linear.y_axis.abs() * half.y
            + linear.z_axis.abs() * half.z;
        let bounds = Bounds {
            min: center - extent,
            max: center + extent,
        };
        ensure!(
            bounds.min.is_finite() && bounds.max.is_finite(),
            "invalid foliage bounds"
        );

        raw.model[0][3] = self.min.y;
        raw.model[1][3] = size.y.recip();
        raw.model[2][3] = self.phase.rem_euclid(1.0);
        raw.model[3][3] = self.flexibility;
        Ok((raw, bounds))
    }
}

struct Prepared {
    compacted: CompactedInstances<InstanceRaw>,
    bounds: Bounds,
}

// Sort once when a terrain chunk changes. Draw order never feeds the animation.
fn prepare(placements: impl IntoIterator<Item = Placement>) -> Result<Option<Prepared>> {
    let items = placements.into_iter();
    let mut builder = InstanceBatchBuilder::with_capacity(items.size_hint().0);
    let mut bounds = Bounds {
        min: Vec3::splat(f32::INFINITY),
        max: Vec3::splat(f32::NEG_INFINITY),
    };
    for item in items {
        let key = item.key;
        let (packed, world) = item.pack()?;
        bounds.min = bounds.min.min(world.min);
        bounds.max = bounds.max.max(world.max);
        builder.push(InstanceInput::new(
            key.queue,
            key.material_id,
            key.mesh_id,
            key.lod,
            0.0,
            InstanceBounds::AlwaysVisible,
            packed,
        ));
    }
    if builder.is_empty() {
        return Ok(None);
    }
    ensure!(
        builder.len() <= u32::MAX as usize,
        "too many foliage instances"
    );
    Ok(Some(Prepared {
        compacted: builder.build(),
        bounds,
    }))
}

/// Immutable GPU instances and draw ranges for a single spatial chunk.
pub struct FoliageChunk {
    buffer: wgpu::Buffer,
    batches: Vec<InstanceBatch>,
    bounds: Bounds,
}

impl FoliageChunk {
    /// Call only on chunk load or edits. Empty input needs no GPU allocation.
    pub fn upload(
        device: &wgpu::Device,
        placements: impl IntoIterator<Item = Placement>,
    ) -> Result<Option<Self>> {
        let Some(Prepared { compacted, bounds }) = prepare(placements)? else {
            return Ok(None);
        };
        let contents = bytemuck::cast_slice(&compacted.instances);
        ensure!(
            contents.len() as u64 <= device.limits().max_buffer_size,
            "split this foliage chunk"
        );
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Cairn foliage chunk"),
            contents,
            usage: wgpu::BufferUsages::VERTEX,
        });
        Ok(Some(Self {
            buffer,
            batches: compacted.batches,
            bounds,
        }))
    }

    pub fn batches(&self) -> &[InstanceBatch] {
        &self.batches
    }
}

#[cfg(test)]
mod tests;
