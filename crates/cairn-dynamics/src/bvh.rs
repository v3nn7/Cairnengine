//! Surface Area Heuristic (SAH) binned Bounding Volume Hierarchy (BVH).
//!
//! Provides an iterative, cache-friendly BVH builder with ray and AABB overlap
//! queries. Built trees store items contiguously in leaf order to avoid extra
//! indirection during traversal.

use glam::Vec3;

/// Default number of SAH bins evaluated per axis during BVH construction.
pub const DEFAULT_BIN_COUNT: usize = 12;

/// Default maximum number of items allowed in a leaf node before attempting a split.
pub const DEFAULT_MAX_LEAF_SIZE: usize = 4;

/// Default relative cost of traversing an internal BVH node.
pub const DEFAULT_TRAVERSAL_COST: f32 = 1.0;

/// Default relative cost of testing an item inside a leaf node.
pub const DEFAULT_INTERSECTION_COST: f32 = 1.5;

/// Axis-aligned 3D bounding box used by [`Bvh`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BvhAabb {
    /// Minimum corner coordinates along each axis.
    pub min: Vec3,
    /// Maximum corner coordinates along each axis.
    pub max: Vec3,
}

impl BvhAabb {
    /// Empty sentinel bounding box suitable as an identity for [`grow_aabb`](Self::grow_aabb).
    pub const EMPTY: Self = Self {
        min: Vec3::splat(f32::INFINITY),
        max: Vec3::splat(f32::NEG_INFINITY),
    };

    /// Creates normalized axis-aligned bounds from `min` and `max`.
    ///
    /// Inverted components are swapped so `self.min <= self.max` on every axis.
    /// Non-finite inputs are preserved so callers can detect them with [`is_finite`](Self::is_finite).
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

    /// Creates zero-volume bounds enclosing a single point.
    #[inline]
    pub fn from_point(point: Vec3) -> Self {
        Self {
            min: point,
            max: point,
        }
    }

    /// Returns `true` if this bounding box is empty (inverted on any axis).
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.min.x > self.max.x || self.min.y > self.max.y || self.min.z > self.max.z
    }

    /// Returns `true` if both `min` and `max` contain only finite values.
    #[inline]
    pub fn is_finite(&self) -> bool {
        self.min.is_finite() && self.max.is_finite()
    }

    /// Returns the center point of the bounds.
    #[inline]
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// Returns the full side lengths along each axis (zero if empty).
    #[inline]
    pub fn extent(&self) -> Vec3 {
        if self.is_empty() {
            Vec3::ZERO
        } else {
            self.max - self.min
        }
    }

    /// Returns half the surface area (`xy + yz + zx`), or `0.0` if empty.
    #[inline]
    pub fn half_area(&self) -> f32 {
        if self.is_empty() {
            return 0.0;
        }
        let e = self.max - self.min;
        e.x * e.y + e.y * e.z + e.z * e.x
    }

    /// Returns the total surface area of the bounding box, or `0.0` if empty.
    #[inline]
    pub fn surface_area(&self) -> f32 {
        2.0 * self.half_area()
    }

    /// Expands `self` in place to enclose `point`.
    #[inline]
    pub fn grow_point(&mut self, point: Vec3) {
        self.min = self.min.min(point);
        self.max = self.max.max(point);
    }

    /// Expands `self` in place to enclose `other` (no-op if `other` is empty).
    #[inline]
    pub fn grow_aabb(&mut self, other: &BvhAabb) {
        if other.is_empty() {
            return;
        }
        self.min = self.min.min(other.min);
        self.max = self.max.max(other.max);
    }

    /// Returns the smallest bounding box enclosing both `self` and `other`.
    #[inline]
    pub fn union(&self, other: &BvhAabb) -> BvhAabb {
        let mut out = *self;
        out.grow_aabb(other);
        out
    }

    /// Returns `true` if `self` and `other` overlap (inclusive on faces/edges).
    #[inline]
    pub fn intersects_aabb(&self, other: &BvhAabb) -> bool {
        if self.is_empty() || other.is_empty() {
            return false;
        }
        self.min.x <= other.max.x
            && self.max.x >= other.min.x
            && self.min.y <= other.max.y
            && self.max.y >= other.min.y
            && self.min.z <= other.max.z
            && self.max.z >= other.min.z
    }

    /// Returns `true` if `point` lies inside or on the boundary of `self`.
    #[inline]
    pub fn contains_point(&self, point: Vec3) -> bool {
        if self.is_empty() {
            return false;
        }
        point.x >= self.min.x
            && point.x <= self.max.x
            && point.y >= self.min.y
            && point.y <= self.max.y
            && point.z >= self.min.z
            && point.z <= self.max.z
    }

    /// Tests a ray against this AABB over the interval `[t_min, t_max]`.
    ///
    /// Returns the entry parameter `t` (clamped to `t_min` when the ray origin
    /// lies inside the box), or `None` if there is no intersection.
    #[inline]
    pub fn intersect_ray(
        &self,
        origin: Vec3,
        inv_dir: Vec3,
        mut t_min: f32,
        mut t_max: f32,
    ) -> Option<f32> {
        if self.is_empty() || t_min > t_max {
            return None;
        }

        let axes = [
            (origin.x, inv_dir.x, self.min.x, self.max.x),
            (origin.y, inv_dir.y, self.min.y, self.max.y),
            (origin.z, inv_dir.z, self.min.z, self.max.z),
        ];

        for (o, inv, bmin, bmax) in axes {
            if inv.is_finite() {
                let mut t0 = (bmin - o) * inv;
                let mut t1 = (bmax - o) * inv;
                if t0 > t1 {
                    std::mem::swap(&mut t0, &mut t1);
                }
                if t0 > t_min {
                    t_min = t0;
                }
                if t1 < t_max {
                    t_max = t1;
                }
                if t_min > t_max {
                    return None;
                }
            } else if o < bmin || o > bmax {
                return None;
            }
        }

        Some(t_min)
    }
}

/// Ray query descriptor with precomputed reciprocal direction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BvhRay {
    /// Ray origin in world/object space.
    pub origin: Vec3,
    /// Ray direction (does not need to be unit length; `t` is measured in units of `direction`).
    pub direction: Vec3,
    /// Precomputed component-wise reciprocal of `direction`.
    pub inv_direction: Vec3,
    /// Minimum valid hit parameter `t`.
    pub t_min: f32,
    /// Maximum valid hit parameter `t`.
    pub t_max: f32,
}

impl BvhRay {
    /// Creates a new ray spanning `[t_min, t_max]`.
    #[inline]
    pub fn new(origin: Vec3, direction: Vec3, t_min: f32, t_max: f32) -> Self {
        Self {
            origin,
            direction,
            inv_direction: Vec3::new(1.0 / direction.x, 1.0 / direction.y, 1.0 / direction.z),
            t_min,
            t_max,
        }
    }

    /// Evaluates the point along the ray at parameter `t`.
    #[inline]
    pub fn point_at(&self, t: f32) -> Vec3 {
        self.origin + self.direction * t
    }
}

/// Tuning parameters for SAH-binned BVH construction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BvhBuildConfig {
    /// Number of uniform bins per axis (clamped to at least `2`).
    pub bin_count: usize,
    /// Maximum items in a leaf before attempting a split (clamped to at least `1`).
    pub max_leaf_size: usize,
    /// Relative cost of traversing one internal node.
    pub traversal_cost: f32,
    /// Relative cost of intersecting one leaf item.
    pub intersection_cost: f32,
}

impl Default for BvhBuildConfig {
    fn default() -> Self {
        Self {
            bin_count: DEFAULT_BIN_COUNT,
            max_leaf_size: DEFAULT_MAX_LEAF_SIZE,
            traversal_cost: DEFAULT_TRAVERSAL_COST,
            intersection_cost: DEFAULT_INTERSECTION_COST,
        }
    }
}

/// Input primitive entry stored in a [`Bvh`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BvhItem {
    /// User-supplied identifier returned by queries.
    pub id: u32,
    /// Axis-aligned bounds enclosing this item.
    pub bounds: BvhAabb,
}

impl BvhItem {
    /// Creates a new BVH item from an identifier and bounding box.
    #[inline]
    pub fn new(id: u32, bounds: BvhAabb) -> Self {
        Self { id, bounds }
    }
}

/// A single node in a flattened [`Bvh`] tree.
///
/// Internal nodes have `prim_count() == 0` and store contiguous child indices
/// `(left_child(), right_child())`. Leaf nodes have `prim_count() > 0` and
/// reference a contiguous slice of [`Bvh::items`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BvhNode {
    /// Axis-aligned bounding box enclosing this node's subtree.
    pub bounds: BvhAabb,
    left_first: usize,
    count: usize,
}

impl BvhNode {
    #[inline]
    fn leaf(bounds: BvhAabb, first: usize, count: usize) -> Self {
        Self {
            bounds,
            left_first: first,
            count,
        }
    }

    /// Returns `true` if this node is a leaf.
    #[inline]
    pub fn is_leaf(&self) -> bool {
        self.count > 0
    }

    /// Returns the number of items stored in this leaf (`0` for internal nodes).
    #[inline]
    pub fn prim_count(&self) -> usize {
        self.count
    }

    /// Returns the starting index into [`Bvh::items`] for a leaf node.
    #[inline]
    pub fn first_prim(&self) -> usize {
        self.left_first
    }

    /// Returns the left child node index for an internal node.
    #[inline]
    pub fn left_child(&self) -> usize {
        self.left_first
    }

    /// Returns the right child node index for an internal node.
    #[inline]
    pub fn right_child(&self) -> usize {
        self.left_first + 1
    }
}

/// Ray hit result returned by [`Bvh`] ray queries.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BvhRayHit {
    /// Identifier of the intersected item.
    pub id: u32,
    /// Distance parameter `t` along the query ray.
    pub distance: f32,
}

#[derive(Clone, Copy)]
struct SahBin {
    bounds: BvhAabb,
    count: usize,
}

impl Default for SahBin {
    fn default() -> Self {
        Self {
            bounds: BvhAabb::EMPTY,
            count: 0,
        }
    }
}

#[derive(Clone, Copy)]
struct SplitCandidate {
    axis: usize,
    split_bin: usize,
    c_min: f32,
    c_extent: f32,
    cost: f32,
}

/// Flat SAH-binned Bounding Volume Hierarchy supporting ray and AABB queries.
#[derive(Debug, Clone)]
pub struct Bvh {
    nodes: Vec<BvhNode>,
    items: Vec<BvhItem>,
    config: BvhBuildConfig,
}

impl Bvh {
    /// Creates an empty BVH with default build settings.
    pub fn empty() -> Self {
        Self {
            nodes: Vec::new(),
            items: Vec::new(),
            config: BvhBuildConfig::default(),
        }
    }

    /// Builds a BVH from `items` using [`BvhBuildConfig::default`].
    pub fn build(items: &[BvhItem]) -> Self {
        Self::build_with_config(items, BvhBuildConfig::default())
    }

    /// Builds a BVH from `items` using the given `config`.
    ///
    /// Items whose bounds are empty or contain non-finite values are skipped so
    /// they cannot poison internal node bounds during construction.
    pub fn build_with_config(items: &[BvhItem], config: BvhBuildConfig) -> Self {
        let config = BvhBuildConfig {
            bin_count: config.bin_count.max(2),
            max_leaf_size: config.max_leaf_size.max(1),
            traversal_cost: config.traversal_cost.max(0.0),
            intersection_cost: config.intersection_cost.max(0.0),
        };

        let valid_items: Vec<BvhItem> = items
            .iter()
            .copied()
            .filter(|item| item.bounds.is_finite() && !item.bounds.is_empty())
            .collect();

        if valid_items.is_empty() {
            return Self {
                nodes: Vec::new(),
                items: Vec::new(),
                config,
            };
        }

        let item_count = valid_items.len();
        let mut bvh = Self {
            nodes: Vec::with_capacity(item_count * 2),
            items: valid_items,
            config,
        };

        bvh.nodes.push(BvhNode::leaf(BvhAabb::EMPTY, 0, item_count));

        let mut bins = vec![SahBin::default(); config.bin_count];
        let mut left_area = vec![0.0_f32; config.bin_count - 1];
        let mut left_count = vec![0usize; config.bin_count - 1];
        let mut right_area = vec![0.0_f32; config.bin_count - 1];
        let mut right_count = vec![0usize; config.bin_count - 1];

        // Iterative build stack of (node_idx, item_start, item_end).
        let mut stack: Vec<(usize, usize, usize)> = vec![(0, 0, item_count)];

        while let Some((node_idx, start, end)) = stack.pop() {
            let count = end - start;
            let mut node_bounds = BvhAabb::EMPTY;
            let mut centroid_bounds = BvhAabb::EMPTY;
            for item in &bvh.items[start..end] {
                node_bounds.grow_aabb(&item.bounds);
                centroid_bounds.grow_point(item.bounds.center());
            }
            bvh.nodes[node_idx].bounds = node_bounds;
            bvh.nodes[node_idx].left_first = start;
            bvh.nodes[node_idx].count = count;

            if count <= config.max_leaf_size {
                continue;
            }

            let parent_area = node_bounds.half_area();
            if parent_area <= 0.0 || !parent_area.is_finite() {
                continue;
            }

            let leaf_cost = config.intersection_cost * count as f32;
            let Some(best) = bvh.find_best_split(
                start,
                end,
                &centroid_bounds,
                parent_area,
                &mut bins,
                &mut left_area,
                &mut left_count,
                &mut right_area,
                &mut right_count,
            ) else {
                continue;
            };

            if best.cost >= leaf_cost {
                continue;
            }

            let mid = bvh.partition(start, end, &best);
            if mid == start || mid == end {
                continue;
            }

            let left_idx = bvh.nodes.len();
            let right_idx = left_idx + 1;
            bvh.nodes
                .push(BvhNode::leaf(BvhAabb::EMPTY, start, mid - start));
            bvh.nodes
                .push(BvhNode::leaf(BvhAabb::EMPTY, mid, end - mid));

            bvh.nodes[node_idx].left_first = left_idx;
            bvh.nodes[node_idx].count = 0;

            stack.push((right_idx, mid, end));
            stack.push((left_idx, start, mid));
        }

        bvh
    }

    /// Returns `true` if the BVH contains no items.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Returns the number of valid items stored in the BVH.
    #[inline]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns the total number of nodes (internal + leaf).
    #[inline]
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Returns the bounding box of the root node, or `None` if the BVH is empty.
    #[inline]
    pub fn root_bounds(&self) -> Option<BvhAabb> {
        self.nodes.first().map(|n| n.bounds)
    }

    /// Returns a slice of all nodes in the flattened tree.
    #[inline]
    pub fn nodes(&self) -> &[BvhNode] {
        &self.nodes
    }

    /// Returns a slice of all stored items in leaf order.
    #[inline]
    pub fn items(&self) -> &[BvhItem] {
        &self.items
    }

    /// Returns the configuration used to build this BVH.
    #[inline]
    pub fn config(&self) -> BvhBuildConfig {
        self.config
    }

    /// Computes the maximum depth of the tree (`0` when empty, `1` for a single leaf root).
    pub fn max_depth(&self) -> usize {
        if self.nodes.is_empty() {
            return 0;
        }
        let mut best = 0usize;
        let mut stack = vec![(0usize, 1usize)];
        while let Some((node_idx, depth)) = stack.pop() {
            if depth > best {
                best = depth;
            }
            let node = self.nodes[node_idx];
            if !node.is_leaf() {
                stack.push((node.left_child(), depth + 1));
                stack.push((node.right_child(), depth + 1));
            }
        }
        best
    }

    /// Evaluates the actual Surface Area Heuristic cost of the built tree.
    pub fn sah_cost(&self) -> f32 {
        let Some(root) = self.nodes.first() else {
            return 0.0;
        };
        let root_area = root.bounds.half_area();
        if root_area <= 0.0 {
            return self.config.intersection_cost * self.items.len() as f32;
        }
        let mut cost = 0.0_f32;
        for node in &self.nodes {
            let weight = node.bounds.half_area() / root_area;
            if node.is_leaf() {
                cost += weight * self.config.intersection_cost * node.count as f32;
            } else {
                cost += weight * self.config.traversal_cost;
            }
        }
        cost
    }

    /// Appends the IDs of all items whose AABBs overlap `query` into `out`.
    pub fn query_aabb(&self, query: &BvhAabb, out: &mut Vec<u32>) {
        if self.nodes.is_empty() || query.is_empty() || !query.is_finite() {
            return;
        }
        let mut stack = Vec::with_capacity(64);
        stack.push(0usize);
        while let Some(node_idx) = stack.pop() {
            let node = self.nodes[node_idx];
            if !node.bounds.intersects_aabb(query) {
                continue;
            }
            if node.is_leaf() {
                let end = node.left_first + node.count;
                for item in &self.items[node.left_first..end] {
                    if item.bounds.intersects_aabb(query) {
                        out.push(item.id);
                    }
                }
            } else {
                stack.push(node.right_child());
                stack.push(node.left_child());
            }
        }
    }

    /// Convenience wrapper around [`query_aabb`](Self::query_aabb) returning a new `Vec`.
    pub fn query_aabb_collect(&self, query: &BvhAabb) -> Vec<u32> {
        let mut out = Vec::new();
        self.query_aabb(query, &mut out);
        out
    }

    /// Appends the IDs of all items whose AABBs contain `point` into `out`.
    pub fn query_point(&self, point: Vec3, out: &mut Vec<u32>) {
        if !point.is_finite() {
            return;
        }
        let query = BvhAabb::from_point(point);
        self.query_aabb(&query, out);
    }

    /// Appends all items whose AABBs are intersected by `ray`, along with their slab entry `t`.
    pub fn query_ray_candidates(&self, ray: &BvhRay, out: &mut Vec<BvhRayHit>) {
        if self.nodes.is_empty() || ray.t_min > ray.t_max {
            return;
        }
        if self.nodes[0]
            .bounds
            .intersect_ray(ray.origin, ray.inv_direction, ray.t_min, ray.t_max)
            .is_none()
        {
            return;
        }
        let mut stack = Vec::with_capacity(64);
        stack.push(0usize);
        while let Some(node_idx) = stack.pop() {
            let node = self.nodes[node_idx];
            if node.is_leaf() {
                let end = node.left_first + node.count;
                for item in &self.items[node.left_first..end] {
                    if let Some(t) = item.bounds.intersect_ray(
                        ray.origin,
                        ray.inv_direction,
                        ray.t_min,
                        ray.t_max,
                    ) {
                        out.push(BvhRayHit {
                            id: item.id,
                            distance: t,
                        });
                    }
                }
            } else {
                let left_idx = node.left_child();
                let right_idx = node.right_child();
                if self.nodes[right_idx]
                    .bounds
                    .intersect_ray(ray.origin, ray.inv_direction, ray.t_min, ray.t_max)
                    .is_some()
                {
                    stack.push(right_idx);
                }
                if self.nodes[left_idx]
                    .bounds
                    .intersect_ray(ray.origin, ray.inv_direction, ray.t_min, ray.t_max)
                    .is_some()
                {
                    stack.push(left_idx);
                }
            }
        }
    }

    /// Finds the closest item AABB intersected by `ray` using front-to-back traversal.
    pub fn query_ray_aabb_closest(&self, ray: &BvhRay) -> Option<BvhRayHit> {
        if self.nodes.is_empty() || ray.t_min > ray.t_max {
            return None;
        }
        let root_t = self.nodes[0].bounds.intersect_ray(
            ray.origin,
            ray.inv_direction,
            ray.t_min,
            ray.t_max,
        )?;
        let mut best: Option<BvhRayHit> = None;
        let mut best_t = ray.t_max;
        let mut stack = Vec::with_capacity(64);
        stack.push((0usize, root_t));

        while let Some((node_idx, node_t)) = stack.pop() {
            if node_t > best_t {
                continue;
            }
            let node = self.nodes[node_idx];
            if node.is_leaf() {
                let end = node.left_first + node.count;
                for item in &self.items[node.left_first..end] {
                    if let Some(t) =
                        item.bounds
                            .intersect_ray(ray.origin, ray.inv_direction, ray.t_min, best_t)
                    {
                        if t < best_t || best.is_none() {
                            best_t = t;
                            best = Some(BvhRayHit {
                                id: item.id,
                                distance: t,
                            });
                        }
                    }
                }
            } else {
                let left_idx = node.left_child();
                let right_idx = node.right_child();
                let t_left = self.nodes[left_idx].bounds.intersect_ray(
                    ray.origin,
                    ray.inv_direction,
                    ray.t_min,
                    best_t,
                );
                let t_right = self.nodes[right_idx].bounds.intersect_ray(
                    ray.origin,
                    ray.inv_direction,
                    ray.t_min,
                    best_t,
                );
                match (t_left, t_right) {
                    (Some(tl), Some(tr)) => {
                        if tl <= tr {
                            stack.push((right_idx, tr));
                            stack.push((left_idx, tl));
                        } else {
                            stack.push((left_idx, tl));
                            stack.push((right_idx, tr));
                        }
                    }
                    (Some(tl), None) => stack.push((left_idx, tl)),
                    (None, Some(tr)) => stack.push((right_idx, tr)),
                    (None, None) => {}
                }
            }
        }
        best
    }

    /// Finds the closest hit using a caller-provided exact item intersection callback.
    ///
    /// The callback receives `(item_id, current_ray)` where `current_ray.t_max` is
    /// tightened to the closest hit found so far. Return `Some(t)` for a valid hit
    /// inside `[current_ray.t_min, current_ray.t_max]`.
    pub fn query_ray_closest<F>(&self, ray: &BvhRay, mut intersect_item: F) -> Option<BvhRayHit>
    where
        F: FnMut(u32, &BvhRay) -> Option<f32>,
    {
        if self.nodes.is_empty() || ray.t_min > ray.t_max {
            return None;
        }
        let root_t = self.nodes[0].bounds.intersect_ray(
            ray.origin,
            ray.inv_direction,
            ray.t_min,
            ray.t_max,
        )?;
        let mut best: Option<BvhRayHit> = None;
        let mut current = *ray;
        let mut stack = Vec::with_capacity(64);
        stack.push((0usize, root_t));

        while let Some((node_idx, node_t)) = stack.pop() {
            if node_t > current.t_max {
                continue;
            }
            let node = self.nodes[node_idx];
            if node.is_leaf() {
                let end = node.left_first + node.count;
                for item in &self.items[node.left_first..end] {
                    if item
                        .bounds
                        .intersect_ray(
                            current.origin,
                            current.inv_direction,
                            current.t_min,
                            current.t_max,
                        )
                        .is_some()
                    {
                        if let Some(t) = intersect_item(item.id, &current) {
                            if t >= current.t_min && t <= current.t_max {
                                current.t_max = t;
                                best = Some(BvhRayHit {
                                    id: item.id,
                                    distance: t,
                                });
                            }
                        }
                    }
                }
            } else {
                let left_idx = node.left_child();
                let right_idx = node.right_child();
                let t_left = self.nodes[left_idx].bounds.intersect_ray(
                    current.origin,
                    current.inv_direction,
                    current.t_min,
                    current.t_max,
                );
                let t_right = self.nodes[right_idx].bounds.intersect_ray(
                    current.origin,
                    current.inv_direction,
                    current.t_min,
                    current.t_max,
                );
                match (t_left, t_right) {
                    (Some(tl), Some(tr)) => {
                        if tl <= tr {
                            stack.push((right_idx, tr));
                            stack.push((left_idx, tl));
                        } else {
                            stack.push((left_idx, tl));
                            stack.push((right_idx, tr));
                        }
                    }
                    (Some(tl), None) => stack.push((left_idx, tl)),
                    (None, Some(tr)) => stack.push((right_idx, tr)),
                    (None, None) => {}
                }
            }
        }
        best
    }

    /// Returns `true` as soon as any item reports a hit via `intersect_item`.
    pub fn query_ray_any<F>(&self, ray: &BvhRay, mut intersect_item: F) -> bool
    where
        F: FnMut(u32, &BvhRay) -> bool,
    {
        if self.nodes.is_empty() || ray.t_min > ray.t_max {
            return false;
        }
        if self.nodes[0]
            .bounds
            .intersect_ray(ray.origin, ray.inv_direction, ray.t_min, ray.t_max)
            .is_none()
        {
            return false;
        }
        let mut stack = Vec::with_capacity(64);
        stack.push(0usize);

        while let Some(node_idx) = stack.pop() {
            let node = self.nodes[node_idx];
            if node.is_leaf() {
                let end = node.left_first + node.count;
                for item in &self.items[node.left_first..end] {
                    if item
                        .bounds
                        .intersect_ray(ray.origin, ray.inv_direction, ray.t_min, ray.t_max)
                        .is_some()
                        && intersect_item(item.id, ray)
                    {
                        return true;
                    }
                }
            } else {
                let left_idx = node.left_child();
                let right_idx = node.right_child();
                if self.nodes[right_idx]
                    .bounds
                    .intersect_ray(ray.origin, ray.inv_direction, ray.t_min, ray.t_max)
                    .is_some()
                {
                    stack.push(right_idx);
                }
                if self.nodes[left_idx]
                    .bounds
                    .intersect_ray(ray.origin, ray.inv_direction, ray.t_min, ray.t_max)
                    .is_some()
                {
                    stack.push(left_idx);
                }
            }
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    fn find_best_split(
        &self,
        start: usize,
        end: usize,
        centroid_bounds: &BvhAabb,
        parent_area: f32,
        bins: &mut [SahBin],
        left_area: &mut [f32],
        left_count: &mut [usize],
        right_area: &mut [f32],
        right_count: &mut [usize],
    ) -> Option<SplitCandidate> {
        let bin_count = bins.len();
        let mut best: Option<SplitCandidate> = None;

        for axis in 0..3 {
            let c_min = centroid_bounds.min[axis];
            let c_max = centroid_bounds.max[axis];
            let c_extent = c_max - c_min;
            if c_extent <= f32::EPSILON || !c_extent.is_finite() {
                continue;
            }

            for bin in bins.iter_mut() {
                *bin = SahBin::default();
            }

            for item in &self.items[start..end] {
                let idx = compute_bin(item.bounds.center()[axis], c_min, c_extent, bin_count);
                bins[idx].count += 1;
                bins[idx].bounds.grow_aabb(&item.bounds);
            }

            let mut l_box = BvhAabb::EMPTY;
            let mut l_sum = 0usize;
            for s in 0..(bin_count - 1) {
                l_box.grow_aabb(&bins[s].bounds);
                l_sum += bins[s].count;
                left_area[s] = l_box.half_area();
                left_count[s] = l_sum;
            }

            let mut r_box = BvhAabb::EMPTY;
            let mut r_sum = 0usize;
            for s in (0..(bin_count - 1)).rev() {
                r_box.grow_aabb(&bins[s + 1].bounds);
                r_sum += bins[s + 1].count;
                right_area[s] = r_box.half_area();
                right_count[s] = r_sum;
            }

            for s in 0..(bin_count - 1) {
                let lc = left_count[s];
                let rc = right_count[s];
                if lc == 0 || rc == 0 {
                    continue;
                }
                let sah = self.config.traversal_cost
                    + self.config.intersection_cost
                        * (lc as f32 * left_area[s] + rc as f32 * right_area[s])
                        / parent_area;
                if best.is_none_or(|b| sah < b.cost) {
                    best = Some(SplitCandidate {
                        axis,
                        split_bin: s,
                        c_min,
                        c_extent,
                        cost: sah,
                    });
                }
            }
        }

        best
    }

    fn partition(&mut self, start: usize, end: usize, split: &SplitCandidate) -> usize {
        let bin_count = self.config.bin_count;
        let mut i = start;
        let mut j = end;
        while i < j {
            let center = self.items[i].bounds.center()[split.axis];
            let bin = compute_bin(center, split.c_min, split.c_extent, bin_count);
            if bin <= split.split_bin {
                i += 1;
            } else {
                j -= 1;
                self.items.swap(i, j);
            }
        }
        i
    }
}

#[inline]
fn compute_bin(value: f32, c_min: f32, c_extent: f32, bin_count: usize) -> usize {
    let norm = (value - c_min) / c_extent;
    let scaled = (norm * bin_count as f32).floor();
    if scaled <= 0.0 {
        0
    } else if scaled >= (bin_count - 1) as f32 {
        bin_count - 1
    } else {
        scaled as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit_box(id: u32, center: Vec3) -> BvhItem {
        BvhItem::new(
            id,
            BvhAabb::from_center_half_extents(center, Vec3::splat(0.5)),
        )
    }

    fn make_grid_items(side: i32, spacing: f32) -> Vec<BvhItem> {
        let mut items = Vec::new();
        let mut id = 0u32;
        for z in 0..side {
            for y in 0..side {
                for x in 0..side {
                    let c = Vec3::new(x as f32 * spacing, y as f32 * spacing, z as f32 * spacing);
                    items.push(unit_box(id, c));
                    id += 1;
                }
            }
        }
        items
    }

    #[test]
    fn empty_and_invalid_items_build_empty_bvh() {
        let empty = Bvh::build(&[]);
        assert!(empty.is_empty());
        assert_eq!(empty.len(), 0);
        assert_eq!(empty.node_count(), 0);
        assert_eq!(empty.max_depth(), 0);
        assert_eq!(empty.root_bounds(), None);
        assert_eq!(empty.sah_cost(), 0.0);

        let query = BvhAabb::from_center_half_extents(Vec3::ZERO, Vec3::ONE);
        assert!(empty.query_aabb_collect(&query).is_empty());
        let ray = BvhRay::new(Vec3::ZERO, Vec3::X, 0.0, 100.0);
        assert_eq!(empty.query_ray_aabb_closest(&ray), None);

        let bad = vec![
            BvhItem::new(1, BvhAabb::EMPTY),
            BvhItem::new(2, BvhAabb::new(Vec3::splat(f32::NAN), Vec3::ONE)),
            BvhItem::new(3, BvhAabb::new(Vec3::NEG_INFINITY, Vec3::ONE)),
        ];
        let bvh = Bvh::build(&bad);
        assert!(bvh.is_empty());
    }

    #[test]
    fn single_item_and_coincident_centroids() {
        let single = Bvh::build(&[unit_box(42, Vec3::new(1.0, 2.0, 3.0))]);
        assert_eq!(single.len(), 1);
        assert_eq!(single.node_count(), 1);
        assert_eq!(single.max_depth(), 1);

        let hits = single.query_aabb_collect(&BvhAabb::from_point(Vec3::new(1.0, 2.0, 3.0)));
        assert_eq!(hits, vec![42]);

        let coincident: Vec<BvhItem> = (0..20).map(|i| unit_box(i, Vec3::ZERO)).collect();
        let bvh = Bvh::build(&coincident);
        assert_eq!(bvh.len(), 20);
        // Identical centroids cannot be split into non-empty halves.
        assert_eq!(bvh.node_count(), 1);
        let mut out = Vec::new();
        bvh.query_point(Vec3::ZERO, &mut out);
        assert_eq!(out.len(), 20);
    }

    #[test]
    fn aabb_normalization_and_empty_operations() {
        let inverted = BvhAabb::new(Vec3::new(3.0, 4.0, 5.0), Vec3::new(-1.0, 2.0, 1.0));
        assert_eq!(inverted.min, Vec3::new(-1.0, 2.0, 1.0));
        assert_eq!(inverted.max, Vec3::new(3.0, 4.0, 5.0));
        assert!((inverted.surface_area() - 64.0).abs() < 1e-5);

        assert!(BvhAabb::EMPTY.is_empty());
        assert_eq!(BvhAabb::EMPTY.half_area(), 0.0);
        assert!(!BvhAabb::EMPTY.intersects_aabb(&inverted));
        assert!(!BvhAabb::EMPTY.contains_point(Vec3::ZERO));
        assert_eq!(BvhAabb::EMPTY.union(&inverted), inverted);
    }

    #[test]
    fn aabb_overlap_matches_bruteforce_on_grid() {
        let items = make_grid_items(5, 2.0);
        let bvh = Bvh::build(&items);
        assert!(bvh.node_count() > 1);
        assert!(bvh.max_depth() > 1);
        assert!(bvh.sah_cost() > 0.0);

        let queries = [
            BvhAabb::new(Vec3::new(-1.0, -1.0, -1.0), Vec3::new(3.0, 3.0, 3.0)),
            BvhAabb::new(Vec3::new(2.5, 2.5, 2.5), Vec3::new(6.5, 6.5, 6.5)),
            BvhAabb::new(Vec3::new(20.0, 20.0, 20.0), Vec3::new(25.0, 25.0, 25.0)),
            BvhAabb::from_point(Vec3::new(4.0, 4.0, 4.0)),
        ];

        for q in &queries {
            let mut got = bvh.query_aabb_collect(q);
            got.sort_unstable();

            let mut expected: Vec<u32> = items
                .iter()
                .filter(|item| item.bounds.intersects_aabb(q))
                .map(|item| item.id)
                .collect();
            expected.sort_unstable();

            assert_eq!(got, expected);
        }
    }

    #[test]
    fn ray_slab_handles_axis_aligned_and_inside_origin() {
        let box_aabb = BvhAabb::new(Vec3::new(-1.0, -1.0, -1.0), Vec3::new(1.0, 1.0, 1.0));

        // Axis-aligned ray directly along +X (inv_dir has inf on Y and Z).
        let ray = BvhRay::new(Vec3::new(-5.0, 0.0, 0.0), Vec3::X, 0.0, 100.0);
        assert_eq!(
            box_aabb.intersect_ray(ray.origin, ray.inv_direction, ray.t_min, ray.t_max),
            Some(4.0)
        );

        // Parallel ray outside Y slab misses.
        let miss = BvhRay::new(Vec3::new(-5.0, 2.0, 0.0), Vec3::X, 0.0, 100.0);
        assert_eq!(
            box_aabb.intersect_ray(miss.origin, miss.inv_direction, miss.t_min, miss.t_max),
            None
        );

        // Ray starting inside box returns t_min.
        let inside = BvhRay::new(Vec3::ZERO, Vec3::Z, 0.25, 10.0);
        assert_eq!(
            box_aabb.intersect_ray(
                inside.origin,
                inside.inv_direction,
                inside.t_min,
                inside.t_max
            ),
            Some(0.25)
        );

        // Ray lying exactly on a face boundary hits cleanly.
        let edge = BvhRay::new(Vec3::new(-5.0, 1.0, 0.0), Vec3::X, 0.0, 100.0);
        assert_eq!(
            box_aabb.intersect_ray(edge.origin, edge.inv_direction, edge.t_min, edge.t_max),
            Some(4.0)
        );
    }

    #[test]
    fn ray_queries_match_bruteforce_closest_and_any() {
        let items = make_grid_items(5, 2.0);
        let bvh = Bvh::build(&items);

        let ray = BvhRay::new(
            Vec3::new(-4.0, 4.0, 4.0),
            Vec3::new(1.0, 0.0, 0.0),
            0.0,
            100.0,
        );

        let mut candidates = Vec::new();
        bvh.query_ray_candidates(&ray, &mut candidates);
        assert_eq!(candidates.len(), 5);

        let mut expected_ids: Vec<u32> = items
            .iter()
            .filter(|i| {
                i.bounds
                    .intersect_ray(ray.origin, ray.inv_direction, ray.t_min, ray.t_max)
                    .is_some()
            })
            .map(|i| i.id)
            .collect();
        expected_ids.sort_unstable();
        let mut got_ids: Vec<u32> = candidates.iter().map(|h| h.id).collect();
        got_ids.sort_unstable();
        assert_eq!(got_ids, expected_ids);

        let closest_aabb = bvh.query_ray_aabb_closest(&ray).unwrap();
        assert!((closest_aabb.distance - 3.5).abs() < 1e-5);
        assert_eq!(closest_aabb.id, expected_ids[0]);

        // Custom exact callback matching a sphere inside each unit box.
        let items_by_id: std::collections::HashMap<u32, Vec3> =
            items.iter().map(|i| (i.id, i.bounds.center())).collect();
        let closest_exact = bvh.query_ray_closest(&ray, |id, r| {
            let c = items_by_id[&id];
            let oc = r.origin - c;
            let b = oc.dot(r.direction);
            let disc = b * b - (oc.length_squared() - 0.25);
            if disc < 0.0 {
                return None;
            }
            let t = -b - disc.sqrt();
            (t >= r.t_min && t <= r.t_max).then_some(t)
        });
        let hit = closest_exact.unwrap();
        assert_eq!(hit.id, expected_ids[0]);
        assert!((hit.distance - 3.5).abs() < 1e-5);

        // Short ray stops before hitting the first box.
        let short_ray = BvhRay::new(Vec3::new(-4.0, 4.0, 4.0), Vec3::X, 0.0, 2.0);
        assert!(!bvh.query_ray_any(&short_ray, |_id, _r| true));
        assert!(bvh.query_ray_any(&ray, |id, _r| id == expected_ids[2]));
        assert!(!bvh.query_ray_any(&ray, |id, _r| id == 9999));
    }

    #[test]
    fn custom_config_clamps_minimums_and_splits_deeply() {
        let items = make_grid_items(4, 3.0);
        let cfg = BvhBuildConfig {
            bin_count: 1,     // clamped to 2
            max_leaf_size: 0, // clamped to 1
            traversal_cost: 0.5,
            intersection_cost: 2.0,
        };
        let bvh = Bvh::build_with_config(&items, cfg);
        assert_eq!(bvh.config().bin_count, 2);
        assert_eq!(bvh.config().max_leaf_size, 1);
        assert_eq!(bvh.len(), items.len());
        assert!(bvh.node_count() > items.len());

        // Every leaf should contain only items from the input and union to root bounds.
        let mut seen = Vec::new();
        for node in bvh.nodes() {
            if node.is_leaf() {
                let start = node.first_prim();
                for item in &bvh.items()[start..start + node.prim_count()] {
                    assert!(node.bounds.intersects_aabb(&item.bounds));
                    seen.push(item.id);
                }
            }
        }
        seen.sort_unstable();
        let expected: Vec<u32> = (0..items.len() as u32).collect();
        assert_eq!(seen, expected);
    }

    #[test]
    fn sah_splits_well_separated_clusters() {
        let mut items = Vec::new();
        for i in 0..8 {
            items.push(unit_box(i, Vec3::new(i as f32 * 0.2, 0.0, 0.0)));
        }
        for i in 0..8 {
            items.push(unit_box(
                100 + i,
                Vec3::new(1000.0 + i as f32 * 0.2, 0.0, 0.0),
            ));
        }
        let bvh = Bvh::build(&items);
        let root = bvh.nodes()[0];
        assert!(!root.is_leaf());
        let left = bvh.nodes()[root.left_child()];
        let right = bvh.nodes()[root.right_child()];
        // The two distant clusters should be separated immediately at the root.
        assert!(!left.bounds.intersects_aabb(&right.bounds));
    }
}
