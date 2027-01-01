//! Simplification across hard edges. Faces that only touch by position count as connected, and
//! every corner moves to an original vertex with a similar normal on its side of a texture seam.
use std::collections::HashMap;

use glam::{Vec2, Vec3};

use crate::{
    gltf_import::ImportedMesh,
    mesh_simplify::{Quadric, extract_unique_edges},
};

/// Contraction rounds of one call. Every round handles edges that do not influence each other.
const ROUNDS: usize = 24;
/// Deviation of a loose piece as a fraction of its own size. Leaves, bolts and cards keep their
/// shape, because many of them together are visible even if a single one is not.
const PIECE: f32 = 0.1;
/// Smallest cosine between the old and the new normal of a moved corner.
const SAME_SIDE: f32 = 0.9;
/// Smallest cosine between a face and the normals of its corners, unless it was worse before.
const SHADING: f32 = 0.85;
/// Largest distance between the texture coordinates of a corner and its stand-in.
const SAME_CHART: f32 = 0.02;

struct Weld<'a> {
    mesh: &'a ImportedMesh,
    position: Vec<Vec3>,
    quadric: Vec<Quadric>,
    area: Vec<f64>,
    /// Largest squared deviation around every position.
    limit: Vec<f64>,
    /// Triangles as welded positions, and the vertices that they submit.
    faces: Vec<[u32; 3]>,
    corners: Vec<[u32; 3]>,
}

/// Returns at least `target` triangles that stay within `error` of the input, or None if that
/// does not remove anything.
pub(super) fn reduce(
    mesh: &ImportedMesh,
    input: &[u32],
    target: usize,
    error: f32,
) -> Option<Vec<u32>> {
    let before = input.len() / 3;
    if before <= target || error.is_nan() || error <= 0.0 {
        return None;
    }
    let mut weld = Weld::new(mesh, input, error);
    for _ in 0..ROUNDS {
        let excess = weld.faces.len().saturating_sub(target);
        if excess == 0 || !weld.round(excess) {
            break;
        }
    }
    (weld.faces.len() < before).then(|| weld.corners.into_iter().flatten().collect())
}

impl<'a> Weld<'a> {
    fn new(mesh: &'a ImportedMesh, input: &[u32], error: f32) -> Self {
        let mut ids = HashMap::new();
        let mut position = Vec::new();
        let mut faces = Vec::with_capacity(input.len() / 3);
        let mut corners = Vec::with_capacity(input.len() / 3);
        for &corner in input.as_chunks::<3>().0 {
            let face = corner.map(|v| {
                let p = mesh.vertices[v as usize].position;
                // Adding zero joins both signs of zero.
                *ids.entry(p.map(|x| (x + 0.0).to_bits()))
                    .or_insert_with(|| {
                        position.push(Vec3::from(p));
                        position.len() as u32 - 1
                    })
            });
            let [a, b, c] = face;
            if a != b && b != c && c != a {
                faces.push(face);
                corners.push(corner);
            }
        }
        let mut quadric = vec![Quadric::default(); position.len()];
        let mut area = vec![0.0; position.len()];
        let mut edges: HashMap<(u32, u32), (u32, Vec3)> = HashMap::new();
        for face in &faces {
            let [a, b, c] = face.map(|v| position[v as usize]);
            let cross = (b - a).cross(c - a);
            let plane = Quadric::from_triangle_area_weighted(a, b, c);
            for &v in face {
                quadric[v as usize] += plane;
                area[v as usize] += f64::from(cross.length()) * 0.5;
            }
            for (a, b) in [(face[0], face[1]), (face[1], face[2]), (face[2], face[0])] {
                let edge = edges.entry((a.min(b), a.max(b))).or_default();
                *edge = (edge.0 + 1, cross.normalize_or_zero());
            }
        }
        // Planes through open edges keep the outline.
        for ((a, b), (count, normal)) in edges {
            let (pa, pb) = (position[a as usize], position[b as usize]);
            let weight = f64::from(pa.distance_squared(pb));
            if count == 1 && normal != Vec3::ZERO && weight > 0.0 {
                let wall = Quadric::from_boundary_edge(pa, pb, normal, weight);
                for v in [a, b] {
                    quadric[v as usize] += wall;
                }
            }
        }
        let limit = limits(&position, &faces, error);
        Self {
            mesh,
            position,
            quadric,
            area,
            limit,
            faces,
            corners,
        }
    }

    /// One set of independent contractions. False if none is possible.
    fn round(&mut self, excess: usize) -> bool {
        let n = self.position.len();
        let mut start = vec![0u32; n + 1];
        for &v in self.faces.iter().flatten() {
            start[v as usize + 1] += 1;
        }
        for i in 0..n {
            start[i + 1] += start[i];
        }
        let mut next = start.clone();
        let mut around = vec![0u32; self.faces.len() * 3];
        for (f, face) in self.faces.iter().enumerate() {
            for &v in face {
                around[next[v as usize] as usize] = f as u32;
                next[v as usize] += 1;
            }
        }
        let fan = |v: u32| &around[start[v as usize] as usize..start[v as usize + 1] as usize];

        let mut candidates = Vec::new();
        for (a, b) in extract_unique_edges(self.faces.as_flattened()) {
            let q = self.quadric[a as usize] + self.quadric[b as usize];
            let area = self.area[a as usize] + self.area[b as usize];
            for (keep, remove) in [(a, b), (b, a)] {
                let cost = q.evaluate_clamped(self.position[keep as usize]);
                if cost <= self.limit[keep as usize] * area {
                    candidates.push((cost, keep, remove));
                }
            }
        }
        candidates.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));

        let mut busy = vec![false; n];
        let mut removed = 0;
        let mut moved: HashMap<(u32, u32), u32> = HashMap::new();
        let mut target: Vec<u32> = (0..n as u32).collect();
        for (_, keep, remove) in candidates {
            if busy[keep as usize] || busy[remove as usize] {
                continue;
            }
            let Some(stand_ins) = self.stand_ins(fan(keep), fan(remove), keep, remove) else {
                continue;
            };
            for &f in fan(keep).iter().chain(fan(remove)) {
                let face = self.faces[f as usize];
                removed += usize::from(face.contains(&keep) && face.contains(&remove));
                for v in face {
                    busy[v as usize] = true;
                }
            }
            moved.extend(stand_ins.into_iter().map(|(from, to)| ((remove, from), to)));
            target[remove as usize] = keep;
            self.quadric[keep as usize] =
                self.quadric[keep as usize] + self.quadric[remove as usize];
            self.area[keep as usize] += self.area[remove as usize];
            // Every removed face is counted once for each end of its edge.
            if removed / 2 >= excess {
                break;
            }
        }
        if removed == 0 {
            return false;
        }
        let mut kept = 0;
        for i in 0..self.faces.len() {
            let (old, corner) = (self.faces[i], self.corners[i]);
            let face = old.map(|v| target[v as usize]);
            let [a, b, c] = face;
            if a == b || b == c || c == a {
                continue;
            }
            self.faces[kept] = face;
            self.corners[kept] = std::array::from_fn(|k| {
                let key = (old[k], corner[k]);
                moved.get(&key).copied().unwrap_or(corner[k])
            });
            kept += 1;
        }
        self.faces.truncate(kept);
        self.corners.truncate(kept);
        true
    }

    /// The vertex at `keep` for every vertex at `remove`, or None if the contraction would flip a
    /// face, bend the shading or tear a texture.
    fn stand_ins(
        &self,
        keep_fan: &[u32],
        remove_fan: &[u32],
        keep: u32,
        remove: u32,
    ) -> Option<Vec<(u32, u32)>> {
        let corner = |f: u32, v: u32| {
            let k = self.faces[f as usize].iter().position(|&x| x == v)?;
            Some(self.corners[f as usize][k])
        };
        let mut found: Vec<(u32, u32)> = Vec::new();
        for &f in remove_fan {
            let face = self.faces[f as usize];
            if face.contains(&keep) {
                continue;
            }
            let normal = |apex: u32| {
                let [a, b, c] = face.map(|v| {
                    let v = if v == remove { apex } else { v };
                    self.position[v as usize]
                });
                (b - a).cross(c - a)
            };
            let (old, new) = (normal(remove), normal(keep));
            if old.dot(new) <= 0.25 * old.length() * new.length() {
                return None;
            }
            let from = corner(f, remove)?;
            if !found.iter().any(|&(v, _)| v == from) {
                // Faces along the edge tell which vertices belong together.
                let along = remove_fan.iter().find_map(|&g| {
                    let pair = (corner(g, remove)?, corner(g, keep)?);
                    (pair.0 == from && self.similar(pair.0, pair.1, f32::INFINITY)).then_some(pair)
                });
                let nearest = || {
                    keep_fan
                        .iter()
                        .filter_map(|&g| corner(g, keep))
                        .filter(|&to| self.similar(from, to, SAME_CHART))
                        .max_by(|&a, &b| {
                            self.agreement(from, a).total_cmp(&self.agreement(from, b))
                        })
                        .map(|to| (from, to))
                };
                found.push(along.or_else(nearest)?);
            }
        }
        remove_fan
            .iter()
            .all(|&f| self.shades_well(f, keep, remove, &found))
            .then_some(found)
    }

    /// Whether a changed face still looks the way its corner normals say. The limit does not
    /// depend on earlier steps, so many small ones cannot add up to a wrong highlight.
    fn shades_well(&self, f: u32, keep: u32, remove: u32, found: &[(u32, u32)]) -> bool {
        let (face, corners) = (self.faces[f as usize], self.corners[f as usize]);
        if face.contains(&keep) {
            return true;
        }
        let facing = |face: [u32; 3], corners: [u32; 3]| {
            let [a, b, c] = face.map(|v| self.position[v as usize]);
            let out = (b - a).cross(c - a).normalize_or_zero();
            corners.map(|v| out.dot(Vec3::from(self.mesh.vertices[v as usize].normal)))
        };
        let before = facing(face, corners);
        let moved = face.map(|v| if v == remove { keep } else { v });
        let stand_in = |v: u32| found.iter().find(|x| x.0 == v).map_or(v, |x| x.1);
        let after = facing(
            moved,
            std::array::from_fn(|k| {
                if face[k] == remove {
                    stand_in(corners[k])
                } else {
                    corners[k]
                }
            }),
        );
        // Some models have inward normals on one side of a thin sheet.
        let side = (before[0] + before[1] + before[2]).signum();
        (0..3).all(|k| after[k] * side >= (before[k] * side).min(SHADING))
    }

    fn agreement(&self, a: u32, b: u32) -> f32 {
        let normal = |v: u32| Vec3::from(self.mesh.vertices[v as usize].normal);
        normal(a).dot(normal(b))
    }

    fn similar(&self, a: u32, b: u32, chart: f32) -> bool {
        let uv = |v: u32| Vec2::from(self.mesh.uvs[v as usize]);
        self.agreement(a, b) >= SAME_SIDE
            && uv(a).distance(uv(b)) <= chart
            && self.mesh.tangents[a as usize][3] == self.mesh.tangents[b as usize][3]
    }
}

/// The allowed squared deviation at every position, which depends on the connected piece.
fn limits(position: &[Vec3], faces: &[[u32; 3]], error: f32) -> Vec<f64> {
    fn root(parent: &mut [u32], mut v: u32) -> u32 {
        while parent[v as usize] != v {
            parent[v as usize] = parent[parent[v as usize] as usize];
            v = parent[v as usize];
        }
        v
    }
    let mut parent: Vec<u32> = (0..position.len() as u32).collect();
    for &[a, b, c] in faces {
        for other in [b, c] {
            let (x, y) = (root(&mut parent, a), root(&mut parent, other));
            parent[x.max(y) as usize] = x.min(y);
        }
    }
    let mut bounds = vec![(Vec3::INFINITY, Vec3::NEG_INFINITY); position.len()];
    for (v, &p) in position.iter().enumerate() {
        let (low, high) = &mut bounds[root(&mut parent, v as u32) as usize];
        (*low, *high) = (low.min(p), high.max(p));
    }
    (0..position.len() as u32)
        .map(|v| {
            let (low, high) = bounds[root(&mut parent, v) as usize];
            f64::from(error.min((high - low).max_element() * PIECE)).powi(2)
        })
        .collect()
}
