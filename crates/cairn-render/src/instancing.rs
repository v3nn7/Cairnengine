//! Instance batch builder with material/mesh sort key packing and frustum-culled
//! compact output.
//!
//! # Sort Key Bit Layout (`u64`)
//!
//! ```text
//! bits 62..=63 ( 2 bits) : RenderQueue  (Opaque = 0, AlphaTest = 1, Transparent = 2, Overlay = 3)
//! bits 42..=61 (20 bits) : material_id  (0..=1_048_575)
//! bits 22..=41 (20 bits) : mesh_id      (0..=1_048_575)
//! bits 16..=21 ( 6 bits) : lod          (0..=63)
//! bits  0..=15 (16 bits) : depth_key    (0..=65_535; front-to-back for opaque, back-to-front for transparent)
//! ```
//!
//! Because `(queue, material_id, mesh_id, lod)` occupy the upper 48 bits, sorting
//! by [`SortKey`] guarantees that all instances eligible for the same instanced
//! draw call are strictly contiguous while remaining ordered by depth inside each
//! batch.

use glam::{Mat4, Vec3, Vec4};
use serde::{Deserialize, Serialize};

/// Maximum packable material identifier (20 bits).
pub const MAX_MATERIAL_ID: u32 = (1 << 20) - 1;
/// Maximum packable mesh identifier (20 bits).
pub const MAX_MESH_ID: u32 = (1 << 20) - 1;
/// Maximum packable LOD level (6 bits).
pub const MAX_LOD: u8 = (1 << 6) - 1;
/// Maximum packable quantized depth key (16 bits).
pub const MAX_DEPTH_KEY: u16 = u16::MAX;

const QUEUE_SHIFT: u32 = 62;
const QUEUE_MASK: u64 = 0b11;

const MATERIAL_SHIFT: u32 = 42;
const MATERIAL_MASK: u64 = (1 << 20) - 1;

const MESH_SHIFT: u32 = 22;
const MESH_MASK: u64 = (1 << 20) - 1;

const LOD_SHIFT: u32 = 16;
const LOD_MASK: u64 = (1 << 6) - 1;

const DEPTH_MASK: u64 = 0xFFFF;

/// Coarse rendering queue ordered from earliest to latest pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum RenderQueue {
    /// Fully opaque geometry (sorted front-to-back within each batch).
    Opaque = 0,
    /// Alpha-tested / cutout geometry (sorted front-to-back within each batch).
    AlphaTest = 1,
    /// Alpha-blended transparent geometry (sorted back-to-front within each batch).
    Transparent = 2,
    /// UI / debug / overlay geometry (sorted back-to-front within each batch).
    Overlay = 3,
}

impl RenderQueue {
    /// Returns the 2-bit numeric code used inside [`SortKey`].
    #[must_use]
    pub const fn bits(self) -> u64 {
        self as u64
    }

    /// Reconstructs a [`RenderQueue`] from its 2-bit code.
    #[must_use]
    pub const fn from_bits(bits: u64) -> Self {
        match bits & QUEUE_MASK {
            0 => Self::Opaque,
            1 => Self::AlphaTest,
            2 => Self::Transparent,
            _ => Self::Overlay,
        }
    }

    /// Returns `true` if instances in this queue sort back-to-front by default.
    #[must_use]
    pub const fn is_back_to_front(self) -> bool {
        matches!(self, Self::Transparent | Self::Overlay)
    }
}

/// Bit-packed 64-bit sort key combining queue, material, mesh, LOD, and depth.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(transparent)]
pub struct SortKey(pub u64);

impl SortKey {
    /// Packs queue, material ID, mesh ID, LOD, and quantized depth key.
    ///
    /// Out-of-range fields are clamped to their maximum representable values so
    /// high identifiers never silently wrap around to low slots.
    #[must_use]
    pub const fn pack(
        queue: RenderQueue,
        material_id: u32,
        mesh_id: u32,
        lod: u8,
        depth_key: u16,
    ) -> Self {
        let mat = if material_id > MAX_MATERIAL_ID {
            MAX_MATERIAL_ID
        } else {
            material_id
        } as u64;
        let mesh = if mesh_id > MAX_MESH_ID {
            MAX_MESH_ID
        } else {
            mesh_id
        } as u64;
        let lod_clamped = if lod > MAX_LOD { MAX_LOD } else { lod } as u64;

        let raw = (queue.bits() << QUEUE_SHIFT)
            | (mat << MATERIAL_SHIFT)
            | (mesh << MESH_SHIFT)
            | (lod_clamped << LOD_SHIFT)
            | (depth_key as u64);
        Self(raw)
    }

    /// Packs a sort key by quantizing `depth` according to the queue's natural order.
    #[must_use]
    pub fn pack_for_queue(
        queue: RenderQueue,
        material_id: u32,
        mesh_id: u32,
        lod: u8,
        depth: f32,
        max_depth: f32,
    ) -> Self {
        let depth_key = quantize_depth(depth, max_depth, queue.is_back_to_front());
        Self::pack(queue, material_id, mesh_id, lod, depth_key)
    }

    /// Returns the raw packed `u64` value.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Extracts the [`RenderQueue`].
    #[must_use]
    pub const fn queue(self) -> RenderQueue {
        RenderQueue::from_bits(self.0 >> QUEUE_SHIFT)
    }

    /// Extracts the 20-bit material identifier.
    #[must_use]
    pub const fn material_id(self) -> u32 {
        ((self.0 >> MATERIAL_SHIFT) & MATERIAL_MASK) as u32
    }

    /// Extracts the 20-bit mesh identifier.
    #[must_use]
    pub const fn mesh_id(self) -> u32 {
        ((self.0 >> MESH_SHIFT) & MESH_MASK) as u32
    }

    /// Extracts the 6-bit LOD index.
    #[must_use]
    pub const fn lod(self) -> u8 {
        ((self.0 >> LOD_SHIFT) & LOD_MASK) as u8
    }

    /// Extracts the 16-bit quantized depth key.
    #[must_use]
    pub const fn depth_key(self) -> u16 {
        (self.0 & DEPTH_MASK) as u16
    }
}

/// Quantizes a view-space or camera distance into a 16-bit sort value.
///
/// When `back_to_front` is `false`, smaller distances map to smaller keys.
/// When `back_to_front` is `true`, larger distances map to smaller keys.
/// Non-finite values are mapped to the farthest bucket (`0` for back-to-front,
/// `u16::MAX` for front-to-back).
#[must_use]
pub fn quantize_depth(distance: f32, max_distance: f32, back_to_front: bool) -> u16 {
    if !distance.is_finite() || !max_distance.is_finite() || max_distance <= 0.0 {
        return if back_to_front { 0 } else { MAX_DEPTH_KEY };
    }
    let normalized = (distance / max_distance).clamp(0.0, 1.0);
    let q = (normalized * (MAX_DEPTH_KEY as f32)).round() as u16;
    if back_to_front { MAX_DEPTH_KEY - q } else { q }
}

/// A normalized half-space plane `dot(normal, p) + d >= 0` defining the inside
/// of a culling frustum.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FrustumPlane {
    pub normal: Vec3,
    pub d: f32,
}

impl FrustumPlane {
    /// Creates a normalized plane from a normal vector and offset.
    ///
    /// If `normal` is zero-length or non-finite, returns a degenerate plane that
    /// accepts all points (`normal = Vec3::ZERO, d = 0.0`).
    #[must_use]
    pub fn new(normal: Vec3, d: f32) -> Self {
        let len = normal.length();
        if !len.is_finite() || len <= f32::EPSILON {
            return Self {
                normal: Vec3::ZERO,
                d: 0.0,
            };
        }
        let inv = 1.0 / len;
        Self {
            normal: normal * inv,
            d: d * inv,
        }
    }

    /// Creates a normalized plane from a packed `Vec4(nx, ny, nz, d)`.
    #[must_use]
    pub fn from_vec4(v: Vec4) -> Self {
        Self::new(v.truncate(), v.w)
    }

    /// Evaluates the signed distance from the plane to `point`.
    #[must_use]
    pub fn signed_distance(&self, point: Vec3) -> f32 {
        self.normal.dot(point) + self.d
    }
}

/// Six-plane view frustum for CPU-side instance culling.
///
/// Planes are ordered `[left, right, bottom, top, near, far]` with inward-pointing
/// normals using wgpu/D3D clip-space depth `[0, 1]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CullingFrustum {
    pub planes: [FrustumPlane; 6],
}

impl CullingFrustum {
    /// Constructs a frustum directly from six inward-pointing planes.
    #[must_use]
    pub const fn from_planes(planes: [FrustumPlane; 6]) -> Self {
        Self { planes }
    }

    /// Extracts six inward-pointing frustum planes from a view-projection matrix
    /// following the Gribb-Hartmann method for `[0, 1]` clip-space depth (wgpu/D3D).
    #[must_use]
    pub fn from_view_proj(view_proj: Mat4) -> Self {
        let row0 = view_proj.row(0);
        let row1 = view_proj.row(1);
        let row2 = view_proj.row(2);
        let row3 = view_proj.row(3);

        Self {
            planes: [
                FrustumPlane::from_vec4(row3 + row0), // Left:   x + w >= 0
                FrustumPlane::from_vec4(row3 - row0), // Right:  w - x >= 0
                FrustumPlane::from_vec4(row3 + row1), // Bottom: y + w >= 0
                FrustumPlane::from_vec4(row3 - row1), // Top:    w - y >= 0
                FrustumPlane::from_vec4(row2),        // Near:   z >= 0
                FrustumPlane::from_vec4(row3 - row2), // Far:    w - z >= 0
            ],
        }
    }

    /// Returns `true` if `point` lies inside or on the boundary of all six planes.
    #[must_use]
    pub fn contains_point(&self, point: Vec3) -> bool {
        if !point.is_finite() {
            return false;
        }
        self.planes.iter().all(|p| p.signed_distance(point) >= 0.0)
    }

    /// Returns `true` if a sphere intersects or lies inside the frustum.
    ///
    /// Negative radii are clamped to `0.0`. Non-finite centers are culled.
    #[must_use]
    pub fn intersects_sphere(&self, center: Vec3, radius: f32) -> bool {
        if !center.is_finite() || radius.is_nan() {
            return false;
        }
        let r = radius.max(0.0);
        self.planes.iter().all(|p| p.signed_distance(center) >= -r)
    }

    /// Returns `true` if an axis-aligned bounding box intersects or lies inside the frustum.
    #[must_use]
    pub fn intersects_aabb(&self, min: Vec3, max: Vec3) -> bool {
        if !min.is_finite() || !max.is_finite() {
            return false;
        }
        let lo = min.min(max);
        let hi = min.max(max);

        for plane in &self.planes {
            let positive_vertex = Vec3::new(
                if plane.normal.x >= 0.0 { hi.x } else { lo.x },
                if plane.normal.y >= 0.0 { hi.y } else { lo.y },
                if plane.normal.z >= 0.0 { hi.z } else { lo.z },
            );
            if plane.signed_distance(positive_vertex) < 0.0 {
                return false;
            }
        }
        true
    }
}

/// Bounding volume attached to an instance for optional frustum culling.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum InstanceBounds {
    /// World-space bounding sphere.
    Sphere { center: Vec3, radius: f32 },
    /// World-space axis-aligned bounding box.
    Aabb { min: Vec3, max: Vec3 },
    /// Bypass culling and always emit this instance.
    AlwaysVisible,
}

impl InstanceBounds {
    /// Creates a bounding sphere.
    #[must_use]
    pub const fn sphere(center: Vec3, radius: f32) -> Self {
        Self::Sphere { center, radius }
    }

    /// Creates an axis-aligned bounding box.
    #[must_use]
    pub const fn aabb(min: Vec3, max: Vec3) -> Self {
        Self::Aabb { min, max }
    }

    /// Tests whether this bounding volume is visible inside `frustum`.
    #[must_use]
    pub fn is_visible(&self, frustum: &CullingFrustum) -> bool {
        match *self {
            Self::Sphere { center, radius } => frustum.intersects_sphere(center, radius),
            Self::Aabb { min, max } => frustum.intersects_aabb(min, max),
            Self::AlwaysVisible => true,
        }
    }
}

/// Key identifying a single coalesced instanced draw batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct BatchKey {
    pub queue: RenderQueue,
    pub material_id: u32,
    pub mesh_id: u32,
    pub lod: u8,
}

impl BatchKey {
    /// Creates a new batch key with identifiers clamped to packable bit widths.
    #[must_use]
    pub const fn new(queue: RenderQueue, material_id: u32, mesh_id: u32, lod: u8) -> Self {
        Self {
            queue,
            material_id: if material_id > MAX_MATERIAL_ID {
                MAX_MATERIAL_ID
            } else {
                material_id
            },
            mesh_id: if mesh_id > MAX_MESH_ID {
                MAX_MESH_ID
            } else {
                mesh_id
            },
            lod: if lod > MAX_LOD { MAX_LOD } else { lod },
        }
    }
}

/// An unbatched instance submission consumed by [`InstanceBatchBuilder`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct InstanceInput<T = Mat4> {
    pub queue: RenderQueue,
    pub material_id: u32,
    pub mesh_id: u32,
    pub lod: u8,
    pub depth: f32,
    pub bounds: InstanceBounds,
    pub data: T,
}

impl<T> InstanceInput<T> {
    /// Creates a new instance submission.
    #[must_use]
    pub const fn new(
        queue: RenderQueue,
        material_id: u32,
        mesh_id: u32,
        lod: u8,
        depth: f32,
        bounds: InstanceBounds,
        data: T,
    ) -> Self {
        Self {
            queue,
            material_id,
            mesh_id,
            lod,
            depth,
            bounds,
            data,
        }
    }
}

/// Contiguous draw batch descriptor pointing into [`CompactedInstances::instances`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceBatch {
    pub key: BatchKey,
    pub sort_key: SortKey,
    pub first_instance: u32,
    pub instance_count: u32,
}

/// Compact, sorted, optionally frustum-culled output produced by [`InstanceBatchBuilder`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompactedInstances<T = Mat4> {
    /// Tightly packed per-instance payloads grouped by [`InstanceBatch`].
    pub instances: Vec<T>,
    /// Draw-call batch descriptors in final submission order.
    pub batches: Vec<InstanceBatch>,
    /// Number of instances submitted before culling.
    pub total_submitted: usize,
    /// Number of instances rejected by frustum culling.
    pub culled_count: usize,
}

impl<T> Default for CompactedInstances<T> {
    fn default() -> Self {
        Self {
            instances: Vec::new(),
            batches: Vec::new(),
            total_submitted: 0,
            culled_count: 0,
        }
    }
}

impl<T> CompactedInstances<T> {
    /// Creates an empty compacted output buffer.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Clears all output data while preserving heap allocations.
    pub fn clear(&mut self) {
        self.instances.clear();
        self.batches.clear();
        self.total_submitted = 0;
        self.culled_count = 0;
    }

    /// Returns the number of surviving visible instances.
    #[must_use]
    pub fn visible_count(&self) -> usize {
        self.instances.len()
    }

    /// Returns the number of coalesced draw batches.
    #[must_use]
    pub fn batch_count(&self) -> usize {
        self.batches.len()
    }

    /// Returns `true` if no visible instances remain.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }

    /// Returns the contiguous slice of instance payloads belonging to `batch`.
    #[must_use]
    pub fn batch_slice(&self, batch: &InstanceBatch) -> &[T] {
        let start = batch.first_instance as usize;
        let end = start.saturating_add(batch.instance_count as usize);
        &self.instances[start..end]
    }

    /// Returns the draw-call reduction ratio in `[0.0, 1.0]`.
    ///
    /// For example, 100 instances merged into 4 batches yields `0.96`.
    #[must_use]
    pub fn draw_call_reduction_ratio(&self) -> f32 {
        let visible = self.visible_count();
        if visible == 0 {
            return 0.0;
        }
        1.0 - (self.batch_count() as f32 / visible as f32)
    }
}

/// Accumulates instance submissions, optionally frustum-culls them, sorts by
/// [`SortKey`], and emits compact coalesced draw batches.
#[derive(Debug, Clone)]
pub struct InstanceBatchBuilder<T = Mat4> {
    inputs: Vec<InstanceInput<T>>,
    max_depth: f32,
}

impl<T> Default for InstanceBatchBuilder<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> InstanceBatchBuilder<T> {
    /// Default far depth distance used for [`quantize_depth`].
    pub const DEFAULT_MAX_DEPTH: f32 = 1000.0;

    /// Creates a new empty builder with [`Self::DEFAULT_MAX_DEPTH`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            inputs: Vec::new(),
            max_depth: Self::DEFAULT_MAX_DEPTH,
        }
    }

    /// Creates a new empty builder with preallocated capacity.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            inputs: Vec::with_capacity(capacity),
            max_depth: Self::DEFAULT_MAX_DEPTH,
        }
    }

    /// Sets the maximum depth distance used to quantize instance depths.
    #[must_use]
    pub fn with_max_depth(mut self, max_depth: f32) -> Self {
        self.max_depth = if max_depth.is_finite() && max_depth > 0.0 {
            max_depth
        } else {
            Self::DEFAULT_MAX_DEPTH
        };
        self
    }

    /// Returns the configured maximum depth distance.
    #[must_use]
    pub const fn max_depth(&self) -> f32 {
        self.max_depth
    }

    /// Clears all queued submissions while retaining capacity for reuse.
    pub fn clear(&mut self) {
        self.inputs.clear();
    }

    /// Returns the number of queued instance submissions.
    #[must_use]
    pub fn len(&self) -> usize {
        self.inputs.len()
    }

    /// Returns `true` if no instances are currently queued.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.inputs.is_empty()
    }

    /// Queues a single instance submission.
    pub fn push(&mut self, input: InstanceInput<T>) {
        self.inputs.push(input);
    }

    /// Queues multiple instance submissions from an iterator.
    pub fn extend<I>(&mut self, iter: I)
    where
        I: IntoIterator<Item = InstanceInput<T>>,
    {
        self.inputs.extend(iter);
    }

    /// Builds sorted, coalesced batches without frustum culling.
    #[must_use]
    pub fn build(&self) -> CompactedInstances<T>
    where
        T: Clone,
    {
        let mut out = CompactedInstances::new();
        self.build_into(None, &mut out);
        out
    }

    /// Builds sorted, frustum-culled, coalesced batches.
    #[must_use]
    pub fn build_culled(&self, frustum: &CullingFrustum) -> CompactedInstances<T>
    where
        T: Clone,
    {
        let mut out = CompactedInstances::new();
        self.build_into(Some(frustum), &mut out);
        out
    }

    /// Builds into a caller-provided [`CompactedInstances`] buffer to reuse allocations.
    pub fn build_into(&self, frustum: Option<&CullingFrustum>, out: &mut CompactedInstances<T>)
    where
        T: Clone,
    {
        out.clear();
        out.total_submitted = self.inputs.len();

        let mut visible: Vec<(SortKey, BatchKey, usize)> = Vec::with_capacity(self.inputs.len());
        for (idx, input) in self.inputs.iter().enumerate() {
            let keep = match frustum {
                Some(f) => input.bounds.is_visible(f),
                None => true,
            };
            if !keep {
                out.culled_count += 1;
                continue;
            }
            let batch_key = BatchKey::new(input.queue, input.material_id, input.mesh_id, input.lod);
            let sort_key = SortKey::pack_for_queue(
                batch_key.queue,
                batch_key.material_id,
                batch_key.mesh_id,
                batch_key.lod,
                input.depth,
                self.max_depth,
            );
            visible.push((sort_key, batch_key, idx));
        }

        if visible.is_empty() {
            return;
        }

        // Stable sort preserves submission order for identical sort keys.
        visible.sort_by_key(|entry| entry.0);

        out.instances.reserve(visible.len());

        let mut current_key: Option<BatchKey> = None;
        for (sort_key, batch_key, input_idx) in visible {
            let compact_index = out.instances.len() as u32;
            out.instances.push(self.inputs[input_idx].data.clone());

            match current_key {
                Some(k) if k == batch_key => {
                    if let Some(last_batch) = out.batches.last_mut() {
                        last_batch.instance_count += 1;
                    }
                }
                _ => {
                    out.batches.push(InstanceBatch {
                        key: batch_key,
                        sort_key,
                        first_instance: compact_index,
                        instance_count: 1,
                    });
                    current_key = Some(batch_key);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_frustum() -> CullingFrustum {
        let view = Mat4::look_at_rh(Vec3::ZERO, -Vec3::Z, Vec3::Y);
        let proj = Mat4::perspective_rh(std::f32::consts::FRAC_PI_2, 1.0, 1.0, 100.0);
        CullingFrustum::from_view_proj(proj * view)
    }

    #[test]
    fn sort_key_round_trips_and_clamps_fields() {
        let key = SortKey::pack(RenderQueue::AlphaTest, 42, 1337, 5, 12345);
        assert_eq!(key.queue(), RenderQueue::AlphaTest);
        assert_eq!(key.material_id(), 42);
        assert_eq!(key.mesh_id(), 1337);
        assert_eq!(key.lod(), 5);
        assert_eq!(key.depth_key(), 12345);

        let clamped = SortKey::pack(RenderQueue::Overlay, u32::MAX, u32::MAX, u8::MAX, u16::MAX);
        assert_eq!(clamped.queue(), RenderQueue::Overlay);
        assert_eq!(clamped.material_id(), MAX_MATERIAL_ID);
        assert_eq!(clamped.mesh_id(), MAX_MESH_ID);
        assert_eq!(clamped.lod(), MAX_LOD);
        assert_eq!(clamped.depth_key(), MAX_DEPTH_KEY);
    }

    #[test]
    fn sort_key_ordering_groups_queue_material_mesh_lod_then_depth() {
        let opaque_near = SortKey::pack(RenderQueue::Opaque, 1, 10, 0, 100);
        let opaque_far = SortKey::pack(RenderQueue::Opaque, 1, 10, 0, 200);
        let opaque_lod1 = SortKey::pack(RenderQueue::Opaque, 1, 10, 1, 50);
        let opaque_mesh2 = SortKey::pack(RenderQueue::Opaque, 1, 20, 0, 1);
        let opaque_mat2 = SortKey::pack(RenderQueue::Opaque, 2, 1, 0, 1);
        let transparent = SortKey::pack(RenderQueue::Transparent, 0, 0, 0, 0);

        let mut keys = [
            transparent,
            opaque_mat2,
            opaque_mesh2,
            opaque_lod1,
            opaque_far,
            opaque_near,
        ];
        keys.sort();

        assert_eq!(
            keys,
            [
                opaque_near,
                opaque_far,
                opaque_lod1,
                opaque_mesh2,
                opaque_mat2,
                transparent,
            ]
        );
    }

    #[test]
    fn quantize_depth_handles_edges_and_direction() {
        assert_eq!(quantize_depth(0.0, 100.0, false), 0);
        assert_eq!(quantize_depth(100.0, 100.0, false), MAX_DEPTH_KEY);
        assert_eq!(quantize_depth(-5.0, 100.0, false), 0);
        assert_eq!(quantize_depth(500.0, 100.0, false), MAX_DEPTH_KEY);

        assert_eq!(quantize_depth(0.0, 100.0, true), MAX_DEPTH_KEY);
        assert_eq!(quantize_depth(100.0, 100.0, true), 0);

        // Non-finite inputs safely map to farthest bucket.
        assert_eq!(quantize_depth(f32::NAN, 100.0, false), MAX_DEPTH_KEY);
        assert_eq!(quantize_depth(f32::INFINITY, 100.0, true), 0);
        assert_eq!(quantize_depth(10.0, 0.0, false), MAX_DEPTH_KEY);
        assert_eq!(quantize_depth(10.0, -1.0, true), 0);
    }

    #[test]
    fn frustum_culls_points_spheres_and_aabbs() {
        let frustum = test_frustum();

        // Inside view volume (looking down -Z, near=1, far=100, fov=90deg).
        assert!(frustum.contains_point(Vec3::new(0.0, 0.0, -10.0)));
        assert!(!frustum.contains_point(Vec3::new(0.0, 0.0, 5.0))); // behind camera
        assert!(!frustum.contains_point(Vec3::new(0.0, 0.0, -0.5))); // before near
        assert!(!frustum.contains_point(Vec3::new(0.0, 0.0, -150.0))); // beyond far
        assert!(!frustum.contains_point(Vec3::new(50.0, 0.0, -10.0))); // outside right
        assert!(!frustum.contains_point(Vec3::new(f32::NAN, 0.0, -10.0)));

        // Sphere straddling near plane is kept; sphere well behind is culled.
        assert!(frustum.intersects_sphere(Vec3::new(0.0, 0.0, -0.5), 1.0));
        assert!(!frustum.intersects_sphere(Vec3::new(0.0, 0.0, 2.0), 1.0));
        assert!(!frustum.intersects_sphere(Vec3::new(0.0, 0.0, -10.0), f32::NAN));
        assert!(frustum.intersects_sphere(Vec3::new(0.0, 0.0, -10.0), -3.0));

        // AABB tests including reversed min/max corners.
        assert!(frustum.intersects_aabb(Vec3::new(-1.0, -1.0, -12.0), Vec3::new(1.0, 1.0, -8.0)));
        assert!(frustum.intersects_aabb(Vec3::new(1.0, 1.0, -8.0), Vec3::new(-1.0, -1.0, -12.0)));
        assert!(!frustum.intersects_aabb(Vec3::new(30.0, -1.0, -12.0), Vec3::new(40.0, 1.0, -8.0)));
        assert!(!frustum.intersects_aabb(Vec3::new(f32::INFINITY, 0.0, -10.0), Vec3::ZERO));
    }

    #[test]
    fn batch_builder_compacts_sorts_and_culls() {
        let frustum = test_frustum();
        let mut builder = InstanceBatchBuilder::new().with_max_depth(100.0);

        // Two opaque instances of same (mat=1, mesh=2, lod=0) submitted far then near.
        builder.push(InstanceInput::new(
            RenderQueue::Opaque,
            1,
            2,
            0,
            50.0,
            InstanceBounds::sphere(Vec3::new(0.0, 0.0, -50.0), 1.0),
            "opaque-far",
        ));
        // Culled instance behind camera.
        builder.push(InstanceInput::new(
            RenderQueue::Opaque,
            1,
            2,
            0,
            5.0,
            InstanceBounds::sphere(Vec3::new(0.0, 0.0, 20.0), 1.0),
            "culled",
        ));
        // Near opaque instance of same batch.
        builder.push(InstanceInput::new(
            RenderQueue::Opaque,
            1,
            2,
            0,
            10.0,
            InstanceBounds::aabb(Vec3::new(-1.0, -1.0, -11.0), Vec3::new(1.0, 1.0, -9.0)),
            "opaque-near",
        ));
        // Two transparent instances submitted near then far; should sort back-to-front.
        builder.push(InstanceInput::new(
            RenderQueue::Transparent,
            1,
            2,
            0,
            12.0,
            InstanceBounds::sphere(Vec3::new(0.0, 0.0, -12.0), 1.0),
            "trans-near",
        ));
        builder.push(InstanceInput::new(
            RenderQueue::Transparent,
            1,
            2,
            0,
            80.0,
            InstanceBounds::AlwaysVisible,
            "trans-far",
        ));
        // Different material creates a separate opaque batch.
        builder.push(InstanceInput::new(
            RenderQueue::Opaque,
            5,
            2,
            0,
            20.0,
            InstanceBounds::sphere(Vec3::new(0.0, 0.0, -20.0), 1.0),
            "opaque-mat5",
        ));

        let out = builder.build_culled(&frustum);
        assert_eq!(out.total_submitted, 6);
        assert_eq!(out.culled_count, 1);
        assert_eq!(out.visible_count(), 5);
        assert_eq!(out.batch_count(), 3);

        // Batch 0: Opaque mat=1 mesh=2 lod=0, sorted front-to-back.
        assert_eq!(
            out.batches[0].key,
            BatchKey::new(RenderQueue::Opaque, 1, 2, 0)
        );
        assert_eq!(
            out.batch_slice(&out.batches[0]),
            &["opaque-near", "opaque-far"]
        );

        // Batch 1: Opaque mat=5 mesh=2 lod=0.
        assert_eq!(
            out.batches[1].key,
            BatchKey::new(RenderQueue::Opaque, 5, 2, 0)
        );
        assert_eq!(out.batch_slice(&out.batches[1]), &["opaque-mat5"]);

        // Batch 2: Transparent mat=1 mesh=2 lod=0, sorted back-to-front.
        assert_eq!(
            out.batches[2].key,
            BatchKey::new(RenderQueue::Transparent, 1, 2, 0)
        );
        assert_eq!(
            out.batch_slice(&out.batches[2]),
            &["trans-far", "trans-near"]
        );

        assert!((out.draw_call_reduction_ratio() - 0.4).abs() < 1e-5);
    }

    #[test]
    fn empty_and_fully_culled_builds_return_empty_output() {
        let builder: InstanceBatchBuilder<Mat4> = InstanceBatchBuilder::new();
        let empty = builder.build();
        assert!(empty.is_empty());
        assert_eq!(empty.total_submitted, 0);
        assert_eq!(empty.culled_count, 0);
        assert_eq!(empty.batch_count(), 0);
        assert_eq!(empty.draw_call_reduction_ratio(), 0.0);

        let frustum = test_frustum();
        let mut culled_builder = InstanceBatchBuilder::new();
        culled_builder.push(InstanceInput::new(
            RenderQueue::Opaque,
            0,
            0,
            0,
            500.0,
            InstanceBounds::sphere(Vec3::new(0.0, 0.0, 500.0), 1.0),
            Mat4::IDENTITY,
        ));
        let culled = culled_builder.build_culled(&frustum);
        assert!(culled.is_empty());
        assert_eq!(culled.total_submitted, 1);
        assert_eq!(culled.culled_count, 1);
        assert_eq!(culled.batch_count(), 0);
    }

    #[test]
    fn build_into_reuses_and_clears_previous_output() {
        let mut builder = InstanceBatchBuilder::new();
        builder.push(InstanceInput::new(
            RenderQueue::Opaque,
            1,
            1,
            0,
            10.0,
            InstanceBounds::AlwaysVisible,
            1u32,
        ));
        let mut out = CompactedInstances::new();
        builder.build_into(None, &mut out);
        assert_eq!(out.instances, vec![1]);
        assert_eq!(out.batch_count(), 1);

        builder.clear();
        builder.build_into(None, &mut out);
        assert!(out.is_empty());
        assert_eq!(out.total_submitted, 0);
        assert_eq!(out.culled_count, 0);
        assert_eq!(out.batch_count(), 0);
    }
}
