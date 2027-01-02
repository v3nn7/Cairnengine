//! Endpoint-only, material-local edge contractions. Keep the original vertex,
//! normal, UV and tangent buffers addressable at every level.
use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
};

use anyhow::{Result, ensure};
use glam::{Mat4, Vec2, Vec3};
use wgpu::util::DeviceExt;

use crate::{
    gltf_import::ImportedMesh,
    mesh_simplify::{QuadricAccumulator, extract_unique_edges},
};

use super::{cluster::Tree, welded};

pub(super) const LEVELS: usize = 3;
/// Largest deviation of the lower levels as a fraction of the model size. Both are about one
/// pixel of a Full HD view at the screen height where the level starts.
const DEVIATION: [f32; LEVELS - 1] = [0.003, 0.01];
/// Each lower level aims for one triangle in this many.
const SHARE: [usize; LEVELS - 1] = [2, 8];

#[derive(Debug)]
pub struct LodRanges {
    parts: Vec<[Range<u32>; LEVELS]>,
    count: usize,
    clusters: BTreeMap<(u32, u32), Tree>,
}

impl LodRanges {
    pub fn level_count(&self) -> usize {
        self.count
    }

    /// True if the worker has produced cluster metadata for at least one LOD.
    pub fn has_clusters(&self) -> bool {
        !self.clusters.is_empty()
    }

    /// The actual opaque indexed draw may use a bounded subset of the alternative
    /// clustered index layout. None retains the full ordinary index range.
    /// The caller must pass the exact view-projection and model transforms and exclude deforming geometry.
    pub fn visible_cluster_ranges(
        &self,
        part: usize,
        level: u8,
        view_proj: Mat4,
        model: Mat4,
    ) -> Option<Vec<Range<u32>>> {
        let r = self.range(part, level)?;
        self.clusters
            .get(&(r.start, r.end))?
            .select(view_proj, model)
    }

    /// Ranges are in u32 indices, with base_vertex = 0, in ImportedMesh.parts order.
    pub fn range(&self, part: usize, level: u8) -> Option<Range<u32>> {
        let i = usize::from(level);
        self.parts.get(part)?.get(..self.count)?.get(i).cloned()
    }
}

#[derive(Debug)]
pub struct IndexLods {
    pub indices: Vec<u32>,
    pub ranges: LodRanges,
}

impl IndexLods {
    /// Run at import / on a worker, never in the draw loop. The original index
    /// buffer remains an exact prefix, including its per-material offsets.
    pub fn cook(mesh: &ImportedMesh) -> Result<Self> {
        ensure!(!mesh.indices.is_empty(), "empty LOD input");
        ensure!(
            mesh.vertices.len() == mesh.uvs.len() && mesh.vertices.len() == mesh.tangents.len(),
            "incomplete vertex streams"
        );
        let mut cursor = 0;
        for part in &mesh.parts {
            let r = &part.indices;
            ensure!(
                r.start == cursor
                    && r.end >= r.start
                    && r.end.is_multiple_of(3)
                    && r.end as usize <= mesh.indices.len(),
                "invalid primitive index ranges"
            );
            cursor = r.end;
        }
        ensure!(cursor as usize == mesh.indices.len(), "unassigned indices");
        let mut indices = mesh.indices.clone();
        let mut parts = Vec::with_capacity(mesh.parts.len());
        let mut count = 1;
        // Unchecked indices must not reach the vertices here, so this takes every vertex.
        let points = || mesh.vertices.iter().map(|v| Vec3::from(v.position));
        let high = points().fold(Vec3::NEG_INFINITY, Vec3::max);
        let low = points().fold(Vec3::INFINITY, Vec3::min);
        let size = (high - low).max_element();
        for part in &mesh.parts {
            let r = part.indices.clone();
            let mut ranges = std::array::from_fn(|_| r.clone());
            let input = &mesh.indices[r.start as usize..r.end as usize];
            let mut primitive = Primitive::new(mesh, input)?;
            let mut last: Option<Vec<u32>> = None;
            for i in 1..LEVELS {
                let goal = (input.len() / 3 / SHARE[i - 1]).max(4);
                let connected = last.is_none() && primitive.reduce();
                // Hard edges and seams stop the exact method early, as on most machines.
                let source = last.as_ref().unwrap_or(&primitive.corners);
                let rest = (source.len() / 3 > goal + goal / 8)
                    .then(|| welded::reduce(mesh, source, goal, size * DEVIATION[i - 1]))
                    .flatten();
                let reduced = connected || rest.is_some();
                last = rest.or(last);
                if !reduced {
                    for j in i..LEVELS {
                        ranges[j] = ranges[i - 1].clone();
                    }
                    break;
                }
                let start = u32::try_from(indices.len())?;
                let corners = last.as_ref().unwrap_or(&primitive.corners);
                let end = start
                    .checked_add(u32::try_from(corners.len())?)
                    .ok_or_else(|| anyhow::anyhow!("LOD index range overflow"))?;
                indices.extend_from_slice(corners);
                ranges[i] = start..end;
                count = count.max(i + 1);
            }
            parts.push(ranges);
        }
        // Original and reduced index ranges remain unchanged, including aliases
        // to an earlier level where simplification could not reduce further.
        let mut clusters = BTreeMap::new();
        // Keep the worker's existing large-model data budget: do not grow the
        // alternative layout outside the import worker's normal size envelope.
        if mesh.indices.len() <= 500_000 {
            for ranges in &parts {
                for r in &ranges[..count] {
                    if r.len() / 3 < super::cluster::MIN_TRIANGLES {
                        continue;
                    }
                    if let std::collections::btree_map::Entry::Vacant(slot) =
                        clusters.entry((r.start, r.end))
                        && let Some(tree) = Tree::append(&mesh.vertices, r.clone(), &mut indices)?
                    {
                        slot.insert(tree);
                    }
                }
            }
        }
        Ok(Self {
            indices,
            ranges: LodRanges {
                parts,
                count,
                clusters,
            },
        })
    }

    /// Replaces the existing single glTF index upload. Keep the returned ranges
    /// in the same cache entry as the wgpu buffer.
    pub fn upload(self, device: &wgpu::Device) -> Result<(wgpu::Buffer, LodRanges)> {
        let contents = bytemuck::cast_slice(&self.indices);
        ensure!(
            contents.len() as u64 <= device.limits().max_buffer_size,
            "LOD buffer exceeds device limit"
        );
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Cairn glTF LOD indices"),
            contents,
            usage: wgpu::BufferUsages::INDEX,
        });
        Ok((buffer, self.ranges))
    }
}

struct Primitive {
    // Indices address geometric chart vertices for adjacency. Corners hold
    // the exact original attribute tuple to submit for each triangle corner.
    representative: Vec<u32>,
    corners: Vec<u32>,
    pinned: Vec<bool>,
    position: Vec<Vec3>,
    uv: Vec<Vec2>,
    indices: Vec<u32>,
    errors: QuadricAccumulator,
}

impl Primitive {
    fn new(mesh: &ImportedMesh, input: &[u32]) -> Result<Self> {
        // Dense local indices keep the scratch space proportional to this part,
        // even for a small primitive near the end of a large combined mesh.
        let mut local = HashMap::new();
        let mut representative = Vec::new();
        let mut pinned = Vec::new();
        let mut position = Vec::new();
        let mut uv = Vec::new();
        let mut indices = Vec::with_capacity(input.len());
        for &v in input {
            let i = v as usize;
            ensure!(i < mesh.vertices.len(), "vertex index out of bounds");
            // glTF can store the same corner separately for every face.
            // Reconstruct connectivity only within a UV chart. Keep every
            // original corner index until that particular corner moves.
            let key = (
                mesh.vertices[i].position.map(f32::to_bits),
                mesh.uvs[i].map(f32::to_bits),
            );
            let id = *local.entry(key).or_insert_with(|| {
                representative.push(v);
                pinned.push(false);
                position.push(Vec3::from(mesh.vertices[i].position));
                uv.push(Vec2::from(mesh.uvs[i]));
                (representative.len() - 1) as u32
            });
            let first = representative[id as usize] as usize;
            if first != i {
                let normal = |k: usize| Vec3::from(mesh.vertices[k].normal);
                let tangent = |k: usize| Vec3::from_slice(&mesh.tangents[k][..3]);
                // Imported normals and explicit tangents are unit vectors.
                // A zero handedness requests the derivative tangent frame.
                let w = mesh.tangents[first][3];
                pinned[id as usize] |= normal(i).dot(normal(first)) < 0.95
                    || w != mesh.tangents[i][3]
                    || (w != 0.0 && tangent(i).dot(tangent(first)) < 0.95);
            }
            indices.push(id);
        }
        ensure!(
            position.iter().all(|v| v.is_finite()) && uv.iter().all(|v| v.is_finite()),
            "non-finite LOD geometry"
        );
        let errors = QuadricAccumulator::from_mesh_area_weighted(&position, &indices);
        Ok(Self {
            representative,
            corners: input.to_vec(),
            pinned,
            position,
            uv,
            indices,
            errors,
        })
    }

    fn reduce(&mut self) -> bool {
        let original = self.indices.len() / 3;
        let target = original.div_ceil(2).max(4);
        // One contraction removes two faces. Bound rounds even on irregular
        // topology where very few independent contractions remain.
        for _ in 0..6 {
            let budget = (self.indices.len() / 3).saturating_sub(target) / 2;
            if budget == 0 || !self.contract_round(budget) {
                break;
            }
        }
        self.indices.len() / 3 < original
    }

    fn contract_round(&mut self, budget: usize) -> bool {
        let n = self.position.len();
        let mut rings = vec![Vec::new(); n];
        for &[a, b, c] in self.indices.as_chunks::<3>().0 {
            rings[a as usize].push([b, c]);
            rings[b as usize].push([c, a]);
            rings[c as usize].push([a, b]);
        }
        let movable: Vec<_> = rings
            .iter()
            .enumerate()
            .map(|(i, ring)| !self.pinned[i] && closed_fan(i as u32, ring))
            .collect();
        if !movable.iter().any(|v| *v) {
            return false;
        }
        let mut candidates = Vec::new();
        for (a, b) in extract_unique_edges(&self.indices) {
            if !movable[a as usize] || !movable[b as usize] {
                continue;
            }
            // Restrict the existing accumulated QEM to the two *actual*
            // vertices so no new attribute tuples or texture seams are needed.
            let q = self.errors.quadric(a).unwrap() + self.errors.quadric(b).unwrap();
            let pa = self.position[a as usize];
            let pb = self.position[b as usize];
            let ca = q.evaluate_clamped(pa);
            let cb = q.evaluate_clamped(pb);
            let (keep, remove) = if ca <= cb { (a, b) } else { (b, a) };
            candidates.push((ca.min(cb), pa.distance_squared(pb), keep, remove));
        }
        candidates.sort_unstable_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then(a.1.total_cmp(&b.1))
                .then(a.2.cmp(&b.2))
                .then(a.3.cmp(&b.3))
        });

        let mut blocked = vec![false; n];
        let mut remap: Vec<_> = (0..n as u32).collect();
        let mut accepted = 0;
        for (_, _, keep, remove) in candidates {
            if blocked[keep as usize] || blocked[remove as usize] {
                continue;
            }
            let from = &rings[remove as usize];
            let into = &rings[keep as usize];
            if !self.legal(remove, keep, from, into) {
                continue;
            }
            // No later edit can touch a changed triangle within this round.
            for &[v, _] in from.iter().chain(into) {
                blocked[v as usize] = true;
            }
            remap[remove as usize] = keep;
            self.errors.merge_vertices(keep, remove);
            accepted += 1;
            if accepted == budget {
                break;
            }
        }
        if accepted == 0 {
            return false;
        }
        let mut out = 0;
        for i in (0..self.indices.len()).step_by(3) {
            let tri = [self.indices[i], self.indices[i + 1], self.indices[i + 2]];
            let mapped = tri.map(|v| remap[v as usize]);
            let [a, b, c] = mapped;
            if mapped != tri && (a == b || b == c || c == a) {
                continue;
            }
            for j in 0..3 {
                self.corners[out] = if mapped[j] == tri[j] {
                    self.corners[i + j]
                } else {
                    self.representative[mapped[j] as usize]
                };
                self.indices[out] = mapped[j];
                out += 1;
            }
        }
        self.indices.truncate(out);
        self.corners.truncate(out);
        true
    }

    fn legal(&self, remove: u32, keep: u32, src: &[[u32; 2]], dst: &[[u32; 2]]) -> bool {
        // The edge link must contain exactly its two opposite vertices.
        let shared = src
            .iter()
            .filter(|[v, _]| dst.iter().any(|[w, _]| v == w))
            .count();
        if shared != 2 {
            return false;
        }
        for &[a, b] in src {
            if a == keep || b == keep {
                continue;
            }
            // Prevent coincident faces (e.g. collapsing a tetrahedron).
            if dst.contains(&[b, a]) || dst.contains(&[a, b]) {
                return false;
            }
            let normal = |id: u32| {
                let p = self.position[id as usize];
                (self.position[a as usize] - p).cross(self.position[b as usize] - p)
            };
            let alignment = normal(keep).dot(normal(remove));
            if !alignment.is_finite() || alignment <= 0.0 {
                return false;
            }
            let uv_area = |id: u32| {
                let p = self.uv[id as usize];
                (self.uv[a as usize] - p).perp_dot(self.uv[b as usize] - p)
            };
            let before = uv_area(remove);
            let after = uv_area(keep);
            if !before.is_finite() || !after.is_finite() || (before != 0.0 && before * after <= 0.0)
            {
                return false;
            }
        }
        true
    }
}

/// Opposite directed edges of the incident triangles must form a single
/// simple cycle. Freeze open boundaries, split seams, non-manifold vertices
/// and exceptionally high-valence poles (also bounds the local checks).
fn closed_fan(vertex: u32, ring: &[[u32; 2]]) -> bool {
    if !(3..=32).contains(&ring.len()) || ring.iter().any(|edge| edge.contains(&vertex)) {
        return false;
    }
    let first = ring[0][0];
    let mut current = first;
    for step in 1..=ring.len() {
        let Some(&[_, next]) = ring.iter().find(|e| e[0] == current) else {
            return false;
        };
        if next == first {
            return step == ring.len();
        }
        current = next;
    }
    false
}
