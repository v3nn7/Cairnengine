use super::{IkError, LimbLimits, LimbSolution, LimbTarget, unit_rotation};
use cairn_base::solve_two_bone_ik;
use glam::{Mat3, Mat4, Quat, Vec3, Vec4};
use std::f32::consts::PI;

/// Accept rigid frames with a positive uniform scale. In particular a sheared
/// basis cannot be turned into an unambiguous joint rotation by normalizing q.
fn basis(m: Mat4) -> Result<Mat3, IkError> {
    let basis = Mat3::from_mat4(m);
    let scale = basis.x_axis.length();
    if !m.is_finite() || !m.row(3).abs_diff_eq(Vec4::W, 1e-6) || !scale.is_finite() || scale <= 1e-6
    {
        return Err(IkError::InvalidPose);
    }
    let r = basis * scale.recip();
    if !r.is_finite()
        || !(r.transpose() * r).abs_diff_eq(Mat3::IDENTITY, 2e-4)
        || r.determinant() <= 0.
    {
        return Err(IkError::InvalidPose);
    }
    Ok(r)
}

fn angle(a: Vec3, b: Vec3) -> f32 {
    a.cross(b).length().atan2(a.dot(b))
}

// atan2 also resolves tiny corrections and almost-opposite vectors.
pub(super) fn swing(from: Vec3, to: Vec3, limit: f32) -> Quat {
    let axis = from.cross(to);
    let turn = axis.length().atan2(from.dot(to)).min(limit);
    if turn == 0. {
        return Quat::IDENTITY;
    }
    let axis = axis
        .try_normalize()
        .unwrap_or_else(|| from.any_orthonormal_vector());
    Quat::from_axis_angle(axis, turn)
}

fn bend_side(axis: Vec3, upper: Vec3, pole: Option<Vec3>, weight: f32) -> Vec3 {
    let project = |v: Vec3| {
        let projected = axis.cross(v.try_normalize()?).cross(axis);
        (projected.length_squared() > 1e-10).then(|| projected.normalize())
    };
    let sampled = project(upper);
    let Some(hint) = pole.and_then(project) else {
        return sampled.unwrap_or_else(|| axis.any_orthonormal_vector());
    };
    // Blend about the aim axis so opposite hints cannot cancel to a zero vector.
    if let Some(start) = sampled.filter(|_| weight < 1.) {
        let turn = axis.dot(start.cross(hint)).atan2(start.dot(hint));
        Quat::from_axis_angle(axis, turn * weight) * start
    } else {
        hint
    }
}

// At the flexion stops the shape is fixed. Orient its resultant along the aim
// axis, with an explicit side for a completely folded equal-length pair.
fn fixed_bend(axis: Vec3, side: Vec3, a: f32, b: f32, flex: f32) -> (Vec3, Vec3) {
    if flex == 0. {
        return (axis, axis);
    }
    if flex == PI {
        let first = if a == b {
            side
        } else if a > b {
            axis
        } else {
            -axis
        };
        return (first, -first);
    }
    let tilt = (b * flex.sin()).atan2(a + b * flex.cos());
    let direction = |r: f32| axis * r.cos() + side * r.sin();
    (direction(tilt), direction(tilt - flex))
}

fn constrained_directions(
    axis: Vec3,
    side: Vec3,
    distance: f32,
    a: f32,
    b: f32,
    limits: LimbLimits,
) -> (Vec3, Vec3) {
    if distance >= a + b {
        return fixed_bend(axis, side, a, b, limits.min_flexion);
    }
    if distance <= (a - b).abs() {
        return fixed_bend(axis, side, a, b, limits.max_flexion);
    }

    // The base solver uses absolute safety margins of 0.001. Solve in a
    // normalized frame to keep those margins independent of model units.
    let k = 1024. / (a + b);
    // Preserve the aim axis even below the base solver's zero-direction
    // threshold. Its minimum distance already includes this same margin.
    let aim = axis * (distance * k).max(0.001);
    let solved = solve_two_bone_ik(Vec3::ZERO, aim, side, a * k, b * k);
    let upper = solved.mid.normalize();
    let lower = (solved.end - solved.mid).normalize();
    let flex = angle(upper, lower);
    if flex < limits.min_flexion || flex > limits.max_flexion {
        fixed_bend(
            axis,
            side,
            a,
            b,
            flex.clamp(limits.min_flexion, limits.max_flexion),
        )
    } else {
        (upper, lower)
    }
}

fn correction(from: Vec3, to: Vec3, turn: Quat) -> Mat4 {
    Mat4::from_rotation_translation(turn, to - turn * from)
}

/// Solve three sampled global matrices in upper, lower, tip order. The anchor
/// stays fixed. The position weight blends the goal and bend side before limits;
/// exactly zero bypasses all bending. Orientation can still be used by itself.
pub fn solve_limb(
    pose: [Mat4; 3],
    target: LimbTarget,
    limits: LimbLimits,
) -> Result<LimbSolution, IkError> {
    let weight = target.position_weight;
    if !target.position.is_finite()
        || target.pole.is_some_and(|p| !p.is_finite())
        || !(0.0..=1.0).contains(&weight)
        || !(0.0..=1.0).contains(&target.rotation_weight)
    {
        return Err(IkError::InvalidTarget);
    }
    let desired_rotation = target.rotation.map(unit_rotation).transpose()?;
    if ![
        limits.min_flexion,
        limits.max_flexion,
        limits.max_root_swing,
        limits.max_end_rotation,
    ]
    .into_iter()
    .all(|r| (0.0..=PI).contains(&r))
        || limits.min_flexion > limits.max_flexion
    {
        return Err(IkError::InvalidLimits);
    }
    basis(pose[0])?;
    basis(pose[1])?;
    let tip_basis = basis(pose[2])?;
    let [root, mid, end] = pose.map(|m| m.w_axis.truncate());
    let upper = mid - root;
    let lower = end - mid;
    let (a, b) = (upper.length(), lower.length());
    if !(a + b).is_finite() || a.min(b) <= 1e-6_f32.max((a + b) * 1e-5) {
        return Err(IkError::InvalidPose);
    }

    // A stationary goal with no pole should not introduce a bend near full extension.
    let unchanged = target.position == end
        && target.pole.is_none()
        && (limits.min_flexion..=limits.max_flexion).contains(&angle(upper / a, lower / b));
    let (new_mid, new_end, root_turn, mid_turn) = if weight == 0. || unchanged {
        (mid, end, Quat::IDENTITY, Quat::IDENTITY)
    } else {
        let requested = (end - root).lerp(target.position - root, weight);
        let distance = requested.length();
        let pole = target.pole.map(|p| p - root);
        if !distance.is_finite() || pole.is_some_and(|p| !p.length_squared().is_finite()) {
            return Err(IkError::InvalidTarget);
        }
        let axis = requested
            .try_normalize()
            .or_else(|| (end - root).try_normalize())
            .unwrap_or_else(|| (upper / a).any_orthonormal_vector());
        let side = bend_side(axis, upper, pole, weight);
        let (u, v) = constrained_directions(axis, side, distance, a, b, limits);

        // Express the lower turn relative to the unconstrained upper turn.
        // Capping the upper turn then moves the entire bent chain rigidly.
        let full = swing(upper / a, u, PI);
        let root_turn = if limits.max_root_swing == PI {
            full
        } else {
            swing(upper / a, u, limits.max_root_swing)
        };
        let relative = swing(lower / b, full.conjugate() * v, PI);
        let mid_turn = (root_turn * relative).normalize();
        let new_mid = root + root_turn * upper;
        (new_mid, new_mid + mid_turn * lower, root_turn, mid_turn)
    };

    let root_delta = correction(root, root, root_turn);
    let mid_delta = correction(mid, new_mid, mid_turn);
    let end_delta = match desired_rotation {
        Some(goal) if target.rotation_weight > 0. && limits.max_end_rotation > 0. => {
            let tip_rotation = Quat::from_mat3(&tip_basis).normalize();
            let inherited = (mid_turn * tip_rotation).normalize();
            let blended = inherited.slerp(goal, target.rotation_weight).normalize();
            let turn = if limits.max_end_rotation == PI {
                blended
            } else {
                inherited.rotate_towards(blended, limits.max_end_rotation)
            };
            correction(end, new_end, (turn * tip_rotation.conjugate()).normalize())
        }
        _ => mid_delta,
    };

    let corrections = [root_delta, mid_delta, end_delta];
    let flexion = angle(root_turn * (upper / a), mid_turn * (lower / b));
    let position_error = new_end.distance(target.position);
    if !corrections.iter().all(|m| m.is_finite())
        || !flexion.is_finite()
        || !position_error.is_finite()
    {
        return Err(IkError::InvalidPose);
    }
    Ok(LimbSolution {
        corrections,
        mid: new_mid,
        end: new_end,
        flexion,
        position_error,
    })
}
