//! Skeletal skinning utilities: bone palette matrix building,
//! dual-quaternion linear blend skinning (DLB), and `MAX_BONES` validation.

use std::fmt;

use glam::{Mat3, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Default maximum number of bones supported in a single GPU skinning palette.
pub const MAX_BONES: usize = 256;

/// Maximum number of bone influences per vertex.
pub const MAX_BONE_INFLUENCES: usize = 4;

const EPSILON: f32 = 1e-6;

/// Errors returned by bone palette validation and skinning operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkinningError {
    /// Bone count exceeded the configured palette limit.
    TooManyBones { count: usize, max: usize },
    /// Parallel input slices had mismatched lengths.
    LengthMismatch {
        field: String,
        expected: usize,
        actual: usize,
    },
    /// A bone referenced a parent index outside `0..bone_count`.
    InvalidParentIndex {
        bone: usize,
        parent: usize,
        bone_count: usize,
    },
    /// A cycle was detected in the bone parent hierarchy.
    CycleDetected { bone: usize },
    /// A vertex referenced a joint index outside the active bone palette.
    JointIndexOutOfBounds { joint: u32, bone_count: usize },
    /// A bone transform contained NaN or infinite values.
    NonFiniteTransform { bone: usize },
    /// Vertex skinning weights were invalid (e.g., negative or non-finite).
    InvalidWeights { reason: String },
}

impl fmt::Display for SkinningError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManyBones { count, max } => {
                write!(f, "bone count {count} exceeds maximum {max}")
            }
            Self::LengthMismatch {
                field,
                expected,
                actual,
            } => write!(
                f,
                "length mismatch for {field}: expected {expected}, got {actual}"
            ),
            Self::InvalidParentIndex {
                bone,
                parent,
                bone_count,
            } => write!(
                f,
                "bone {bone} references invalid parent index {parent} (bone count {bone_count})"
            ),
            Self::CycleDetected { bone } => {
                write!(f, "cycle detected in bone hierarchy involving bone {bone}")
            }
            Self::JointIndexOutOfBounds { joint, bone_count } => {
                write!(
                    f,
                    "joint index {joint} out of bounds for bone count {bone_count}"
                )
            }
            Self::NonFiniteTransform { bone } => {
                write!(f, "bone {bone} contains a non-finite transform component")
            }
            Self::InvalidWeights { reason } => write!(f, "invalid skinning weights: {reason}"),
        }
    }
}

impl std::error::Error for SkinningError {}

/// Validates that `count` fits within [`MAX_BONES`].
pub fn validate_bone_count(count: usize) -> Result<(), SkinningError> {
    validate_bone_count_with_limit(count, MAX_BONES)
}

/// Validates that `count` fits within a custom `max_bones` limit.
pub fn validate_bone_count_with_limit(count: usize, max_bones: usize) -> Result<(), SkinningError> {
    if count > max_bones {
        return Err(SkinningError::TooManyBones {
            count,
            max: max_bones,
        });
    }
    Ok(())
}

/// Validates a vertex's bone indices and weights against `bone_count`.
///
/// Zero-weight entries are skipped for joint bounds checking because unused
/// influence slots commonly store `0` even on empty palettes.
pub fn validate_skin_influence(
    joint_indices: &[u32; MAX_BONE_INFLUENCES],
    weights: &[f32; MAX_BONE_INFLUENCES],
    bone_count: usize,
) -> Result<(), SkinningError> {
    for (&joint, &weight) in joint_indices.iter().zip(weights.iter()) {
        if !weight.is_finite() {
            return Err(SkinningError::InvalidWeights {
                reason: format!("weight {weight} is not finite"),
            });
        }
        if weight < 0.0 {
            return Err(SkinningError::InvalidWeights {
                reason: format!("weight {weight} is negative"),
            });
        }
        if weight > 0.0 && (joint as usize) >= bone_count {
            return Err(SkinningError::JointIndexOutOfBounds { joint, bone_count });
        }
    }
    Ok(())
}

/// Clamps negative or non-finite weights to zero and normalizes the remainder to sum to 1.
///
/// If all weights are zero (or sanitized to zero), returns `[0.0; MAX_BONE_INFLUENCES]`.
pub fn normalize_weights(mut weights: [f32; MAX_BONE_INFLUENCES]) -> [f32; MAX_BONE_INFLUENCES] {
    let mut sum = 0.0_f32;
    for w in &mut weights {
        if !w.is_finite() || *w < 0.0 {
            *w = 0.0;
        }
        sum += *w;
    }

    if sum <= EPSILON {
        return [0.0; MAX_BONE_INFLUENCES];
    }

    let inv = 1.0 / sum;
    for w in &mut weights {
        *w *= inv;
    }
    weights
}

/// Local TRS transform for a single skeleton bone.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BoneTransform {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl BoneTransform {
    /// Identity transform (zero translation, identity rotation, unit scale).
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };

    /// Converts this TRS transform to a column-major 4x4 matrix.
    pub fn to_matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(
            self.scale,
            self.rotation.normalize(),
            self.translation,
        )
    }

    /// Returns `true` if all components are finite.
    pub fn is_finite(&self) -> bool {
        self.translation.is_finite() && self.rotation.is_finite() && self.scale.is_finite()
    }
}

impl Default for BoneTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// Final GPU-ready bone skinning palette containing `global_pose * inverse_bind` matrices.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BonePalette {
    pub matrices: Vec<Mat4>,
}

impl BonePalette {
    /// Returns the number of bones in the palette.
    pub fn len(&self) -> usize {
        self.matrices.len()
    }

    /// Returns `true` if the palette contains no bones.
    pub fn is_empty(&self) -> bool {
        self.matrices.is_empty()
    }

    /// Returns the underlying slice of skinning matrices.
    pub fn as_slice(&self) -> &[Mat4] {
        &self.matrices
    }

    /// Computes the normal matrix for the bone at `index`, if present.
    pub fn normal_matrix(&self, index: usize) -> Option<Mat4> {
        self.matrices.get(index).copied().map(compute_normal_matrix)
    }
}

/// Computes the inverse-transpose upper-left 3x3 normal matrix embedded in a `Mat4`.
///
/// Falls back to identity if the upper-left 3x3 matrix is singular.
pub fn compute_normal_matrix(skin_matrix: Mat4) -> Mat4 {
    let m3 = Mat3::from_mat4(skin_matrix);
    if m3.determinant().abs() <= EPSILON {
        return Mat4::IDENTITY;
    }
    Mat4::from_mat3(m3.inverse().transpose())
}

/// Computes global pose matrices for a bone hierarchy of arbitrary ordering.
///
/// Validates [`MAX_BONES`], slice lengths, parent index bounds, finiteness, and cycles.
pub fn build_global_poses(
    parent_indices: &[Option<usize>],
    local_transforms: &[BoneTransform],
) -> Result<Vec<Mat4>, SkinningError> {
    let bone_count = parent_indices.len();
    validate_bone_count(bone_count)?;

    if local_transforms.len() != bone_count {
        return Err(SkinningError::LengthMismatch {
            field: "local_transforms".to_owned(),
            expected: bone_count,
            actual: local_transforms.len(),
        });
    }

    for (bone, transform) in local_transforms.iter().enumerate() {
        if !transform.is_finite() {
            return Err(SkinningError::NonFiniteTransform { bone });
        }
    }

    for (bone, parent) in parent_indices.iter().enumerate() {
        if let Some(p) = *parent {
            if p >= bone_count {
                return Err(SkinningError::InvalidParentIndex {
                    bone,
                    parent: p,
                    bone_count,
                });
            }
        }
    }

    // 0 = unvisited, 1 = visiting (on active stack), 2 = resolved
    let mut state = vec![0_u8; bone_count];
    let mut globals = vec![Mat4::IDENTITY; bone_count];

    fn resolve(
        bone: usize,
        parent_indices: &[Option<usize>],
        local_transforms: &[BoneTransform],
        state: &mut [u8],
        globals: &mut [Mat4],
    ) -> Result<Mat4, SkinningError> {
        match state[bone] {
            2 => return Ok(globals[bone]),
            1 => return Err(SkinningError::CycleDetected { bone }),
            _ => {}
        }

        state[bone] = 1;
        let local_mat = local_transforms[bone].to_matrix();
        let global_mat = match parent_indices[bone] {
            Some(parent) => {
                let parent_global =
                    resolve(parent, parent_indices, local_transforms, state, globals)?;
                parent_global * local_mat
            }
            None => local_mat,
        };
        globals[bone] = global_mat;
        state[bone] = 2;
        Ok(global_mat)
    }

    for bone in 0..bone_count {
        resolve(
            bone,
            parent_indices,
            local_transforms,
            &mut state,
            &mut globals,
        )?;
    }

    Ok(globals)
}

/// Builds a [`BonePalette`] from precomputed global pose matrices and inverse bind matrices.
pub fn build_bone_palette_from_globals(
    global_poses: &[Mat4],
    inverse_bind_matrices: &[Mat4],
) -> Result<BonePalette, SkinningError> {
    let bone_count = global_poses.len();
    validate_bone_count(bone_count)?;

    if inverse_bind_matrices.len() != bone_count {
        return Err(SkinningError::LengthMismatch {
            field: "inverse_bind_matrices".to_owned(),
            expected: bone_count,
            actual: inverse_bind_matrices.len(),
        });
    }

    let mut matrices = Vec::with_capacity(bone_count);
    for (bone, (&global, &inv_bind)) in global_poses
        .iter()
        .zip(inverse_bind_matrices.iter())
        .enumerate()
    {
        if !global.is_finite() || !inv_bind.is_finite() {
            return Err(SkinningError::NonFiniteTransform { bone });
        }
        matrices.push(global * inv_bind);
    }

    Ok(BonePalette { matrices })
}

/// Builds a [`BonePalette`] directly from hierarchy parent indices, local TRS poses,
/// and inverse bind matrices.
pub fn build_bone_palette(
    parent_indices: &[Option<usize>],
    local_transforms: &[BoneTransform],
    inverse_bind_matrices: &[Mat4],
) -> Result<BonePalette, SkinningError> {
    let globals = build_global_poses(parent_indices, local_transforms)?;
    build_bone_palette_from_globals(&globals, inverse_bind_matrices)
}

/// Skins a vertex position and normal using standard linear blend skinning (LBS).
pub fn skin_vertex_lbs(
    position: Vec3,
    normal: Vec3,
    joint_indices: [u32; MAX_BONE_INFLUENCES],
    weights: [f32; MAX_BONE_INFLUENCES],
    palette: &BonePalette,
) -> Result<(Vec3, Vec3), SkinningError> {
    validate_bone_count(palette.len())?;
    validate_skin_influence(&joint_indices, &weights, palette.len())?;

    let mut blended_pos = Vec3::ZERO;
    let mut blended_nrm = Vec3::ZERO;
    let mut total_weight = 0.0_f32;

    for (&joint, &weight) in joint_indices.iter().zip(weights.iter()) {
        if weight == 0.0 {
            continue;
        }
        let skin_mat = palette.matrices[joint as usize];
        let nrm_mat = Mat3::from_mat4(compute_normal_matrix(skin_mat));
        blended_pos += skin_mat.transform_point3(position) * weight;
        blended_nrm += (nrm_mat * normal) * weight;
        total_weight += weight;
    }

    if total_weight <= EPSILON {
        return Ok((position, normal.normalize_or_zero()));
    }

    let inv_w = 1.0 / total_weight;
    Ok((
        blended_pos * inv_w,
        (blended_nrm * inv_w).normalize_or_zero(),
    ))
}

/// Unit dual quaternion representing a rigid 3D transform (rotation + translation).
///
/// Dual quaternions preserve volume under blending better than linear blend skinning
/// matrices and avoid the classic candy-wrapper collapse on twisting joints.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DualQuat {
    /// Real (rotation) quaternion.
    pub real: Quat,
    /// Dual (translation-encoding) quaternion.
    pub dual: Quat,
}

impl DualQuat {
    /// Identity dual quaternion (no rotation, zero translation).
    pub const IDENTITY: Self = Self {
        real: Quat::IDENTITY,
        dual: Quat::from_xyzw(0.0, 0.0, 0.0, 0.0),
    };

    /// Creates a dual quaternion from raw real and dual parts.
    pub const fn new(real: Quat, dual: Quat) -> Self {
        Self { real, dual }
    }

    /// Constructs a unit dual quaternion from a rotation quaternion and translation vector.
    pub fn from_rotation_translation(rotation: Quat, translation: Vec3) -> Self {
        let r = rotation.normalize();
        let t = Quat::from_xyzw(translation.x, translation.y, translation.z, 0.0);
        let d = (t * r) * 0.5;
        Self { real: r, dual: d }
    }

    /// Extracts the rigid (rotation + translation) component of a matrix into a [`DualQuat`].
    ///
    /// Non-rigid scale and shear components cannot be represented by a unit dual quaternion
    /// and are discarded.
    pub fn from_matrix(mat: Mat4) -> Self {
        let (_scale, rotation, translation) = mat.to_scale_rotation_translation();
        Self::from_rotation_translation(rotation, translation)
    }

    /// Returns a normalized unit dual quaternion with `real.dot(dual) == 0`.
    ///
    /// Returns [`Self::IDENTITY`] if the real part has near-zero length or is non-finite.
    pub fn normalized(&self) -> Self {
        let len = self.real.length();
        if !len.is_finite() || len <= EPSILON {
            return Self::IDENTITY;
        }
        let inv_len = 1.0 / len;
        let real = self.real * inv_len;
        let mut dual = self.dual * inv_len;
        // Project out any component along `real` to enforce unit dual-quaternion orthogonality.
        let dot = real.dot(dual);
        dual = dual - real * dot;
        Self { real, dual }
    }

    /// Extracts the normalized rotation quaternion and translation vector.
    pub fn to_rotation_translation(&self) -> (Quat, Vec3) {
        let unit = self.normalized();
        let t_quat = (unit.dual * unit.real.conjugate()) * 2.0;
        (unit.real, Vec3::new(t_quat.x, t_quat.y, t_quat.z))
    }

    /// Converts this dual quaternion to a rigid 4x4 transformation matrix.
    pub fn to_matrix(&self) -> Mat4 {
        let (rotation, translation) = self.to_rotation_translation();
        Mat4::from_rotation_translation(rotation, translation)
    }

    /// Composes two dual quaternions (`self` applied after `rhs`).
    pub fn mul_dq(self, rhs: Self) -> Self {
        Self {
            real: self.real * rhs.real,
            dual: self.real * rhs.dual + self.dual * rhs.real,
        }
    }

    /// Transforms a 3D point by this dual quaternion's rigid transform.
    pub fn transform_point(&self, point: Vec3) -> Vec3 {
        let (rotation, translation) = self.to_rotation_translation();
        rotation * point + translation
    }

    /// Transforms a 3D direction vector (rotation only) by this dual quaternion.
    pub fn transform_vector(&self, vector: Vec3) -> Vec3 {
        self.normalized().real * vector
    }

    /// Returns `true` if all components of both quaternions are finite.
    pub fn is_finite(&self) -> bool {
        self.real.is_finite() && self.dual.is_finite()
    }
}

impl Default for DualQuat {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// Builds a palette of [`DualQuat`] skinning transforms from a bone hierarchy.
pub fn build_dual_quat_palette(
    parent_indices: &[Option<usize>],
    local_transforms: &[BoneTransform],
    inverse_bind_matrices: &[Mat4],
) -> Result<Vec<DualQuat>, SkinningError> {
    let palette = build_bone_palette(parent_indices, local_transforms, inverse_bind_matrices)?;
    Ok(palette
        .matrices
        .into_iter()
        .map(DualQuat::from_matrix)
        .collect())
}

/// Blends dual quaternions with hemisphere (antipodality) sign correction (DLB).
///
/// Ensures all contributing dual quaternions lie in the same hemisphere as the first
/// non-zero-weighted reference before linearly blending and re-normalizing.
pub fn blend_dual_quats(
    dual_quats: &[DualQuat],
    weights: &[f32],
) -> Result<DualQuat, SkinningError> {
    if dual_quats.len() != weights.len() {
        return Err(SkinningError::LengthMismatch {
            field: "weights".to_owned(),
            expected: dual_quats.len(),
            actual: weights.len(),
        });
    }

    let mut reference: Option<Quat> = None;
    let mut real_sum = Quat::from_xyzw(0.0, 0.0, 0.0, 0.0);
    let mut dual_sum = Quat::from_xyzw(0.0, 0.0, 0.0, 0.0);
    let mut total_weight = 0.0_f32;

    for (&dq, &w) in dual_quats.iter().zip(weights.iter()) {
        if !w.is_finite() {
            return Err(SkinningError::InvalidWeights {
                reason: format!("weight {w} is not finite"),
            });
        }
        if w < 0.0 {
            return Err(SkinningError::InvalidWeights {
                reason: format!("weight {w} is negative"),
            });
        }
        if w == 0.0 {
            continue;
        }

        let ref_q = *reference.get_or_insert(dq.real);
        let sign = if ref_q.dot(dq.real) < 0.0 {
            -1.0_f32
        } else {
            1.0_f32
        };
        let sw = sign * w;

        real_sum = real_sum + dq.real * sw;
        dual_sum = dual_sum + dq.dual * sw;
        total_weight += w;
    }

    if total_weight <= EPSILON {
        return Ok(DualQuat::IDENTITY);
    }

    Ok(DualQuat::new(real_sum, dual_sum).normalized())
}

/// Skins a vertex position and normal using dual-quaternion linear blend skinning (DLB).
pub fn skin_vertex_dlb(
    position: Vec3,
    normal: Vec3,
    joint_indices: [u32; MAX_BONE_INFLUENCES],
    weights: [f32; MAX_BONE_INFLUENCES],
    palette: &[DualQuat],
) -> Result<(Vec3, Vec3), SkinningError> {
    validate_bone_count(palette.len())?;
    validate_skin_influence(&joint_indices, &weights, palette.len())?;

    let mut dqs = [DualQuat::IDENTITY; MAX_BONE_INFLUENCES];
    for (slot, (&joint, &weight)) in dqs.iter_mut().zip(joint_indices.iter().zip(weights.iter())) {
        if weight > 0.0 {
            *slot = palette[joint as usize];
        }
    }

    let blended = blend_dual_quats(&dqs, &weights)?;
    let skinned_pos = blended.transform_point(position);
    let skinned_nrm = blended.transform_vector(normal).normalize_or_zero();
    Ok((skinned_pos, skinned_nrm))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, PI};

    fn assert_vec3_approx(a: Vec3, b: Vec3, eps: f32) {
        assert!(
            (a - b).length() <= eps,
            "expected {a:?} ≈ {b:?} (diff {}, eps {eps})",
            (a - b).length()
        );
    }

    #[test]
    fn validate_bone_count_bounds() {
        assert!(validate_bone_count(0).is_ok());
        assert!(validate_bone_count(MAX_BONES).is_ok());
        assert_eq!(
            validate_bone_count(MAX_BONES + 1),
            Err(SkinningError::TooManyBones {
                count: MAX_BONES + 1,
                max: MAX_BONES,
            })
        );
        assert!(validate_bone_count_with_limit(4, 4).is_ok());
        assert!(validate_bone_count_with_limit(5, 4).is_err());
    }

    #[test]
    fn validate_skin_influence_skips_zero_weights() {
        assert!(validate_skin_influence(&[99, 0, 0, 0], &[0.0, 0.0, 0.0, 0.0], 2).is_ok());
        assert_eq!(
            validate_skin_influence(&[2, 0, 0, 0], &[1.0, 0.0, 0.0, 0.0], 2),
            Err(SkinningError::JointIndexOutOfBounds {
                joint: 2,
                bone_count: 2,
            })
        );
        assert!(validate_skin_influence(&[0, 0, 0, 0], &[-0.1, 1.0, 0.0, 0.0], 2).is_err());
        assert!(validate_skin_influence(&[0, 0, 0, 0], &[f32::NAN, 0.0, 0.0, 0.0], 2).is_err());
    }

    #[test]
    fn normalize_weights_handles_edge_cases() {
        let norm = normalize_weights([2.0, 2.0, 0.0, 0.0]);
        assert!((norm[0] - 0.5).abs() < 1e-6);
        assert!((norm[1] - 0.5).abs() < 1e-6);

        let sanitized = normalize_weights([-1.0, f32::NAN, 3.0, 1.0]);
        assert_eq!(sanitized[0], 0.0);
        assert_eq!(sanitized[1], 0.0);
        assert!((sanitized[2] - 0.75).abs() < 1e-6);
        assert!((sanitized[3] - 0.25).abs() < 1e-6);

        assert_eq!(normalize_weights([0.0; 4]), [0.0; 4]);
    }

    #[test]
    fn build_bone_palette_unordered_hierarchy() {
        // Child listed before parent to verify arbitrary hierarchy order support.
        let parents = [Some(1), None];
        let locals = [
            BoneTransform {
                translation: Vec3::new(0.0, 2.0, 0.0),
                rotation: Quat::IDENTITY,
                scale: Vec3::ONE,
            },
            BoneTransform {
                translation: Vec3::new(1.0, 0.0, 0.0),
                rotation: Quat::from_rotation_z(FRAC_PI_2),
                scale: Vec3::ONE,
            },
        ];
        let inv_binds = [Mat4::IDENTITY, Mat4::IDENTITY];

        let palette = build_bone_palette(&parents, &locals, &inv_binds).unwrap();
        assert_eq!(palette.len(), 2);

        // Local (0, 2, 0) rotated +90 deg around Z is (-2, 0, 0), plus root (1, 0, 0) => (-1, 0, 0).
        let child_origin = palette.matrices[0].transform_point3(Vec3::ZERO);
        assert_vec3_approx(child_origin, Vec3::new(-1.0, 0.0, 0.0), 1e-5);
    }

    #[test]
    fn build_global_poses_detects_cycles_and_invalid_parents() {
        let transforms = [BoneTransform::IDENTITY, BoneTransform::IDENTITY];
        let cycle = [Some(1), Some(0)];
        assert!(matches!(
            build_global_poses(&cycle, &transforms),
            Err(SkinningError::CycleDetected { .. })
        ));

        let bad_parent = [Some(5), None];
        assert_eq!(
            build_global_poses(&bad_parent, &transforms),
            Err(SkinningError::InvalidParentIndex {
                bone: 0,
                parent: 5,
                bone_count: 2,
            })
        );

        let mismatch = [BoneTransform::IDENTITY];
        assert!(matches!(
            build_global_poses(&[None, Some(0)], &mismatch),
            Err(SkinningError::LengthMismatch { .. })
        ));
    }

    #[test]
    fn build_bone_palette_rejects_non_finite_and_oversized() {
        let bad = [BoneTransform {
            translation: Vec3::new(f32::INFINITY, 0.0, 0.0),
            ..BoneTransform::IDENTITY
        }];
        assert_eq!(
            build_bone_palette(&[None], &bad, &[Mat4::IDENTITY]),
            Err(SkinningError::NonFiniteTransform { bone: 0 })
        );

        let too_many_parents = vec![None; MAX_BONES + 1];
        let too_many_locals = vec![BoneTransform::IDENTITY; MAX_BONES + 1];
        let too_many_inv = vec![Mat4::IDENTITY; MAX_BONES + 1];
        assert_eq!(
            build_bone_palette(&too_many_parents, &too_many_locals, &too_many_inv),
            Err(SkinningError::TooManyBones {
                count: MAX_BONES + 1,
                max: MAX_BONES,
            })
        );
    }

    #[test]
    fn dual_quat_roundtrip_and_composition() {
        let rot = Quat::from_rotation_y(FRAC_PI_2);
        let trans = Vec3::new(3.0, -4.0, 5.0);
        let dq = DualQuat::from_rotation_translation(rot, trans);

        let (out_rot, out_trans) = dq.to_rotation_translation();
        assert!((out_rot.dot(rot).abs() - 1.0).abs() < 1e-6);
        assert_vec3_approx(out_trans, trans, 1e-5);

        let point = Vec3::new(1.0, 2.0, 3.0);
        assert_vec3_approx(dq.transform_point(point), rot * point + trans, 1e-5);

        let dq2 = DualQuat::from_rotation_translation(
            Quat::from_rotation_x(0.4),
            Vec3::new(0.0, 1.0, -2.0),
        );
        let composed = dq.mul_dq(dq2);
        let mat_composed = dq.to_matrix() * dq2.to_matrix();
        assert_vec3_approx(
            composed.transform_point(point),
            mat_composed.transform_point3(point),
            1e-4,
        );
    }

    #[test]
    fn dual_quat_blend_handles_antipodal_quaternions() {
        let dq_a = DualQuat::from_rotation_translation(Quat::IDENTITY, Vec3::new(0.0, 0.0, 0.0));
        // Negated dual quaternion represents the exact same transform.
        let dq_b = DualQuat::new(-dq_a.real, -dq_a.dual);

        let blended = blend_dual_quats(&[dq_a, dq_b], &[0.5, 0.5]).unwrap();
        assert_vec3_approx(blended.transform_point(Vec3::X), Vec3::X, 1e-5);
    }

    #[test]
    fn dlb_preserves_radius_on_twist_vs_lbs_collapse() {
        // Classic candy-wrapper test: 180-degree twist around the X axis blended 50/50.
        let id = DualQuat::IDENTITY;
        let twist = DualQuat::from_rotation_translation(Quat::from_rotation_x(PI), Vec3::ZERO);

        let point = Vec3::new(0.0, 1.0, 0.0);
        let normal = Vec3::Y;

        let (dlb_pos, dlb_nrm) = skin_vertex_dlb(
            point,
            normal,
            [0, 1, 0, 0],
            [0.5, 0.5, 0.0, 0.0],
            &[id, twist],
        )
        .unwrap();

        // DLB preserves the radial length of 1.0 at the 90-degree midpoint.
        assert!((dlb_pos.length() - 1.0).abs() < 1e-5);
        assert!((dlb_nrm.length() - 1.0).abs() < 1e-5);

        // LBS shrinks the midpoint to the axis origin.
        let palette = BonePalette {
            matrices: vec![id.to_matrix(), twist.to_matrix()],
        };
        let (lbs_pos, _) =
            skin_vertex_lbs(point, normal, [0, 1, 0, 0], [0.5, 0.5, 0.0, 0.0], &palette).unwrap();
        assert!(lbs_pos.length() < 1e-4);
    }

    #[test]
    fn dual_quat_serde_roundtrip() {
        let dq = DualQuat::from_rotation_translation(
            Quat::from_rotation_z(0.75),
            Vec3::new(1.5, 2.5, -3.5),
        );
        let json = serde_json::to_string(&dq).unwrap();
        let decoded: DualQuat = serde_json::from_str(&json).unwrap();
        assert_vec3_approx(
            decoded.transform_point(Vec3::ONE),
            dq.transform_point(Vec3::ONE),
            1e-5,
        );
    }

    #[test]
    fn blend_dual_quats_zero_weights_and_mismatch() {
        let dq = DualQuat::from_rotation_translation(Quat::IDENTITY, Vec3::new(2.0, 0.0, 0.0));
        assert_eq!(blend_dual_quats(&[dq], &[0.0]).unwrap(), DualQuat::IDENTITY);
        assert!(matches!(
            blend_dual_quats(&[dq], &[0.5, 0.5]),
            Err(SkinningError::LengthMismatch { .. })
        ));
    }
}
