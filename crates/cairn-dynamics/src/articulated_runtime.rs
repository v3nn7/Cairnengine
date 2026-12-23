//! Opt-in fixed-step articulation on the existing PhysicsRuntime. Linear
//! collision geometry remains AABB; rotation is authoritative for joint poses,
//! not for collision shapes. Use zero collider offsets (COM at body origin).
use crate::joint::Joint;
use crate::next_28_angular_body::AngularBody;
use crate::next_30_joint_limits::{JointPass, Report, RuntimeBody, Settings, SolveError};
use crate::physics_runtime::{BodyId, PhysicsRuntime, StepReport};
use glam::{Quat, Vec3};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct ArticulatedRuntime {
    spins: BTreeMap<BodyId, AngularBody>,
    slots: Vec<BodyId>,
    joints: Vec<Joint>,
    pass: JointPass,
}

impl ArticulatedRuntime {
    /// Register an existing body at COM. Slot indices are stable until rebind.
    pub fn bind(&mut self, runtime: &PhysicsRuntime, id: BodyId, rotation: Quat) -> Option<usize> {
        let body = runtime.get_body(id)?;
        if !body.enabled
            || body.collider.offset != Vec3::ZERO
            || !rotation.is_finite()
            || rotation.length_squared() < 1e-12
        {
            return None;
        }
        if let Some(i) = self.slots.iter().position(|&slot| slot == id) {
            return Some(i);
        }
        self.spins
            .insert(id, AngularBody::from_rigidbody(body, rotation));
        self.slots.push(id);
        Some(self.slots.len() - 1)
    }

    /// Reset bindings after a rig layout changes or entities are despawned.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn set_joints(&mut self, joints: Vec<Joint>) {
        self.joints = joints;
    }
    pub fn angular(&self, id: BodyId) -> Option<&AngularBody> {
        self.spins.get(&id)
    }
    pub fn angular_mut(&mut self, id: BodyId) -> Option<&mut AngularBody> {
        self.spins.get_mut(&id)
    }

    /// Step the existing physics solver once, including angular prediction and
    /// XPBD projection before narrowphase. Invalid bindings are reported; the
    /// normal translational physics step still takes place.
    pub fn step_fixed(
        &mut self,
        runtime: &mut PhysicsRuntime,
        settings: Settings,
        angular_damping: f32,
    ) -> (StepReport, Result<Report, SolveError>) {
        let dt = runtime.config().fixed_dt;
        runtime.step_fixed_with(|runtime| {
            let mut slots = Vec::with_capacity(self.slots.len());
            // Validate every bound body before advancing rotations.
            for (i, &id) in self.slots.iter().enumerate() {
                let body = runtime
                    .get_body(id)
                    .filter(|b| b.enabled && b.collider.offset == Vec3::ZERO)
                    .ok_or(SolveError::InvalidBody(i))?;
                let mut spin = *self.spins.get(&id).ok_or(SolveError::InvalidBody(i))?;
                spin.sync_rigidbody(body);
                spin.integrate_momentum(dt, angular_damping);
                spin.integrate_orientation(dt);
                slots.push((
                    RuntimeBody {
                        id,
                        rotation: spin.rotation(),
                        inv_inertia: spin.inverse_inertia_local(),
                    },
                    spin,
                ));
            }
            let mut projected: Vec<_> = slots.iter().map(|(slot, _)| *slot).collect();
            let report =
                self.pass
                    .project_runtime(runtime, &mut projected, &self.joints, settings)?;
            for (slot, (_, mut spin)) in projected.into_iter().zip(slots) {
                if slot.rotation != spin.rotation() {
                    spin.commit_projection(slot.rotation, dt);
                }
                self.spins.insert(slot.id, spin);
            }
            Ok(report)
        })
    }
}

/// Active skeletal hinge motor for a host that samples animation once per
/// physics fixed tick and sends the blended local rotations to skinning.
pub struct SkeletalRuntime {
    pub motors: crate::ragdoll::ActiveRagdoll,
    adapter: crate::next_29_ragdoll_constraints::RagdollAdapter,
}

impl SkeletalRuntime {
    pub fn bind(
        motors: crate::ragdoll::ActiveRagdoll,
        parents: &[Option<usize>],
        rest: &[Quat],
        bindings: &[crate::next_29_ragdoll_constraints::HingeBinding],
    ) -> Result<Self, crate::next_29_ragdoll_constraints::PoseError> {
        let adapter = crate::next_29_ragdoll_constraints::RagdollAdapter::bind(
            &motors,
            parents,
            crate::next_29_ragdoll_constraints::Rotations::Local(rest),
            bindings,
        )?;
        Ok(Self { motors, adapter })
    }

    pub fn step_fixed(
        &mut self,
        runtime: &PhysicsRuntime,
        animated: &[Quat],
    ) -> Result<usize, crate::next_29_ragdoll_constraints::PoseError> {
        let held = self.adapter.set_targets(
            &mut self.motors,
            crate::next_29_ragdoll_constraints::Rotations::Local(animated),
        )?;
        self.motors.step(runtime.config().fixed_dt);
        Ok(held)
    }

    pub fn blend_pose(
        &self,
        local: &mut [Quat],
        weight: f32,
    ) -> Result<(), crate::next_29_ragdoll_constraints::PoseError> {
        self.adapter.apply_local(&self.motors, local, weight)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics_runtime::Rigidbody;
    #[test]
    fn joint_removes_gap_before_contacts_and_ragdoll_drives_pose() {
        use crate::joint::BallSocketJoint;
        use crate::next_29_ragdoll_constraints::HingeBinding;
        use crate::ragdoll::{ActiveRagdoll, RagdollJoint};
        let mut physics = PhysicsRuntime::default();
        physics.set_gravity(Vec3::ZERO);
        let a = physics.add_body(Rigidbody::new_static(Vec3::ZERO, Vec3::splat(0.1)));
        let b = physics.add_body(Rigidbody::new_dynamic(Vec3::X, Vec3::splat(0.1), 1.0));
        let mut articulated = ArticulatedRuntime::default();
        articulated.bind(&physics, a, Quat::IDENTITY).unwrap();
        articulated.bind(&physics, b, Quat::IDENTITY).unwrap();
        articulated.set_joints(vec![Joint::BallSocket(BallSocketJoint::new(
            0,
            1,
            Vec3::ZERO,
            Vec3::ZERO,
            0.0,
        ))]);
        let (step, report) = articulated.step_fixed(&mut physics, Settings::default(), 0.0);
        assert!(report.unwrap().converged);
        // Without projection before the narrowphase, initially separated bodies cannot contact.
        assert!(!step.contacts.is_empty());
        let mut motors = ActiveRagdoll::new();
        motors.add_joint(RagdollJoint::new("elbow", -1.0, 1.0, 80.0, 12.0));
        let mut skeleton = SkeletalRuntime::bind(
            motors,
            &[None],
            &[Quat::IDENTITY],
            &[HingeBinding {
                bone: 0,
                joint: 0,
                axis: Vec3::Z,
            }],
        )
        .unwrap();
        let animation = [Quat::from_rotation_z(0.7)];
        for _ in 0..15 {
            skeleton.step_fixed(&physics, &animation).unwrap();
        }
        let mut pose = [Quat::IDENTITY];
        skeleton.blend_pose(&mut pose, 1.0).unwrap();
        assert!(pose[0].angle_between(Quat::IDENTITY) > 0.2);
    }

    #[test]
    fn angular_prediction_is_part_of_real_fixed_step() {
        let mut physics = PhysicsRuntime::default();
        physics.set_gravity(Vec3::ZERO);
        let id = physics.add_body(Rigidbody::new_dynamic(Vec3::ZERO, Vec3::splat(1.0), 2.0));
        let mut articulated = ArticulatedRuntime::default();
        assert_eq!(articulated.bind(&physics, id, Quat::IDENTITY), Some(0));
        assert!(
            articulated
                .angular_mut(id)
                .unwrap()
                .apply_torque(Vec3::Y * 100.0)
        );
        let (step, constraints) = articulated.step_fixed(&mut physics, Settings::default(), 0.0);
        assert_eq!(step.substeps_run, 1);
        assert!(constraints.unwrap().converged);
        assert!(
            articulated
                .angular(id)
                .unwrap()
                .rotation()
                .angle_between(Quat::IDENTITY)
                > 0.001
        );
        physics.remove_body(id);
        assert_eq!(
            articulated
                .step_fixed(&mut physics, Settings::default(), 0.0)
                .1,
            Err(SolveError::InvalidBody(0))
        );
    }
}
