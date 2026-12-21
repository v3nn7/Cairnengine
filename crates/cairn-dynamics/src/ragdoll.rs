//! Active ragdoll simulation with spring-damper joint motors and angular limit clamping.

use serde::{Deserialize, Serialize};

/// A single rotational joint driven by a proportional-derivative (spring-damper) motor.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RagdollJoint {
    pub name: String,
    pub angle: f32,
    pub angular_velocity: f32,
    pub target_angle: f32,
    pub min_angle: f32,
    pub max_angle: f32,
    pub stiffness: f32,
    pub damping: f32,
    pub max_torque: f32,
}

impl RagdollJoint {
    pub fn new(
        name: impl Into<String>,
        min_angle: f32,
        max_angle: f32,
        stiffness: f32,
        damping: f32,
    ) -> Self {
        let (min_a, max_a) = if min_angle <= max_angle {
            (min_angle, max_angle)
        } else {
            (max_angle, min_angle)
        };
        let initial = 0.0_f32.clamp(min_a, max_a);
        Self {
            name: name.into(),
            angle: initial,
            angular_velocity: 0.0,
            target_angle: initial,
            min_angle: min_a,
            max_angle: max_a,
            stiffness: stiffness.max(0.0),
            damping: damping.max(0.0),
            max_torque: 1000.0,
        }
    }

    pub fn with_max_torque(mut self, max_torque: f32) -> Self {
        self.max_torque = max_torque.max(0.0);
        self
    }

    pub fn with_target(mut self, target_angle: f32) -> Self {
        self.target_angle = target_angle.clamp(self.min_angle, self.max_angle);
        self
    }

    /// Computes the clamped spring-damper motor torque toward `target_angle`.
    pub fn compute_torque(&self) -> f32 {
        let target = self.target_angle.clamp(self.min_angle, self.max_angle);
        let error = target - self.angle;
        let raw = error * self.stiffness.max(0.0) - self.angular_velocity * self.damping.max(0.0);
        let limit = self.max_torque.max(0.0);
        raw.clamp(-limit, limit)
    }

    pub fn apply_impulse(&mut self, impulse: f32) {
        self.angular_velocity += impulse;
    }

    /// Advances the joint by `dt` seconds under motor torque (scaled by `strength` in `[0, 1]`)
    /// plus `external_torque`, clamping angle to `[min_angle, max_angle]`.
    pub fn step_with_strength(&mut self, dt: f32, external_torque: f32, strength: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let dt = dt.min(0.1);
        let strength = strength.clamp(0.0, 1.0);
        let torque = self.compute_torque() * strength + external_torque;

        self.angular_velocity += torque * dt;
        self.angle += self.angular_velocity * dt;

        if self.angle < self.min_angle {
            self.angle = self.min_angle;
            if self.angular_velocity < 0.0 {
                self.angular_velocity = 0.0;
            }
        } else if self.angle > self.max_angle {
            self.angle = self.max_angle;
            if self.angular_velocity > 0.0 {
                self.angular_velocity = 0.0;
            }
        }
    }

    /// Advances the joint by `dt` seconds at full motor strength.
    pub fn step(&mut self, dt: f32, external_torque: f32) {
        self.step_with_strength(dt, external_torque, 1.0);
    }
}

/// Collection of active ragdoll joints driven toward a target pose with configurable muscle strength.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveRagdoll {
    pub joints: Vec<RagdollJoint>,
    /// Global blend factor in `[0.0, 1.0]` scaling motor torque (0 = limp, 1 = full tracking).
    pub muscle_strength: f32,
}

impl Default for ActiveRagdoll {
    fn default() -> Self {
        Self::new()
    }
}

impl ActiveRagdoll {
    pub fn new() -> Self {
        Self {
            joints: Vec::new(),
            muscle_strength: 1.0,
        }
    }

    pub fn add_joint(&mut self, joint: RagdollJoint) -> usize {
        let index = self.joints.len();
        self.joints.push(joint);
        index
    }

    pub fn joint(&self, name: &str) -> Option<&RagdollJoint> {
        self.joints.iter().find(|j| j.name == name)
    }

    pub fn joint_mut(&mut self, name: &str) -> Option<&mut RagdollJoint> {
        self.joints.iter_mut().find(|j| j.name == name)
    }

    pub fn set_target(&mut self, name: &str, target_angle: f32) -> bool {
        if let Some(joint) = self.joint_mut(name) {
            joint.target_angle = target_angle.clamp(joint.min_angle, joint.max_angle);
            true
        } else {
            false
        }
    }

    pub fn set_muscle_strength(&mut self, strength: f32) {
        self.muscle_strength = strength.clamp(0.0, 1.0);
    }

    /// Steps all joints by `dt` seconds using each joint's spring-damper motor scaled by `muscle_strength`.
    pub fn step(&mut self, dt: f32) {
        self.step_with_external_torque(dt, 0.0);
    }

    /// Steps all joints by `dt` seconds with an additional uniform `external_torque`.
    pub fn step_with_external_torque(&mut self, dt: f32, external_torque: f32) {
        let strength = self.muscle_strength.clamp(0.0, 1.0);
        for joint in &mut self.joints {
            joint.step_with_strength(dt, external_torque, strength);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joint_tracks_target_angle_with_spring_damper() {
        let mut ragdoll = ActiveRagdoll::new();
        ragdoll.add_joint(RagdollJoint::new("elbow", -1.5, 1.5, 80.0, 12.0));
        assert!(ragdoll.set_target("elbow", 0.75));

        for _ in 0..180 {
            ragdoll.step(1.0 / 60.0);
        }

        let elbow = ragdoll.joint("elbow").unwrap();
        assert!((elbow.angle - 0.75).abs() < 0.02, "angle={}", elbow.angle);
        assert!(
            elbow.angular_velocity.abs() < 0.05,
            "vel={}",
            elbow.angular_velocity
        );
    }

    #[test]
    fn joint_clamps_limits_and_zeroes_outward_velocity() {
        let mut joint = RagdollJoint::new("knee", 0.0, 1.2, 50.0, 5.0);
        joint.apply_impulse(-10.0);
        joint.step(0.05, -20.0);
        assert_eq!(joint.angle, 0.0);
        assert_eq!(joint.angular_velocity, 0.0);

        joint.target_angle = 5.0; // beyond max_angle
        joint.apply_impulse(100.0);
        joint.step(0.05, 20.0);
        assert_eq!(joint.angle, 1.2);
        assert_eq!(joint.angular_velocity, 0.0);
    }

    #[test]
    fn muscle_strength_zero_ignores_motor_torque() {
        let mut ragdoll = ActiveRagdoll::new();
        ragdoll.add_joint(RagdollJoint::new("shoulder", -2.0, 2.0, 100.0, 10.0));
        ragdoll.set_target("shoulder", 1.5);
        ragdoll.set_muscle_strength(0.0);

        for _ in 0..30 {
            ragdoll.step(1.0 / 60.0);
        }

        let shoulder = ragdoll.joint("shoulder").unwrap();
        assert_eq!(shoulder.angle, 0.0);
        assert_eq!(shoulder.angular_velocity, 0.0);
    }

    #[test]
    fn torque_is_clamped_to_max_torque() {
        let joint = RagdollJoint::new("hip", -2.0, 2.0, 500.0, 0.0)
            .with_target(2.0)
            .with_max_torque(15.0);
        assert!((joint.compute_torque() - 15.0).abs() < 1e-5);
    }

    #[test]
    fn external_torque_moves_limp_joint() {
        let mut ragdoll = ActiveRagdoll::new();
        ragdoll.add_joint(RagdollJoint::new("ankle", -1.0, 1.0, 50.0, 5.0));
        ragdoll.set_muscle_strength(0.0);
        ragdoll.step_with_external_torque(0.1, 4.0);

        let ankle = ragdoll.joint("ankle").unwrap();
        assert!(ankle.angle > 0.0);
        assert!(ankle.angular_velocity > 0.0);
    }

    #[test]
    fn serde_roundtrip_preserves_state() {
        let mut ragdoll = ActiveRagdoll::new();
        ragdoll.add_joint(RagdollJoint::new("neck", -0.8, 0.8, 40.0, 8.0).with_target(0.3));
        ragdoll.set_muscle_strength(0.65);

        let json = serde_json::to_string(&ragdoll).unwrap();
        let restored: ActiveRagdoll = serde_json::from_str(&json).unwrap();
        assert!((restored.muscle_strength - 0.65).abs() < 1e-5);
        assert_eq!(restored.joints.len(), 1);
        assert_eq!(restored.joints[0].name, "neck");
        assert!((restored.joints[0].target_angle - 0.3).abs() < 1e-5);
    }
}
