//! Heightfield `Landscape` terrain data with bilinear height sampling, normal estimation, and sculpting.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Regular grid heightfield terrain supporting sculpting and analytical queries.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Landscape {
    pub width: usize,
    pub depth: usize,
    pub cell_size: f32,
    pub heights: Vec<f32>,
}

impl Landscape {
    pub fn new(width: usize, depth: usize, cell_size: f32) -> Self {
        let w = width.max(2);
        let d = depth.max(2);
        Self {
            width: w,
            depth: d,
            cell_size: cell_size.max(0.05),
            heights: vec![0.0; w * d],
        }
    }

    pub fn height_at_grid(&self, x: usize, z: usize) -> f32 {
        let cx = x.min(self.width - 1);
        let cz = z.min(self.depth - 1);
        self.heights[cz * self.width + cx]
    }

    pub fn set_height(&mut self, x: usize, z: usize, value: f32) {
        if x < self.width && z < self.depth {
            self.heights[z * self.width + x] = value;
        }
    }

    /// Raises or lowers terrain smoothly around `(center_x, center_z)` in world units.
    pub fn sculpt_brush(&mut self, center_x: f32, center_z: f32, radius: f32, delta: f32) {
        let r = radius.max(0.05);
        for z in 0..self.depth {
            for x in 0..self.width {
                let wx = x as f32 * self.cell_size;
                let wz = z as f32 * self.cell_size;
                let dist = ((wx - center_x).powi(2) + (wz - center_z).powi(2)).sqrt();
                if dist < r {
                    let t = 1.0 - dist / r;
                    let falloff = t * t * (3.0 - 2.0 * t);
                    self.heights[z * self.width + x] += delta * falloff;
                }
            }
        }
    }

    /// Bilinearly samples terrain elevation at world coordinates `(x, z)`.
    pub fn sample_height(&self, x: f32, z: f32) -> f32 {
        let gx = (x / self.cell_size).clamp(0.0, (self.width - 1) as f32);
        let gz = (z / self.cell_size).clamp(0.0, (self.depth - 1) as f32);
        let x0 = gx.floor() as usize;
        let z0 = gz.floor() as usize;
        let x1 = (x0 + 1).min(self.width - 1);
        let z1 = (z0 + 1).min(self.depth - 1);
        let tx = gx - x0 as f32;
        let tz = gz - z0 as f32;

        let h00 = self.height_at_grid(x0, z0);
        let h10 = self.height_at_grid(x1, z0);
        let h01 = self.height_at_grid(x0, z1);
        let h11 = self.height_at_grid(x1, z1);
        let hx0 = h00 + (h10 - h00) * tx;
        let hx1 = h01 + (h11 - h01) * tx;
        hx0 + (hx1 - hx0) * tz
    }

    /// Estimates the normalized world-space surface normal via central differences.
    pub fn sample_normal(&self, x: f32, z: f32) -> Vec3 {
        let e = self.cell_size;
        let hl = self.sample_height(x - e, z);
        let hr = self.sample_height(x + e, z);
        let hd = self.sample_height(x, z - e);
        let hu = self.sample_height(x, z + e);
        Vec3::new(hl - hr, 2.0 * e, hd - hu).normalize()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn landscape_sculpts_and_samples_smooth_height_and_normal() {
        let mut terrain = Landscape::new(9, 9, 1.0);
        assert_eq!(terrain.sample_height(4.0, 4.0), 0.0);
        assert!((terrain.sample_normal(4.0, 4.0) - Vec3::Y).length() < 1e-4);

        terrain.sculpt_brush(4.0, 4.0, 3.0, 2.5);
        let peak = terrain.sample_height(4.0, 4.0);
        let edge = terrain.sample_height(6.0, 4.0);
        assert!(peak > edge && edge > 0.0);
        let slope_n = terrain.sample_normal(5.0, 4.0);
        assert!(slope_n.x > 0.0 && slope_n.y > 0.0);
    }
}
