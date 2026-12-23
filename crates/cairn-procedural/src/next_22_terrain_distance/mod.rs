//! Render-only, bounded quadtree for the terrain outside TerrainRuntime's editable window.
//! One persistent stream per view. No dense voxels, collision data or extra world snapshots.

use crate::{
    voxel_chunk::CHUNK_SIZE,
    voxel_runtime::TerrainRuntime,
    voxel_terrain::surface_height,
    voxel_world::{ChunkPos, MAX_HORIZONTAL_RADIUS, WorldError},
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
    sync::Arc,
};

mod plan;
use plan::Rect;

pub const SHADER: &str = include_str!("distance.wgsl");
/// A tile always costs 81 height samples, independent of its world size.
pub const QUADS: usize = 8;
pub const SAMPLES: usize = (QUADS + 1) * (QUADS + 1);
/// Top surface and four vertical skirts. No index buffer.
pub const VERTICES: u32 = ((QUADS * QUADS + 4 * QUADS) * 6) as u32;
const EDGE: i32 = CHUNK_SIZE as i32;
const MIN_CHUNK: i32 = i32::MIN / EDGE;
const MAX_CHUNK: i32 = i32::MAX / EDGE;
const _: () = assert!(CHUNK_SIZE == 16 && QUADS == 8);

#[derive(Debug, Clone, Copy)]
pub struct View {
    /// Same focus and horizontal radius as the immediately preceding TerrainRuntime::tick.
    pub focus: ChunkPos,
    pub editable_radius: u8,
    /// Inclusive square visibility radius in chunks. Zero disables the distant layer.
    pub radius: u16,
    /// Floating origin in world cells, shared with the near renderer.
    pub anchor: [i32; 3],
}

/// Conservative AABB in anchor-relative cells, suitable for the renderer's frustum test.
#[derive(Debug, Clone, Copy)]
pub struct Bounds {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

/// Globally aligned quadtree node. Level zero covers one XZ chunk column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Tile {
    level: u8,
    origin: [i32; 2],
}

impl Tile {
    pub fn level(self) -> u8 {
        self.level
    }

    pub fn origin(self) -> [i32; 2] {
        self.origin
    }

    pub fn span(self) -> i32 {
        1 << self.level
    }

    fn heights(self, seed: u64) -> [i32; SAMPLES] {
        let step = self.span() * EDGE / QUADS as i32;
        std::array::from_fn(|i| {
            // Only the outermost corner at the positive world limit needs clamping.
            let cell = |chunk: i32, n: usize| (chunk * EDGE).saturating_add(n as i32 * step);
            let x = cell(self.origin[0], i % (QUADS + 1));
            let z = cell(self.origin[1], i / (QUADS + 1));
            // surface_height is the last occupied voxel. Draw its upper face.
            surface_height(seed, x, z) + 1
        })
    }
}

/// A complete overwrite of a fixed GPU slot. Row-major X then Z, in absolute cell heights.
#[derive(Clone, Debug)]
pub struct Upload {
    pub tile: Tile,
    pub slot: u16,
    pub heights: Arc<[i32; SAMPLES]>,
}

impl Upload {
    pub fn byte_offset(&self) -> u64 {
        u64::from(self.slot) * std::mem::size_of::<[i32; SAMPLES]>() as u64
    }
}

/// Render only [min, max) in XZ chunk coordinates, even if the cached source is larger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Draw {
    pub source: Tile,
    pub slot: u16,
    pub min: [i32; 2],
    pub max: [i32; 2],
}

impl Draw {
    /// Two instance-rate Float32x4 attributes for distance.wgsl.
    pub fn instance(self, anchor: [i32; 3]) -> [[f32; 4]; 2] {
        let [x, z] = self.source.origin;
        let step = (self.source.span() * EDGE) as f32 / QUADS as f32;
        let grid = |offset: i32| offset as f32 * EDGE as f32 / step;
        [
            [
                relative(x, anchor[0]),
                relative(z, anchor[2]),
                step,
                f32::from(self.slot),
            ],
            [
                grid(self.min[0] - x),
                grid(self.min[1] - z),
                grid(self.max[0] - x),
                grid(self.max[1] - z),
            ],
        ]
    }
}

fn relative(chunk: i32, anchor: i32) -> f32 {
    (i64::from(chunk) * i64::from(EDGE) - i64::from(anchor)) as f32
}

#[derive(Default, Debug)]
pub struct Frame {
    /// Apply these before submitting any instances for this frame.
    pub uploads: Vec<Upload>,
    /// Full replacement list. A retained slot alone never implies visibility.
    pub draws: Vec<Draw>,
    /// Visible, admitted leaves still awaiting their exact LOD (includes fallbacks).
    pub pending: usize,
    /// Farthest leaves excluded by capacity. These do not keep the queue busy.
    pub overflow: usize,
    pub fallback_draws: usize,
}

struct Entry {
    data: Upload,
    used: u64,
}

pub struct TerrainDistance {
    capacity: u16,
    seed: Option<u64>,
    frame: u64,
    cache: BTreeMap<Tile, Entry>,
}

impl TerrainDistance {
    pub fn new(capacity: u16) -> Self {
        Self {
            capacity,
            seed: None,
            frame: 0,
            cache: BTreeMap::new(),
        }
    }

    /// Replay after GPU buffer recreation without resampling the world.
    pub fn resident(&self) -> impl ExactSizeIterator<Item = &Upload> {
        self.cache.values().map(|entry| &entry.data)
    }

    /// Call after the near tick, including while loads/cooks are pending.
    /// The predicate must be conservative for internal nodes. Budget counts new grids.
    pub fn tick(
        &mut self,
        runtime: &TerrainRuntime,
        view: View,
        budget: usize,
        visible: impl FnMut(Bounds) -> bool,
    ) -> Result<Frame, WorldError> {
        if view.editable_radius > MAX_HORIZONTAL_RADIUS {
            return Err(WorldError::InvalidRadius);
        }
        if !view
            .focus
            .iter()
            .all(|c| (MIN_CHUNK..=MAX_CHUNK).contains(c))
        {
            return Err(WorldError::InvalidFocus);
        }
        let seed = runtime.world().seed();
        if self.seed != Some(seed) {
            self.cache.clear();
            self.seed = Some(seed);
        }
        self.frame += 1;
        let mut leaves = plan::collect(runtime, view, visible);
        let capacity = usize::from(self.capacity);
        let mut result = Frame {
            overflow: leaves.len().saturating_sub(capacity),
            ..Frame::default()
        };
        leaves.truncate(capacity);

        // Pin exact hits first. A near miss must never displace another admitted leaf.
        let mut missing = Vec::new();
        for &(_, tile, _) in &leaves {
            if let Some(entry) = self.cache.get_mut(&tile) {
                entry.used = self.frame;
            } else {
                missing.push(tile);
            }
        }
        let count = budget.min(missing.len());
        result.pending = missing.len() - count;
        let mut victims = BinaryHeap::new();
        if count > capacity - self.cache.len() {
            victims.extend(self.cache.iter().filter_map(|(&tile, entry)| {
                (entry.used != self.frame).then_some(Reverse((entry.used, tile)))
            }));
        }
        for tile in missing.into_iter().take(count) {
            let slot = if self.cache.len() < capacity {
                self.cache.len() as u16
            } else {
                // Admission was capped before pinning, so every miss has an unpinned slot.
                let Reverse((_, old)) = victims.pop().expect("room for admitted tile");
                self.cache.remove(&old).unwrap().data.slot
            };
            let data = Upload {
                tile,
                slot,
                heights: Arc::new(tile.heights(seed)),
            };
            result.uploads.push(data.clone());
            self.cache.insert(
                tile,
                Entry {
                    data,
                    used: self.frame,
                },
            );
        }

        // Resolve fallbacks only after slot reuse. Always clip to the new leaf footprint.
        for (_, tile, region) in leaves {
            if self.draw(tile, region, &mut result.draws) {
                continue;
            }
            let before = result.draws.len();
            let mut ancestor = tile;
            while ancestor.level < u16::BITS as u8 - 1 {
                ancestor = ancestor.parent();
                if self.draw(ancestor, region, &mut result.draws) {
                    break;
                }
            }
            if before == result.draws.len() && tile.level > 0 {
                // On coarsening, reuse the previous finer cut for one LOD step.
                for child in tile.children() {
                    if let Some(part) = child.rect().intersection(region) {
                        self.draw(child, part, &mut result.draws);
                    }
                }
            }
            result.fallback_draws += result.draws.len() - before;
        }
        Ok(result)
    }

    fn draw(&mut self, source: Tile, area: Rect, out: &mut Vec<Draw>) -> bool {
        let Some(entry) = self.cache.get_mut(&source) else {
            return false;
        };
        entry.used = self.frame;
        out.push(Draw {
            source,
            slot: entry.data.slot,
            min: area.min,
            max: area.max,
        });
        true
    }
}

#[cfg(test)]
mod tests;
