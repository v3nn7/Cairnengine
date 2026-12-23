use super::{Cell, Changes, Footprint, StructureError, pose::checked_cell};
use crate::{
    voxel_chunk::{AIR_ID, FaceDir, VoxelId},
    voxel_world::{VoxelEdit, split_cell},
};
use std::collections::{BTreeMap, BTreeSet};

pub const PREVIEW_WGSL: &str = include_str!("preview.wgsl");

#[derive(Debug)]
pub struct Preview {
    pub(super) old: BTreeMap<Cell, VoxelId>,
    pub(super) footprint: Footprint,
    pub(super) occupied: BTreeMap<Cell, VoxelId>,
    pub(super) unsupported: BTreeSet<Cell>,
}

impl Preview {
    #[must_use]
    pub fn footprint(&self) -> &Footprint {
        &self.footprint
    }

    #[must_use]
    pub fn occupied(&self) -> &BTreeMap<Cell, VoxelId> {
        &self.occupied
    }

    #[must_use]
    pub fn unsupported(&self) -> &BTreeSet<Cell> {
        &self.unsupported
    }

    pub fn validate(&self) -> Result<(), StructureError> {
        if let Some((&cell, &found)) = self.occupied.first_key_value() {
            return Err(StructureError::Occupied { cell, found });
        }
        if let Some(&cell) = self.unsupported.first() {
            return Err(StructureError::MissingFooting(cell));
        }
        Ok(())
    }

    /// A deterministic, duplicate-free batch for the journal. Keep its revision
    /// from the same world read and commit conditionally on that revision.
    pub fn into_changes(self) -> Result<Changes, StructureError> {
        self.validate()?;
        let mut changes = Changes::default();
        let mut union = self.old;
        for &cell in self.footprint.cells.keys() {
            union.entry(cell).or_insert(AIR_ID);
        }
        for (position, before) in union {
            let after = self
                .footprint
                .cells
                .get(&position)
                .copied()
                .unwrap_or(AIR_ID);
            if before != after {
                changes.before.push(VoxelEdit {
                    position,
                    value: before,
                });
                changes.after.push(VoxelEdit {
                    position,
                    value: after,
                });
                changes.chunks.insert(split_cell(position).0);
            }
        }
        Ok(changes)
    }

    /// Per-instance Sint32x4. Subtract origin before conversion to GPU floats.
    /// Bit zero marks occupied cells and bit one marks missing footing.
    pub fn instances(&self, origin: Cell) -> Result<Vec<[i32; 4]>, StructureError> {
        self.footprint
            .cells
            .keys()
            .map(|cell| {
                let [x, y, z] = checked_cell(std::array::from_fn(|i| {
                    i64::from(cell[i]) - i64::from(origin[i])
                }))?;
                let flags = i32::from(self.occupied.contains_key(cell))
                    | (i32::from(self.unsupported.contains(cell)) << 1);
                Ok([x, y, z, flags])
            })
            .collect()
    }
}

/// Upload once as a CCW triangle list. Position and UV follow the terrain mesher.
#[must_use]
pub fn preview_cube() -> [[f32; 5]; 36] {
    std::array::from_fn(|i| {
        let face = FaceDir::ALL[i / 6];
        let corner = [0, 1, 2, 0, 2, 3][i % 6];
        let [x, y, z] = face.corners()[corner];
        let [u, v] = FaceDir::uvs()[corner];
        [x, y, z, u, v]
    })
}
