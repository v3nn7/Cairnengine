//! 3D spatial hash broadphase cell grid for fast AABB candidate queries.

use glam::Vec3;
use std::collections::HashMap;

/// Integer 3D cell coordinate used as the key for [`SpatialHash`].
type CellCoord = (i32, i32, i32);

/// Uniform-grid 3D spatial hash for broadphase AABB queries.
///
/// Objects spanning multiple cells are registered in every cell their AABB
/// overlaps. Query results are sorted and deduplicated so each candidate ID
/// appears at most once in deterministic order.
#[derive(Debug, Clone)]
pub struct SpatialHash {
    cell_size: f32,
    inv_cell_size: f32,
    cells: HashMap<CellCoord, Vec<u64>>,
    count: usize,
}

impl Default for SpatialHash {
    fn default() -> Self {
        Self::new(4.0)
    }
}

impl SpatialHash {
    /// Creates a new empty `SpatialHash` with the given world-space `cell_size`.
    ///
    /// # Panics
    ///
    /// Panics if `cell_size` is not finite or not strictly positive.
    pub fn new(cell_size: f32) -> Self {
        assert!(
            cell_size.is_finite() && cell_size > 0.0,
            "SpatialHash cell_size must be finite and > 0.0, got {cell_size}"
        );
        Self {
            cell_size,
            inv_cell_size: 1.0 / cell_size,
            cells: HashMap::new(),
            count: 0,
        }
    }

    /// Returns the world-space edge length of each cubic grid cell.
    pub fn cell_size(&self) -> f32 {
        self.cell_size
    }

    /// Returns the number of inserted AABB entries since creation or last [`clear`](Self::clear).
    pub fn len(&self) -> usize {
        self.count
    }

    /// Returns `true` if no entries have been inserted.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Returns the number of currently occupied grid cells.
    pub fn cell_count(&self) -> usize {
        self.cells.len()
    }

    /// Removes all inserted entries and occupied cells.
    pub fn clear(&mut self) {
        self.cells.clear();
        self.count = 0;
    }

    /// Inserts an entity `id` with axis-aligned bounds `[min, max]`.
    ///
    /// Inverted bounds are normalized component-wise. Non-finite bounds are ignored.
    pub fn insert_aabb(&mut self, id: u64, min: Vec3, max: Vec3) {
        let Some((c_min, c_max)) = self.cell_bounds(min, max) else {
            return;
        };
        for z in c_min.2..=c_max.2 {
            for y in c_min.1..=c_max.1 {
                for x in c_min.0..=c_max.0 {
                    self.cells.entry((x, y, z)).or_default().push(id);
                }
            }
        }
        self.count += 1;
    }

    /// Returns all unique, sorted candidate IDs whose cells overlap `[min, max]`.
    ///
    /// Inverted bounds are normalized component-wise. Non-finite bounds return an empty `Vec`.
    pub fn query_aabb(&self, min: Vec3, max: Vec3) -> Vec<u64> {
        let mut out = Vec::new();
        self.query_aabb_into(min, max, &mut out);
        out
    }

    /// Populates `out` with all unique, sorted candidate IDs whose cells overlap `[min, max]`.
    ///
    /// Existing elements in `out` are cleared before appending results.
    pub fn query_aabb_into(&self, min: Vec3, max: Vec3, out: &mut Vec<u64>) {
        out.clear();
        let Some((c_min, c_max)) = self.cell_bounds(min, max) else {
            return;
        };
        for z in c_min.2..=c_max.2 {
            for y in c_min.1..=c_max.1 {
                for x in c_min.0..=c_max.0 {
                    if let Some(bucket) = self.cells.get(&(x, y, z)) {
                        out.extend_from_slice(bucket);
                    }
                }
            }
        }
        out.sort_unstable();
        out.dedup();
    }

    #[inline]
    fn cell_bounds(&self, min: Vec3, max: Vec3) -> Option<(CellCoord, CellCoord)> {
        if !min.is_finite() || !max.is_finite() {
            return None;
        }
        let lo = min.min(max);
        let hi = min.max(max);
        Some((self.world_to_cell(lo), self.world_to_cell(hi)))
    }

    #[inline]
    fn world_to_cell(&self, p: Vec3) -> CellCoord {
        (
            (p.x * self.inv_cell_size).floor() as i32,
            (p.y * self.inv_cell_size).floor() as i32,
            (p.z * self.inv_cell_size).floor() as i32,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_and_clear_track_len() {
        let mut grid = SpatialHash::new(2.0);
        assert_eq!(grid.cell_size(), 2.0);
        assert!(grid.is_empty());
        assert_eq!(grid.len(), 0);
        assert_eq!(grid.cell_count(), 0);

        grid.insert_aabb(1, Vec3::ZERO, Vec3::ONE);
        grid.insert_aabb(2, Vec3::new(10.0, 0.0, 0.0), Vec3::new(11.0, 1.0, 1.0));
        assert_eq!(grid.len(), 2);
        assert!(!grid.is_empty());
        assert_eq!(grid.cell_count(), 2);

        grid.clear();
        assert_eq!(grid.len(), 0);
        assert!(grid.is_empty());
        assert_eq!(grid.cell_count(), 0);
        assert!(
            grid.query_aabb(Vec3::splat(-20.0), Vec3::splat(20.0))
                .is_empty()
        );
    }

    #[test]
    #[should_panic]
    fn new_rejects_non_positive_cell_size() {
        let _ = SpatialHash::new(0.0);
    }

    #[test]
    #[should_panic]
    fn new_rejects_nan_cell_size() {
        let _ = SpatialHash::new(f32::NAN);
    }

    #[test]
    fn insert_and_query_deduplicates_multi_cell_object() {
        let mut grid = SpatialHash::new(2.0);
        // Spans cells x in [0, 2], y in [0, 1], z in [0, 1] -> 12 cells.
        grid.insert_aabb(42, Vec3::new(0.5, 0.5, 0.5), Vec3::new(4.5, 2.5, 2.5));
        assert_eq!(grid.len(), 1);
        assert_eq!(grid.cell_count(), 12);

        let hits = grid.query_aabb(Vec3::ZERO, Vec3::splat(5.0));
        assert_eq!(hits, vec![42]);
    }

    #[test]
    fn query_returns_sorted_unique_candidates_and_excludes_distant() {
        let mut grid = SpatialHash::new(4.0);
        grid.insert_aabb(30, Vec3::new(-1.0, -1.0, -1.0), Vec3::new(1.0, 1.0, 1.0));
        grid.insert_aabb(10, Vec3::new(0.0, 0.0, 0.0), Vec3::new(5.0, 0.5, 0.5));
        grid.insert_aabb(20, Vec3::new(-5.0, -0.5, -0.5), Vec3::new(-2.0, 0.5, 0.5));
        grid.insert_aabb(
            99,
            Vec3::new(100.0, 100.0, 100.0),
            Vec3::new(101.0, 101.0, 101.0),
        );

        let hits = grid.query_aabb(Vec3::new(-3.0, -0.5, -0.5), Vec3::new(3.0, 0.5, 0.5));
        assert_eq!(hits, vec![10, 20, 30]);

        let far = grid.query_aabb(Vec3::splat(99.5), Vec3::splat(100.5));
        assert_eq!(far, vec![99]);
    }

    #[test]
    fn negative_coordinates_and_inverted_bounds_work() {
        let mut grid = SpatialHash::new(2.0);
        // Pass max before min in negative space.
        grid.insert_aabb(7, Vec3::new(-1.5, -1.5, -1.5), Vec3::new(-3.5, -3.5, -3.5));
        assert_eq!(grid.len(), 1);

        let hits = grid.query_aabb(Vec3::new(-1.0, -1.0, -1.0), Vec3::new(-4.0, -4.0, -4.0));
        assert_eq!(hits, vec![7]);
    }

    #[test]
    fn non_finite_bounds_are_ignored() {
        let mut grid = SpatialHash::new(2.0);
        grid.insert_aabb(1, Vec3::new(f32::NAN, 0.0, 0.0), Vec3::ONE);
        grid.insert_aabb(2, Vec3::NEG_INFINITY, Vec3::ZERO);
        assert_eq!(grid.len(), 0);
        assert_eq!(grid.cell_count(), 0);
        assert!(
            grid.query_aabb(Vec3::new(f32::INFINITY, 0.0, 0.0), Vec3::ONE)
                .is_empty()
        );
    }

    #[test]
    fn query_aabb_into_reuses_and_clears_buffer() {
        let mut grid = SpatialHash::new(2.0);
        grid.insert_aabb(5, Vec3::ZERO, Vec3::ONE);

        let mut buf = vec![123, 456];
        grid.query_aabb_into(Vec3::ZERO, Vec3::ONE, &mut buf);
        assert_eq!(buf, vec![5]);

        grid.query_aabb_into(Vec3::splat(50.0), Vec3::splat(51.0), &mut buf);
        assert!(buf.is_empty());
    }
}
