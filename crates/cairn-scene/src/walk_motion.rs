//! Noncombat horizontal locomotion transition for opt-in walking cameras.
//! This is an analytical finite-time velocity response, not a collision solver.
//! Integrating through a transition boundary gives stable travel at different FPS.

const WALK_ACCELERATION: f32 = 30.0;
const WALK_BRAKING: f32 = 40.0;

use super::WalkDriver;

#[derive(Debug, Clone)]
pub(super) struct WalkMotion {
    velocity: [f32; 2],
    driver: WalkDriver,
}

impl Default for WalkMotion {
    fn default() -> Self {
        Self {
            velocity: [0.0; 2],
            driver: compatibility_step,
        }
    }
}

impl WalkMotion {
    pub(super) fn set_driver(&mut self, driver: WalkDriver) {
        self.reset();
        self.driver = driver;
    }

    pub(super) fn reset(&mut self) {
        self.velocity = [0.0; 2];
    }

    /// Advance toward a bounded horizontal target, returning the integrated
    /// displacement for this step (including any travel after reaching target).
    pub(super) fn advance(&mut self, target: [f32; 2], dt: f32) -> [f32; 2] {
        if dt <= 0.0 || !dt.is_finite() {
            return [0.0; 2];
        }
        let target = if target.iter().all(|n| n.is_finite()) {
            target
        } else {
            [0.0; 2]
        };
        let (next, distance) = (self.driver)(self.velocity, target, dt);
        // Keep the collision integration bounded even if a future policy has
        // a bug. 12 m/s is a defensive ceiling, not the current walk speed;
        // the authored target (5 m/s) remains the normal speed.
        if !next.iter().chain(distance.iter()).all(|n| n.is_finite())
            || next[0].hypot(next[1]) > 12.0001
            || distance[0].hypot(distance[1]) > 12.0001 * dt
        {
            self.reset();
            return [0.0; 2];
        }
        self.velocity = next;
        distance
    }

    /// For an axis corrected by collision, discard momentum toward the solid.
    /// Motion along the wall is unchanged.
    pub(super) fn cancel_blocked_axes(&mut self, correction: [f32; 2]) {
        for (v, c) in self.velocity.iter_mut().zip(correction) {
            if c.is_finite() && c.abs() > 0.0001 && c * *v < 0.0 {
                *v = 0.0;
            }
        }
    }
}

// Frozen compatibility behavior for legacy API callers and old test fixtures.
// Active Player/Editor gameplay policy is in the renderer-independent leaf crate.
fn compatibility_step(start: [f32; 2], target: [f32; 2], dt: f32) -> ([f32; 2], [f32; 2]) {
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

    fn travel(hz: usize, target: [f32; 2]) -> [f32; 2] {
        let mut motion = WalkMotion::default();
        let mut distance = [0.0; 2];
        let dt = 1.0 / hz as f32;
        for desired in [target, [0.0; 2]] {
            for _ in 0..hz {
                let step = motion.advance(desired, dt);
                distance[0] += step[0];
                distance[1] += step[1];
            }
        }
        assert_eq!(motion.velocity, [0.0; 2]);
        distance
    }

    #[test]
    fn startup_and_braking_have_finite_exact_travel() {
        let mut motion = WalkMotion::default();
        let step = motion.advance([5.0, 0.0], 0.05);
        assert!((step[0] - 0.0375).abs() < 1e-6);
        assert!((motion.velocity[0] - 1.5).abs() < 1e-6);
        motion.advance([5.0, 0.0], 1.0);
        assert_eq!(motion.velocity, [5.0, 0.0]);
        let stop = motion.advance([0.0; 2], 0.25);
        assert!((stop[0] - 0.3125).abs() < 1e-6);
        assert_eq!(motion.velocity, [0.0; 2]);
        assert_eq!(motion.advance([0.0; 2], 1.0), [0.0; 2]);
    }

    #[test]
    fn distance_matches_for_different_frame_partitions() {
        let target = [3.0, 4.0];
        let expected = 1.0 - 0.5 * 5.0 / WALK_ACCELERATION + 0.5 * 5.0 / WALK_BRAKING;
        for hz in [30, 60, 120, 144, 240] {
            let distance = travel(hz, target);
            assert!((distance[0] - target[0] * expected).abs() < 1e-4);
            assert!((distance[1] - target[1] * expected).abs() < 1e-4);
        }
    }

    #[test]
    fn reversing_never_overshoots_target() {
        let mut motion = WalkMotion::default();
        motion.advance([5.0, 0.0], 1.0);
        motion.advance([-5.0, 0.0], 0.1);
        assert!((motion.velocity[0] - 2.0).abs() < 1e-5);
        motion.advance([-5.0, 0.0], 1.0);
        assert_eq!(motion.velocity, [-5.0, 0.0]);
    }

    #[test]
    fn collision_cancels_only_momentum_into_surface() {
        let mut motion = WalkMotion::default();
        motion.advance([3.0, 4.0], 1.0);
        motion.cancel_blocked_axes([-0.01, 0.01]);
        assert_eq!(motion.velocity, [0.0, 4.0]);
        motion.cancel_blocked_axes([0.0, -0.02]);
        assert_eq!(motion.velocity, [0.0; 2]);
    }

    #[test]
    fn injected_policy_is_used_and_bad_output_is_ignored() {
        let mut motion = WalkMotion::default();
        fn half_step(_: [f32; 2], target: [f32; 2], dt: f32) -> ([f32; 2], [f32; 2]) {
            (
                [target[0] * 0.5, target[1] * 0.5],
                [target[0] * dt * 0.5, target[1] * dt * 0.5],
            )
        }
        motion.set_driver(half_step);
        assert_eq!(motion.advance([4.0, 0.0], 0.25), [0.5, 0.0]);
        fn bad(_: [f32; 2], _: [f32; 2], _: f32) -> ([f32; 2], [f32; 2]) {
            ([f32::NAN, 1.0], [100.0, 0.0])
        }
        motion.set_driver(bad);
        assert_eq!(motion.advance([4.0, 0.0], 0.25), [0.0; 2]);
        assert_eq!(motion.velocity, [0.0; 2]);
    }

    #[test]
    fn invalid_dt_does_not_move_and_reset_clears_momentum() {
        let mut motion = WalkMotion::default();
        motion.advance([5.0, 0.0], 0.1);
        let current = motion.velocity;
        assert_eq!(motion.advance([5.0, 0.0], f32::NAN), [0.0; 2]);
        assert_eq!(motion.advance([5.0, 0.0], -1.0), [0.0; 2]);
        assert_eq!(motion.velocity, current);
        motion.reset();
        assert_eq!(motion.velocity, [0.0; 2]);
    }
}
