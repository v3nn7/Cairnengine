//! Rig-space two-bone IK for sampled limbs. Bind once, solve after FK, before skinning.
//! See README.md for the SkinSampler hook and the optional compute path.

use glam::{Mat4, Quat, Vec3};
use std::f32::consts::PI;
use std::fmt;

mod binding;
mod solve;
pub use binding::LimbBinding;
pub use solve::solve_limb;

/// Optional GPU application of the CPU solution. This shader never solves per vertex.
pub const APPLY_LIMB_WGSL: &str = include_str!("apply_limb.wgsl");

/// Absolute points and orientation, all in the same space as the sampled globals.
/// Position and orientation weights are independent and must lie in 0..=1.
#[derive(Clone, Copy, Debug)]
pub struct LimbTarget {
    pub position: Vec3,
    /// Preferred side of the elbow/knee. None retains the sampled bend when possible.
    pub pole: Option<Vec3>,
    /// Absolute wrist/ankle orientation. None lets it follow the lower bone.
    pub rotation: Option<Quat>,
    pub position_weight: f32,
    pub rotation_weight: f32,
}

impl LimbTarget {
    pub fn new(position: Vec3) -> Self {
        Self {
            position,
            pole: None,
            rotation: None,
            position_weight: 1.0,
            rotation_weight: 1.0,
        }
    }

    /// Places the joint a signed distance along a surface normal. Swing the
    /// reference rotation just enough to align the chosen local axis to that normal.
    /// Choose the local axis pointing out of the surface (e.g. from sole to ankle).
    pub fn contact(
        point: Vec3,
        normal: Vec3,
        offset: f32,
        reference: Quat,
        local_axis: Vec3,
    ) -> Result<Self, IkError> {
        let normal = normal.try_normalize().ok_or(IkError::InvalidTarget)?;
        let axis = local_axis.try_normalize().ok_or(IkError::InvalidTarget)?;
        let reference = unit_rotation(reference)?;
        let position = point + offset * normal;
        if !position.is_finite() {
            return Err(IkError::InvalidTarget);
        }
        Ok(Self {
            rotation: Some((solve::swing(reference * axis, normal, PI) * reference).normalize()),
            ..Self::new(position)
        })
    }
}

fn unit_rotation(q: Quat) -> Result<Quat, IkError> {
    let n = q.length_squared();
    if n.is_finite() && n > 1e-12 {
        Ok(q.normalize())
    } else {
        Err(IkError::InvalidTarget)
    }
}

/// Radians in 0..=PI. Flexion is zero for a straight chain.
/// Swing and tip limits bound changes from the current animation, per sample.
#[derive(Clone, Copy, Debug)]
pub struct LimbLimits {
    pub min_flexion: f32,
    pub max_flexion: f32,
    /// Cone about the sampled upper segment (shoulder/hip).
    pub max_root_swing: f32,
    /// Maximum additional wrist/ankle turn after inheriting the lower segment.
    pub max_end_rotation: f32,
}

impl Default for LimbLimits {
    fn default() -> Self {
        Self {
            min_flexion: 0.,
            max_flexion: PI,
            max_root_swing: PI,
            max_end_rotation: PI,
        }
    }
}

/// Three cumulative rigid corrections to premultiply onto the original globals.
/// The local translations and scales of the two segments remain unchanged.
#[derive(Clone, Copy, Debug)]
pub struct LimbSolution {
    /// Upper, lower and end subtrees, in this order. Apply just one per node.
    pub corrections: [Mat4; 3],
    pub mid: Vec3,
    pub end: Vec3,
    pub flexion: f32,
    /// Residual distance to the original target, including blending and clamping.
    pub position_error: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IkError {
    InvalidChain,
    InvalidPose,
    InvalidTarget,
    InvalidLimits,
}

impl fmt::Display for IkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidChain => "invalid limb ancestry, traversal or pose size",
            Self::InvalidPose => "invalid joint transform or degenerate limb",
            Self::InvalidTarget => "invalid limb target, pole, weight or orientation",
            Self::InvalidLimits => "invalid limb angle limits",
        })
    }
}

impl std::error::Error for IkError {}

#[cfg(test)]
mod tests;
