//! 3D signed distance field (SDF) volume for global illumination ray marching.

use glam::Vec3;

const DIR_EPSILON_SQ: f32 = 1.0e-12;
const DEFAULT_MIN_VOXEL_SIZE: f32 = 1.0e-4;
const DEFAULT_SURFACE_EPSILON: f32 = 1.0e-3;
const DEFAULT_MAX_STEPS: u32 = 128;

fn sanitize_vec3(v: Vec3) -> Vec3 {
    Vec3::new(
        if v.x.is_finite() { v.x } else { 0.0 },
        if v.y.is_finite() { v.y } else { 0.0 },
        if v.z.is_finite() { v.z } else { 0.0 },
    )
}

fn sanitize_voxel_size(voxel_size: f32) -> f32 {
    if voxel_size.is_finite() {
        voxel_size.max(DEFAULT_MIN_VOXEL_SIZE)
    } else {
        1.0
    }
}

fn normalize_dir(dir: Vec3) -> Option<Vec3> {
    if !dir.is_finite() {
        return None;
    }
    let len_sq = dir.length_squared();
    if len_sq <= DIR_EPSILON_SQ || !len_sq.is_finite() {
        return None;
    }
    Some(dir / len_sq.sqrt())
}

/// Ray-AABB slab intersection returning `(t_enter, t_exit)` when intersecting.
fn ray_aabb_intersect(origin: Vec3, dir: Vec3, box_min: Vec3, box_max: Vec3) -> Option<(f32, f32)> {
    let mut t_min = f32::NEG_INFINITY;
    let mut t_max = f32::INFINITY;

    let origins = [origin.x, origin.y, origin.z];
    let dirs = [dir.x, dir.y, dir.z];
    let mins = [box_min.x, box_min.y, box_min.z];
    let maxs = [box_max.x, box_max.y, box_max.z];

    for axis in 0..3 {
        if dirs[axis].abs() <= 1.0e-8 {
            if origins[axis] < mins[axis] || origins[axis] > maxs[axis] {
                return None;
            }
        } else {
            let inv_d = 1.0 / dirs[axis];
            let mut t0 = (mins[axis] - origins[axis]) * inv_d;
            let mut t1 = (maxs[axis] - origins[axis]) * inv_d;
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            t_min = t_min.max(t0);
            t_max = t_max.min(t1);
            if t_max < t_min {
                return None;
            }
        }
    }

    Some((t_min, t_max))
}

/// A dense 3D signed distance field grid covering `[origin, origin + dims * voxel_size]`.
///
/// Negative values represent points inside geometry, zero represents the surface,
/// and positive values represent empty space in world-space units.
#[derive(Debug, Clone)]
pub struct SdfGiVolume {
    origin: Vec3,
    voxel_size: f32,
    dims: [u32; 3],
    distances: Vec<f32>,
}

impl SdfGiVolume {
    /// Creates a new volume initialized to its bounding-box diagonal distance
    /// (representing empty space with finite values safe for trilinear filtering).
    ///
    /// Each grid dimension is clamped to at least `1` and `voxel_size` to `>= 1e-4`.
    pub fn new(origin: Vec3, voxel_size: f32, dims: [u32; 3]) -> Self {
        let origin = sanitize_vec3(origin);
        let voxel_size = sanitize_voxel_size(voxel_size);
        let dims = [dims[0].max(1), dims[1].max(1), dims[2].max(1)];
        let count = (dims[0] as usize) * (dims[1] as usize) * (dims[2] as usize);
        let extent = Vec3::new(dims[0] as f32, dims[1] as f32, dims[2] as f32) * voxel_size;
        let fill = extent.length();
        Self {
            origin,
            voxel_size,
            dims,
            distances: vec![fill; count],
        }
    }

    /// Creates a new volume and populates every voxel center using `sdf`.
    pub fn from_fn<F>(origin: Vec3, voxel_size: f32, dims: [u32; 3], sdf: F) -> Self
    where
        F: Fn(Vec3) -> f32,
    {
        let mut volume = Self::new(origin, voxel_size, dims);
        volume.bake_from_fn(sdf);
        volume
    }

    /// Creates a volume from an existing flat buffer in `x + y * dim_x + z * dim_x * dim_y` order.
    ///
    /// Returns `None` if `distances.len()` does not match `dims[0] * dims[1] * dims[2]`.
    pub fn from_distances(
        origin: Vec3,
        voxel_size: f32,
        dims: [u32; 3],
        distances: Vec<f32>,
    ) -> Option<Self> {
        let dims = [dims[0].max(1), dims[1].max(1), dims[2].max(1)];
        let expected = (dims[0] as usize)
            .checked_mul(dims[1] as usize)?
            .checked_mul(dims[2] as usize)?;
        if distances.len() != expected {
            return None;
        }
        Some(Self {
            origin: sanitize_vec3(origin),
            voxel_size: sanitize_voxel_size(voxel_size),
            dims,
            distances,
        })
    }

    /// World-space minimum corner of the volume.
    pub fn origin(&self) -> Vec3 {
        self.origin
    }

    /// Edge length of a single cubic voxel in world-space units.
    pub fn voxel_size(&self) -> f32 {
        self.voxel_size
    }

    /// Grid dimensions `[dim_x, dim_y, dim_z]`.
    pub fn dims(&self) -> [u32; 3] {
        self.dims
    }

    /// World-space extent of the volume.
    pub fn extent(&self) -> Vec3 {
        Vec3::new(
            self.dims[0] as f32,
            self.dims[1] as f32,
            self.dims[2] as f32,
        ) * self.voxel_size
    }

    /// World-space minimum corner (alias for [`Self::origin`]).
    pub fn bounds_min(&self) -> Vec3 {
        self.origin
    }

    /// World-space maximum corner of the volume.
    pub fn bounds_max(&self) -> Vec3 {
        self.origin + self.extent()
    }

    /// Total number of voxels in the grid.
    pub fn voxel_count(&self) -> usize {
        self.distances.len()
    }

    /// Immutable view of the raw signed-distance buffer.
    pub fn distances(&self) -> &[f32] {
        &self.distances
    }

    /// Mutable view of the raw signed-distance buffer.
    pub fn distances_mut(&mut self) -> &mut [f32] {
        &mut self.distances
    }

    /// Linear index for voxel `(x, y, z)`, or `None` if out of bounds.
    pub fn voxel_index(&self, x: u32, y: u32, z: u32) -> Option<usize> {
        if x >= self.dims[0] || y >= self.dims[1] || z >= self.dims[2] {
            return None;
        }
        let plane = (self.dims[0] as usize) * (self.dims[1] as usize);
        Some((z as usize) * plane + (y as usize) * (self.dims[0] as usize) + (x as usize))
    }

    /// World-space center of voxel `(x, y, z)`.
    pub fn voxel_center(&self, x: u32, y: u32, z: u32) -> Vec3 {
        self.origin + Vec3::new(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5) * self.voxel_size
    }

    /// Returns the stored signed distance at voxel `(x, y, z)`.
    pub fn get(&self, x: u32, y: u32, z: u32) -> Option<f32> {
        self.voxel_index(x, y, z).map(|idx| self.distances[idx])
    }

    /// Sets the signed distance at voxel `(x, y, z)`. Returns `false` if out of bounds.
    pub fn set(&mut self, x: u32, y: u32, z: u32, distance: f32) -> bool {
        if let Some(idx) = self.voxel_index(x, y, z) {
            self.distances[idx] = if distance.is_finite() {
                distance
            } else {
                self.extent().length()
            };
            true
        } else {
            false
        }
    }

    /// Fills every voxel in the grid with `value`.
    pub fn clear(&mut self, value: f32) {
        self.distances.fill(value);
    }

    /// Evaluates `sdf` at every voxel center and stores the resulting distance.
    pub fn bake_from_fn<F>(&mut self, sdf: F)
    where
        F: Fn(Vec3) -> f32,
    {
        let fallback = self.extent().length();
        let [dx, dy, dz] = self.dims;
        for z in 0..dz {
            for y in 0..dy {
                let row_offset =
                    (z as usize) * (dx as usize) * (dy as usize) + (y as usize) * (dx as usize);
                for x in 0..dx {
                    let center = self.voxel_center(x, y, z);
                    let d = sdf(center);
                    self.distances[row_offset + x as usize] =
                        if d.is_finite() { d } else { fallback };
                }
            }
        }
    }

    /// Samples the signed distance field at `world_pos` using trilinear interpolation.
    ///
    /// Coordinates outside the voxel-center bounds are clamped to the nearest edge voxel
    /// (matching GPU 3D texture `ClampToEdge` filtering).
    pub fn sample(&self, world_pos: Vec3) -> f32 {
        let local = (world_pos - self.origin) / self.voxel_size - Vec3::splat(0.5);
        let max_coord = Vec3::new(
            (self.dims[0] - 1) as f32,
            (self.dims[1] - 1) as f32,
            (self.dims[2] - 1) as f32,
        );
        let clamped = local.clamp(Vec3::ZERO, max_coord);

        let x0 = clamped.x.floor() as u32;
        let y0 = clamped.y.floor() as u32;
        let z0 = clamped.z.floor() as u32;
        let x1 = (x0 + 1).min(self.dims[0] - 1);
        let y1 = (y0 + 1).min(self.dims[1] - 1);
        let z1 = (z0 + 1).min(self.dims[2] - 1);

        let tx = clamped.x - x0 as f32;
        let ty = clamped.y - y0 as f32;
        let tz = clamped.z - z0 as f32;

        let stride_y = self.dims[0] as usize;
        let stride_z = stride_y * (self.dims[1] as usize);

        let at = |x: u32, y: u32, z: u32| -> f32 {
            self.distances[(z as usize) * stride_z + (y as usize) * stride_y + (x as usize)]
        };

        let c000 = at(x0, y0, z0);
        let c100 = at(x1, y0, z0);
        let c010 = at(x0, y1, z0);
        let c110 = at(x1, y1, z0);
        let c001 = at(x0, y0, z1);
        let c101 = at(x1, y0, z1);
        let c011 = at(x0, y1, z1);
        let c111 = at(x1, y1, z1);

        let c00 = c000 + (c100 - c000) * tx;
        let c10 = c010 + (c110 - c010) * tx;
        let c01 = c001 + (c101 - c001) * tx;
        let c11 = c011 + (c111 - c011) * tx;

        let c0 = c00 + (c10 - c00) * ty;
        let c1 = c01 + (c11 - c01) * ty;

        c0 + (c1 - c0) * tz
    }

    /// Estimates the outward surface normal at `world_pos` using central differences.
    ///
    /// Returns `Vec3::Y` when the local gradient is degenerate.
    pub fn sample_normal(&self, world_pos: Vec3) -> Vec3 {
        let eps = self.voxel_size * 0.5;
        let gx = self.sample(world_pos + Vec3::X * eps) - self.sample(world_pos - Vec3::X * eps);
        let gy = self.sample(world_pos + Vec3::Y * eps) - self.sample(world_pos - Vec3::Y * eps);
        let gz = self.sample(world_pos + Vec3::Z * eps) - self.sample(world_pos - Vec3::Z * eps);
        normalize_dir(Vec3::new(gx, gy, gz)).unwrap_or(Vec3::Y)
    }

    /// Sphere-traces a ray through the volume and returns the hit distance along `direction`.
    ///
    /// `direction` does not need to be pre-normalized. Returns `None` if the ray misses the
    /// volume, hits no surface within `max_distance` and `max_steps`, or has invalid inputs.
    pub fn sphere_trace_ray(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: f32,
        max_steps: u32,
        surface_epsilon: f32,
    ) -> Option<f32> {
        if !origin.is_finite() || !max_distance.is_finite() || max_distance <= 0.0 || max_steps == 0
        {
            return None;
        }
        let dir = normalize_dir(direction)?;
        let eps = if surface_epsilon.is_finite() {
            surface_epsilon.max(1.0e-5)
        } else {
            DEFAULT_SURFACE_EPSILON
        };

        let (t_enter, t_exit) =
            ray_aabb_intersect(origin, dir, self.bounds_min(), self.bounds_max())?;
        if t_exit < 0.0 || t_enter > max_distance {
            return None;
        }

        let mut t = t_enter.max(0.0);
        let t_end = t_exit.min(max_distance);

        for _ in 0..max_steps {
            let p = origin + dir * t;
            let dist = self.sample(p);
            if !dist.is_finite() {
                return None;
            }
            if dist <= eps {
                return Some(t);
            }
            t += dist;
            if t > t_end {
                return None;
            }
        }

        None
    }

    /// Convenience wrapper around [`Self::sphere_trace_ray`] using default step count
    /// (`128`) and surface epsilon (`1e-3`).
    pub fn sphere_trace_ray_default(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: f32,
    ) -> Option<f32> {
        self.sphere_trace_ray(
            origin,
            direction,
            max_distance,
            DEFAULT_MAX_STEPS,
            DEFAULT_SURFACE_EPSILON,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_initializes_dimensions_and_bounds() {
        let vol = SdfGiVolume::new(Vec3::new(-2.0, 0.0, -4.0), 0.5, [8, 4, 16]);
        assert_eq!(vol.dims(), [8, 4, 16]);
        assert_eq!(vol.voxel_count(), 8 * 4 * 16);
        assert_eq!(vol.bounds_min(), Vec3::new(-2.0, 0.0, -4.0));
        assert_eq!(vol.bounds_max(), Vec3::new(2.0, 2.0, 4.0));
        assert_eq!(vol.extent(), Vec3::new(4.0, 2.0, 8.0));
        assert!(vol.distances().iter().all(|d| d.is_finite() && *d > 0.0));
    }

    #[test]
    fn from_distances_validates_length() {
        let ok = SdfGiVolume::from_distances(Vec3::ZERO, 1.0, [2, 2, 2], vec![1.0; 8]);
        assert!(ok.is_some());
        let bad = SdfGiVolume::from_distances(Vec3::ZERO, 1.0, [2, 2, 2], vec![1.0; 7]);
        assert!(bad.is_none());
    }

    #[test]
    fn set_get_and_voxel_center() {
        let mut vol = SdfGiVolume::new(Vec3::new(1.0, 2.0, 3.0), 2.0, [4, 4, 4]);
        assert_eq!(vol.voxel_center(0, 0, 0), Vec3::new(2.0, 3.0, 4.0));
        assert!(vol.set(1, 2, 3, -0.75));
        assert_eq!(vol.get(1, 2, 3), Some(-0.75));
        assert!(!vol.set(4, 0, 0, 1.0));
        assert_eq!(vol.get(4, 0, 0), None);
    }

    #[test]
    fn trilinear_sample_matches_exact_linear_field() {
        // An exact linear SDF f(p) = 2x - 3y + 0.5z + 1 should interpolate with zero error.
        let linear = |p: Vec3| 2.0 * p.x - 3.0 * p.y + 0.5 * p.z + 1.0;
        let vol = SdfGiVolume::from_fn(Vec3::new(-4.0, -4.0, -4.0), 1.0, [8, 8, 8], linear);

        let points = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(-1.25, 2.3, 0.75),
            Vec3::new(1.1, -0.4, -2.2),
            Vec3::new(-3.5, 3.5, -3.5),
        ];
        for p in points {
            let sampled = vol.sample(p);
            let expected = linear(p);
            assert!(
                (sampled - expected).abs() < 1.0e-4,
                "at {p}: sampled {sampled} != expected {expected}"
            );
        }
    }

    #[test]
    fn sample_clamps_outside_voxel_centers() {
        let vol = SdfGiVolume::from_fn(Vec3::ZERO, 1.0, [2, 2, 2], |p| p.x);
        // Voxel centers along x are 0.5 and 1.5.
        assert!((vol.sample(Vec3::new(-10.0, 1.0, 1.0)) - 0.5).abs() < 1.0e-5);
        assert!((vol.sample(Vec3::new(10.0, 1.0, 1.0)) - 1.5).abs() < 1.0e-5);
    }

    #[test]
    fn sample_normal_points_outward_for_sphere() {
        let center = Vec3::ZERO;
        let radius = 2.0;
        let vol = SdfGiVolume::from_fn(Vec3::splat(-4.0), 0.25, [32, 32, 32], |p| {
            p.distance(center) - radius
        });

        let n = vol.sample_normal(Vec3::new(radius, 0.0, 0.0));
        assert!(n.distance(Vec3::X) < 0.05, "expected +X normal, got {n}");
    }

    #[test]
    fn sphere_trace_hits_centered_sphere_from_inside_and_outside_volume() {
        let radius = 1.5;
        let vol = SdfGiVolume::from_fn(Vec3::splat(-4.0), 0.25, [32, 32, 32], |p| {
            p.length() - radius
        });

        // Starting inside the volume bounds at (-3.5, 0, 0), heading +X.
        let hit_in = vol
            .sphere_trace_ray(Vec3::new(-3.5, 0.0, 0.0), Vec3::X, 20.0, 128, 1.0e-3)
            .expect("expected hit from inside volume");
        assert!(
            (hit_in - 2.0).abs() < 0.05,
            "expected hit near 2.0, got {hit_in}"
        );

        // Starting outside the volume bounds at (0, 6.0, 0), heading -Y.
        let hit_out = vol
            .sphere_trace_ray_default(Vec3::new(0.0, 6.0, 0.0), -Vec3::Y, 20.0)
            .expect("expected hit from outside volume");
        assert!(
            (hit_out - 4.5).abs() < 0.05,
            "expected hit near 4.5, got {hit_out}"
        );
    }

    #[test]
    fn sphere_trace_misses_empty_space_and_respects_max_distance() {
        let radius = 1.0;
        let vol = SdfGiVolume::from_fn(Vec3::splat(-4.0), 0.25, [32, 32, 32], |p| {
            p.length() - radius
        });

        // Ray passes above the sphere.
        assert_eq!(
            vol.sphere_trace_ray_default(Vec3::new(-5.0, 3.0, 0.0), Vec3::X, 20.0),
            None
        );

        // Ray points at the sphere but max_distance stops short.
        assert_eq!(
            vol.sphere_trace_ray_default(Vec3::new(-5.0, 0.0, 0.0), Vec3::X, 2.0),
            None
        );

        // Ray misses volume AABB entirely.
        assert_eq!(
            vol.sphere_trace_ray_default(Vec3::new(0.0, 10.0, 0.0), Vec3::X, 50.0),
            None
        );

        // Zero direction is rejected.
        assert_eq!(
            vol.sphere_trace_ray_default(Vec3::ZERO, Vec3::ZERO, 10.0),
            None
        );
    }
}
