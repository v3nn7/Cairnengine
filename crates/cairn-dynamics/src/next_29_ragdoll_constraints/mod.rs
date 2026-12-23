//! Bind the scalar motors in [`ActiveRagdoll`] to local rotations of a skeleton.
//! The caller owns the animation, fixed step, translations, scales and skinning.

use crate::ragdoll::{ActiveRagdoll, RagdollJoint};
use glam::{Quat, Vec3};
use std::f64::consts::TAU;

/// Optional compute path for applying [`RotationUpdate::gpu_words`] to GPU-resident locals.
pub const BLEND_WGSL: &str = include_str!("blend.wgsl");

/// One motor per driven bone. The positive axis is in the bone's local rest frame.
#[derive(Clone, Copy, Debug)]
pub struct HingeBinding {
    pub bone: usize,
    pub joint: usize,
    pub axis: Vec3,
}

/// Quaternion arrays in skeleton index order. Model rotations must share one rigid frame.
#[derive(Clone, Copy, Debug)]
pub enum Rotations<'a> {
    Local(&'a [Quat]),
    Model(&'a [Quat]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PoseError {
    Length { expected: usize, actual: usize },
    InvalidParent { bone: usize, parent: usize },
    Cycle { bone: usize },
    InvalidBone { bone: usize },
    InvalidJoint { joint: usize },
    DuplicateBone { bone: usize },
    DuplicateJoint { joint: usize },
    InvalidAxis { bone: usize },
    InvalidRotation { bone: usize },
    InvalidMotor { joint: usize },
    InvalidWeight,
}

impl std::fmt::Display for PoseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid ragdoll pose: {self:?}")
    }
}

impl std::error::Error for PoseError {}

fn check_len(expected: usize, actual: usize) -> Result<(), PoseError> {
    if expected != actual {
        return Err(PoseError::Length { expected, actual });
    }
    Ok(())
}

fn unit(q: Quat, bone: usize) -> Result<Quat, PoseError> {
    let norm2 = q.length_squared();
    if !norm2.is_finite() || norm2 <= 1e-12 {
        return Err(PoseError::InvalidRotation { bone });
    }
    Ok(q.normalize())
}

impl Rotations<'_> {
    fn len(self) -> usize {
        match self {
            Self::Local(q) | Self::Model(q) => q.len(),
        }
    }

    fn local(self, bone: usize, parent: Option<usize>) -> Result<Quat, PoseError> {
        match (self, parent) {
            (Self::Model(q), Some(p)) => Ok(unit(q[p], p)?.conjugate() * unit(q[bone], bone)?),
            (Self::Local(q), _) | (Self::Model(q), None) => unit(q[bone], bone),
        }
    }
}

// Headless dynamics can receive a rig before a renderer exists. Mark each parent
// chain once, without recursion, sorting, or constructing any global transforms.
fn check_parents(parents: &[Option<usize>]) -> Result<(), PoseError> {
    let mut seen = vec![usize::MAX; parents.len()];
    for start in 0..parents.len() {
        let mut bone = start;
        loop {
            if seen[bone] == start {
                return Err(PoseError::Cycle { bone });
            }
            if seen[bone] != usize::MAX {
                break;
            }
            seen[bone] = start;
            let Some(parent) = parents[bone] else { break };
            if parent >= parents.len() {
                return Err(PoseError::InvalidParent { bone, parent });
            }
            bone = parent;
        }
    }
    Ok(())
}

#[derive(Debug)]
struct BoundHinge {
    binding: HingeBinding,
    parent: Option<usize>,
    rest: Quat,
    name: String,
    pending_target: f32,
}

impl BoundHinge {
    fn motor<'a>(&self, ragdoll: &'a ActiveRagdoll) -> Result<&'a RagdollJoint, PoseError> {
        let joint = self.binding.joint;
        let motor = ragdoll
            .joints
            .get(joint)
            .filter(|j| j.name == self.name)
            .ok_or(PoseError::InvalidJoint { joint })?;
        if !motor.min_angle.is_finite()
            || !motor.max_angle.is_finite()
            || motor.min_angle > motor.max_angle
        {
            return Err(PoseError::InvalidMotor { joint });
        }
        Ok(motor)
    }

    fn target(&self, local: Quat, motor: &RagdollJoint) -> Option<f32> {
        let delta = self.rest.conjugate() * local;
        let s = delta.xyz().dot(self.binding.axis);
        let c = delta.w;
        // Swing of 180 degrees around a perpendicular axis has undefined twist.
        // Retain the last target near this singularity instead of amplifying noise.
        if s * s + c * c <= 1e-8 {
            return None;
        }
        // Double-angle form removes the sign ambiguity between q and -q.
        let angle = f64::from(2.0 * s * c).atan2(f64::from(c * c - s * s));
        let lo = f64::from(motor.min_angle);
        let hi = f64::from(motor.max_angle);
        let reference = f64::from(motor.target_angle).clamp(lo, hi);
        // Unwrap *before* clamping. A small negative error at a [0, TAU]
        // stop must stay at zero, even though TAU - epsilon is in range.
        let mut arc = (angle - reference).rem_euclid(TAU);
        let half_turn = TAU * 0.5;
        let negative = if (arc - half_turn).abs() <= 1e-6 {
            // At a half-turn, choose the side with more available travel.
            reference - lo > hi - reference
        } else {
            arc > half_turn
        };
        if negative {
            arc -= TAU;
        }
        Some((reference + arc).clamp(lo, hi) as f32)
    }
}

/// Compiled one-to-one bindings. Rebind after editing the skeleton or motor list.
/// Both per-frame directions are allocation-free and validate before committing.
#[derive(Debug)]
pub struct RagdollAdapter {
    bone_count: usize,
    hinges: Vec<BoundHinge>,
}

impl RagdollAdapter {
    /// The joint's angle zero is the bone's rest orientation relative to its parent.
    pub fn bind(
        ragdoll: &ActiveRagdoll,
        parents: &[Option<usize>],
        rest: Rotations<'_>,
        bindings: &[HingeBinding],
    ) -> Result<Self, PoseError> {
        let bone_count = parents.len();
        check_len(bone_count, rest.len())?;
        check_parents(parents)?;
        let mut bones = vec![false; bone_count];
        let mut joints = vec![false; ragdoll.joints.len()];
        let mut hinges = Vec::with_capacity(bindings.len());
        for &binding in bindings {
            let HingeBinding { bone, joint, axis } = binding;
            if bone >= bone_count || u32::try_from(bone).is_err() {
                return Err(PoseError::InvalidBone { bone });
            }
            let motor = ragdoll
                .joints
                .get(joint)
                .ok_or(PoseError::InvalidJoint { joint })?;
            if bones[bone] {
                return Err(PoseError::DuplicateBone { bone });
            }
            if joints[joint] {
                return Err(PoseError::DuplicateJoint { joint });
            }
            bones[bone] = true;
            joints[joint] = true;
            let axis = axis
                .try_normalize()
                .filter(|axis| axis.is_normalized())
                .ok_or(PoseError::InvalidAxis { bone })?;
            let parent = parents[bone];
            hinges.push(BoundHinge {
                binding: HingeBinding { axis, ..binding },
                parent,
                rest: rest.local(bone, parent)?.normalize(),
                name: motor.name.clone(),
                pending_target: 0.0,
            });
        }
        Ok(Self { bone_count, hinges })
    }

    /// Sample animation before the fixed motor step. Each twist is unwrapped
    /// relative to its previous target. Sample less than half a turn apart.
    /// Returns the number of singular twists held at the previous clamped target.
    pub fn set_targets(
        &mut self,
        ragdoll: &mut ActiveRagdoll,
        animated: Rotations<'_>,
    ) -> Result<usize, PoseError> {
        check_len(self.bone_count, animated.len())?;
        let mut held = 0;
        for hinge in &mut self.hinges {
            let motor = hinge.motor(ragdoll)?;
            let HingeBinding { bone, joint, .. } = hinge.binding;
            if !motor.target_angle.is_finite() {
                return Err(PoseError::InvalidMotor { joint });
            }
            let local = animated.local(bone, hinge.parent)?;
            hinge.pending_target = hinge.target(local, motor).unwrap_or_else(|| {
                held += 1;
                motor.target_angle.clamp(motor.min_angle, motor.max_angle)
            });
        }
        for hinge in &self.hinges {
            ragdoll.joints[hinge.binding.joint].target_angle = hinge.pending_target;
        }
        Ok(held)
    }

    /// Sparse local rotations after the motor step. Blend is independent of muscle strength.
    pub fn updates<'a>(
        &'a self,
        ragdoll: &'a ActiveRagdoll,
        weight: f32,
    ) -> Result<impl ExactSizeIterator<Item = RotationUpdate> + 'a, PoseError> {
        if !(0.0..=1.0).contains(&weight) {
            return Err(PoseError::InvalidWeight);
        }
        for hinge in &self.hinges {
            if !hinge.motor(ragdoll)?.angle.is_finite() {
                return Err(PoseError::InvalidMotor {
                    joint: hinge.binding.joint,
                });
            }
        }
        Ok(self.hinges.iter().map(move |hinge| {
            let HingeBinding { bone, joint, axis } = hinge.binding;
            let motor = &ragdoll.joints[joint];
            let angle = motor.angle.clamp(motor.min_angle, motor.max_angle);
            RotationUpdate {
                bone,
                rotation: (hinge.rest * Quat::from_axis_angle(axis, angle)).normalize(),
                weight,
            }
        }))
    }

    /// Apply once to a fresh copy of the animation's local rotations. No partial
    /// writes on error. Undriven bones and zero-weight poses stay bit-identical.
    pub fn apply_local(
        &self,
        ragdoll: &ActiveRagdoll,
        local: &mut [Quat],
        weight: f32,
    ) -> Result<(), PoseError> {
        check_len(self.bone_count, local.len())?;
        let updates = self.updates(ragdoll, weight)?;
        if weight == 0.0 {
            return Ok(());
        }
        for hinge in &self.hinges {
            let bone = hinge.binding.bone;
            unit(local[bone], bone)?;
        }
        for update in updates {
            let q = &mut local[update.bone];
            // Same hemisphere-corrected normalized lerp as blend.wgsl.
            *q = q.normalize().lerp(update.rotation, weight);
        }
        Ok(())
    }
}

/// Absolute rotation in parent space for one bone. Fields are read-only so
/// `gpu_words` can rely on the index and weight checks made by the adapter.
#[derive(Clone, Copy, Debug)]
pub struct RotationUpdate {
    bone: usize,
    rotation: Quat,
    weight: f32,
}

impl RotationUpdate {
    pub fn bone(self) -> usize {
        self.bone
    }

    pub fn rotation(self) -> Quat {
        self.rotation
    }

    /// One 32-byte storage record, as words for a bytemuck upload in the renderer.
    pub fn gpu_words(self) -> [u32; 8] {
        let [x, y, z, w] = self.rotation.to_array().map(f32::to_bits);
        [x, y, z, w, self.bone as u32, self.weight.to_bits(), 0, 0]
    }
}

#[cfg(test)]
mod tests;
