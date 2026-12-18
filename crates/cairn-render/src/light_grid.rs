//! Clustered screen-space light grid for culling point/sphere lights into 3D tiles.

use glam::{Mat4, Vec3, Vec4};

/// Point light represented by a world-space bounding sphere.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SphereLight {
    pub position: Vec3,
    pub radius: f32,
    pub color: [f32; 3],
    pub intensity: f32,
}

impl SphereLight {
    pub fn new(position: Vec3, radius: f32, color: [f32; 3], intensity: f32) -> Self {
        Self {
            position,
            radius,
            color,
            intensity,
        }
    }
}

/// Summary statistics for a populated [`LightGrid`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LightGridStats {
    pub total_assignments: usize,
    pub non_empty_clusters: usize,
    pub max_lights_in_cluster: usize,
}

/// Clustered light grid mapping sphere lights to `(tile_x, tile_y, slice_z)` index lists.
#[derive(Debug, Clone)]
pub struct LightGrid {
    tiles_x: u32,
    tiles_y: u32,
    slices_z: u32,
    near: f32,
    far: f32,
    max_lights_per_cluster: usize,
    tile_lights: Vec<Vec<u32>>,
}

impl LightGrid {
    /// Creates an empty clustered light grid.
    ///
    /// Dimensions are clamped to at least `1`, `near` is clamped to `>= 1e-4`,
    /// and `far` is clamped to `> near`.
    pub fn new(tiles_x: u32, tiles_y: u32, slices_z: u32, near: f32, far: f32) -> Self {
        let tiles_x = tiles_x.max(1);
        let tiles_y = tiles_y.max(1);
        let slices_z = slices_z.max(1);
        let near = if near.is_finite() {
            near.max(1e-4)
        } else {
            0.1
        };
        let far = if far.is_finite() {
            far.max(near + 1e-3)
        } else {
            near + 100.0
        };
        let count = (tiles_x as usize) * (tiles_y as usize) * (slices_z as usize);
        Self {
            tiles_x,
            tiles_y,
            slices_z,
            near,
            far,
            max_lights_per_cluster: 64,
            tile_lights: vec![Vec::new(); count],
        }
    }

    /// Sets the maximum number of light indices stored in any single cluster.
    pub fn with_max_lights_per_cluster(mut self, max_lights: usize) -> Self {
        self.max_lights_per_cluster = max_lights;
        self
    }

    /// Returns `(tiles_x, tiles_y, slices_z)`.
    pub fn dimensions(&self) -> (u32, u32, u32) {
        (self.tiles_x, self.tiles_y, self.slices_z)
    }

    /// Returns the total number of `(x, y, z)` clusters in the grid.
    pub fn cluster_count(&self) -> usize {
        self.tile_lights.len()
    }

    /// Returns the linear cluster index for `(x, y, z)`, or `None` if out of bounds.
    pub fn cluster_index(&self, x: u32, y: u32, z: u32) -> Option<usize> {
        if x >= self.tiles_x || y >= self.tiles_y || z >= self.slices_z {
            return None;
        }
        let plane = (self.tiles_x as usize) * (self.tiles_y as usize);
        Some((z as usize) * plane + (y as usize) * (self.tiles_x as usize) + (x as usize))
    }

    /// Clears all light index lists while preserving allocated capacity.
    pub fn clear(&mut self) {
        for list in &mut self.tile_lights {
            list.clear();
        }
    }

    /// Returns the light indices assigned to cluster `(x, y, z)`.
    pub fn lights_in_cluster(&self, x: u32, y: u32, z: u32) -> &[u32] {
        self.cluster_index(x, y, z)
            .map(|idx| self.tile_lights[idx].as_slice())
            .unwrap_or(&[])
    }

    /// Returns the sorted, deduplicated union of light indices across all Z slices
    /// for screen-space tile `(x, y)`.
    pub fn lights_in_tile(&self, x: u32, y: u32) -> Vec<u32> {
        if x >= self.tiles_x || y >= self.tiles_y {
            return Vec::new();
        }
        let mut indices = Vec::new();
        for z in 0..self.slices_z {
            indices.extend_from_slice(self.lights_in_cluster(x, y, z));
        }
        indices.sort_unstable();
        indices.dedup();
        indices
    }

    /// Maps a positive view-space depth into a logarithmic Z slice index.
    pub fn depth_to_slice(&self, view_depth: f32) -> u32 {
        if self.slices_z <= 1 || !view_depth.is_finite() || view_depth <= self.near {
            return 0;
        }
        if view_depth >= self.far {
            return self.slices_z - 1;
        }
        let t = (view_depth / self.near).ln() / (self.far / self.near).ln();
        ((t * self.slices_z as f32).floor() as u32).min(self.slices_z - 1)
    }

    /// Returns the `(z_near, z_far)` view-space depth bounds of a Z slice.
    pub fn slice_depth_range(&self, slice: u32) -> (f32, f32) {
        let clamped = slice.min(self.slices_z - 1);
        let ratio = self.far / self.near;
        let t0 = clamped as f32 / self.slices_z as f32;
        let t1 = (clamped + 1) as f32 / self.slices_z as f32;
        (self.near * ratio.powf(t0), self.near * ratio.powf(t1))
    }

    /// Computes summary statistics over the currently populated clusters.
    pub fn stats(&self) -> LightGridStats {
        let mut stats = LightGridStats::default();
        for list in &self.tile_lights {
            let len = list.len();
            if len > 0 {
                stats.non_empty_clusters += 1;
                stats.total_assignments += len;
                stats.max_lights_in_cluster = stats.max_lights_in_cluster.max(len);
            }
        }
        stats
    }

    /// Clears the grid and assigns each visible [`SphereLight`] to all overlapping
    /// screen-space tiles and depth slices using `view_proj` (NDC `x,y in [-1, 1]`,
    /// `z in [0, 1]`, top-left screen tile `(0, 0)`).
    pub fn assign_sphere_lights(&mut self, view_proj: Mat4, lights: &[SphereLight]) {
        self.clear();
        if self.max_lights_per_cluster == 0 {
            return;
        }

        for (light_idx, light) in lights.iter().enumerate() {
            if !light.position.is_finite()
                || !light.radius.is_finite()
                || light.radius <= 0.0
                || !light.intensity.is_finite()
                || light.intensity <= 0.0
            {
                continue;
            }

            let Some((min_tile, max_tile)) = self.project_light_bounds(view_proj, light) else {
                continue;
            };

            let id = light_idx as u32;
            for z in min_tile[2]..=max_tile[2] {
                for y in min_tile[1]..=max_tile[1] {
                    for x in min_tile[0]..=max_tile[0] {
                        if let Some(cluster_idx) = self.cluster_index(x, y, z) {
                            let list = &mut self.tile_lights[cluster_idx];
                            if list.len() < self.max_lights_per_cluster {
                                list.push(id);
                            }
                        }
                    }
                }
            }
        }
    }

    fn project_light_bounds(
        &self,
        view_proj: Mat4,
        light: &SphereLight,
    ) -> Option<([u32; 3], [u32; 3])> {
        let r = light.radius;
        let c = light.position;
        let offsets = [
            Vec3::new(-r, -r, -r),
            Vec3::new(r, -r, -r),
            Vec3::new(-r, r, -r),
            Vec3::new(r, r, -r),
            Vec3::new(-r, -r, r),
            Vec3::new(r, -r, r),
            Vec3::new(-r, r, r),
            Vec3::new(r, r, r),
        ];

        let mut min_ndc = Vec3::splat(f32::INFINITY);
        let mut max_ndc = Vec3::splat(f32::NEG_INFINITY);
        let mut behind_count = 0usize;

        for offset in offsets {
            let corner = c + offset;
            let clip = view_proj * Vec4::from((corner, 1.0));
            if !clip.is_finite() {
                continue;
            }
            if clip.w <= 1e-4 {
                behind_count += 1;
                continue;
            }
            let ndc = clip.truncate() / clip.w;
            min_ndc = min_ndc.min(ndc);
            max_ndc = max_ndc.max(ndc);
        }

        // All bounding-box corners are behind the camera plane.
        if behind_count == offsets.len() {
            return None;
        }

        // Straddling the camera near plane: conservatively cover the full XY grid.
        if behind_count > 0 {
            min_ndc.x = -1.0;
            max_ndc.x = 1.0;
            min_ndc.y = -1.0;
            max_ndc.y = 1.0;
            min_ndc.z = 0.0;
            max_ndc.z = max_ndc.z.max(0.0).min(1.0);
        } else if !min_ndc.is_finite() || !max_ndc.is_finite() {
            return None;
        }

        // Outside clip volume.
        if max_ndc.x < -1.0
            || min_ndc.x > 1.0
            || max_ndc.y < -1.0
            || min_ndc.y > 1.0
            || max_ndc.z < 0.0
            || min_ndc.z > 1.0
        {
            return None;
        }

        let u_min = (min_ndc.x * 0.5 + 0.5).clamp(0.0, 1.0);
        let u_max = (max_ndc.x * 0.5 + 0.5).clamp(0.0, 1.0);
        // Flip Y so tile row 0 corresponds to the top of the screen (NDC +Y).
        let v_min = (1.0 - (max_ndc.y * 0.5 + 0.5)).clamp(0.0, 1.0);
        let v_max = (1.0 - (min_ndc.y * 0.5 + 0.5)).clamp(0.0, 1.0);
        let z_min = min_ndc.z.clamp(0.0, 1.0);
        let z_max = max_ndc.z.clamp(0.0, 1.0);

        let tx_min = coord_to_index(u_min, self.tiles_x);
        let tx_max = coord_to_index(u_max, self.tiles_x).max(tx_min);
        let ty_min = coord_to_index(v_min, self.tiles_y);
        let ty_max = coord_to_index(v_max, self.tiles_y).max(ty_min);
        let tz_min = coord_to_index(z_min, self.slices_z);
        let tz_max = coord_to_index(z_max, self.slices_z).max(tz_min);

        Some(([tx_min, ty_min, tz_min], [tx_max, ty_max, tz_max]))
    }
}

fn coord_to_index(t: f32, count: u32) -> u32 {
    if count <= 1 {
        return 0;
    }
    ((t.clamp(0.0, 1.0) * count as f32).floor() as u32).min(count - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_view_proj() -> Mat4 {
        let view = Mat4::look_at_rh(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, Vec3::Y);
        let proj = Mat4::perspective_rh(60.0_f32.to_radians(), 16.0 / 9.0, 0.1, 100.0);
        proj * view
    }

    #[test]
    fn grid_dimensions_and_indexing() {
        let grid = LightGrid::new(8, 6, 4, 0.1, 100.0);
        assert_eq!(grid.dimensions(), (8, 6, 4));
        assert_eq!(grid.cluster_count(), 192);
        assert_eq!(grid.cluster_index(0, 0, 0), Some(0));
        assert_eq!(grid.cluster_index(7, 5, 3), Some(191));
        assert_eq!(grid.cluster_index(8, 0, 0), None);
        assert_eq!(grid.cluster_index(0, 6, 0), None);
        assert_eq!(grid.cluster_index(0, 0, 4), None);

        let clamped = LightGrid::new(0, 0, 0, 0.0, -5.0);
        assert_eq!(clamped.dimensions(), (1, 1, 1));
        assert_eq!(clamped.cluster_count(), 1);
    }

    #[test]
    fn assigns_centered_light_and_culls_offscreen_and_behind_lights() {
        let vp = test_view_proj();
        let lights = [
            // Centered in front of camera
            SphereLight::new(Vec3::new(0.0, 0.0, 0.0), 0.5, [1.0, 0.9, 0.8], 2.0),
            // Behind the camera (camera is at z=+10 looking toward -Z)
            SphereLight::new(Vec3::new(0.0, 0.0, 30.0), 1.0, [1.0, 0.0, 0.0], 1.0),
            // Far off to the right outside the frustum
            SphereLight::new(Vec3::new(50.0, 0.0, 0.0), 0.5, [0.0, 1.0, 0.0], 1.0),
            // Zero intensity should be ignored
            SphereLight::new(Vec3::new(0.0, 0.0, 0.0), 2.0, [1.0, 1.0, 1.0], 0.0),
        ];

        let mut grid = LightGrid::new(8, 8, 4, 0.1, 100.0);
        grid.assign_sphere_lights(vp, &lights);

        // Center tiles should contain light 0 only.
        let center_tile = grid.lights_in_tile(4, 4);
        assert_eq!(center_tile, vec![0]);

        // Corner tile should be empty for a small centered light.
        assert!(grid.lights_in_tile(0, 0).is_empty());

        let stats = grid.stats();
        assert!(stats.non_empty_clusters > 0);
        assert_eq!(stats.max_lights_in_cluster, 1);
    }

    #[test]
    fn left_and_top_lights_map_to_expected_screen_tiles() {
        let vp = test_view_proj();
        let lights = [
            SphereLight::new(Vec3::new(-4.0, 2.5, 0.0), 0.25, [1.0, 0.2, 0.2], 3.0),
            SphereLight::new(Vec3::new(4.0, -2.5, 0.0), 0.25, [0.2, 0.2, 1.0], 3.0),
        ];

        let mut grid = LightGrid::new(4, 4, 2, 0.1, 100.0);
        grid.assign_sphere_lights(vp, &lights);

        // Top-left quadrant should see light 0, bottom-right should see light 1.
        let mut found_left = false;
        let mut found_right = false;
        for y in 0..2 {
            for x in 0..2 {
                if grid.lights_in_tile(x, y).contains(&0) {
                    found_left = true;
                }
                assert!(!grid.lights_in_tile(x, y).contains(&1));
            }
        }
        for y in 2..4 {
            for x in 2..4 {
                if grid.lights_in_tile(x, y).contains(&1) {
                    found_right = true;
                }
                assert!(!grid.lights_in_tile(x, y).contains(&0));
            }
        }
        assert!(found_left);
        assert!(found_right);
    }

    #[test]
    fn respects_max_lights_per_cluster_and_clears_between_frames() {
        let vp = test_view_proj();
        let lights = [
            SphereLight::new(Vec3::ZERO, 10.0, [1.0, 1.0, 1.0], 1.0),
            SphereLight::new(Vec3::ZERO, 10.0, [1.0, 0.5, 0.5], 1.0),
            SphereLight::new(Vec3::ZERO, 10.0, [0.5, 0.5, 1.0], 1.0),
        ];

        let mut grid = LightGrid::new(4, 4, 2, 0.1, 100.0).with_max_lights_per_cluster(2);
        grid.assign_sphere_lights(vp, &lights);

        let stats = grid.stats();
        assert_eq!(stats.max_lights_in_cluster, 2);

        grid.assign_sphere_lights(vp, &[]);
        assert_eq!(grid.stats(), LightGridStats::default());
    }

    #[test]
    fn logarithmic_depth_slicing_is_monotonic_and_bounded() {
        let grid = LightGrid::new(2, 2, 8, 0.1, 100.0);
        assert_eq!(grid.depth_to_slice(0.01), 0);
        assert_eq!(grid.depth_to_slice(0.1), 0);
        assert_eq!(grid.depth_to_slice(100.0), 7);
        assert_eq!(grid.depth_to_slice(500.0), 7);

        let (z0, z1) = grid.slice_depth_range(0);
        let (_, z_last) = grid.slice_depth_range(7);
        assert!((z0 - 0.1).abs() < 1e-4);
        assert!(z1 > z0);
        assert!((z_last - 100.0).abs() < 1e-2);

        let mid = grid.depth_to_slice(3.0);
        assert!(mid > 0 && mid < 7);
    }
}
