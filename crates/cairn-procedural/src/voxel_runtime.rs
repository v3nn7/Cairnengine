//! CPU-to-renderer/physics boundary for a running editable voxel world. A frame yields only
//! replaced/removed chunks. A retained payload owns both outputs from one occupancy revision.

use crate::{
    voxel_chunk::{AIR_ID, CHUNK_SIZE as N, FaceDir, VoxelChunk, VoxelId},
    voxel_world::{ChunkPos, VoxelWorld, VoxelWorldSave, WorldError},
};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Right-handed Y-up, chunk-local integer cell boundaries; UVs repeat once per voxel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChunkVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}
/// Contiguous triangle-list draw in a single palette material.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialDraw {
    pub material: VoxelId,
    pub first_index: u32,
    pub index_count: u32,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChunkSurface {
    pub vertices: Vec<ChunkVertex>,
    pub indices: Vec<u32>,
    pub draws: Vec<MaterialDraw>,
}
/// Exact local occupancy box, [min,max), in unit voxel coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SolidBox {
    pub min: [u8; 3],
    pub max: [u8; 3],
}
impl SolidBox {
    #[must_use]
    pub fn center(self) -> [f32; 3] {
        std::array::from_fn(|i| (f32::from(self.min[i]) + f32::from(self.max[i])) * 0.5)
    }
    #[must_use]
    pub fn size(self) -> [f32; 3] {
        std::array::from_fn(|i| f32::from(self.max[i] - self.min[i]))
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct ChunkPayload {
    pub coord: ChunkPos,
    pub origin: [i32; 3],
    pub version: u64,
    pub surface: ChunkSurface,
    pub colliders: Vec<SolidBox>,
}
#[derive(Debug, Default)]
pub struct TerrainFrame {
    /// Drop both old GPU and physics handles immediately, even when the cook budget is zero.
    pub removed: Vec<ChunkPos>,
    /// Replace the previous pair for each coordinate. Empty payloads clear any previous geometry.
    pub replaced: Vec<Arc<ChunkPayload>>,
    pub stream_remaining: usize,
    pub cook_remaining: usize,
}
/// Sole owner of the source world and current materialized payloads. Patches are atomic per chunk,
/// not across the whole window. A backwards-compatible edit may be saved before it is cooked.
pub struct TerrainRuntime {
    world: VoxelWorld,
    products: BTreeMap<ChunkPos, Arc<ChunkPayload>>,
    version: u64,
}
impl TerrainRuntime {
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            world: VoxelWorld::new(seed),
            products: BTreeMap::new(),
            version: 0,
        }
    }
    pub fn from_snapshot(save: VoxelWorldSave) -> Result<Self, WorldError> {
        Ok(Self {
            world: VoxelWorld::from_snapshot(save)?,
            products: BTreeMap::new(),
            version: 0,
        })
    }
    #[must_use]
    pub fn world(&self) -> &VoxelWorld {
        &self.world
    }
    pub fn set_voxel(&mut self, cell: [i32; 3], material: VoxelId) -> bool {
        self.world.set_voxel(cell, material)
    }
    #[must_use]
    pub fn snapshot(&self) -> VoxelWorldSave {
        self.world.snapshot()
    }
    pub fn chunks(&self) -> impl Iterator<Item = &ChunkPayload> {
        self.products.values().map(Arc::as_ref)
    }
    #[must_use]
    pub fn chunk(&self, pos: ChunkPos) -> Option<&ChunkPayload> {
        self.products.get(&pos).map(Arc::as_ref)
    }
    /// `stream_budget` counts combined loads/unloads; `cook_budget` counts payload replacements.
    pub fn tick(
        &mut self,
        focus: ChunkPos,
        horizontal: u8,
        vertical: u8,
        stream_budget: usize,
        cook_budget: usize,
    ) -> Result<TerrainFrame, WorldError> {
        let step = self
            .world
            .stream_to(focus, horizontal, vertical, stream_budget)?;
        let mut frame = TerrainFrame {
            removed: step.unloaded,
            stream_remaining: step.remaining,
            ..TerrainFrame::default()
        };
        for p in &frame.removed {
            self.products.remove(p);
        }
        for p in self.world.take_dirty(cook_budget) {
            if let Some(chunk) = self.world.chunk(p) {
                self.version += 1;
                let data = Arc::new(ChunkPayload {
                    coord: p,
                    origin: p.map(|n| n * N as i32),
                    version: self.version,
                    surface: surface(&self.world, p, chunk),
                    colliders: solid_boxes(chunk),
                });
                self.products.insert(p, Arc::clone(&data));
                frame.replaced.push(data);
            }
        }
        frame.cook_remaining = self.world.dirty_len();
        Ok(frame)
    }
}
const AREA: usize = N * N;
fn cell(a: [usize; 3]) -> usize {
    a[0] + a[2] * N + a[1] * AREA
}
fn surface(world: &VoxelWorld, p: ChunkPos, chunk: &VoxelChunk) -> ChunkSurface {
    let mut dst = ChunkSurface::default();
    let mut batches = BTreeMap::<VoxelId, Vec<u32>>::new();
    if chunk.is_empty() {
        return dst;
    }
    let cells = chunk.as_slice();
    for dir in FaceDir::ALL {
        let d = dir.normal();
        let axis = d.iter().position(|v| *v != 0).unwrap();
        let (us, vs) = match axis {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        let other = world
            .chunk(std::array::from_fn(|i| p[i] + d[i]))
            .map(VoxelChunk::as_slice);
        for layer in 0..N {
            let mut mask = [AIR_ID; AREA];
            for v in 0..N {
                for u in 0..N {
                    let mut a = [0; 3];
                    a[axis] = layer;
                    a[us] = u;
                    a[vs] = v;
                    let mat = cells[cell(a)];
                    if mat == AIR_ID {
                        continue;
                    }
                    let next = layer as i32 + d[axis];
                    let neighbor = if (0..N as i32).contains(&next) {
                        a[axis] = next as usize;
                        cells[cell(a)]
                    } else {
                        a[axis] = if next < 0 { N - 1 } else { 0 };
                        other.map_or(AIR_ID, |c| c[cell(a)])
                    };
                    if neighbor == AIR_ID {
                        mask[v * N + u] = mat;
                    }
                }
            }
            for v in 0..N {
                for u in 0..N {
                    let mat = mask[v * N + u];
                    if mat == AIR_ID {
                        continue;
                    }
                    let mut w = 1;
                    while u + w < N && mask[v * N + u + w] == mat {
                        w += 1;
                    }
                    let mut h = 1;
                    while v + h < N
                        && mask[(v + h) * N + u..(v + h) * N + u + w]
                            .iter()
                            .all(|&a| a == mat)
                    {
                        h += 1;
                    }
                    for row in v..v + h {
                        mask[row * N + u..row * N + u + w].fill(AIR_ID);
                    }
                    let mut base = [0.; 3];
                    base[axis] = layer as f32;
                    base[us] = u as f32;
                    base[vs] = v as f32;
                    let mut size = [1.; 3];
                    size[us] = w as f32;
                    size[vs] = h as f32;
                    let idx = dst.vertices.len() as u32;
                    for (c, uv) in dir.corners().into_iter().zip(FaceDir::uvs()) {
                        dst.vertices.push(ChunkVertex {
                            position: std::array::from_fn(|i| base[i] + c[i] * size[i]),
                            normal: dir.normal_vec3().to_array(),
                            uv: [uv[0] * w as f32, uv[1] * h as f32],
                        });
                    }
                    batches.entry(mat).or_default().extend([
                        idx,
                        idx + 1,
                        idx + 2,
                        idx,
                        idx + 2,
                        idx + 3,
                    ]);
                }
            }
        }
    }
    for (material, indices) in batches {
        dst.draws.push(MaterialDraw {
            material,
            first_index: dst.indices.len() as u32,
            index_count: indices.len() as u32,
        });
        dst.indices.extend(indices);
    }
    dst
}
/// Greedily merge *solid volume*, not rendered faces. A buried chunk still collides even if its mesh is empty.
fn solid_boxes(chunk: &VoxelChunk) -> Vec<SolidBox> {
    let mut rows = [[0u16; N]; N]; // y,z -> occupied x bits, exactly 16 voxels per row
    const {
        assert!(N == 16);
    }
    for (y, layer) in chunk.as_slice().as_chunks::<AREA>().0.iter().enumerate() {
        for (z, row) in layer.as_chunks::<N>().0.iter().enumerate() {
            rows[y][z] = row
                .iter()
                .enumerate()
                .fold(0u16, |mask, (x, &id)| mask | ((id != AIR_ID) as u16) << x);
        }
    }
    let mut out = Vec::new();
    for y in 0..N {
        for z in 0..N {
            while rows[y][z] != 0 {
                let bits = rows[y][z];
                let x = bits.trailing_zeros() as usize;
                let w = (bits >> x).trailing_ones() as usize;
                let mask = (((1u32 << w) - 1) << x) as u16;
                let mut depth = 1;
                while z + depth < N && rows[y][z + depth] & mask == mask {
                    depth += 1;
                }
                let mut height = 1;
                while y + height < N
                    && rows[y + height][z..z + depth]
                        .iter()
                        .all(|row| row & mask == mask)
                {
                    height += 1;
                }
                for layer in &mut rows[y..y + height] {
                    for row in &mut layer[z..z + depth] {
                        *row &= !mask;
                    }
                }
                out.push(SolidBox {
                    min: [x as u8, y as u8, z as u8],
                    max: [(x + w) as u8, (y + height) as u8, (z + depth) as u8],
                });
            }
        }
    }
    out
}
