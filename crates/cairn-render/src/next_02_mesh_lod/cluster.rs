//! Spatial cluster index ranges over the existing static glTF index LODs.
//! No new vertices, changed winding, simplification, or material crossings.
//! The regular index ranges are preserved verbatim as the bounded fallback.
use crate::mesh::Vertex;
use anyhow::{Result, ensure};
use glam::{Mat4, Vec3};
use std::ops::Range;

/// Small primitives are already efficient as one indexed draw.
pub(super) const MIN_TRIANGLES: usize = 1024;
const LEAF_TRIANGLES: usize = 128;
const MAX_TRIANGLES: usize = 500_000 / 3;
const MAX_VISITS: usize = 256;
const MAX_RANGES: usize = 8;
#[derive(Debug, Clone)]
struct Triangle {
    indices: [u32; 3],
    min: Vec3,
    max: Vec3,
    centroid: Vec3,
    ordinal: usize,
}
#[derive(Debug)]
struct Node {
    min: Vec3,
    max: Vec3,
    indices: Range<u32>,
    // Preorder. Left subtree starts at this node + 1 and right starts at this index.
    right: Option<usize>,
}
#[derive(Debug)]
pub(super) struct Tree {
    nodes: Vec<Node>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Visibility {
    Outside,
    Partial,
    Inside,
}

impl Tree {
    /// Append a separate, clustered layout. All slices keep their exact source
    /// vertex indices. Caller groups by material and passes one LOD at a time.
    pub(super) fn append(
        vertices: &[Vertex],
        source: Range<u32>,
        out: &mut Vec<u32>,
    ) -> Result<Option<Self>> {
        let input = &out[source.start as usize..source.end as usize];
        let count = input.len() / 3;
        if !(MIN_TRIANGLES..=MAX_TRIANGLES).contains(&count) {
            return Ok(None);
        }
        ensure!(
            out.len() + input.len() <= u32::MAX as usize,
            "cluster index range overflow"
        );
        let mut triangles = Vec::with_capacity(count);
        for (ordinal, &indices) in input.as_chunks::<3>().0.iter().enumerate() {
            let [a, b, c] = indices.map(|i| Vec3::from(vertices[i as usize].position));
            ensure!(
                a.is_finite() && b.is_finite() && c.is_finite(),
                "non-finite cluster geometry"
            );
            // Divide each term before addition, so finite inputs do not overflow.
            let center = a * (1. / 3.) + b * (1. / 3.) + c * (1. / 3.);
            ensure!(center.is_finite(), "cluster centroid overflow");
            triangles.push(Triangle {
                indices,
                min: a.min(b).min(c),
                max: a.max(b).max(c),
                centroid: center,
                ordinal,
            });
        }
        let mut tree = Self { nodes: Vec::new() };
        tree.append_node(&mut triangles, out);
        Ok(Some(tree))
    }

    fn append_node(&mut self, triangles: &mut [Triangle], out: &mut Vec<u32>) {
        let first = &triangles[0];
        let mut lo = first.min;
        let mut hi = first.max;
        let mut clo = first.centroid;
        let mut chi = first.centroid;
        for t in triangles.iter().skip(1) {
            lo = lo.min(t.min);
            hi = hi.max(t.max);
            clo = clo.min(t.centroid);
            chi = chi.max(t.centroid);
        }
        let node = self.nodes.len();
        self.nodes.push(Node {
            min: lo,
            max: hi,
            indices: out.len() as u32..0,
            right: None,
        });
        if triangles.len() <= LEAF_TRIANGLES {
            triangles.sort_unstable_by_key(|t| t.ordinal);
            for t in triangles {
                out.extend_from_slice(&t.indices);
            }
        } else {
            // Deterministic median on the widest spatial axis. The tie-breaker
            // keeps equal centroids deterministic; balanced splits bound depth.
            let span = chi - clo;
            let axis = if span.x >= span.y && span.x >= span.z {
                0
            } else if span.y >= span.z {
                1
            } else {
                2
            };
            let m = triangles.len() / 2;
            triangles.select_nth_unstable_by(m, |a, b| {
                a.centroid[axis]
                    .total_cmp(&b.centroid[axis])
                    .then(a.ordinal.cmp(&b.ordinal))
            });
            let (left, right) = triangles.split_at_mut(m);
            self.append_node(left, out);
            self.nodes[node].right = Some(self.nodes.len());
            self.append_node(right, out);
        }
        self.nodes[node].indices.end = out.len() as u32;
    }

    /// Return zero or more visible clustered ranges. None keeps the original
    /// range (camera invalid, traversal/draw budget exceeded, mostly visible).
    /// Uses the exact view-projection and model matrices of the draw, including jitter.
    /// No test ever drops partially intersecting triangles.
    pub(super) fn select(&self, view_proj: Mat4, model: Mat4) -> Option<Vec<Range<u32>>> {
        let planes = clip_planes(view_proj, model)?;
        let mut stack = vec![0];
        let mut output: Vec<Range<u32>> = Vec::new();
        let mut visits = 0;
        while let Some(i) = stack.pop() {
            visits += 1;
            if visits > MAX_VISITS {
                return None;
            }
            let n = &self.nodes[i];
            let visibility = classify(n, &planes);
            if visibility == Visibility::Outside {
                continue;
            }
            if visibility == Visibility::Partial
                && let Some(right) = n.right
            {
                stack.push(right);
                stack.push(i + 1);
                continue;
            }
            if let Some(last) = output.last_mut()
                && last.end == n.indices.start
            {
                last.end = n.indices.end;
            } else {
                if output.len() == MAX_RANGES {
                    return None;
                }
                output.push(n.indices.clone());
            }
        }
        let total = self.nodes[0].indices.len();
        let drawn: usize = output.iter().map(|r| r.len()).sum();
        // Keep one regular draw when the additional submission cost is unlikely
        // to be justified. Entirely outside is still a valid empty result.
        (drawn <= total * 3 / 4).then_some(output)
    }
}

// Plane coefficients in local coordinates plus an absolute coefficient bound
// for floating-point roundoff (including opposing large terms). Keep the
// camera and model separate rather than trusting a pre-multiplied f32 matrix.
struct ClipPlane {
    value: [f64; 4],
    magnitude: [f64; 4],
}

fn clip_planes(view_proj: Mat4, model: Mat4) -> Option<[ClipPlane; 6]> {
    if !view_proj.is_finite() || !model.is_finite() {
        return None;
    }
    let v = std::array::from_fn::<_, 4, _>(|i| view_proj.row(i).to_array().map(f64::from));
    let m = model.to_cols_array_2d().map(|col| col.map(f64::from));
    Some(
        [
            (3, Some((0, 1.))),
            (3, Some((0, -1.))),
            (3, Some((1, 1.))),
            (3, Some((1, -1.))),
            (2, None),
            (3, Some((2, -1.))),
        ]
        .map(|(a, b)| {
            let mut value = [0.; 4];
            let mut magnitude = [0.; 4];
            for i in 0..4 {
                for j in 0..4 {
                    let x = v[a][j] * m[i][j];
                    let y = b.map_or(0., |(b, sign)| sign * v[b][j] * m[i][j]);
                    value[i] += x + y;
                    magnitude[i] += x.abs() + y.abs();
                }
            }
            ClipPlane { value, magnitude }
        }),
    )
}

fn classify(node: &Node, planes: &[ClipPlane; 6]) -> Visibility {
    let mut inside = true;
    for p in planes {
        let mut lo = p.value[3];
        let mut hi = lo;
        let mut magnitude = p.magnitude[3];
        for axis in 0..3 {
            let lower = f64::from(node.min[axis]);
            let upper = f64::from(node.max[axis]);
            let a = p.value[axis] * lower;
            let b = p.value[axis] * upper;
            lo += a.min(b);
            hi += a.max(b);
            magnitude += p.magnitude[axis] * lower.abs().max(upper.abs());
        }
        // Bounds include error from both transforms and the clip comparison.
        let eps = 1.0e-5 * (1. + magnitude);
        if hi < -eps {
            return Visibility::Outside;
        }
        inside &= lo >= eps;
    }
    if inside {
        Visibility::Inside
    } else {
        Visibility::Partial
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    fn triangle_grid() -> (Vec<Vertex>, Vec<u32>) {
        // Two separate triangle fields with the original input interleaved.
        // One field outside ±1 clip coordinates, one fully inside.
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for i in 0..1024 {
            for x in [0., 100.] {
                let base = vertices.len() as u32;
                let y = (i % 64) as f32 * 0.01 - 0.32;
                let z = 0.1 + (i / 64) as f32 * 0.02;
                for p in [[x, y, z], [x + 0.001, y, z], [x, y + 0.01, z]] {
                    vertices.push(Vertex {
                        position: p,
                        normal: [0., 0., 1.],
                    });
                }
                indices.extend([base, base + 1, base + 2]);
            }
        }
        (vertices, indices)
    }
    fn multiset(indices: &[u32]) -> BTreeMap<[u32; 3], usize> {
        let mut out = BTreeMap::new();
        for t in indices.as_chunks::<3>().0 {
            *out.entry(*t).or_default() += 1;
        }
        out
    }
    #[test]
    fn exact_triangle_inventories_and_deterministic_layout() {
        let (vertices, indices) = triangle_grid();
        let mut out = indices.clone();
        let tree = Tree::append(&vertices, 0..indices.len() as u32, &mut out)
            .unwrap()
            .unwrap();
        assert_eq!(&out[..indices.len()], &indices);
        assert_eq!(multiset(&out[indices.len()..]), multiset(&indices));
        assert!(
            tree.nodes
                .iter()
                .filter(|n| n.right.is_none())
                .all(|n| n.indices.len() <= LEAF_TRIANGLES * 3)
        );
        let mut replica = indices.clone();
        Tree::append(&vertices, 0..indices.len() as u32, &mut replica).unwrap();
        assert_eq!(replica, out);
        let visible = tree.select(Mat4::IDENTITY, Mat4::IDENTITY).unwrap();
        let mut visible_idx = Vec::new();
        for r in visible {
            visible_idx.extend_from_slice(&out[r.start as usize..r.end as usize]);
        }
        assert_eq!(visible_idx.len(), indices.len() / 2);
        // Every visible triangle (and no outside triangle) survived on the
        // synthetic split scene. Original ordering was deliberately interleaved.
        let expected: Vec<_> = indices
            .as_chunks::<6>()
            .0
            .iter()
            .flat_map(|t| t[..3].iter().copied())
            .collect();
        assert_eq!(multiset(&visible_idx), multiset(&expected));
    }
    #[test]
    fn perspective_subsets_never_omit_a_potentially_visible_triangle() {
        let (vertices, source) = triangle_grid();
        let mut out = source.clone();
        let tree = Tree::append(&vertices, 0..source.len() as u32, &mut out)
            .unwrap()
            .unwrap();
        let mut used = 0;
        // Independent homogeneous clipping oracle including negative scale,
        // varying perspective, rotation, and translation of the instances.
        for n in 0..24 {
            let vp = Mat4::perspective_rh(0.65 + n as f32 * 0.035, 1.5, 0.01, 100.);
            let model = Mat4::from_translation(Vec3::new(n as f32 * 0.015 - 0.15, 0., -3.))
                * Mat4::from_rotation_y((n as f32 - 12.) * 0.03)
                * Mat4::from_scale(Vec3::new(if n % 2 == 0 { 1. } else { -1. }, 1.5, 0.8));
            let Some(ranges) = tree.select(vp, model) else {
                continue;
            };
            used += 1;
            let selected: std::collections::BTreeSet<_> = ranges
                .iter()
                .flat_map(|r| {
                    out[r.start as usize..r.end as usize]
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .copied()
                })
                .collect();
            for tri in source.as_chunks::<3>().0 {
                let clips = tri.map(|i| {
                    vp * (model * glam::Vec3::from(vertices[i as usize].position).extend(1.))
                });
                let rejected = (0..6).any(|plane| {
                    clips.iter().all(|c| {
                        let distance = match plane {
                            0 => c.w + c.x,
                            1 => c.w - c.x,
                            2 => c.w + c.y,
                            3 => c.w - c.y,
                            4 => c.z,
                            _ => c.w - c.z,
                        };
                        distance < -0.0001
                    })
                });
                if !rejected {
                    assert!(
                        selected.contains(tri),
                        "potentially visible triangle missing: {tri:?}"
                    );
                }
            }
        }
        assert!(used > 0);
    }
    #[test]
    fn conservative_clip_near_and_invalid_matrix_fallback() {
        let (vertices, mut indices) = triangle_grid();
        let tree = Tree::append(&vertices, 0..indices.len() as u32, &mut indices)
            .unwrap()
            .unwrap();
        assert_eq!(
            tree.select(Mat4::IDENTITY, Mat4::from_translation(Vec3::splat(500.))),
            Some(vec![])
        );
        let all = Mat4::from_scale(Vec3::splat(0.001));
        assert!(tree.select(all, Mat4::IDENTITY).is_none());
        let near = Mat4::from_translation(Vec3::new(0., 0., -0.1));
        assert!(tree.select(near, Mat4::IDENTITY).is_some());
        assert!(
            tree.select(
                Mat4::IDENTITY,
                Mat4::from_translation(Vec3::splat(f32::NAN))
            )
            .is_none()
        );
    }
}
