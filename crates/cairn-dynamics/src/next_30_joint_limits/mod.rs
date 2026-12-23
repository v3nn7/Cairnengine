//! Bounded, tolerance-aware projection for the existing XPBD joint types.
//! See INTEGRATION.md for the fixed-step hook and optional GPU diagnostics.

use crate::joint::{HingeJoint, Joint, JointBody};
use glam::{Quat, Vec3};

mod runtime;
pub use runtime::RuntimeBody;
pub mod diagnostics;

#[cfg(test)]
mod tests;

/// Hard ceiling even for an untrusted scene setting.
pub const MAX_ITERATIONS: u32 = 32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// World units. Applies to anchor separation or distance from rest length.
    pub position_tolerance: f32,
    /// Radians. Applies independently to axis alignment and signed stops.
    pub angle_tolerance: f32,
    /// Zero measures the current state without projecting.
    pub max_iterations: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            position_tolerance: 1e-4,
            angle_tolerance: 1e-3,
            max_iterations: 8,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Report {
    pub iterations: u32,
    pub max_position_error: f32,
    /// Maximum of axis misalignment, hinge limit violation and weld rotation error.
    pub max_angle_error: f32,
    pub converged: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SolveError {
    InvalidStep,
    InvalidSettings,
    /// Slot index, including missing, disabled or duplicate runtime bindings.
    InvalidBody(usize),
    /// Index in the joint slice, including stale indices and self-links.
    InvalidJoint(usize),
    /// Overflow while projecting or measuring a joint.
    NonFiniteResult(usize),
}

/// Reuse this scratch space between substeps. No persistent warm-start state.
#[derive(Clone, Default, Debug)]
pub struct JointPass {
    working: Vec<JointBody>,
    multipliers: Vec<[f32; 3]>,
}

impl JointPass {
    /// Supply a slice such as `JointSolver::joints()` in stable solve order.
    /// An error leaves the original poses intact. A finite unconverged result
    /// commits the last complete sweep and reports its remaining violations.
    pub fn project(
        &mut self,
        joints: &[Joint],
        bodies: &mut [JointBody],
        dt: f32,
        settings: Settings,
    ) -> Result<Report, SolveError> {
        self.working.clear();
        self.working.extend_from_slice(bodies);
        let report = self.solve(joints, dt, settings)?;
        bodies.copy_from_slice(&self.working);
        Ok(report)
    }

    fn solve(
        &mut self,
        joints: &[Joint],
        dt: f32,
        settings: Settings,
    ) -> Result<Report, SolveError> {
        if dt <= 0.0 || !(dt * dt).is_normal() {
            return Err(SolveError::InvalidStep);
        }
        if !nonnegative(settings.position_tolerance) || !nonnegative(settings.angle_tolerance) {
            return Err(SolveError::InvalidSettings);
        }
        for (i, body) in self.working.iter().enumerate() {
            if !valid_body(body) {
                return Err(SolveError::InvalidBody(i));
            }
        }
        for (i, joint) in joints.iter().enumerate() {
            let (a, b) = joint.body_pair();
            if a == b || a >= self.working.len() || b >= self.working.len() || !valid_joint(joint) {
                return Err(SolveError::InvalidJoint(i));
            }
        }

        // JointSolver::solve resets its multipliers on every call. Keep one
        // set across sweeps here so early-exit checks preserve soft compliance.
        self.multipliers.clear();
        self.multipliers.resize(joints.len(), [0.0; 3]);
        let mut report = measure(joints, &self.working, settings, 0)?;
        let budget = settings.max_iterations.min(MAX_ITERATIONS);
        while !report.converged && report.iterations < budget {
            for (i, (joint, values)) in joints.iter().zip(&mut self.multipliers).enumerate() {
                let (ia, ib) = joint.body_pair();
                let [a, b] = self
                    .working
                    .get_disjoint_mut([ia, ib])
                    .map_err(|_| SolveError::InvalidJoint(i))?;
                let (p, r) = errors(joint, a, b);
                if p <= settings.position_tolerance && r <= settings.angle_tolerance {
                    continue;
                }
                let [pos, axis, limit] = values;
                let result = match joint {
                    Joint::BallSocket(j) => j.solve(a, b, dt, pos),
                    Joint::DistanceSpring(j) => j.solve(a, b, dt, pos),
                    Joint::Hinge(j) => {
                        let mut h = *j;
                        if p <= settings.position_tolerance {
                            h.pos_compliance = f32::INFINITY;
                            if let Some(swing) = small_swing(&h, a, b, settings.angle_tolerance) {
                                swing.solve(a, b, dt, pos, &mut 0.0, axis);
                                h.align_compliance = f32::INFINITY;
                            }
                        }
                        h.solve(a, b, dt, pos, axis, limit)
                    }
                    Joint::Fixed(j) => {
                        let mut weld = *j;
                        if p <= settings.position_tolerance {
                            weld.pos_compliance = f32::INFINITY;
                        }
                        weld.solve(a, b, dt, pos, axis)
                    }
                };
                if !result.lambda.is_finite()
                    || values.iter().any(|v| !v.is_finite())
                    || !valid_body(a)
                    || !valid_body(b)
                {
                    return Err(SolveError::NonFiniteResult(i));
                }
            }
            // Later links can displace a shared body. Only the final poses of
            // the whole sweep determine convergence, never ConstraintResult.
            report = measure(joints, &self.working, settings, report.iterations + 1)?;
        }
        Ok(report)
    }
}

// The original alignment row computes acos(dot), which rounds small tilts
// to zero. Express that same swing as a zero-width stop around cross(u, v), using
// the existing atan2 twist measurement, inverse inertia and XPBD multiplier.
// Only do this when the pivot won't move before the angular projection.
fn small_swing(h: &HingeJoint, a: &JointBody, b: &JointBody, tolerance: f32) -> Option<HingeJoint> {
    const THRESHOLD: f32 = 1e-3;
    if tolerance >= THRESHOLD || !h.align_compliance.is_finite() {
        return None;
    }
    let u = a.world_dir(h.axis_a);
    let v = b.world_dir(h.axis_b);
    let cross = u.cross(v);
    let swing = cross.length().atan2(u.dot(v));
    if swing <= tolerance || swing >= THRESHOLD {
        return None;
    }
    let normal = cross.try_normalize()?;
    Some(HingeJoint {
        axis_a: a.rotation.conjugate() * normal,
        axis_b: b.rotation.conjugate() * normal,
        ref_a: h.axis_a,
        ref_b: h.axis_b,
        align_compliance: f32::INFINITY,
        limit_compliance: h.align_compliance,
        limits: Some((0.0, 0.0)),
        ..*h
    })
}

fn measure(
    joints: &[Joint],
    bodies: &[JointBody],
    settings: Settings,
    iterations: u32,
) -> Result<Report, SolveError> {
    let (mut position, mut angle) = (0.0_f32, 0.0_f32);
    for (i, joint) in joints.iter().enumerate() {
        let (a, b) = joint.body_pair();
        let (p, r) = errors(joint, &bodies[a], &bodies[b]);
        if !p.is_finite() || !r.is_finite() {
            return Err(SolveError::NonFiniteResult(i));
        }
        position = position.max(p);
        angle = angle.max(r);
    }
    Ok(Report {
        iterations,
        max_position_error: position,
        max_angle_error: angle,
        converged: position <= settings.position_tolerance && angle <= settings.angle_tolerance,
    })
}

// Infinite compliance disables the corresponding row in joint.rs.
fn errors(joint: &Joint, a: &JointBody, b: &JointBody) -> (f32, f32) {
    let (compliance, angle) = match joint {
        Joint::DistanceSpring(j) => (j.compliance, 0.0),
        Joint::BallSocket(j) => (j.compliance, 0.0),
        Joint::Hinge(j) => {
            let mut angle = 0.0_f32;
            if j.align_compliance.is_finite() {
                let u = a.world_dir(j.axis_a);
                let v = b.world_dir(j.axis_b);
                angle = u.cross(v).length().atan2(u.dot(v));
            }
            if let Some((lo, hi)) = j.limits.filter(|_| j.limit_compliance.is_finite()) {
                let twist = j.current_angle(a, b);
                angle = angle.max((twist - twist.clamp(lo, hi)).abs());
            }
            (j.pos_compliance, angle)
        }
        Joint::Fixed(j) => {
            let delta = b.rotation * (a.rotation * j.rest_orientation).conjugate();
            let angle = if j.rot_compliance.is_finite() {
                2.0 * delta.xyz().length().atan2(delta.w.abs())
            } else {
                0.0
            };
            (j.pos_compliance, angle)
        }
    };
    let position = if compliance.is_finite() {
        joint.position_error(a, b)
    } else {
        0.0
    };
    (position, angle)
}

fn nonnegative(value: f32) -> bool {
    value.is_finite() && value >= 0.0
}

fn valid_body(body: &JointBody) -> bool {
    body.position.is_finite()
        && body.rotation.is_normalized()
        && nonnegative(body.inv_mass)
        && body.inv_inertia.is_finite()
        && body.inv_inertia.min_element() >= 0.0
}

fn valid_frame(axis: Vec3, reference: Vec3) -> bool {
    axis.is_normalized() && reference.is_normalized() && axis.dot(reference).abs() <= 1e-4
}

fn valid_joint(joint: &Joint) -> bool {
    let anchors = |a: Vec3, b: Vec3| a.is_finite() && b.is_finite();
    match joint {
        Joint::BallSocket(j) => anchors(j.anchor_a, j.anchor_b) && j.compliance >= 0.0,
        Joint::DistanceSpring(j) => {
            anchors(j.anchor_a, j.anchor_b) && nonnegative(j.rest_length) && j.compliance >= 0.0
        }
        Joint::Fixed(j) => {
            anchors(j.anchor_a, j.anchor_b)
                && j.rest_orientation.is_normalized()
                && j.pos_compliance >= 0.0
                && j.rot_compliance >= 0.0
        }
        Joint::Hinge(j) => {
            anchors(j.anchor_a, j.anchor_b)
                && valid_frame(j.axis_a, j.ref_a)
                && valid_frame(j.axis_b, j.ref_b)
                && j.limits
                    .is_none_or(|(lo, hi)| lo.is_finite() && hi.is_finite() && lo <= hi)
                && j.pos_compliance >= 0.0
                && j.align_compliance >= 0.0
                && j.limit_compliance >= 0.0
        }
    }
}
