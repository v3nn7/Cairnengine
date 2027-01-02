//! Scene-independent, world-space transport for forward diffuse lighting.
//! See README.md for the ray convention, update policy and binding contract.

mod bake;
mod cache;
mod field;
pub use cache::{CacheError, StaticSceneTransport};
mod gpu;
mod triangles;
pub use bake::{Baker, Hit, Lamp, Quality, Scene, Sun};
pub use gpu::layout_entry;
pub use triangles::{Triangle, TriangleScene};

use bytemuck::{Pod, Zeroable};
use glam::{UVec3, Vec3};
use std::ops::Range;

pub const WGSL: &str = include_str!("transport.wgsl");
/// Independent shader extension using the existing directional shadow map.
pub const SUN_WGSL: &str = include_str!("sun.wgsl");
pub const BIND_GROUP: u32 = 1;
pub const BINDING: u32 = 2;
const SIDE: usize = 8;
/// Threads that trace probes while the picture waits. The system keeps some cores.
pub const BAKE_THREADS: usize = 6;

#[repr(C, align(16))]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Header {
    origin_step: [f32; 4],
    dimensions_count: [u32; 4],
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Probe {
    // RGB stores E / pi in LightProbe face order. faces[0].w is validity: 0 is empty, and
    // from 0.51 behind a wall to 1 in the open.
    faces: [[f32; 4]; 6],
    // Octahedral texels. Low/high 16 bits are mean and standard deviation.
    depth: [u32; SIDE * SIDE],
}

impl Probe {
    /// Inside a solid object, where no light is.
    fn buried() -> Self {
        let mut probe = Self::zeroed();
        probe.faces[0][3] = 0.51;
        probe
    }
}

pub const HEADER_BYTES: u64 = size_of::<Header>() as u64;
pub const PROBE_BYTES: u64 = size_of::<Probe>() as u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridError {
    InvalidGeometry,
    BindingTooLarge,
    AllocationFailed,
    RangeOutOfBounds,
}

impl std::fmt::Display for GridError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidGeometry => "invalid probe spacing, origin, or dimensions",
            Self::BindingTooLarge => "probe grid exceeds the storage binding or indexing limit",
            Self::AllocationFailed => "failed to allocate the probe grid",
            Self::RangeOutOfBounds => "probe range outside the grid",
        })
    }
}

impl std::error::Error for GridError {}

/// A regular grid of probes. A newly allocated grid samples the caller's fallback.
pub struct Grid {
    header: Header,
    probes: Vec<Probe>,
}

impl Grid {
    /// Pass the smaller of the device's max buffer and storage binding sizes.
    pub fn new(
        origin: Vec3,
        step: f32,
        dimensions: UVec3,
        max_binding_bytes: u64,
    ) -> Result<Self, GridError> {
        if !origin.is_finite() || !step.is_finite() || step <= 0.0 || dimensions.min_element() < 2 {
            return Err(GridError::InvalidGeometry);
        }
        let last = origin + (dimensions - UVec3::ONE).as_vec3() * step;
        if !last.is_finite()
            || (origin + step).cmple(origin).any()
            || (last - step).cmpge(last).any()
        {
            return Err(GridError::InvalidGeometry);
        }
        let count = dimensions
            .x
            .checked_mul(dimensions.y)
            .and_then(|xy| xy.checked_mul(dimensions.z))
            .ok_or(GridError::BindingTooLarge)?;
        let bytes = HEADER_BYTES + PROBE_BYTES * u64::from(count);
        if bytes > max_binding_bytes || bytes > usize::MAX as u64 {
            return Err(GridError::BindingTooLarge);
        }
        let mut probes = Vec::new();
        probes
            .try_reserve_exact(count as usize)
            .map_err(|_| GridError::AllocationFailed)?;
        probes.resize(count as usize, Probe::zeroed());
        Ok(Self {
            header: Header {
                origin_step: origin.extend(step).to_array(),
                dimensions_count: dimensions.extend(count).to_array(),
            },
            probes,
        })
    }

    pub fn probe_count(&self) -> usize {
        self.probes.len()
    }

    pub fn byte_len(&self) -> u64 {
        HEADER_BYTES + PROBE_BYTES * self.probe_count() as u64
    }

    pub fn header_bytes(&self) -> &[u8] {
        bytemuck::bytes_of(&self.header)
    }

    /// Offset and contents for a single queue.write_buffer call, including partial updates.
    pub fn probe_bytes(&self, range: Range<usize>) -> Result<(u64, &[u8]), GridError> {
        let offset = range.start;
        let records = self.probes.get(range).ok_or(GridError::RangeOutOfBounds)?;
        Ok((
            HEADER_BYTES + offset as u64 * PROBE_BYTES,
            bytemuck::cast_slice(records),
        ))
    }

    /// Rebake just the specified x-major records. Invalid or inside-solid samples
    /// clear their old records, so stale radiance cannot survive a geometry edit.
    pub fn update(
        &mut self,
        range: Range<usize>,
        baker: &Baker,
        scene: &(impl Scene + Sync),
    ) -> Result<(), GridError> {
        let start = range.start;
        let records = self
            .probes
            .get_mut(range)
            .ok_or(GridError::RangeOutOfBounds)?;
        let [nx, ny, _, _] = self.header.dimensions_count;
        let [x, y, z, step] = self.header.origin_step;
        let ids: Vec<u32> = (start..start + records.len()).map(|i| i as u32).collect();
        // A few probes are not worth the start of a thread.
        let threads = BAKE_THREADS.min(ids.len().div_ceil(2));
        let baked = crate::parallel::map(&ids, threads, |&id| {
            let cell = UVec3::new(id % nx, id / nx % ny, id / (nx * ny));
            let origin = Vec3::new(x, y, z) + cell.as_vec3() * step;
            if scene.inside_solid(origin) {
                // Ready, but without weight: an empty record would show the sky through a wall.
                return Probe::buried();
            }
            baker
                .capture(scene, origin, step)
                .unwrap_or_else(Probe::zeroed)
        });
        records.copy_from_slice(&baked);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
