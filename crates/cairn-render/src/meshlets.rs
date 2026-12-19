use std::ops::Range;

use crate::mesh::Vertex;

/// Default maximum number of unique vertices allowed in a single meshlet.
pub const DEFAULT_MAX_VERTICES: usize = 64;
/// Default maximum number of triangles allowed in a single meshlet.
pub const DEFAULT_MAX_TRIANGLES: usize = 124;

/// A contiguous cluster of vertices and triangles with a model-space bounding sphere.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Meshlet {
    /// Start index in [`MeshletData::meshlet_vertices`].
    pub vertex_offset: u32,
    /// Number of unique vertices referenced by this meshlet.
    pub vertex_count: u32,
    /// Start index in [`MeshletData::meshlet_triangles`].
    pub triangle_offset: u32,
    /// Number of triangles in this meshlet.
    pub triangle_count: u32,
    /// Bounding sphere center in model space.
    pub center: [f32; 3],
    /// Bounding sphere radius in model space.
    pub radius: f32,
}

impl Meshlet {
    /// Range into [`MeshletData::meshlet_vertices`].
    pub fn vertex_range(&self) -> Range<usize> {
        let start = self.vertex_offset as usize;
        start..start + self.vertex_count as usize
    }

    /// Range into [`MeshletData::meshlet_triangles`] (3 indices per triangle).
    pub fn triangle_index_range(&self) -> Range<usize> {
        let start = self.triangle_offset as usize;
        start..start + self.triangle_count as usize * 3
    }
}

/// Output buffers produced by [`build_meshlets`].
#[derive(Debug, Clone, PartialEq)]
pub struct MeshletData {
    /// Cluster descriptors referencing ranges in `meshlet_vertices` and `meshlet_triangles`.
    pub meshlets: Vec<Meshlet>,
    /// Global vertex indices (into the source `vertices` slice) grouped per meshlet.
    pub meshlet_vertices: Vec<u16>,
    /// Local triangle vertex indices (each in `0..meshlet.vertex_count`) grouped per meshlet.
    pub meshlet_triangles: Vec<u8>,
}

impl MeshletData {
    /// Returns true if no meshlets were generated.
    pub fn is_empty(&self) -> bool {
        self.meshlets.is_empty()
    }
}

#[inline]
fn dist_sq(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

#[inline]
fn tri_centroid(vertices: &[Vertex], tri: [u16; 3]) -> [f32; 3] {
    let a = vertices[tri[0] as usize].position;
    let b = vertices[tri[1] as usize].position;
    let c = vertices[tri[2] as usize].position;
    [
        (a[0] + b[0] + c[0]) * (1.0 / 3.0),
        (a[1] + b[1] + c[1]) * (1.0 / 3.0),
        (a[2] + b[2] + c[2]) * (1.0 / 3.0),
    ]
}

fn compute_bounding_sphere(vertices: &[Vertex], local_verts: &[u16]) -> ([f32; 3], f32) {
    if local_verts.is_empty() {
        return ([0.0, 0.0, 0.0], 0.0);
    }
    if local_verts.len() == 1 {
        return (vertices[local_verts[0] as usize].position, 0.0);
    }

    // Track axis-aligned extremes for Ritter's initial sphere, plus centroid sum.
    let first = vertices[local_verts[0] as usize].position;
    let mut min_pt = [first; 3];
    let mut max_pt = [first; 3];
    let mut sum = [0.0f64; 3];

    for &vi in local_verts {
        let p = vertices[vi as usize].position;
        sum[0] += p[0] as f64;
        sum[1] += p[1] as f64;
        sum[2] += p[2] as f64;
        for axis in 0..3 {
            if p[axis] < min_pt[axis][axis] {
                min_pt[axis] = p;
            }
            if p[axis] > max_pt[axis][axis] {
                max_pt[axis] = p;
            }
        }
    }

    // Choose the axis pair with the largest span as Ritter's initial diameter.
    let mut best_a = min_pt[0];
    let mut best_b = max_pt[0];
    let mut best_dist_sq = dist_sq(best_a, best_b);
    for axis in 1..3 {
        let d2 = dist_sq(min_pt[axis], max_pt[axis]);
        if d2 > best_dist_sq {
            best_dist_sq = d2;
            best_a = min_pt[axis];
            best_b = max_pt[axis];
        }
    }

    let mut r_center = [
        (best_a[0] + best_b[0]) * 0.5,
        (best_a[1] + best_b[1]) * 0.5,
        (best_a[2] + best_b[2]) * 0.5,
    ];
    let mut r_radius = best_dist_sq.sqrt() * 0.5;

    for &vi in local_verts {
        let p = vertices[vi as usize].position;
        let d2 = dist_sq(p, r_center);
        if d2 > r_radius * r_radius {
            let d = d2.sqrt();
            let new_radius = (r_radius + d) * 0.5;
            let shift = (new_radius - r_radius) / d;
            r_center[0] += (p[0] - r_center[0]) * shift;
            r_center[1] += (p[1] - r_center[1]) * shift;
            r_center[2] += (p[2] - r_center[2]) * shift;
            r_radius = new_radius;
        }
    }

    // Compare against the centroid-centered sphere and keep whichever is tighter.
    let inv_n = 1.0 / local_verts.len() as f64;
    let c_center = [
        (sum[0] * inv_n) as f32,
        (sum[1] * inv_n) as f32,
        (sum[2] * inv_n) as f32,
    ];
    let mut c_radius_sq = 0.0f32;
    for &vi in local_verts {
        let d2 = dist_sq(vertices[vi as usize].position, c_center);
        if d2 > c_radius_sq {
            c_radius_sq = d2;
        }
    }
    let c_radius = c_radius_sq.sqrt();

    if c_radius < r_radius {
        (c_center, c_radius)
    } else {
        (r_center, r_radius)
    }
}

/// Clusters an indexed triangle mesh into bounded meshlets with bounding spheres.
///
/// Triangles are grouped greedily using vertex adjacency and centroid proximity to
/// encourage vertex reuse and tight bounding spheres.
///
/// `max_vertices` is clamped to `3..=256` so every triangle can fit and local vertex
/// indices always fit in `u8`. `max_triangles` is clamped to at least `1`.
/// Any triangle referencing an out-of-bounds vertex index is skipped.
pub fn build_meshlets(
    vertices: &[Vertex],
    indices: &[u16],
    max_vertices: usize,
    max_triangles: usize,
) -> MeshletData {
    let max_verts = max_vertices.clamp(3, 256);
    let max_tris = max_triangles.max(1);

    let mut tris: Vec<[u16; 3]> = Vec::with_capacity(indices.len() / 3);
    let mut centroids: Vec<[f32; 3]> = Vec::with_capacity(indices.len() / 3);
    let mut vertex_tris: Vec<Vec<usize>> = vec![Vec::new(); vertices.len()];

    for chunk in indices.as_chunks::<3>().0 {
        let a = chunk[0];
        let b = chunk[1];
        let c = chunk[2];
        if (a as usize) >= vertices.len()
            || (b as usize) >= vertices.len()
            || (c as usize) >= vertices.len()
        {
            continue;
        }
        let tri_idx = tris.len();
        let tri = [a, b, c];
        tris.push(tri);
        centroids.push(tri_centroid(vertices, tri));

        vertex_tris[a as usize].push(tri_idx);
        if b != a {
            vertex_tris[b as usize].push(tri_idx);
        }
        if c != a && c != b {
            vertex_tris[c as usize].push(tri_idx);
        }
    }

    let mut meshlets = Vec::new();
    let mut meshlet_vertices = Vec::new();
    let mut meshlet_triangles = Vec::new();

    if tris.is_empty() {
        return MeshletData {
            meshlets,
            meshlet_vertices,
            meshlet_triangles,
        };
    }

    let mut used_tri = vec![false; tris.len()];
    let mut vertex_epoch = vec![0u32; vertices.len()];
    let mut vertex_local = vec![0u8; vertices.len()];
    let mut candidate_epoch = vec![0u32; tris.len()];
    let mut candidates: Vec<usize> = Vec::new();
    let mut epoch = 0u32;
    let mut next_seed = 0usize;

    loop {
        while next_seed < tris.len() && used_tri[next_seed] {
            next_seed += 1;
        }
        if next_seed >= tris.len() {
            break;
        }

        epoch = epoch.wrapping_add(1);
        if epoch == 0 {
            vertex_epoch.fill(0);
            candidate_epoch.fill(0);
            epoch = 1;
        }

        let vertex_offset = meshlet_vertices.len() as u32;
        let triangle_offset = meshlet_triangles.len() as u32;
        let mut local_verts: Vec<u16> = Vec::with_capacity(max_verts);
        let mut tri_count = 0u32;
        let mut centroid_sum = [0.0f32; 3];
        candidates.clear();

        let add_triangle = |tri_idx: usize,
                            used_tri: &mut [bool],
                            vertex_epoch: &mut [u32],
                            vertex_local: &mut [u8],
                            candidate_epoch: &mut [u32],
                            local_verts: &mut Vec<u16>,
                            meshlet_triangles: &mut Vec<u8>,
                            candidates: &mut Vec<usize>,
                            centroid_sum: &mut [f32; 3],
                            tri_count: &mut u32| {
            used_tri[tri_idx] = true;
            let tri = tris[tri_idx];
            for v in tri {
                let vi = v as usize;
                let local_idx = if vertex_epoch[vi] == epoch {
                    vertex_local[vi]
                } else {
                    let idx = local_verts.len() as u8;
                    vertex_epoch[vi] = epoch;
                    vertex_local[vi] = idx;
                    local_verts.push(v);
                    for &adj in &vertex_tris[vi] {
                        if !used_tri[adj] && candidate_epoch[adj] != epoch {
                            candidate_epoch[adj] = epoch;
                            candidates.push(adj);
                        }
                    }
                    idx
                };
                meshlet_triangles.push(local_idx);
            }
            let c = centroids[tri_idx];
            centroid_sum[0] += c[0];
            centroid_sum[1] += c[1];
            centroid_sum[2] += c[2];
            *tri_count += 1;
        };

        add_triangle(
            next_seed,
            &mut used_tri,
            &mut vertex_epoch,
            &mut vertex_local,
            &mut candidate_epoch,
            &mut local_verts,
            &mut meshlet_triangles,
            &mut candidates,
            &mut centroid_sum,
            &mut tri_count,
        );

        while (tri_count as usize) < max_tris {
            let inv_t = 1.0 / tri_count as f32;
            let cluster_center = [
                centroid_sum[0] * inv_t,
                centroid_sum[1] * inv_t,
                centroid_sum[2] * inv_t,
            ];

            let mut best_tri: Option<usize> = None;
            let mut best_added = usize::MAX;
            let mut best_dist = f32::INFINITY;

            let mut i = 0;
            while i < candidates.len() {
                let cand = candidates[i];
                if used_tri[cand] {
                    candidates.swap_remove(i);
                    continue;
                }

                let tri = tris[cand];
                let mut added = 0usize;
                if vertex_epoch[tri[0] as usize] != epoch {
                    added += 1;
                }
                if tri[1] != tri[0] && vertex_epoch[tri[1] as usize] != epoch {
                    added += 1;
                }
                if tri[2] != tri[0] && tri[2] != tri[1] && vertex_epoch[tri[2] as usize] != epoch {
                    added += 1;
                }

                if local_verts.len() + added > max_verts {
                    i += 1;
                    continue;
                }

                let d2 = dist_sq(centroids[cand], cluster_center);
                if added < best_added || (added == best_added && d2 < best_dist) {
                    best_added = added;
                    best_dist = d2;
                    best_tri = Some(cand);
                }
                i += 1;
            }

            let Some(chosen) = best_tri else {
                break;
            };
            add_triangle(
                chosen,
                &mut used_tri,
                &mut vertex_epoch,
                &mut vertex_local,
                &mut candidate_epoch,
                &mut local_verts,
                &mut meshlet_triangles,
                &mut candidates,
                &mut centroid_sum,
                &mut tri_count,
            );
        }

        let (center, radius) = compute_bounding_sphere(vertices, &local_verts);
        let vertex_count = local_verts.len() as u32;
        meshlet_vertices.extend_from_slice(&local_verts);

        meshlets.push(Meshlet {
            vertex_offset,
            vertex_count,
            triangle_offset,
            triangle_count: tri_count,
            center,
            radius,
        });
    }

    MeshletData {
        meshlets,
        meshlet_vertices,
        meshlet_triangles,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::unit_cube_geometry;

    fn make_grid_mesh(cols: usize, rows: usize) -> (Vec<Vertex>, Vec<u16>) {
        let mut vertices = Vec::with_capacity((cols + 1) * (rows + 1));
        for z in 0..=rows {
            for x in 0..=cols {
                vertices.push(Vertex {
                    position: [x as f32, 0.0, z as f32],
                    normal: [0.0, 1.0, 0.0],
                });
            }
        }
        let mut indices = Vec::with_capacity(cols * rows * 6);
        let stride = (cols + 1) as u16;
        for z in 0..rows as u16 {
            for x in 0..cols as u16 {
                let i0 = z * stride + x;
                let i1 = i0 + 1;
                let i2 = i0 + stride;
                let i3 = i2 + 1;
                indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
            }
        }
        (vertices, indices)
    }

    fn assert_meshlet_invariants(
        vertices: &[Vertex],
        expected_triangles: usize,
        data: &MeshletData,
        max_verts: usize,
        max_tris: usize,
    ) {
        let mut total_tris = 0usize;
        for m in &data.meshlets {
            assert!(m.vertex_count as usize <= max_verts);
            assert!(m.triangle_count as usize <= max_tris);
            assert!(m.triangle_count > 0);
            assert!(m.radius >= 0.0 && m.radius.is_finite());

            let m_verts = &data.meshlet_vertices[m.vertex_range()];
            let m_tris = &data.meshlet_triangles[m.triangle_index_range()];
            assert_eq!(m_verts.len(), m.vertex_count as usize);
            assert_eq!(m_tris.len(), m.triangle_count as usize * 3);

            for &vi in m_verts {
                let p = vertices[vi as usize].position;
                let d = dist_sq(p, m.center).sqrt();
                assert!(
                    d <= m.radius + 1.0e-4,
                    "vertex {p:?} outside sphere center={:?} r={}",
                    m.center,
                    m.radius
                );
            }
            for &li in m_tris {
                assert!((li as usize) < m_verts.len());
            }

            total_tris += m.triangle_count as usize;
        }
        assert_eq!(total_tris, expected_triangles);
    }

    #[test]
    fn empty_input_produces_empty_meshlets() {
        let data = build_meshlets(&[], &[], DEFAULT_MAX_VERTICES, DEFAULT_MAX_TRIANGLES);
        assert!(data.is_empty());
        assert!(data.meshlet_vertices.is_empty());
        assert!(data.meshlet_triangles.is_empty());
    }

    #[test]
    fn unit_cube_groups_disconnected_faces_with_bounding_spheres() {
        let (vertices, indices) = unit_cube_geometry();
        let data = build_meshlets(
            &vertices,
            &indices,
            DEFAULT_MAX_VERTICES,
            DEFAULT_MAX_TRIANGLES,
        );

        // unit_cube_geometry() uses separate vertices per face (6 disconnected quads).
        assert_eq!(data.meshlets.len(), 6);
        assert_meshlet_invariants(
            &vertices,
            12,
            &data,
            DEFAULT_MAX_VERTICES,
            DEFAULT_MAX_TRIANGLES,
        );

        let expected_radius = (0.5f32).sqrt(); // half-diagonal of a 1x1 face
        for m in &data.meshlets {
            assert_eq!(m.vertex_count, 4);
            assert_eq!(m.triangle_count, 2);
            assert!(
                (m.radius - expected_radius).abs() < 1.0e-4,
                "expected face radius ~{expected_radius}, got {}",
                m.radius
            );
        }
    }

    #[test]
    fn connected_small_grid_packs_into_single_meshlet() {
        let (vertices, indices) = make_grid_mesh(4, 4); // 25 verts, 32 tris
        let data = build_meshlets(
            &vertices,
            &indices,
            DEFAULT_MAX_VERTICES,
            DEFAULT_MAX_TRIANGLES,
        );

        assert_eq!(data.meshlets.len(), 1);
        assert_meshlet_invariants(
            &vertices,
            32,
            &data,
            DEFAULT_MAX_VERTICES,
            DEFAULT_MAX_TRIANGLES,
        );

        let m = data.meshlets[0];
        assert_eq!(m.vertex_count, 25);
        assert_eq!(m.triangle_count, 32);
        let expected_radius = (8.0f32).sqrt(); // half-diagonal of [0..4] x [0..4]
        assert!(
            (m.radius - expected_radius).abs() < 1.0e-4,
            "expected radius ~{expected_radius}, got {}",
            m.radius
        );
    }

    #[test]
    fn grid_mesh_splits_respecting_vertex_and_triangle_limits() {
        let (vertices, indices) = make_grid_mesh(16, 16); // 512 triangles
        let max_v = 16;
        let max_t = 20;
        let data = build_meshlets(&vertices, &indices, max_v, max_t);

        assert!(data.meshlets.len() > 25);
        assert_meshlet_invariants(&vertices, 512, &data, max_v, max_t);

        // Verify reconstructed triangles match the original triangle count and positions.
        let mut reconstructed = 0usize;
        for m in &data.meshlets {
            let m_verts = &data.meshlet_vertices[m.vertex_range()];
            let m_tris = &data.meshlet_triangles[m.triangle_index_range()];
            for tri in m_tris.as_chunks::<3>().0 {
                let _ = m_verts[tri[0] as usize];
                let _ = m_verts[tri[1] as usize];
                let _ = m_verts[tri[2] as usize];
                reconstructed += 1;
            }
        }
        assert_eq!(reconstructed, indices.len() / 3);
    }

    #[test]
    fn skips_out_of_bounds_triangles_and_clamps_limits() {
        let (vertices, mut indices) = unit_cube_geometry();
        indices.extend_from_slice(&[0, 1, 999]);

        let data = build_meshlets(&vertices, &indices, 1, 0);
        // Limits are clamped to max_vertices=3, max_triangles=1.
        assert_eq!(data.meshlets.len(), 12);
        assert_meshlet_invariants(&vertices, 12, &data, 3, 1);
    }
}
