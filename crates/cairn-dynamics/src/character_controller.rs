//! Kinematic capsule character controller.
//!
//! Provides a backend-agnostic kinematic capsule controller built around a
//! [`CollisionWorld`] trait. It supports:
//! - Walkable slope limit checks relative to a configurable up vector.
//! - Automatic step-up over stairs and low ledges up to `step_height`.
//! - Downward ground snapping when walking down slopes or off small drops.
//! - Multi-iteration collide-and-slide with crease handling for walls and corners.
//! - Steep-slope slide prevention so horizontal input cannot climb unwalkable faces.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Default minimum negative dot product with `up` to treat a contact as a ceiling.
const CEILING_NORMAL_DOT_THRESHOLD: f32 = -0.5;

/// Configuration parameters for a [`CharacterController`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CharacterControllerConfig {
    /// Radius of the capsule hemispheres and cylinder.
    pub radius: f32,
    /// Half-height of the inner cylindrical segment between the two hemisphere centers.
    ///
    /// The total height of the capsule is `2.0 * (half_height + radius)`.
    pub half_height: f32,
    /// Normalized world up axis used for slope, step, and snap calculations.
    pub up: Vec3,
    /// Maximum angle (in radians) from `up` that is considered walkable ground.
    pub max_slope_angle_rad: f32,
    /// Maximum vertical obstacle height the controller may automatically step onto.
    pub step_height: f32,
    /// Maximum downward distance to snap the capsule onto walkable ground when previously grounded.
    pub snap_distance: f32,
    /// Clearance maintained from contacted surfaces to avoid numerical penetration and jitter.
    pub skin_width: f32,
    /// Maximum number of collide-and-slide iterations performed in a single move.
    pub max_slides: usize,
    /// Displacement threshold below which motion is ignored.
    pub min_move_distance: f32,
}

impl Default for CharacterControllerConfig {
    fn default() -> Self {
        Self {
            radius: 0.35,
            half_height: 0.55,
            up: Vec3::Y,
            max_slope_angle_rad: 45.0_f32.to_radians(),
            step_height: 0.35,
            snap_distance: 0.25,
            skin_width: 0.02,
            max_slides: 4,
            min_move_distance: 1e-4,
        }
    }
}

impl CharacterControllerConfig {
    /// Returns the total height of the capsule (`2 * (half_height + radius)`).
    #[must_use]
    pub fn total_height(&self) -> f32 {
        2.0 * (self.half_height + self.radius)
    }

    /// Returns the minimum `normal.dot(up)` value required for a surface to be walkable.
    #[must_use]
    pub fn min_ground_normal_dot(&self) -> f32 {
        self.max_slope_angle_rad
            .clamp(0.0, core::f32::consts::FRAC_PI_2)
            .cos()
    }

    /// Returns the sanitized unit up vector, falling back to [`Vec3::Y`] if degenerate.
    #[must_use]
    pub fn normalized_up(&self) -> Vec3 {
        let up = self.up.normalize_or_zero();
        if up.length_squared() > 0.0 {
            up
        } else {
            Vec3::Y
        }
    }

    /// Returns `true` if all dimensions and numeric parameters are finite and valid.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.radius.is_finite()
            && self.radius > 0.0
            && self.half_height.is_finite()
            && self.half_height >= 0.0
            && self.up.is_finite()
            && self.up.length_squared() > 0.0
            && self.max_slope_angle_rad.is_finite()
            && (0.0..=core::f32::consts::FRAC_PI_2).contains(&self.max_slope_angle_rad)
            && self.step_height.is_finite()
            && self.step_height >= 0.0
            && self.snap_distance.is_finite()
            && self.snap_distance >= 0.0
            && self.skin_width.is_finite()
            && self.skin_width >= 0.0
            && self.max_slides > 0
            && self.min_move_distance.is_finite()
            && self.min_move_distance >= 0.0
    }
}

/// Ground contact classification produced after a movement step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GroundState {
    /// No ground surface is within contact distance.
    #[default]
    Airborne,
    /// Standing on a surface whose slope is within `max_slope_angle_rad`.
    Grounded,
    /// Touching a surface below the capsule that is steeper than `max_slope_angle_rad`.
    SteepSlope,
}

/// World-space capsule shape passed to [`CollisionWorld`] queries.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CapsuleShape {
    /// World-space center of the capsule.
    pub center: Vec3,
    /// Capsule radius.
    pub radius: f32,
    /// Half-height of the cylindrical core between hemisphere centers.
    pub half_height: f32,
    /// Normalized up axis of the capsule.
    pub up: Vec3,
}

impl CapsuleShape {
    /// Creates a new capsule shape with a normalized up axis (defaulting to [`Vec3::Y`]).
    #[must_use]
    pub fn new(center: Vec3, radius: f32, half_height: f32, up: Vec3) -> Self {
        let norm_up = up.normalize_or_zero();
        Self {
            center,
            radius,
            half_height,
            up: if norm_up.length_squared() > 0.0 {
                norm_up
            } else {
                Vec3::Y
            },
        }
    }

    /// Creates a capsule shape from its bottommost feet point.
    #[must_use]
    pub fn from_feet(feet: Vec3, radius: f32, half_height: f32, up: Vec3) -> Self {
        let norm_up = up.normalize_or_zero();
        let axis = if norm_up.length_squared() > 0.0 {
            norm_up
        } else {
            Vec3::Y
        };
        Self {
            center: feet + axis * (half_height + radius),
            radius,
            half_height,
            up: axis,
        }
    }

    /// Returns the center of the lower hemisphere.
    #[must_use]
    pub fn bottom_center(&self) -> Vec3 {
        self.center - self.up * self.half_height
    }

    /// Returns the center of the upper hemisphere.
    #[must_use]
    pub fn top_center(&self) -> Vec3 {
        self.center + self.up * self.half_height
    }

    /// Returns the lowest point on the capsule along `-up`.
    #[must_use]
    pub fn feet_position(&self) -> Vec3 {
        self.center - self.up * (self.half_height + self.radius)
    }

    /// Returns a copy of this capsule translated by `offset`.
    #[must_use]
    pub fn translated(&self, offset: Vec3) -> Self {
        Self {
            center: self.center + offset,
            ..*self
        }
    }
}

/// Result of a capsule sweep query against a [`CollisionWorld`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SweepHit {
    /// Travel distance along the normalized cast direction before contact.
    pub distance: f32,
    /// World-space contact point on the hit surface.
    pub point: Vec3,
    /// Outward-facing unit normal of the hit surface.
    pub normal: Vec3,
    /// True if the capsule was already overlapping the geometry at distance `0`.
    pub started_overlapping: bool,
}

/// Collision query interface required by [`CharacterController`].
///
/// Implement this trait for your physics scene, BVH, or spatial grid.
pub trait CollisionWorld {
    /// Sweeps `capsule` along unit `direction` up to `max_distance`.
    ///
    /// Returns the closest hit with `distance` in `[0.0, max_distance]`, or `None` if clear.
    fn cast_capsule(
        &self,
        capsule: &CapsuleShape,
        direction: Vec3,
        max_distance: f32,
    ) -> Option<SweepHit>;

    /// Optionally computes a minimum translation vector to push `capsule` out of overlap.
    ///
    /// Returns `None` if the capsule is not overlapping or if depenetration is unsupported.
    fn compute_penetration(&self, _capsule: &CapsuleShape) -> Option<Vec3> {
        None
    }
}

/// Detailed outcome of a single [`CharacterController::move_and_slide`] call.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct MoveReport {
    /// Final world-space center position of the capsule.
    pub position: Vec3,
    /// Final world-space feet position of the capsule.
    pub feet_position: Vec3,
    /// Net displacement applied during the call (`final_position - initial_position`).
    pub applied_motion: Vec3,
    /// Resulting ground contact classification.
    pub ground_state: GroundState,
    /// Surface normal of the ground or steep slope beneath the capsule, if any.
    pub ground_normal: Option<Vec3>,
    /// Slope angle (in radians) of `ground_normal` relative to `up`, if any.
    pub ground_angle_rad: Option<f32>,
    /// True if the controller automatically stepped up onto a higher walkable surface.
    pub stepped_up: bool,
    /// Vertical height gained from stepping up during this move.
    pub step_up_amount: f32,
    /// True if the controller snapped downward to stay grounded.
    pub snapped_to_ground: bool,
    /// True if the controller collided with a wall or unwalkable steep slope.
    pub hit_wall: bool,
    /// True if the controller collided with a ceiling.
    pub hit_ceiling: bool,
    /// Number of collide-and-slide iterations executed.
    pub slide_iterations: usize,
}

/// Kinematic capsule character controller.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CharacterController {
    /// Controller configuration parameters.
    pub config: CharacterControllerConfig,
    /// Current world-space center of the capsule.
    pub position: Vec3,
    /// Current ground contact state.
    pub ground_state: GroundState,
    /// Surface normal of the ground/slope contact from the latest move, if any.
    pub ground_normal: Option<Vec3>,
    /// Whether the controller was grounded at the start of the most recent move.
    pub was_grounded: bool,
}

impl CharacterController {
    /// Creates a new controller whose capsule center is at `position`.
    #[must_use]
    pub fn new(config: CharacterControllerConfig, position: Vec3) -> Self {
        Self {
            config,
            position,
            ground_state: GroundState::Airborne,
            ground_normal: None,
            was_grounded: false,
        }
    }

    /// Creates a new controller whose bottommost feet point is at `feet_position`.
    #[must_use]
    pub fn from_feet_position(config: CharacterControllerConfig, feet_position: Vec3) -> Self {
        let up = config.normalized_up();
        let center = feet_position + up * (config.half_height + config.radius);
        Self::new(config, center)
    }

    /// Returns the controller's current world-space [`CapsuleShape`].
    #[must_use]
    pub fn capsule(&self) -> CapsuleShape {
        CapsuleShape::new(
            self.position,
            self.config.radius,
            self.config.half_height,
            self.config.normalized_up(),
        )
    }

    /// Returns the current world-space position of the bottom of the capsule.
    #[must_use]
    pub fn feet_position(&self) -> Vec3 {
        self.position - self.config.normalized_up() * (self.config.half_height + self.config.radius)
    }

    /// Teleports the capsule center to `position` without collision checks.
    pub fn set_position(&mut self, position: Vec3) {
        self.position = position;
    }

    /// Teleports the capsule so its feet rest at `feet_position` without collision checks.
    pub fn set_feet_position(&mut self, feet_position: Vec3) {
        let up = self.config.normalized_up();
        self.position = feet_position + up * (self.config.half_height + self.config.radius);
    }

    /// Returns `true` if the controller is currently standing on walkable ground.
    #[must_use]
    pub fn is_grounded(&self) -> bool {
        self.ground_state == GroundState::Grounded
    }

    /// Returns `true` if `normal` represents a walkable surface under the current config.
    #[must_use]
    pub fn is_walkable(&self, normal: Vec3) -> bool {
        is_normal_walkable(
            normal,
            self.config.normalized_up(),
            self.config.max_slope_angle_rad,
        )
    }

    /// Moves the capsule by `motion` using collide-and-slide, step-up, and ground snap.
    pub fn move_and_slide<W: CollisionWorld>(&mut self, world: &W, motion: Vec3) -> MoveReport {
        let up = self.config.normalized_up();
        let skin = self.config.skin_width.max(0.0);
        let min_dist = self.config.min_move_distance.max(0.0);
        let start_position = self.position;

        let mut report = MoveReport::default();
        self.was_grounded = self.ground_state == GroundState::Grounded;

        // 1. Optional depenetration pass before sweeping.
        if let Some(mtv) = world.compute_penetration(&self.capsule())
            && mtv.is_finite()
            && mtv.length_squared() > min_dist * min_dist
        {
            self.position += mtv;
        }

        let vertical_motion = motion.dot(up);
        let mut remaining = motion;
        let mut plane_normals: [Vec3; 2] = [Vec3::ZERO; 2];
        let mut plane_count = 0usize;

        // 2. Collide-and-slide loop.
        for iter in 0..self.config.max_slides {
            let rem_len = remaining.length();
            if !rem_len.is_finite() || rem_len <= min_dist {
                break;
            }
            let dir = remaining / rem_len;
            report.slide_iterations = iter + 1;

            let capsule = self.capsule();
            let Some(hit) = world.cast_capsule(&capsule, dir, rem_len + skin) else {
                self.position += remaining;
                break;
            };

            let normal = hit.normal.normalize_or_zero();
            if normal.length_squared() == 0.0 {
                break;
            }

            let safe_dist = if hit.started_overlapping {
                0.0
            } else {
                (hit.distance - skin).clamp(0.0, rem_len)
            };

            if safe_dist > 0.0 {
                self.position += dir * safe_dist;
            }

            let leftover = (rem_len - safe_dist).max(0.0);
            remaining = dir * leftover;

            let normal_dot_up = normal.dot(up);
            let is_walkable = normal_dot_up >= self.config.min_ground_normal_dot();
            let is_ceiling = normal_dot_up <= CEILING_NORMAL_DOT_THRESHOLD;
            let is_steep_slope = normal_dot_up > 0.0 && !is_walkable;

            if is_ceiling {
                report.hit_ceiling = true;
            } else if !is_walkable {
                report.hit_wall = true;
            }

            // Attempt automatic step-up when hitting a wall or steep obstacle while grounded.
            if self.was_grounded && !is_walkable && !is_ceiling && self.config.step_height > 0.0 {
                let horiz = horizontalize(remaining, up);
                let horiz_len = horiz.length();
                if horiz_len > min_dist
                    && let Some(step_result) =
                        self.try_step_up(world, horiz / horiz_len, horiz_len, up)
                {
                    self.position = step_result.position;
                    report.stepped_up = true;
                    report.step_up_amount = report.step_up_amount.max(step_result.height_gained);
                    report.ground_normal = Some(step_result.ground_normal);

                    let next_horiz_len = (horiz_len - step_result.forward_distance).max(0.0);
                    remaining = (horiz / horiz_len) * next_horiz_len + up * remaining.dot(up);
                    plane_count = 0;
                    continue;
                }
            }

            // Compute slide vector with wall/steep-slope handling and two-plane crease projection.
            let effective_normal = if is_steep_slope && remaining.dot(up) >= 0.0 {
                let horiz_n = horizontalize(normal, up).normalize_or_zero();
                if horiz_n.length_squared() > 0.0 {
                    horiz_n
                } else {
                    normal
                }
            } else {
                normal
            };

            if plane_count == 0 {
                remaining = project_onto_plane(remaining, effective_normal);
                plane_normals[0] = effective_normal;
                plane_count = 1;
            } else if plane_count == 1 {
                if plane_normals[0].dot(effective_normal) > 0.999 {
                    remaining = project_onto_plane(remaining, effective_normal);
                } else {
                    let crease = plane_normals[0].cross(effective_normal).normalize_or_zero();
                    if crease.length_squared() > 0.0 {
                        remaining = crease * remaining.dot(crease);
                        plane_normals[1] = effective_normal;
                        plane_count = 2;
                    } else {
                        remaining = Vec3::ZERO;
                    }
                }
            } else {
                // Three distinct blocking planes: stop to avoid corner oscillation.
                remaining = Vec3::ZERO;
            }
        }

        // 3. Ground probe and optional downward ground snap.
        let moving_upward = vertical_motion > min_dist;
        if moving_upward && !report.stepped_up {
            self.ground_state = GroundState::Airborne;
            self.ground_normal = None;
        } else {
            let probe_dist = if self.was_grounded && self.config.snap_distance > 0.0 {
                self.config.snap_distance + skin
            } else {
                skin * 2.0 + min_dist
            };

            let capsule = self.capsule();
            if let Some(hit) = world.cast_capsule(&capsule, -up, probe_dist) {
                let normal = hit.normal.normalize_or_zero();
                let walkable = self.is_walkable(normal);
                let contact_dist = (hit.distance - skin).max(0.0);

                if contact_dist <= skin * 2.0 + min_dist {
                    self.ground_state = if walkable {
                        GroundState::Grounded
                    } else {
                        GroundState::SteepSlope
                    };
                    self.ground_normal = Some(normal);
                } else if self.was_grounded && walkable && contact_dist <= self.config.snap_distance
                {
                    self.position -= up * contact_dist;
                    report.snapped_to_ground = true;
                    self.ground_state = GroundState::Grounded;
                    self.ground_normal = Some(normal);
                } else {
                    self.ground_state = GroundState::Airborne;
                    self.ground_normal = None;
                }
            } else {
                self.ground_state = GroundState::Airborne;
                self.ground_normal = None;
            }
        }

        report.position = self.position;
        report.feet_position = self.feet_position();
        report.applied_motion = self.position - start_position;
        report.ground_state = self.ground_state;
        report.ground_normal = self.ground_normal;
        report.ground_angle_rad = self.ground_normal.map(|n| slope_angle_from_up(n, up));
        report
    }

    fn try_step_up<W: CollisionWorld>(
        &self,
        world: &W,
        horiz_dir: Vec3,
        horiz_len: f32,
        up: Vec3,
    ) -> Option<StepUpResult> {
        let skin = self.config.skin_width.max(0.0);
        let min_dist = self.config.min_move_distance.max(0.0);
        let start_capsule = self.capsule();

        // Cast upward to see how much clearance we have before hitting a ceiling.
        let max_up = self.config.step_height;
        let up_dist = match world.cast_capsule(&start_capsule, up, max_up + skin) {
            Some(hit) => {
                if hit.started_overlapping {
                    0.0
                } else {
                    (hit.distance - skin).clamp(0.0, max_up)
                }
            }
            None => max_up,
        };

        if up_dist <= min_dist {
            return None;
        }

        // Cast forward at the raised height.
        let raised = start_capsule.translated(up * up_dist);
        let forward_distance = match world.cast_capsule(&raised, horiz_dir, horiz_len + skin) {
            Some(hit) => {
                if hit.started_overlapping {
                    0.0
                } else {
                    (hit.distance - skin).clamp(0.0, horiz_len)
                }
            }
            None => horiz_len,
        };

        if forward_distance <= min_dist {
            return None;
        }

        // Cast downward to land cleanly on the top of the step.
        let step_over = raised.translated(horiz_dir * forward_distance);
        let down_cast_dist = up_dist + skin * 2.0;
        let land_hit = world.cast_capsule(&step_over, -up, down_cast_dist)?;
        let land_normal = land_hit.normal.normalize_or_zero();
        if !self.is_walkable(land_normal) {
            return None;
        }

        let down_dist = if land_hit.started_overlapping {
            0.0
        } else {
            (land_hit.distance - skin).clamp(0.0, down_cast_dist)
        };

        let final_pos = step_over.center - up * down_dist;
        let height_gained = (final_pos - self.position).dot(up);
        if height_gained < -skin {
            return None;
        }

        Some(StepUpResult {
            position: final_pos,
            forward_distance,
            height_gained: height_gained.max(0.0),
            ground_normal: land_normal,
        })
    }
}

struct StepUpResult {
    position: Vec3,
    forward_distance: f32,
    height_gained: f32,
    ground_normal: Vec3,
}

/// Projects `vector` onto the plane perpendicular to unit `normal`.
#[must_use]
pub fn project_onto_plane(vector: Vec3, normal: Vec3) -> Vec3 {
    vector - normal * vector.dot(normal)
}

/// Removes the component of `vector` parallel to normalized `up`.
#[must_use]
pub fn horizontalize(vector: Vec3, up: Vec3) -> Vec3 {
    vector - up * vector.dot(up)
}

/// Returns the angle in radians between surface `normal` and `up` (in `[0, PI]`).
#[must_use]
pub fn slope_angle_from_up(normal: Vec3, up: Vec3) -> f32 {
    let n = normal.normalize_or_zero();
    let u = up.normalize_or_zero();
    if n.length_squared() == 0.0 || u.length_squared() == 0.0 {
        return core::f32::consts::FRAC_PI_2;
    }
    n.dot(u).clamp(-1.0, 1.0).acos()
}

/// Returns `true` if the angle between `normal` and `up` is at most `max_slope_angle_rad`.
#[must_use]
pub fn is_normal_walkable(normal: Vec3, up: Vec3, max_slope_angle_rad: f32) -> bool {
    let n = normal.normalize_or_zero();
    let u = up.normalize_or_zero();
    if n.length_squared() == 0.0 || u.length_squared() == 0.0 {
        return false;
    }
    let min_dot = max_slope_angle_rad
        .clamp(0.0, core::f32::consts::FRAC_PI_2)
        .cos();
    n.dot(u) >= min_dot
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Simple analytic test world supporting infinite planes and axis-aligned boxes.
    struct TestWorld {
        planes: Vec<(Vec3, f32)>, // (unit normal, signed offset: normal.dot(p) = offset)
        boxes: Vec<(Vec3, Vec3)>, // (min, max)
    }

    impl TestWorld {
        fn new() -> Self {
            Self {
                planes: Vec::new(),
                boxes: Vec::new(),
            }
        }

        fn with_plane(mut self, normal: Vec3, point_on_plane: Vec3) -> Self {
            let n = normal.normalize();
            self.planes.push((n, n.dot(point_on_plane)));
            self
        }

        fn with_box(mut self, min: Vec3, max: Vec3) -> Self {
            self.boxes.push((min, max));
            self
        }

        /// Sweeps a vertical capsule against a plane analytically.
        fn cast_plane(
            capsule: &CapsuleShape,
            direction: Vec3,
            max_distance: f32,
            normal: Vec3,
            offset: f32,
        ) -> Option<SweepHit> {
            // Support point of the capsule along -normal (deepest point into the plane).
            let half_ext = capsule.up.dot(normal).abs() * capsule.half_height + capsule.radius;
            let dist_to_plane = normal.dot(capsule.center) - offset - half_ext;

            if dist_to_plane < -1e-4 {
                // Already overlapping; report hit only if moving further into the plane.
                if normal.dot(direction) < -1e-6 {
                    return Some(SweepHit {
                        distance: 0.0,
                        point: capsule.center - normal * (offset + half_ext),
                        normal,
                        started_overlapping: true,
                    });
                }
                return None;
            }

            let denom = normal.dot(direction);
            if denom >= -1e-6 {
                return None;
            }

            let t = (dist_to_plane / -denom).max(0.0);
            if t <= max_distance {
                let hit_center = capsule.center + direction * t;
                Some(SweepHit {
                    distance: t,
                    point: hit_center - normal * half_ext,
                    normal,
                    started_overlapping: false,
                })
            } else {
                None
            }
        }

        /// Conservative swept-AABB approximation of a vertical capsule against an AABB.
        fn cast_box(
            capsule: &CapsuleShape,
            direction: Vec3,
            max_distance: f32,
            bmin: Vec3,
            bmax: Vec3,
        ) -> Option<SweepHit> {
            // Expand the box by the capsule's bounding half-extents (exact for vertical walls & flat tops).
            let ext = Vec3::new(
                capsule.radius,
                capsule.half_height + capsule.radius,
                capsule.radius,
            );
            let emin = bmin - ext;
            let emax = bmax + ext;

            let origin = capsule.center;
            let mut t_min = 0.0_f32;
            let mut t_max = max_distance;
            let mut hit_normal = Vec3::ZERO;

            // Check starting overlap.
            let inside = origin.x > emin.x
                && origin.x < emax.x
                && origin.y > emin.y
                && origin.y < emax.y
                && origin.z > emin.z
                && origin.z < emax.z;

            if inside {
                // Compute closest face normal pointing outward.
                let faces = [
                    (origin.x - emin.x, -Vec3::X),
                    (emax.x - origin.x, Vec3::X),
                    (origin.y - emin.y, -Vec3::Y),
                    (emax.y - origin.y, Vec3::Y),
                    (origin.z - emin.z, -Vec3::Z),
                    (emax.z - origin.z, Vec3::Z),
                ];
                let mut best_pen = f32::INFINITY;
                let mut best_n = Vec3::Y;
                for (pen, n) in faces {
                    if pen < best_pen {
                        best_pen = pen;
                        best_n = n;
                    }
                }
                if best_n.dot(direction) < -1e-6 {
                    return Some(SweepHit {
                        distance: 0.0,
                        point: origin,
                        normal: best_n,
                        started_overlapping: true,
                    });
                }
                return None;
            }

            for axis in 0..3 {
                let o = origin[axis];
                let d = direction[axis];
                let lo = emin[axis];
                let hi = emax[axis];

                if d.abs() < 1e-8 {
                    if o < lo || o > hi {
                        return None;
                    }
                } else {
                    let inv_d = 1.0 / d;
                    let mut t1 = (lo - o) * inv_d;
                    let mut t2 = (hi - o) * inv_d;
                    let mut n = Vec3::ZERO;
                    n[axis] = if d > 0.0 { -1.0 } else { 1.0 };

                    if t1 > t2 {
                        core::mem::swap(&mut t1, &mut t2);
                    }

                    if t1 > t_min {
                        t_min = t1;
                        hit_normal = n;
                    }
                    t_max = t_max.min(t2);

                    if t_min > t_max {
                        return None;
                    }
                }
            }

            if t_min <= max_distance && hit_normal.length_squared() > 0.0 {
                Some(SweepHit {
                    distance: t_min,
                    point: origin + direction * t_min,
                    normal: hit_normal,
                    started_overlapping: false,
                })
            } else {
                None
            }
        }
    }

    impl CollisionWorld for TestWorld {
        fn cast_capsule(
            &self,
            capsule: &CapsuleShape,
            direction: Vec3,
            max_distance: f32,
        ) -> Option<SweepHit> {
            let mut closest: Option<SweepHit> = None;

            for &(n, offset) in &self.planes {
                if let Some(hit) = Self::cast_plane(capsule, direction, max_distance, n, offset)
                    && closest.is_none_or(|c| hit.distance < c.distance)
                {
                    closest = Some(hit);
                }
            }

            for &(bmin, bmax) in &self.boxes {
                if let Some(hit) = Self::cast_box(capsule, direction, max_distance, bmin, bmax)
                    && closest.is_none_or(|c| hit.distance < c.distance)
                {
                    closest = Some(hit);
                }
            }

            closest
        }
    }

    #[test]
    fn config_validation_and_helpers() {
        let cfg = CharacterControllerConfig::default();
        assert!(cfg.is_valid());
        assert!((cfg.total_height() - 1.8).abs() < 1e-5);
        assert!((cfg.min_ground_normal_dot() - 45.0_f32.to_radians().cos()).abs() < 1e-5);

        let mut bad = cfg;
        bad.radius = 0.0;
        assert!(!bad.is_valid());

        let mut bad_slope = cfg;
        bad_slope.max_slope_angle_rad = 2.0; // > PI/2
        assert!(!bad_slope.is_valid());

        let mut zero_up = cfg;
        zero_up.up = Vec3::ZERO;
        assert!(!zero_up.is_valid());
        assert_eq!(zero_up.normalized_up(), Vec3::Y);
    }

    #[test]
    fn walks_on_flat_ground_and_stays_grounded() {
        let world = TestWorld::new().with_plane(Vec3::Y, Vec3::ZERO);
        let cfg = CharacterControllerConfig::default();
        let mut ctrl = CharacterController::from_feet_position(cfg, Vec3::ZERO);

        let report = ctrl.move_and_slide(&world, Vec3::new(1.0, -0.05, 0.5));
        assert_eq!(report.ground_state, GroundState::Grounded);
        assert!(ctrl.is_grounded());
        assert!((report.feet_position.x - 1.0).abs() < 0.05);
        assert!((report.feet_position.z - 0.5).abs() < 0.05);
        assert!(report.feet_position.y >= -0.01 && report.feet_position.y <= cfg.skin_width * 2.0);
        assert!(!report.hit_wall);
        assert!(!report.stepped_up);
    }

    #[test]
    fn climbs_walkable_slope() {
        let slope_angle = 30.0_f32.to_radians();
        let normal = Vec3::new(-slope_angle.sin(), slope_angle.cos(), 0.0).normalize();
        let world = TestWorld::new().with_plane(normal, Vec3::ZERO);

        let cfg = CharacterControllerConfig {
            max_slope_angle_rad: 45.0_f32.to_radians(),
            ..Default::default()
        };
        let mut ctrl = CharacterController::from_feet_position(cfg, Vec3::new(0.0, 0.12, 0.0));

        // Walk horizontally into the 30-degree slope.
        let report = ctrl.move_and_slide(&world, Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(report.ground_state, GroundState::Grounded);
        assert!(!report.hit_wall);
        assert!(report.feet_position.x > 0.5);
        assert!(report.feet_position.y > 0.25);
        assert!((report.ground_angle_rad.unwrap() - slope_angle).abs() < 0.01);
    }

    #[test]
    fn cannot_climb_steep_slope_and_slides_along_face() {
        let steep_angle = 65.0_f32.to_radians();
        let normal = Vec3::new(-steep_angle.sin(), steep_angle.cos(), 0.0).normalize();
        let world = TestWorld::new()
            .with_plane(Vec3::Y, Vec3::ZERO)
            .with_plane(normal, Vec3::ZERO);

        let cfg = CharacterControllerConfig {
            max_slope_angle_rad: 45.0_f32.to_radians(),
            ..Default::default()
        };
        let mut ctrl = CharacterController::from_feet_position(cfg, Vec3::new(-0.5, 0.02, 0.0));
        // Seed as grounded on the flat plane.
        let _ = ctrl.move_and_slide(&world, Vec3::new(0.0, -0.05, 0.0));
        assert!(ctrl.is_grounded());

        // Move diagonally into the steep slope (+X and +Z).
        let start_y = ctrl.feet_position().y;
        let report = ctrl.move_and_slide(&world, Vec3::new(1.0, 0.0, 1.0));
        assert!(report.hit_wall);
        // Should slide along Z without climbing significantly up the steep slope.
        assert!(report.feet_position.z > 0.8);
        assert!((report.feet_position.y - start_y).abs() < 0.05);
    }

    #[test]
    fn wall_slide_and_corner_crease_stop() {
        let world = TestWorld::new()
            .with_plane(Vec3::Y, Vec3::ZERO)
            .with_box(Vec3::new(1.0, 0.0, -5.0), Vec3::new(2.0, 3.0, 5.0)); // wall at x = 1.0

        let cfg = CharacterControllerConfig::default();
        let mut ctrl = CharacterController::from_feet_position(cfg, Vec3::new(0.4, 0.02, 0.0));

        // Walk diagonally into wall at x = 1.0.
        let report = ctrl.move_and_slide(&world, Vec3::new(1.0, 0.0, 1.5));
        assert!(report.hit_wall);
        assert!((report.feet_position.z - 1.5).abs() < 0.05);
        assert!(report.feet_position.x <= 1.0 - cfg.radius + 0.01);

        // Now add a second perpendicular wall forming a corner at (x=1, z=2).
        let corner_world = TestWorld::new()
            .with_plane(Vec3::Y, Vec3::ZERO)
            .with_box(Vec3::new(1.0, 0.0, -5.0), Vec3::new(2.0, 3.0, 5.0))
            .with_box(Vec3::new(-5.0, 0.0, 2.0), Vec3::new(5.0, 3.0, 3.0));

        let mut corner_ctrl =
            CharacterController::from_feet_position(cfg, Vec3::new(0.5, 0.02, 1.5));
        let corner_report = corner_ctrl.move_and_slide(&corner_world, Vec3::new(1.0, 0.0, 1.0));
        assert!(corner_report.hit_wall);
        assert!(corner_report.feet_position.x <= 1.0 - cfg.radius + 0.01);
        assert!(corner_report.feet_position.z <= 2.0 - cfg.radius + 0.01);
    }

    #[test]
    fn steps_up_onto_low_ledge() {
        let world = TestWorld::new()
            .with_plane(Vec3::Y, Vec3::ZERO)
            .with_box(Vec3::new(0.6, 0.0, -2.0), Vec3::new(3.0, 0.30, 2.0)); // 0.30m high step

        let cfg = CharacterControllerConfig {
            step_height: 0.35,
            ..Default::default()
        };
        let mut ctrl = CharacterController::from_feet_position(cfg, Vec3::new(0.0, 0.02, 0.0));
        let _ = ctrl.move_and_slide(&world, Vec3::new(0.0, -0.05, 0.0));
        assert!(ctrl.is_grounded());

        let report = ctrl.move_and_slide(&world, Vec3::new(1.2, 0.0, 0.0));
        assert!(report.stepped_up);
        assert!(report.step_up_amount > 0.2);
        assert!(report.feet_position.x > 0.8);
        assert!((report.feet_position.y - 0.30).abs() < 0.05);
        assert_eq!(report.ground_state, GroundState::Grounded);
    }

    #[test]
    fn does_not_step_up_onto_tall_wall() {
        let world = TestWorld::new()
            .with_plane(Vec3::Y, Vec3::ZERO)
            .with_box(Vec3::new(0.6, 0.0, -2.0), Vec3::new(3.0, 0.80, 2.0)); // 0.80m > 0.35m

        let cfg = CharacterControllerConfig {
            step_height: 0.35,
            ..Default::default()
        };
        let mut ctrl = CharacterController::from_feet_position(cfg, Vec3::new(0.0, 0.02, 0.0));
        let _ = ctrl.move_and_slide(&world, Vec3::new(0.0, -0.05, 0.0));
        assert!(ctrl.is_grounded());

        let report = ctrl.move_and_slide(&world, Vec3::new(1.2, 0.0, 0.0));
        assert!(!report.stepped_up);
        assert!(report.hit_wall);
        assert!(report.feet_position.x <= 0.6 - cfg.radius + 0.01);
        assert!(report.feet_position.y < 0.05);
    }

    #[test]
    fn ground_snap_down_small_drop_and_release_on_jump() {
        let world = TestWorld::new().with_plane(Vec3::Y, Vec3::ZERO);
        let cfg = CharacterControllerConfig {
            snap_distance: 0.25,
            ..Default::default()
        };
        let mut ctrl = CharacterController::from_feet_position(cfg, Vec3::new(0.0, 0.02, 0.0));
        let _ = ctrl.move_and_slide(&world, Vec3::new(0.0, -0.05, 0.0));
        assert!(ctrl.is_grounded());

        // Move slightly above ground without upward motion -> snaps back down.
        ctrl.set_feet_position(Vec3::new(0.0, 0.15, 0.0));
        let snap_report = ctrl.move_and_slide(&world, Vec3::new(0.2, 0.0, 0.0));
        assert!(snap_report.snapped_to_ground);
        assert_eq!(snap_report.ground_state, GroundState::Grounded);
        assert!(snap_report.feet_position.y <= cfg.skin_width * 2.0);

        // Jump upward -> should become airborne and NOT snap back down.
        let jump_report = ctrl.move_and_slide(&world, Vec3::new(0.0, 0.2, 0.0));
        assert!(!jump_report.snapped_to_ground);
        assert_eq!(jump_report.ground_state, GroundState::Airborne);
        assert!(!ctrl.is_grounded());
    }

    #[test]
    fn ceiling_collision_halts_upward_motion() {
        let world = TestWorld::new()
            .with_plane(Vec3::Y, Vec3::ZERO)
            .with_plane(-Vec3::Y, Vec3::new(0.0, 2.2, 0.0)); // ceiling at y = 2.2

        let cfg = CharacterControllerConfig::default(); // total_height = 1.8
        let mut ctrl = CharacterController::from_feet_position(cfg, Vec3::new(0.0, 0.02, 0.0));

        let report = ctrl.move_and_slide(&world, Vec3::new(0.0, 1.0, 0.0));
        assert!(report.hit_ceiling);
        let top_y = report.feet_position.y + cfg.total_height();
        assert!(top_y <= 2.2 + 0.01);
    }

    #[test]
    fn zero_motion_is_noop() {
        let world = TestWorld::new().with_plane(Vec3::Y, Vec3::ZERO);
        let cfg = CharacterControllerConfig::default();
        let mut ctrl = CharacterController::from_feet_position(cfg, Vec3::new(1.0, 0.02, 2.0));

        let report = ctrl.move_and_slide(&world, Vec3::ZERO);
        assert_eq!(report.slide_iterations, 0);
        assert_eq!(report.applied_motion, Vec3::ZERO);
        assert_eq!(report.ground_state, GroundState::Grounded);
    }

    #[test]
    fn serde_round_trip() {
        let cfg = CharacterControllerConfig::default();
        let ctrl = CharacterController::from_feet_position(cfg, Vec3::new(1.0, 2.0, 3.0));
        let json = serde_json::to_string(&ctrl).expect("serialize controller");
        let decoded: CharacterController =
            serde_json::from_str(&json).expect("deserialize controller");
        assert_eq!(decoded, ctrl);
    }
}
