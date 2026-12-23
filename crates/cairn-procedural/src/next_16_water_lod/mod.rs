//! Conservative, factor-two resolution changes above the shallow water solver.
//! Each patch has exactly one active grid. Finer snapshots are reconstruction
//! data only. They must never be stepped or included in the water inventory.

use crate::next_15_shallow_water::Cell;
use std::fmt;

#[cfg(test)]
mod tests;
mod transfer;

pub const WATER_LOD_WGSL: &str = include_str!("water_lod.wgsl");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LodError {
    InvalidGrid,
    InvalidState,
    AlreadyFinest,
    UnalignedExtent,
    MixedWall,
    ChangedTerrain,
    InvalidDistance,
}

impl fmt::Display for LodError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidGrid => "expected a rectangular grid with a finite positive cell size",
            Self::InvalidState => "invalid depth, discharge, bed or range for water transfer",
            Self::AlreadyFinest => "no finer water snapshot",
            Self::UnalignedExtent => "both grid dimensions must be even to double cell size",
            Self::MixedWall => "merging would remove a subcell wall",
            Self::ChangedTerrain => "refine to level zero before changing bed or walls",
            Self::InvalidDistance => "expected finite distances with 0 < near < far",
        })
    }
}

impl std::error::Error for LodError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Hold,
    Coarsen,
    Refine,
}

/// A GPU dispatch describes the *fine* extent, even when the active grid is coarse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dispatch {
    /// Fine width, fine rows, 0 for restriction or 1 for prolongation, padding.
    pub params: [u32; 4],
    pub workgroups: [u32; 3],
}

impl Dispatch {
    pub fn new(fine_width: u32, fine_rows: u32, step: Step) -> Result<Option<Self>, LodError> {
        if step == Step::Hold {
            return Ok(None);
        }
        if fine_width == 0 || fine_rows == 0 || fine_width.checked_mul(fine_rows).is_none() {
            return Err(LodError::InvalidGrid);
        }
        if !fine_width.is_multiple_of(2) || !fine_rows.is_multiple_of(2) {
            return Err(LodError::UnalignedExtent);
        }
        Ok(Some(Self {
            params: [fine_width, fine_rows, u32::from(step == Step::Refine), 0],
            workgroups: [fine_width.div_ceil(16), fine_rows.div_ceil(16), 1],
        }))
    }
}

#[derive(Debug, Clone)]
struct Grid {
    width: usize,
    rows: usize,
    size: f32,
    cells: Vec<Cell>,
}

/// LOD 0 is the original domain. Each higher level covers the same footprint
/// with half as many cells along both X and Z.
#[derive(Debug, Clone)]
pub struct WaterLod {
    active: Grid,
    history: Vec<Grid>,
}

impl WaterLod {
    /// Pass the solver's row-major cells, including dry cells and full-height walls.
    pub fn new(
        width: usize,
        rows: usize,
        cell_size: f32,
        cells: Vec<Cell>,
    ) -> Result<Self, LodError> {
        if cells.is_empty()
            || width.checked_mul(rows) != Some(cells.len())
            || cells.len() > u32::MAX as usize
            || !cell_size.is_finite()
            || cell_size <= 0.0
        {
            return Err(LodError::InvalidGrid);
        }
        transfer::validate(&cells)?;
        Ok(Self {
            active: Grid {
                width,
                rows,
                size: cell_size,
                cells,
            },
            history: Vec::new(),
        })
    }

    #[must_use]
    pub fn level(&self) -> usize {
        self.history.len()
    }

    #[must_use]
    pub fn dimensions(&self) -> (usize, usize, f32) {
        (self.active.width, self.active.rows, self.active.size)
    }

    #[must_use]
    pub fn cells(&self) -> &[Cell] {
        &self.active.cells
    }

    /// Commit the active solver's completed substep before a transition.
    /// Terrain changes are allowed at LOD 0, where no stale fine grid exists.
    pub fn sync(&mut self, cells: &[Cell]) -> Result<(), LodError> {
        if cells.len() != self.active.cells.len() {
            return Err(LodError::InvalidGrid);
        }
        transfer::validate(cells)?;
        if !self.history.is_empty()
            && self
                .cells()
                .iter()
                .zip(cells)
                .any(|(old, new)| old.bed != new.bed || old.solid != new.solid)
        {
            return Err(LodError::ChangedTerrain);
        }
        self.active.cells.copy_from_slice(cells);
        Ok(())
    }

    /// Sum in f64 with compensation so even small residual films are counted.
    #[must_use]
    pub fn volume_m3(&self) -> f64 {
        let (mut sum, mut correction) = (0.0, 0.0);
        for c in self.cells() {
            let y = c.depth - correction;
            let t = sum + y;
            correction = (t - sum) - y;
            sum = t;
        }
        sum * f64::from(self.active.size).powi(2)
    }

    /// Request at most one change. For the 0/1 boundary, refine below near_m
    /// and coarsen above far_m. Both thresholds double at each next boundary.
    #[must_use = "apply the returned step at a completed solver tick"]
    pub fn suggest(
        &self,
        distance_m: f32,
        near_m: f32,
        far_m: f32,
        max_level: usize,
    ) -> Result<Step, LodError> {
        if !distance_m.is_finite()
            || distance_m < 0.0
            || !near_m.is_finite()
            || !far_m.is_finite()
            || near_m <= 0.0
            || far_m <= near_m
        {
            return Err(LodError::InvalidDistance);
        }
        let level = self.level();
        let scale = (1_u32 << level) as f32;
        if level > max_level || (level > 0 && distance_m < near_m * (scale * 0.5)) {
            return Ok(Step::Refine);
        }
        if level < max_level
            && distance_m > far_m * scale
            && self.active.width.is_multiple_of(2)
            && self.active.rows.is_multiple_of(2)
        {
            return Ok(Step::Coarsen);
        }
        Ok(Step::Hold)
    }

    /// Commit a complete grid or leave the old grid and every snapshot intact.
    pub fn transition(&mut self, step: Step) -> Result<(), LodError> {
        match step {
            Step::Hold => Ok(()),
            Step::Coarsen => {
                let coarse = transfer::restrict(&self.active)?;
                self.history
                    .push(std::mem::replace(&mut self.active, coarse));
                Ok(())
            }
            Step::Refine => {
                let fine = self.history.last().ok_or(LodError::AlreadyFinest)?;
                let restored = transfer::prolong(&self.active, fine)?;
                self.active = restored;
                self.history.pop();
                Ok(())
            }
        }
    }
}
