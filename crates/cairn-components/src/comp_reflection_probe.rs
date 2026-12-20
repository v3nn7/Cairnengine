//! Reflection probe component for environment cubemap sampling and blending.
//!
//! Provides box and sphere influence volumes, world-space bounds computation,
//! blend-distance weight falloff, priority-aware multi-probe blending, and
//! refresh mode scheduling state.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Influence volume geometry for a [`ReflectionProbeComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ProbeShape {
    /// Axis-aligned box volume defined by positive half-extents around the probe center.
    Box {
        /// Half-size along the X, Y, and Z axes.
        half_extents: Vec3,
    },
    /// Spherical volume defined by a radius around the probe center.
    Sphere {
        /// Sphere radius in world units.
        radius: f32,
    },
}

impl Default for ProbeShape {
    fn default() -> Self {
        Self::Box {
            half_extents: Vec3::splat(5.0),
        }
    }
}

impl ProbeShape {
    /// Returns a copy with negative extents or radius clamped to zero.
    #[must_use]
    pub fn normalized(&self) -> Self {
        match *self {
            Self::Box { half_extents } => Self::Box {
                half_extents: half_extents.max(Vec3::ZERO),
            },
            Self::Sphere { radius } => Self::Sphere {
                radius: radius.max(0.0),
            },
        }
    }

    /// Returns `true` if all shape dimensions are finite and strictly positive.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        match *self {
            Self::Box { half_extents } => {
                half_extents.is_finite()
                    && half_extents.x > 0.0
                    && half_extents.y > 0.0
                    && half_extents.z > 0.0
            }
            Self::Sphere { radius } => radius.is_finite() && radius > 0.0,
        }
    }

    /// Computes the axis-aligned world-space bounding box of this shape.
    #[must_use]
    pub fn world_bounds(&self, world_center: Vec3) -> ProbeBounds {
        match *self {
            Self::Box { half_extents } => {
                let h = half_extents.max(Vec3::ZERO);
                ProbeBounds::new(world_center - h, world_center + h)
            }
            Self::Sphere { radius } => {
                let r = radius.max(0.0);
                let extent = Vec3::splat(r);
                ProbeBounds::new(world_center - extent, world_center + extent)
            }
        }
    }

    /// Computes the signed distance from `point` to the shape boundary.
    ///
    /// Negative values are inside the volume, `0.0` is on the surface,
    /// and positive values are outside.
    #[must_use]
    pub fn signed_distance(&self, world_center: Vec3, point: Vec3) -> f32 {
        match *self {
            Self::Box { half_extents } => {
                let h = half_extents.max(Vec3::ZERO);
                let d = (point - world_center).abs() - h;
                d.max(Vec3::ZERO).length() + d.max_element().min(0.0)
            }
            Self::Sphere { radius } => {
                let r = radius.max(0.0);
                (point - world_center).length() - r
            }
        }
    }

    /// Returns `true` if `point` lies inside or on the boundary of the shape.
    #[must_use]
    pub fn contains_point(&self, world_center: Vec3, point: Vec3) -> bool {
        self.signed_distance(world_center, point) <= 0.0
    }
}

/// Controls when a reflection probe recaptures its environment cubemap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ProbeRefreshMode {
    /// Captured offline or explicitly when marked dirty.
    #[default]
    Baked,
    /// Captured once when the owning entity initializes, or again if marked dirty.
    OnAwake,
    /// Captured only when explicitly requested via [`ReflectionProbeComponent::mark_dirty`].
    OnDemand,
    /// Recaptured continuously every frame while enabled.
    EveryFrame,
}

impl ProbeRefreshMode {
    /// Returns `true` if this mode requires capturing every frame.
    #[must_use]
    pub fn requires_continuous_update(self) -> bool {
        matches!(self, Self::EveryFrame)
    }
}

/// World-space axis-aligned bounding box for probe culling and broadphase queries.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ProbeBounds {
    /// Minimum corner coordinates.
    pub min: Vec3,
    /// Maximum corner coordinates.
    pub max: Vec3,
}

impl Default for ProbeBounds {
    fn default() -> Self {
        Self {
            min: Vec3::ZERO,
            max: Vec3::ZERO,
        }
    }
}

impl ProbeBounds {
    /// Creates a new bounding box, ensuring component-wise `min <= max`.
    #[must_use]
    pub fn new(min: Vec3, max: Vec3) -> Self {
        Self {
            min: min.min(max),
            max: min.max(max),
        }
    }

    /// Returns the center point of the bounding box.
    #[must_use]
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// Returns the half-extents along each axis.
    #[must_use]
    pub fn half_extents(&self) -> Vec3 {
        (self.max - self.min) * 0.5
    }

    /// Returns `true` if `point` is inside or on the boundary of this box.
    #[must_use]
    pub fn contains_point(&self, point: Vec3) -> bool {
        point.x >= self.min.x
            && point.x <= self.max.x
            && point.y >= self.min.y
            && point.y <= self.max.y
            && point.z >= self.min.z
            && point.z <= self.max.z
    }

    /// Returns `true` if this bounding box overlaps or touches `other`.
    #[must_use]
    pub fn intersects(&self, other: &Self) -> bool {
        self.min.x <= other.max.x
            && self.max.x >= other.min.x
            && self.min.y <= other.max.y
            && self.max.y >= other.min.y
            && self.min.z <= other.max.z
            && self.max.z >= other.min.z
    }
}

/// Component defining a local reflection probe volume and capture parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReflectionProbeComponent {
    /// Whether this probe participates in rendering and recapture.
    pub enabled: bool,
    /// Shape and size of the probe's influence volume.
    pub shape: ProbeShape,
    /// Local-space offset from the owning entity's world position.
    pub center_offset: Vec3,
    /// Inner falloff margin inside the boundary where weight ramps from `0.0` to `1.0`.
    pub blend_distance: f32,
    /// Probe priority; higher values override or blend on top of lower priorities.
    pub priority: i32,
    /// Policy controlling when the probe cubemap is refreshed.
    pub refresh_mode: ProbeRefreshMode,
    /// Radiance intensity multiplier for this probe.
    pub intensity: f32,
    /// Enables parallax box projection correction for box-shaped probes.
    pub box_projection: bool,
    /// Cubemap face resolution in pixels.
    pub resolution: u32,
    /// Near clipping plane distance used during probe capture.
    pub near_clip: f32,
    /// Far clipping plane distance used during probe capture.
    pub far_clip: f32,
    /// Runtime flag indicating that the probe should be recaptured.
    pub dirty: bool,
    /// Timestamp (in seconds) of the most recent completed capture.
    pub last_refresh_time: f64,
}

impl Default for ReflectionProbeComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            shape: ProbeShape::default(),
            center_offset: Vec3::ZERO,
            blend_distance: 1.0,
            priority: 0,
            refresh_mode: ProbeRefreshMode::default(),
            intensity: 1.0,
            box_projection: true,
            resolution: 256,
            near_clip: 0.1,
            far_clip: 100.0,
            dirty: true,
            last_refresh_time: 0.0,
        }
    }
}

impl ReflectionProbeComponent {
    /// Creates a box-shaped reflection probe with the given half-extents.
    #[must_use]
    pub fn new_box(half_extents: Vec3) -> Self {
        Self {
            shape: ProbeShape::Box {
                half_extents: half_extents.max(Vec3::ZERO),
            },
            box_projection: true,
            ..Self::default()
        }
    }

    /// Creates a sphere-shaped reflection probe with the given radius.
    #[must_use]
    pub fn new_sphere(radius: f32) -> Self {
        Self {
            shape: ProbeShape::Sphere {
                radius: radius.max(0.0),
            },
            box_projection: false,
            ..Self::default()
        }
    }

    /// Sets the local center offset relative to the entity's world position.
    #[must_use]
    pub fn with_center_offset(mut self, offset: Vec3) -> Self {
        self.center_offset = offset;
        self
    }

    /// Sets the inner blend falloff distance (clamped to non-negative values).
    #[must_use]
    pub fn with_blend_distance(mut self, blend_distance: f32) -> Self {
        self.blend_distance = blend_distance.max(0.0);
        self
    }

    /// Sets the probe blending priority.
    #[must_use]
    pub fn with_priority(mut self, priority: i32) -> Self {
        self.priority = priority;
        self
    }

    /// Sets the probe refresh mode.
    #[must_use]
    pub fn with_refresh_mode(mut self, refresh_mode: ProbeRefreshMode) -> Self {
        self.refresh_mode = refresh_mode;
        self
    }

    /// Returns the world-space center of the probe volume.
    #[must_use]
    pub fn world_center(&self, probe_world_pos: Vec3) -> Vec3 {
        probe_world_pos + self.center_offset
    }

    /// Returns the world-space axis-aligned bounding box of this probe.
    #[must_use]
    pub fn influence_bounds(&self, probe_world_pos: Vec3) -> ProbeBounds {
        self.shape.world_bounds(self.world_center(probe_world_pos))
    }

    /// Returns `true` if `sample_pos` falls within the probe's influence volume.
    #[must_use]
    pub fn contains_point(&self, probe_world_pos: Vec3, sample_pos: Vec3) -> bool {
        if !self.enabled || !self.shape.is_valid() {
            return false;
        }
        self.shape
            .contains_point(self.world_center(probe_world_pos), sample_pos)
    }

    /// Computes the linear blend weight in `[0.0, 1.0]` for `sample_pos`.
    ///
    /// Returns `0.0` when disabled, invalid, or outside the influence volume.
    /// Inside the volume, weight ramps linearly from `0.0` at the outer boundary
    /// to `1.0` at `blend_distance` inside the boundary. When `blend_distance <= 0.0`,
    /// any interior point receives weight `1.0`.
    #[must_use]
    pub fn compute_weight(&self, probe_world_pos: Vec3, sample_pos: Vec3) -> f32 {
        if !self.enabled || !self.shape.is_valid() {
            return 0.0;
        }
        let sdf = self
            .shape
            .signed_distance(self.world_center(probe_world_pos), sample_pos);
        if !sdf.is_finite() || sdf >= 0.0 {
            return 0.0;
        }
        let inside_depth = -sdf;
        let blend = self.blend_distance.max(0.0);
        if !blend.is_finite() || blend <= 0.0 {
            return 1.0;
        }
        (inside_depth / blend).clamp(0.0, 1.0)
    }

    /// Computes a cubic smoothstep blend weight in `[0.0, 1.0]` for `sample_pos`.
    #[must_use]
    pub fn compute_smooth_weight(&self, probe_world_pos: Vec3, sample_pos: Vec3) -> f32 {
        let t = self.compute_weight(probe_world_pos, sample_pos);
        t * t * (3.0 - 2.0 * t)
    }

    /// Computes the probe's weight scaled by its non-negative radiance intensity.
    #[must_use]
    pub fn effective_weight(&self, probe_world_pos: Vec3, sample_pos: Vec3) -> f32 {
        self.compute_weight(probe_world_pos, sample_pos) * self.intensity.max(0.0)
    }

    /// Returns `true` if the probe should capture its cubemap on this update.
    #[must_use]
    pub fn should_refresh(&self, is_awake: bool) -> bool {
        if !self.enabled {
            return false;
        }
        match self.refresh_mode {
            ProbeRefreshMode::Baked | ProbeRefreshMode::OnDemand => self.dirty,
            ProbeRefreshMode::OnAwake => self.dirty || is_awake,
            ProbeRefreshMode::EveryFrame => true,
        }
    }

    /// Flags the probe as needing a recapture.
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// Clears the dirty flag and records the completion timestamp (in seconds).
    pub fn mark_refreshed(&mut self, current_time: f64) {
        self.dirty = false;
        if current_time.is_finite() {
            self.last_refresh_time = current_time;
        }
    }

    /// Returns a sanitized copy with valid positive bounds, clip planes, and resolution.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let near_clip = if self.near_clip.is_finite() {
            self.near_clip.max(0.001)
        } else {
            0.1
        };
        let far_clip = if self.far_clip.is_finite() {
            self.far_clip.max(near_clip + 0.001)
        } else {
            near_clip.max(100.0)
        };
        let blend_distance = if self.blend_distance.is_finite() {
            self.blend_distance.max(0.0)
        } else {
            0.0
        };
        let intensity = if self.intensity.is_finite() {
            self.intensity.max(0.0)
        } else {
            0.0
        };
        Self {
            enabled: self.enabled,
            shape: self.shape.normalized(),
            center_offset: self.center_offset,
            blend_distance,
            priority: self.priority,
            refresh_mode: self.refresh_mode,
            intensity,
            box_projection: self.box_projection,
            resolution: self.resolution.max(16),
            near_clip,
            far_clip,
            dirty: self.dirty,
            last_refresh_time: if self.last_refresh_time.is_finite() {
                self.last_refresh_time
            } else {
                0.0
            },
        }
    }
}

/// Selects the highest-priority probe with non-zero weight at `sample_pos`.
///
/// Ties in priority are broken by choosing the higher blend weight.
/// Returns `(index, weight)` into `probes`, or `None` if no probe influences `sample_pos`.
#[must_use]
pub fn select_dominant_probe(
    probes: &[(Vec3, ReflectionProbeComponent)],
    sample_pos: Vec3,
) -> Option<(usize, f32)> {
    let mut best: Option<(usize, i32, f32)> = None;
    for (idx, (world_pos, probe)) in probes.iter().enumerate() {
        let weight = probe.compute_weight(*world_pos, sample_pos);
        if weight <= 0.0 {
            continue;
        }
        let is_better = match best {
            None => true,
            Some((_, best_prio, best_weight)) => {
                probe.priority > best_prio || (probe.priority == best_prio && weight > best_weight)
            }
        };
        if is_better {
            best = Some((idx, probe.priority, weight));
        }
    }
    best.map(|(idx, _, weight)| (idx, weight))
}

/// Computes priority-aware normalized blend weights across overlapping probes.
///
/// Probes are grouped by descending priority. Each priority layer claims up to
/// the remaining weight budget (`1.0 - used`). Within a layer, weights are scaled
/// proportionally so the total across all returned entries does not exceed `1.0`.
#[must_use]
pub fn compute_blend_weights(
    probes: &[(Vec3, ReflectionProbeComponent)],
    sample_pos: Vec3,
) -> Vec<(usize, f32)> {
    let mut active: Vec<(usize, i32, f32)> = probes
        .iter()
        .enumerate()
        .filter_map(|(idx, (world_pos, probe))| {
            let weight = probe.compute_weight(*world_pos, sample_pos);
            (weight > 0.0).then_some((idx, probe.priority, weight))
        })
        .collect();

    if active.is_empty() {
        return Vec::new();
    }

    // Sort by descending priority, keeping deterministic index order on ties.
    active.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut result = Vec::with_capacity(active.len());
    let mut remaining = 1.0_f32;
    let mut start = 0;

    while start < active.len() && remaining > 0.0 {
        let prio = active[start].1;
        let mut end = start;
        let mut layer_sum = 0.0_f32;
        while end < active.len() && active[end].1 == prio {
            layer_sum += active[end].2;
            end += 1;
        }

        if layer_sum > 0.0 {
            let layer_contribution = layer_sum.min(remaining);
            let scale = layer_contribution / layer_sum;
            for &(idx, _, raw_w) in &active[start..end] {
                result.push((idx, raw_w * scale));
            }
            remaining = (remaining - layer_contribution).max(0.0);
        }

        start = end;
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1e-5;

    #[test]
    fn default_component_is_valid_and_dirty() {
        let probe = ReflectionProbeComponent::default();
        assert!(probe.enabled);
        assert!(probe.shape.is_valid());
        assert!(probe.dirty);
        assert_eq!(probe.refresh_mode, ProbeRefreshMode::Baked);
        assert_eq!(probe.priority, 0);
        assert!(probe.box_projection);
    }

    #[test]
    fn box_bounds_and_containment_with_offset() {
        let probe = ReflectionProbeComponent::new_box(Vec3::new(4.0, 2.0, 6.0))
            .with_center_offset(Vec3::new(1.0, 0.0, -2.0));
        let bounds = probe.influence_bounds(Vec3::new(10.0, 0.0, 0.0));
        assert_eq!(bounds.min, Vec3::new(7.0, -2.0, -8.0));
        assert_eq!(bounds.max, Vec3::new(15.0, 2.0, 4.0));
        assert!(probe.contains_point(Vec3::new(10.0, 0.0, 0.0), Vec3::new(11.0, 0.0, -2.0)));
        assert!(!probe.contains_point(Vec3::new(10.0, 0.0, 0.0), Vec3::new(16.0, 0.0, -2.0)));
    }

    #[test]
    fn sphere_bounds_and_containment() {
        let probe = ReflectionProbeComponent::new_sphere(5.0);
        let bounds = probe.influence_bounds(Vec3::new(0.0, 2.0, 0.0));
        assert_eq!(bounds.min, Vec3::new(-5.0, -3.0, -5.0));
        assert_eq!(bounds.max, Vec3::new(5.0, 7.0, 5.0));
        assert!(probe.contains_point(Vec3::new(0.0, 2.0, 0.0), Vec3::new(3.0, 6.0, 0.0)));
        assert!(!probe.contains_point(Vec3::new(0.0, 2.0, 0.0), Vec3::new(4.0, 6.0, 0.0)));
    }

    #[test]
    fn weight_falloff_box() {
        let probe = ReflectionProbeComponent::new_box(Vec3::splat(5.0)).with_blend_distance(2.0);
        // Center is well past blend distance -> weight 1.0
        assert!((probe.compute_weight(Vec3::ZERO, Vec3::ZERO) - 1.0).abs() < EPS);
        // Exactly at inner edge of blend margin (distance 2 from wall) -> 1.0
        assert!((probe.compute_weight(Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0)) - 1.0).abs() < EPS);
        // Midpoint of blend margin (distance 1 from wall) -> 0.5
        assert!((probe.compute_weight(Vec3::ZERO, Vec3::new(4.0, 0.0, 0.0)) - 0.5).abs() < EPS);
        // On outer boundary -> 0.0
        assert_eq!(
            probe.compute_weight(Vec3::ZERO, Vec3::new(5.0, 0.0, 0.0)),
            0.0
        );
        // Outside boundary -> 0.0
        assert_eq!(
            probe.compute_weight(Vec3::ZERO, Vec3::new(6.0, 0.0, 0.0)),
            0.0
        );
    }

    #[test]
    fn weight_falloff_sphere_and_smoothstep() {
        let probe = ReflectionProbeComponent::new_sphere(4.0).with_blend_distance(2.0);
        let w = probe.compute_weight(Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0));
        let sw = probe.compute_smooth_weight(Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0));
        assert!((w - 0.5).abs() < EPS);
        assert!((sw - 0.5).abs() < EPS);

        let w_near_edge = probe.compute_weight(Vec3::ZERO, Vec3::new(3.5, 0.0, 0.0));
        let sw_near_edge = probe.compute_smooth_weight(Vec3::ZERO, Vec3::new(3.5, 0.0, 0.0));
        assert!((w_near_edge - 0.25).abs() < EPS);
        assert!(sw_near_edge < w_near_edge);
    }

    #[test]
    fn zero_blend_distance_is_hard_cutoff() {
        let probe = ReflectionProbeComponent::new_box(Vec3::splat(3.0)).with_blend_distance(0.0);
        assert_eq!(
            probe.compute_weight(Vec3::ZERO, Vec3::new(2.99, 0.0, 0.0)),
            1.0
        );
        assert_eq!(
            probe.compute_weight(Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0)),
            0.0
        );
    }

    #[test]
    fn disabled_or_invalid_probe_has_zero_weight() {
        let mut disabled = ReflectionProbeComponent::new_sphere(5.0);
        disabled.enabled = false;
        assert_eq!(disabled.compute_weight(Vec3::ZERO, Vec3::ZERO), 0.0);
        assert!(!disabled.contains_point(Vec3::ZERO, Vec3::ZERO));
        assert!(!disabled.should_refresh(true));

        let invalid = ReflectionProbeComponent {
            shape: ProbeShape::Sphere { radius: 0.0 },
            ..Default::default()
        };
        assert_eq!(invalid.compute_weight(Vec3::ZERO, Vec3::ZERO), 0.0);
    }

    #[test]
    fn refresh_modes_and_dirty_lifecycle() {
        let mut baked =
            ReflectionProbeComponent::default().with_refresh_mode(ProbeRefreshMode::Baked);
        assert!(baked.should_refresh(false));
        baked.mark_refreshed(12.5);
        assert!(!baked.dirty);
        assert_eq!(baked.last_refresh_time, 12.5);
        assert!(!baked.should_refresh(false));
        baked.mark_dirty();
        assert!(baked.should_refresh(false));

        let mut on_awake =
            ReflectionProbeComponent::default().with_refresh_mode(ProbeRefreshMode::OnAwake);
        on_awake.mark_refreshed(1.0);
        assert!(on_awake.should_refresh(true));
        assert!(!on_awake.should_refresh(false));

        let mut every_frame =
            ReflectionProbeComponent::default().with_refresh_mode(ProbeRefreshMode::EveryFrame);
        every_frame.mark_refreshed(2.0);
        assert!(every_frame.should_refresh(false));
        assert!(every_frame.refresh_mode.requires_continuous_update());
    }

    #[test]
    fn priority_blending_and_dominant_selection() {
        let low = ReflectionProbeComponent::new_box(Vec3::splat(10.0))
            .with_blend_distance(2.0)
            .with_priority(0);
        let high = ReflectionProbeComponent::new_box(Vec3::splat(4.0))
            .with_blend_distance(2.0)
            .with_priority(10);

        let probes = vec![(Vec3::ZERO, low), (Vec3::ZERO, high)];

        // Inside high-priority blend margin (distance 1 from wall -> weight 0.5).
        // Low-priority fills remaining 0.5 budget.
        let sample = Vec3::new(3.0, 0.0, 0.0);
        let weights = compute_blend_weights(&probes, sample);
        assert_eq!(weights.len(), 2);
        assert_eq!(weights[0].0, 1);
        assert!((weights[0].1 - 0.5).abs() < EPS);
        assert_eq!(weights[1].0, 0);
        assert!((weights[1].1 - 0.5).abs() < EPS);

        let dominant = select_dominant_probe(&probes, sample);
        assert_eq!(dominant, Some((1, 0.5)));

        // Deep inside high-priority probe: high takes 1.0, low gets nothing.
        let center_weights = compute_blend_weights(&probes, Vec3::ZERO);
        assert_eq!(center_weights, vec![(1, 1.0)]);

        // Outside both probes.
        assert!(compute_blend_weights(&probes, Vec3::new(50.0, 0.0, 0.0)).is_empty());
        assert!(select_dominant_probe(&probes, Vec3::new(50.0, 0.0, 0.0)).is_none());
    }

    #[test]
    fn sanitized_clamps_invalid_values() {
        let probe = ReflectionProbeComponent {
            shape: ProbeShape::Box {
                half_extents: Vec3::new(-1.0, 2.0, -3.0),
            },
            blend_distance: -5.0,
            intensity: f32::NAN,
            resolution: 4,
            near_clip: -2.0,
            far_clip: 0.0,
            ..Default::default()
        };
        let clean = probe.sanitized();
        assert_eq!(
            clean.shape,
            ProbeShape::Box {
                half_extents: Vec3::new(0.0, 2.0, 0.0)
            }
        );
        assert_eq!(clean.blend_distance, 0.0);
        assert_eq!(clean.intensity, 0.0);
        assert_eq!(clean.resolution, 16);
        assert!(clean.near_clip > 0.0);
        assert!(clean.far_clip > clean.near_clip);
    }

    #[test]
    fn serde_round_trip() {
        let original = ReflectionProbeComponent::new_sphere(7.5)
            .with_center_offset(Vec3::new(1.0, 2.0, 3.0))
            .with_blend_distance(1.5)
            .with_priority(3)
            .with_refresh_mode(ProbeRefreshMode::OnDemand);
        let json = serde_json::to_string(&original).expect("serialize probe");
        let restored: ReflectionProbeComponent =
            serde_json::from_str(&json).expect("deserialize probe");
        assert_eq!(original, restored);
    }
}
