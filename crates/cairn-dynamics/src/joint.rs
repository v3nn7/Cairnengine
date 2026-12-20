//! Position-based dynamics (XPBD) joint constraint solvers.
//!
//! Provides distance spring, ball-socket, hinge (with optional angle limits),
//! and fixed constraints along with a Gauss-Seidel [`JointSolver`].

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

const EPSILON: f32 = 1e-6;
const SATISFIED_TOLERANCE: f32 = 1e-4;

/// Rigid-body state manipulated by position-based joint constraints.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct JointBody {
    pub position: Vec3,
    pub rotation: Quat,
    /// Inverse mass (`0.0` for static or kinematic bodies).
    pub inv_mass: f32,
    /// Local-space diagonal inverse inertia tensor (`Vec3::ZERO` for non-rotating bodies).
    pub inv_inertia: Vec3,
}

impl Default for JointBody {
    fn default() -> Self {
        Self::dynamic(Vec3::ZERO, 1.0)
    }
}

impl JointBody {
    /// Creates a body with explicit inverse mass and local diagonal inverse inertia.
    pub fn new(position: Vec3, rotation: Quat, inv_mass: f32, inv_inertia: Vec3) -> Self {
        let rot = if rotation.is_finite() && rotation.length_squared() > EPSILON {
            rotation.normalize()
        } else {
            Quat::IDENTITY
        };
        let im = if inv_mass.is_finite() {
            inv_mass.max(0.0)
        } else {
            0.0
        };
        let ii = Vec3::new(
            if inv_inertia.x.is_finite() {
                inv_inertia.x.max(0.0)
            } else {
                0.0
            },
            if inv_inertia.y.is_finite() {
                inv_inertia.y.max(0.0)
            } else {
                0.0
            },
            if inv_inertia.z.is_finite() {
                inv_inertia.z.max(0.0)
            } else {
                0.0
            },
        );
        Self {
            position,
            rotation: rot,
            inv_mass: im,
            inv_inertia: ii,
        }
    }

    /// Creates a dynamic body with isotropic inertia derived from `mass`.
    /// Non-positive or non-finite masses yield a static body.
    pub fn dynamic(position: Vec3, mass: f32) -> Self {
        if !mass.is_finite() || mass <= 0.0 {
            return Self::static_at(position, Quat::IDENTITY);
        }
        let inv_m = 1.0 / mass;
        Self {
            position,
            rotation: Quat::IDENTITY,
            inv_mass: inv_m,
            inv_inertia: Vec3::splat(inv_m),
        }
    }

    /// Creates an immovable static body at `position` and `rotation`.
    pub fn static_at(position: Vec3, rotation: Quat) -> Self {
        Self::new(position, rotation, 0.0, Vec3::ZERO)
    }

    /// Returns `true` if both translational and rotational inverse masses are zero.
    pub fn is_static(&self) -> bool {
        self.inv_mass <= 0.0 && self.inv_inertia.length_squared() <= 0.0
    }

    /// Transforms a local-space anchor point into world space.
    pub fn local_to_world(&self, local_point: Vec3) -> Vec3 {
        self.position + self.rotation.mul_vec3(local_point)
    }

    /// Transforms a local-space direction vector into world space.
    pub fn world_dir(&self, local_dir: Vec3) -> Vec3 {
        self.rotation.mul_vec3(local_dir)
    }

    /// Multiplies a world-space vector by this body's world-space inverse inertia tensor.
    pub fn inv_inertia_world_mul(&self, v: Vec3) -> Vec3 {
        if self.inv_inertia.length_squared() <= 0.0 {
            return Vec3::ZERO;
        }
        let local = self.rotation.conjugate().mul_vec3(v);
        let scaled = local * self.inv_inertia;
        self.rotation.mul_vec3(scaled)
    }

    /// Computes the generalized inverse mass along unit direction `n` at offset `r_world`.
    pub fn generalized_inv_mass(&self, r_world: Vec3, n: Vec3) -> f32 {
        let r_cross_n = r_world.cross(n);
        let rot_term = r_cross_n.dot(self.inv_inertia_world_mul(r_cross_n));
        self.inv_mass + rot_term
    }

    /// Computes the angular generalized inverse mass around unit axis `n`.
    pub fn angular_inv_mass(&self, n: Vec3) -> f32 {
        n.dot(self.inv_inertia_world_mul(n))
    }

    /// Applies a positional XPBD impulse `p` at world-space lever arm `r_world`.
    pub fn apply_positional_impulse(&mut self, r_world: Vec3, p: Vec3) {
        if self.inv_mass > 0.0 {
            self.position += p * self.inv_mass;
        }
        if self.inv_inertia.length_squared() > 0.0 {
            let d_theta = self.inv_inertia_world_mul(r_world.cross(p));
            self.apply_angular_correction(d_theta);
        }
    }

    /// Applies a world-space incremental rotation vector `d_theta`.
    pub fn apply_angular_correction(&mut self, d_theta: Vec3) {
        if d_theta.length_squared() > 0.0 && d_theta.is_finite() {
            let dq = Quat::from_scaled_axis(d_theta);
            self.rotation = (dq * self.rotation).normalize();
        }
    }
}

/// Summary returned by an individual constraint solve pass.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConstraintResult {
    /// Magnitude of constraint violation measured at solve time.
    pub error: f32,
    /// Lagrange multiplier delta applied during this solve.
    pub lambda: f32,
    /// Whether the violation was within [`SATISFIED_TOLERANCE`].
    pub satisfied: bool,
}

impl ConstraintResult {
    fn satisfied(error: f32) -> Self {
        Self {
            error,
            lambda: 0.0,
            satisfied: error <= SATISFIED_TOLERANCE,
        }
    }
}

/// Distance / spring constraint connecting two local anchor points.
///
/// Setting `compliance` to `0.0` produces a rigid distance rod; positive
/// compliance (`1.0 / stiffness`) produces a soft XPBD spring.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DistanceSpringJoint {
    pub body_a: usize,
    pub body_b: usize,
    pub anchor_a: Vec3,
    pub anchor_b: Vec3,
    pub rest_length: f32,
    pub compliance: f32,
}

impl DistanceSpringJoint {
    /// Creates a new distance spring constraint.
    pub fn new(
        body_a: usize,
        body_b: usize,
        anchor_a: Vec3,
        anchor_b: Vec3,
        rest_length: f32,
        compliance: f32,
    ) -> Self {
        Self {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            rest_length: if rest_length.is_finite() {
                rest_length.max(0.0)
            } else {
                0.0
            },
            compliance: if compliance.is_finite() {
                compliance.max(0.0)
            } else {
                f32::INFINITY
            },
        }
    }

    /// Creates a spring with a stiffness value (converted to `compliance = 1.0 / stiffness`).
    pub fn with_stiffness(
        body_a: usize,
        body_b: usize,
        anchor_a: Vec3,
        anchor_b: Vec3,
        rest_length: f32,
        stiffness: f32,
    ) -> Self {
        let compliance = if stiffness.is_finite() && stiffness > 0.0 {
            1.0 / stiffness
        } else {
            f32::INFINITY
        };
        Self::new(body_a, body_b, anchor_a, anchor_b, rest_length, compliance)
    }

    /// Solves the distance spring constraint for one Gauss-Seidel iteration.
    pub fn solve(
        &self,
        a: &mut JointBody,
        b: &mut JointBody,
        dt: f32,
        accumulated_lambda: &mut f32,
    ) -> ConstraintResult {
        solve_distance_constraint(
            a,
            b,
            self.anchor_a,
            self.anchor_b,
            self.rest_length,
            self.compliance,
            dt,
            accumulated_lambda,
        )
    }
}

/// Ball-and-socket constraint keeping two local anchors coincident while
/// leaving relative rotation unconstrained.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BallSocketJoint {
    pub body_a: usize,
    pub body_b: usize,
    pub anchor_a: Vec3,
    pub anchor_b: Vec3,
    pub compliance: f32,
}

impl BallSocketJoint {
    /// Creates a new ball-socket joint.
    pub fn new(
        body_a: usize,
        body_b: usize,
        anchor_a: Vec3,
        anchor_b: Vec3,
        compliance: f32,
    ) -> Self {
        Self {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            compliance: if compliance.is_finite() {
                compliance.max(0.0)
            } else {
                f32::INFINITY
            },
        }
    }

    /// Solves the ball-socket pivot constraint for one Gauss-Seidel iteration.
    pub fn solve(
        &self,
        a: &mut JointBody,
        b: &mut JointBody,
        dt: f32,
        accumulated_lambda: &mut f32,
    ) -> ConstraintResult {
        solve_distance_constraint(
            a,
            b,
            self.anchor_a,
            self.anchor_b,
            0.0,
            self.compliance,
            dt,
            accumulated_lambda,
        )
    }
}

/// Hinge (revolute) joint allowing rotation around a single shared axis,
/// with optional angular limits `[min_angle, max_angle]` in radians.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HingeJoint {
    pub body_a: usize,
    pub body_b: usize,
    pub anchor_a: Vec3,
    pub anchor_b: Vec3,
    /// Unit hinge axis in body A's local space.
    pub axis_a: Vec3,
    /// Unit hinge axis in body B's local space.
    pub axis_b: Vec3,
    /// Unit reference direction orthogonal to `axis_a` in body A's local space.
    pub ref_a: Vec3,
    /// Unit reference direction orthogonal to `axis_b` in body B's local space.
    pub ref_b: Vec3,
    /// Optional angular limits `(min_angle, max_angle)` in radians.
    pub limits: Option<(f32, f32)>,
    pub pos_compliance: f32,
    pub align_compliance: f32,
    pub limit_compliance: f32,
}

impl HingeJoint {
    /// Creates a hinge joint with automatically chosen orthogonal reference axes.
    pub fn new(
        body_a: usize,
        body_b: usize,
        anchor_a: Vec3,
        anchor_b: Vec3,
        axis_a: Vec3,
        axis_b: Vec3,
    ) -> Self {
        let ax_a = normalize_or_fallback(axis_a, Vec3::Y);
        let ax_b = normalize_or_fallback(axis_b, Vec3::Y);
        let ref_a = orthonormal_basis(ax_a);
        let ref_b = orthonormal_basis(ax_b);
        Self {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            axis_a: ax_a,
            axis_b: ax_b,
            ref_a,
            ref_b,
            limits: None,
            pos_compliance: 0.0,
            align_compliance: 0.0,
            limit_compliance: 0.0,
        }
    }

    /// Sets explicit local-space reference directions used to measure the hinge angle.
    pub fn with_reference_axes(mut self, ref_a: Vec3, ref_b: Vec3) -> Self {
        self.ref_a = orthogonal_unit_or_fallback(ref_a, self.axis_a);
        self.ref_b = orthogonal_unit_or_fallback(ref_b, self.axis_b);
        self
    }

    /// Enables angular limits `(min_angle, max_angle)` in radians.
    /// Reversed bounds are automatically swapped.
    pub fn with_limits(mut self, min_angle: f32, max_angle: f32) -> Self {
        if min_angle.is_finite() && max_angle.is_finite() {
            let (lo, hi) = if min_angle <= max_angle {
                (min_angle, max_angle)
            } else {
                (max_angle, min_angle)
            };
            self.limits = Some((lo, hi));
        }
        self
    }

    /// Sets compliance values for the pivot, axis alignment, and angle limit constraints.
    pub fn with_compliance(
        mut self,
        pos_compliance: f32,
        align_compliance: f32,
        limit_compliance: f32,
    ) -> Self {
        self.pos_compliance = sanitize_compliance(pos_compliance);
        self.align_compliance = sanitize_compliance(align_compliance);
        self.limit_compliance = sanitize_compliance(limit_compliance);
        self
    }

    /// Measures the current signed hinge angle (in radians, `[-PI, PI]`)
    /// from body A's reference axis to body B's reference axis around body A's hinge axis.
    pub fn current_angle(&self, a: &JointBody, b: &JointBody) -> f32 {
        let axis = a.world_dir(self.axis_a).normalize_or_zero();
        if axis.length_squared() <= EPSILON {
            return 0.0;
        }
        let n1 = a.world_dir(self.ref_a);
        let n2 = b.world_dir(self.ref_b);
        let p1 = (n1 - axis * n1.dot(axis)).normalize_or_zero();
        let p2 = (n2 - axis * n2.dot(axis)).normalize_or_zero();
        if p1.length_squared() <= EPSILON || p2.length_squared() <= EPSILON {
            return 0.0;
        }
        p1.cross(p2).dot(axis).atan2(p1.dot(p2))
    }

    /// Solves pivot coincidence, hinge axis alignment, and optional angle limits.
    pub fn solve(
        &self,
        a: &mut JointBody,
        b: &mut JointBody,
        dt: f32,
        pos_lambda: &mut f32,
        align_lambda: &mut f32,
        limit_lambda: &mut f32,
    ) -> ConstraintResult {
        let pos_res = solve_distance_constraint(
            a,
            b,
            self.anchor_a,
            self.anchor_b,
            0.0,
            self.pos_compliance,
            dt,
            pos_lambda,
        );
        let align_res = self.solve_axis_alignment(a, b, dt, align_lambda);
        let limit_res = self.solve_angle_limits(a, b, dt, limit_lambda);

        let max_err = pos_res.error.max(align_res.error).max(limit_res.error);
        ConstraintResult {
            error: max_err,
            lambda: pos_res.lambda + align_res.lambda + limit_res.lambda,
            satisfied: pos_res.satisfied && align_res.satisfied && limit_res.satisfied,
        }
    }

    fn solve_axis_alignment(
        &self,
        a: &mut JointBody,
        b: &mut JointBody,
        dt: f32,
        accumulated_lambda: &mut f32,
    ) -> ConstraintResult {
        if !dt.is_finite() || dt <= 0.0 || !self.align_compliance.is_finite() {
            return ConstraintResult::satisfied(0.0);
        }

        let a1 = a.world_dir(self.axis_a).normalize_or_zero();
        let a2 = b.world_dir(self.axis_b).normalize_or_zero();
        let dot = a1.dot(a2).clamp(-1.0, 1.0);
        let theta = dot.acos();
        if theta <= EPSILON {
            return ConstraintResult::satisfied(theta);
        }

        let cross = a1.cross(a2);
        let n = if cross.length_squared() > EPSILON * EPSILON {
            cross.normalize()
        } else {
            // 180-degree anti-parallel singularity: pick any orthogonal axis.
            orthonormal_basis(a1)
        };

        let w1 = a.angular_inv_mass(n);
        let w2 = b.angular_inv_mass(n);
        let alpha = self.align_compliance / (dt * dt);
        let denom = w1 + w2 + alpha;
        if denom <= EPSILON {
            return ConstraintResult::satisfied(theta);
        }

        let dlambda = (-theta - alpha * *accumulated_lambda) / denom;
        *accumulated_lambda += dlambda;

        let ang_impulse = n * dlambda;
        a.apply_angular_correction(a.inv_inertia_world_mul(-ang_impulse));
        b.apply_angular_correction(b.inv_inertia_world_mul(ang_impulse));

        ConstraintResult {
            error: theta,
            lambda: dlambda,
            satisfied: theta <= SATISFIED_TOLERANCE,
        }
    }

    fn solve_angle_limits(
        &self,
        a: &mut JointBody,
        b: &mut JointBody,
        dt: f32,
        accumulated_lambda: &mut f32,
    ) -> ConstraintResult {
        let Some((min_angle, max_angle)) = self.limits else {
            return ConstraintResult::satisfied(0.0);
        };
        if !dt.is_finite() || dt <= 0.0 || !self.limit_compliance.is_finite() {
            return ConstraintResult::satisfied(0.0);
        }

        let angle = self.current_angle(a, b);
        let violation = if angle < min_angle {
            angle - min_angle
        } else if angle > max_angle {
            angle - max_angle
        } else {
            *accumulated_lambda = 0.0;
            return ConstraintResult::satisfied(0.0);
        };

        let n = a.world_dir(self.axis_a).normalize_or_zero();
        if n.length_squared() <= EPSILON {
            return ConstraintResult::satisfied(violation.abs());
        }

        let w1 = a.angular_inv_mass(n);
        let w2 = b.angular_inv_mass(n);
        let alpha = self.limit_compliance / (dt * dt);
        let denom = w1 + w2 + alpha;
        if denom <= EPSILON {
            return ConstraintResult::satisfied(violation.abs());
        }

        let dlambda = (-violation - alpha * *accumulated_lambda) / denom;
        *accumulated_lambda += dlambda;

        let ang_impulse = n * dlambda;
        a.apply_angular_correction(a.inv_inertia_world_mul(-ang_impulse));
        b.apply_angular_correction(b.inv_inertia_world_mul(ang_impulse));

        ConstraintResult {
            error: violation.abs(),
            lambda: dlambda,
            satisfied: violation.abs() <= SATISFIED_TOLERANCE,
        }
    }
}

/// Fixed (weld) joint locking both pivot position and relative orientation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FixedJoint {
    pub body_a: usize,
    pub body_b: usize,
    pub anchor_a: Vec3,
    pub anchor_b: Vec3,
    /// Target relative rotation from body A to body B (`a.rotation.conjugate() * b.rotation`).
    pub rest_orientation: Quat,
    pub pos_compliance: f32,
    pub rot_compliance: f32,
}

impl FixedJoint {
    /// Creates a new fixed joint with an explicit relative orientation.
    pub fn new(
        body_a: usize,
        body_b: usize,
        anchor_a: Vec3,
        anchor_b: Vec3,
        rest_orientation: Quat,
    ) -> Self {
        let q = if rest_orientation.is_finite() && rest_orientation.length_squared() > EPSILON {
            rest_orientation.normalize()
        } else {
            Quat::IDENTITY
        };
        Self {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            rest_orientation: q,
            pos_compliance: 0.0,
            rot_compliance: 0.0,
        }
    }

    /// Creates a fixed joint preserving the current world-space relative rotation of `a` and `b`.
    pub fn from_current_pose(
        body_a: usize,
        body_b: usize,
        a: &JointBody,
        b: &JointBody,
        world_anchor: Vec3,
    ) -> Self {
        let anchor_a = a.rotation.conjugate().mul_vec3(world_anchor - a.position);
        let anchor_b = b.rotation.conjugate().mul_vec3(world_anchor - b.position);
        let rest_orientation = (a.rotation.conjugate() * b.rotation).normalize();
        Self::new(body_a, body_b, anchor_a, anchor_b, rest_orientation)
    }

    /// Sets positional and rotational compliance values.
    pub fn with_compliance(mut self, pos_compliance: f32, rot_compliance: f32) -> Self {
        self.pos_compliance = sanitize_compliance(pos_compliance);
        self.rot_compliance = sanitize_compliance(rot_compliance);
        self
    }

    /// Solves both the positional weld and relative orientation constraints.
    pub fn solve(
        &self,
        a: &mut JointBody,
        b: &mut JointBody,
        dt: f32,
        pos_lambda: &mut f32,
        rot_lambda: &mut f32,
    ) -> ConstraintResult {
        let pos_res = solve_distance_constraint(
            a,
            b,
            self.anchor_a,
            self.anchor_b,
            0.0,
            self.pos_compliance,
            dt,
            pos_lambda,
        );
        let rot_res = self.solve_orientation(a, b, dt, rot_lambda);

        ConstraintResult {
            error: pos_res.error.max(rot_res.error),
            lambda: pos_res.lambda + rot_res.lambda,
            satisfied: pos_res.satisfied && rot_res.satisfied,
        }
    }

    fn solve_orientation(
        &self,
        a: &mut JointBody,
        b: &mut JointBody,
        dt: f32,
        accumulated_lambda: &mut f32,
    ) -> ConstraintResult {
        if !dt.is_finite() || dt <= 0.0 || !self.rot_compliance.is_finite() {
            return ConstraintResult::satisfied(0.0);
        }

        let target_b = (a.rotation * self.rest_orientation).normalize();
        let mut dq = (b.rotation * target_b.conjugate()).normalize();
        if dq.w < 0.0 {
            dq = -dq;
        }
        let axis_sin = Vec3::new(dq.x, dq.y, dq.z);
        let sin_half = axis_sin.length();
        if sin_half <= EPSILON {
            return ConstraintResult::satisfied(0.0);
        }

        let theta = 2.0 * sin_half.atan2(dq.w.clamp(0.0, 1.0));
        if theta <= EPSILON {
            return ConstraintResult::satisfied(theta);
        }
        let n = axis_sin / sin_half;

        let w1 = a.angular_inv_mass(n);
        let w2 = b.angular_inv_mass(n);
        let alpha = self.rot_compliance / (dt * dt);
        let denom = w1 + w2 + alpha;
        if denom <= EPSILON {
            return ConstraintResult::satisfied(theta);
        }

        let dlambda = (-theta - alpha * *accumulated_lambda) / denom;
        *accumulated_lambda += dlambda;

        let ang_impulse = n * dlambda;
        a.apply_angular_correction(a.inv_inertia_world_mul(-ang_impulse));
        b.apply_angular_correction(b.inv_inertia_world_mul(ang_impulse));

        ConstraintResult {
            error: theta,
            lambda: dlambda,
            satisfied: theta <= SATISFIED_TOLERANCE,
        }
    }
}

/// Tagged union of all supported XPBD joint constraints.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Joint {
    DistanceSpring(DistanceSpringJoint),
    BallSocket(BallSocketJoint),
    Hinge(HingeJoint),
    Fixed(FixedJoint),
}

impl Joint {
    /// Returns the `(body_a, body_b)` indices connected by this joint.
    pub fn body_pair(&self) -> (usize, usize) {
        match self {
            Self::DistanceSpring(j) => (j.body_a, j.body_b),
            Self::BallSocket(j) => (j.body_a, j.body_b),
            Self::Hinge(j) => (j.body_a, j.body_b),
            Self::Fixed(j) => (j.body_a, j.body_b),
        }
    }

    /// Computes the current positional error magnitude for this joint.
    pub fn position_error(&self, a: &JointBody, b: &JointBody) -> f32 {
        match self {
            Self::DistanceSpring(j) => {
                let pa = a.local_to_world(j.anchor_a);
                let pb = b.local_to_world(j.anchor_b);
                ((pb - pa).length() - j.rest_length).abs()
            }
            Self::BallSocket(j) => {
                (b.local_to_world(j.anchor_b) - a.local_to_world(j.anchor_a)).length()
            }
            Self::Hinge(j) => {
                (b.local_to_world(j.anchor_b) - a.local_to_world(j.anchor_a)).length()
            }
            Self::Fixed(j) => {
                (b.local_to_world(j.anchor_b) - a.local_to_world(j.anchor_a)).length()
            }
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct JointLambdas {
    pos: f32,
    aux_a: f32,
    aux_b: f32,
}

/// Gauss-Seidel XPBD solver managing a collection of joints and their Lagrange multipliers.
#[derive(Debug, Clone, Default)]
pub struct JointSolver {
    joints: Vec<Joint>,
    lambdas: Vec<JointLambdas>,
}

impl JointSolver {
    /// Creates an empty joint solver.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a joint and returns its index in the solver.
    pub fn add_joint(&mut self, joint: Joint) -> usize {
        let id = self.joints.len();
        self.joints.push(joint);
        self.lambdas.push(JointLambdas::default());
        id
    }

    /// Returns the number of registered joints.
    pub fn joint_count(&self) -> usize {
        self.joints.len()
    }

    /// Returns a slice of all registered joints.
    pub fn joints(&self) -> &[Joint] {
        &self.joints
    }

    /// Clears all joints and accumulated Lagrange multipliers.
    pub fn clear(&mut self) {
        self.joints.clear();
        self.lambdas.clear();
    }

    /// Runs `iterations` Gauss-Seidel XPBD passes over all joints for timestep `dt`.
    ///
    /// Invalid body indices and self-joints (`body_a == body_b`) are safely skipped.
    pub fn solve(&mut self, bodies: &mut [JointBody], dt: f32, iterations: usize) {
        if !dt.is_finite() || dt <= 0.0 || iterations == 0 {
            return;
        }
        for l in &mut self.lambdas {
            *l = JointLambdas::default();
        }
        for _ in 0..iterations {
            for (joint, lam) in self.joints.iter().zip(self.lambdas.iter_mut()) {
                let (idx_a, idx_b) = joint.body_pair();
                let Some((a, b)) = borrow_two_mut(bodies, idx_a, idx_b) else {
                    continue;
                };
                match joint {
                    Joint::DistanceSpring(j) => {
                        let _ = j.solve(a, b, dt, &mut lam.pos);
                    }
                    Joint::BallSocket(j) => {
                        let _ = j.solve(a, b, dt, &mut lam.pos);
                    }
                    Joint::Hinge(j) => {
                        let _ = j.solve(a, b, dt, &mut lam.pos, &mut lam.aux_a, &mut lam.aux_b);
                    }
                    Joint::Fixed(j) => {
                        let _ = j.solve(a, b, dt, &mut lam.pos, &mut lam.aux_a);
                    }
                }
            }
        }
    }

    /// Returns the largest positional error across all valid joints.
    pub fn max_position_error(&self, bodies: &[JointBody]) -> f32 {
        let mut max_err = 0.0_f32;
        for joint in &self.joints {
            let (idx_a, idx_b) = joint.body_pair();
            if idx_a == idx_b || idx_a >= bodies.len() || idx_b >= bodies.len() {
                continue;
            }
            let err = joint.position_error(&bodies[idx_a], &bodies[idx_b]);
            if err > max_err {
                max_err = err;
            }
        }
        max_err
    }
}

#[allow(clippy::too_many_arguments)]
fn solve_distance_constraint(
    a: &mut JointBody,
    b: &mut JointBody,
    anchor_a: Vec3,
    anchor_b: Vec3,
    rest_length: f32,
    compliance: f32,
    dt: f32,
    accumulated_lambda: &mut f32,
) -> ConstraintResult {
    if !dt.is_finite() || dt <= 0.0 || !compliance.is_finite() {
        return ConstraintResult::satisfied(0.0);
    }

    let r_a = a.world_dir(anchor_a);
    let r_b = b.world_dir(anchor_b);
    let p_a = a.position + r_a;
    let p_b = b.position + r_b;
    let diff = p_b - p_a;
    let dist = diff.length();
    let c = dist - rest_length;

    if c.abs() <= EPSILON {
        return ConstraintResult::satisfied(c.abs());
    }

    let n = if dist > EPSILON {
        diff / dist
    } else {
        // Coincident anchors with non-zero rest length: separate along a deterministic axis.
        Vec3::Y
    };

    let w1 = a.generalized_inv_mass(r_a, n);
    let w2 = b.generalized_inv_mass(r_b, n);
    let alpha = compliance / (dt * dt);
    let denom = w1 + w2 + alpha;
    if denom <= EPSILON {
        return ConstraintResult::satisfied(c.abs());
    }

    let dlambda = (-c - alpha * *accumulated_lambda) / denom;
    *accumulated_lambda += dlambda;

    let impulse = n * dlambda;
    a.apply_positional_impulse(r_a, -impulse);
    b.apply_positional_impulse(r_b, impulse);

    ConstraintResult {
        error: c.abs(),
        lambda: dlambda,
        satisfied: c.abs() <= SATISFIED_TOLERANCE,
    }
}

fn sanitize_compliance(compliance: f32) -> f32 {
    if compliance.is_finite() {
        compliance.max(0.0)
    } else {
        f32::INFINITY
    }
}

fn normalize_or_fallback(v: Vec3, fallback: Vec3) -> Vec3 {
    if v.is_finite() && v.length_squared() > EPSILON {
        v.normalize()
    } else {
        fallback.normalize()
    }
}

fn orthonormal_basis(axis: Vec3) -> Vec3 {
    let ref_vec = if axis.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
    axis.cross(ref_vec).normalize()
}

fn orthogonal_unit_or_fallback(candidate: Vec3, axis: Vec3) -> Vec3 {
    let projected = candidate - axis * candidate.dot(axis);
    if projected.is_finite() && projected.length_squared() > EPSILON {
        projected.normalize()
    } else {
        orthonormal_basis(axis)
    }
}

fn borrow_two_mut<T>(slice: &mut [T], i: usize, j: usize) -> Option<(&mut T, &mut T)> {
    if i == j || i >= slice.len() || j >= slice.len() {
        return None;
    }
    if i < j {
        let (left, right) = slice.split_at_mut(j);
        Some((&mut left[i], &mut right[0]))
    } else {
        let (left, right) = slice.split_at_mut(i);
        Some((&mut right[0], &mut left[j]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    const DT: f32 = 1.0 / 60.0;

    #[test]
    fn rigid_distance_joint_converges_to_rest_length() {
        let mut a = JointBody::new(Vec3::ZERO, Quat::IDENTITY, 1.0, Vec3::ZERO);
        let mut b = JointBody::new(Vec3::new(5.0, 0.0, 0.0), Quat::IDENTITY, 1.0, Vec3::ZERO);
        let joint = DistanceSpringJoint::new(0, 1, Vec3::ZERO, Vec3::ZERO, 2.0, 0.0);

        let mut lambda = 0.0;
        let res = joint.solve(&mut a, &mut b, DT, &mut lambda);
        assert!((res.error - 3.0).abs() < 1e-4);
        assert!((b.position.distance(a.position) - 2.0).abs() < 1e-4);
        assert!((a.position.x - 1.5).abs() < 1e-4);
        assert!((b.position.x - 3.5).abs() < 1e-4);
    }

    #[test]
    fn soft_spring_moves_less_than_rigid_distance_joint() {
        let mut a_rigid = JointBody::new(Vec3::ZERO, Quat::IDENTITY, 0.0, Vec3::ZERO);
        let mut b_rigid = JointBody::new(Vec3::new(4.0, 0.0, 0.0), Quat::IDENTITY, 1.0, Vec3::ZERO);
        let mut a_soft = a_rigid;
        let mut b_soft = b_rigid;

        let rigid = DistanceSpringJoint::new(0, 1, Vec3::ZERO, Vec3::ZERO, 1.0, 0.0);
        let soft = DistanceSpringJoint::with_stiffness(0, 1, Vec3::ZERO, Vec3::ZERO, 1.0, 100.0);

        let (mut l1, mut l2) = (0.0, 0.0);
        rigid.solve(&mut a_rigid, &mut b_rigid, DT, &mut l1);
        soft.solve(&mut a_soft, &mut b_soft, DT, &mut l2);

        assert!((b_rigid.position.x - 1.0).abs() < 1e-4);
        assert!(b_soft.position.x > 1.0 && b_soft.position.x < 4.0);
        assert_eq!(a_soft.position, Vec3::ZERO);
    }

    #[test]
    fn distance_joint_handles_coincident_anchors_with_nonzero_rest_length() {
        let mut a = JointBody::new(Vec3::ZERO, Quat::IDENTITY, 1.0, Vec3::ZERO);
        let mut b = JointBody::new(Vec3::ZERO, Quat::IDENTITY, 1.0, Vec3::ZERO);
        let joint = DistanceSpringJoint::new(0, 1, Vec3::ZERO, Vec3::ZERO, 2.0, 0.0);

        let mut lambda = 0.0;
        joint.solve(&mut a, &mut b, DT, &mut lambda);
        assert!(a.position.is_finite() && b.position.is_finite());
        assert!((b.position.distance(a.position) - 2.0).abs() < 1e-4);
    }

    #[test]
    fn distance_joint_zero_stiffness_applies_no_correction() {
        let mut a = JointBody::dynamic(Vec3::ZERO, 1.0);
        let mut b = JointBody::dynamic(Vec3::new(3.0, 0.0, 0.0), 1.0);
        let joint = DistanceSpringJoint::with_stiffness(0, 1, Vec3::ZERO, Vec3::ZERO, 1.0, 0.0);

        let mut lambda = 0.0;
        let res = joint.solve(&mut a, &mut b, DT, &mut lambda);
        assert!(res.satisfied);
        assert!((b.position.x - 3.0).abs() < 1e-6);
    }

    #[test]
    fn ball_socket_merges_world_anchors_including_static_body() {
        let mut a = JointBody::static_at(Vec3::ZERO, Quat::IDENTITY);
        let mut b = JointBody::dynamic(Vec3::new(2.0, 1.0, 0.0), 1.0);
        let joint = BallSocketJoint::new(
            0,
            1,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(-1.0, 0.0, 0.0),
            0.0,
        );

        let mut lambda = 0.0;
        for _ in 0..20 {
            joint.solve(&mut a, &mut b, DT, &mut lambda);
        }
        let pa = a.local_to_world(joint.anchor_a);
        let pb = b.local_to_world(joint.anchor_b);
        assert_eq!(a.position, Vec3::ZERO);
        assert!(pa.distance(pb) < 1e-3);
    }

    #[test]
    fn hinge_aligns_axes_and_handles_antiparallel_singularity() {
        let mut a = JointBody::static_at(Vec3::ZERO, Quat::IDENTITY);
        let mut b = JointBody::new(
            Vec3::ZERO,
            Quat::from_rotation_arc(Vec3::Y, -Vec3::Y),
            1.0,
            Vec3::ONE,
        );
        let joint = HingeJoint::new(0, 1, Vec3::ZERO, Vec3::ZERO, Vec3::Y, Vec3::Y);

        let (mut lp, mut la, mut ll) = (0.0, 0.0, 0.0);
        for _ in 0..16 {
            joint.solve(&mut a, &mut b, DT, &mut lp, &mut la, &mut ll);
        }
        let dot = a.world_dir(joint.axis_a).dot(b.world_dir(joint.axis_b));
        assert!(dot > 0.999, "expected aligned axes, got dot={dot}");
    }

    #[test]
    fn hinge_angle_limits_clamp_both_upper_and_lower_bounds() {
        let joint = HingeJoint::new(0, 1, Vec3::ZERO, Vec3::ZERO, Vec3::Z, Vec3::Z)
            .with_reference_axes(Vec3::X, Vec3::X)
            .with_limits(-0.5, 0.5);

        // Exceed upper limit.
        let mut a = JointBody::static_at(Vec3::ZERO, Quat::IDENTITY);
        let mut b = JointBody::new(
            Vec3::ZERO,
            Quat::from_axis_angle(Vec3::Z, 1.2),
            1.0,
            Vec3::ONE,
        );
        let (mut lp, mut la, mut ll) = (0.0, 0.0, 0.0);
        for _ in 0..10 {
            joint.solve(&mut a, &mut b, DT, &mut lp, &mut la, &mut ll);
        }
        let angle_hi = joint.current_angle(&a, &b);
        assert!(angle_hi <= 0.5 + 1e-3, "expected <= 0.5, got {angle_hi}");

        // Exceed lower limit.
        let mut b_lo = JointBody::new(
            Vec3::ZERO,
            Quat::from_axis_angle(Vec3::Z, -1.2),
            1.0,
            Vec3::ONE,
        );
        let (mut lp2, mut la2, mut ll2) = (0.0, 0.0, 0.0);
        for _ in 0..10 {
            joint.solve(&mut a, &mut b_lo, DT, &mut lp2, &mut la2, &mut ll2);
        }
        let angle_lo = joint.current_angle(&a, &b_lo);
        assert!(angle_lo >= -0.5 - 1e-3, "expected >= -0.5, got {angle_lo}");
    }

    #[test]
    fn hinge_with_reversed_limits_swaps_bounds_and_allows_free_range() {
        let joint = HingeJoint::new(0, 1, Vec3::ZERO, Vec3::ZERO, Vec3::Z, Vec3::Z)
            .with_reference_axes(Vec3::X, Vec3::X)
            .with_limits(0.8, -0.4);
        assert_eq!(joint.limits, Some((-0.4, 0.8)));

        let mut a = JointBody::static_at(Vec3::ZERO, Quat::IDENTITY);
        let mut b = JointBody::new(
            Vec3::ZERO,
            Quat::from_axis_angle(Vec3::Z, 0.3),
            1.0,
            Vec3::ONE,
        );
        let (mut lp, mut la, mut ll) = (0.0, 0.0, 0.0);
        let res = joint.solve(&mut a, &mut b, DT, &mut lp, &mut la, &mut ll);
        assert!(res.satisfied);
        assert!((joint.current_angle(&a, &b) - 0.3).abs() < 1e-4);
    }

    #[test]
    fn fixed_joint_restores_both_position_and_orientation() {
        let a = JointBody::static_at(Vec3::ZERO, Quat::IDENTITY);
        let initial_b = JointBody::new(
            Vec3::new(2.0, 0.0, 0.0),
            Quat::from_axis_angle(Vec3::Y, FRAC_PI_2),
            1.0,
            Vec3::ONE,
        );
        let joint = FixedJoint::from_current_pose(0, 1, &a, &initial_b, Vec3::new(1.0, 0.0, 0.0));

        // Perturb body B away from the welded pose.
        let mut bodies = [
            a,
            JointBody::new(
                Vec3::new(3.5, 1.0, -0.5),
                Quat::from_axis_angle(Vec3::X, 0.9),
                1.0,
                Vec3::ONE,
            ),
        ];

        let mut solver = JointSolver::new();
        solver.add_joint(Joint::Fixed(joint));
        solver.solve(&mut bodies, DT, 24);

        let pos_err = bodies[1].position.distance(initial_b.position);
        let rot_err = bodies[1].rotation.angle_between(initial_b.rotation);
        assert!(pos_err < 1e-3, "pos_err={pos_err}");
        assert!(rot_err < 1e-3, "rot_err={rot_err}");
    }

    #[test]
    fn solver_chain_and_invalid_indices_behave_safely() {
        let mut bodies = vec![
            JointBody::static_at(Vec3::ZERO, Quat::IDENTITY),
            JointBody::new(Vec3::new(2.0, 0.0, 0.0), Quat::IDENTITY, 1.0, Vec3::ZERO),
            JointBody::new(Vec3::new(5.0, 0.0, 0.0), Quat::IDENTITY, 1.0, Vec3::ZERO),
        ];
        let mut solver = JointSolver::new();
        solver.add_joint(Joint::DistanceSpring(DistanceSpringJoint::new(
            0,
            1,
            Vec3::ZERO,
            Vec3::ZERO,
            1.0,
            0.0,
        )));
        solver.add_joint(Joint::DistanceSpring(DistanceSpringJoint::new(
            1,
            2,
            Vec3::ZERO,
            Vec3::ZERO,
            1.0,
            0.0,
        )));
        // Self-joint and out-of-bounds joint should be ignored without panicking.
        solver.add_joint(Joint::BallSocket(BallSocketJoint::new(
            1,
            1,
            Vec3::ZERO,
            Vec3::ZERO,
            0.0,
        )));
        solver.add_joint(Joint::BallSocket(BallSocketJoint::new(
            0,
            99,
            Vec3::ZERO,
            Vec3::ZERO,
            0.0,
        )));

        solver.solve(&mut bodies, DT, 32);
        assert!(solver.max_position_error(&bodies) < 1e-3);
        assert!((bodies[1].position.distance(bodies[0].position) - 1.0).abs() < 1e-3);
        assert!((bodies[2].position.distance(bodies[1].position) - 1.0).abs() < 1e-3);

        // Non-positive dt is a no-op.
        let before = bodies[2].position;
        solver.solve(&mut bodies, 0.0, 10);
        assert_eq!(bodies[2].position, before);
    }

    #[test]
    fn joint_serialization_round_trip() {
        let joint = Joint::Hinge(
            HingeJoint::new(0, 1, Vec3::X, -Vec3::X, Vec3::Y, Vec3::Y).with_limits(-1.0, 1.0),
        );
        let json = serde_json::to_string(&joint).unwrap();
        let decoded: Joint = serde_json::from_str(&json).unwrap();
        assert_eq!(joint, decoded);
    }
}
