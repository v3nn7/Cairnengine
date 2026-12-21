//! Look-at constraint component with target offset, yaw/pitch limits, and smooth damping.

use glam::{Mat3, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

const DIR_EPSILON_SQ: f32 = 1.0e-10;
const DEFAULT_MAX_PITCH_DEG: f32 = 89.0;

/// Component that constrains an entity's forward direction to look at a target position.
///
/// Uses a right-handed Y-up convention where neutral orientation (`yaw = 0`, `pitch = 0`)
/// faces `-Vec3::Z`. Positive `yaw` rotates toward `+Vec3::X`, and positive `pitch` tilts
/// upward toward `+Vec3::Y`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LookAtConstraintComponent {
    /// Whether the constraint is active.
    pub enabled: bool,
    /// Offset added to the target world position before solving.
    pub target_offset: Vec3,
    /// Up vector hint used when constructing an orientation quaternion.
    pub up: Vec3,
    /// Minimum yaw limit in radians (relative to `-Vec3::Z`).
    pub min_yaw: f32,
    /// Maximum yaw limit in radians (relative to `-Vec3::Z`).
    pub max_yaw: f32,
    /// Minimum pitch limit in radians.
    pub min_pitch: f32,
    /// Maximum pitch limit in radians.
    pub max_pitch: f32,
    /// Exponential damping rate (higher values track faster; `<= 0.0` snaps immediately).
    pub damping: f32,
    /// Blend weight in `[0.0, 1.0]` applied toward the clamped target angles.
    pub weight: f32,
    /// Current solved yaw angle in radians.
    pub current_yaw: f32,
    /// Current solved pitch angle in radians.
    pub current_pitch: f32,
}

impl Default for LookAtConstraintComponent {
    fn default() -> Self {
        let max_pitch = DEFAULT_MAX_PITCH_DEG.to_radians();
        Self {
            enabled: true,
            target_offset: Vec3::ZERO,
            up: Vec3::Y,
            min_yaw: -PI,
            max_yaw: PI,
            min_pitch: -max_pitch,
            max_pitch,
            damping: 0.0,
            weight: 1.0,
            current_yaw: 0.0,
            current_pitch: 0.0,
        }
    }
}

impl LookAtConstraintComponent {
    /// Creates a new look-at constraint with default settings.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the target world-space offset.
    pub fn with_target_offset(mut self, offset: Vec3) -> Self {
        self.target_offset = offset;
        self
    }

    /// Sets the yaw clamp limits in radians.
    pub fn with_yaw_limits(mut self, min_rad: f32, max_rad: f32) -> Self {
        self.min_yaw = min_rad.min(max_rad);
        self.max_yaw = min_rad.max(max_rad);
        self
    }

    /// Sets the pitch clamp limits in radians.
    pub fn with_pitch_limits(mut self, min_rad: f32, max_rad: f32) -> Self {
        self.min_pitch = min_rad.min(max_rad).clamp(-FRAC_PI_2, FRAC_PI_2);
        self.max_pitch = min_rad.max(max_rad).clamp(-FRAC_PI_2, FRAC_PI_2);
        self
    }

    /// Sets the exponential smooth damping rate. Values `<= 0.0` disable smoothing.
    pub fn with_damping(mut self, damping: f32) -> Self {
        self.damping = damping.max(0.0);
        self
    }

    /// Sets the blend weight, clamped to `[0.0, 1.0]`.
    pub fn with_weight(mut self, weight: f32) -> Self {
        self.weight = weight.clamp(0.0, 1.0);
        self
    }

    /// Returns the effective world-space aim point after applying [`Self::target_offset`].
    pub fn effective_target(&self, target_pos: Vec3) -> Vec3 {
        target_pos + self.target_offset
    }

    /// Returns the unit forward vector corresponding to `(current_yaw, current_pitch)`.
    pub fn forward(&self) -> Vec3 {
        angles_to_forward(self.current_yaw, self.current_pitch)
    }

    /// Returns a quaternion that rotates `-Vec3::Z` onto [`Self::forward`] using [`Self::up`].
    pub fn orientation(&self) -> Quat {
        let forward = self.forward();
        let mut up_hint = self.up.normalize_or_zero();
        if up_hint.length_squared() <= DIR_EPSILON_SQ {
            up_hint = Vec3::Y;
        }
        if forward.cross(up_hint).length_squared() <= DIR_EPSILON_SQ {
            up_hint = if up_hint.abs_diff_eq(Vec3::Z, 1.0e-3)
                || up_hint.abs_diff_eq(Vec3::NEG_Z, 1.0e-3)
            {
                Vec3::X
            } else {
                Vec3::Z
            };
        }
        let right = forward.cross(up_hint).normalize();
        let true_up = right.cross(forward).normalize();
        Quat::from_mat3(&Mat3::from_cols(right, true_up, -forward)).normalize()
    }

    /// Resets the smoothed current yaw and pitch back to zero (`-Vec3::Z`).
    pub fn reset(&mut self) {
        self.current_yaw = 0.0;
        self.current_pitch = 0.0;
    }

    /// Solves the clamped `(yaw, pitch)` in radians from `origin` toward `target_pos + target_offset`.
    ///
    /// Returns `None` if the inputs are non-finite or the effective target coincides with `origin`.
    pub fn solve_angles(&self, origin: Vec3, target_pos: Vec3) -> Option<(f32, f32)> {
        if !origin.is_finite() || !target_pos.is_finite() || !self.target_offset.is_finite() {
            return None;
        }
        let delta = self.effective_target(target_pos) - origin;
        let (raw_yaw, raw_pitch) = forward_to_angles(delta)?;
        let (min_yaw, max_yaw) = self.normalized_yaw_limits();
        let (min_pitch, max_pitch) = self.normalized_pitch_limits();
        let yaw = raw_yaw.clamp(min_yaw, max_yaw);
        let pitch = raw_pitch.clamp(min_pitch, max_pitch);
        Some((yaw, pitch))
    }

    /// Solves the clamped unit forward vector from `origin` toward `target_pos + target_offset`.
    ///
    /// Returns `None` if the inputs are non-finite or the effective target coincides with `origin`.
    pub fn solve_forward(&self, origin: Vec3, target_pos: Vec3) -> Option<Vec3> {
        let (yaw, pitch) = self.solve_angles(origin, target_pos)?;
        Some(angles_to_forward(yaw, pitch))
    }

    /// Advances the constraint toward `target_pos` over timestep `dt` (in seconds) and
    /// returns the updated unit forward vector.
    ///
    /// When `enabled` is `false`, `dt <= 0.0`, or the target cannot be solved, the current
    /// orientation is preserved unchanged.
    pub fn update(&mut self, origin: Vec3, target_pos: Vec3, dt: f32) -> Vec3 {
        if !self.enabled || !dt.is_finite() || dt <= 0.0 {
            return self.forward();
        }
        let Some((target_yaw, target_pitch)) = self.solve_angles(origin, target_pos) else {
            return self.forward();
        };

        let weight = if self.weight.is_finite() {
            self.weight.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let (min_yaw, max_yaw) = self.normalized_yaw_limits();
        let (min_pitch, max_pitch) = self.normalized_pitch_limits();
        let full_yaw_range = (max_yaw - min_yaw) >= (TAU - 1.0e-4);

        let yaw_delta = if full_yaw_range {
            wrap_angle_radians(target_yaw - self.current_yaw)
        } else {
            target_yaw - self.current_yaw
        };
        let pitch_delta = target_pitch - self.current_pitch;

        let desired_yaw = self.current_yaw + yaw_delta * weight;
        let desired_pitch = self.current_pitch + pitch_delta * weight;

        let alpha = if self.damping.is_finite() && self.damping > 0.0 {
            (1.0 - (-self.damping * dt).exp()).clamp(0.0, 1.0)
        } else {
            1.0
        };

        let step_yaw_delta = if full_yaw_range {
            wrap_angle_radians(desired_yaw - self.current_yaw)
        } else {
            desired_yaw - self.current_yaw
        };
        let next_yaw = self.current_yaw + step_yaw_delta * alpha;
        let next_pitch = self.current_pitch + (desired_pitch - self.current_pitch) * alpha;

        self.current_yaw = if full_yaw_range {
            wrap_angle_radians(next_yaw)
        } else {
            next_yaw.clamp(min_yaw, max_yaw)
        };
        self.current_pitch = next_pitch.clamp(min_pitch, max_pitch);

        self.forward()
    }

    fn normalized_yaw_limits(&self) -> (f32, f32) {
        (
            self.min_yaw.min(self.max_yaw),
            self.min_yaw.max(self.max_yaw),
        )
    }

    fn normalized_pitch_limits(&self) -> (f32, f32) {
        let lo = self
            .min_pitch
            .min(self.max_pitch)
            .clamp(-FRAC_PI_2, FRAC_PI_2);
        let hi = self
            .min_pitch
            .max(self.max_pitch)
            .clamp(-FRAC_PI_2, FRAC_PI_2);
        (lo, hi)
    }
}

/// Wraps an angle in radians into the half-open interval `(-PI, PI]`.
pub fn wrap_angle_radians(angle: f32) -> f32 {
    if !angle.is_finite() {
        return 0.0;
    }
    let mut wrapped = (angle + PI).rem_euclid(TAU) - PI;
    if wrapped <= -PI {
        wrapped += TAU;
    }
    wrapped
}

/// Converts `(yaw, pitch)` in radians to a unit forward vector (`yaw = 0, pitch = 0` -> `-Z`).
pub fn angles_to_forward(yaw: f32, pitch: f32) -> Vec3 {
    let (sin_yaw, cos_yaw) = yaw.sin_cos();
    let (sin_pitch, cos_pitch) = pitch.sin_cos();
    Vec3::new(cos_pitch * sin_yaw, sin_pitch, -cos_pitch * cos_yaw).normalize()
}

/// Converts a direction vector into `(yaw, pitch)` in radians relative to `-Vec3::Z`.
///
/// Returns `None` if `dir` is non-finite or too close to zero length.
pub fn forward_to_angles(dir: Vec3) -> Option<(f32, f32)> {
    if !dir.is_finite() || dir.length_squared() <= DIR_EPSILON_SQ {
        return None;
    }
    let n = dir.normalize();
    let horiz_len = (n.x * n.x + n.z * n.z).sqrt();
    let yaw = if horiz_len <= 1.0e-6 {
        0.0
    } else {
        n.x.atan2(-n.z)
    };
    let pitch = n.y.atan2(horiz_len);
    Some((yaw, pitch))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    fn vec_approx_eq(a: Vec3, b: Vec3, eps: f32) -> bool {
        (a - b).length() <= eps
    }

    #[test]
    fn default_and_serde_roundtrip() {
        let comp = LookAtConstraintComponent::default()
            .with_target_offset(Vec3::new(0.0, 1.5, -0.25))
            .with_yaw_limits(-0.5, 0.75)
            .with_pitch_limits(-0.3, 0.4)
            .with_damping(8.0)
            .with_weight(0.8);

        let json = serde_json::to_string(&comp).expect("serialize");
        let decoded: LookAtConstraintComponent = serde_json::from_str(&json).expect("deserialize");
        assert!(decoded.enabled);
        assert!(vec_approx_eq(
            decoded.target_offset,
            comp.target_offset,
            1e-6
        ));
        assert!(approx_eq(decoded.min_yaw, -0.5, 1e-6));
        assert!(approx_eq(decoded.max_yaw, 0.75, 1e-6));
        assert!(approx_eq(decoded.min_pitch, -0.3, 1e-6));
        assert!(approx_eq(decoded.max_pitch, 0.4, 1e-6));
        assert!(approx_eq(decoded.damping, 8.0, 1e-6));
        assert!(approx_eq(decoded.weight, 0.8, 1e-6));
    }

    #[test]
    fn cardinal_directions_roundtrip() {
        let cases = [
            (Vec3::NEG_Z, 0.0, 0.0),
            (Vec3::X, FRAC_PI_2, 0.0),
            (Vec3::NEG_X, -FRAC_PI_2, 0.0),
            (Vec3::Y, 0.0, FRAC_PI_2),
            (Vec3::NEG_Y, 0.0, -FRAC_PI_2),
        ];
        for (dir, expected_yaw, expected_pitch) in cases {
            let (yaw, pitch) = forward_to_angles(dir).expect("valid direction");
            assert!(approx_eq(yaw, expected_yaw, 1e-5), "dir={dir} yaw={yaw}");
            assert!(
                approx_eq(pitch, expected_pitch, 1e-5),
                "dir={dir} pitch={pitch}"
            );
            let reconstructed = angles_to_forward(yaw, pitch);
            assert!(
                vec_approx_eq(reconstructed, dir, 1e-5),
                "dir={dir} got={reconstructed}"
            );
        }

        let back = angles_to_forward(PI, 0.0);
        assert!(vec_approx_eq(back, Vec3::Z, 1e-5));
    }

    #[test]
    fn target_offset_is_applied() {
        let comp = LookAtConstraintComponent::new().with_target_offset(Vec3::new(0.0, 10.0, 0.0));
        let forward = comp
            .solve_forward(Vec3::ZERO, Vec3::new(0.0, 0.0, -10.0))
            .expect("valid forward");
        let expected = Vec3::new(0.0, 10.0, -10.0).normalize();
        assert!(vec_approx_eq(forward, expected, 1e-5));
    }

    #[test]
    fn yaw_and_pitch_limits_clamp_output() {
        let comp = LookAtConstraintComponent::new()
            .with_yaw_limits(0.5, -0.5) // deliberately inverted to verify normalization
            .with_pitch_limits(0.25, -0.25);

        let (yaw, pitch) = comp
            .solve_angles(Vec3::ZERO, Vec3::new(10.0, 20.0, -1.0))
            .expect("valid angles");
        assert!(approx_eq(yaw, 0.5, 1e-5));
        assert!(approx_eq(pitch, 0.25, 1e-5));

        let (yaw_neg, pitch_neg) = comp
            .solve_angles(Vec3::ZERO, Vec3::new(-10.0, -20.0, -1.0))
            .expect("valid angles");
        assert!(approx_eq(yaw_neg, -0.5, 1e-5));
        assert!(approx_eq(pitch_neg, -0.25, 1e-5));
    }

    #[test]
    fn smooth_damping_converges_gradually() {
        let mut comp = LookAtConstraintComponent::new().with_damping(6.0);
        let target = Vec3::new(10.0, 0.0, 0.0);

        let first = comp.update(Vec3::ZERO, target, 1.0 / 60.0);
        assert!(
            first.x > 0.0 && first.x < 0.5,
            "should move partially, got {first}"
        );

        let mut latest = first;
        for _ in 0..120 {
            latest = comp.update(Vec3::ZERO, target, 1.0 / 60.0);
        }
        assert!(
            vec_approx_eq(latest, Vec3::X, 1e-3),
            "expected convergence to +X, got {latest}"
        );
    }

    #[test]
    fn full_range_yaw_wraps_across_pi() {
        let mut comp = LookAtConstraintComponent::new().with_damping(10.0);
        comp.current_yaw = 170.0_f32.to_radians();
        let target = angles_to_forward(-170.0_f32.to_radians(), 0.0) * 5.0;

        comp.update(Vec3::ZERO, target, 1.0 / 60.0);
        // Should move across +PI toward -170 deg (i.e. |yaw| > 170 deg), not back through 0.
        assert!(
            comp.current_yaw.abs() > 170.0_f32.to_radians(),
            "expected shortest wrap across PI, got {} deg",
            comp.current_yaw.to_degrees()
        );
    }

    #[test]
    fn clamped_yaw_does_not_wrap_outside_limits() {
        let limit = 170.0_f32.to_radians();
        let mut comp = LookAtConstraintComponent::new()
            .with_yaw_limits(-limit, limit)
            .with_damping(10.0);
        comp.current_yaw = 160.0_f32.to_radians();
        let target = angles_to_forward(-160.0_f32.to_radians(), 0.0) * 5.0;

        comp.update(Vec3::ZERO, target, 1.0 / 60.0);
        assert!(comp.current_yaw < 160.0_f32.to_radians());
        assert!(comp.current_yaw >= -limit && comp.current_yaw <= limit);
    }

    #[test]
    fn zero_damping_snaps_and_weight_blends() {
        let mut comp = LookAtConstraintComponent::new()
            .with_damping(0.0)
            .with_weight(0.5);
        let forward = comp.update(Vec3::ZERO, Vec3::X * 5.0, 1.0 / 60.0);
        assert!(approx_eq(comp.current_yaw, FRAC_PI_2 * 0.5, 1e-5));
        assert!(vec_approx_eq(
            forward,
            angles_to_forward(FRAC_PI_2 * 0.5, 0.0),
            1e-5
        ));

        comp.weight = 0.0;
        let unchanged = comp.update(Vec3::ZERO, Vec3::NEG_X * 5.0, 1.0 / 60.0);
        assert!(vec_approx_eq(unchanged, forward, 1e-5));
    }

    #[test]
    fn disabled_and_degenerate_inputs_preserve_state() {
        let mut comp = LookAtConstraintComponent::new();
        comp.current_yaw = 0.3;
        comp.current_pitch = -0.2;
        let initial = comp.forward();

        comp.enabled = false;
        assert!(vec_approx_eq(
            comp.update(Vec3::ZERO, Vec3::X, 0.1),
            initial,
            1e-6
        ));

        comp.enabled = true;
        assert!(vec_approx_eq(
            comp.update(Vec3::ZERO, Vec3::ZERO, 0.1),
            initial,
            1e-6
        ));
        assert!(vec_approx_eq(
            comp.update(Vec3::ZERO, Vec3::X, 0.0),
            initial,
            1e-6
        ));
        assert!(vec_approx_eq(
            comp.update(Vec3::ZERO, Vec3::X, -1.0),
            initial,
            1e-6
        ));
        assert!(vec_approx_eq(
            comp.update(Vec3::ZERO, Vec3::X, f32::NAN),
            initial,
            1e-6
        ));
        assert!(comp.solve_angles(Vec3::splat(f32::NAN), Vec3::X).is_none());
        assert!(comp.solve_forward(Vec3::ONE, Vec3::ONE).is_none());
    }

    #[test]
    fn orientation_aligns_neg_z_with_forward() {
        let mut comp = LookAtConstraintComponent::new();
        let target = Vec3::new(3.0, 4.0, -5.0);
        let forward = comp.update(Vec3::ZERO, target, 1.0);
        let rot = comp.orientation();
        assert!(vec_approx_eq(rot * Vec3::NEG_Z, forward, 1e-5));

        // Vertical look-up edge case (parallel to default up vector).
        comp.current_yaw = 0.0;
        comp.current_pitch = FRAC_PI_2;
        let up_rot = comp.orientation();
        assert!(vec_approx_eq(up_rot * Vec3::NEG_Z, Vec3::Y, 1e-5));
    }

    #[test]
    fn reset_zeros_angles() {
        let mut comp = LookAtConstraintComponent::new();
        comp.update(Vec3::ZERO, Vec3::new(5.0, 2.0, 1.0), 1.0);
        assert!(comp.current_yaw.abs() > 0.0);
        comp.reset();
        assert_eq!(comp.current_yaw, 0.0);
        assert_eq!(comp.current_pitch, 0.0);
        assert!(vec_approx_eq(comp.forward(), Vec3::NEG_Z, 1e-6));
    }
}
