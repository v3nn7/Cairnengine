//! Optional active constraint overlay. The existing rimgui draw list and the
//! separate WGSL pass consume the same bounded, allocation-free segment stream.

use super::{DVec3, Drag, Geometry, Mode, Vec3};
use std::f64::consts::TAU;

#[expect(
    dead_code,
    reason = "Alternate GPU viewport pass is intentionally staged"
)]
pub const GUIDE_WGSL: &str = include_str!("guide.wgsl");

#[derive(Debug, Clone, Copy)]
pub struct GuideLine {
    pub start: Vec3,
    pub end: Vec3,
    pub width_px: f32,
    pub opacity: f32,
}

impl GuideLine {
    /// Two Float32x4 attributes with per-instance stride 32, offsets 0 and 16.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Alternate GPU viewport pass is intentionally staged"
        )
    )]
    pub fn instance(self) -> [f32; 8] {
        [
            self.start.x,
            self.start.y,
            self.start.z,
            self.width_px,
            self.end.x,
            self.end.y,
            self.end.z,
            self.opacity,
        ]
    }
}

// Sample actual snap positions, decimating dense rulers to at most 48 ticks.
fn ticks(span: f64, offset: f64, step: f64, mut emit: impl FnMut(f64)) {
    if step <= 0.0 || span == 0.0 {
        return;
    }
    let spacing = step * (span.abs() / step / 47.0).ceil().max(1.0);
    let origin = offset * span.signum();
    let first = (origin / spacing).ceil() * spacing - origin;
    for i in 0..48 {
        let distance = first + f64::from(i) * spacing;
        if distance >= span.abs() {
            break;
        }
        if distance > 0.0 {
            emit(distance * span.signum());
        }
    }
}

impl Drag {
    /// Display displacement, angular sweep and snap ticks. At most 146 lines.
    pub fn guide(&self, mut emit: impl FnMut(GuideLine)) {
        let Some(geometry) = self.frame.geometry(self.axis) else {
            return;
        };
        let p = self.frame.pivot;
        let mut line = |a: DVec3, b: DVec3, width_px, opacity| {
            let (start, end) = (a.as_vec3(), b.as_vec3());
            if start.is_finite() && end.is_finite() && start != end {
                emit(GuideLine {
                    start,
                    end,
                    width_px,
                    opacity,
                });
            }
        };
        match geometry {
            Geometry::Axis { direction, length } => {
                let unit = direction.as_dvec3();
                let length = f64::from(length);
                let scale = self.frame.mode == Mode::ScaleLocal;
                let start = if scale { p + unit * length } else { p };
                let units = if scale { length } else { 1.0 };
                let offset = if self.frame.mode == Mode::MoveWorld {
                    p[self.axis]
                } else {
                    0.0
                };
                let point = |d| start + unit * (d * units);
                let side = self.plane.cross(unit).normalize_or_zero() * (length * 0.045);
                line(start, point(self.amount), 2.0, 0.9);
                line(start - side, start + side, 1.5, 0.65);
                ticks(self.amount, offset, self.step, |d| {
                    line(point(d) - side * 0.55, point(d) + side * 0.55, 1.0, 0.65);
                });
                let end = point(self.amount);
                line(end - side, end + side, 2.0, 1.0);
            }
            Geometry::Ring { u, v } => {
                let (u, v) = (u.as_dvec3(), v.as_dvec3());
                let radial = |d: f64| {
                    let (s, c) = (self.start_angle + d).sin_cos();
                    u * c + v * s
                };
                let sweep = self.amount.clamp(-TAU, TAU);
                let count = (sweep.abs() / TAU * 96.0).ceil() as u32;
                let mut prev = p + radial(0.0);
                line(p, prev, 1.5, 0.65);
                for i in 1..=count {
                    let next = p + radial(sweep * f64::from(i) / f64::from(count));
                    line(prev, next, 3.0, 0.95);
                    prev = next;
                }
                ticks(sweep, 0.0, self.step, |d| {
                    let r = radial(d);
                    line(p + r * 0.94, p + r * 1.06, 1.0, 0.8);
                });
                line(p, p + radial(self.amount), 2.0, 1.0);
            }
        }
    }
}
