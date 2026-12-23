//! Stable body slots for the translational fixed-step runtime.

use super::{Joint, JointBody, JointPass, Quat, Report, Settings, SolveError, Vec3};
use crate::physics_runtime::{BodyId, PhysicsRuntime};
use std::collections::BTreeSet;

/// The joint index addresses a slot in this slice. BodyId survives removals
/// elsewhere in the runtime. Keep predicted orientations across substeps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RuntimeBody {
    pub id: BodyId,
    pub rotation: Quat,
    /// Diagonal inverse inertia in local space. Zero locks rotation.
    pub inv_inertia: Vec3,
}

impl JointPass {
    /// Call once after prediction and before collision detection in step_fixed.
    /// Applies the XPBD velocity change (corrected - predicted) / fixed_dt.
    /// Static and kinematic bodies may provide moving anchors but are never edited.
    pub fn project_runtime(
        &mut self,
        runtime: &mut PhysicsRuntime,
        slots: &mut [RuntimeBody],
        joints: &[Joint],
        settings: Settings,
    ) -> Result<Report, SolveError> {
        let dt = runtime.config().fixed_dt;
        let mut seen = BTreeSet::new();
        self.working.clear();
        for (i, slot) in slots.iter().enumerate() {
            let body = runtime
                .get_body(slot.id)
                .filter(|b| b.enabled && seen.insert(slot.id))
                .ok_or(SolveError::InvalidBody(i))?;
            let inv_mass = body.inverse_mass();
            self.working.push(JointBody {
                position: body.position,
                rotation: slot.rotation,
                inv_mass,
                inv_inertia: if inv_mass > 0.0 {
                    slot.inv_inertia
                } else {
                    Vec3::ZERO
                },
            });
        }

        let report = self.solve(joints, dt, settings)?;
        // Check the whole writeback before committing either side of any link.
        for (i, (slot, pose)) in slots.iter().zip(&self.working).enumerate() {
            if pose.inv_mass > 0.0 {
                let original = runtime
                    .get_body(slot.id)
                    .ok_or(SolveError::InvalidBody(i))?;
                let velocity = original.linear_velocity + (pose.position - original.position) / dt;
                if !velocity.is_finite() {
                    return Err(SolveError::InvalidBody(i));
                }
            }
        }
        for (slot, pose) in slots.iter_mut().zip(&self.working) {
            if pose.inv_mass > 0.0 {
                let body = runtime.get_body_mut(slot.id).expect("validated body slot");
                body.linear_velocity += (pose.position - body.position) / dt;
                body.position = pose.position;
                slot.rotation = pose.rotation;
            }
        }
        Ok(report)
    }
}
