//! Secondary motion spring bone component for hair, capes, tails, and ribbons.
//!
//! Uses Verlet-style integration with configurable stiffness, drag, gravity,
//! external forces, a rigid bone-length constraint, and sphere collider
//! push-out resolution.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Epsilon threshold for degenerate vector normalization checks.
const EPSILON_SQ: f32 = 1.0e-12;

/// World-space sphere collider used to push spring bone tips out of bodies.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpringSphereCollider {
    /// Center of the sphere in world space.
    pub center: Vec3,
    /// Radius of the sphere in world units (clamped to `>= 0.0`).
    pub radius: f32,
}

impl Default for SpringSphereCollider {
    fn default() -> Self {
        Self {
            center: Vec3::ZERO,
            radius: 0.1,
        }
    }
}

impl SpringSphereCollider {
    /// Creates a new sphere collider, clamping negative radii to `0.0`.
    pub fn new(center: Vec3, radius: f32) -> Self {
        Self {
            center,
            radius: radius.max(0.0),
        }
    }

    /// Resolves penetration between a bone tip and this sphere.
    ///
    /// If `point` is closer to `self.center` than `self.radius + bone_radius`,
    /// it is pushed radially outward to the combined surface. When `point`
    /// coincides with `self.center`, it is pushed along `+Y`.
    pub fn resolve(&self, point: Vec3, bone_radius: f32) -> Vec3 {
        let min_dist = self.radius.max(0.0) + bone_radius.max(0.0);
        if min_dist <= 0.0 {
            return point;
        }

        let offset = point - self.center;
        let dist_sq = offset.length_squared();
        if dist_sq >= min_dist * min_dist {
            return point;
        }

        if dist_sq > EPSILON_SQ {
            self.center + offset / dist_sq.sqrt() * min_dist
        } else {
            self.center + Vec3::Y * min_dist
        }
    }
}

/// Component driving secondary spring-bone motion on a bone tip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpringBoneComponent {
    /// Enables or pauses simulation updates.
    pub enabled: bool,
    /// Hooke's-law restoring stiffness pulling the tip toward its rest pose.
    pub stiffness: f32,
    /// Velocity damping factor in `[0.0, 1.0]` applied each substep.
    pub drag: f32,
    /// World-space gravity acceleration vector.
    pub gravity: Vec3,
    /// Scalar multiplier applied to `gravity`.
    pub gravity_scale: f32,
    /// Constant external acceleration (e.g. wind) added during stepping.
    pub external_force: Vec3,
    /// Rigid distance maintained from the root joint to the bone tip.
    pub bone_length: f32,
    /// Collision radius of the bone tip against sphere colliders.
    pub radius: f32,
    /// Local-space rest direction vector pointing from root to tip.
    pub rest_local_dir: Vec3,
    /// Maximum frame delta time accepted per `step` call before clamping.
    pub max_step_dt: f32,
    /// Number of integration substeps performed per `step` call.
    pub substeps: u32,
    /// Current world-space position of the bone tip.
    pub current_tip: Vec3,
    /// Previous world-space position of the bone tip (for Verlet velocity).
    pub prev_tip: Vec3,
    /// Whether `current_tip` and `prev_tip` have been seeded for this bone.
    pub initialized: bool,
}

impl Default for SpringBoneComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            stiffness: 40.0,
            drag: 0.15,
            gravity: Vec3::new(0.0, -9.81, 0.0),
            gravity_scale: 1.0,
            external_force: Vec3::ZERO,
            bone_length: 0.5,
            radius: 0.05,
            rest_local_dir: Vec3::NEG_Y,
            max_step_dt: 1.0 / 30.0,
            substeps: 1,
            current_tip: Vec3::new(0.0, -0.5, 0.0),
            prev_tip: Vec3::new(0.0, -0.5, 0.0),
            initialized: false,
        }
    }
}

impl SpringBoneComponent {
    /// Creates a new spring bone with the given length, stiffness, and drag.
    pub fn new(bone_length: f32, stiffness: f32, drag: f32) -> Self {
        let mut comp = Self {
            bone_length: bone_length.max(0.0),
            stiffness: stiffness.max(0.0),
            drag: drag.clamp(0.0, 1.0),
            ..Self::default()
        };
        comp.current_tip = comp.rest_local_dir * comp.bone_length;
        comp.prev_tip = comp.current_tip;
        comp
    }

    /// Clamps numeric parameters to safe, valid simulation ranges.
    pub fn clamp_parameters(&mut self) {
        self.stiffness = self.stiffness.max(0.0);
        self.drag = self.drag.clamp(0.0, 1.0);
        self.bone_length = self.bone_length.max(0.0);
        self.radius = self.radius.max(0.0);
        self.max_step_dt = self.max_step_dt.max(0.0);
        self.substeps = self.substeps.max(1);
    }

    /// Returns the normalized rest direction in world space for `root_rot`.
    ///
    /// Falls back to `Vec3::NEG_Y` if `rest_local_dir` is near zero.
    pub fn rest_world_dir(&self, root_rot: Quat) -> Vec3 {
        let dir = root_rot * self.rest_local_dir;
        if dir.length_squared() > EPSILON_SQ {
            dir.normalize()
        } else {
            Vec3::NEG_Y
        }
    }

    /// Returns the ideal rest tip position in world space.
    pub fn rest_tip_position(&self, root_pos: Vec3, root_rot: Quat) -> Vec3 {
        root_pos + self.rest_world_dir(root_rot) * self.bone_length.max(0.0)
    }

    /// Resets the bone tip to its exact rest pose with zero velocity.
    pub fn reset(&mut self, root_pos: Vec3, root_rot: Quat) {
        let rest_tip = self.rest_tip_position(root_pos, root_rot);
        self.current_tip = rest_tip;
        self.prev_tip = rest_tip;
        self.initialized = true;
    }

    /// Injects an instantaneous positional velocity delta into the Verlet state.
    ///
    /// Shifts `prev_tip` opposite to `impulse` so the next step carries that
    /// displacement forward. Has no effect if the bone is not yet initialized.
    pub fn add_impulse(&mut self, impulse: Vec3) {
        if self.initialized && impulse.is_finite() {
            self.prev_tip -= impulse;
        }
    }

    /// Estimates the tip's current linear velocity from its Verlet displacement.
    pub fn tip_velocity(&self, dt: f32) -> Vec3 {
        if !self.initialized || dt <= 0.0 || !dt.is_finite() {
            Vec3::ZERO
        } else {
            (self.current_tip - self.prev_tip) / dt
        }
    }

    /// Returns the normalized world-space direction from `root_pos` to `current_tip`.
    ///
    /// Falls back to `rest_world_dir(root_rot)` if the bone has zero length.
    pub fn tip_direction(&self, root_pos: Vec3, root_rot: Quat) -> Vec3 {
        let dir = self.current_tip - root_pos;
        if dir.length_squared() > EPSILON_SQ {
            dir.normalize()
        } else {
            self.rest_world_dir(root_rot)
        }
    }

    /// Computes the world-space bone orientation that aims `rest_local_dir`
    /// toward the current simulated tip position.
    pub fn compute_rotation(&self, root_pos: Vec3, root_rot: Quat) -> Quat {
        let rest_dir = self.rest_world_dir(root_rot);
        let tip_dir = self.tip_direction(root_pos, root_rot);
        let delta = Quat::from_rotation_arc(rest_dir, tip_dir);
        (delta * root_rot).normalize()
    }

    /// Advances the spring bone simulation by `dt` seconds and returns the
    /// updated world-space tip position.
    ///
    /// On the first call (when `!self.initialized`), the tip is seeded at its
    /// rest pose without jumping.
    pub fn step(
        &mut self,
        root_pos: Vec3,
        root_rot: Quat,
        colliders: &[SpringSphereCollider],
        dt: f32,
    ) -> Vec3 {
        if !self.initialized {
            self.reset(root_pos, root_rot);
            return self.current_tip;
        }

        if !self.enabled || dt <= 0.0 || !dt.is_finite() {
            return self.current_tip;
        }

        let max_dt = self.max_step_dt.max(1.0e-6);
        let clamped_dt = dt.min(max_dt);
        let substeps = self.substeps.max(1);
        let sub_dt = clamped_dt / substeps as f32;
        let sub_dt_sq = sub_dt * sub_dt;

        let bone_len = self.bone_length.max(0.0);
        let stiffness = self.stiffness.max(0.0);
        let drag_factor = 1.0 - self.drag.clamp(0.0, 1.0);
        let bone_radius = self.radius.max(0.0);
        let rest_dir = self.rest_world_dir(root_rot);
        let rest_tip = root_pos + rest_dir * bone_len;
        let constant_accel = self.gravity * self.gravity_scale + self.external_force;

        for _ in 0..substeps {
            let velocity = (self.current_tip - self.prev_tip) * drag_factor;
            let spring_force = (rest_tip - self.current_tip) * stiffness;
            let accel = spring_force + constant_accel;

            let mut next_tip = self.current_tip + velocity + accel * sub_dt_sq;
            self.prev_tip = self.current_tip;

            // Enforce rigid bone length relative to the root joint.
            next_tip = Self::constrain_length(root_pos, next_tip, bone_len, rest_dir);

            // Resolve sphere colliders after length enforcement so tips never penetrate.
            for collider in colliders {
                next_tip = collider.resolve(next_tip, bone_radius);
            }

            self.current_tip = next_tip;
        }

        self.current_tip
    }

    fn constrain_length(root_pos: Vec3, tip: Vec3, bone_len: f32, fallback_dir: Vec3) -> Vec3 {
        if bone_len <= 0.0 {
            return root_pos;
        }
        let offset = tip - root_pos;
        let dist_sq = offset.length_squared();
        if dist_sq > EPSILON_SQ {
            root_pos + offset / dist_sq.sqrt() * bone_len
        } else {
            root_pos + fallback_dir * bone_len
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn default_and_reset_seed_tip_at_rest_position() {
        let mut bone = SpringBoneComponent::default();
        assert!(!bone.initialized);
        let root_pos = Vec3::new(1.0, 2.0, 3.0);
        let root_rot = Quat::IDENTITY;
        bone.reset(root_pos, root_rot);

        assert!(bone.initialized);
        let expected = root_pos + Vec3::NEG_Y * bone.bone_length;
        assert!((bone.current_tip - expected).length() < 1.0e-5);
        assert!((bone.prev_tip - expected).length() < 1.0e-5);
    }

    #[test]
    fn first_step_auto_initializes_without_moving() {
        let mut bone = SpringBoneComponent::new(0.8, 50.0, 0.2);
        let root_pos = Vec3::new(0.0, 1.5, 0.0);
        let tip = bone.step(root_pos, Quat::IDENTITY, &[], 1.0 / 60.0);

        assert!(bone.initialized);
        assert!((tip - bone.rest_tip_position(root_pos, Quat::IDENTITY)).length() < 1.0e-5);
    }

    #[test]
    fn disabled_or_invalid_dt_is_noop() {
        let mut bone = SpringBoneComponent::new(1.0, 30.0, 0.1);
        bone.reset(Vec3::ZERO, Quat::IDENTITY);
        let start = bone.current_tip;

        bone.enabled = false;
        assert_eq!(bone.step(Vec3::ZERO, Quat::IDENTITY, &[], 0.016), start);

        bone.enabled = true;
        assert_eq!(bone.step(Vec3::ZERO, Quat::IDENTITY, &[], 0.0), start);
        assert_eq!(bone.step(Vec3::ZERO, Quat::IDENTITY, &[], -0.016), start);
        assert_eq!(bone.step(Vec3::ZERO, Quat::IDENTITY, &[], f32::NAN), start);
        assert_eq!(
            bone.step(Vec3::ZERO, Quat::IDENTITY, &[], f32::INFINITY),
            start
        );
    }

    #[test]
    fn gravity_pulls_horizontal_bone_downward() {
        let mut bone = SpringBoneComponent::new(1.0, 5.0, 0.1);
        bone.rest_local_dir = Vec3::X;
        bone.reset(Vec3::ZERO, Quat::IDENTITY);
        assert!(approx_eq(bone.current_tip.y, 0.0, 1.0e-5));

        for _ in 0..30 {
            bone.step(Vec3::ZERO, Quat::IDENTITY, &[], 1.0 / 60.0);
        }

        assert!(bone.current_tip.y < -0.05);
        assert!(approx_eq(bone.current_tip.length(), 1.0, 1.0e-4));
    }

    #[test]
    fn stiffness_restores_displaced_bone_toward_rest() {
        let mut bone = SpringBoneComponent::new(1.0, 120.0, 0.25);
        bone.gravity_scale = 0.0;
        bone.reset(Vec3::ZERO, Quat::IDENTITY);

        // Displace horizontally while preserving unit length.
        bone.current_tip = Vec3::X;
        bone.prev_tip = Vec3::X;
        let initial_err = (bone.current_tip - bone.rest_tip_position(Vec3::ZERO, Quat::IDENTITY))
            .length();

        for _ in 0..60 {
            bone.step(Vec3::ZERO, Quat::IDENTITY, &[], 1.0 / 60.0);
        }

        let final_err = (bone.current_tip - bone.rest_tip_position(Vec3::ZERO, Quat::IDENTITY))
            .length();
        assert!(final_err < initial_err * 0.25);
    }

    #[test]
    fn drag_reduces_oscillation_energy() {
        let mut low_drag = SpringBoneComponent::new(1.0, 60.0, 0.0);
        let mut high_drag = SpringBoneComponent::new(1.0, 60.0, 0.6);
        low_drag.gravity_scale = 0.0;
        high_drag.gravity_scale = 0.0;

        low_drag.reset(Vec3::ZERO, Quat::IDENTITY);
        high_drag.reset(Vec3::ZERO, Quat::IDENTITY);

        low_drag.current_tip = Vec3::X;
        low_drag.prev_tip = Vec3::X;
        high_drag.current_tip = Vec3::X;
        high_drag.prev_tip = Vec3::X;

        let mut low_max_speed = 0.0_f32;
        let mut high_max_speed = 0.0_f32;
        let dt = 1.0 / 60.0;

        for _ in 0..120 {
            low_drag.step(Vec3::ZERO, Quat::IDENTITY, &[], dt);
            high_drag.step(Vec3::ZERO, Quat::IDENTITY, &[], dt);
            low_max_speed = low_max_speed.max(low_drag.tip_velocity(dt).length());
            high_max_speed = high_max_speed.max(high_drag.tip_velocity(dt).length());
        }

        assert!(high_max_speed < low_max_speed);
    }

    #[test]
    fn length_constraint_preserved_under_large_forces_and_root_motion() {
        let mut bone = SpringBoneComponent::new(0.75, 80.0, 0.1);
        bone.external_force = Vec3::new(50.0, 20.0, -30.0);
        bone.substeps = 4;
        bone.reset(Vec3::ZERO, Quat::IDENTITY);

        let mut root_pos = Vec3::ZERO;
        for i in 0..40 {
            root_pos.x = (i as f32) * 0.2;
            let tip = bone.step(root_pos, Quat::IDENTITY, &[], 1.0 / 60.0);
            assert!(approx_eq((tip - root_pos).length(), 0.75, 1.0e-4));
        }
    }

    #[test]
    fn zero_bone_length_collapses_to_root() {
        let mut bone = SpringBoneComponent::new(0.0, 40.0, 0.1);
        let root_pos = Vec3::new(3.0, 4.0, 5.0);
        bone.reset(root_pos, Quat::IDENTITY);
        bone.external_force = Vec3::new(10.0, 0.0, 0.0);

        let tip = bone.step(root_pos, Quat::IDENTITY, &[], 1.0 / 60.0);
        assert!((tip - root_pos).length() < 1.0e-5);
    }

    #[test]
    fn sphere_collider_pushes_tip_outside_combined_radius() {
        let mut bone = SpringBoneComponent::new(1.0, 50.0, 0.2);
        bone.radius = 0.1;
        bone.gravity_scale = 0.0;
        bone.reset(Vec3::ZERO, Quat::IDENTITY);

        // Place collider overlapping the rest tip (0, -1, 0).
        let collider = SpringSphereCollider::new(Vec3::new(0.1, -1.0, 0.0), 0.3);
        let tip = bone.step(Vec3::ZERO, Quat::IDENTITY, &[collider], 1.0 / 60.0);

        let min_allowed = collider.radius + bone.radius;
        assert!((tip - collider.center).length() >= min_allowed - 1.0e-5);
    }

    #[test]
    fn sphere_collider_coincident_center_uses_deterministic_push() {
        let collider = SpringSphereCollider::new(Vec3::new(1.0, 2.0, 3.0), 0.5);
        let resolved = collider.resolve(collider.center, 0.2);
        assert!((resolved - Vec3::new(1.0, 2.7, 3.0)).length() < 1.0e-5);
    }

    #[test]
    fn compute_rotation_aligns_rest_dir_to_tip() {
        let mut bone = SpringBoneComponent::new(1.0, 40.0, 0.1);
        bone.rest_local_dir = Vec3::NEG_Y;
        bone.reset(Vec3::ZERO, Quat::IDENTITY);
        bone.current_tip = Vec3::X;

        let rot = bone.compute_rotation(Vec3::ZERO, Quat::IDENTITY);
        let aimed = rot * bone.rest_local_dir;
        assert!((aimed - Vec3::X).length() < 1.0e-5);
    }

    #[test]
    fn add_impulse_injects_velocity() {
        let mut bone = SpringBoneComponent::new(1.0, 0.0, 0.0);
        bone.gravity_scale = 0.0;
        bone.reset(Vec3::ZERO, Quat::IDENTITY);
        bone.add_impulse(Vec3::new(0.1, 0.0, 0.0));

        let tip = bone.step(Vec3::ZERO, Quat::IDENTITY, &[], 1.0 / 60.0);
        assert!(tip.x > 0.05);
    }

    #[test]
    fn serde_json_round_trip() {
        let mut bone = SpringBoneComponent::new(0.65, 55.0, 0.25);
        bone.reset(Vec3::new(1.0, 2.0, 3.0), Quat::IDENTITY);
        bone.external_force = Vec3::new(0.5, 0.0, -0.2);

        let json = serde_json::to_string(&bone).expect("serialize spring bone");
        let decoded: SpringBoneComponent =
            serde_json::from_str(&json).expect("deserialize spring bone");
        assert_eq!(bone, decoded);

        let collider = SpringSphereCollider::new(Vec3::new(0.0, 1.0, 0.0), 0.25);
        let c_json = serde_json::to_string(&collider).expect("serialize collider");
        let c_decoded: SpringSphereCollider =
            serde_json::from_str(&c_json).expect("deserialize collider");
        assert_eq!(collider, c_decoded);
    }
}
