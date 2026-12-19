use std::collections::{HashSet, VecDeque};
use std::fmt;

use crate::mesh::Vertex;

/// Default post-transform LRU vertex cache size used for Forsyth-style sanity metrics.
pub const DEFAULT_VERTEX_CACHE_SIZE: usize = 32;

/// Axis-aligned bounding box in model space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl Aabb {
    /// Center point of the bounding box.
    pub fn center(&self) -> [f32; 3] {
        [
            0.5 * (self.min[0] + self.max[0]),
            0.5 * (self.min[1] + self.max[1]),
            0.5 * (self.min[2] + self.max[2]),
        ]
    }

    /// Full extents (`max - min`) along each axis.
    pub fn extents(&self) -> [f32; 3] {
        [
            self.max[0] - self.min[0],
            self.max[1] - self.min[1],
            self.max[2] - self.min[2],
        ]
    }

    /// Half extents (`0.5 * (max - min)`) along each axis.
    pub fn half_extents(&self) -> [f32; 3] {
        [
            0.5 * (self.max[0] - self.min[0]),
            0.5 * (self.max[1] - self.min[1]),
            0.5 * (self.max[2] - self.min[2]),
        ]
    }

    /// Returns `true` if `point` lies inside or on the boundary of this box.
    pub fn contains(&self, point: [f32; 3]) -> bool {
        (0..3).all(|axis| point[axis] >= self.min[axis] && point[axis] <= self.max[axis])
    }
}

/// Bounding sphere in model space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoundingSphere {
    pub center: [f32; 3],
    pub radius: f32,
}

impl BoundingSphere {
    /// Returns `true` if `point` lies within `self.radius + epsilon` of `self.center`.
    pub fn contains(&self, point: [f32; 3], epsilon: f32) -> bool {
        let max_r = self.radius + epsilon.max(0.0);
        dist_sq(self.center, point) <= max_r * max_r
    }
}

/// Index-buffer sanity and Forsyth-style post-transform vertex cache report.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IndexValidationReport {
    /// Number of complete index triplets (`indices.len() / 3`).
    pub triangle_count: usize,
    /// Number of indices referencing a vertex `>= vertex_count`.
    pub out_of_bounds_indices: usize,
    /// Remainder indices not forming a complete triangle (`indices.len() % 3`).
    pub trailing_indices: usize,
    /// Triangles with at least two identical indices (zero-area by topology).
    pub degenerate_triangles: usize,
    /// Post-transform LRU vertex cache misses across in-bounds indices.
    pub cache_misses: usize,
    /// Number of unique in-bounds vertices referenced by the index buffer.
    pub unique_referenced_vertices: usize,
    /// Average Cache Miss Ratio (`cache_misses / triangle_count`).
    pub acmr: f32,
    /// Average Transform-to-Vertex Ratio (`cache_misses / unique_referenced_vertices`).
    pub atvr: f32,
}

impl IndexValidationReport {
    /// Returns `true` when there are no out-of-bounds or trailing indices.
    pub fn is_valid(&self) -> bool {
        self.out_of_bounds_indices == 0 && self.trailing_indices == 0
    }
}

/// Error returned by [`MeshCooker::cook`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CookError {
    /// Vertex slice is empty.
    EmptyVertices,
    /// A vertex contains a `NaN` or infinite position/normal component.
    NonFiniteVertex { index: usize },
    /// Index buffer length is not a multiple of 3.
    TrailingIndices { count: usize },
    /// An index references a vertex outside `0..vertex_count`.
    IndexOutOfBounds {
        index_pos: usize,
        value: u16,
        vertex_count: usize,
    },
}

impl fmt::Display for CookError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyVertices => write!(f, "mesh has no vertices"),
            Self::NonFiniteVertex { index } => {
                write!(f, "vertex {index} contains non-finite coordinates")
            }
            Self::TrailingIndices { count } => {
                write!(
                    f,
                    "index buffer has {count} trailing indices (not a multiple of 3)"
                )
            }
            Self::IndexOutOfBounds {
                index_pos,
                value,
                vertex_count,
            } => write!(
                f,
                "index at position {index_pos} has value {value}, out of bounds for {vertex_count} vertices"
            ),
        }
    }
}

impl std::error::Error for CookError {}

/// Cooked mesh data with precomputed spatial bounds and index validation metrics.
#[derive(Debug, Clone)]
pub struct CookedMesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u16>,
    pub aabb: Aabb,
    pub bounding_sphere: BoundingSphere,
    pub validation: IndexValidationReport,
}

/// Computes spatial bounds (AABB + Ritter bounding sphere) and performs
/// Forsyth-style index sanity validation on [`Vertex`] + `u16` index buffers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeshCooker {
    cache_size: usize,
}

impl Default for MeshCooker {
    fn default() -> Self {
        Self::new()
    }
}

impl MeshCooker {
    /// Creates a cooker using [`DEFAULT_VERTEX_CACHE_SIZE`].
    pub fn new() -> Self {
        Self {
            cache_size: DEFAULT_VERTEX_CACHE_SIZE,
        }
    }

    /// Creates a cooker with a custom simulated LRU vertex cache size.
    pub fn with_cache_size(cache_size: usize) -> Self {
        Self {
            cache_size: cache_size.max(1),
        }
    }

    /// Configured simulated LRU vertex cache size.
    pub fn cache_size(&self) -> usize {
        self.cache_size
    }

    /// Computes the axis-aligned bounding box of `vertices`, or `None` if empty.
    pub fn compute_aabb(vertices: &[Vertex]) -> Option<Aabb> {
        let first = vertices.first()?.position;
        let mut min = first;
        let mut max = first;
        for v in &vertices[1..] {
            let p = v.position;
            for axis in 0..3 {
                if p[axis] < min[axis] {
                    min[axis] = p[axis];
                }
                if p[axis] > max[axis] {
                    max[axis] = p[axis];
                }
            }
        }
        Some(Aabb { min, max })
    }

    /// Computes a bounding sphere enclosing all `vertices` using Ritter's algorithm,
    /// or `None` if empty.
    pub fn compute_bounding_sphere(vertices: &[Vertex]) -> Option<BoundingSphere> {
        let first = vertices.first()?.position;
        if vertices.len() == 1 {
            return Some(BoundingSphere {
                center: first,
                radius: 0.0,
            });
        }

        // Find axis-aligned extreme vertices to seed the initial diameter.
        let mut min_pt = [first; 3];
        let mut max_pt = [first; 3];
        for v in &vertices[1..] {
            let p = v.position;
            for axis in 0..3 {
                if p[axis] < min_pt[axis][axis] {
                    min_pt[axis] = p;
                }
                if p[axis] > max_pt[axis][axis] {
                    max_pt[axis] = p;
                }
            }
        }

        let mut best_a = min_pt[0];
        let mut best_b = max_pt[0];
        let mut best_dist_sq = dist_sq(best_a, best_b);
        for axis in 1..3 {
            let d_sq = dist_sq(min_pt[axis], max_pt[axis]);
            if d_sq > best_dist_sq {
                best_dist_sq = d_sq;
                best_a = min_pt[axis];
                best_b = max_pt[axis];
            }
        }

        let mut center = [
            0.5 * (best_a[0] + best_b[0]),
            0.5 * (best_a[1] + best_b[1]),
            0.5 * (best_a[2] + best_b[2]),
        ];
        let mut radius = 0.5 * best_dist_sq.sqrt();

        // Grow sphere to enclose any vertex outside the initial ball.
        for v in vertices {
            let p = v.position;
            let d_sq = dist_sq(center, p);
            if d_sq > radius * radius {
                let d = d_sq.sqrt();
                let new_radius = 0.5 * (radius + d);
                let shift = (new_radius - radius) / d;
                center = [
                    center[0] + (p[0] - center[0]) * shift,
                    center[1] + (p[1] - center[1]) * shift,
                    center[2] + (p[2] - center[2]) * shift,
                ];
                radius = new_radius;
            }
        }

        Some(BoundingSphere { center, radius })
    }

    /// Performs Forsyth-style index sanity validation and simulates an LRU
    /// post-transform vertex cache to compute `acmr` and `atvr`.
    pub fn validate_indices(&self, vertex_count: usize, indices: &[u16]) -> IndexValidationReport {
        let triangle_count = indices.len() / 3;
        let trailing_indices = indices.len() % 3;

        let mut out_of_bounds_indices = 0usize;
        let mut degenerate_triangles = 0usize;
        let mut cache_misses = 0usize;
        let mut unique_vertices = HashSet::new();
        let mut cache: VecDeque<u16> = VecDeque::with_capacity(self.cache_size);

        for tri in indices.as_chunks::<3>().0 {
            let a = tri[0];
            let b = tri[1];
            let c = tri[2];
            if a == b || b == c || a == c {
                degenerate_triangles += 1;
            }
            for &idx in tri {
                if (idx as usize) >= vertex_count {
                    out_of_bounds_indices += 1;
                    continue;
                }
                unique_vertices.insert(idx);
                if let Some(pos) = cache.iter().position(|&cached| cached == idx) {
                    // Promote hit vertex to most-recently-used position.
                    cache.remove(pos);
                    cache.push_front(idx);
                } else {
                    cache_misses += 1;
                    if cache.len() >= self.cache_size {
                        cache.pop_back();
                    }
                    cache.push_front(idx);
                }
            }
        }

        for &idx in &indices[triangle_count * 3..] {
            if (idx as usize) >= vertex_count {
                out_of_bounds_indices += 1;
            }
        }

        let unique_referenced_vertices = unique_vertices.len();
        let acmr = if triangle_count > 0 {
            cache_misses as f32 / triangle_count as f32
        } else {
            0.0
        };
        let atvr = if unique_referenced_vertices > 0 {
            cache_misses as f32 / unique_referenced_vertices as f32
        } else {
            0.0
        };

        IndexValidationReport {
            triangle_count,
            out_of_bounds_indices,
            trailing_indices,
            degenerate_triangles,
            cache_misses,
            unique_referenced_vertices,
            acmr,
            atvr,
        }
    }

    /// Validates `vertices` and `indices`, computes bounds, and returns a [`CookedMesh`].
    pub fn cook(&self, vertices: &[Vertex], indices: &[u16]) -> Result<CookedMesh, CookError> {
        if vertices.is_empty() {
            return Err(CookError::EmptyVertices);
        }

        for (i, v) in vertices.iter().enumerate() {
            if !v.position.iter().all(|c| c.is_finite()) || !v.normal.iter().all(|c| c.is_finite())
            {
                return Err(CookError::NonFiniteVertex { index: i });
            }
        }

        let trailing = indices.len() % 3;
        if trailing != 0 {
            return Err(CookError::TrailingIndices { count: trailing });
        }

        let vertex_count = vertices.len();
        for (pos, &value) in indices.iter().enumerate() {
            if (value as usize) >= vertex_count {
                return Err(CookError::IndexOutOfBounds {
                    index_pos: pos,
                    value,
                    vertex_count,
                });
            }
        }

        let aabb = Self::compute_aabb(vertices).expect("non-empty vertices checked above");
        let bounding_sphere =
            Self::compute_bounding_sphere(vertices).expect("non-empty vertices checked above");
        let validation = self.validate_indices(vertex_count, indices);

        Ok(CookedMesh {
            vertices: vertices.to_vec(),
            indices: indices.to_vec(),
            aabb,
            bounding_sphere,
            validation,
        })
    }
}

#[inline]
fn dist_sq(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::unit_cube_geometry;

    fn vertex(pos: [f32; 3]) -> Vertex {
        Vertex {
            position: pos,
            normal: [0.0, 1.0, 0.0],
        }
    }

    #[test]
    fn unit_cube_cook_computes_bounds_and_validation() {
        let (verts, indices) = unit_cube_geometry();
        let cooker = MeshCooker::new();
        let cooked = cooker
            .cook(&verts, &indices)
            .expect("unit cube should cook");

        assert_eq!(cooked.aabb.min, [-0.5, -0.5, -0.5]);
        assert_eq!(cooked.aabb.max, [0.5, 0.5, 0.5]);
        assert_eq!(cooked.aabb.center(), [0.0, 0.0, 0.0]);
        assert_eq!(cooked.aabb.extents(), [1.0, 1.0, 1.0]);

        let min_enclosing_radius = (0.75f32).sqrt();
        assert!(cooked.bounding_sphere.radius >= min_enclosing_radius - 1.0e-4);
        assert!(cooked.bounding_sphere.radius <= 1.1);
        for v in &cooked.vertices {
            assert!(cooked.aabb.contains(v.position));
            assert!(cooked.bounding_sphere.contains(v.position, 1.0e-4));
        }

        assert!(cooked.validation.is_valid());
        assert_eq!(cooked.validation.triangle_count, 12);
        assert_eq!(cooked.validation.degenerate_triangles, 0);
        assert_eq!(cooked.validation.unique_referenced_vertices, 24);
        assert_eq!(cooked.validation.cache_misses, 24);
        assert!((cooked.validation.atvr - 1.0).abs() < 1.0e-5);
        assert!((cooked.validation.acmr - 2.0).abs() < 1.0e-5);
    }

    #[test]
    fn bounding_sphere_encloses_offset_point_cloud() {
        let verts = vec![
            vertex([10.0, -2.0, 3.0]),
            vertex([14.0, -2.0, 3.0]),
            vertex([12.0, 5.0, 3.0]),
            vertex([12.0, -1.0, 9.0]),
            vertex([11.0, 0.0, 1.0]),
        ];
        let sphere = MeshCooker::compute_bounding_sphere(&verts).unwrap();
        for v in &verts {
            assert!(
                sphere.contains(v.position, 1.0e-4),
                "sphere {:?} failed to contain {:?}",
                sphere,
                v.position
            );
        }
    }

    #[test]
    fn single_vertex_bounds() {
        let verts = vec![vertex([1.5, -2.5, 3.5])];
        let aabb = MeshCooker::compute_aabb(&verts).unwrap();
        assert_eq!(aabb.min, [1.5, -2.5, 3.5]);
        assert_eq!(aabb.max, [1.5, -2.5, 3.5]);

        let sphere = MeshCooker::compute_bounding_sphere(&verts).unwrap();
        assert_eq!(sphere.center, [1.5, -2.5, 3.5]);
        assert_eq!(sphere.radius, 0.0);
    }

    #[test]
    fn validate_indices_detects_trailing_oob_and_degenerate() {
        let cooker = MeshCooker::with_cache_size(4);
        // Tri 0: valid (0, 1, 2)
        // Tri 1: degenerate (1, 1, 2)
        // Tri 2: out-of-bounds (0, 9, 2)
        // Trailing: (0,)
        let indices = [0, 1, 2, 1, 1, 2, 0, 9, 2, 0];
        let report = cooker.validate_indices(4, &indices);

        assert!(!report.is_valid());
        assert_eq!(report.triangle_count, 3);
        assert_eq!(report.trailing_indices, 1);
        assert_eq!(report.out_of_bounds_indices, 1);
        assert_eq!(report.degenerate_triangles, 1);
        assert_eq!(report.unique_referenced_vertices, 3);
        assert_eq!(report.cache_misses, 3);
    }

    #[test]
    fn cook_rejects_invalid_inputs() {
        let cooker = MeshCooker::new();
        let valid_verts = vec![
            vertex([0.0, 0.0, 0.0]),
            vertex([1.0, 0.0, 0.0]),
            vertex([0.0, 1.0, 0.0]),
        ];

        assert_eq!(cooker.cook(&[], &[]).unwrap_err(), CookError::EmptyVertices);

        let mut nan_verts = valid_verts.clone();
        nan_verts[1].position[0] = f32::NAN;
        assert_eq!(
            cooker.cook(&nan_verts, &[0, 1, 2]).unwrap_err(),
            CookError::NonFiniteVertex { index: 1 }
        );

        assert_eq!(
            cooker.cook(&valid_verts, &[0, 1]).unwrap_err(),
            CookError::TrailingIndices { count: 2 }
        );

        assert_eq!(
            cooker.cook(&valid_verts, &[0, 1, 5]).unwrap_err(),
            CookError::IndexOutOfBounds {
                index_pos: 2,
                value: 5,
                vertex_count: 3,
            }
        );
    }
}
