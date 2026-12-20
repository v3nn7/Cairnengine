//! 3D sweep-and-prune (SAP) broadphase returning deduplicated overlapping AABB pairs.

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Axis-aligned bounding box in 3D world space.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Aabb {
    /// Component-wise minimum corner.
    pub min: Vec3,
    /// Component-wise maximum corner.
    pub max: Vec3,
}

impl Aabb {
    /// Creates an [`Aabb`] from two corner points, normalizing inverted bounds component-wise.
    #[inline]
    pub fn new(a: Vec3, b: Vec3) -> Self {
        if !a.is_finite() || !b.is_finite() {
            return Self { min: a, max: b };
        }
        Self {
            min: a.min(b),
            max: a.max(b),
        }
    }

    /// Creates an [`Aabb`] from a `center` and `half_extents`.
    ///
    /// Negative half-extents are mirrored with `abs()` so the resulting bounds are valid.
    #[inline]
    pub fn from_center_half_extents(center: Vec3, half_extents: Vec3) -> Self {
        let he = half_extents.abs();
        Self {
            min: center - he,
            max: center + he,
        }
    }

    /// Returns `true` if both corners contain only finite floating-point components.
    #[inline]
    pub fn is_finite(&self) -> bool {
        self.min.is_finite() && self.max.is_finite()
    }

    /// Returns the center point of the box.
    #[inline]
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// Returns the extents (`max - min`) of the box along each axis.
    #[inline]
    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }

    /// Returns `true` if this box overlaps or touches `other` on all three axes.
    #[inline]
    pub fn intersects(&self, other: &Self) -> bool {
        self.min.x <= other.max.x
            && self.max.x >= other.min.x
            && self.min.y <= other.max.y
            && self.max.y >= other.min.y
            && self.min.z <= other.max.z
            && self.max.z >= other.min.z
    }
}

/// Entry registered with the sweep-and-prune broadphase.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SapEntry {
    /// Unique identifier for the object.
    pub id: u64,
    /// World-space axis-aligned bounds of the object.
    pub aabb: Aabb,
}

impl SapEntry {
    /// Creates a new [`SapEntry`].
    #[inline]
    pub fn new(id: u64, aabb: Aabb) -> Self {
        Self { id, aabb }
    }
}

/// Adaptive 3D sweep-and-prune (SAP) broadphase detector.
///
/// Tracks objects by `u64` identifier and computes overlapping pairs by choosing
/// the axis with the largest center variance, sorting bounds along that axis,
/// and pruning non-overlapping intervals early. Returned pairs are canonicalized
/// as `(min_id, max_id)`, sorted, and deduplicated.
#[derive(Debug, Clone, Default)]
pub struct SapBroadphase {
    entries: Vec<SapEntry>,
    index_by_id: HashMap<u64, usize>,
    sweep_axis: usize,
}

impl SapBroadphase {
    /// Creates an empty [`SapBroadphase`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Removes all registered entries.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.index_by_id.clear();
        self.sweep_axis = 0;
    }

    /// Returns the number of registered entries.
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no entries are registered.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the sweep axis used during the most recent [`compute_pairs`](Self::compute_pairs)
    /// call (`0` = X, `1` = Y, `2` = Z).
    #[inline]
    pub fn sweep_axis(&self) -> usize {
        self.sweep_axis
    }

    /// Returns the currently stored bounds for `id`, if present.
    #[inline]
    pub fn get(&self, id: u64) -> Option<Aabb> {
        self.index_by_id.get(&id).map(|&idx| self.entries[idx].aabb)
    }

    /// Inserts or replaces an entry's axis-aligned bounds.
    ///
    /// Bounds are normalized component-wise. Non-finite bounds are ignored, and if
    /// `id` was already registered with valid bounds it is removed.
    pub fn insert(&mut self, id: u64, aabb: Aabb) {
        let aabb = Aabb::new(aabb.min, aabb.max);
        if !aabb.is_finite() {
            let _ = self.remove(id);
            return;
        }
        if let Some(&idx) = self.index_by_id.get(&id) {
            self.entries[idx].aabb = aabb;
        } else {
            let idx = self.entries.len();
            self.entries.push(SapEntry { id, aabb });
            self.index_by_id.insert(id, idx);
        }
    }

    /// Updates the bounds for an existing entry.
    ///
    /// Returns `false` if `id` is not registered. If `aabb` is non-finite, the
    /// existing entry is removed and `true` is returned.
    pub fn update(&mut self, id: u64, aabb: Aabb) -> bool {
        let Some(&idx) = self.index_by_id.get(&id) else {
            return false;
        };
        let aabb = Aabb::new(aabb.min, aabb.max);
        if !aabb.is_finite() {
            let _ = self.remove(id);
        } else {
            self.entries[idx].aabb = aabb;
        }
        true
    }

    /// Removes the entry with the given `id`, returning `true` if it was present.
    pub fn remove(&mut self, id: u64) -> bool {
        let Some(idx) = self.index_by_id.remove(&id) else {
            return false;
        };
        let last_idx = self.entries.len() - 1;
        self.entries.swap_remove(idx);
        if idx < last_idx {
            let moved_id = self.entries[idx].id;
            self.index_by_id.insert(moved_id, idx);
        }
        true
    }

    /// Computes all overlapping AABB pairs using adaptive 3D sweep-and-prune.
    ///
    /// Each returned pair `(a, b)` satisfies `a < b`, and the output vector is
    /// sorted and deduplicated in deterministic order.
    pub fn compute_pairs(&mut self) -> Vec<(u64, u64)> {
        let (pairs, axis) = run_sap(&self.entries);
        self.sweep_axis = axis;
        pairs
    }
}

/// Runs a stateless 3D sweep-and-prune query over `entries`.
///
/// Non-finite bounds and self-pairs are ignored. Bounds are normalized
/// component-wise. Returned pairs are canonicalized as `(min_id, max_id)`,
/// sorted, and deduplicated.
pub fn sweep_and_prune_pairs(entries: &[SapEntry]) -> Vec<(u64, u64)> {
    run_sap(entries).0
}

fn choose_sweep_axis(entries: &[SapEntry], order: &[usize]) -> usize {
    if order.len() < 2 {
        return 0;
    }

    let inv_n = 1.0 / (order.len() as f64);
    let mut sum = [0.0_f64; 3];
    for &idx in order {
        let c = entries[idx].aabb.center();
        sum[0] += f64::from(c.x);
        sum[1] += f64::from(c.y);
        sum[2] += f64::from(c.z);
    }
    let mean = [sum[0] * inv_n, sum[1] * inv_n, sum[2] * inv_n];

    let mut var = [0.0_f64; 3];
    for &idx in order {
        let c = entries[idx].aabb.center();
        let dx = f64::from(c.x) - mean[0];
        let dy = f64::from(c.y) - mean[1];
        let dz = f64::from(c.z) - mean[2];
        var[0] += dx * dx;
        var[1] += dy * dy;
        var[2] += dz * dz;
    }

    let mut best_axis = 0;
    if var[1] > var[best_axis] {
        best_axis = 1;
    }
    if var[2] > var[best_axis] {
        best_axis = 2;
    }
    best_axis
}

fn run_sap(entries: &[SapEntry]) -> (Vec<(u64, u64)>, usize) {
    let mut normalized: Vec<SapEntry> = Vec::with_capacity(entries.len());
    for entry in entries {
        let aabb = Aabb::new(entry.aabb.min, entry.aabb.max);
        if aabb.is_finite() {
            normalized.push(SapEntry { id: entry.id, aabb });
        }
    }

    if normalized.len() < 2 {
        return (Vec::new(), 0);
    }

    let mut order: Vec<usize> = (0..normalized.len()).collect();
    let axis = choose_sweep_axis(&normalized, &order);
    let axis1 = (axis + 1) % 3;
    let axis2 = (axis + 2) % 3;

    order.sort_unstable_by(|&a, &b| {
        let ea = &normalized[a];
        let eb = &normalized[b];
        ea.aabb.min[axis]
            .total_cmp(&eb.aabb.min[axis])
            .then_with(|| ea.id.cmp(&eb.id))
    });

    let mut pairs = Vec::new();
    for i in 0..order.len() {
        let a = &normalized[order[i]];
        let a_max = a.aabb.max[axis];
        for &j_idx in &order[(i + 1)..] {
            let b = &normalized[j_idx];
            if b.aabb.min[axis] > a_max {
                break;
            }
            if a.id == b.id {
                continue;
            }
            if a.aabb.min[axis1] <= b.aabb.max[axis1]
                && a.aabb.max[axis1] >= b.aabb.min[axis1]
                && a.aabb.min[axis2] <= b.aabb.max[axis2]
                && a.aabb.max[axis2] >= b.aabb.min[axis2]
            {
                let pair = if a.id < b.id {
                    (a.id, b.id)
                } else {
                    (b.id, a.id)
                };
                pairs.push(pair);
            }
        }
    }

    pairs.sort_unstable();
    pairs.dedup();
    (pairs, axis)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brute_force_pairs(entries: &[SapEntry]) -> Vec<(u64, u64)> {
        let mut pairs = Vec::new();
        for i in 0..entries.len() {
            let a = entries[i];
            let a_box = Aabb::new(a.aabb.min, a.aabb.max);
            if !a_box.is_finite() {
                continue;
            }
            for &b in &entries[(i + 1)..] {
                let b_box = Aabb::new(b.aabb.min, b.aabb.max);
                if !b_box.is_finite() || a.id == b.id {
                    continue;
                }
                if a_box.intersects(&b_box) {
                    pairs.push((a.id.min(b.id), a.id.max(b.id)));
                }
            }
        }
        pairs.sort_unstable();
        pairs.dedup();
        pairs
    }

    #[test]
    fn empty_and_single_entry_produce_no_pairs() {
        let mut bp = SapBroadphase::new();
        assert!(bp.is_empty());
        assert_eq!(bp.len(), 0);
        assert!(bp.compute_pairs().is_empty());

        bp.insert(1, Aabb::new(Vec3::ZERO, Vec3::ONE));
        assert!(!bp.is_empty());
        assert_eq!(bp.len(), 1);
        assert!(bp.compute_pairs().is_empty());
        assert!(sweep_and_prune_pairs(&[]).is_empty());
    }

    #[test]
    fn disjoint_boxes_on_each_axis_produce_no_pairs() {
        let entries = [
            SapEntry::new(1, Aabb::new(Vec3::ZERO, Vec3::ONE)),
            SapEntry::new(
                2,
                Aabb::new(Vec3::new(2.0, 0.0, 0.0), Vec3::new(3.0, 1.0, 1.0)),
            ),
            SapEntry::new(
                3,
                Aabb::new(Vec3::new(0.0, 2.0, 0.0), Vec3::new(1.0, 3.0, 1.0)),
            ),
            SapEntry::new(
                4,
                Aabb::new(Vec3::new(0.0, 0.0, 2.0), Vec3::new(1.0, 1.0, 3.0)),
            ),
        ];
        assert!(sweep_and_prune_pairs(&entries).is_empty());
    }

    #[test]
    fn overlapping_and_touching_boxes_return_canonical_pairs() {
        let mut bp = SapBroadphase::new();
        // Insert out of ID order to verify canonical (min_id, max_id) output.
        bp.insert(30, Aabb::new(Vec3::ZERO, Vec3::splat(2.0)));
        bp.insert(10, Aabb::new(Vec3::splat(1.0), Vec3::splat(3.0)));
        // Touches 30 at a single corner (2, 2, 2) and overlaps 10.
        bp.insert(20, Aabb::new(Vec3::splat(2.0), Vec3::splat(4.0)));
        // Touching face with 20 only along X = 4.
        bp.insert(
            40,
            Aabb::new(Vec3::new(4.0, 2.5, 2.5), Vec3::new(5.0, 3.5, 3.5)),
        );

        let pairs = bp.compute_pairs();
        assert_eq!(pairs, vec![(10, 20), (10, 30), (20, 30), (20, 40)]);
    }

    #[test]
    fn inverted_bounds_are_normalized() {
        let a = Aabb::new(Vec3::splat(2.0), Vec3::ZERO);
        assert_eq!(a.min, Vec3::ZERO);
        assert_eq!(a.max, Vec3::splat(2.0));

        let entries = [
            SapEntry::new(1, a),
            SapEntry::new(
                2,
                Aabb::from_center_half_extents(Vec3::splat(1.5), Vec3::splat(-1.0)),
            ),
        ];
        assert_eq!(sweep_and_prune_pairs(&entries), vec![(1, 2)]);
    }

    #[test]
    fn non_finite_bounds_are_ignored_and_remove_stale_entries() {
        let mut bp = SapBroadphase::new();
        bp.insert(1, Aabb::new(Vec3::ZERO, Vec3::ONE));
        bp.insert(2, Aabb::new(Vec3::splat(0.5), Vec3::splat(1.5)));
        bp.insert(3, Aabb::new(Vec3::new(f32::NAN, 0.0, 0.0), Vec3::ONE));
        bp.insert(4, Aabb::new(Vec3::NEG_INFINITY, Vec3::ONE));
        assert_eq!(bp.len(), 2);
        assert_eq!(bp.compute_pairs(), vec![(1, 2)]);

        // Replacing an existing entry with non-finite bounds removes it.
        assert!(bp.update(2, Aabb::new(Vec3::ZERO, Vec3::INFINITY)));
        assert_eq!(bp.len(), 1);
        assert_eq!(bp.get(2), None);
        assert!(bp.compute_pairs().is_empty());

        bp.insert(2, Aabb::new(Vec3::ZERO, Vec3::ONE));
        assert_eq!(bp.len(), 2);
        bp.insert(2, Aabb::new(Vec3::new(0.0, f32::NAN, 0.0), Vec3::ONE));
        assert_eq!(bp.len(), 1);
    }

    #[test]
    fn duplicate_ids_are_deduplicated_and_self_pairs_skipped() {
        let entries = [
            SapEntry::new(1, Aabb::new(Vec3::ZERO, Vec3::splat(2.0))),
            SapEntry::new(1, Aabb::new(Vec3::splat(0.5), Vec3::splat(2.5))),
            SapEntry::new(2, Aabb::new(Vec3::splat(1.0), Vec3::splat(3.0))),
            SapEntry::new(2, Aabb::new(Vec3::splat(1.0), Vec3::splat(3.0))),
        ];
        assert_eq!(sweep_and_prune_pairs(&entries), vec![(1, 2)]);
    }

    #[test]
    fn update_remove_and_clear_maintain_consistent_state() {
        let mut bp = SapBroadphase::new();
        bp.insert(1, Aabb::new(Vec3::ZERO, Vec3::ONE));
        bp.insert(2, Aabb::new(Vec3::splat(10.0), Vec3::splat(11.0)));
        bp.insert(3, Aabb::new(Vec3::splat(20.0), Vec3::splat(21.0)));

        assert!(bp.compute_pairs().is_empty());
        assert!(!bp.update(99, Aabb::new(Vec3::ZERO, Vec3::ONE)));
        assert!(bp.update(2, Aabb::new(Vec3::splat(0.5), Vec3::splat(1.5))));
        assert_eq!(bp.compute_pairs(), vec![(1, 2)]);

        // Removing the first entry exercises swap_remove index fixup.
        assert!(bp.remove(1));
        assert!(!bp.remove(1));
        assert_eq!(bp.len(), 2);
        assert_eq!(
            bp.get(3),
            Some(Aabb::new(Vec3::splat(20.0), Vec3::splat(21.0)))
        );
        assert!(bp.compute_pairs().is_empty());

        bp.clear();
        assert!(bp.is_empty());
        assert_eq!(bp.get(2), None);
        assert_eq!(bp.sweep_axis(), 0);
    }

    #[test]
    fn selects_axis_with_largest_variance() {
        let mut bp = SapBroadphase::new();
        for i in 0..8 {
            let z = (i as f32) * 10.0;
            bp.insert(
                i as u64,
                Aabb::new(Vec3::new(0.0, 0.0, z), Vec3::new(1.0, 1.0, z + 1.0)),
            );
        }
        assert!(bp.compute_pairs().is_empty());
        assert_eq!(bp.sweep_axis(), 2);

        bp.clear();
        for i in 0..8 {
            let y = (i as f32) * 10.0;
            bp.insert(
                i as u64,
                Aabb::new(Vec3::new(0.0, y, 0.0), Vec3::new(1.0, y + 1.0, 1.0)),
            );
        }
        assert!(bp.compute_pairs().is_empty());
        assert_eq!(bp.sweep_axis(), 1);
    }

    #[test]
    fn matches_brute_force_on_pseudo_random_aabbs() {
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next_f32 = |min: f32, max: f32| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let t = ((state >> 40) as f32) / ((1u32 << 24) as f32);
            min + (max - min) * t
        };

        let mut entries = Vec::with_capacity(80);
        for id in 0..80_u64 {
            let center = Vec3::new(
                next_f32(-15.0, 15.0),
                next_f32(-10.0, 10.0),
                next_f32(-25.0, 25.0),
            );
            let half = Vec3::new(
                next_f32(0.25, 3.0),
                next_f32(0.25, 3.0),
                next_f32(0.25, 3.0),
            );
            entries.push(SapEntry::new(
                id,
                Aabb::from_center_half_extents(center, half),
            ));
        }

        let expected = brute_force_pairs(&entries);
        let actual = sweep_and_prune_pairs(&entries);
        assert_eq!(actual, expected);

        let mut bp = SapBroadphase::new();
        for entry in &entries {
            bp.insert(entry.id, entry.aabb);
        }
        assert_eq!(bp.compute_pairs(), expected);
    }
}
