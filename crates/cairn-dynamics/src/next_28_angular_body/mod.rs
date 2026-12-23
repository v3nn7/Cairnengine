//! Rotational degrees of freedom alongside the existing linear solver.
//!
//! Keep one entry per stable body ID. Offsets are world vectors from the
//! center of mass, quaternions map body axes to world space, angles are
//! radians. No operation here advances linear state or solves a contact.

use crate::joint::JointBody;
use crate::physics_runtime::Rigidbody;
use glam::{Quat, Vec3};

#[cfg(test)]
mod tests;

pub const ANGULAR_WGSL: &str = include_str!("angular_body.wgsl");

/// Inverse principal moments of a homogeneous cuboid about its center.
/// h contains scaled half-extents, so Ixx = m * (hy^2 + hz^2) / 3.
/// Singular or unrepresentable tensors lock rotation. A flat plate is valid.
#[must_use]
pub fn box_inverse_inertia(inv_mass: f32, h: Vec3) -> Vec3 {
    if !inv_mass.is_finite() || inv_mass <= 0.0 || !h.is_finite() || h.min_element() < 0.0 {
        return Vec3::ZERO;
    }
    let s = h.as_dvec3() * h.as_dvec3();
    let k = 3.0 * f64::from(inv_mass);
    let diagonal = Vec3::new(
        (k / (s.y + s.z)) as f32,
        (k / (s.x + s.z)) as f32,
        (k / (s.x + s.y)) as f32,
    );
    valid_diagonal(diagonal)
}

fn valid_diagonal(v: Vec3) -> Vec3 {
    if v.is_finite() && v.min_element() > 0.0 && v.length_squared() > 0.0 && v.recip().is_finite() {
        v
    } else {
        Vec3::ZERO
    }
}

fn unit(q: Quat) -> Option<Quat> {
    let len_sq = q.length_squared();
    (len_sq.is_finite() && len_sq > 1.0e-12).then(|| q.normalize())
}

/// Angular momentum is stored in world space. With no net torque, impulses
/// or damping it is invariant even when the principal axes precess.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AngularBody {
    rotation: Quat,
    inv_inertia: Vec3,
    momentum: Vec3,
    torque: Vec3,
}

impl AngularBody {
    /// Supply the positive diagonal in body principal axes, or zero to lock.
    #[must_use]
    pub fn new(rotation: Quat, inv_inertia: Vec3) -> Self {
        Self {
            rotation: unit(rotation).unwrap_or(Quat::IDENTITY),
            inv_inertia: valid_diagonal(inv_inertia),
            momentum: Vec3::ZERO,
            torque: Vec3::ZERO,
        }
    }

    /// Uses the runtime's own mass classification. Trigger filtering remains
    /// the responsibility of the narrow phase, as for linear forces.
    #[must_use]
    pub fn from_rigidbody(body: &Rigidbody, rotation: Quat) -> Self {
        let mut result = Self::new(rotation, Vec3::ZERO);
        result.sync_rigidbody(body);
        result
    }

    /// Refresh after mass, geometry, enabled flag or body-type changes.
    /// Becoming static discards spin and pending torque, but keeps the pose.
    pub fn sync_rigidbody(&mut self, body: &Rigidbody) {
        let inv_mass = if body.enabled {
            body.inverse_mass()
        } else {
            0.0
        };
        self.inv_inertia = box_inverse_inertia(inv_mass, body.collider.half_extents);
        if self.inv_inertia == Vec3::ZERO || !self.angular_velocity().is_finite() {
            self.clear_motion();
        }
    }

    pub fn clear_motion(&mut self) {
        self.momentum = Vec3::ZERO;
        self.torque = Vec3::ZERO;
    }

    #[must_use]
    pub fn rotation(&self) -> Quat {
        self.rotation
    }

    #[must_use]
    pub fn inverse_inertia_local(&self) -> Vec3 {
        self.inv_inertia
    }

    /// In kg m^2/s about the center of mass.
    #[must_use]
    pub fn angular_momentum(&self) -> Vec3 {
        self.momentum
    }

    // The caller owns translation. With zero linear weight, the existing
    // joint Jacobian returns precisely the angular part of the denominator.
    fn angular_frame(&self) -> JointBody {
        JointBody {
            position: Vec3::ZERO,
            rotation: self.rotation,
            inv_mass: 0.0,
            inv_inertia: self.inv_inertia,
        }
    }

    #[must_use]
    pub fn angular_velocity(&self) -> Vec3 {
        self.angular_frame().inv_inertia_world_mul(self.momentum)
    }

    /// Initialize spin, or import an angular velocity from a velocity solver.
    pub fn set_angular_velocity(&mut self, omega: Vec3) -> bool {
        if self.inv_inertia == Vec3::ZERO || !omega.is_finite() {
            return false;
        }
        let local = self.rotation.conjugate() * omega;
        self.set_momentum(self.rotation * (local / self.inv_inertia))
    }

    fn set_momentum(&mut self, value: Vec3) -> bool {
        if self.inv_inertia == Vec3::ZERO
            || !value.is_finite()
            || !self
                .angular_frame()
                .inv_inertia_world_mul(value)
                .is_finite()
        {
            return false;
        }
        self.momentum = value;
        true
    }

    /// Add this to the center-of-mass velocity for normal and friction rows.
    #[must_use]
    pub fn velocity_at_offset(&self, r: Vec3) -> Vec3 {
        self.angular_velocity().cross(r)
    }

    /// Add this to the existing linear inverse mass for each body in the row.
    /// Use the actual unit row direction, including for tangential impulses.
    #[must_use]
    pub fn angular_inverse_mass(&self, r: Vec3, direction: Vec3) -> f32 {
        self.angular_frame()
            .generalized_inv_mass(r, direction)
            .max(0.0)
    }

    /// Accumulate a world torque (N m) until the next valid momentum step.
    pub fn apply_torque(&mut self, torque: Vec3) -> bool {
        let sum = self.torque + torque;
        if self.inv_inertia == Vec3::ZERO || !sum.is_finite() {
            return false;
        }
        self.torque = sum;
        true
    }

    /// Angular part only. Forward the same force to the linear accumulator.
    pub fn apply_force_at_offset(&mut self, r: Vec3, force: Vec3) -> bool {
        self.apply_torque(r.cross(force))
    }

    /// An instantaneous change in world angular momentum, independent of dt.
    pub fn apply_angular_impulse(&mut self, impulse: Vec3) -> bool {
        self.set_momentum(self.momentum + impulse)
    }

    /// Angular part of a signed contact impulse, including warm-start deltas.
    pub fn apply_impulse_at_offset(&mut self, r: Vec3, impulse: Vec3) -> bool {
        self.apply_angular_impulse(r.cross(impulse))
    }

    /// Kick once per fixed substep, never per solver iteration. Uses the
    /// same per-second damping convention as Rigidbody's linear damping.
    pub fn integrate_momentum(&mut self, dt: f32, damping: f32) -> bool {
        if !dt.is_finite() || dt <= 0.0 || !damping.is_finite() || damping < 0.0 {
            return false;
        }
        let decay = (1.0 - damping * dt).max(0.0);
        let next = (self.momentum + self.torque * dt) * decay;
        if !self.set_momentum(next) {
            return false;
        }
        self.torque = Vec3::ZERO;
        true
    }

    /// Drift once alongside the linear position update. Split the rotational
    /// energy into a spherical term and two principal-axis terms. Each term
    /// rotates exactly about a fixed world or body axis. The symmetric local
    /// half/full/half sequence is second order and exact for symmetric tops.
    pub fn integrate_orientation(&mut self, dt: f32) -> bool {
        if !dt.is_finite() || dt <= 0.0 || self.inv_inertia == Vec3::ZERO {
            return false;
        }
        if self.momentum == Vec3::ZERO {
            return true;
        }

        // E = (base * |L|^2 + sum_i (D_i - base) * L_local_i^2) / 2.
        // Choose the median D so only two corrections remain. Split the
        // smaller correction to make it vanish for either pair of equal axes.
        let d = self.inv_inertia;
        let mut axes = [0, 1, 2];
        axes.sort_unstable_by(|&a, &b| d[a].total_cmp(&d[b]));
        let [lo, middle, hi] = axes;
        let base = d[middle];
        let (side, main) = if base - d[lo] <= d[hi] - base {
            (lo, hi)
        } else {
            (hi, lo)
        };

        let mut frame = self.angular_frame();
        let world_step = self.momentum * base * dt;
        if !world_step.length_squared().is_finite() {
            return false;
        }
        frame.apply_angular_correction(world_step);
        for (axis, h) in [(side, 0.5 * dt), (main, dt), (side, 0.5 * dt)] {
            let weight = d[axis] - base;
            if weight == 0.0 {
                continue;
            }
            let local_l = frame.rotation.conjugate() * self.momentum;
            let angle = local_l[axis] * weight * h;
            if !angle.is_finite() {
                return false;
            }
            frame.rotation *= Quat::from_axis_angle(Vec3::AXES[axis], angle);
        }
        frame.rotation = frame.rotation.normalize();
        if !frame.rotation.is_finite() || !frame.inv_inertia_world_mul(self.momentum).is_finite() {
            return false;
        }
        self.rotation = frame.rotation;
        true
    }

    /// Import one completed XPBD pose projection. Add its shortest world
    /// rotation / dt to predicted spin, accounting for quaternion double cover.
    pub fn commit_projection(&mut self, projected: Quat, dt: f32) -> bool {
        if !dt.is_finite() || dt <= 0.0 || self.inv_inertia == Vec3::ZERO {
            return false;
        }
        if projected == self.rotation || projected == -self.rotation {
            return true;
        }
        let Some(mut q) = unit(projected) else {
            return false;
        };
        if q.dot(self.rotation) < 0.0 {
            q = -q;
        }
        let delta = q * self.rotation.conjugate();
        let omega = self.angular_velocity() + delta.to_scaled_axis() / dt;
        let mut next = *self;
        next.rotation = q;
        if !next.set_angular_velocity(omega) {
            return false;
        }
        *self = next;
        true
    }

    /// Three consecutive `vec4<f32>` lanes (48 bytes) in `AngularBodyGpu` order.
    #[must_use]
    pub fn gpu_lanes(&self) -> [[f32; 4]; 3] {
        [
            self.rotation.to_array(),
            self.momentum.extend(0.0).to_array(),
            self.inv_inertia.extend(0.0).to_array(),
        ]
    }
}
