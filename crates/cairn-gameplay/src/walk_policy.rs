//! Active horizontal locomotion policy, independent of renderer and scene.
//! Adjust walking response here; Player and Editor use this leaf policy via
//! PlaySession's stable WalkDriver contract. No engine state or GPU is touched.

pub const WALK_ACCELERATION: f32 = 30.0;
pub const WALK_BRAKING: f32 = 40.0;

/// Step the bounded walking response.
/// Returns (next horizontal velocity, integrated horizontal displacement).
/// The scene host remains responsible for collision, gravity, and validation.
pub fn step(start: [f32; 2], target: [f32; 2], dt: f32) -> ([f32; 2], [f32; 2]) {
    if !dt.is_finite() || dt <= 0.0 {
        return (start, [0.0; 2]);
    }
    let start = if start.iter().all(|n| n.is_finite()) {
        start
    } else {
        [0.0; 2]
    };
    let target = if target.iter().all(|n| n.is_finite()) {
        target
    } else {
        [0.0; 2]
    };
    let diff = [target[0] - start[0], target[1] - start[1]];
    let length = diff[0].hypot(diff[1]);
    if length <= f32::EPSILON {
        return (target, [target[0] * dt, target[1] * dt]);
    }
    let rate = if target == [0.0; 2] {
        WALK_BRAKING
    } else {
        WALK_ACCELERATION
    };
    let until_target = length / rate;
    let transition = until_target.min(dt);
    let end = if transition >= until_target {
        target
    } else {
        let blend = transition / until_target;
        [start[0] + diff[0] * blend, start[1] + diff[1] * blend]
    };
    let hold = dt - transition;
    (
        end,
        [
            (start[0] + end[0]) * (0.5 * transition) + target[0] * hold,
            (start[1] + end[1]) * (0.5 * transition) + target[1] * hold,
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn start_and_stop_match_existing_response() {
        let (v, d) = step([0., 0.], [5., 0.], 0.05);
        assert!((v[0] - 1.5).abs() < 1e-6);
        assert!((d[0] - 0.0375).abs() < 1e-6);
        assert_eq!(step([5., 0.], [0., 0.], 1.), ([0.; 2], [0.3125, 0.]));
    }
    #[test]
    fn frame_partition_is_stable() {
        let target = [3., 4.];
        let reference = step([0.; 2], target, 1.);
        for hz in [30, 60, 120, 144, 240] {
            let dt = 1.0 / hz as f32;
            let mut v = [0.; 2];
            let mut d: [f32; 2] = [0.; 2];
            for _ in 0..hz {
                let (next, travel) = step(v, target, dt);
                v = next;
                d[0] += travel[0];
                d[1] += travel[1];
            }
            assert_eq!(v, reference.0);
            assert!((d[0] - reference.1[0]).abs() < 1e-4);
            assert!((d[1] - reference.1[1]).abs() < 1e-4);
        }
    }
}
