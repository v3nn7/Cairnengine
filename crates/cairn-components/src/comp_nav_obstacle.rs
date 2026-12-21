//! Dynamic navigation obstacle component for navmesh carving and bounds queries.

use glam::{Mat3, Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Geometric volume used by a [`NavObstacleComponent`] to block navigation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum NavObstacleShape {
    /// Axis-aligned box (in local space) defined by positive half-extents.
    Box {
        /// Half-size along the local X, Y, and Z axes.
        half_extents: Vec3,
    },
    /// Upright cylinder (along local Y) defined by radius and half-height.
    Cylinder {
        /// Horizontal radius in the local XZ plane.
        radius: f32,
        /// Half-height along the local Y axis.
        half_height: f32,
    },
}

impl Default for NavObstacleShape {
    fn default() -> Self {
        Self::Box {
            half_extents: Vec3::splat(0.5),
        }
    }
}

impl NavObstacleShape {
    /// Returns a clamped, non-negative copy of this shape's dimensions.
    pub fn sanitized(self) -> Self {
        match self {
            Self::Box { half_extents } => Self::Box {
                half_extents: Vec3::new(
                    safe_non_neg(half_extents.x),
                    safe_non_neg(half_extents.y),
                    safe_non_neg(half_extents.z),
                ),
            },
            Self::Cylinder {
                radius,
                half_height,
            } => Self::Cylinder {
                radius: safe_non_neg(radius),
                half_height: safe_non_neg(half_height),
            },
        }
    }

    /// Returns the tightest local-space half-extents enclosing this shape.
    pub fn local_half_extents(&self) -> Vec3 {
        match *self {
            Self::Box { half_extents } => Vec3::new(
                safe_non_neg(half_extents.x),
                safe_non_neg(half_extents.y),
                safe_non_neg(half_extents.z),
            ),
            Self::Cylinder {
                radius,
                half_height,
            } => {
                let r = safe_non_neg(radius);
                let hh = safe_non_neg(half_height);
                Vec3::new(r, hh, r)
            }
        }
    }

    /// Computes world-space AABB half-extents after applying `rotation`.
    pub fn rotated_half_extents(&self, rotation: Quat) -> Vec3 {
        let q = safe_unit_quat(rotation);
        match *self {
            Self::Box { half_extents } => {
                let h = Vec3::new(
                    safe_non_neg(half_extents.x),
                    safe_non_neg(half_extents.y),
                    safe_non_neg(half_extents.z),
                );
                let basis = Mat3::from_quat(q);
                basis.x_axis.abs() * h.x + basis.y_axis.abs() * h.y + basis.z_axis.abs() * h.z
            }
            Self::Cylinder {
                radius,
                half_height,
            } => {
                let r = safe_non_neg(radius);
                let hh = safe_non_neg(half_height);
                let axis = (q * Vec3::Y).normalize_or(Vec3::Y);
                let radial = Vec3::new(
                    (1.0 - axis.x * axis.x).max(0.0).sqrt(),
                    (1.0 - axis.y * axis.y).max(0.0).sqrt(),
                    (1.0 - axis.z * axis.z).max(0.0).sqrt(),
                );
                axis.abs() * hh + radial * r
            }
        }
    }

    /// Checks whether a local-space point lies inside or on the surface of this shape.
    pub fn contains_local_point(&self, local_point: Vec3) -> bool {
        if !local_point.is_finite() {
            return false;
        }
        match *self {
            Self::Box { .. } => {
                let h = self.local_half_extents();
                local_point.x.abs() <= h.x
                    && local_point.y.abs() <= h.y
                    && local_point.z.abs() <= h.z
            }
            Self::Cylinder {
                radius,
                half_height,
            } => {
                let r = safe_non_neg(radius);
                let hh = safe_non_neg(half_height);
                local_point.y.abs() <= hh
                    && (local_point.x * local_point.x + local_point.z * local_point.z) <= r * r
            }
        }
    }

    /// Returns `true` if all shape dimensions are finite and non-negative.
    pub fn is_valid(&self) -> bool {
        match *self {
            Self::Box { half_extents } => {
                half_extents.is_finite()
                    && half_extents.x >= 0.0
                    && half_extents.y >= 0.0
                    && half_extents.z >= 0.0
            }
            Self::Cylinder {
                radius,
                half_height,
            } => {
                radius.is_finite() && half_height.is_finite() && radius >= 0.0 && half_height >= 0.0
            }
        }
    }
}

/// Result of advancing a [`NavObstacleComponent`] stationary carve timer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarveUpdate {
    /// Carve status did not change this step.
    Unchanged,
    /// The obstacle became carved and should now be cut out of the navmesh.
    Carved,
    /// The obstacle moved or was disabled and its carved region should be restored.
    Uncarved,
    /// The obstacle remains carved at a new position and should be re-carved.
    MovedWhileCarved,
}

/// Component describing a dynamic obstacle that can optionally carve holes in a navmesh.
///
/// When `carve` and `carve_only_stationary` are enabled, the obstacle tracks how long its
/// owning entity remains within `move_threshold` units of its last sampled position. Once
/// `stationary_timer` reaches `stationary_time_threshold`, it transitions to carved state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NavObstacleComponent {
    /// Whether this obstacle participates in navigation avoidance and carving.
    pub enabled: bool,
    /// Collision volume shape in the entity's local space.
    pub shape: NavObstacleShape,
    /// Offset from the owning entity's world position (rotated when using rotated queries).
    pub center_offset: Vec3,
    /// Whether this obstacle carves out walkable navmesh polygons.
    pub carve: bool,
    /// If `true`, carving only activates after the obstacle stays stationary for
    /// [`Self::stationary_time_threshold`] seconds.
    pub carve_only_stationary: bool,
    /// Minimum time (seconds) the obstacle must remain stationary before carving.
    pub stationary_time_threshold: f32,
    /// Minimum displacement (world units) considered movement for resetting the timer.
    pub move_threshold: f32,
    /// Elapsed stationary duration (seconds) since the last detected movement.
    pub stationary_timer: f32,
    /// Whether the obstacle is currently considered carved into the navmesh.
    pub is_carved: bool,
    /// Last sampled entity world position used for movement detection.
    pub last_position: Option<Vec3>,
    /// Entity world position where the obstacle was most recently carved.
    pub last_carved_position: Option<Vec3>,
}

impl Default for NavObstacleComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            shape: NavObstacleShape::default(),
            center_offset: Vec3::ZERO,
            carve: false,
            carve_only_stationary: true,
            stationary_time_threshold: 0.25,
            move_threshold: 0.05,
            stationary_timer: 0.0,
            is_carved: false,
            last_position: None,
            last_carved_position: None,
        }
    }
}

impl NavObstacleComponent {
    /// Creates a box-shaped obstacle with the given positive half-extents.
    pub fn new_box(half_extents: Vec3) -> Self {
        Self {
            shape: NavObstacleShape::Box { half_extents }.sanitized(),
            ..Self::default()
        }
    }

    /// Creates a cylinder-shaped obstacle with the given radius and half-height.
    pub fn new_cylinder(radius: f32, half_height: f32) -> Self {
        Self {
            shape: NavObstacleShape::Cylinder {
                radius,
                half_height,
            }
            .sanitized(),
            ..Self::default()
        }
    }

    /// Sets the local center offset relative to the owning entity.
    pub fn with_center_offset(mut self, offset: Vec3) -> Self {
        self.center_offset = offset;
        self
    }

    /// Enables or disables navmesh carving.
    pub fn with_carve(mut self, carve: bool) -> Self {
        self.carve = carve;
        self
    }

    /// Configures whether carving waits until the obstacle becomes stationary.
    pub fn with_carve_only_stationary(mut self, only_stationary: bool) -> Self {
        self.carve_only_stationary = only_stationary;
        self
    }

    /// Sets the stationary delay threshold in seconds (clamped to `>= 0.0`).
    pub fn with_stationary_time_threshold(mut self, seconds: f32) -> Self {
        self.stationary_time_threshold = safe_non_neg(seconds);
        self
    }

    /// Sets the movement distance threshold in world units (clamped to `>= 0.0`).
    pub fn with_move_threshold(mut self, distance: f32) -> Self {
        self.move_threshold = safe_non_neg(distance);
        self
    }

    /// Sets whether the obstacle is enabled.
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Returns `true` if this obstacle should currently be carved out of the navmesh.
    pub fn should_carve(&self) -> bool {
        self.enabled && self.carve && (!self.carve_only_stationary || self.is_carved)
    }

    /// Returns the world-space center of the obstacle without rotation.
    pub fn world_center(&self, entity_position: Vec3) -> Vec3 {
        entity_position + self.center_offset
    }

    /// Returns the world-space center of the obstacle taking entity rotation into account.
    pub fn world_center_rotated(&self, entity_position: Vec3, entity_rotation: Quat) -> Vec3 {
        let q = safe_unit_quat(entity_rotation);
        entity_position + q * self.center_offset
    }

    /// Returns the unrotated world-space axis-aligned bounding box `(min, max)`.
    pub fn world_bounds(&self, entity_position: Vec3) -> (Vec3, Vec3) {
        let center = self.world_center(entity_position);
        let half = self.shape.local_half_extents();
        (center - half, center + half)
    }

    /// Returns a tight world-space axis-aligned bounding box `(min, max)` for a rotated entity.
    pub fn world_bounds_rotated(
        &self,
        entity_position: Vec3,
        entity_rotation: Quat,
    ) -> (Vec3, Vec3) {
        let center = self.world_center_rotated(entity_position, entity_rotation);
        let half = self.shape.rotated_half_extents(entity_rotation);
        (center - half, center + half)
    }

    /// Returns `true` if `point` is inside the unrotated obstacle volume.
    pub fn contains_point(&self, entity_position: Vec3, point: Vec3) -> bool {
        if !self.enabled {
            return false;
        }
        let local = point - self.world_center(entity_position);
        self.shape.contains_local_point(local)
    }

    /// Returns `true` if `point` is inside the rotated obstacle volume.
    pub fn contains_point_rotated(
        &self,
        entity_position: Vec3,
        entity_rotation: Quat,
        point: Vec3,
    ) -> bool {
        if !self.enabled {
            return false;
        }
        let q = safe_unit_quat(entity_rotation);
        let center = entity_position + q * self.center_offset;
        let local = q.inverse() * (point - center);
        self.shape.contains_local_point(local)
    }

    /// Checks whether the unrotated obstacle AABB overlaps the region `[bounds_min, bounds_max]`.
    pub fn intersects_bounds(
        &self,
        entity_position: Vec3,
        bounds_min: Vec3,
        bounds_max: Vec3,
    ) -> bool {
        let (a_min, a_max) = self.world_bounds(entity_position);
        aabb_overlap(a_min, a_max, bounds_min, bounds_max)
    }

    /// Checks whether the rotated obstacle AABB overlaps the region `[bounds_min, bounds_max]`.
    pub fn intersects_bounds_rotated(
        &self,
        entity_position: Vec3,
        entity_rotation: Quat,
        bounds_min: Vec3,
        bounds_max: Vec3,
    ) -> bool {
        let (a_min, a_max) = self.world_bounds_rotated(entity_position, entity_rotation);
        aabb_overlap(a_min, a_max, bounds_min, bounds_max)
    }

    /// Advances the stationary carve timer by `dt` seconds at `entity_position`.
    ///
    /// Returns a [`CarveUpdate`] describing whether the caller should carve, uncarve,
    /// or update a carved navmesh patch.
    pub fn update(&mut self, dt: f32, entity_position: Vec3) -> CarveUpdate {
        if !self.enabled || !self.carve {
            self.stationary_timer = 0.0;
            self.last_position = if entity_position.is_finite() {
                Some(entity_position)
            } else {
                None
            };
            self.last_carved_position = None;
            return if self.is_carved {
                self.is_carved = false;
                CarveUpdate::Uncarved
            } else {
                CarveUpdate::Unchanged
            };
        }

        if !entity_position.is_finite() {
            return CarveUpdate::Unchanged;
        }

        let dt = safe_non_neg(dt);
        let move_thresh = safe_non_neg(self.move_threshold);
        let move_thresh_sq = move_thresh * move_thresh;

        if !self.carve_only_stationary {
            self.last_position = Some(entity_position);
            self.stationary_timer += dt;
            if !self.is_carved {
                self.is_carved = true;
                self.last_carved_position = Some(entity_position);
                return CarveUpdate::Carved;
            }
            let moved = self
                .last_carved_position
                .is_some_and(|prev| prev.distance_squared(entity_position) > move_thresh_sq);
            if moved {
                self.last_carved_position = Some(entity_position);
                return CarveUpdate::MovedWhileCarved;
            }
            return CarveUpdate::Unchanged;
        }

        let moved = self
            .last_position
            .is_some_and(|prev| prev.distance_squared(entity_position) > move_thresh_sq);

        if moved {
            self.last_position = Some(entity_position);
            self.stationary_timer = 0.0;
            if self.is_carved {
                self.is_carved = false;
                self.last_carved_position = None;
                return CarveUpdate::Uncarved;
            }
            return CarveUpdate::Unchanged;
        }

        if self.last_position.is_none() {
            self.last_position = Some(entity_position);
        }

        self.stationary_timer += dt;

        let time_thresh = safe_non_neg(self.stationary_time_threshold);
        if !self.is_carved && self.stationary_timer >= time_thresh {
            self.is_carved = true;
            self.last_carved_position = Some(entity_position);
            return CarveUpdate::Carved;
        }

        CarveUpdate::Unchanged
    }

    /// Forces the obstacle into the carved state at `entity_position`.
    pub fn force_carve(&mut self, entity_position: Vec3) {
        self.stationary_timer = safe_non_neg(self.stationary_time_threshold);
        self.is_carved = true;
        if entity_position.is_finite() {
            self.last_position = Some(entity_position);
            self.last_carved_position = Some(entity_position);
        }
    }

    /// Clears the carved flag and resets the stationary timer.
    pub fn reset_carve(&mut self) {
        self.stationary_timer = 0.0;
        self.is_carved = false;
        self.last_carved_position = None;
    }

    /// Returns `true` if all shape dimensions, offsets, and thresholds are valid finite values.
    pub fn is_valid(&self) -> bool {
        self.shape.is_valid()
            && self.center_offset.is_finite()
            && self.stationary_time_threshold.is_finite()
            && self.stationary_time_threshold >= 0.0
            && self.move_threshold.is_finite()
            && self.move_threshold >= 0.0
            && self.stationary_timer.is_finite()
            && self.stationary_timer >= 0.0
    }
}

fn safe_non_neg(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

fn safe_unit_quat(q: Quat) -> Quat {
    if q.is_finite() && q.length_squared() > 1e-8 {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

fn aabb_overlap(a_min: Vec3, a_max: Vec3, b_min: Vec3, b_max: Vec3) -> bool {
    if !a_min.is_finite() || !a_max.is_finite() || !b_min.is_finite() || !b_max.is_finite() {
        return false;
    }
    let norm_b_min = b_min.min(b_max);
    let norm_b_max = b_min.max(b_max);
    a_min.x <= norm_b_max.x
        && a_max.x >= norm_b_min.x
        && a_min.y <= norm_b_max.y
        && a_max.y >= norm_b_min.y
        && a_min.z <= norm_b_max.z
        && a_max.z >= norm_b_min.z
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_4;

    fn approx_eq(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn default_component_is_valid_and_not_carving() {
        let obs = NavObstacleComponent::default();
        assert!(obs.is_valid());
        assert!(obs.enabled);
        assert!(!obs.carve);
        assert!(!obs.should_carve());
        assert!(!obs.is_carved);
        assert_eq!(
            obs.shape,
            NavObstacleShape::Box {
                half_extents: Vec3::splat(0.5),
            }
        );
    }

    #[test]
    fn constructors_sanitize_negative_and_non_finite_values() {
        let b = NavObstacleComponent::new_box(Vec3::new(-2.0, f32::NAN, 3.0));
        assert_eq!(b.shape.local_half_extents(), Vec3::new(0.0, 0.0, 3.0));
        assert!(b.is_valid());

        let c = NavObstacleComponent::new_cylinder(-1.5, f32::INFINITY);
        assert_eq!(c.shape.local_half_extents(), Vec3::ZERO);
        assert!(c.is_valid());
    }

    #[test]
    fn box_bounds_and_contains_point() {
        let obs = NavObstacleComponent::new_box(Vec3::new(1.0, 2.0, 3.0))
            .with_center_offset(Vec3::new(0.5, 0.0, -0.5));
        let pos = Vec3::new(10.0, 1.0, 20.0);

        let (min, max) = obs.world_bounds(pos);
        assert_eq!(min, Vec3::new(9.5, -1.0, 16.5));
        assert_eq!(max, Vec3::new(11.5, 3.0, 22.5));

        assert!(obs.contains_point(pos, Vec3::new(10.5, 1.0, 19.5)));
        assert!(obs.contains_point(pos, min));
        assert!(obs.contains_point(pos, max));
        assert!(!obs.contains_point(pos, Vec3::new(11.6, 1.0, 19.5)));
    }

    #[test]
    fn rotated_box_bounds_expand_tightly() {
        let obs = NavObstacleComponent::new_box(Vec3::new(1.0, 0.5, 1.0));
        let rot = Quat::from_rotation_y(FRAC_PI_4);
        let (min, max) = obs.world_bounds_rotated(Vec3::ZERO, rot);
        let diag = std::f32::consts::SQRT_2;

        assert!(approx_eq(max.x, diag));
        assert!(approx_eq(min.x, -diag));
        assert!(approx_eq(max.y, 0.5));
        assert!(approx_eq(min.y, -0.5));
        assert!(approx_eq(max.z, diag));
        assert!(approx_eq(min.z, -diag));

        // Corner along the rotated +X axis is inside; unrotated corner (1, 0, 1) is outside.
        assert!(obs.contains_point_rotated(Vec3::ZERO, rot, Vec3::new(diag * 0.99, 0.0, 0.0)));
        assert!(!obs.contains_point_rotated(Vec3::ZERO, rot, Vec3::new(0.95, 0.0, 0.95)));
    }

    #[test]
    fn cylinder_bounds_and_contains_point() {
        let obs = NavObstacleComponent::new_cylinder(2.0, 1.5);
        let pos = Vec3::new(0.0, 1.5, 0.0);

        let (min, max) = obs.world_bounds(pos);
        assert_eq!(min, Vec3::new(-2.0, 0.0, -2.0));
        assert_eq!(max, Vec3::new(2.0, 3.0, 2.0));

        assert!(obs.contains_point(pos, Vec3::new(2.0, 1.5, 0.0)));
        assert!(!obs.contains_point(pos, Vec3::new(1.5, 1.5, 1.5))); // distance^2 = 4.5 > 4.0
        assert!(!obs.contains_point(pos, Vec3::new(0.0, 3.1, 0.0)));
    }

    #[test]
    fn rotated_cylinder_bounds_match_tilted_orientation() {
        let obs = NavObstacleComponent::new_cylinder(1.0, 2.0);
        // Rotating 90 degrees around Z lays the cylinder along the X axis.
        let rot = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let (min, max) = obs.world_bounds_rotated(Vec3::ZERO, rot);

        assert!(approx_eq(max.x, 2.0));
        assert!(approx_eq(min.x, -2.0));
        assert!(approx_eq(max.y, 1.0));
        assert!(approx_eq(min.y, -1.0));
        assert!(approx_eq(max.z, 1.0));
        assert!(approx_eq(min.z, -1.0));
    }

    #[test]
    fn intersects_bounds_handles_overlap_touch_and_inverted_input() {
        let obs = NavObstacleComponent::new_box(Vec3::splat(1.0));
        let pos = Vec3::ZERO;

        assert!(obs.intersects_bounds(pos, Vec3::new(0.5, 0.5, 0.5), Vec3::new(3.0, 3.0, 3.0)));
        // Exact face contact counts as intersection.
        assert!(obs.intersects_bounds(pos, Vec3::new(1.0, 0.0, 0.0), Vec3::new(2.0, 1.0, 1.0)));
        // Inverted caller bounds are normalized safely.
        assert!(obs.intersects_bounds(pos, Vec3::new(2.0, 2.0, 2.0), Vec3::new(0.0, 0.0, 0.0)));
        // Separated box does not overlap.
        assert!(!obs.intersects_bounds(pos, Vec3::new(1.1, 0.0, 0.0), Vec3::new(3.0, 1.0, 1.0)));
    }

    #[test]
    fn stationary_carve_timer_transitions_properly() {
        let mut obs = NavObstacleComponent::new_box(Vec3::splat(0.5))
            .with_carve(true)
            .with_carve_only_stationary(true)
            .with_stationary_time_threshold(0.5)
            .with_move_threshold(0.1);

        let p0 = Vec3::new(1.0, 0.0, 1.0);
        assert_eq!(obs.update(0.2, p0), CarveUpdate::Unchanged);
        assert!(!obs.is_carved);
        assert!(!obs.should_carve());

        // Small jitter below move_threshold keeps timer advancing.
        let p_jitter = Vec3::new(1.05, 0.0, 1.0);
        assert_eq!(obs.update(0.3, p_jitter), CarveUpdate::Carved);
        assert!(obs.is_carved);
        assert!(obs.should_carve());
        assert_eq!(obs.last_carved_position, Some(p_jitter));

        // Staying put stays carved.
        assert_eq!(obs.update(1.0, p_jitter), CarveUpdate::Unchanged);
        assert!(obs.is_carved);

        // Moving past move_threshold uncarves and resets timer.
        let p_moved = Vec3::new(2.0, 0.0, 1.0);
        assert_eq!(obs.update(0.1, p_moved), CarveUpdate::Uncarved);
        assert!(!obs.is_carved);
        assert_eq!(obs.stationary_timer, 0.0);
        assert!(obs.last_carved_position.is_none());
    }

    #[test]
    fn non_stationary_carve_tracks_movement_while_carved() {
        let mut obs = NavObstacleComponent::new_box(Vec3::splat(0.5))
            .with_carve(true)
            .with_carve_only_stationary(false)
            .with_move_threshold(0.1);

        assert_eq!(obs.update(0.016, Vec3::ZERO), CarveUpdate::Carved);
        assert_eq!(
            obs.update(0.016, Vec3::new(0.05, 0.0, 0.0)),
            CarveUpdate::Unchanged
        );
        assert_eq!(
            obs.update(0.016, Vec3::new(0.5, 0.0, 0.0)),
            CarveUpdate::MovedWhileCarved
        );
        assert_eq!(obs.last_carved_position, Some(Vec3::new(0.5, 0.0, 0.0)));
    }

    #[test]
    fn disabling_or_clearing_carve_uncarves_immediately() {
        let mut obs = NavObstacleComponent::new_box(Vec3::splat(1.0)).with_carve(true);
        obs.force_carve(Vec3::new(3.0, 0.0, 4.0));
        assert!(obs.is_carved);

        obs.enabled = false;
        assert!(!obs.contains_point(Vec3::new(3.0, 0.0, 4.0), Vec3::new(3.0, 0.0, 4.0)));
        assert_eq!(
            obs.update(0.1, Vec3::new(3.0, 0.0, 4.0)),
            CarveUpdate::Uncarved
        );
        assert!(!obs.is_carved);
        assert_eq!(obs.stationary_timer, 0.0);

        obs.enabled = true;
        obs.force_carve(Vec3::ZERO);
        obs.carve = false;
        assert_eq!(obs.update(0.1, Vec3::ZERO), CarveUpdate::Uncarved);
        assert!(!obs.is_carved);
    }

    #[test]
    fn non_finite_inputs_do_not_panic_or_corrupt_state() {
        let mut obs = NavObstacleComponent::new_box(Vec3::splat(1.0))
            .with_carve(true)
            .with_stationary_time_threshold(0.1);

        assert_eq!(obs.update(f32::NAN, Vec3::ZERO), CarveUpdate::Unchanged);
        assert_eq!(obs.stationary_timer, 0.0);
        assert_eq!(
            obs.update(0.1, Vec3::new(f32::INFINITY, 0.0, 0.0)),
            CarveUpdate::Unchanged
        );
        assert!(!obs.contains_point(Vec3::ZERO, Vec3::new(f32::NAN, 0.0, 0.0)));
    }

    #[test]
    fn serde_json_round_trip_preserves_state() {
        let mut obs = NavObstacleComponent::new_cylinder(1.25, 2.5)
            .with_center_offset(Vec3::new(0.0, 1.25, 0.0))
            .with_carve(true)
            .with_carve_only_stationary(true)
            .with_stationary_time_threshold(0.75)
            .with_move_threshold(0.12);
        obs.force_carve(Vec3::new(4.0, 0.0, -2.0));

        let json = serde_json::to_string(&obs).expect("serialize NavObstacleComponent");
        let decoded: NavObstacleComponent =
            serde_json::from_str(&json).expect("deserialize NavObstacleComponent");

        assert_eq!(decoded, obs);
    }
}
