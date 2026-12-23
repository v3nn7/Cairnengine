//! Editable, sparse building pieces for the existing streamed voxel runtime.
//! Read and validate the entire edit before changing a single logical voxel.

mod pose;
mod preview;
#[cfg(test)]
mod tests;

pub use pose::{Pose, Yaw};
pub use preview::{PREVIEW_WGSL, Preview, preview_cube};

use crate::{
    voxel_chunk::{AIR_ID, VoxelId},
    voxel_runtime::TerrainRuntime,
    voxel_world::{ChunkPos, VoxelEdit, VoxelWorld, split_cell},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

pub type Cell = [i32; 3];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StructureError {
    NonFinite,
    OutOfRange,
    Empty,
    Occupied {
        cell: Cell,
        found: VoxelId,
    },
    MissingFooting(Cell),
    Stale {
        cell: Cell,
        expected: VoxelId,
        found: VoxelId,
    },
}

impl fmt::Display for StructureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite => write!(f, "placement requires finite coordinates and yaw"),
            Self::OutOfRange => write!(f, "cell outside signed 32-bit coordinates"),
            Self::Empty => write!(f, "empty structure, use None to remove a piece"),
            Self::Occupied { cell, found } => write!(f, "cell {cell:?} already contains {found}"),
            Self::MissingFooting(cell) => write!(f, "missing support below {cell:?}"),
            Self::Stale {
                cell,
                expected,
                found,
            } => {
                write!(
                    f,
                    "structure changed at {cell:?}, expected {expected}, found {found}"
                )
            }
        }
    }
}

impl std::error::Error for StructureError {}

/// Persist one of these per placed piece alongside the terrain snapshot.
/// Local offsets can be negative. The pivot is independent of the occupied cells.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Structure {
    pub pose: Pose,
    #[serde(with = "local_cells")]
    cells: BTreeMap<Cell, VoxelId>,
}

// Array keys cannot be JSON object keys. Use the engine's existing sparse edit format.
mod local_cells {
    use super::*;
    use serde::{Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(
        cells: &BTreeMap<Cell, VoxelId>,
        out: S,
    ) -> Result<S::Ok, S::Error> {
        out.collect_seq(
            cells
                .iter()
                .map(|(&position, &value)| VoxelEdit { position, value }),
        )
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        input: D,
    ) -> Result<BTreeMap<Cell, VoxelId>, D::Error> {
        let mut cells = BTreeMap::new();
        for VoxelEdit { position, value } in Vec::<VoxelEdit>::deserialize(input)? {
            if value == AIR_ID || cells.insert(position, value).is_some() {
                return Err(D::Error::custom("air or duplicate structure cell"));
            }
        }
        Ok(cells)
    }
}

impl Structure {
    #[must_use]
    pub fn new(pose: Pose) -> Self {
        Self {
            pose,
            ..Self::default()
        }
    }

    /// Add, repaint or erase (AIR_ID) a local voxel. Return its old material.
    pub fn set(&mut self, local: Cell, value: VoxelId) -> VoxelId {
        if value == AIR_ID {
            self.cells.remove(&local)
        } else {
            self.cells.insert(local, value)
        }
        .unwrap_or(AIR_ID)
    }

    #[must_use]
    pub fn get(&self, local: Cell) -> VoxelId {
        self.cells.get(&local).copied().unwrap_or(AIR_ID)
    }

    fn world_cells(&self) -> Result<BTreeMap<Cell, VoxelId>, StructureError> {
        if self.cells.is_empty() {
            return Err(StructureError::Empty);
        }
        self.cells
            .iter()
            .map(|(&local, &value)| Ok((self.pose.world(local)?, value)))
            .collect()
    }

    pub fn footprint(&self) -> Result<Footprint, StructureError> {
        let cells = self.world_cells()?;
        let mut columns = BTreeMap::new();
        let mut chunks = BTreeSet::new();
        for &cell @ [x, y, z] in cells.keys() {
            columns
                .entry([x, z])
                .and_modify(|level: &mut i32| *level = (*level).min(y))
                .or_insert(y);
            chunks.insert(split_cell(cell).0);
        }
        Ok(Footprint {
            cells,
            columns,
            chunks,
        })
    }
}

/// Exact world-space occupancy. Holes between cells remain unclaimed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Footprint {
    pub cells: BTreeMap<Cell, VoxelId>,
    /// One entry per occupied [x, z] with its lowest occupied y.
    pub columns: BTreeMap<[i32; 2], i32>,
    pub chunks: BTreeSet<ChunkPos>,
}

/// Optional contact rule at placement time. Connectivity and collapse are separate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Footing {
    Free,
    /// Require contact under every cell in the lowest horizontal layer (arches, bridges).
    Base,
    /// Require contact under the lowest cell of every occupied XZ column.
    EveryColumn,
}

/// Actual changed cells in world XYZ order. The two lists share the same indices.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub before: Vec<VoxelEdit>,
    pub after: Vec<VoxelEdit>,
    /// Written chunks including unloaded ones. The runtime tracks neighbour recooks.
    pub chunks: BTreeSet<ChunkPos>,
}

/// Inspect a placement, replacement or removal without touching any world state.
/// Supply only trusted current metadata for this piece. A missing side denotes air.
pub fn preview(
    world: &VoxelWorld,
    current: Option<&Structure>,
    next: Option<&Structure>,
    footing: Footing,
) -> Result<Preview, StructureError> {
    let old = current
        .map(Structure::world_cells)
        .transpose()?
        .unwrap_or_default();
    for (&cell, &expected) in &old {
        let found = world.voxel(cell);
        if expected != found {
            return Err(StructureError::Stale {
                cell,
                expected,
                found,
            });
        }
    }
    let footprint = next
        .map(Structure::footprint)
        .transpose()?
        .unwrap_or_default();
    // Test against the world with this piece lifted. Its old voxels must neither
    // block a rotation through itself nor count as supports after moving up.
    let remaining = |cell| {
        if old.contains_key(&cell) {
            AIR_ID
        } else {
            world.voxel(cell)
        }
    };
    let mut occupied = BTreeMap::new();
    for &cell in footprint.cells.keys() {
        let found = remaining(cell);
        if found != AIR_ID {
            occupied.insert(cell, found);
        }
    }
    let mut unsupported = BTreeSet::new();
    if footing != Footing::Free {
        let base = footprint.columns.values().min();
        for (&[x, z], &y) in &footprint.columns {
            if footing == Footing::Base && Some(&y) != base {
                continue;
            }
            if y.checked_sub(1)
                .is_none_or(|below| remaining([x, below, z]) == AIR_ID)
            {
                unsupported.insert([x, y, z]);
            }
        }
    }
    Ok(Preview {
        old,
        footprint,
        occupied,
        unsupported,
    })
}

/// Validate again under the exclusive runtime borrow. No writes occur on error.
/// Use (None, Some) to place, (Some, Some) to move/edit, (Some, None) to remove.
pub fn apply(
    runtime: &mut TerrainRuntime,
    current: Option<&Structure>,
    next: Option<&Structure>,
    footing: Footing,
) -> Result<Changes, StructureError> {
    let changes = preview(runtime.world(), current, next, footing)?.into_changes()?;
    for edit in &changes.after {
        runtime.set_voxel(edit.position, edit.value);
    }
    Ok(changes)
}
