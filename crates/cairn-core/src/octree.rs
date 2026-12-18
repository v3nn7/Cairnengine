//! 3D octree spatial acceleration structure for AABB broadphase queries.

use glam::Vec3;

/// Default maximum subdivision depth for [`Octree`].
pub const DEFAULT_MAX_DEPTH: usize = 6;

/// Default maximum entries per leaf node before [`Octree`] attempts subdivision.
pub const DEFAULT_NODE_CAPACITY: usize = 8;

/// Axis-aligned 3D bounding box used by [`Octree`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OctreeBounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl OctreeBounds {
    /// Creates normalized axis-aligned bounds from `min` and `max`.
    ///
    /// Inverted components are swapped so `self.min <= self.max` on every axis.
    /// Non-finite inputs are preserved so callers can detect them via
    /// [`is_finite`](Self::is_finite).
    #[inline]
    pub fn new(min: Vec3, max: Vec3) -> Self {
        if !min.is_finite() || !max.is_finite() {
            return Self { min, max };
        }
        Self {
            min: min.min(max),
            max: min.max(max),
        }
    }

    /// Creates bounds from a center point and half-extents.
    #[inline]
    pub fn from_center_half_extents(center: Vec3, half_extents: Vec3) -> Self {
        let he = half_extents.abs();
        Self {
            min: center - he,
            max: center + he,
        }
    }

    /// Returns the center point of the bounds.
    #[inline]
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// Returns the half-extents of the bounds on each axis.
    #[inline]
    pub fn half_extents(&self) -> Vec3 {
        (self.max - self.min) * 0.5
    }

    /// Returns `true` if both `min` and `max` contain only finite values.
    #[inline]
    pub fn is_finite(&self) -> bool {
        self.min.is_finite() && self.max.is_finite()
    }

    /// Returns `true` if `self` and `other` overlap (inclusive on faces/edges).
    #[inline]
    pub fn intersects(&self, other: &OctreeBounds) -> bool {
        self.min.x <= other.max.x
            && self.max.x >= other.min.x
            && self.min.y <= other.max.y
            && self.max.y >= other.min.y
            && self.min.z <= other.max.z
            && self.max.z >= other.min.z
    }

    /// Returns `true` if `other` is completely contained inside `self`.
    #[inline]
    pub fn contains_bounds(&self, other: &OctreeBounds) -> bool {
        other.min.x >= self.min.x
            && other.max.x <= self.max.x
            && other.min.y >= self.min.y
            && other.max.y <= self.max.y
            && other.min.z >= self.min.z
            && other.max.z <= self.max.z
    }

    /// Returns `true` if `point` lies inside or on the boundary of `self`.
    #[inline]
    pub fn contains_point(&self, point: Vec3) -> bool {
        point.x >= self.min.x
            && point.x <= self.max.x
            && point.y >= self.min.y
            && point.y <= self.max.y
            && point.z >= self.min.z
            && point.z <= self.max.z
    }

    /// Splits `self` into 8 equal child octants around its center.
    pub fn subdivide(&self) -> [OctreeBounds; 8] {
        let c = self.center();
        let min = self.min;
        let max = self.max;
        [
            OctreeBounds {
                min: Vec3::new(min.x, min.y, min.z),
                max: Vec3::new(c.x, c.y, c.z),
            },
            OctreeBounds {
                min: Vec3::new(c.x, min.y, min.z),
                max: Vec3::new(max.x, c.y, c.z),
            },
            OctreeBounds {
                min: Vec3::new(min.x, c.y, min.z),
                max: Vec3::new(c.x, max.y, c.z),
            },
            OctreeBounds {
                min: Vec3::new(c.x, c.y, min.z),
                max: Vec3::new(max.x, max.y, c.z),
            },
            OctreeBounds {
                min: Vec3::new(min.x, min.y, c.z),
                max: Vec3::new(c.x, c.y, max.z),
            },
            OctreeBounds {
                min: Vec3::new(c.x, min.y, c.z),
                max: Vec3::new(max.x, c.y, max.z),
            },
            OctreeBounds {
                min: Vec3::new(min.x, c.y, c.z),
                max: Vec3::new(c.x, max.y, max.z),
            },
            OctreeBounds {
                min: Vec3::new(c.x, c.y, c.z),
                max: Vec3::new(max.x, max.y, max.z),
            },
        ]
    }
}

#[derive(Debug, Clone)]
struct OctreeNode {
    bounds: OctreeBounds,
    entries: Vec<(u64, OctreeBounds)>,
    children: Option<[usize; 8]>,
}

impl OctreeNode {
    fn new(bounds: OctreeBounds) -> Self {
        Self {
            bounds,
            entries: Vec::new(),
            children: None,
        }
    }
}

/// Hierarchical 3D octree for broadphase AABB queries.
///
/// Entries fully contained within a single child octant are pushed down when a
/// node subdivides; entries straddling octant boundaries stay in the parent
/// node so every entry is stored exactly once. Query results are sorted and
/// deduplicated for deterministic output.
#[derive(Debug, Clone)]
pub struct Octree {
    nodes: Vec<OctreeNode>,
    max_depth: usize,
    node_capacity: usize,
    count: usize,
}

impl Octree {
    /// Creates an empty `Octree` covering `bounds` with configurable
    /// `max_depth` and `node_capacity`.
    ///
    /// # Panics
    ///
    /// Panics if `bounds` is non-finite or `node_capacity == 0`.
    pub fn new(bounds: OctreeBounds, max_depth: usize, node_capacity: usize) -> Self {
        assert!(
            bounds.is_finite(),
            "Octree bounds must be finite, got {bounds:?}"
        );
        assert!(
            node_capacity > 0,
            "Octree node_capacity must be > 0, got {node_capacity}"
        );
        let root_bounds = OctreeBounds::new(bounds.min, bounds.max);
        Self {
            nodes: vec![OctreeNode::new(root_bounds)],
            max_depth,
            node_capacity,
            count: 0,
        }
    }

    /// Returns the world-space root bounds of this octree.
    pub fn bounds(&self) -> OctreeBounds {
        self.nodes[0].bounds
    }

    /// Returns the configured maximum subdivision depth.
    pub fn max_depth(&self) -> usize {
        self.max_depth
    }

    /// Returns the configured entry capacity per leaf node before subdivision.
    pub fn node_capacity(&self) -> usize {
        self.node_capacity
    }

    /// Returns the number of inserted entries since creation or last [`clear`](Self::clear).
    pub fn len(&self) -> usize {
        self.count
    }

    /// Returns `true` if no entries are currently stored.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Returns the total number of allocated nodes (including the root).
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Removes all entries and collapses the tree back to its root node.
    pub fn clear(&mut self) {
        let root_bounds = self.nodes[0].bounds;
        self.nodes.clear();
        self.nodes.push(OctreeNode::new(root_bounds));
        self.count = 0;
    }

    /// Inserts an entity `id` with axis-aligned `bounds`.
    ///
    /// Returns `false` if `bounds` is non-finite or does not intersect the root
    /// bounds of the octree.
    pub fn insert(&mut self, id: u64, bounds: OctreeBounds) -> bool {
        if !bounds.is_finite() {
            return false;
        }
        let bounds = OctreeBounds::new(bounds.min, bounds.max);
        if !self.nodes[0].bounds.intersects(&bounds) {
            return false;
        }
        self.insert_into_node(0, 0, id, bounds);
        self.count += 1;
        true
    }

    /// Returns all unique, sorted entity IDs whose bounds intersect `query`.
    ///
    /// Non-finite queries return an empty `Vec`.
    pub fn query_aabb(&self, query: OctreeBounds) -> Vec<u64> {
        let mut out = Vec::new();
        self.query_aabb_into(query, &mut out);
        out
    }

    /// Populates `out` with all unique, sorted entity IDs whose bounds
    /// intersect `query`.
    ///
    /// Existing elements in `out` are cleared before appending results.
    pub fn query_aabb_into(&self, query: OctreeBounds, out: &mut Vec<u64>) {
        out.clear();
        if !query.is_finite() {
            return;
        }
        let query = OctreeBounds::new(query.min, query.max);
        if !self.nodes[0].bounds.intersects(&query) {
            return;
        }

        let mut stack = vec![0usize];
        while let Some(node_idx) = stack.pop() {
            let node = &self.nodes[node_idx];
            if !node.bounds.intersects(&query) {
                continue;
            }
            for &(id, entry_bounds) in &node.entries {
                if entry_bounds.intersects(&query) {
                    out.push(id);
                }
            }
            if let Some(children) = node.children {
                for child_idx in children {
                    if self.nodes[child_idx].bounds.intersects(&query) {
                        stack.push(child_idx);
                    }
                }
            }
        }

        out.sort_unstable();
        out.dedup();
    }

    fn insert_into_node(&mut self, node_idx: usize, depth: usize, id: u64, bounds: OctreeBounds) {
        if let Some(children) = self.nodes[node_idx].children {
            if let Some(child_idx) = self.find_containing_child(children, &bounds) {
                self.insert_into_node(child_idx, depth + 1, id, bounds);
                return;
            }
            self.nodes[node_idx].entries.push((id, bounds));
            return;
        }

        self.nodes[node_idx].entries.push((id, bounds));
        if self.nodes[node_idx].entries.len() > self.node_capacity && depth < self.max_depth {
            self.subdivide_node(node_idx, depth);
        }
    }

    fn find_containing_child(&self, children: [usize; 8], bounds: &OctreeBounds) -> Option<usize> {
        for child_idx in children {
            if self.nodes[child_idx].bounds.contains_bounds(bounds) {
                return Some(child_idx);
            }
        }
        None
    }

    fn subdivide_node(&mut self, node_idx: usize, depth: usize) {
        let octants = self.nodes[node_idx].bounds.subdivide();
        let base = self.nodes.len();
        for octant in octants {
            self.nodes.push(OctreeNode::new(octant));
        }
        let children = [
            base,
            base + 1,
            base + 2,
            base + 3,
            base + 4,
            base + 5,
            base + 6,
            base + 7,
        ];
        self.nodes[node_idx].children = Some(children);

        let existing = std::mem::take(&mut self.nodes[node_idx].entries);
        let mut retained = Vec::new();
        for (id, entry_bounds) in existing {
            if let Some(child_idx) = self.find_containing_child(children, &entry_bounds) {
                self.insert_into_node(child_idx, depth + 1, id, entry_bounds);
            } else {
                retained.push((id, entry_bounds));
            }
        }
        self.nodes[node_idx].entries = retained;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world_bounds() -> OctreeBounds {
        OctreeBounds::new(Vec3::splat(-64.0), Vec3::splat(64.0))
    }

    #[test]
    fn bounds_normalize_and_geometry_helpers() {
        let b = OctreeBounds::new(Vec3::new(4.0, -2.0, 10.0), Vec3::new(-4.0, 6.0, 2.0));
        assert_eq!(b.min, Vec3::new(-4.0, -2.0, 2.0));
        assert_eq!(b.max, Vec3::new(4.0, 6.0, 10.0));
        assert_eq!(b.center(), Vec3::new(0.0, 2.0, 6.0));
        assert_eq!(b.half_extents(), Vec3::new(4.0, 4.0, 4.0));
        assert!(b.contains_point(b.center()));
        assert!(!b.contains_point(Vec3::new(5.0, 2.0, 6.0)));

        let inner = OctreeBounds::from_center_half_extents(Vec3::new(0.0, 2.0, 6.0), Vec3::ONE);
        assert!(b.contains_bounds(&inner));
        assert!(b.intersects(&inner));
        assert!(!inner.contains_bounds(&b));

        let octants = b.subdivide();
        assert_eq!(octants.len(), 8);
        for octant in octants {
            assert!(b.contains_bounds(&octant));
            assert_eq!(octant.half_extents(), Vec3::splat(2.0));
        }
    }

    #[test]
    fn new_and_clear_track_len_and_nodes() {
        let mut tree = Octree::new(world_bounds(), 4, 2);
        assert_eq!(tree.max_depth(), 4);
        assert_eq!(tree.node_capacity(), 2);
        assert_eq!(tree.len(), 0);
        assert!(tree.is_empty());
        assert_eq!(tree.node_count(), 1);

        assert!(tree.insert(
            1,
            OctreeBounds::new(Vec3::new(-10.0, -10.0, -10.0), Vec3::new(-9.0, -9.0, -9.0))
        ));
        assert!(tree.insert(
            2,
            OctreeBounds::new(Vec3::new(10.0, 10.0, 10.0), Vec3::new(11.0, 11.0, 11.0))
        ));
        assert!(tree.insert(
            3,
            OctreeBounds::new(Vec3::new(-20.0, 10.0, -20.0), Vec3::new(-19.0, 11.0, -19.0))
        ));
        assert_eq!(tree.len(), 3);
        assert!(!tree.is_empty());
        assert!(tree.node_count() > 1);

        tree.clear();
        assert_eq!(tree.len(), 0);
        assert!(tree.is_empty());
        assert_eq!(tree.node_count(), 1);
        assert!(tree.query_aabb(world_bounds()).is_empty());
    }

    #[test]
    #[should_panic]
    fn new_rejects_zero_capacity() {
        let _ = Octree::new(world_bounds(), 4, 0);
    }

    #[test]
    #[should_panic]
    fn new_rejects_non_finite_bounds() {
        let _ = Octree::new(OctreeBounds::new(Vec3::NAN, Vec3::ONE), 4, 4);
    }

    #[test]
    fn rejects_non_finite_and_outside_inserts() {
        let mut tree = Octree::new(
            OctreeBounds::new(Vec3::splat(-10.0), Vec3::splat(10.0)),
            4,
            4,
        );
        assert!(!tree.insert(
            1,
            OctreeBounds::new(Vec3::new(f32::NAN, 0.0, 0.0), Vec3::ONE)
        ));
        assert!(!tree.insert(2, OctreeBounds::new(Vec3::NEG_INFINITY, Vec3::ZERO)));
        assert!(!tree.insert(3, OctreeBounds::new(Vec3::splat(20.0), Vec3::splat(25.0))));
        assert_eq!(tree.len(), 0);
        assert!(
            tree.query_aabb(OctreeBounds::new(Vec3::INFINITY, Vec3::ONE))
                .is_empty()
        );
    }

    #[test]
    fn subdivision_and_straddling_entries_query_accurately() {
        let mut tree = Octree::new(world_bounds(), 5, 2);

        // Insert clustered items in one octant to trigger multiple subdivisions.
        for i in 0..20u64 {
            let p = Vec3::new(2.0 + i as f32 * 0.5, 2.0, 2.0);
            assert!(tree.insert(
                i + 1,
                OctreeBounds::from_center_half_extents(p, Vec3::splat(0.25))
            ));
        }

        // Insert an item straddling the origin across all 8 octants.
        assert!(tree.insert(
            999,
            OctreeBounds::from_center_half_extents(Vec3::ZERO, Vec3::splat(1.0)),
        ));

        assert_eq!(tree.len(), 21);
        assert!(tree.node_count() > 9);

        // Query hits origin straddler only.
        let origin_hits = tree.query_aabb(OctreeBounds::from_center_half_extents(
            Vec3::new(-0.5, -0.5, -0.5),
            Vec3::splat(0.2),
        ));
        assert_eq!(origin_hits, vec![999]);

        // Query hits subset of cluster with sorted unique output.
        let cluster_hits = tree.query_aabb(OctreeBounds::new(
            Vec3::new(2.8, 1.5, 1.5),
            Vec3::new(4.2, 2.5, 2.5),
        ));
        assert_eq!(cluster_hits, vec![3, 4, 5]);
    }

    #[test]
    fn max_depth_zero_keeps_everything_in_root() {
        let mut tree = Octree::new(world_bounds(), 0, 1);
        for i in 0..10u64 {
            let p = Vec3::new(i as f32, 0.0, 0.0);
            assert!(tree.insert(
                i,
                OctreeBounds::from_center_half_extents(p, Vec3::splat(0.4))
            ));
        }
        assert_eq!(tree.len(), 10);
        assert_eq!(tree.node_count(), 1);
        assert_eq!(
            tree.query_aabb(OctreeBounds::new(
                Vec3::new(3.0, -1.0, -1.0),
                Vec3::new(5.0, 1.0, 1.0)
            )),
            vec![3, 4, 5]
        );
    }

    #[test]
    fn query_aabb_into_clears_and_reuses_buffer() {
        let mut tree = Octree::new(world_bounds(), 3, 2);
        assert!(tree.insert(
            42,
            OctreeBounds::from_center_half_extents(Vec3::splat(5.0), Vec3::ONE)
        ));

        let mut buf = vec![100, 200];
        tree.query_aabb_into(
            OctreeBounds::from_center_half_extents(Vec3::splat(5.5), Vec3::ONE),
            &mut buf,
        );
        assert_eq!(buf, vec![42]);

        tree.query_aabb_into(
            OctreeBounds::from_center_half_extents(Vec3::splat(-40.0), Vec3::ONE),
            &mut buf,
        );
        assert!(buf.is_empty());
    }
}
