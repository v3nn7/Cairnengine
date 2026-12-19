//! Converts simplified glTF primitive data into GPU-ready interleaved meshes.
//!
//! Takes raw primitive attributes (positions, optional normals, UVs, tangents,
//! and triangle indices), validates integrity, computes missing smooth normals
//! and orthogonalized MikkTSpace-style tangents, merges primitives into a
//! single vertex/index buffer, and produces bounding volumes and [`DrawRange`]
//! metadata ready for upload.

use std::fmt;

use glam::{Vec2, Vec3, Vec4};
use serde::{Deserialize, Serialize};

/// glTF primitive topology constant for indexed or non-indexed triangle lists.
pub const GLTF_MODE_TRIANGLES: u32 = 4;

/// Size in bytes of a single interleaved [`GpuVertex`].
///
/// Layout (little-endian `f32` values):
/// - `position`: offset `0`, 12 bytes (`[f32; 3]`)
/// - `normal`: offset `12`, 12 bytes (`[f32; 3]`)
/// - `uv`: offset `24`, 8 bytes (`[f32; 2]`)
/// - `tangent`: offset `32`, 16 bytes (`[f32; 4]`)
pub const GPU_VERTEX_STRIDE_BYTES: usize = 48;

const EPSILON_SQ: f32 = 1e-12;
const DEFAULT_NORMAL: Vec3 = Vec3::Y;

/// Errors returned while validating or building glTF mesh primitives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GltfMeshBuildError {
    /// No primitives were supplied to [`build_gltf_mesh`].
    EmptyPrimitiveList,
    /// A primitive contained zero vertex positions.
    EmptyPositions { primitive_index: usize },
    /// A primitive topology mode other than [`GLTF_MODE_TRIANGLES`] was given.
    UnsupportedMode { primitive_index: usize, mode: u32 },
    /// An optional attribute slice length did not match `positions.len()`.
    AttributeLengthMismatch {
        primitive_index: usize,
        attribute: &'static str,
        expected: usize,
        actual: usize,
    },
    /// A non-finite (`NaN` or `inf`) float was encountered in vertex data.
    NonFiniteAttribute {
        primitive_index: usize,
        attribute: &'static str,
        vertex_index: usize,
    },
    /// Triangle list index count (or position count when non-indexed) is not divisible by 3.
    InvalidTriangleCount {
        primitive_index: usize,
        count: usize,
    },
    /// An index referenced a vertex outside `0..positions.len()`.
    IndexOutOfBounds {
        primitive_index: usize,
        index: u32,
        vertex_count: usize,
    },
    /// Merged vertex or index count exceeded `u32::MAX`.
    IndexOverflow { primitive_index: usize },
}

impl fmt::Display for GltfMeshBuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPrimitiveList => write!(f, "cannot build mesh from empty primitive list"),
            Self::EmptyPositions { primitive_index } => {
                write!(f, "primitive {primitive_index} has no vertex positions")
            }
            Self::UnsupportedMode {
                primitive_index,
                mode,
            } => write!(
                f,
                "primitive {primitive_index} uses unsupported topology mode {mode} (expected {GLTF_MODE_TRIANGLES})"
            ),
            Self::AttributeLengthMismatch {
                primitive_index,
                attribute,
                expected,
                actual,
            } => write!(
                f,
                "primitive {primitive_index} attribute '{attribute}' length {actual} does not match position count {expected}"
            ),
            Self::NonFiniteAttribute {
                primitive_index,
                attribute,
                vertex_index,
            } => write!(
                f,
                "primitive {primitive_index} attribute '{attribute}' contains non-finite value at vertex {vertex_index}"
            ),
            Self::InvalidTriangleCount {
                primitive_index,
                count,
            } => write!(
                f,
                "primitive {primitive_index} triangle index count {count} is not divisible by 3"
            ),
            Self::IndexOutOfBounds {
                primitive_index,
                index,
                vertex_count,
            } => write!(
                f,
                "primitive {primitive_index} index {index} is out of bounds for {vertex_count} vertices"
            ),
            Self::IndexOverflow { primitive_index } => write!(
                f,
                "primitive {primitive_index} exceeds u32 vertex/index buffer capacity"
            ),
        }
    }
}

impl std::error::Error for GltfMeshBuildError {}

/// Simplified glTF primitive attribute input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GltfPrimitiveInput {
    /// Vertex positions in local space.
    pub positions: Vec<[f32; 3]>,
    /// Optional vertex normals (must match `positions.len()` when present).
    #[serde(default)]
    pub normals: Option<Vec<[f32; 3]>>,
    /// Optional primary UV texture coordinates (must match `positions.len()` when present).
    #[serde(default)]
    pub uvs: Option<Vec<[f32; 2]>>,
    /// Optional vertex tangents with bitangent handedness in `w` (`±1.0`).
    #[serde(default)]
    pub tangents: Option<Vec<[f32; 4]>>,
    /// Optional triangle list indices. When omitted, sequential indices `0..positions.len()` are used.
    #[serde(default)]
    pub indices: Option<Vec<u32>>,
    /// Optional material slot index associated with this primitive.
    #[serde(default)]
    pub material_index: Option<usize>,
    /// glTF primitive topology mode (defaults to [`GLTF_MODE_TRIANGLES`]).
    #[serde(default = "default_mode")]
    pub mode: u32,
}

fn default_mode() -> u32 {
    GLTF_MODE_TRIANGLES
}

impl GltfPrimitiveInput {
    /// Creates a new triangle-list primitive input from vertex positions.
    pub fn new(positions: Vec<[f32; 3]>) -> Self {
        Self {
            positions,
            normals: None,
            uvs: None,
            tangents: None,
            indices: None,
            material_index: None,
            mode: GLTF_MODE_TRIANGLES,
        }
    }

    /// Parses a primitive input from a JSON string.
    pub fn from_json_str(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}

/// Options controlling mesh conversion in [`build_gltf_primitive`] and [`build_gltf_mesh`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GltfMeshBuildOptions {
    /// Flips the V texture coordinate (`1.0 - v`).
    pub flip_v: bool,
    /// Generates smooth area-weighted normals when a primitive omits normals.
    /// When `false`, missing normals default to `[0.0, 1.0, 0.0]`.
    pub recompute_normals_if_missing: bool,
    /// Always recomputes tangents from positions, normals, and UVs even when tangents are supplied.
    pub recompute_tangents: bool,
    /// Swaps the second and third index of every triangle to reverse winding order.
    pub flip_winding: bool,
}

impl Default for GltfMeshBuildOptions {
    fn default() -> Self {
        Self {
            flip_v: false,
            recompute_normals_if_missing: true,
            recompute_tangents: false,
            flip_winding: false,
        }
    }
}

/// Interleaved GPU-ready vertex matching [`GPU_VERTEX_STRIDE_BYTES`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub struct GpuVertex {
    /// Local-space position.
    pub position: [f32; 3],
    /// Unit-length surface normal.
    pub normal: [f32; 3],
    /// Primary texture coordinates.
    pub uv: [f32; 2],
    /// Unit-length tangent direction in `xyz` and bitangent handedness (`±1.0`) in `w`.
    pub tangent: [f32; 4],
}

impl GpuVertex {
    /// Encodes this vertex as 48 little-endian bytes.
    pub fn to_le_bytes(&self) -> [u8; GPU_VERTEX_STRIDE_BYTES] {
        let mut out = [0u8; GPU_VERTEX_STRIDE_BYTES];
        let mut offset = 0usize;
        for v in self
            .position
            .into_iter()
            .chain(self.normal)
            .chain(self.uv)
            .chain(self.tangent)
        {
            out[offset..offset + 4].copy_from_slice(&v.to_le_bytes());
            offset += 4;
        }
        out
    }
}

/// Axis-aligned bounding box and bounding sphere for a mesh or primitive.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MeshBounds {
    /// Minimum corner coordinates.
    pub min: [f32; 3],
    /// Maximum corner coordinates.
    pub max: [f32; 3],
    /// Center of the axis-aligned bounding box.
    pub center: [f32; 3],
    /// Bounding sphere radius measured from `center`.
    pub radius: f32,
}

impl MeshBounds {
    /// Computes bounds from a non-empty slice of vertex positions.
    pub fn from_positions(positions: &[[f32; 3]]) -> Option<Self> {
        let first = *positions.first()?;
        let mut min = Vec3::from_array(first);
        let mut max = min;
        for &p in &positions[1..] {
            let v = Vec3::from_array(p);
            min = min.min(v);
            max = max.max(v);
        }
        let center = (min + max) * 0.5;
        let mut max_dist_sq = 0.0_f32;
        for &p in positions {
            let dist_sq = Vec3::from_array(p).distance_squared(center);
            if dist_sq > max_dist_sq {
                max_dist_sq = dist_sq;
            }
        }
        Some(Self {
            min: min.to_array(),
            max: max.to_array(),
            center: center.to_array(),
            radius: max_dist_sq.sqrt(),
        })
    }

    /// Returns the combined bounding volume enclosing both `self` and `other`.
    pub fn union(&self, other: &Self) -> Self {
        let min = Vec3::from_array(self.min).min(Vec3::from_array(other.min));
        let max = Vec3::from_array(self.max).max(Vec3::from_array(other.max));
        let center = (min + max) * 0.5;
        let radius_a = Vec3::from_array(self.center).distance(center) + self.radius;
        let radius_b = Vec3::from_array(other.center).distance(center) + other.radius;
        Self {
            min: min.to_array(),
            max: max.to_array(),
            center: center.to_array(),
            radius: radius_a.max(radius_b),
        }
    }

    /// Returns the size of the bounding box along each axis (`max - min`).
    pub fn extents(&self) -> [f32; 3] {
        (Vec3::from_array(self.max) - Vec3::from_array(self.min)).to_array()
    }
}

/// Draw call range describing a single primitive within a [`BuiltGltfMesh`].
///
/// Indices stored in [`BuiltGltfMesh::indices`] are pre-offset by `first_vertex`,
/// so `indices[first_index..first_index + index_count]` directly address
/// [`BuiltGltfMesh::vertices`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DrawRange {
    /// Start index into [`BuiltGltfMesh::vertices`] for this primitive.
    pub first_vertex: u32,
    /// Number of vertices belonging to this primitive.
    pub vertex_count: u32,
    /// Start index into [`BuiltGltfMesh::indices`] for this primitive.
    pub first_index: u32,
    /// Number of indices to draw for this primitive.
    pub index_count: u32,
    /// Optional material slot index from the source primitive.
    pub material_index: Option<usize>,
    /// Local bounding volume of this primitive.
    pub bounds: MeshBounds,
}

/// Merged GPU-ready mesh produced from one or more glTF primitives.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuiltGltfMesh {
    /// Interleaved vertices across all primitives.
    pub vertices: Vec<GpuVertex>,
    /// Merged triangle list indices directly indexing into `vertices`.
    pub indices: Vec<u32>,
    /// Per-primitive draw ranges inside `vertices` and `indices`.
    pub draw_ranges: Vec<DrawRange>,
    /// Aggregate bounding volume covering all primitives.
    pub bounds: MeshBounds,
}

impl BuiltGltfMesh {
    /// Packs all interleaved vertices into a contiguous little-endian byte buffer.
    pub fn vertex_buffer_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.vertices.len() * GPU_VERTEX_STRIDE_BYTES);
        for vertex in &self.vertices {
            bytes.extend_from_slice(&vertex.to_le_bytes());
        }
        bytes
    }

    /// Packs all `u32` indices into a contiguous little-endian byte buffer.
    pub fn index_buffer_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.indices.len() * 4);
        for &index in &self.indices {
            bytes.extend_from_slice(&index.to_le_bytes());
        }
        bytes
    }

    /// Serializes this built mesh to a JSON string.
    pub fn to_json_string(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Returns the total number of triangles across all draw ranges.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }
}

/// Builds a single glTF primitive into a [`BuiltGltfMesh`].
pub fn build_gltf_primitive(
    primitive: &GltfPrimitiveInput,
    options: &GltfMeshBuildOptions,
) -> Result<BuiltGltfMesh, GltfMeshBuildError> {
    build_gltf_mesh(std::slice::from_ref(primitive), options)
}

/// Validates and merges one or more glTF primitives into a single GPU-ready [`BuiltGltfMesh`].
pub fn build_gltf_mesh(
    primitives: &[GltfPrimitiveInput],
    options: &GltfMeshBuildOptions,
) -> Result<BuiltGltfMesh, GltfMeshBuildError> {
    if primitives.is_empty() {
        return Err(GltfMeshBuildError::EmptyPrimitiveList);
    }

    let mut total_vertices = 0usize;
    let mut total_indices = 0usize;
    for prim in primitives {
        total_vertices = total_vertices.saturating_add(prim.positions.len());
        let idx_len = prim
            .indices
            .as_ref()
            .map_or(prim.positions.len(), Vec::len);
        total_indices = total_indices.saturating_add(idx_len);
    }

    let mut vertices = Vec::with_capacity(total_vertices);
    let mut indices = Vec::with_capacity(total_indices);
    let mut draw_ranges = Vec::with_capacity(primitives.len());
    let mut aggregate_bounds: Option<MeshBounds> = None;

    for (primitive_index, prim) in primitives.iter().enumerate() {
        let local_indices = validate_primitive(primitive_index, prim)?;

        let first_vertex = u32::try_from(vertices.len())
            .map_err(|_| GltfMeshBuildError::IndexOverflow { primitive_index })?;
        let vertex_count = u32::try_from(prim.positions.len())
            .map_err(|_| GltfMeshBuildError::IndexOverflow { primitive_index })?;
        let first_index = u32::try_from(indices.len())
            .map_err(|_| GltfMeshBuildError::IndexOverflow { primitive_index })?;
        let index_count = u32::try_from(local_indices.len())
            .map_err(|_| GltfMeshBuildError::IndexOverflow { primitive_index })?;

        let _ = first_vertex
            .checked_add(vertex_count)
            .ok_or(GltfMeshBuildError::IndexOverflow { primitive_index })?;
        let _ = first_index
            .checked_add(index_count)
            .ok_or(GltfMeshBuildError::IndexOverflow { primitive_index })?;

        let mut working_indices = local_indices;
        if options.flip_winding {
            for tri in working_indices.chunks_exact_mut(3) {
                tri.swap(1, 2);
            }
        }

        let uvs = resolve_uvs(prim, options.flip_v);
        let normals = resolve_normals(
            prim,
            &working_indices,
            options.recompute_normals_if_missing,
        );
        let tangents = resolve_tangents(
            prim,
            &normals,
            &uvs,
            &working_indices,
            options.recompute_tangents,
        );

        let prim_bounds = MeshBounds::from_positions(&prim.positions)
            .ok_or(GltfMeshBuildError::EmptyPositions { primitive_index })?;

        for i in 0..prim.positions.len() {
            vertices.push(GpuVertex {
                position: prim.positions[i],
                normal: normals[i].to_array(),
                uv: uvs[i].to_array(),
                tangent: tangents[i].to_array(),
            });
        }

        for idx in working_indices {
            indices.push(first_vertex + idx);
        }

        aggregate_bounds = Some(match aggregate_bounds {
            Some(current) => current.union(&prim_bounds),
            None => prim_bounds,
        });

        draw_ranges.push(DrawRange {
            first_vertex,
            vertex_count,
            first_index,
            index_count,
            material_index: prim.material_index,
            bounds: prim_bounds,
        });
    }

    let bounds = aggregate_bounds.ok_or(GltfMeshBuildError::EmptyPrimitiveList)?;

    Ok(BuiltGltfMesh {
        vertices,
        indices,
        draw_ranges,
        bounds,
    })
}

fn validate_primitive(
    primitive_index: usize,
    prim: &GltfPrimitiveInput,
) -> Result<Vec<u32>, GltfMeshBuildError> {
    if prim.mode != GLTF_MODE_TRIANGLES {
        return Err(GltfMeshBuildError::UnsupportedMode {
            primitive_index,
            mode: prim.mode,
        });
    }

    let vertex_count = prim.positions.len();
    if vertex_count == 0 {
        return Err(GltfMeshBuildError::EmptyPositions { primitive_index });
    }

    for (vertex_index, pos) in prim.positions.iter().enumerate() {
        if !pos.iter().all(|c| c.is_finite()) {
            return Err(GltfMeshBuildError::NonFiniteAttribute {
                primitive_index,
                attribute: "positions",
                vertex_index,
            });
        }
    }

    if let Some(normals) = &prim.normals {
        if normals.len() != vertex_count {
            return Err(GltfMeshBuildError::AttributeLengthMismatch {
                primitive_index,
                attribute: "normals",
                expected: vertex_count,
                actual: normals.len(),
            });
        }
        for (vertex_index, n) in normals.iter().enumerate() {
            if !n.iter().all(|c| c.is_finite()) {
                return Err(GltfMeshBuildError::NonFiniteAttribute {
                    primitive_index,
                    attribute: "normals",
                    vertex_index,
                });
            }
        }
    }

    if let Some(uvs) = &prim.uvs {
        if uvs.len() != vertex_count {
            return Err(GltfMeshBuildError::AttributeLengthMismatch {
                primitive_index,
                attribute: "uvs",
                expected: vertex_count,
                actual: uvs.len(),
            });
        }
        for (vertex_index, uv) in uvs.iter().enumerate() {
            if !uv.iter().all(|c| c.is_finite()) {
                return Err(GltfMeshBuildError::NonFiniteAttribute {
                    primitive_index,
                    attribute: "uvs",
                    vertex_index,
                });
            }
        }
    }

    if let Some(tangents) = &prim.tangents {
        if tangents.len() != vertex_count {
            return Err(GltfMeshBuildError::AttributeLengthMismatch {
                primitive_index,
                attribute: "tangents",
                expected: vertex_count,
                actual: tangents.len(),
            });
        }
        for (vertex_index, t) in tangents.iter().enumerate() {
            if !t.iter().all(|c| c.is_finite()) {
                return Err(GltfMeshBuildError::NonFiniteAttribute {
                    primitive_index,
                    attribute: "tangents",
                    vertex_index,
                });
            }
        }
    }

    let indices = match &prim.indices {
        Some(raw) => raw.clone(),
        None => {
            let max_idx = u32::try_from(vertex_count)
                .map_err(|_| GltfMeshBuildError::IndexOverflow { primitive_index })?;
            (0..max_idx).collect()
        }
    };

    if indices.len() % 3 != 0 {
        return Err(GltfMeshBuildError::InvalidTriangleCount {
            primitive_index,
            count: indices.len(),
        });
    }

    for &index in &indices {
        if (index as usize) >= vertex_count {
            return Err(GltfMeshBuildError::IndexOutOfBounds {
                primitive_index,
                index,
                vertex_count,
            });
        }
    }

    Ok(indices)
}

fn resolve_uvs(prim: &GltfPrimitiveInput, flip_v: bool) -> Vec<Vec2> {
    match &prim.uvs {
        Some(uvs) => uvs
            .iter()
            .map(|&[u, v]| Vec2::new(u, if flip_v { 1.0 - v } else { v }))
            .collect(),
        None => vec![Vec2::ZERO; prim.positions.len()],
    }
}

fn resolve_normals(
    prim: &GltfPrimitiveInput,
    indices: &[u32],
    recompute_if_missing: bool,
) -> Vec<Vec3> {
    if let Some(normals) = &prim.normals {
        return normals
            .iter()
            .map(|&n| normalize_or(Vec3::from_array(n), DEFAULT_NORMAL))
            .collect();
    }

    if !recompute_if_missing {
        return vec![DEFAULT_NORMAL; prim.positions.len()];
    }

    let mut accum = vec![Vec3::ZERO; prim.positions.len()];
    for tri in indices.chunks_exact(3) {
        let i0 = tri[0] as usize;
        let i1 = tri[1] as usize;
        let i2 = tri[2] as usize;
        let p0 = Vec3::from_array(prim.positions[i0]);
        let p1 = Vec3::from_array(prim.positions[i1]);
        let p2 = Vec3::from_array(prim.positions[i2]);
        let face_normal = (p1 - p0).cross(p2 - p0);
        accum[i0] += face_normal;
        accum[i1] += face_normal;
        accum[i2] += face_normal;
    }

    accum
        .into_iter()
        .map(|n| normalize_or(n, DEFAULT_NORMAL))
        .collect()
}

fn resolve_tangents(
    prim: &GltfPrimitiveInput,
    normals: &[Vec3],
    uvs: &[Vec2],
    indices: &[u32],
    recompute_tangents: bool,
) -> Vec<Vec4> {
    if let Some(supplied) = prim.tangents.as_deref().filter(|_| !recompute_tangents) {
        return supplied
            .iter()
            .zip(normals.iter())
            .map(|(&raw, &n)| {
                let t = Vec3::new(raw[0], raw[1], raw[2]);
                let ortho = t - n * n.dot(t);
                let dir = if ortho.length_squared() > EPSILON_SQ {
                    ortho.normalize()
                } else {
                    fallback_tangent(n)
                };
                let handedness = if raw[3] < 0.0 { -1.0 } else { 1.0 };
                dir.extend(handedness)
            })
            .collect();
    }

    let count = prim.positions.len();
    let mut tan_accum = vec![Vec3::ZERO; count];
    let mut bitan_accum = vec![Vec3::ZERO; count];

    if prim.uvs.is_some() {
        for tri in indices.chunks_exact(3) {
            let i0 = tri[0] as usize;
            let i1 = tri[1] as usize;
            let i2 = tri[2] as usize;

            let p0 = Vec3::from_array(prim.positions[i0]);
            let p1 = Vec3::from_array(prim.positions[i1]);
            let p2 = Vec3::from_array(prim.positions[i2]);

            let uv0 = uvs[i0];
            let uv1 = uvs[i1];
            let uv2 = uvs[i2];

            let dp1 = p1 - p0;
            let dp2 = p2 - p0;
            let duv1 = uv1 - uv0;
            let duv2 = uv2 - uv0;

            let det = duv1.x * duv2.y - duv1.y * duv2.x;
            if det.abs() <= 1e-8 {
                continue;
            }
            let inv_det = 1.0 / det;
            let sdir = (dp1 * duv2.y - dp2 * duv1.y) * inv_det;
            let tdir = (dp2 * duv1.x - dp1 * duv2.x) * inv_det;

            tan_accum[i0] += sdir;
            tan_accum[i1] += sdir;
            tan_accum[i2] += sdir;

            bitan_accum[i0] += tdir;
            bitan_accum[i1] += tdir;
            bitan_accum[i2] += tdir;
        }
    }

    (0..count)
        .map(|i| {
            let n = normals[i];
            let t = tan_accum[i];
            let ortho = t - n * n.dot(t);
            if ortho.length_squared() <= EPSILON_SQ {
                return fallback_tangent(n).extend(1.0);
            }
            let dir = ortho.normalize();
            let handedness = if n.cross(dir).dot(bitan_accum[i]) < 0.0 {
                -1.0
            } else {
                1.0
            };
            dir.extend(handedness)
        })
        .collect()
}

fn normalize_or(v: Vec3, fallback: Vec3) -> Vec3 {
    if v.length_squared() > EPSILON_SQ {
        v.normalize()
    } else {
        fallback
    }
}

fn fallback_tangent(normal: Vec3) -> Vec3 {
    let ref_axis = if normal.x.abs() < 0.9 {
        Vec3::X
    } else {
        Vec3::Z
    };
    normalize_or(ref_axis.cross(normal), Vec3::X)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit_quad() -> GltfPrimitiveInput {
        GltfPrimitiveInput {
            positions: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
            ],
            normals: None,
            uvs: Some(vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]),
            tangents: None,
            indices: Some(vec![0, 1, 2, 0, 2, 3]),
            material_index: Some(2),
            mode: GLTF_MODE_TRIANGLES,
        }
    }

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn builds_single_primitive_with_generated_normals_tangents_and_bounds() {
        let built = build_gltf_primitive(&unit_quad(), &GltfMeshBuildOptions::default())
            .expect("quad build should succeed");

        assert_eq!(built.vertices.len(), 4);
        assert_eq!(built.indices, vec![0, 1, 2, 0, 2, 3]);
        assert_eq!(built.triangle_count(), 2);
        assert_eq!(built.draw_ranges.len(), 1);

        let range = built.draw_ranges[0];
        assert_eq!(range.first_vertex, 0);
        assert_eq!(range.vertex_count, 4);
        assert_eq!(range.first_index, 0);
        assert_eq!(range.index_count, 6);
        assert_eq!(range.material_index, Some(2));

        assert_eq!(built.bounds.min, [0.0, 0.0, 0.0]);
        assert_eq!(built.bounds.max, [1.0, 1.0, 0.0]);
        assert_eq!(built.bounds.center, [0.5, 0.5, 0.0]);
        assert!(approx_eq(built.bounds.radius, 0.5_f32.hypot(0.5), 1e-5));

        for v in &built.vertices {
            assert!(approx_eq(v.normal[2], 1.0, 1e-5));
            assert!(approx_eq(v.tangent[0], 1.0, 1e-5));
            assert!(approx_eq(v.tangent[1], 0.0, 1e-5));
            assert!(approx_eq(v.tangent[2], 0.0, 1e-5));
            assert_eq!(v.tangent[3], 1.0);
        }
    }

    #[test]
    fn merges_multiple_primitives_with_offset_indices_and_union_bounds() {
        let prim_a = unit_quad();
        let prim_b = GltfPrimitiveInput {
            positions: vec![[2.0, 0.0, 0.0], [3.0, 0.0, 0.0], [2.0, 1.0, 0.0]],
            normals: None,
            uvs: None,
            tangents: None,
            indices: None,
            material_index: Some(5),
            mode: GLTF_MODE_TRIANGLES,
        };

        let built = build_gltf_mesh(&[prim_a, prim_b], &GltfMeshBuildOptions::default())
            .expect("multi-primitive build should succeed");

        assert_eq!(built.vertices.len(), 7);
        assert_eq!(built.indices, vec![0, 1, 2, 0, 2, 3, 4, 5, 6]);
        assert_eq!(built.draw_ranges.len(), 2);

        let r0 = built.draw_ranges[0];
        assert_eq!((r0.first_vertex, r0.vertex_count), (0, 4));
        assert_eq!((r0.first_index, r0.index_count), (0, 6));
        assert_eq!(r0.material_index, Some(2));

        let r1 = built.draw_ranges[1];
        assert_eq!((r1.first_vertex, r1.vertex_count), (4, 3));
        assert_eq!((r1.first_index, r1.index_count), (6, 3));
        assert_eq!(r1.material_index, Some(5));

        assert_eq!(built.bounds.min, [0.0, 0.0, 0.0]);
        assert_eq!(built.bounds.max, [3.0, 1.0, 0.0]);
    }

    #[test]
    fn detects_mirrored_uv_handedness() {
        let mirrored = GltfPrimitiveInput {
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: None,
            uvs: Some(vec![[0.0, 1.0], [1.0, 1.0], [0.0, 0.0]]),
            tangents: None,
            indices: Some(vec![0, 1, 2]),
            material_index: None,
            mode: GLTF_MODE_TRIANGLES,
        };

        let built = build_gltf_primitive(&mirrored, &GltfMeshBuildOptions::default())
            .expect("mirrored triangle should build");

        for v in &built.vertices {
            assert_eq!(v.tangent[3], -1.0);
        }
    }

    #[test]
    fn preserves_and_orthogonalizes_supplied_normals_and_tangents() {
        let mut prim = GltfPrimitiveInput::new(vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
        ]);
        prim.normals = Some(vec![[0.0, 0.0, 2.0], [0.0, 0.0, 3.0], [0.0, 0.0, 0.0]]);
        prim.tangents = Some(vec![
            [2.0, 0.0, 1.0, -3.0],
            [0.0, 1.0, 0.5, 0.0],
            [0.0, 0.0, 0.0, -1.0],
        ]);

        let built = build_gltf_primitive(&prim, &GltfMeshBuildOptions::default())
            .expect("supplied attributes should build");

        let v0 = built.vertices[0];
        assert!(approx_eq(Vec3::from_array(v0.normal).length(), 1.0, 1e-5));
        assert!(approx_eq(v0.tangent[0], 1.0, 1e-5));
        assert!(approx_eq(v0.tangent[2], 0.0, 1e-5));
        assert_eq!(v0.tangent[3], -1.0);

        let v1 = built.vertices[1];
        assert!(approx_eq(v1.tangent[3], 1.0, 1e-5));

        let v2 = built.vertices[2];
        assert_eq!(v2.normal, DEFAULT_NORMAL.to_array());
        assert!(approx_eq(Vec3::new(v2.tangent[0], v2.tangent[1], v2.tangent[2]).length(), 1.0, 1e-5));
        assert_eq!(v2.tangent[3], -1.0);
    }

    #[test]
    fn options_flip_v_flip_winding_and_recompute_flags() {
        let mut prim = unit_quad();
        prim.tangents = Some(vec![[0.0, 1.0, 0.0, -1.0]; 4]);

        let options = GltfMeshBuildOptions {
            flip_v: true,
            recompute_normals_if_missing: false,
            recompute_tangents: true,
            flip_winding: true,
        };

        let built = build_gltf_primitive(&prim, &options).expect("options build should succeed");
        assert_eq!(built.indices, vec![0, 2, 1, 0, 3, 2]);
        assert!(approx_eq(built.vertices[0].uv[1], 1.0, 1e-5));
        assert!(approx_eq(built.vertices[2].uv[1], 0.0, 1e-5));
        assert_eq!(built.vertices[0].normal, DEFAULT_NORMAL.to_array());
        // Tangent was recomputed and remains unit-length & orthogonal to normal.
        let n = Vec3::from_array(built.vertices[0].normal);
        let t = Vec3::new(
            built.vertices[0].tangent[0],
            built.vertices[0].tangent[1],
            built.vertices[0].tangent[2],
        );
        assert!(approx_eq(t.length(), 1.0, 1e-5));
        assert!(approx_eq(n.dot(t), 0.0, 1e-5));
    }

    #[test]
    fn degenerate_triangle_produces_finite_unit_tangents() {
        let degenerate = GltfPrimitiveInput {
            positions: vec![[0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]],
            normals: None,
            uvs: Some(vec![[0.0, 0.0], [0.0, 0.0], [0.0, 0.0]]),
            tangents: None,
            indices: Some(vec![0, 1, 2]),
            material_index: None,
            mode: GLTF_MODE_TRIANGLES,
        };

        let built = build_gltf_primitive(&degenerate, &GltfMeshBuildOptions::default())
            .expect("degenerate triangle should still produce valid fallback basis");

        for v in &built.vertices {
            let n = Vec3::from_array(v.normal);
            let t = Vec3::new(v.tangent[0], v.tangent[1], v.tangent[2]);
            assert!(n.is_finite() && approx_eq(n.length(), 1.0, 1e-5));
            assert!(t.is_finite() && approx_eq(t.length(), 1.0, 1e-5));
            assert!(approx_eq(n.dot(t), 0.0, 1e-5));
        }
    }

    #[test]
    fn encodes_interleaved_vertex_and_index_buffers_little_endian() {
        let built = build_gltf_primitive(&unit_quad(), &GltfMeshBuildOptions::default())
            .expect("quad build should succeed");

        let vbytes = built.vertex_buffer_bytes();
        assert_eq!(vbytes.len(), built.vertices.len() * GPU_VERTEX_STRIDE_BYTES);
        // Check position of vertex 2 ([1.0, 1.0, 0.0]) at offset 2 * 48
        let base = 2 * GPU_VERTEX_STRIDE_BYTES;
        let x = f32::from_le_bytes(vbytes[base..base + 4].try_into().expect("4 bytes"));
        let y = f32::from_le_bytes(vbytes[base + 4..base + 8].try_into().expect("4 bytes"));
        let z = f32::from_le_bytes(vbytes[base + 8..base + 12].try_into().expect("4 bytes"));
        assert_eq!([x, y, z], [1.0, 1.0, 0.0]);

        let ibytes = built.index_buffer_bytes();
        assert_eq!(ibytes.len(), built.indices.len() * 4);
        let idx5 = u32::from_le_bytes(ibytes[20..24].try_into().expect("4 bytes"));
        assert_eq!(idx5, 3);
    }

    #[test]
    fn validates_primitive_errors() {
        let opts = GltfMeshBuildOptions::default();

        assert_eq!(
            build_gltf_mesh(&[], &opts),
            Err(GltfMeshBuildError::EmptyPrimitiveList)
        );

        let empty = GltfPrimitiveInput::new(vec![]);
        assert_eq!(
            build_gltf_primitive(&empty, &opts),
            Err(GltfMeshBuildError::EmptyPositions { primitive_index: 0 })
        );

        let mut bad_mode = unit_quad();
        bad_mode.mode = 5;
        assert_eq!(
            build_gltf_primitive(&bad_mode, &opts),
            Err(GltfMeshBuildError::UnsupportedMode {
                primitive_index: 0,
                mode: 5
            })
        );

        let mut bad_normals = unit_quad();
        bad_normals.normals = Some(vec![[0.0, 1.0, 0.0]]);
        assert_eq!(
            build_gltf_primitive(&bad_normals, &opts),
            Err(GltfMeshBuildError::AttributeLengthMismatch {
                primitive_index: 0,
                attribute: "normals",
                expected: 4,
                actual: 1
            })
        );

        let mut bad_pos = unit_quad();
        bad_pos.positions[1][0] = f32::NAN;
        assert_eq!(
            build_gltf_primitive(&bad_pos, &opts),
            Err(GltfMeshBuildError::NonFiniteAttribute {
                primitive_index: 0,
                attribute: "positions",
                vertex_index: 1
            })
        );

        let mut bad_tri_count = unit_quad();
        bad_tri_count.indices = Some(vec![0, 1, 2, 3]);
        assert_eq!(
            build_gltf_primitive(&bad_tri_count, &opts),
            Err(GltfMeshBuildError::InvalidTriangleCount {
                primitive_index: 0,
                count: 4
            })
        );

        let mut oob = unit_quad();
        oob.indices = Some(vec![0, 1, 9]);
        assert_eq!(
            build_gltf_primitive(&oob, &opts),
            Err(GltfMeshBuildError::IndexOutOfBounds {
                primitive_index: 0,
                index: 9,
                vertex_count: 4
            })
        );
    }

    #[test]
    fn serde_json_round_trip() {
        let json = serde_json::to_string(&unit_quad()).expect("serialize input");
        let parsed = GltfPrimitiveInput::from_json_str(&json).expect("deserialize input");
        let built = build_gltf_primitive(&parsed, &GltfMeshBuildOptions::default())
            .expect("build parsed input");
        let out_json = built.to_json_string().expect("serialize built mesh");
        let decoded: BuiltGltfMesh =
            serde_json::from_str(&out_json).expect("deserialize built mesh");
        assert_eq!(decoded, built);
    }
}
