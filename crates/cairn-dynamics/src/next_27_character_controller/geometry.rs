//! Distances in world space preserve the round caps under non-uniform scale
//! and shear. The local box's three half edges span a parallelepiped.

use crate::bvh::BvhAabb;
use crate::character_controller::{CapsuleShape, SweepHit};
use glam::{Mat4, Vec3};

pub(super) const EPS: f32 = 1.0e-5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Solid {
    center: Vec3,
    edges: [Vec3; 3],
    // Outward unit normals and positive plane offsets relative to center.
    faces: [(Vec3, f32); 3],
}

#[derive(Clone, Copy)]
pub(super) struct Contact {
    pub gap: f32,
    pub normal: Vec3,
    pub point: Vec3,
}

impl Solid {
    pub fn new(world: Mat4, offset: Vec3, size: Vec3) -> Option<Self> {
        let center = world.transform_point3(offset);
        let half = size.abs() * 0.5;
        let edges = [
            world.x_axis.truncate() * half.x,
            world.y_axis.truncate() * half.y,
            world.z_axis.truncate() * half.z,
        ];
        let [a, b, c] = edges;
        let faces = [b.cross(c), c.cross(a), a.cross(b)].map(|axis| {
            let n = axis.normalize_or_zero();
            (n, a.dot(n).abs() + b.dot(n).abs() + c.dot(n).abs())
        });
        if !center.is_finite()
            || !a.dot(b.cross(c)).is_finite()
            || a.dot(b.cross(c)) == 0.0
            || faces.iter().any(|(_, w)| !w.is_finite() || *w <= 0.0)
        {
            return None;
        }
        Some(Self {
            center,
            edges,
            faces,
        })
    }

    pub fn bounds(&self) -> BvhAabb {
        let [a, b, c] = self.edges;
        BvhAabb::from_center_half_extents(self.center, a.abs() + b.abs() + c.abs())
    }

    pub fn on_level_top(&self, point: Vec3, up: Vec3) -> bool {
        self.faces.iter().any(|&(axis, width)| {
            let n = axis * axis.dot(up).signum();
            n.dot(up) > 1.0 - 1.0e-6 && ((point - self.center).dot(n) - width).abs() <= EPS * 4.0
        })
    }

    /// Intersect the translated capsule axis with the three pairs of planes.
    /// If the closest supporting plane projects outside its face, this fails
    /// and the closest point must instead be on an edge or vertex.
    fn clip_axis(&self, p: Vec3, up: Vec3, half_height: f32) -> Option<Vec3> {
        let (mut lo, mut hi) = (-half_height, half_height);
        for (n, width) in self.faces {
            let d = n.dot(p);
            let slope = n.dot(up);
            if slope.abs() < 1e-7 {
                if d.abs() > width + EPS {
                    return None;
                }
            } else {
                let a = (-width - d) / slope;
                let b = (width - d) / slope;
                lo = lo.max(a.min(b));
                hi = hi.min(a.max(b));
                if lo > hi + EPS {
                    return None;
                }
            }
        }
        Some(p + up * ((lo + hi) * 0.5))
    }

    pub fn contact(&self, cap: &CapsuleShape) -> Contact {
        let p = cap.center - self.center;
        let up = cap.up;
        let h = cap.half_height;
        // Face axes of the box extruded by the capsule's center segment.
        // Inside, the least penetration is exact. Outside, this is a lower
        // bound until we verify that the projected point is on the face.
        let mut gap = f32::NEG_INFINITY;
        let mut normal = Vec3::ZERO;
        let mut consider = |axis: Vec3, width: f32| {
            let d = p.dot(axis);
            let separation = d.abs() - width - h * axis.dot(up).abs();
            if separation > gap {
                gap = separation;
                normal = axis * d.signum();
            }
        };
        for (axis, width) in self.faces {
            consider(axis, width);
        }
        if h > 0.0 {
            for edge in self.edges {
                let n = edge.cross(up).normalize_or_zero();
                if n != Vec3::ZERO {
                    let [a, b, c] = self.edges;
                    consider(n, a.dot(n).abs() + b.dot(n).abs() + c.dot(n).abs());
                }
            }
        }
        if let Some(point) = self.clip_axis(p - normal * gap, up, h) {
            return Contact {
                gap: gap - cap.radius,
                normal,
                point: self.center + point,
            };
        }
        // Endpoints against a face and parallel face contacts were covered
        // above. Test the 12 finite edges, including their vertices.
        let mut best_sq = f32::INFINITY;
        let mut delta = Vec3::ZERO;
        let mut closest = Vec3::ZERO;
        for i in 0..3 {
            let a = self.edges[(i + 1) % 3];
            let b = self.edges[(i + 2) % 3];
            let length = self.edges[i].length();
            let axis = self.edges[i] / length;
            let cos = up.dot(axis);
            let denom = up.cross(axis).length_squared();
            for mid in [a + b, a - b, -a + b, -a - b] {
                let offset = p - mid;
                let u = offset.dot(up);
                let v = offset.dot(axis);
                // Closest points of two lines, clamped to both segments.
                let s = if denom > 1e-10 {
                    ((cos * v - u) / denom).clamp(-h, h)
                } else {
                    0.0
                };
                let t = (v + cos * s).clamp(-length, length);
                let s = (cos * t - u).clamp(-h, h);
                let point = mid + axis * t;
                let diff = p + up * s - point;
                if diff.length_squared() < best_sq {
                    best_sq = diff.length_squared();
                    delta = diff;
                    closest = point;
                }
            }
        }
        if gap > 0.0 && best_sq > 0.0 {
            gap = best_sq.sqrt();
            normal = delta / gap;
        }
        Contact {
            gap: gap - cap.radius,
            normal,
            point: self.center + closest,
        }
    }
}

pub(super) fn floor_contact(cap: &CapsuleShape, y: f32) -> Contact {
    let low = cap.center - cap.up * (cap.half_height * cap.up.y.signum());
    Contact {
        gap: low.y - cap.radius - y,
        normal: Vec3::Y,
        point: Vec3::new(low.x, y, low.z),
    }
}

/// Conservative advancement against a convex solid. The current separating
/// plane bounds the earliest possible impact, even across a very thin wall.
pub(super) fn sweep(
    cap: &CapsuleShape,
    dir: Vec3,
    limit: f32,
    contact: impl Fn(&CapsuleShape) -> Contact,
) -> Option<SweepHit> {
    let mut distance = 0.0;
    for _ in 0..24 {
        let c = contact(&cap.translated(dir * distance));
        let closing = -dir.dot(c.normal);
        if closing <= 1.0e-6 {
            // An existing resting contact must not block tangential motion.
            return None;
        }
        if c.gap <= EPS {
            return Some(SweepHit {
                distance,
                point: c.point,
                normal: c.normal,
                started_overlapping: distance == 0.0 && c.gap < -EPS,
            });
        }
        let next = distance + c.gap / closing;
        if next > limit + EPS || !next.is_finite() {
            return None;
        }
        distance = next.min(limit);
    }
    None
}
