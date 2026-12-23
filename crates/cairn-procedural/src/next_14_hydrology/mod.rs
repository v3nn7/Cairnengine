//! Static, integer-grid drainage over signed XZ columns. The cache holds complete
//! catchments, independent of the loaded voxel window. See INTEGRATION.md.

mod routing;
#[cfg(test)]
mod tests;

use crate::{voxel_chunk::CHUNK_SIZE, voxel_terrain::surface_height};
use std::{collections::HashMap, fmt, num::NonZeroU32};

/// Version of drainage, spill and channel stage rules, separate from the terrain save.
pub const HYDROLOGY_VERSION: u16 = 1;
pub const HYDROLOGY_WGSL: &str = include_str!("hydrology.wgsl");
/// One halo cell on every side for shoreline and step faces.
pub const TILE_EDGE: usize = CHUNK_SIZE + 2;
pub type Xz = [i32; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Contributing columns needed to form a channel. Each column supplies one unit.
    pub stream_min_cells: NonZeroU32,
    /// Hard bound on distinct bed samples per worker, including plateau searches.
    pub max_columns: NonZeroU32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            stream_min_cells: NonZeroU32::new(64).unwrap(),
            max_columns: NonZeroU32::new(131_072).unwrap(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HydroError {
    InvalidChunk(Xz),
    CatchmentTooLarge { max_columns: u32 },
}

impl fmt::Display for HydroError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidChunk(c) => write!(f, "chunk {c:?} outside signed voxel space"),
            Self::CatchmentTooLarge { max_columns } => {
                write!(f, "drainage search exceeds {max_columns} columns")
            }
        }
    }
}
impl std::error::Error for HydroError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Water {
    Dry,
    /// Stage above the voxel face in units of 1/256 voxel.
    Stream {
        depth_256: u8,
    },
    /// Horizontal standing water. Catchments retain water up to their lowest saddle.
    Lake {
        level_y: i32,
    },
}

/// A column covers [x,x+1) x [z,z+1). All coordinates are absolute except GPU texels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Column {
    /// Upper face of the top solid voxel, in world units.
    pub bed_y: i32,
    /// Stable terminal XZ of the drainage tree, including for dry slopes.
    pub basin: Xz,
    /// Cardinal topographic receiver. Only the terminal has none.
    pub downstream: Option<Xz>,
    /// Exact upstream area including this column, not a velocity.
    pub contributing_cells: u32,
    pub water: Water,
}

impl Column {
    #[must_use]
    pub fn depth(self) -> f32 {
        match self.water {
            Water::Dry => 0.0,
            Water::Stream { depth_256 } => f32::from(depth_256) / 256.0,
            Water::Lake { level_y } => (i64::from(level_y) - i64::from(self.bed_y)) as f32,
        }
    }

    /// Rest surface relative to the same floating origin used by the terrain.
    /// Dry columns return the bed, which allows adjacent wet faces to be clipped.
    #[must_use]
    pub fn surface_y(self, origin_y: i32) -> f32 {
        let relative = |y| (i64::from(y) - i64::from(origin_y)) as f32;
        match self.water {
            Water::Lake { level_y } => relative(level_y),
            _ => relative(self.bed_y) + self.depth(),
        }
    }
}

/// Use one worker per immutable terrain revision. Only key lookups access the
/// hash table. No tie, traversal or output depends on hash iteration order.
pub struct Hydrology {
    bed: Box<dyn Fn(Xz) -> i32 + Send + Sync>,
    settings: Settings,
    nodes: HashMap<Xz, routing::Node>,
}

impl Hydrology {
    /// Baseline of VoxelWorld, including nonresident columns. Does not see edits.
    #[must_use]
    pub fn new(seed: u64, settings: Settings) -> Self {
        Self::from_bed(move |[x, z]| surface_height(seed, x, z) + 1, settings)
    }

    /// Supply an immutable world-space top-face sampler to include authored
    /// terrain or sparse edits. A resident-only sampler breaks seam guarantees.
    pub fn from_bed(bed: impl Fn(Xz) -> i32 + Send + Sync + 'static, settings: Settings) -> Self {
        Self {
            bed: Box::new(bed),
            settings,
            nodes: HashMap::new(),
        }
    }

    pub fn clear(&mut self) {
        self.nodes.clear();
    }

    /// Solve the full upstream tree even when only one column was requested.
    /// Evict and retry once if older catchments occupied the working budget.
    pub fn sample(&mut self, cell: Xz) -> Result<Column, HydroError> {
        let had_cache = !self.nodes.is_empty();
        match self.resolve(cell) {
            Ok(c) => Ok(c),
            Err(e) => {
                self.clear();
                if !had_cache {
                    return Err(e);
                }
                let result = self.resolve(cell);
                if result.is_err() {
                    self.clear();
                }
                result
            }
        }
    }

    /// Horizontal chunk indices, not a cell origin. Vertical chunks share one tile.
    /// Only halos beyond i32 world limits repeat the last legal cell.
    pub fn chunk(&mut self, coord: Xz) -> Result<HydroChunk, HydroError> {
        let [Some(x), Some(z)] = coord.map(|v| v.checked_mul(CHUNK_SIZE as i32)) else {
            return Err(HydroError::InvalidChunk(coord));
        };
        let mut cells = Vec::with_capacity(TILE_EDGE * TILE_EDGE);
        for dz in -1..=CHUNK_SIZE as i32 {
            for dx in -1..=CHUNK_SIZE as i32 {
                cells.push(self.sample([x.saturating_add(dx), z.saturating_add(dz)])?);
            }
        }
        Ok(HydroChunk {
            origin: [x, z],
            cells,
        })
    }
}

/// Immutable row-major tile including both negative and positive halos.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HydroChunk {
    origin: Xz,
    cells: Vec<Column>,
}

impl HydroChunk {
    #[must_use]
    pub fn origin(&self) -> Xz {
        self.origin
    }

    /// Local XZ, including the halo at -1 and CHUNK_SIZE.
    #[must_use]
    pub fn get(&self, [x, z]: Xz) -> Option<&Column> {
        let valid = -1..=CHUNK_SIZE as i32;
        if !valid.contains(&x) || !valid.contains(&z) {
            return None;
        }
        self.cells
            .get((z + 1) as usize * TILE_EDGE + (x + 1) as usize)
    }

    /// Rgba32Float, X fastest, unfiltered. Channels store relative surface Y,
    /// vertical depth and unit XZ current direction. Standing water has no current.
    #[must_use]
    pub fn texels(&self, origin_y: i32) -> Vec<[f32; 4]> {
        self.cells
            .iter()
            .enumerate()
            .map(|(i, &cell)| {
                let mut value = [cell.surface_y(origin_y), cell.depth(), 0.0, 0.0];
                if let (Water::Stream { .. }, Some([x, z])) = (cell.water, cell.downstream) {
                    let wx = self.origin[0].saturating_add((i % TILE_EDGE) as i32 - 1);
                    let wz = self.origin[1].saturating_add((i / TILE_EDGE) as i32 - 1);
                    value[2] = (x - wx) as f32;
                    value[3] = (z - wz) as f32;
                }
                value
            })
            .collect()
    }
}
