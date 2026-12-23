//! Optional child of next_15_shallow_water. Keep the solver independently
//! compilable. Only this adapter touches its two private state buffers.

use super::{Cell, ShallowWater, WaterError};

impl ShallowWater {
    /// Accept a row-major checkpoint covering the same physical rectangle.
    /// Initializing through set_water would quantize f64 depths and discharges.
    pub fn restore_grid(
        &mut self,
        (width, rows, size): (usize, usize, f32),
        cells: &[Cell],
    ) -> Result<(), WaterError> {
        let size = f64::from(size);
        if cells.is_empty()
            || cells.len() > u32::MAX as usize
            || width.checked_mul(rows) != Some(cells.len())
            || !size.is_finite()
            || size <= 0.0
            || width as f64 * size != self.width as f64 * self.size
            || rows as f64 * size != self.rows as f64 * self.size
        {
            return Err(WaterError::InvalidGrid);
        }
        if cells.iter().any(|c| {
            !c.bed.is_finite()
                || !c.depth.is_finite()
                || c.depth < 0.0
                || (c.solid && c.depth != 0.0)
                || (c.depth == 0.0 && c.discharge != [0.0; 2])
                || c.discharge.iter().any(|q| !q.is_finite())
        }) {
            return Err(WaterError::InvalidValue);
        }
        self.width = width;
        self.rows = rows;
        self.size = size;
        self.cells.clear();
        self.cells.extend_from_slice(cells);
        self.next.clone_from(&self.cells);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solver_buffers_remain_steppable_and_keep_f64_state() {
        let mut water = ShallowWater::new(8, 4, 0.25, &[0.0; 32]).unwrap();
        water.set_water(2, 1, 1.0, [0.123, -0.456]).unwrap();
        assert_eq!(water.advance(0.007, 1).unwrap().remaining_seconds, 0.0);
        let before = water.cells().to_vec();
        assert!(before.iter().any(|c| f64::from(c.depth as f32) != c.depth));
        let uniform = [Cell {
            depth: 1.0 / 32.0,
            ..Cell::default()
        }; 8];
        assert_eq!(
            water.restore_grid((2, 4, 0.5), &uniform),
            Err(WaterError::InvalidGrid)
        );
        assert_eq!(water.cells(), before);
        water.restore_grid((4, 2, 0.5), &uniform).unwrap();
        assert_eq!(water.advance(0.001, 1).unwrap().remaining_seconds, 0.0);
        assert_eq!(water.volume_m3(), 0.0625);
        water.restore_grid((8, 4, 0.25), &before).unwrap();
        assert_eq!(water.cells(), before);
        assert_eq!(water.advance(0.001, 1).unwrap().remaining_seconds, 0.0);
        assert!((water.volume_m3() - 0.0625).abs() < 1.0e-14);
    }
}
