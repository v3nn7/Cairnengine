//! Analytical two-bone inverse kinematics (`solve_two_bone_ik`) for procedural rigs.

use glam::Vec3;

/// Result of a two-bone IK solve: world-space joint (`mid`) and clamped end effector (`end`).
#[derive(Debug, Clone, Copy)]
pub struct TwoBoneIkResult {
    pub mid: Vec3,
    pub end: Vec3,
}

/// Solves a two-bone chain `(len_a, len_b)` anchored at `root` reaching toward `target`
/// with a `pole` hint controlling the bend plane.
pub fn solve_two_bone_ik(
    root: Vec3,
    target: Vec3,
    pole: Vec3,
    len_a: f32,
    len_b: f32,
) -> TwoBoneIkResult {
    let la = len_a.max(0.001);
    let lb = len_b.max(0.001);
    let to_target = target - root;
    let raw_dist = to_target.length();
    let dir = if raw_dist > 1e-5 {
        to_target / raw_dist
    } else {
        Vec3::Y
    };

    let min_reach = (la - lb).abs() + 0.001;
    let max_reach = la + lb - 0.001;
    let dist = raw_dist.clamp(min_reach, max_reach);

    // Law of cosines for shoulder/hip angle
    let cos_angle = ((la * la + dist * dist - lb * lb) / (2.0 * la * dist)).clamp(-1.0, 1.0);
    let sin_angle = (1.0 - cos_angle * cos_angle).max(0.0).sqrt();

    let to_pole = pole - root;
    let mut ortho_pole = to_pole - dir * to_pole.dot(dir);
    if ortho_pole.length_squared() < 1e-6 {
        let fallback = if dir.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
        ortho_pole = fallback - dir * fallback.dot(dir);
    }
    let bend_dir = ortho_pole.normalize();

    let mid = root + dir * (la * cos_angle) + bend_dir * (la * sin_angle);
    let end = root + dir * dist;
    TwoBoneIkResult { mid, end }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_bone_ik_preserves_bone_lengths_and_reaches_target() {
        let root = Vec3::ZERO;
        let target = Vec3::new(0.0, 1.5, 0.2);
        let pole = Vec3::new(0.0, 0.5, 2.0);
        let res = solve_two_bone_ik(root, target, pole, 1.0, 1.0);

        assert!((res.mid.distance(root) - 1.0).abs() < 1e-3);
        assert!((res.end.distance(res.mid) - 1.0).abs() < 1e-3);
        assert!((res.end - target).length() < 1e-3);
    }
}
