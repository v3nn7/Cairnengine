use std::collections::HashMap;

use crate::mesh::Vertex;

/// Summary metrics produced by [`MeshLod`] optimization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeshLodReport {
    pub original_vertices: usize,
    pub welded_vertices: usize,
    pub original_triangles: usize,
    pub output_triangles: usize,
    pub degenerate_triangles_removed: usize,
}

impl MeshLodReport {
    pub fn vertices_removed(&self) -> usize {
        self.original_vertices.saturating_sub(self.welded_vertices)
    }

    pub fn triangles_removed(&self) -> usize {
        self.original_triangles
            .saturating_sub(self.output_triangles)
    }

    pub fn vertex_savings_ratio(&self) -> f32 {
        if self.original_vertices == 0 {
            return 0.0;
        }
        self.vertices_removed() as f32 / self.original_vertices as f32
    }
}

/// Optimized indexed mesh with welded vertices and degenerate triangles stripped.
#[derive(Debug, Clone)]
pub struct MeshLod {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u16>,
    pub report: MeshLodReport,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct CellKey {
    x: i64,
    y: i64,
    z: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ExactVertexKey {
    pos: [u32; 3],
    normal: Option<[u32; 3]>,
}

fn canonical_bits(v: f32) -> u32 {
    if v == 0.0 {
        0.0f32.to_bits()
    } else {
        v.to_bits()
    }
}

fn cell_coord(value: f32, inv_eps: f32) -> i64 {
    (value * inv_eps).floor() as i64
}

fn dist_sq(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

fn normalize_or_fallback(v: [f32; 3], fallback: [f32; 3]) -> [f32; 3] {
    let len_sq = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    if len_sq > 1.0e-12 && len_sq.is_finite() {
        let inv_len = len_sq.sqrt().recip();
        [v[0] * inv_len, v[1] * inv_len, v[2] * inv_len]
    } else {
        fallback
    }
}

impl MeshLod {
    /// Welds coincident vertices whose positions **and** normals are within `epsilon`,
    /// preserving hard edges while deduplicating identical vertices and stripping
    /// degenerate triangles.
    pub fn optimize(vertices: &[Vertex], indices: &[u16], epsilon: f32) -> Self {
        Self::build(vertices, indices, epsilon, true)
    }

    /// Welds coincident vertices whose positions are within `epsilon` regardless of normal,
    /// averaging normals of welded vertices and stripping degenerate triangles.
    pub fn weld_positions(vertices: &[Vertex], indices: &[u16], epsilon: f32) -> Self {
        Self::build(vertices, indices, epsilon, false)
    }

    fn build(vertices: &[Vertex], indices: &[u16], epsilon: f32, match_normals: bool) -> Self {
        let eps = if epsilon.is_finite() && epsilon > 0.0 {
            epsilon
        } else {
            0.0
        };
        let eps_sq = eps * eps;

        let mut welded_vertices: Vec<Vertex> = Vec::new();
        let mut normal_accum: Vec<[f32; 3]> = Vec::new();
        let mut remap: Vec<u16> = Vec::with_capacity(vertices.len());

        if eps == 0.0 {
            let mut exact_map: HashMap<ExactVertexKey, u16> = HashMap::new();
            for v in vertices {
                let key = ExactVertexKey {
                    pos: [
                        canonical_bits(v.position[0]),
                        canonical_bits(v.position[1]),
                        canonical_bits(v.position[2]),
                    ],
                    normal: match_normals.then(|| {
                        [
                            canonical_bits(v.normal[0]),
                            canonical_bits(v.normal[1]),
                            canonical_bits(v.normal[2]),
                        ]
                    }),
                };
                if let Some(&existing) = exact_map.get(&key) {
                    if !match_normals {
                        let acc = &mut normal_accum[existing as usize];
                        acc[0] += v.normal[0];
                        acc[1] += v.normal[1];
                        acc[2] += v.normal[2];
                    }
                    remap.push(existing);
                } else {
                    let idx = u16::try_from(welded_vertices.len())
                        .expect("welded vertex count exceeds u16::MAX");
                    exact_map.insert(key, idx);
                    welded_vertices.push(*v);
                    normal_accum.push(v.normal);
                    remap.push(idx);
                }
            }
        } else {
            let inv_eps = eps.recip();
            let mut grid: HashMap<CellKey, Vec<u16>> = HashMap::new();

            for v in vertices {
                let cell = CellKey {
                    x: cell_coord(v.position[0], inv_eps),
                    y: cell_coord(v.position[1], inv_eps),
                    z: cell_coord(v.position[2], inv_eps),
                };

                let mut found: Option<u16> = None;
                'search: for dx in -1..=1 {
                    for dy in -1..=1 {
                        for dz in -1..=1 {
                            let neighbor = CellKey {
                                x: cell.x + dx,
                                y: cell.y + dy,
                                z: cell.z + dz,
                            };
                            let Some(bucket) = grid.get(&neighbor) else {
                                continue;
                            };
                            for &candidate_idx in bucket {
                                let candidate = &welded_vertices[candidate_idx as usize];
                                if dist_sq(v.position, candidate.position) <= eps_sq
                                    && (!match_normals
                                        || dist_sq(v.normal, candidate.normal) <= eps_sq)
                                {
                                    found = Some(candidate_idx);
                                    break 'search;
                                }
                            }
                        }
                    }
                }

                if let Some(existing) = found {
                    if !match_normals {
                        let acc = &mut normal_accum[existing as usize];
                        acc[0] += v.normal[0];
                        acc[1] += v.normal[1];
                        acc[2] += v.normal[2];
                    }
                    remap.push(existing);
                } else {
                    let idx = u16::try_from(welded_vertices.len())
                        .expect("welded vertex count exceeds u16::MAX");
                    grid.entry(cell).or_default().push(idx);
                    welded_vertices.push(*v);
                    normal_accum.push(v.normal);
                    remap.push(idx);
                }
            }
        }

        if !match_normals {
            for (vertex, acc) in welded_vertices.iter_mut().zip(normal_accum.iter()) {
                vertex.normal = normalize_or_fallback(*acc, vertex.normal);
            }
        }

        let original_triangles = indices.len() / 3;
        let mut out_indices = Vec::with_capacity(indices.len());
        let mut degenerate_triangles_removed = 0usize;

        for tri in indices.as_chunks::<3>().0 {
            let (Some(&a), Some(&b), Some(&c)) = (
                remap.get(tri[0] as usize),
                remap.get(tri[1] as usize),
                remap.get(tri[2] as usize),
            ) else {
                degenerate_triangles_removed += 1;
                continue;
            };

            if a == b || b == c || c == a {
                degenerate_triangles_removed += 1;
                continue;
            }
            out_indices.extend_from_slice(&[a, b, c]);
        }

        let output_triangles = out_indices.len() / 3;
        let report = MeshLodReport {
            original_vertices: vertices.len(),
            welded_vertices: welded_vertices.len(),
            original_triangles,
            output_triangles,
            degenerate_triangles_removed,
        };

        Self {
            vertices: welded_vertices,
            indices: out_indices,
            report,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::unit_cube_geometry;

    fn v(pos: [f32; 3], normal: [f32; 3]) -> Vertex {
        Vertex {
            position: pos,
            normal,
        }
    }

    #[test]
    fn optimize_deduplicates_coincident_vertices_within_epsilon() {
        let vertices = vec![
            v([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            v([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            v([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
            // Nearly identical to vertex 0 within epsilon
            v([1.0e-5, 0.0, -1.0e-5], [0.0, 1.0, 0.0]),
            v([1.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
            v([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ];
        let indices = vec![0, 1, 2, 3, 4, 5];

        let lod = MeshLod::optimize(&vertices, &indices, 1.0e-4);

        assert_eq!(lod.vertices.len(), 4);
        assert_eq!(lod.indices.len(), 6);
        assert_eq!(lod.report.original_vertices, 6);
        assert_eq!(lod.report.welded_vertices, 4);
        assert_eq!(lod.report.vertices_removed(), 2);
        assert_eq!(lod.report.original_triangles, 2);
        assert_eq!(lod.report.output_triangles, 2);
        assert_eq!(lod.report.degenerate_triangles_removed, 0);
        assert!((lod.report.vertex_savings_ratio() - (2.0 / 6.0)).abs() < 1.0e-6);
    }

    #[test]
    fn optimize_preserves_hard_edges_on_unit_cube() {
        let (vertices, indices) = unit_cube_geometry();
        let lod = MeshLod::optimize(&vertices, &indices, 1.0e-4);

        assert_eq!(lod.vertices.len(), 24);
        assert_eq!(lod.report.output_triangles, 12);
        assert_eq!(lod.report.vertices_removed(), 0);
    }

    #[test]
    fn weld_positions_collapses_unit_cube_to_eight_corners() {
        let (vertices, indices) = unit_cube_geometry();
        let lod = MeshLod::weld_positions(&vertices, &indices, 1.0e-4);

        assert_eq!(lod.vertices.len(), 8);
        assert_eq!(lod.report.original_vertices, 24);
        assert_eq!(lod.report.vertices_removed(), 16);
        assert_eq!(lod.report.output_triangles, 12);
        assert_eq!(lod.report.degenerate_triangles_removed, 0);
        for vertex in &lod.vertices {
            let len = (vertex.normal[0] * vertex.normal[0]
                + vertex.normal[1] * vertex.normal[1]
                + vertex.normal[2] * vertex.normal[2])
                .sqrt();
            assert!(
                (len - 1.0).abs() < 1.0e-5,
                "expected unit normal, got {len}"
            );
        }
    }

    #[test]
    fn strips_degenerate_triangles_after_welding() {
        let vertices = vec![
            v([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            v([0.001, 0.0, 0.0], [0.0, 1.0, 0.0]),
            v([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            v([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        ];
        // First triangle collapses to (0, 0, 2) once vertices 0 and 1 weld.
        let indices = vec![0, 1, 2, 0, 2, 3];

        let lod = MeshLod::optimize(&vertices, &indices, 0.01);

        assert_eq!(lod.vertices.len(), 3);
        assert_eq!(lod.report.original_triangles, 2);
        assert_eq!(lod.report.output_triangles, 1);
        assert_eq!(lod.report.degenerate_triangles_removed, 1);
        assert_eq!(lod.report.triangles_removed(), 1);
    }

    #[test]
    fn exact_zero_epsilon_handles_empty_and_negative_zero() {
        let empty = MeshLod::optimize(&[], &[], 0.0);
        assert_eq!(empty.report.vertex_savings_ratio(), 0.0);
        assert!(empty.indices.is_empty());

        let vertices = vec![
            v([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            v([-0.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            v([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            v([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        ];
        let indices = vec![1, 2, 3];
        let lod = MeshLod::optimize(&vertices, &indices, 0.0);
        assert_eq!(lod.vertices.len(), 3);
        assert_eq!(lod.report.output_triangles, 1);
    }
}
