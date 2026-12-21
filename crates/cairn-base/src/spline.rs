//! 3D cubic Bézier and Catmull-Rom splines with position, tangent, curvature,
//! and arc-length lookup tables.

use glam::Vec3;
use serde::{Deserialize, Serialize};

const EPSILON: f32 = 1e-6;

/// Parameterization family for Catmull-Rom splines.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub enum CatmullRomKind {
    /// Uniform parameterization (`alpha = 0.0`). Can overshoot or loop on uneven spacing.
    Uniform,
    /// Centripetal parameterization (`alpha = 0.5`). Avoids cusps and self-intersections.
    #[default]
    Centripetal,
    /// Chordal parameterization (`alpha = 1.0`). Follows long spans more loosely.
    Chordal,
    /// Custom knot-spacing exponent `alpha` (typically in `[0.0, 1.0]`).
    Custom(f32),
}

impl CatmullRomKind {
    /// Returns the knot-spacing exponent `alpha`.
    #[inline]
    pub fn alpha(self) -> f32 {
        match self {
            Self::Uniform => 0.0,
            Self::Centripetal => 0.5,
            Self::Chordal => 1.0,
            Self::Custom(a) => a.max(0.0),
        }
    }
}

/// A single 3D cubic Bézier curve segment defined by four control points.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CubicBezier {
    pub p0: Vec3,
    pub p1: Vec3,
    pub p2: Vec3,
    pub p3: Vec3,
}

impl CubicBezier {
    /// Creates a new cubic Bézier segment from start (`p0`), handles (`p1`, `p2`), and end (`p3`).
    #[inline]
    pub const fn new(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3) -> Self {
        Self { p0, p1, p2, p3 }
    }

    /// Creates a straight-line cubic Bézier segment from `start` to `end`.
    #[inline]
    pub fn line(start: Vec3, end: Vec3) -> Self {
        Self {
            p0: start,
            p1: start.lerp(end, 1.0 / 3.0),
            p2: start.lerp(end, 2.0 / 3.0),
            p3: end,
        }
    }

    /// Evaluates the position `B(t)` along the curve for `t` clamped to `[0, 1]`.
    #[inline]
    pub fn position(&self, t: f32) -> Vec3 {
        let t = t.clamp(0.0, 1.0);
        let u = 1.0 - t;
        let u2 = u * u;
        let t2 = t * t;
        self.p0 * (u2 * u)
            + self.p1 * (3.0 * u2 * t)
            + self.p2 * (3.0 * u * t2)
            + self.p3 * (t2 * t)
    }

    /// Evaluates the first derivative `B'(t)` for `t` clamped to `[0, 1]`.
    #[inline]
    pub fn derivative(&self, t: f32) -> Vec3 {
        let t = t.clamp(0.0, 1.0);
        let u = 1.0 - t;
        (self.p1 - self.p0) * (3.0 * u * u)
            + (self.p2 - self.p1) * (6.0 * u * t)
            + (self.p3 - self.p2) * (3.0 * t * t)
    }

    /// Evaluates the second derivative `B''(t)` for `t` clamped to `[0, 1]`.
    #[inline]
    pub fn second_derivative(&self, t: f32) -> Vec3 {
        let t = t.clamp(0.0, 1.0);
        let u = 1.0 - t;
        (self.p2 - self.p1 * 2.0 + self.p0) * (6.0 * u)
            + (self.p3 - self.p2 * 2.0 + self.p1) * (6.0 * t)
    }

    /// Evaluates the unit tangent vector at `t`, or `Vec3::ZERO` if the derivative is degenerate.
    #[inline]
    pub fn tangent(&self, t: f32) -> Vec3 {
        let d = self.derivative(t);
        let len_sq = d.length_squared();
        if len_sq > EPSILON * EPSILON {
            d / len_sq.sqrt()
        } else {
            Vec3::ZERO
        }
    }

    /// Evaluates the unsigned geometric curvature `kappa = |B' x B''| / |B'|^3` at `t`.
    ///
    /// Returns `0.0` when the speed is near zero or the curve is locally straight.
    #[inline]
    pub fn curvature(&self, t: f32) -> f32 {
        let d1 = self.derivative(t);
        let d2 = self.second_derivative(t);
        compute_curvature(d1, d2)
    }

    /// Splits the curve at `t` using de Casteljau's algorithm into two exact sub-curves.
    pub fn split(&self, t: f32) -> (Self, Self) {
        let t = t.clamp(0.0, 1.0);
        let p01 = self.p0.lerp(self.p1, t);
        let p12 = self.p1.lerp(self.p2, t);
        let p23 = self.p2.lerp(self.p3, t);
        let p012 = p01.lerp(p12, t);
        let p123 = p12.lerp(p23, t);
        let p0123 = p012.lerp(p123, t);
        (
            Self::new(self.p0, p01, p012, p0123),
            Self::new(p0123, p123, p23, self.p3),
        )
    }

    /// Builds an arc-length lookup table using `samples` uniform parameter subdivisions.
    pub fn build_arc_length_table(&self, samples: usize) -> ArcLengthTable {
        ArcLengthTable::build(samples, |t| self.position(t))
    }

    /// Approximates total curve length using `samples` uniform parameter subdivisions.
    pub fn approximate_length(&self, samples: usize) -> f32 {
        self.build_arc_length_table(samples).total_length()
    }

    /// Converts a Catmull-Rom segment (`p0, p1, p2, p3`) spanning `p1 -> p2` into its
    /// exact equivalent cubic Bézier segment.
    pub fn from_catmull_rom(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, kind: CatmullRomKind) -> Self {
        let alpha = kind.alpha();
        let d01 = p1.distance(p0);
        let d12 = p2.distance(p1);
        let d23 = p3.distance(p2);

        if d12 <= EPSILON {
            return Self::new(p1, p1, p2, p2);
        }

        let (t0, t1, t2, t3) = if alpha <= EPSILON {
            (0.0, 1.0, 2.0, 3.0)
        } else {
            let dt01 = d01.powf(alpha);
            let dt12 = d12.powf(alpha);
            let dt23 = d23.powf(alpha);
            (0.0, dt01, dt01 + dt12, dt01 + dt12 + dt23)
        };

        let dt01 = t1 - t0;
        let dt12 = t2 - t1;
        let dt23 = t3 - t2;
        let dt02 = t2 - t0;
        let dt13 = t3 - t1;

        let chord = p2 - p1;

        let m1 = if dt01 > EPSILON && dt02 > EPSILON && dt12 > EPSILON {
            dt12 * ((p1 - p0) / dt01 - (p2 - p0) / dt02 + chord / dt12)
        } else {
            chord
        };

        let m2 = if dt12 > EPSILON && dt13 > EPSILON && dt23 > EPSILON {
            dt12 * (chord / dt12 - (p3 - p1) / dt13 + (p3 - p2) / dt23)
        } else {
            chord
        };

        Self::new(p1, p1 + m1 / 3.0, p2 - m2 / 3.0, p2)
    }
}

/// A multi-point open or closed 3D Catmull-Rom spline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatmullRomSpline {
    points: Vec<Vec3>,
    closed: bool,
    kind: CatmullRomKind,
}

impl CatmullRomSpline {
    /// Creates a new Catmull-Rom spline with the given parameterization.
    pub fn new(points: Vec<Vec3>, closed: bool, kind: CatmullRomKind) -> Self {
        Self {
            points,
            closed,
            kind,
        }
    }

    /// Creates an open centripetal Catmull-Rom spline.
    pub fn open(points: Vec<Vec3>) -> Self {
        Self::new(points, false, CatmullRomKind::Centripetal)
    }

    /// Creates a closed centripetal Catmull-Rom spline.
    pub fn closed(points: Vec<Vec3>) -> Self {
        Self::new(points, true, CatmullRomKind::Centripetal)
    }

    /// Returns the spline control points.
    #[inline]
    pub fn points(&self) -> &[Vec3] {
        &self.points
    }

    /// Returns `true` if the spline loops back to its first control point.
    #[inline]
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Returns the parameterization kind.
    #[inline]
    pub fn kind(&self) -> CatmullRomKind {
        self.kind
    }

    /// Returns `true` if the spline has no control points.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Returns the number of curve segments in the spline.
    #[inline]
    pub fn segment_count(&self) -> usize {
        let n = self.points.len();
        if n < 2 {
            0
        } else if self.closed {
            n
        } else {
            n - 1
        }
    }

    /// Returns the `index`-th segment as an exact equivalent [`CubicBezier`].
    pub fn segment(&self, index: usize) -> Option<CubicBezier> {
        let count = self.segment_count();
        if index >= count {
            return None;
        }
        let n = self.points.len();
        let (p0, p1, p2, p3) = if self.closed {
            let i0 = (index + n - 1) % n;
            let i1 = index % n;
            let i2 = (index + 1) % n;
            let i3 = (index + 2) % n;
            (
                self.points[i0],
                self.points[i1],
                self.points[i2],
                self.points[i3],
            )
        } else {
            let p1 = self.points[index];
            let p2 = self.points[index + 1];
            let p0 = if index == 0 {
                p1 * 2.0 - p2
            } else {
                self.points[index - 1]
            };
            let p3 = if index + 2 >= n {
                p2 * 2.0 - p1
            } else {
                self.points[index + 2]
            };
            (p0, p1, p2, p3)
        };
        Some(CubicBezier::from_catmull_rom(p0, p1, p2, p3, self.kind))
    }

    /// Evaluates the position at normalized spline parameter `t`.
    ///
    /// For open splines `t` is clamped to `[0, 1]`; for closed splines `t` wraps modulo `1.0`.
    pub fn position(&self, t: f32) -> Vec3 {
        let Some((seg, local_t)) = self.resolve_segment(t) else {
            return self.points.first().copied().unwrap_or(Vec3::ZERO);
        };
        seg.position(local_t)
    }

    /// Evaluates the position on a specific segment `index` at `local_t` clamped to `[0, 1]`.
    pub fn position_at_segment(&self, index: usize, local_t: f32) -> Option<Vec3> {
        self.segment(index).map(|seg| seg.position(local_t))
    }

    /// Evaluates the first derivative with respect to normalized spline parameter `t`.
    pub fn derivative(&self, t: f32) -> Vec3 {
        let Some((seg, local_t)) = self.resolve_segment(t) else {
            return Vec3::ZERO;
        };
        seg.derivative(local_t) * self.segment_count() as f32
    }

    /// Evaluates the second derivative with respect to normalized spline parameter `t`.
    pub fn second_derivative(&self, t: f32) -> Vec3 {
        let Some((seg, local_t)) = self.resolve_segment(t) else {
            return Vec3::ZERO;
        };
        let scale = self.segment_count() as f32;
        seg.second_derivative(local_t) * (scale * scale)
    }

    /// Evaluates the unit tangent vector at normalized parameter `t`.
    pub fn tangent(&self, t: f32) -> Vec3 {
        let Some((seg, local_t)) = self.resolve_segment(t) else {
            return Vec3::ZERO;
        };
        seg.tangent(local_t)
    }

    /// Evaluates the unsigned geometric curvature at normalized parameter `t`.
    pub fn curvature(&self, t: f32) -> f32 {
        let Some((seg, local_t)) = self.resolve_segment(t) else {
            return 0.0;
        };
        seg.curvature(local_t)
    }

    /// Converts this spline into a composite [`CubicBezierPath`].
    pub fn to_bezier_path(&self) -> CubicBezierPath {
        let segments = (0..self.segment_count())
            .filter_map(|i| self.segment(i))
            .collect();
        CubicBezierPath::new(segments)
    }

    /// Builds an arc-length lookup table using `samples_per_segment` subdivisions per segment.
    pub fn build_arc_length_table(&self, samples_per_segment: usize) -> ArcLengthTable {
        let total_samples = self.segment_count() * samples_per_segment.max(1);
        ArcLengthTable::build(total_samples, |t| self.position(t))
    }

    /// Approximates total spline length using `samples_per_segment` subdivisions per segment.
    pub fn approximate_length(&self, samples_per_segment: usize) -> f32 {
        self.build_arc_length_table(samples_per_segment)
            .total_length()
    }

    fn resolve_segment(&self, t: f32) -> Option<(CubicBezier, f32)> {
        let count = self.segment_count();
        if count == 0 {
            return None;
        }
        let u = if self.closed {
            t.rem_euclid(1.0)
        } else {
            t.clamp(0.0, 1.0)
        };
        let scaled = u * count as f32;
        let idx = (scaled.floor() as usize).min(count - 1);
        let local_t = (scaled - idx as f32).clamp(0.0, 1.0);
        self.segment(idx).map(|seg| (seg, local_t))
    }
}

/// A piecewise cubic Bézier path made of one or more [`CubicBezier`] segments.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct CubicBezierPath {
    segments: Vec<CubicBezier>,
}

impl CubicBezierPath {
    /// Creates a path from a list of cubic Bézier segments.
    pub fn new(segments: Vec<CubicBezier>) -> Self {
        Self { segments }
    }

    /// Returns the underlying segments.
    #[inline]
    pub fn segments(&self) -> &[CubicBezier] {
        &self.segments
    }

    /// Returns `true` if the path contains no segments.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    /// Returns the number of segments in the path.
    #[inline]
    pub fn segment_count(&self) -> usize {
        self.segments.len()
    }

    /// Evaluates the position at normalized parameter `t` clamped to `[0, 1]`.
    pub fn position(&self, t: f32) -> Vec3 {
        let Some((seg, local_t)) = self.resolve_segment(t) else {
            return Vec3::ZERO;
        };
        seg.position(local_t)
    }

    /// Evaluates the first derivative with respect to normalized parameter `t`.
    pub fn derivative(&self, t: f32) -> Vec3 {
        let Some((seg, local_t)) = self.resolve_segment(t) else {
            return Vec3::ZERO;
        };
        seg.derivative(local_t) * self.segments.len() as f32
    }

    /// Evaluates the second derivative with respect to normalized parameter `t`.
    pub fn second_derivative(&self, t: f32) -> Vec3 {
        let Some((seg, local_t)) = self.resolve_segment(t) else {
            return Vec3::ZERO;
        };
        let scale = self.segments.len() as f32;
        seg.second_derivative(local_t) * (scale * scale)
    }

    /// Evaluates the unit tangent vector at normalized parameter `t`.
    pub fn tangent(&self, t: f32) -> Vec3 {
        let Some((seg, local_t)) = self.resolve_segment(t) else {
            return Vec3::ZERO;
        };
        seg.tangent(local_t)
    }

    /// Evaluates the unsigned geometric curvature at normalized parameter `t`.
    pub fn curvature(&self, t: f32) -> f32 {
        let Some((seg, local_t)) = self.resolve_segment(t) else {
            return 0.0;
        };
        seg.curvature(local_t)
    }

    /// Builds an arc-length lookup table using `samples_per_segment` subdivisions per segment.
    pub fn build_arc_length_table(&self, samples_per_segment: usize) -> ArcLengthTable {
        let total_samples = self.segments.len() * samples_per_segment.max(1);
        ArcLengthTable::build(total_samples, |t| self.position(t))
    }

    /// Approximates total path length using `samples_per_segment` subdivisions per segment.
    pub fn approximate_length(&self, samples_per_segment: usize) -> f32 {
        self.build_arc_length_table(samples_per_segment)
            .total_length()
    }

    fn resolve_segment(&self, t: f32) -> Option<(&CubicBezier, f32)> {
        let count = self.segments.len();
        if count == 0 {
            return None;
        }
        let u = t.clamp(0.0, 1.0);
        let scaled = u * count as f32;
        let idx = (scaled.floor() as usize).min(count - 1);
        let local_t = (scaled - idx as f32).clamp(0.0, 1.0);
        Some((&self.segments[idx], local_t))
    }
}

/// A single entry mapping normalized curve parameter `t` to cumulative arc length.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ArcLengthEntry {
    pub t: f32,
    pub distance: f32,
}

/// Monotonically increasing arc-length lookup table for constant-speed curve traversal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArcLengthTable {
    entries: Vec<ArcLengthEntry>,
    total_length: f32,
}

impl ArcLengthTable {
    /// Builds an arc-length lookup table by sampling `eval_pos(t)` across `[0, 1]`.
    ///
    /// `samples` is the number of linear chords (at least 1, yielding `samples + 1` entries).
    pub fn build<F>(samples: usize, mut eval_pos: F) -> Self
    where
        F: FnMut(f32) -> Vec3,
    {
        let steps = samples.max(1);
        let mut entries = Vec::with_capacity(steps + 1);
        let mut prev = eval_pos(0.0);
        let mut total = 0.0f32;
        entries.push(ArcLengthEntry {
            t: 0.0,
            distance: 0.0,
        });

        let inv_steps = 1.0 / steps as f32;
        for i in 1..=steps {
            let t = if i == steps {
                1.0
            } else {
                i as f32 * inv_steps
            };
            let pos = eval_pos(t);
            total += prev.distance(pos);
            entries.push(ArcLengthEntry { t, distance: total });
            prev = pos;
        }

        Self {
            entries,
            total_length: total,
        }
    }

    /// Returns the total approximated arc length.
    #[inline]
    pub fn total_length(&self) -> f32 {
        self.total_length
    }

    /// Returns the number of entries in the table.
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the table has no entries.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the underlying lookup entries.
    #[inline]
    pub fn entries(&self) -> &[ArcLengthEntry] {
        &self.entries
    }

    /// Maps an arc-length `distance` (clamped to `[0, total_length]`) to curve parameter `t`.
    pub fn distance_to_t(&self, distance: f32) -> f32 {
        if self.entries.len() < 2 || self.total_length <= EPSILON {
            return 0.0;
        }
        if distance <= 0.0 {
            return 0.0;
        }
        if distance >= self.total_length {
            return 1.0;
        }

        let idx = self
            .entries
            .partition_point(|entry| entry.distance < distance);
        if idx == 0 {
            return self.entries[0].t;
        }
        let a = self.entries[idx - 1];
        let b = self.entries[idx];
        let span = b.distance - a.distance;
        if span <= EPSILON {
            a.t
        } else {
            let frac = (distance - a.distance) / span;
            a.t + (b.t - a.t) * frac
        }
    }

    /// Maps a normalized arc-length fraction `u` in `[0, 1]` to curve parameter `t`.
    #[inline]
    pub fn fraction_to_t(&self, u: f32) -> f32 {
        self.distance_to_t(u.clamp(0.0, 1.0) * self.total_length)
    }

    /// Maps a curve parameter `t` in `[0, 1]` to cumulative arc-length distance.
    pub fn t_to_distance(&self, t: f32) -> f32 {
        if self.entries.len() < 2 {
            return 0.0;
        }
        let t = t.clamp(0.0, 1.0);
        if t <= 0.0 {
            return 0.0;
        }
        if t >= 1.0 {
            return self.total_length;
        }

        let idx = self.entries.partition_point(|entry| entry.t < t);
        if idx == 0 {
            return self.entries[0].distance;
        }
        let a = self.entries[idx - 1];
        let b = self.entries[idx];
        let span = b.t - a.t;
        if span <= EPSILON {
            a.distance
        } else {
            let frac = (t - a.t) / span;
            a.distance + (b.distance - a.distance) * frac
        }
    }

    /// Evaluates `eval_pos` at the parameter corresponding to arc-length `distance`.
    #[inline]
    pub fn position_at_distance<F>(&self, distance: f32, eval_pos: F) -> Vec3
    where
        F: FnOnce(f32) -> Vec3,
    {
        eval_pos(self.distance_to_t(distance))
    }

    /// Returns `count` parameter `t` values evenly spaced by arc length across `[0, 1]`.
    pub fn sample_uniform_params(&self, count: usize) -> Vec<f32> {
        match count {
            0 => Vec::new(),
            1 => vec![0.0],
            n => {
                let denom = (n - 1) as f32;
                (0..n)
                    .map(|i| self.fraction_to_t(i as f32 / denom))
                    .collect()
            }
        }
    }
}

#[inline]
fn compute_curvature(d1: Vec3, d2: Vec3) -> f32 {
    let speed_sq = d1.length_squared();
    if speed_sq <= EPSILON * EPSILON {
        return 0.0;
    }
    let cross_len = d1.cross(d2).length();
    let speed_cubed = speed_sq * speed_sq.sqrt();
    if speed_cubed <= EPSILON {
        0.0
    } else {
        cross_len / speed_cubed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    fn assert_vec3_near(a: Vec3, b: Vec3, eps: f32) {
        assert!(
            (a - b).length() <= eps,
            "expected {a:?} ≈ {b:?} (diff = {})",
            (a - b).length()
        );
    }

    #[test]
    fn bezier_endpoints_and_midpoint() {
        let curve = CubicBezier::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
            Vec3::new(2.0, 2.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
        );
        assert_vec3_near(curve.position(0.0), curve.p0, 1e-6);
        assert_vec3_near(curve.position(1.0), curve.p3, 1e-6);
        assert_vec3_near(curve.position(-1.0), curve.p0, 1e-6);
        assert_vec3_near(curve.position(2.0), curve.p3, 1e-6);
        assert_vec3_near(curve.position(0.5), Vec3::new(1.0, 1.5, 0.0), 1e-6);
    }

    #[test]
    fn bezier_tangent_and_curvature_on_line() {
        let line = CubicBezier::line(Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0));
        assert_vec3_near(line.tangent(0.0), Vec3::X, 1e-5);
        assert_vec3_near(line.tangent(0.5), Vec3::X, 1e-5);
        assert_vec3_near(line.tangent(1.0), Vec3::X, 1e-5);
        assert!(line.curvature(0.25).abs() < 1e-5);
        assert!(line.curvature(0.75).abs() < 1e-5);
        assert!((line.approximate_length(16) - 10.0).abs() < 1e-4);
    }

    #[test]
    fn bezier_quarter_circle_length_and_curvature() {
        let r = 3.0f32;
        let k = (4.0 / 3.0) * (2.0f32.sqrt() - 1.0) * r;
        let arc = CubicBezier::new(
            Vec3::new(r, 0.0, 0.0),
            Vec3::new(r, k, 0.0),
            Vec3::new(k, r, 0.0),
            Vec3::new(0.0, r, 0.0),
        );

        let expected_len = r * FRAC_PI_2;
        let actual_len = arc.approximate_length(128);
        assert!(
            (actual_len - expected_len).abs() < 1e-2,
            "expected length {expected_len}, got {actual_len}"
        );

        let expected_k = 1.0 / r;
        let mid_k = arc.curvature(0.5);
        assert!(
            (mid_k - expected_k).abs() < 5e-3,
            "expected curvature {expected_k}, got {mid_k}"
        );
        assert_vec3_near(arc.tangent(0.0), Vec3::Y, 1e-5);
        assert_vec3_near(arc.tangent(1.0), Vec3::NEG_X, 1e-5);
    }

    #[test]
    fn bezier_derivative_matches_finite_difference() {
        let curve = CubicBezier::new(
            Vec3::new(-1.0, 0.5, 2.0),
            Vec3::new(1.0, 3.0, -1.0),
            Vec3::new(3.0, -2.0, 4.0),
            Vec3::new(5.0, 1.0, 0.0),
        );
        let h = 1e-3;
        for &t in &[0.1, 0.35, 0.5, 0.8] {
            let fd = (curve.position(t + h) - curve.position(t - h)) / (2.0 * h);
            assert_vec3_near(curve.derivative(t), fd, 1e-2);
        }
    }

    #[test]
    fn bezier_split_preserves_curve() {
        let curve = CubicBezier::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 3.0, 2.0),
            Vec3::new(4.0, 2.0, -1.0),
            Vec3::new(6.0, 0.0, 1.0),
        );
        let split_t = 0.4;
        let (left, right) = curve.split(split_t);
        assert_vec3_near(left.p3, right.p0, 1e-6);
        assert_vec3_near(left.p3, curve.position(split_t), 1e-6);

        for i in 0..=10 {
            let u = i as f32 / 10.0;
            assert_vec3_near(left.position(u), curve.position(u * split_t), 1e-5);
            assert_vec3_near(
                right.position(u),
                curve.position(split_t + u * (1.0 - split_t)),
                1e-5,
            );
        }
    }

    #[test]
    fn degenerate_bezier_returns_zero_tangent_and_curvature() {
        let p = Vec3::new(1.0, 2.0, 3.0);
        let curve = CubicBezier::new(p, p, p, p);
        assert_vec3_near(curve.position(0.5), p, 1e-6);
        assert_eq!(curve.tangent(0.5), Vec3::ZERO);
        assert_eq!(curve.curvature(0.5), 0.0);
        assert_eq!(curve.approximate_length(16), 0.0);
    }

    #[test]
    fn catmull_rom_open_interpolates_control_points() {
        let pts = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 3.0, 1.0),
            Vec3::new(5.0, 1.0, -2.0),
            Vec3::new(8.0, 4.0, 3.0),
        ];
        for kind in [
            CatmullRomKind::Uniform,
            CatmullRomKind::Centripetal,
            CatmullRomKind::Chordal,
        ] {
            let spline = CatmullRomSpline::new(pts.clone(), false, kind);
            assert_eq!(spline.segment_count(), 3);
            for (i, &p) in pts.iter().enumerate() {
                let t = i as f32 / 3.0;
                assert_vec3_near(spline.position(t), p, 1e-5);
            }
        }
    }

    #[test]
    fn catmull_rom_closed_wraps_smoothly() {
        let pts = vec![
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(0.0, -1.0, 0.0),
        ];
        let spline = CatmullRomSpline::closed(pts.clone());
        assert_eq!(spline.segment_count(), 4);
        assert_vec3_near(spline.position(0.0), pts[0], 1e-5);
        assert_vec3_near(spline.position(1.0), pts[0], 1e-5);
        assert_vec3_near(spline.position(-0.25), pts[3], 1e-5);
        assert_vec3_near(spline.tangent(0.0), spline.tangent(1.0), 1e-5);
    }

    #[test]
    fn catmull_rom_handles_small_and_coincident_inputs() {
        let empty = CatmullRomSpline::open(vec![]);
        assert!(empty.is_empty());
        assert_eq!(empty.segment_count(), 0);
        assert_eq!(empty.position(0.5), Vec3::ZERO);
        assert_eq!(empty.tangent(0.5), Vec3::ZERO);
        assert_eq!(empty.curvature(0.5), 0.0);

        let single = CatmullRomSpline::open(vec![Vec3::new(3.0, 4.0, 5.0)]);
        assert_eq!(single.segment_count(), 0);
        assert_eq!(single.position(0.5), Vec3::new(3.0, 4.0, 5.0));

        let dup = CatmullRomSpline::open(vec![
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
        ]);
        let pos = dup.position(0.5);
        assert!(pos.is_finite());
        assert!(dup.curvature(0.5).is_finite());
    }

    #[test]
    fn arc_length_table_roundtrip_and_uniform_sampling() {
        // Non-uniformly parameterized line (bunched near t=0)
        let curve = CubicBezier::new(
            Vec3::ZERO,
            Vec3::new(0.1, 0.0, 0.0),
            Vec3::new(0.5, 0.0, 0.0),
            Vec3::new(10.0, 0.0, 0.0),
        );
        let lut = curve.build_arc_length_table(256);
        assert!((lut.total_length() - 10.0).abs() < 1e-3);

        assert_eq!(lut.distance_to_t(-5.0), 0.0);
        assert_eq!(lut.distance_to_t(15.0), 1.0);

        for i in 0..=10 {
            let d = i as f32;
            let p = lut.position_at_distance(d, |t| curve.position(t));
            assert!((p.x - d).abs() < 0.05, "expected x ≈ {d}, got {}", p.x);

            let t = lut.distance_to_t(d);
            let d_back = lut.t_to_distance(t);
            assert!((d_back - d).abs() < 1e-2);
        }

        let params = lut.sample_uniform_params(5);
        assert_eq!(params.len(), 5);
        assert_eq!(params[0], 0.0);
        assert_eq!(params[4], 1.0);
        for (i, &t) in params.iter().enumerate() {
            let expected_x = i as f32 * 2.5;
            assert!((curve.position(t).x - expected_x).abs() < 0.05);
        }
    }

    #[test]
    fn arc_length_table_zero_length_and_min_samples() {
        let lut = ArcLengthTable::build(0, |_| Vec3::ONE);
        assert_eq!(lut.len(), 2);
        assert_eq!(lut.total_length(), 0.0);
        assert_eq!(lut.distance_to_t(1.0), 0.0);
        assert_eq!(lut.t_to_distance(0.5), 0.0);
        assert_eq!(lut.sample_uniform_params(0), Vec::<f32>::new());
        assert_eq!(lut.sample_uniform_params(1), vec![0.0]);
    }

    #[test]
    fn bezier_path_conversion_matches_catmull_rom() {
        let spline = CatmullRomSpline::open(vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 2.0, 0.0),
            Vec3::new(3.0, 1.0, 2.0),
            Vec3::new(5.0, 3.0, 1.0),
        ]);
        let path = spline.to_bezier_path();
        assert_eq!(path.segment_count(), spline.segment_count());
        for i in 0..=10 {
            let t = i as f32 / 10.0;
            assert_vec3_near(path.position(t), spline.position(t), 1e-6);
            assert_vec3_near(path.tangent(t), spline.tangent(t), 1e-5);
            assert!((path.curvature(t) - spline.curvature(t)).abs() < 1e-5);
        }
    }

    #[test]
    fn serde_round_trip() {
        let spline = CatmullRomSpline::closed(vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 2.0, 0.0),
            Vec3::new(2.0, 0.0, 1.0),
        ]);
        let path = spline.to_bezier_path();
        let lut = path.build_arc_length_table(16);

        let spline_rt: CatmullRomSpline =
            serde_json::from_str(&serde_json::to_string(&spline).unwrap()).unwrap();
        let path_rt: CubicBezierPath =
            serde_json::from_str(&serde_json::to_string(&path).unwrap()).unwrap();
        let lut_rt: ArcLengthTable =
            serde_json::from_str(&serde_json::to_string(&lut).unwrap()).unwrap();

        assert_eq!(spline, spline_rt);
        assert_eq!(path, path_rt);
        assert_eq!(lut, lut_rt);
    }
}
