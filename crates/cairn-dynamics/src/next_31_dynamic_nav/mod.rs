//! Incremental navigation over the same signed 16x16x16 chunks as TerrainRuntime.
//! Positions denote the voxel at the agent's feet. The supporting voxel is one
//! cell below. Multiple storeys in a column are independent search nodes.
//!
//! Keep one instance per terrain lifetime. Feed removals then replacements in
//! frame order, cook a bounded number of chunks and advance the request queue.
//! See README.md for the runtime and optional compute pass contracts.

mod search;

use search::Job;
pub use search::{Failure, Limits, Path, Request, ResultItem, SubmitError};
use std::collections::{BTreeMap, VecDeque};

pub type Chunk = [i32; 3];
pub type Cell = [i32; 3];
pub const EDGE: usize = 16;
pub const COLUMNS: usize = EDGE * EDGE;
pub const VOLUME: usize = COLUMNS * EDGE;
pub const COLUMN_MASKS_WGSL: &str = include_str!("column_masks.wgsl");

/// One bit per occupied Y in each XZ column. Material IDs stay in native
/// VoxelChunk::as_slice order. Clearance across seams is evaluated on demand.
pub type Masks = [u32; COLUMNS];

struct Tile {
    revision: u64,
    voxels: Box<[u16]>,
    masks: Option<Box<Masks>>,
}

fn column_masks(voxels: &[u16]) -> Box<Masks> {
    let mut masks = Box::new([0; COLUMNS]);
    for (y, layer) in voxels.as_chunks::<COLUMNS>().0.iter().enumerate() {
        for (mask, &id) in masks.iter_mut().zip(layer) {
            *mask |= u32::from(id != 0) << y;
        }
    }
    masks
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageError {
    InvalidChunk,
    WrongVolume,
    OutOfOrder,
    Capacity,
}

impl std::fmt::Display for StageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidChunk => "chunk exceeds signed voxel coordinates",
            Self::WrongVolume => "expected a complete 16x16x16 voxel snapshot",
            Self::OutOfOrder => "terrain payload versions must increase in frame order",
            Self::Capacity => "navigation tile limit reached",
        })
    }
}

impl std::error::Error for StageError {}

/// Bounded resident set, one pending cook per coordinate and one path per ID.
pub struct DynamicNav {
    tiles: BTreeMap<Chunk, Tile>,
    dirty: VecDeque<Chunk>,
    jobs: VecDeque<Job>,
    tile_limit: usize,
    job_limit: usize,
    last_version: u64,
}

impl DynamicNav {
    pub fn new(tile_limit: usize, job_limit: usize) -> Self {
        Self {
            tiles: BTreeMap::new(),
            dirty: VecDeque::new(),
            jobs: VecDeque::new(),
            tile_limit,
            job_limit,
            last_version: 0,
        }
    }

    pub fn pending_chunks(&self) -> usize {
        self.dirty.len()
    }

    pub fn pending_paths(&self) -> usize {
        self.jobs.len()
    }

    pub fn resident_chunks(&self) -> usize {
        self.tiles.len()
    }

    /// TerrainRuntime emits globally increasing versions starting at 1.
    /// Copy at the frame boundary, before a later edit can change the source.
    /// A neighbour-only recook with unchanged voxel IDs keeps the nav revision.
    /// Returns whether any new work was staged. Failures leave the queue intact.
    pub fn stage(
        &mut self,
        coord: Chunk,
        version: u64,
        voxels: &[u16],
    ) -> Result<bool, StageError> {
        if coord.iter().any(|v| v.checked_mul(EDGE as i32).is_none()) {
            return Err(StageError::InvalidChunk);
        }
        if voxels.len() != VOLUME {
            return Err(StageError::WrongVolume);
        }
        if version <= self.last_version {
            return Err(StageError::OutOfOrder);
        }
        let old = self.tiles.get(&coord);
        if old.is_none() && self.tiles.len() >= self.tile_limit {
            return Err(StageError::Capacity);
        }
        self.last_version = version;
        if old.is_some_and(|tile| tile.voxels.as_ref() == voxels) {
            return Ok(false);
        }
        if !old.is_some_and(|tile| tile.masks.is_none()) {
            self.dirty.push_back(coord);
        }
        self.tiles.insert(
            coord,
            Tile {
                revision: version,
                voxels: voxels.into(),
                masks: None,
            },
        );
        self.invalidate(coord);
        Ok(true)
    }

    /// Unloads apply even with a zero rebuild budget.
    pub fn remove(&mut self, coord: Chunk) -> bool {
        let Some(tile) = self.tiles.remove(&coord) else {
            return false;
        };
        if tile.masks.is_none() {
            self.dirty.retain(|&c| c != coord);
        }
        self.invalidate(coord);
        true
    }

    fn invalidate(&mut self, coord: Chunk) {
        for job in &mut self.jobs {
            job.invalidate(coord);
        }
    }

    /// Process at most this many 16x16x16 snapshots in FIFO order. Each becomes
    /// visible atomically. Cross-chunk edges are derived from both live masks.
    pub fn rebuild(&mut self, budget: usize) -> usize {
        let count = budget.min(self.dirty.len());
        for _ in 0..count {
            let coord = self.dirty.pop_front().unwrap();
            let tile = self.tiles.get_mut(&coord).unwrap();
            tile.masks = Some(column_masks(&tile.voxels));
        }
        count
    }

    /// Optional GPU path. Upload this exact snapshot and retain its ticket.
    pub fn next_upload(&self) -> Option<(Chunk, u64, &[u16])> {
        let &coord = self.dirty.front()?;
        let tile = &self.tiles[&coord];
        Some((coord, tile.revision, &tile.voxels))
    }

    /// Accept a trusted column_masks.wgsl readback only for the pending
    /// revision. Late completions cannot undo an edit, unload or CPU fallback.
    pub fn finish_upload(&mut self, coord: Chunk, revision: u64, masks: Masks) -> bool {
        let Some(tile) = self.tiles.get_mut(&coord) else {
            return false;
        };
        if tile.revision != revision || tile.masks.is_some() || masks.iter().any(|&m| m > 0xffff) {
            return false;
        }
        tile.masks = Some(Box::new(masks));
        self.dirty.retain(|&c| c != coord);
        true
    }

    /// Check before following a cached path on this terrain. Includes explored
    /// blockers and absent neighbours, which could later open a cheaper route.
    pub fn is_current(&self, path: &Path) -> bool {
        path.dependencies
            .iter()
            .all(|(coord, &version)| self.tiles.get(coord).map(|tile| tile.revision) == version)
    }
}

#[cfg(test)]
mod tests;
