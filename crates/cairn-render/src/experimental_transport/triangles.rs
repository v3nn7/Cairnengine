//! Optional opaque triangle backend for static scenes without a ray query API.
//! The median-split BVH is traversed without allocations or a per-ray stack.
use super::{Hit, Scene};
use glam::Vec3;

pub struct Triangle {
    a: Vec3,
    ab: Vec3,
    ac: Vec3,
    normal: Vec3,
    diffuse: Vec3,
    emission: Vec3,
}

impl Triangle {
    /// Counterclockwise world vertices as seen from the lit side. Swap b and c
    /// for mirrored instances. Both sides block rays. Skip degenerate faces.
    pub fn new([a, b, c]: [Vec3; 3], diffuse: Vec3, emission: Vec3) -> Option<Self> {
        let ab = b - a;
        let ac = c - a;
        if !diffuse.is_finite() || !emission.is_finite() {
            return None;
        }
        let normal = ab.cross(ac).try_normalize()?;
        Some(Self {
            a,
            ab,
            ac,
            normal,
            diffuse,
            emission,
        })
    }

    fn centroid(&self, axis: usize) -> f32 {
        self.a[axis] + (self.ab[axis] + self.ac[axis]) / 3.0
    }

    fn intersect(&self, origin: Vec3, dir: Vec3, far: f32) -> Option<Hit> {
        let h = dir.cross(self.ac);
        let det = self.ab.dot(h);
        if det == 0.0 {
            return None;
        }
        let s = origin - self.a;
        let u = s.dot(h) / det;
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        let q = s.cross(self.ab);
        let v = dir.dot(q) / det;
        let t = self.ac.dot(q) / det;
        if !(v >= 0.0 && u + v <= 1.0 && t > 0.0 && t < far) {
            return None;
        }
        Some(Hit {
            distance: t,
            normal: self.normal,
            diffuse: self.diffuse,
            emission: self.emission,
        })
    }
}

struct Node {
    min: Vec3,
    max: Vec3,
    leaf: std::ops::Range<usize>,
    skip: usize,
}

impl Node {
    fn build(nodes: &mut Vec<Self>, tris: &mut [Triangle], first: usize) {
        let id = nodes.len();
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for t in tris.iter() {
            let b = t.a + t.ab;
            let c = t.a + t.ac;
            min = min.min(t.a).min(b).min(c);
            max = max.max(t.a).max(b).max(c);
        }
        nodes.push(Self {
            min,
            max,
            leaf: 0..0,
            skip: 0,
        });
        if tris.len() <= 4 {
            nodes[id].leaf = first..first + tris.len();
        } else {
            let extent = max - min;
            let axis = if extent.x >= extent.y.max(extent.z) {
                0
            } else if extent.y >= extent.z {
                1
            } else {
                2
            };
            let middle = tris.len() / 2;
            tris.select_nth_unstable_by(middle, |a, b| {
                a.centroid(axis).total_cmp(&b.centroid(axis))
            });
            let (a, b) = tris.split_at_mut(middle);
            Self::build(nodes, a, first);
            Self::build(nodes, b, first + middle);
        }
        nodes[id].skip = nodes.len();
    }

    fn intersects(&self, origin: Vec3, inv_dir: Vec3, mut far: f32) -> bool {
        let mut near = 0.0_f32;
        for axis in 0..3 {
            let o = origin[axis];
            let inv = inv_dir[axis];
            if !inv.is_finite() {
                if o < self.min[axis] || o > self.max[axis] {
                    return false;
                }
                continue;
            }
            let a = (self.min[axis] - o) * inv;
            let b = (self.max[axis] - o) * inv;
            near = near.max(a.min(b));
            far = far.min(a.max(b));
            if near > far {
                return false;
            }
        }
        true
    }
}

pub struct TriangleScene<F> {
    triangles: Vec<Triangle>,
    nodes: Vec<Node>,
    sky: F,
}

impl<F: Fn(Vec3) -> Vec3> TriangleScene<F> {
    pub fn new(mut triangles: Vec<Triangle>, sky: F) -> Self {
        let mut nodes = Vec::new();
        if !triangles.is_empty() {
            Node::build(&mut nodes, &mut triangles, 0);
        }
        Self {
            triangles,
            nodes,
            sky,
        }
    }

    fn query(&self, p: Vec3, dir: Vec3, mut far: f32, any_hit: bool) -> Option<Hit> {
        let inv_dir = dir.recip();
        let mut best = None;
        let mut i = 0;
        while i < self.nodes.len() {
            let node = &self.nodes[i];
            if !node.intersects(p, inv_dir, far) {
                i = node.skip;
                continue;
            }
            for tri in &self.triangles[node.leaf.clone()] {
                if let Some(hit) = tri.intersect(p, dir, far) {
                    if any_hit {
                        return Some(hit);
                    }
                    far = hit.distance;
                    best = Some(hit);
                }
            }
            i += 1;
        }
        best
    }
}

impl<F: Fn(Vec3) -> Vec3> Scene for TriangleScene<F> {
    fn trace(&self, p: Vec3, dir: Vec3) -> Option<Hit> {
        self.query(p, dir, f32::INFINITY, false)
    }
    fn occluded(&self, p: Vec3, dir: Vec3) -> bool {
        self.query(p, dir, f32::INFINITY, true).is_some()
    }
    fn blocked(&self, p: Vec3, dir: Vec3, distance: f32) -> bool {
        distance > 0.0 && self.query(p, dir, distance, true).is_some()
    }
    fn sky(&self, dir: Vec3) -> Vec3 {
        (self.sky)(dir)
    }
    fn inside_solid(&self, p: Vec3) -> bool {
        // Conservative heuristic for closed, consistently wound solids.
        // An isolated back-facing sheet is insufficient to reject a probe.
        let axis = Vec3::new(1.0, 0.337, -0.191).normalize();
        [axis, -axis]
            .into_iter()
            .all(|d| self.trace(p, d).is_some_and(|h| h.normal.dot(d) > 0.0))
    }
}
