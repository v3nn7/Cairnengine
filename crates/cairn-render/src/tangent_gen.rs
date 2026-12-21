//! Per-triangle tangent/bitangent generation with Gram-Schmidt
//! orthogonalization and handedness sign.
//!
//! Produces glTF-compatible tangent vectors `(tx, ty, tz, handedness)` where
//! `bitangent = cross(normal, tangent.xyz) * handedness` (`+1.0` for
//! right-handed UV frames and `-1.0` for mirrored / left-handed UV frames).

use std::fmt;

use glam::{Vec2, Vec3, Vec4};
use serde::{Deserialize, Serialize};

/// Minimum absolute UV determinant below which a triangle is treated as
/// having degenerate UV coordinates.
const UV_DET_EPSILON: f32 = 1e-8;

/// Minimum squared vector length below which a vector is treated as zero.
const LEN_SQ_EPSILON: f32 = 1e-12;

/// Error returned when mesh input buffers are invalid for tangent generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TangentError {
    /// `positions`, `normals`, and `uvs` do not have the same vertex count.
    LengthMismatch {
        positions: usize,
        normals: usize,
        uvs: usize,
    },
    /// `indices.len()` is not a multiple of 3.
    InvalidIndexCount(usize),
    /// A triangle index references a vertex outside `0..vertex_count`.
    IndexOutOfBounds { index: u32, vertex_count: usize },
}

impl fmt::Display for TangentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LengthMismatch {
                positions,
                normals,
                uvs,
            } => write!(
                f,
                "vertex attribute length mismatch: positions={positions}, normals={normals}, uvs={uvs}"
            ),
            Self::InvalidIndexCount(count) => {
                write!(f, "index count must be a multiple of 3, got {count}")
            }
            Self::IndexOutOfBounds {
                index,
                vertex_count,
            } => write!(
                f,
                "triangle index {index} is out of bounds for {vertex_count} vertices"
            ),
        }
    }
}

impl std::error::Error for TangentError {}

/// Unnormalized tangent and bitangent vectors computed for a single triangle.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TriangleTangents {
    /// World/object-space partial derivative with respect to texture `U`.
    pub tangent: Vec3,
    /// World/object-space partial derivative with respect to texture `V`.
    pub bitangent: Vec3,
}

/// Orthonormalized tangent frame for a single vertex.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TangentFrame {
    /// Unit tangent vector orthogonal to the vertex normal.
    pub tangent: Vec3,
    /// Unit bitangent vector orthogonal to both normal and tangent.
    pub bitangent: Vec3,
    /// Handedness sign: `+1.0` if `dot(cross(normal, tangent), bitangent) >= 0`,
    /// otherwise `-1.0`.
    pub handedness: f32,
}

impl TangentFrame {
    /// Packs the tangent direction and handedness sign into a `Vec4`
    /// (`[tx, ty, tz, sign]`).
    pub fn to_vec4(self) -> Vec4 {
        Vec4::new(
            self.tangent.x,
            self.tangent.y,
            self.tangent.z,
            self.handedness,
        )
    }

    /// Packs the tangent direction and handedness sign into `[f32; 4]`.
    pub fn to_array(self) -> [f32; 4] {
        [
            self.tangent.x,
            self.tangent.y,
            self.tangent.z,
            self.handedness,
        ]
    }

    /// Reconstructs the bitangent from a unit normal and packed tangent `Vec4`.
    pub fn reconstruct_bitangent(normal: Vec3, tangent_and_sign: Vec4) -> Vec3 {
        normal.cross(tangent_and_sign.truncate()) * tangent_and_sign.w
    }
}

/// Computes the per-triangle tangent and bitangent vectors from triangle
/// positions and texture coordinates.
///
/// Returns `None` if the UV triangle is degenerate (area below threshold) or
/// produces non-finite values.
pub fn compute_triangle_tangent(
    p0: Vec3,
    p1: Vec3,
    p2: Vec3,
    uv0: Vec2,
    uv1: Vec2,
    uv2: Vec2,
) -> Option<TriangleTangents> {
    let edge1 = p1 - p0;
    let edge2 = p2 - p0;
    let duv1 = uv1 - uv0;
    let duv2 = uv2 - uv0;

    let det = duv1.x * duv2.y - duv2.x * duv1.y;
    if !det.is_finite() || det.abs() <= UV_DET_EPSILON {
        return None;
    }

    let inv_det = 1.0 / det;
    let tangent = (edge1 * duv2.y - edge2 * duv1.y) * inv_det;
    let bitangent = (edge2 * duv1.x - edge1 * duv2.x) * inv_det;

    if !tangent.is_finite() || !bitangent.is_finite() {
        return None;
    }

    Some(TriangleTangents { tangent, bitangent })
}

/// Computes a deterministic unit vector orthogonal to unit vector `normal`.
fn fallback_tangent(normal: Vec3) -> Vec3 {
    let axis = if normal.x.abs() < 0.9 {
        Vec3::X
    } else {
        Vec3::Z
    };
    normal.cross(axis).normalize()
}

/// Orthogonalizes `tangent` against `normal` using Gram-Schmidt and computes
/// the handedness sign (`+1.0` or `-1.0`) from `bitangent`.
///
/// If `tangent` is zero-length, non-finite, or collinear with `normal`, a
/// deterministic fallback axis orthogonal to `normal` is used so the returned
/// frame is always finite and orthonormal. If `normal` is degenerate, `+Y` is
/// used as the reference normal.
pub fn orthogonalize_tangent(normal: Vec3, tangent: Vec3, bitangent: Vec3) -> TangentFrame {
    let n = if normal.is_finite() && normal.length_squared() > LEN_SQ_EPSILON {
        normal.normalize()
    } else {
        Vec3::Y
    };

    let projected = tangent - n * n.dot(tangent);
    let t = if projected.is_finite() && projected.length_squared() > LEN_SQ_EPSILON {
        projected.normalize()
    } else {
        fallback_tangent(n)
    };

    let n_cross_t = n.cross(t);
    let handedness = if bitangent.is_finite() && n_cross_t.dot(bitangent) < 0.0 {
        -1.0
    } else {
        1.0
    };
    let ortho_bitangent = n_cross_t * handedness;

    TangentFrame {
        tangent: t,
        bitangent: ortho_bitangent,
        handedness,
    }
}

/// Generates orthonormal [`TangentFrame`] values for every vertex in an
/// indexed triangle mesh.
///
/// Each valid triangle contributes its normalized tangent and bitangent
/// weighted by triangle area. After accumulation, each vertex tangent is
/// Gram-Schmidt orthogonalized against its vertex normal and assigned a
/// handedness sign of `+1.0` or `-1.0`.
pub fn generate_tangent_frames(
    positions: &[Vec3],
    normals: &[Vec3],
    uvs: &[Vec2],
    indices: &[u32],
) -> Result<Vec<TangentFrame>, TangentError> {
    let vertex_count = positions.len();
    if normals.len() != vertex_count || uvs.len() != vertex_count {
        return Err(TangentError::LengthMismatch {
            positions: vertex_count,
            normals: normals.len(),
            uvs: uvs.len(),
        });
    }

    if !indices.len().is_multiple_of(3) {
        return Err(TangentError::InvalidIndexCount(indices.len()));
    }

    let mut tan_accum = vec![Vec3::ZERO; vertex_count];
    let mut bitan_accum = vec![Vec3::ZERO; vertex_count];

    for tri in indices.as_chunks::<3>().0 {
        let i0 = tri[0];
        let i1 = tri[1];
        let i2 = tri[2];

        for &index in tri {
            if index as usize >= vertex_count {
                return Err(TangentError::IndexOutOfBounds {
                    index,
                    vertex_count,
                });
            }
        }

        let i0 = i0 as usize;
        let i1 = i1 as usize;
        let i2 = i2 as usize;

        let p0 = positions[i0];
        let p1 = positions[i1];
        let p2 = positions[i2];

        let area_sq = (p1 - p0).cross(p2 - p0).length_squared();
        if !area_sq.is_finite() || area_sq <= LEN_SQ_EPSILON {
            continue;
        }
        let area_weight = 0.5 * area_sq.sqrt();

        let Some(tri_tb) = compute_triangle_tangent(p0, p1, p2, uvs[i0], uvs[i1], uvs[i2]) else {
            continue;
        };

        let t_len_sq = tri_tb.tangent.length_squared();
        if t_len_sq > LEN_SQ_EPSILON {
            let weighted_t = tri_tb.tangent * (area_weight / t_len_sq.sqrt());
            tan_accum[i0] += weighted_t;
            tan_accum[i1] += weighted_t;
            tan_accum[i2] += weighted_t;
        }

        let b_len_sq = tri_tb.bitangent.length_squared();
        if b_len_sq > LEN_SQ_EPSILON {
            let weighted_b = tri_tb.bitangent * (area_weight / b_len_sq.sqrt());
            bitan_accum[i0] += weighted_b;
            bitan_accum[i1] += weighted_b;
            bitan_accum[i2] += weighted_b;
        }
    }

    let mut frames = Vec::with_capacity(vertex_count);
    for i in 0..vertex_count {
        frames.push(orthogonalize_tangent(
            normals[i],
            tan_accum[i],
            bitan_accum[i],
        ));
    }

    Ok(frames)
}

/// Generates packed glTF-style tangent vectors `(tx, ty, tz, handedness)` for
/// every vertex in an indexed triangle mesh.
pub fn generate_tangents(
    positions: &[Vec3],
    normals: &[Vec3],
    uvs: &[Vec2],
    indices: &[u32],
) -> Result<Vec<Vec4>, TangentError> {
    let frames = generate_tangent_frames(positions, normals, uvs, indices)?;
    Ok(frames.into_iter().map(TangentFrame::to_vec4).collect())
}

/// Generates packed tangent arrays `[tx, ty, tz, handedness]` directly from
/// raw slice attributes.
pub fn generate_tangents_from_slices(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    uvs: &[[f32; 2]],
    indices: &[u32],
) -> Result<Vec<[f32; 4]>, TangentError> {
    let pos: Vec<Vec3> = positions.iter().copied().map(Vec3::from_array).collect();
    let nrm: Vec<Vec3> = normals.iter().copied().map(Vec3::from_array).collect();
    let tex: Vec<Vec2> = uvs.iter().copied().map(Vec2::from_array).collect();

    let frames = generate_tangent_frames(&pos, &nrm, &tex, indices)?;
    Ok(frames.into_iter().map(TangentFrame::to_array).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1e-4;

    fn assert_vec3_approx(actual: Vec3, expected: Vec3, eps: f32) {
        let diff = (actual - expected).length();
        assert!(
            diff <= eps,
            "expected {expected:?}, got {actual:?} (diff={diff})"
        );
    }

    fn assert_orthonormal(normal: Vec3, frame: TangentFrame) {
        let n = normal.normalize();
        assert!(
            (frame.tangent.length() - 1.0).abs() <= EPS,
            "tangent not unit length: {}",
            frame.tangent.length()
        );
        assert!(
            (frame.bitangent.length() - 1.0).abs() <= EPS,
            "bitangent not unit length: {}",
            frame.bitangent.length()
        );
        assert!(
            frame.tangent.dot(n).abs() <= EPS,
            "tangent not orthogonal to normal: dot={}",
            frame.tangent.dot(n)
        );
        assert!(
            frame.bitangent.dot(n).abs() <= EPS,
            "bitangent not orthogonal to normal: dot={}",
            frame.bitangent.dot(n)
        );
        assert!(
            frame.tangent.dot(frame.bitangent).abs() <= EPS,
            "tangent not orthogonal to bitangent: dot={}",
            frame.tangent.dot(frame.bitangent)
        );
        assert!(
            frame.handedness == 1.0 || frame.handedness == -1.0,
            "handedness must be +/-1.0, got {}",
            frame.handedness
        );
        let reconstructed = TangentFrame::reconstruct_bitangent(n, frame.to_vec4());
        assert_vec3_approx(reconstructed, frame.bitangent, EPS);
    }

    #[test]
    fn triangle_tangent_right_handed_xy_plane() {
        let tb = compute_triangle_tangent(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(0.0, 1.0),
        )
        .expect("non-degenerate triangle");

        assert_vec3_approx(tb.tangent, Vec3::X, EPS);
        assert_vec3_approx(tb.bitangent, Vec3::Y, EPS);
    }

    #[test]
    fn triangle_tangent_mirrored_uv_handedness_negative() {
        let positions = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ];
        let normals = vec![Vec3::Z; 3];
        let uvs = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(0.0, 1.0),
            Vec2::new(1.0, 0.0),
        ];
        let indices = vec![0, 1, 2];

        let frames = generate_tangent_frames(&positions, &normals, &uvs, &indices).unwrap();
        assert_eq!(frames.len(), 3);
        for frame in frames {
            assert_vec3_approx(frame.tangent, Vec3::Y, EPS);
            assert_vec3_approx(frame.bitangent, Vec3::X, EPS);
            assert_eq!(frame.handedness, -1.0);
            assert_orthonormal(Vec3::Z, frame);
        }
    }

    #[test]
    fn triangle_tangent_degenerate_uv_returns_none() {
        let result = compute_triangle_tangent(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(0.5, 0.5),
            Vec2::new(0.5, 0.5),
            Vec2::new(0.5, 0.5),
        );
        assert!(result.is_none());

        let collinear = compute_triangle_tangent(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(2.0, 2.0),
        );
        assert!(collinear.is_none());
    }

    #[test]
    fn gram_schmidt_orthogonalizes_skewed_tangent() {
        let normal = Vec3::new(0.0, 1.0, 0.0);
        let skewed_tangent = Vec3::new(1.0, 0.6, 0.0);
        let bitangent = Vec3::new(0.0, 0.0, -1.0);

        let frame = orthogonalize_tangent(normal, skewed_tangent, bitangent);
        assert_vec3_approx(frame.tangent, Vec3::X, EPS);
        assert_vec3_approx(frame.bitangent, Vec3::new(0.0, 0.0, -1.0), EPS);
        assert_eq!(frame.handedness, 1.0);
        assert_orthonormal(normal, frame);
    }

    #[test]
    fn orthogonalize_fallback_when_zero_or_collinear() {
        let normal = Vec3::Y;
        let f_zero = orthogonalize_tangent(normal, Vec3::ZERO, Vec3::ZERO);
        assert_orthonormal(normal, f_zero);

        let f_collinear = orthogonalize_tangent(normal, Vec3::Y * 3.0, Vec3::Z);
        assert_orthonormal(normal, f_collinear);

        let normal_x = Vec3::X;
        let f_x = orthogonalize_tangent(normal_x, Vec3::X, Vec3::Z);
        assert_orthonormal(normal_x, f_x);
    }

    #[test]
    fn quad_mesh_produces_consistent_positive_handedness() {
        let positions = vec![
            Vec3::new(-1.0, -1.0, 0.0),
            Vec3::new(1.0, -1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(-1.0, 1.0, 0.0),
        ];
        let normals = vec![Vec3::Z; 4];
        let uvs = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(0.0, 1.0),
        ];
        let indices = vec![0, 1, 2, 0, 2, 3];

        let tangents = generate_tangents(&positions, &normals, &uvs, &indices).unwrap();
        assert_eq!(tangents.len(), 4);
        for t in tangents {
            assert_vec3_approx(t.truncate(), Vec3::X, EPS);
            assert_eq!(t.w, 1.0);
        }
    }

    #[test]
    fn degenerate_3d_triangle_is_skipped_safely() {
        let positions = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
        ];
        let normals = vec![Vec3::Z; 3];
        let uvs = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(0.0, 1.0),
        ];
        let indices = vec![0, 1, 2];

        let frames = generate_tangent_frames(&positions, &normals, &uvs, &indices).unwrap();
        assert_eq!(frames.len(), 3);
        for frame in frames {
            assert_orthonormal(Vec3::Z, frame);
        }
    }

    #[test]
    fn empty_mesh_returns_empty_vec() {
        let out = generate_tangents(&[], &[], &[], &[]).unwrap();
        assert!(out.is_empty());
    }

    #[test]
    fn validation_errors_are_reported() {
        let pos = vec![Vec3::ZERO; 3];
        let nrm = vec![Vec3::Z; 2];
        let uv = vec![Vec2::ZERO; 3];
        assert_eq!(
            generate_tangents(&pos, &nrm, &uv, &[0, 1, 2]),
            Err(TangentError::LengthMismatch {
                positions: 3,
                normals: 2,
                uvs: 3
            })
        );

        let nrm_ok = vec![Vec3::Z; 3];
        assert_eq!(
            generate_tangents(&pos, &nrm_ok, &uv, &[0, 1]),
            Err(TangentError::InvalidIndexCount(2))
        );

        assert_eq!(
            generate_tangents(&pos, &nrm_ok, &uv, &[0, 1, 5]),
            Err(TangentError::IndexOutOfBounds {
                index: 5,
                vertex_count: 3
            })
        );
    }

    #[test]
    fn slice_wrapper_matches_glam_api() {
        let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let normals = [[0.0, 0.0, 1.0]; 3];
        let uvs = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        let indices = [0, 1, 2];

        let out = generate_tangents_from_slices(&positions, &normals, &uvs, &indices).unwrap();
        assert_eq!(out.len(), 3);
        for t in out {
            assert_vec3_approx(Vec3::new(t[0], t[1], t[2]), Vec3::X, EPS);
            assert_eq!(t[3], 1.0);
        }
    }

    #[test]
    fn tangent_frame_serde_roundtrip() {
        let frame = orthogonalize_tangent(Vec3::Z, Vec3::X, Vec3::Y);
        let json = serde_json::to_string(&frame).unwrap();
        let decoded: TangentFrame = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, frame);
    }
}
