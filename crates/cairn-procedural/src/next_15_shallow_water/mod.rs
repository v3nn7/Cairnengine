//! Closed, square-cell shallow water on the engine's Y-up terrain.
//! Bed edits preserve water depth. Only explicit calls to `set_water` change
//! the water inventory. See README.md for runtime and compute contracts.

mod solver;
#[path = "../next_16_water_lod/solver_bridge.rs"]
mod water_lod_bridge;

#[cfg(test)]
mod tests;

/// Optional compute implementation of one finite-volume substep.
pub const SHALLOW_WATER_WGSL: &str = include_str!("shallow_water.wgsl");

/// Momentum in films below this depth is damped completely. Keep their mass.
const FILM: f64 = 1.0e-7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaterError {
    InvalidGrid,
    OutsideGrid,
    InvalidValue,
    SolidCell,
    NoDisplacementPath,
}

impl std::fmt::Display for WaterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidGrid => "expected a non-empty rectangular grid and positive cell size",
            Self::OutsideGrid => "water coordinate outside grid",
            Self::InvalidValue => "invalid elevation, depth, velocity or time",
            Self::SolidCell => "cannot fill a solid cell",
            Self::NoDisplacementPath => "wet cell has no open neighbour for displaced water",
        })
    }
}

impl std::error::Error for WaterError {}

/// Cell average in SI units. Discharge is depth times horizontal velocity (m²/s).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cell {
    pub bed: f32,
    pub solid: bool,
    pub depth: f64,
    pub discharge: [f64; 2],
}

impl Cell {
    #[must_use]
    pub fn velocity(&self) -> [f64; 2] {
        if self.depth > FILM {
            self.discharge.map(|q| q / self.depth)
        } else {
            [0.0; 2]
        }
    }

    /// Dry terrain and walls have no water surface.
    #[must_use]
    pub fn surface_y(&self) -> Option<f64> {
        (!self.solid && self.depth > FILM).then_some(f64::from(self.bed) + self.depth)
    }

    /// Storage buffer layout shared with the compute entry point.
    #[must_use]
    pub fn gpu_state(&self) -> [f32; 4] {
        let [qx, qz] = self.discharge;
        [
            if self.solid { -1.0 } else { self.depth as f32 },
            qx as f32,
            qz as f32,
            self.bed,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
#[must_use = "carry remaining_seconds into the next physics tick"]
pub struct Advance {
    pub substeps: u32,
    pub remaining_seconds: f64,
}

#[derive(Debug, Clone)]
pub struct ShallowWater {
    width: usize,
    rows: usize,
    size: f64,
    cells: Vec<Cell>,
    next: Vec<Cell>,
}

impl ShallowWater {
    /// Start dry. `bed` is a row-major slice such as `Landscape::heights`.
    pub fn new(width: usize, rows: usize, cell_size: f32, bed: &[f32]) -> Result<Self, WaterError> {
        if bed.is_empty()
            || width.checked_mul(rows) != Some(bed.len())
            || bed.len() > u32::MAX as usize
            || !cell_size.is_finite()
            || cell_size <= 0.0
        {
            return Err(WaterError::InvalidGrid);
        }
        if !bed.iter().all(|v| v.is_finite()) {
            return Err(WaterError::InvalidValue);
        }
        let cells: Vec<_> = bed
            .iter()
            .map(|&bed| Cell {
                bed,
                ..Cell::default()
            })
            .collect();
        Ok(Self {
            width,
            rows,
            size: f64::from(cell_size),
            next: cells.clone(),
            cells,
        })
    }

    fn index(&self, x: usize, z: usize) -> Result<usize, WaterError> {
        if x < self.width && z < self.rows {
            Ok(z * self.width + x)
        } else {
            Err(WaterError::OutsideGrid)
        }
    }

    #[must_use]
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    #[must_use]
    pub fn cell(&self, x: usize, z: usize) -> Option<&Cell> {
        self.index(x, z).ok().map(|i| &self.cells[i])
    }

    /// Explicit initial state or source/sink. Replaces the column in metres and m/s.
    pub fn set_water(
        &mut self,
        x: usize,
        z: usize,
        depth: f32,
        velocity: [f32; 2],
    ) -> Result<(), WaterError> {
        let i = self.index(x, z)?;
        let c = &mut self.cells[i];
        if c.solid {
            return Err(WaterError::SolidCell);
        }
        if !depth.is_finite() || depth < 0.0 || !velocity.iter().all(|v| v.is_finite()) {
            return Err(WaterError::InvalidValue);
        }
        c.depth = f64::from(depth);
        c.discharge = if c.depth > FILM {
            velocity.map(|u| f64::from(u) * c.depth)
        } else {
            [0.0; 2]
        };
        Ok(())
    }

    /// Apply a terrain edit without refilling the column to its previous surface.
    pub fn set_bed(&mut self, x: usize, z: usize, elevation: f32) -> Result<(), WaterError> {
        let i = self.index(x, z)?;
        if !elevation.is_finite() {
            return Err(WaterError::InvalidValue);
        }
        self.cells[i].bed = elevation;
        Ok(())
    }

    /// Full-height reflecting wall. Inserting one displaces water equally into
    /// open face neighbours at rest. A trapped wet column is left unchanged.
    pub fn set_solid(&mut self, x: usize, z: usize, solid: bool) -> Result<(), WaterError> {
        let i = self.index(x, z)?;
        let h = self.cells[i].depth;
        if solid && h > 0.0 {
            let mut open = [0; 4];
            let mut count = 0;
            for (nx, nz) in [
                (x.wrapping_sub(1), z),
                (x + 1, z),
                (x, z.wrapping_sub(1)),
                (x, z + 1),
            ] {
                if let Ok(j) = self.index(nx, nz)
                    && !self.cells[j].solid
                {
                    open[count] = j;
                    count += 1;
                }
            }
            if count == 0 {
                return Err(WaterError::NoDisplacementPath);
            }
            for &j in &open[..count] {
                self.cells[j].depth += h / count as f64;
            }
            self.cells[i].depth = 0.0;
            self.cells[i].discharge = [0.0; 2];
        }
        self.cells[i].solid = solid;
        Ok(())
    }

    #[must_use]
    pub fn volume_m3(&self) -> f64 {
        self.cells.iter().map(|c| c.depth).sum::<f64>() * self.size * self.size
    }
}
