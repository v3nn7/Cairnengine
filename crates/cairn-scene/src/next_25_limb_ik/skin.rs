//! SkinSampler adapter. Mount this file as a child of skeleton (see README.md).
use super::{Skeleton, SkinSampler};
use std::ptr;

#[path = "mod.rs"]
mod ik;
pub use ik::*;

/// A chain bound to a particular compiled rig, including its helper nodes.
pub struct RigLimb<'rig> {
    rig: &'rig Skeleton,
    binding: LimbBinding,
}

impl Skeleton {
    /// Bind stable node IDs, independent of palette or source node order.
    pub fn bind_limb(&self, [root, mid, end]: [u64; 3]) -> Result<RigLimb<'_>, IkError> {
        let index = |id| self.index.get(&id).copied().ok_or(IkError::InvalidChain);
        let chain = [index(root)?, index(mid)?, index(end)?];
        let binding = LimbBinding::bind(chain, &self.parents, &self.traversal)?;
        Ok(RigLimb { rig: self, binding })
    }
}

impl RigLimb<'_> {
    /// Access the same binding for a compute pass using this rig's node order.
    pub fn binding(&self) -> &LimbBinding {
        &self.binding
    }
}

/// Input for one frame. Keep the bound limb and update only its goal and limits.
#[derive(Clone, Copy)]
pub struct LimbGoal<'a> {
    pub limb: &'a RigLimb<'a>,
    pub target: LimbTarget,
    pub limits: LimbLimits,
}

impl SkinSampler<'_> {
    /// Call only after sampling all globals and before building the palette.
    /// On error abort the sample. A fresh sample overwrites all globals.
    pub(super) fn apply_limb_goals(&mut self, goals: &[LimbGoal<'_>]) -> Result<(), IkError> {
        for goal in goals {
            if !ptr::eq(self.rig, goal.limb.rig) {
                return Err(IkError::InvalidChain);
            }
            goal.limb
                .binding
                .apply(&mut self.globals, goal.target, goal.limits)?;
        }
        Ok(())
    }
}
