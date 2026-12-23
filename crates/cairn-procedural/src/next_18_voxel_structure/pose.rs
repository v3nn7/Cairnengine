//! Lattice transforms about the centre of the local origin voxel.

use super::{Cell, StructureError};
use crate::voxel_chunk::FaceDir;
use serde::{Deserialize, Serialize};

/// Right-handed quarter turns about +Y. A positive turn sends +X to -Z.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Yaw {
    #[default]
    Y0,
    Y90,
    Y180,
    Y270,
}

impl Yaw {
    #[must_use]
    pub fn from_quarters(turns: i32) -> Self {
        [Self::Y0, Self::Y90, Self::Y180, Self::Y270][turns.rem_euclid(4) as usize]
    }

    fn rotate(self, [x, y, z]: [i64; 3]) -> [i64; 3] {
        match self {
            Self::Y0 => [x, y, z],
            Self::Y90 => [z, y, -x],
            Self::Y180 => [-x, y, -z],
            Self::Y270 => [-z, y, x],
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pose {
    /// World cell corresponding to local [0, 0, 0]. The pivot may be a hole.
    pub anchor: Cell,
    pub yaw: Yaw,
}

pub(super) fn checked_cell([x, y, z]: [i64; 3]) -> Result<Cell, StructureError> {
    let narrow = |n| i32::try_from(n).map_err(|_| StructureError::OutOfRange);
    Ok([narrow(x)?, narrow(y)?, narrow(z)?])
}

impl Pose {
    /// Select the containing unit cell and nearest quarter turn. Coordinates are
    /// absolute (add any floating origin before snapping). At a 45-degree
    /// midpoint choose the next turn in the positive direction.
    pub fn snap(point: [f64; 3], radians: f64) -> Result<Self, StructureError> {
        use std::f64::consts::{FRAC_PI_2, TAU};
        if !radians.is_finite() || !point.into_iter().all(f64::is_finite) {
            return Err(StructureError::NonFinite);
        }
        let anchor = checked_cell(point.map(|v| v.floor() as i64))?;
        let yaw = Yaw::from_quarters((radians.rem_euclid(TAU) / FRAC_PI_2).round() as i32);
        Ok(Self { anchor, yaw })
    }

    /// Use the integer ray hit and outward face, avoiding epsilons at seams.
    pub fn on_face(hit: Cell, face: FaceDir, yaw: Yaw) -> Result<Self, StructureError> {
        let n = face.normal();
        let anchor = checked_cell(std::array::from_fn(|i| i64::from(hit[i]) + i64::from(n[i])))?;
        Ok(Self { anchor, yaw })
    }

    pub fn world(self, local: Cell) -> Result<Cell, StructureError> {
        let offset = self.yaw.rotate(local.map(i64::from));
        checked_cell(std::array::from_fn(|i| {
            i64::from(self.anchor[i]) + offset[i]
        }))
    }

    /// Convert a picked cell back to a local voxel for editing a rotated piece.
    pub fn local(self, world: Cell) -> Result<Cell, StructureError> {
        let offset = std::array::from_fn(|i| i64::from(world[i]) - i64::from(self.anchor[i]));
        let inverse = Yaw::from_quarters(-(self.yaw as i32));
        checked_cell(inverse.rotate(offset))
    }
}
