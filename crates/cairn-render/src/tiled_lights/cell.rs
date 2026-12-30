//! Conservative refinement of the separable tile masks for perspective views.
//! Work in clip X, Y, W scaled back to world units. The eight corners
//! of each tile frustum then give a cheap box for sphere rejection.
use super::{LightVolume, X, Y, Z};
use glam::{Mat4, Vec3A, Vec4};

#[derive(Clone, Copy)]
pub(super) struct Projection {
    rows: [Vec4; 3],
    scale: Vec3A,
    stretch: f32,
}

impl Projection {
    pub fn new(vp: Mat4) -> Option<Self> {
        let rows = [vp.row(0), vp.row(1), vp.row(3)];
        let lengths = Vec3A::from_array(rows.map(|r| r.truncate().length()));
        // In particular, orthographic clip W has no spatial component.
        if !lengths.is_finite() || lengths.min_element() < 1e-8 {
            return None;
        }
        let [a, b, c] = rows.map(|r| r.truncate().normalize());
        let xy = a.dot(b).abs();
        let xz = a.dot(c).abs();
        let yz = b.dot(c).abs();
        // Non-orthogonal projection rows stretch a world sphere into
        // an ellipsoid. Bound the largest eigenvalue of the row Gram
        // matrix by its largest absolute row sum (Gershgorin).
        let stretch = (1.00001 + (xy + xz).max(xy + yz).max(xz + yz)).sqrt();
        Some(Self {
            rows,
            scale: lengths.recip(),
            stretch,
        })
    }

    pub fn project(self, [pos, _, axis]: [[f32; 4]; 3]) -> Sphere {
        let mut center = Vec4::from_array(pos).truncate();
        let mut radius = pos[3];
        let axis = Vec4::from_array(axis);
        if axis.w > 0.5 && axis.truncate().length_squared() > 0.9999 {
            // A 35-degree spherical sector fits inside a sphere with
            // center and radius r / (2*cos(35°)) from its apex.
            radius *= 0.611;
            center += axis.truncate() * radius;
        }
        let volume = LightVolume {
            p: center,
            r: radius,
            axis: glam::Vec3::ZERO,
        };
        let guard = Vec3A::from_array(self.rows.map(|r| volume.guard(r))) * self.scale;
        let p = Vec3A::from_array(self.rows.map(|r| r.dot(center.extend(1.)))) * self.scale;
        let r = radius * self.stretch + guard.length();
        Sphere { p, r2: r * r }
    }

    pub fn cell(self, x: usize, y: usize, z: usize) -> Cell {
        let near = if z == 0 {
            0.
        } else {
            f32::from_bits((1000 + z as u32) << 20)
        };
        let far = f32::from_bits((1001 + z as u32) << 20);
        let edge = |i: usize, n: usize| 2. * i as f32 / n as f32 - 1.;
        let left = edge(x, X);
        let right = edge(x + 1, X);
        let bottom = edge(y, Y);
        let top = edge(y + 1, Y);
        let lo = Vec3A::new(
            (left * near).min(left * far),
            (bottom * near).min(bottom * far),
            near,
        );
        let hi = Vec3A::new(
            (right * near).max(right * far),
            (top * near).max(top * far),
            far,
        );
        // Keep the unbounded last depth slice on the original masks.
        if z == Z - 1 {
            return Cell {
                lo: Vec3A::splat(f32::NEG_INFINITY),
                hi: Vec3A::splat(f32::INFINITY),
            };
        }
        Cell {
            lo: lo * self.scale,
            hi: hi * self.scale,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Sphere {
    p: Vec3A,
    r2: f32,
}

#[derive(Clone, Copy)]
pub(super) struct Cell {
    lo: Vec3A,
    hi: Vec3A,
}
impl Cell {
    #[inline]
    pub fn rejects(self, s: Sphere) -> bool {
        let gap = (self.lo - s.p).max(s.p - self.hi).max(Vec3A::ZERO);
        gap.length_squared() > s.r2
    }
}
