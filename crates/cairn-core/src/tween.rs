//! Easing functions and fixed-duration `Tween` helpers for `f32` and `Vec3` values.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Standard easing curves sampled on normalized time `t` in `[0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum EaseKind {
    #[default]
    Linear,
    InQuad,
    OutQuad,
    InOutQuad,
    OutCubic,
    OutBounce,
    OutBack,
}

/// Evaluates an easing curve at normalized time `t`, clamping `t` to `[0.0, 1.0]`.
///
/// Note that [`EaseKind::OutBack`] intentionally overshoots above `1.0` before settling at `1.0`.
pub fn sample_ease(kind: EaseKind, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    match kind {
        EaseKind::Linear => t,
        EaseKind::InQuad => t * t,
        EaseKind::OutQuad => {
            let inv = 1.0 - t;
            1.0 - inv * inv
        }
        EaseKind::InOutQuad => {
            if t < 0.5 {
                2.0 * t * t
            } else {
                let f = -2.0 * t + 2.0;
                1.0 - (f * f) * 0.5
            }
        }
        EaseKind::OutCubic => {
            let inv = 1.0 - t;
            1.0 - inv * inv * inv
        }
        EaseKind::OutBounce => {
            const N1: f32 = 7.5625;
            const D1: f32 = 2.75;
            if t < 1.0 / D1 {
                N1 * t * t
            } else if t < 2.0 / D1 {
                let u = t - 1.5 / D1;
                N1 * u * u + 0.75
            } else if t < 2.5 / D1 {
                let u = t - 2.25 / D1;
                N1 * u * u + 0.9375
            } else {
                let u = t - 2.625 / D1;
                N1 * u * u + 0.984375
            }
        }
        EaseKind::OutBack => {
            const C1: f32 = 1.70158;
            const C3: f32 = C1 + 1.0;
            let u = t - 1.0;
            1.0 + C3 * u * u * u + C1 * u * u
        }
    }
}

/// Scalar tween interpolating from `from` to `to` over `duration` seconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TweenF32 {
    pub from: f32,
    pub to: f32,
    pub duration: f32,
    pub elapsed: f32,
    pub ease: EaseKind,
}

impl TweenF32 {
    pub fn new(from: f32, to: f32, duration: f32, ease: EaseKind) -> Self {
        Self {
            from,
            to,
            duration: duration.max(0.0),
            elapsed: 0.0,
            ease,
        }
    }

    pub fn progress(&self) -> f32 {
        if self.duration <= 0.0 {
            1.0
        } else {
            (self.elapsed / self.duration).clamp(0.0, 1.0)
        }
    }

    pub fn sample(&self) -> f32 {
        let factor = sample_ease(self.ease, self.progress());
        self.from + (self.to - self.from) * factor
    }

    /// Advances the tween by `dt` seconds (ignoring negative deltas) and returns the new value.
    pub fn step(&mut self, dt: f32) -> f32 {
        self.elapsed = (self.elapsed + dt.max(0.0)).min(self.duration);
        self.sample()
    }

    pub fn is_finished(&self) -> bool {
        self.elapsed >= self.duration
    }

    pub fn reset(&mut self) {
        self.elapsed = 0.0;
    }
}

/// Vector tween interpolating from `from` to `to` over `duration` seconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TweenVec3 {
    pub from: Vec3,
    pub to: Vec3,
    pub duration: f32,
    pub elapsed: f32,
    pub ease: EaseKind,
}

impl TweenVec3 {
    pub fn new(from: Vec3, to: Vec3, duration: f32, ease: EaseKind) -> Self {
        Self {
            from,
            to,
            duration: duration.max(0.0),
            elapsed: 0.0,
            ease,
        }
    }

    pub fn progress(&self) -> f32 {
        if self.duration <= 0.0 {
            1.0
        } else {
            (self.elapsed / self.duration).clamp(0.0, 1.0)
        }
    }

    pub fn sample(&self) -> Vec3 {
        let factor = sample_ease(self.ease, self.progress());
        self.from.lerp(self.to, factor)
    }

    /// Advances the tween by `dt` seconds (ignoring negative deltas) and returns the new value.
    pub fn step(&mut self, dt: f32) -> Vec3 {
        self.elapsed = (self.elapsed + dt.max(0.0)).min(self.duration);
        self.sample()
    }

    pub fn is_finished(&self) -> bool {
        self.elapsed >= self.duration
    }

    pub fn reset(&mut self) {
        self.elapsed = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_EASES: [EaseKind; 7] = [
        EaseKind::Linear,
        EaseKind::InQuad,
        EaseKind::OutQuad,
        EaseKind::InOutQuad,
        EaseKind::OutCubic,
        EaseKind::OutBounce,
        EaseKind::OutBack,
    ];

    fn approx_eq(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn sample_ease_endpoints_and_clamping() {
        for kind in ALL_EASES {
            assert!(approx_eq(sample_ease(kind, -0.5), 0.0), "{kind:?} t=-0.5");
            assert!(approx_eq(sample_ease(kind, 0.0), 0.0), "{kind:?} t=0.0");
            assert!(approx_eq(sample_ease(kind, 1.0), 1.0), "{kind:?} t=1.0");
            assert!(approx_eq(sample_ease(kind, 1.5), 1.0), "{kind:?} t=1.5");
        }
    }

    #[test]
    fn sample_ease_midpoint_shapes() {
        assert!(approx_eq(sample_ease(EaseKind::Linear, 0.5), 0.5));
        assert!(approx_eq(sample_ease(EaseKind::InQuad, 0.5), 0.25));
        assert!(approx_eq(sample_ease(EaseKind::OutQuad, 0.5), 0.75));
        assert!(approx_eq(sample_ease(EaseKind::InOutQuad, 0.5), 0.5));
        assert!(approx_eq(sample_ease(EaseKind::OutCubic, 0.5), 0.875));
        assert!(sample_ease(EaseKind::InOutQuad, 0.25) < 0.25);
        assert!(sample_ease(EaseKind::InOutQuad, 0.75) > 0.75);
    }

    #[test]
    fn sample_ease_bounce_and_back_characteristics() {
        for i in 0..=100 {
            let t = i as f32 / 100.0;
            let b = sample_ease(EaseKind::OutBounce, t);
            assert!(
                (0.0..=1.0001).contains(&b),
                "bounce out of range at {t}: {b}"
            );
        }
        assert!(sample_ease(EaseKind::OutBack, 0.75) > 1.0);
    }

    #[test]
    fn tween_f32_step_finish_and_reset() {
        let mut tween = TweenF32::new(10.0, 20.0, 2.0, EaseKind::Linear);
        assert!(!tween.is_finished());
        assert!(approx_eq(tween.sample(), 10.0));

        assert!(approx_eq(tween.step(-1.0), 10.0));
        assert!(approx_eq(tween.step(0.5), 12.5));
        assert!(approx_eq(tween.progress(), 0.25));
        assert!(!tween.is_finished());

        assert!(approx_eq(tween.step(5.0), 20.0));
        assert!(tween.is_finished());
        assert!(approx_eq(tween.progress(), 1.0));

        tween.reset();
        assert!(!tween.is_finished());
        assert!(approx_eq(tween.sample(), 10.0));
    }

    #[test]
    fn tween_f32_zero_duration_finishes_immediately() {
        let mut tween = TweenF32::new(1.0, 9.0, -3.0, EaseKind::OutCubic);
        assert!(tween.is_finished());
        assert!(approx_eq(tween.progress(), 1.0));
        assert!(approx_eq(tween.step(0.0), 9.0));
    }

    #[test]
    fn tween_vec3_step_and_finish() {
        let mut tween = TweenVec3::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(10.0, 20.0, 30.0),
            1.0,
            EaseKind::OutQuad,
        );
        assert!(!tween.is_finished());

        let mid = tween.step(0.5);
        assert!((mid - Vec3::new(7.5, 15.0, 22.5)).length() < 1e-4);
        assert!(!tween.is_finished());

        let end = tween.step(0.5);
        assert!((end - Vec3::new(10.0, 20.0, 30.0)).length() < 1e-4);
        assert!(tween.is_finished());
    }
}
