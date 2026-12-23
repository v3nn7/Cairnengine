use super::{IkError, LimbLimits, LimbSolution, LimbTarget, solve_limb};
use glam::Mat4;

/// Per-rig binding in node-buffer order, independent of joint palette order.
/// Rebind after changing the rig's topology or node order.
#[derive(Debug)]
pub struct LimbBinding {
    chain: [usize; 3],
    regions: Vec<u32>,
}

impl LimbBinding {
    /// Use Skeleton's already compiled parents and parent-first traversal.
    /// The three node indices must be distinct and form an ancestor chain.
    /// Animated helper nodes may occur between the selected joints.
    pub fn bind(
        chain: [usize; 3],
        parents: &[Option<usize>],
        traversal: &[usize],
    ) -> Result<Self, IkError> {
        let count = parents.len();
        if traversal.len() != count
            || chain.iter().any(|&i| i >= count)
            || chain[0] == chain[1]
            || chain[1] == chain[2]
            || chain[0] == chain[2]
        {
            return Err(IkError::InvalidChain);
        }

        let mut regions = vec![u32::MAX; count];
        for &i in traversal {
            if regions.get(i) != Some(&u32::MAX) {
                return Err(IkError::InvalidChain);
            }
            let inherited = match parents[i] {
                Some(p) => *regions.get(p).ok_or(IkError::InvalidChain)?,
                None => 0,
            };
            if inherited == u32::MAX {
                return Err(IkError::InvalidChain);
            }
            regions[i] = if let Some(joint) = chain.iter().position(|&index| index == i) {
                if inherited != joint as u32 {
                    return Err(IkError::InvalidChain);
                }
                inherited + 1
            } else {
                inherited
            };
        }
        Ok(Self { chain, regions })
    }

    /// GPU storage buffer. 0 skips the node, 1..=3 select one correction.
    pub fn regions(&self) -> &[u32] {
        &self.regions
    }

    /// Read only the three sampled joints. Use this for the GPU path.
    pub fn solve(
        &self,
        globals: &[Mat4],
        target: LimbTarget,
        limits: LimbLimits,
    ) -> Result<LimbSolution, IkError> {
        if globals.len() != self.regions.len() {
            return Err(IkError::InvalidChain);
        }
        solve_limb(self.chain.map(|i| globals[i]), target, limits)
    }

    /// CPU path. All affected globals are checked before any write.
    /// This does not allocate, resample the clip, or change the rig.
    pub fn apply(
        &self,
        globals: &mut [Mat4],
        target: LimbTarget,
        limits: LimbLimits,
    ) -> Result<LimbSolution, IkError> {
        let solution = self.solve(globals, target, limits)?;
        let affected = self.regions.iter().enumerate().filter(|&(_, &r)| r != 0);
        for (i, &region) in affected.clone() {
            let correction = solution.corrections[region as usize - 1];
            if !(correction * globals[i]).is_finite() {
                return Err(IkError::InvalidPose);
            }
        }
        for (i, &region) in affected {
            globals[i] = solution.corrections[region as usize - 1] * globals[i];
        }
        Ok(solution)
    }
}
