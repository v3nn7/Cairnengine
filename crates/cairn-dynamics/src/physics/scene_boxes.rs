//! Translating box versus fixed affine box. BVH bounds are conservative; the
//! continuous separating-axis test, not the broadphase, decides the contact.

use crate::bvh::{Bvh, BvhAabb, BvhItem};
use glam::{Mat4, Vec3};

pub(super) const SKIN: f32 = 1e-5;
const MAX_CONTACTS: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SceneBox {
    pub(super) center: Vec3,
    half_edges: [Vec3; 3],
    directions: [Vec3; 3],
}

impl SceneBox {
    pub(super) fn new(matrix: Mat4, center: Vec3, size: Vec3) -> Option<Self> {
        let center = matrix.transform_point3(center);
        let axes = [
            matrix.x_axis.truncate(),
            matrix.y_axis.truncate(),
            matrix.z_axis.truncate(),
        ];
        let half = size.abs() * 0.5;
        let half_edges = [axes[0] * half.x, axes[1] * half.y, axes[2] * half.z];
        (center.is_finite() && half_edges.iter().all(|e| e.is_finite())).then(|| Self {
            center,
            half_edges,
            directions: axes.map(Vec3::normalize_or_zero),
        })
    }

    pub(super) fn extent(&self) -> Vec3 {
        self.half_edges[0].abs() + self.half_edges[1].abs() + self.half_edges[2].abs()
    }

    fn radius(&self, n: Vec3) -> f32 {
        self.half_edges[0].dot(n).abs()
            + self.half_edges[1].dot(n).abs()
            + self.half_edges[2].dot(n).abs()
    }

    fn normals(self) -> [Vec3; 3] {
        let [a, b, c] = self.directions;
        [b.cross(c), c.cross(a), a.cross(b)]
    }

    fn axes(self, other: Self) -> impl Iterator<Item = Vec3> {
        let edges = self
            .directions
            .into_iter()
            .flat_map(move |x| other.directions.map(|y| x.cross(y)));
        self.normals()
            .into_iter()
            .chain(other.normals())
            .chain(edges)
            .filter_map(|axis| {
                let len2 = axis.length_squared();
                (len2 >= 1e-12).then(|| axis / len2.sqrt())
            })
    }

    /// Signed depth (negative for a small separation) and outward normal.
    pub(super) fn touch(self, other: Self, band: f32) -> Option<Hit> {
        let offset = self.center - other.center;
        let mut depth = f32::INFINITY;
        let mut normal = Vec3::ZERO;
        for axis in self.axes(other) {
            let distance = offset.dot(axis);
            let d = self.radius(axis) + other.radius(axis) - distance.abs();
            if d < -band {
                return None;
            }
            let n = if distance < 0.0 { -axis } else { axis };
            if d < depth - 1e-7 || ((d - depth).abs() <= 1e-7 && n.y.abs() > normal.y.abs()) {
                depth = d;
                normal = n;
            }
        }
        depth.is_finite().then_some(Hit {
            at: 0.0,
            push: depth,
            normal,
        })
    }

    pub(super) fn sweep(self, other: Self, movement: Vec3) -> Option<Hit> {
        // Both interval endpoints move linearly on every axis. Intersect the
        // time intervals (including all nine edge pairs) to reject corner misses.
        let mut enter = f32::NEG_INFINITY;
        let mut exit = f32::INFINITY;
        let mut enter_n = Vec3::ZERO;
        let mut shallow = f32::INFINITY;
        let mut separation_n = Vec3::ZERO;
        let offset = self.center - other.center;
        for n in self.axes(other) {
            let dist = offset.dot(n);
            let r = self.radius(n) + other.radius(n);
            let depth = r - dist.abs();
            let speed = movement.dot(n);
            if depth < shallow {
                shallow = depth;
                separation_n = if dist < 0.0 || (dist == 0.0 && speed > 0.0) {
                    -n
                } else {
                    n
                };
            }
            if speed.abs() < 1e-9 {
                // Separated or merely grazing a parallel face: no opposing
                // impulse. In particular a coplanar platform seam isn't a wall.
                if depth <= 1e-7 {
                    return None;
                }
                continue;
            }
            let t0 = (-r - dist) / speed;
            let t1 = (r - dist) / speed;
            let start = t0.min(t1);
            if start > enter {
                enter = start;
                enter_n = if speed > 0.0 { -n } else { n };
            }
            exit = exit.min(t0.max(t1));
            if enter > exit || exit < 0.0 || enter > 1.0 {
                return None;
            }
        }
        if !shallow.is_finite() {
            return None;
        }
        if shallow >= 0.0 {
            if shallow <= 1e-7 && movement.dot(separation_n) >= 0.0 {
                return None;
            }
            return Some(Hit {
                at: 0.0,
                push: shallow,
                normal: separation_n,
            });
        }
        if !(0.0..=1.0).contains(&enter) || exit <= enter {
            return None;
        }
        Some(Hit {
            at: enter,
            push: 0.0,
            normal: enter_n,
        })
    }

    fn ground(self, height: f32, delta: Vec3) -> Option<Hit> {
        let gap = self.center.y - self.extent().y - height;
        if gap < 0.0 {
            Some(Hit {
                at: 0.0,
                push: -gap,
                normal: Vec3::Y,
            })
        } else if delta.y < 0.0 && gap <= -delta.y {
            Some(Hit {
                at: gap / -delta.y,
                push: 0.0,
                normal: Vec3::Y,
            })
        } else {
            None
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Hit {
    pub(super) at: f32,
    pub(super) push: f32,
    pub(super) normal: Vec3,
}

#[derive(Debug, Clone)]
pub(super) struct SolidSet {
    shapes: Vec<(u64, SceneBox)>,
    scratch: Vec<(u64, SceneBox)>,
    tree: Bvh,
}

impl SolidSet {
    pub(super) fn new() -> Self {
        Self {
            shapes: Vec::new(),
            scratch: Vec::new(),
            tree: Bvh::empty(),
        }
    }

    pub(super) fn prepare(&mut self, shapes: impl Iterator<Item = (u64, SceneBox)>) {
        self.scratch.clear();
        self.scratch.extend(shapes);
        if self.scratch == self.shapes {
            return;
        }
        std::mem::swap(&mut self.shapes, &mut self.scratch);
        let proxies: Vec<_> = self
            .shapes
            .iter()
            .enumerate()
            .map(|(i, (_, b))| {
                BvhItem::new(
                    i as u32,
                    BvhAabb::from_center_half_extents(b.center, b.extent()),
                )
            })
            .collect();
        self.tree = Bvh::build(&proxies);
    }

    fn nearby(
        &self,
        shape: SceneBox,
        motion: Vec3,
        pad: f32,
        scratch: &mut Vec<u32>,
        mut visit: impl FnMut(u64, SceneBox),
    ) {
        if self.shapes.is_empty() {
            return;
        }
        let ext = shape.extent() + Vec3::splat(pad);
        let end = shape.center + motion;
        let query = BvhAabb::new(shape.center.min(end) - ext, shape.center.max(end) + ext);
        scratch.clear();
        self.tree.query_aabb(&query, scratch);
        for &idx in scratch.iter() {
            let (id, other) = self.shapes[idx as usize];
            visit(id, other);
        }
    }

    pub(super) fn first_hit(
        &self,
        shape: SceneBox,
        motion: Vec3,
        ground_y: f32,
        use_solids: bool,
        scratch: &mut Vec<u32>,
    ) -> Option<Hit> {
        let mut first = shape.ground(ground_y, motion).map(|h| (h, 0));
        if use_solids {
            self.nearby(shape, motion, SKIN, scratch, |id, other| {
                let Some(hit) = shape.sweep(other, motion) else {
                    return;
                };
                if first.is_none_or(|(h, key)| {
                    hit.at < h.at
                        || (hit.at == h.at
                            && (hit.push > h.push || (hit.push == h.push && id < key)))
                }) {
                    first = Some((hit, id));
                }
            });
        }
        first.map(|(hit, _)| hit)
    }

    pub(super) fn touches(
        &self,
        shape: SceneBox,
        ground_y: f32,
        band: f32,
        scratch: &mut Vec<u32>,
        mut visit: impl FnMut(Option<u64>, Hit),
    ) {
        let depth = ground_y - (shape.center.y - shape.extent().y);
        if depth >= -band {
            visit(
                None,
                Hit {
                    at: 0.0,
                    push: depth,
                    normal: Vec3::Y,
                },
            );
        }
        self.nearby(shape, Vec3::ZERO, band, scratch, |id, other| {
            if let Some(hit) = shape.touch(other, band) {
                visit(Some(id), hit);
            }
        });
    }

    pub(super) fn move_body(
        &self,
        mut shape: SceneBox,
        vel: &mut Vec3,
        dt: f32,
        ground_y: f32,
        use_solids: bool,
        candidates: &mut Vec<u32>,
    ) -> Vec3 {
        let start = shape.center;
        let mut time = dt;
        let mut supported = false;
        for _ in 0..MAX_CONTACTS {
            let motion = *vel * time;
            let Some(hit) = self.first_hit(shape, motion, ground_y, use_solids, candidates) else {
                shape.center += motion;
                break;
            };
            shape.center += motion * hit.at + hit.normal * (hit.push + SKIN);
            let inward = vel.dot(hit.normal);
            if inward < 0.0 {
                *vel -= hit.normal * inward;
            }
            supported |= hit.normal.y > 0.7 && inward <= 0.0;
            time *= 1.0 - hit.at;
            if time <= 0.0 {
                break;
            }
            // If all iterations are used, do not advance the unchecked remainder.
        }
        if supported {
            // Previous implicit-plane damping at 60 Hz, independent of Play frame rate.
            *vel *= 0.9_f32.powf(dt * 60.0);
        }
        shape.center - start
    }
}
