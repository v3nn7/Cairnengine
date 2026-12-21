//! Cylindrical and spherical camera-facing billboard quad builders and a grass blade arc generator.
//!
//! All geometry uses a right-handed coordinate system and counter-clockwise (CCW) front-face
//! winding when viewed from the front (`+forward`).

use glam::{Mat3, Mat4, Vec2, Vec3};
use serde::{Deserialize, Serialize};

const EPSILON: f32 = 1e-6;

/// Billboarding constraint mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BillboardMode {
    /// Fully faces the camera in all three axes.
    #[default]
    Spherical,
    /// Rotates around a fixed `up` axis to face the camera horizontally.
    Cylindrical,
}

/// Orthonormal right-handed basis for a billboard quad.
///
/// Satisfies `right.cross(up) == forward`, where `forward` points from the billboard
/// toward the camera (i.e. the quad's front-face normal).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BillboardBasis {
    pub right: Vec3,
    pub up: Vec3,
    pub forward: Vec3,
}

impl BillboardBasis {
    /// Converts this basis to a 3x3 rotation matrix whose columns are `[right, up, forward]`.
    #[inline]
    pub fn to_mat3(self) -> Mat3 {
        Mat3::from_cols(self.right, self.up, self.forward)
    }

    /// Builds a model matrix combining `center`, non-uniform XY `size`, and this basis.
    #[inline]
    pub fn to_transform(self, center: Vec3, size: Vec2) -> Mat4 {
        Mat4::from_cols(
            (self.right * size.x).extend(0.0),
            (self.up * size.y).extend(0.0),
            self.forward.extend(0.0),
            center.extend(1.0),
        )
    }
}

/// Single vertex produced by billboard and grass blade generators.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BillboardVertex {
    pub position: Vec3,
    pub normal: Vec3,
    pub uv: Vec2,
}

/// Parameters for building a billboard quad with custom pivot anchor and UV sub-rect.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BillboardParams {
    pub center: Vec3,
    pub size: Vec2,
    pub mode: BillboardMode,
    /// Pivot anchor in normalized quad space: `(0.5, 0.5)` is centered, `(0.5, 0.0)` is bottom-center.
    pub anchor: Vec2,
    /// Lower-left UV coordinate (or top-left if `uv_min.y > uv_max.y`).
    pub uv_min: Vec2,
    /// Upper-right UV coordinate.
    pub uv_max: Vec2,
}

impl BillboardParams {
    /// Centered pivot anchor `(0.5, 0.5)`.
    pub const ANCHOR_CENTER: Vec2 = Vec2::new(0.5, 0.5);
    /// Bottom-centered pivot anchor `(0.5, 0.0)`, useful for grounded sprites and foliage.
    pub const ANCHOR_BOTTOM_CENTER: Vec2 = Vec2::new(0.5, 0.0);

    /// Creates centered billboard parameters with full `[0, 1]` UV bounds (WGPU top-left origin: `v=0` at top, `v=1` at bottom).
    pub fn new(center: Vec3, size: Vec2, mode: BillboardMode) -> Self {
        Self {
            center,
            size,
            mode,
            anchor: Self::ANCHOR_CENTER,
            uv_min: Vec2::new(0.0, 1.0),
            uv_max: Vec2::new(1.0, 0.0),
        }
    }

    /// Overrides the pivot anchor.
    #[must_use]
    pub fn with_anchor(mut self, anchor: Vec2) -> Self {
        self.anchor = anchor;
        self
    }

    /// Overrides the UV rectangle `(bottom_left_uv, top_right_uv)`.
    #[must_use]
    pub fn with_uv_rect(mut self, uv_min: Vec2, uv_max: Vec2) -> Self {
        self.uv_min = uv_min;
        self.uv_max = uv_max;
        self
    }
}

/// Generated billboard quad with 4 vertices and 6 indices (2 CCW triangles).
///
/// Vertex order: `[bottom_left, bottom_right, top_right, top_left]`.
/// Index order: `[0, 1, 2, 0, 2, 3]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BillboardQuad {
    pub vertices: [BillboardVertex; 4],
    pub indices: [u32; 6],
    pub basis: BillboardBasis,
}

impl BillboardQuad {
    /// Returns the unit geometric normal computed from the first triangle (`v0, v1, v2`).
    pub fn triangle_normal(&self) -> Vec3 {
        let e1 = self.vertices[1].position - self.vertices[0].position;
        let e2 = self.vertices[2].position - self.vertices[0].position;
        e1.cross(e2).normalize_or_zero()
    }

    /// Converts this quad into an owned [`BillboardMesh`].
    pub fn to_mesh(&self) -> BillboardMesh {
        BillboardMesh {
            vertices: self.vertices.to_vec(),
            indices: self.indices.to_vec(),
        }
    }
}

/// Indexed mesh buffer for batched billboards or grass blades.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BillboardMesh {
    pub vertices: Vec<BillboardVertex>,
    pub indices: Vec<u32>,
}

impl BillboardMesh {
    /// Creates an empty mesh buffer.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` if there are no vertices or indices.
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty() || self.indices.is_empty()
    }

    /// Returns the number of triangles in this mesh.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Appends a single billboard quad, rebasing its triangle indices.
    pub fn append_quad(&mut self, quad: &BillboardQuad) {
        let base = self.vertices.len() as u32;
        self.vertices.extend_from_slice(&quad.vertices);
        self.indices.extend(quad.indices.iter().map(|i| i + base));
    }

    /// Appends another mesh, rebasing its triangle indices.
    pub fn append(&mut self, other: &BillboardMesh) {
        let base = self.vertices.len() as u32;
        self.vertices.extend_from_slice(&other.vertices);
        self.indices.extend(other.indices.iter().map(|i| i + base));
    }
}

/// Computes a fallback unit vector guaranteed to be perpendicular to `axis`.
fn orthogonal_fallback(axis: Vec3) -> Vec3 {
    let candidate = if axis.dot(Vec3::Z).abs() < 0.99 {
        Vec3::Z
    } else {
        Vec3::X
    };
    (candidate - axis * candidate.dot(axis)).normalize_or(Vec3::X)
}

/// Computes an orthonormal spherical billboard basis facing `camera_pos` from `center`.
///
/// Falls back cleanly when `camera_pos == center` or when `camera_up` is collinear with
/// the view direction.
pub fn spherical_basis(center: Vec3, camera_pos: Vec3, camera_up: Vec3) -> BillboardBasis {
    let to_cam = camera_pos - center;
    let forward = if to_cam.length_squared() > EPSILON * EPSILON {
        to_cam.normalize()
    } else {
        Vec3::Z
    };

    let up_hint = if camera_up.length_squared() > EPSILON * EPSILON {
        camera_up.normalize()
    } else {
        Vec3::Y
    };

    let right_raw = up_hint.cross(forward);
    let right = if right_raw.length_squared() > EPSILON * EPSILON {
        right_raw.normalize()
    } else {
        let fallback_up = orthogonal_fallback(forward);
        fallback_up.cross(forward).normalize()
    };

    let up = forward.cross(right).normalize();
    BillboardBasis { right, up, forward }
}

/// Computes an orthonormal cylindrical billboard basis locked to `world_up`.
///
/// The billboard's `up` axis always matches the normalized `world_up` (defaulting to `+Y`
/// if degenerate), while `right` and `forward` rotate around `world_up` to face `camera_pos`.
pub fn cylindrical_basis(center: Vec3, camera_pos: Vec3, world_up: Vec3) -> BillboardBasis {
    let up = if world_up.length_squared() > EPSILON * EPSILON {
        world_up.normalize()
    } else {
        Vec3::Y
    };

    let to_cam = camera_pos - center;
    let projected = to_cam - up * to_cam.dot(up);
    let forward = if projected.length_squared() > EPSILON * EPSILON {
        projected.normalize()
    } else {
        orthogonal_fallback(up)
    };

    let right = up.cross(forward).normalize();
    BillboardBasis { right, up, forward }
}

/// Builds a quad from a precomputed [`BillboardBasis`], anchor, and UV rectangle.
pub fn build_quad_from_basis(
    center: Vec3,
    size: Vec2,
    basis: BillboardBasis,
    anchor: Vec2,
    uv_min: Vec2,
    uv_max: Vec2,
) -> BillboardQuad {
    let left = -anchor.x * size.x;
    let right_x = (1.0 - anchor.x) * size.x;
    let bottom = -anchor.y * size.y;
    let top = (1.0 - anchor.y) * size.y;

    let bl = center + basis.right * left + basis.up * bottom;
    let br = center + basis.right * right_x + basis.up * bottom;
    let tr = center + basis.right * right_x + basis.up * top;
    let tl = center + basis.right * left + basis.up * top;

    let n = basis.forward;
    let vertices = [
        BillboardVertex {
            position: bl,
            normal: n,
            uv: Vec2::new(uv_min.x, uv_min.y),
        },
        BillboardVertex {
            position: br,
            normal: n,
            uv: Vec2::new(uv_max.x, uv_min.y),
        },
        BillboardVertex {
            position: tr,
            normal: n,
            uv: Vec2::new(uv_max.x, uv_max.y),
        },
        BillboardVertex {
            position: tl,
            normal: n,
            uv: Vec2::new(uv_min.x, uv_max.y),
        },
    ];

    BillboardQuad {
        vertices,
        indices: [0, 1, 2, 0, 2, 3],
        basis,
    }
}

/// Builds a centered spherical camera-facing billboard quad.
pub fn build_spherical_quad(
    center: Vec3,
    size: Vec2,
    camera_pos: Vec3,
    camera_up: Vec3,
) -> BillboardQuad {
    let params = BillboardParams::new(center, size, BillboardMode::Spherical);
    build_billboard_quad(&params, camera_pos, camera_up)
}

/// Builds a centered cylindrical billboard quad locked to `world_up`.
pub fn build_cylindrical_quad(
    center: Vec3,
    size: Vec2,
    camera_pos: Vec3,
    world_up: Vec3,
) -> BillboardQuad {
    let params = BillboardParams::new(center, size, BillboardMode::Cylindrical);
    build_billboard_quad(&params, camera_pos, world_up)
}

/// Builds a billboard quad from full [`BillboardParams`].
///
/// For [`BillboardMode::Spherical`], `up` is treated as the camera's up vector.
/// For [`BillboardMode::Cylindrical`], `up` is treated as the locked world up axis.
pub fn build_billboard_quad(params: &BillboardParams, camera_pos: Vec3, up: Vec3) -> BillboardQuad {
    let basis = match params.mode {
        BillboardMode::Spherical => spherical_basis(params.center, camera_pos, up),
        BillboardMode::Cylindrical => cylindrical_basis(params.center, camera_pos, up),
    };
    build_quad_from_basis(
        params.center,
        params.size,
        basis,
        params.anchor,
        params.uv_min,
        params.uv_max,
    )
}

/// Batches multiple billboard instances into a single indexed [`BillboardMesh`].
pub fn build_billboard_batch(
    instances: &[BillboardParams],
    camera_pos: Vec3,
    up: Vec3,
) -> BillboardMesh {
    let mut mesh = BillboardMesh {
        vertices: Vec::with_capacity(instances.len() * 4),
        indices: Vec::with_capacity(instances.len() * 6),
    };
    for params in instances {
        let quad = build_billboard_quad(params, camera_pos, up);
        mesh.append_quad(&quad);
    }
    mesh
}

/// Configuration for generating a single curved grass blade arc.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GrassBladeParams {
    /// Root position of the blade in world space.
    pub base: Vec3,
    /// Vertical extent of the blade along `up`.
    pub height: f32,
    /// Width at the base (`t = 0`).
    pub base_width: f32,
    /// Width at the tip (`t = 1`). When `<= 0.0`, a single pointed tip vertex is emitted.
    pub tip_width: f32,
    /// Number of vertical segments along the spine (clamped to `>= 1`).
    pub segments: u32,
    /// Forward bend offset at the tip along the horizontal `facing` direction.
    pub bend: f32,
    /// Lateral lean offset at the tip along the blade's `right` direction.
    pub lean: f32,
    /// Initial horizontal facing direction of the blade.
    pub facing: Vec3,
    /// Growth up axis (normalized automatically; defaults to `+Y`).
    pub up: Vec3,
    /// Total helical twist in radians from base (`0`) to tip (`twist_radians`).
    pub twist_radians: f32,
    /// Taper curve exponent (`1.0` = linear, `< 1.0` = fuller midsection, `> 1.0` = sharper taper).
    pub width_curve: f32,
}

impl Default for GrassBladeParams {
    fn default() -> Self {
        Self {
            base: Vec3::ZERO,
            height: 0.6,
            base_width: 0.06,
            tip_width: 0.0,
            segments: 4,
            bend: 0.15,
            lean: 0.0,
            facing: Vec3::Z,
            up: Vec3::Y,
            twist_radians: 0.0,
            width_curve: 1.0,
        }
    }
}

/// Generated geometry for a single grass blade arc.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GrassBladeArc {
    pub vertices: Vec<BillboardVertex>,
    pub indices: Vec<u32>,
    /// Centerline spine positions from root (`index 0`) to tip (`index segments`).
    pub spine_points: Vec<Vec3>,
}

impl GrassBladeArc {
    /// Returns the tip position along the spine.
    pub fn tip_position(&self) -> Vec3 {
        self.spine_points.last().copied().unwrap_or(Vec3::ZERO)
    }

    /// Returns the number of triangles in this blade.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Converts this blade into a [`BillboardMesh`].
    pub fn to_mesh(&self) -> BillboardMesh {
        BillboardMesh {
            vertices: self.vertices.clone(),
            indices: self.indices.clone(),
        }
    }
}

/// Generates a curved grass blade arc mesh.
///
/// The spine follows a smooth quadratic arc:
/// `P(t) = base + up * (height * t) + forward * (bend * t^2) + right * (lean * t^2)`.
///
/// - When `tip_width <= 0.0`, the final segment closes to a single pointed tip vertex
///   (`2 * segments + 1` vertices, `2 * segments - 1` triangles).
/// - When `tip_width > 0.0`, every row has 2 vertices
///   (`2 * (segments + 1)` vertices, `2 * segments` triangles).
/// - UVs range from `u = 0.0` (left) to `u = 1.0` (right) with `u = 0.5` at a pointed tip,
///   and `v = 0.0` (root) to `v = 1.0` (tip).
pub fn generate_grass_blade(params: &GrassBladeParams) -> GrassBladeArc {
    let segments = params.segments.max(1);
    let height = params.height.max(0.0);
    let base_width = params.base_width.max(0.0);
    let tip_width = params.tip_width.max(0.0);
    let width_curve = params.width_curve.max(0.01);
    let pointed_tip = tip_width <= 0.0;

    let up = if params.up.length_squared() > EPSILON * EPSILON {
        params.up.normalize()
    } else {
        Vec3::Y
    };

    let proj_facing = params.facing - up * params.facing.dot(up);
    let forward = if proj_facing.length_squared() > EPSILON * EPSILON {
        proj_facing.normalize()
    } else {
        orthogonal_fallback(up)
    };
    let right = up.cross(forward).normalize();

    let vertex_count = if pointed_tip {
        (2 * segments + 1) as usize
    } else {
        (2 * (segments + 1)) as usize
    };
    let index_count = if pointed_tip {
        ((2 * segments - 1) * 3) as usize
    } else {
        (2 * segments * 3) as usize
    };

    let mut vertices = Vec::with_capacity(vertex_count);
    let mut indices = Vec::with_capacity(index_count);
    let mut spine_points = Vec::with_capacity((segments + 1) as usize);

    for i in 0..=segments {
        let t = i as f32 / segments as f32;
        let t2 = t * t;

        let spine = params.base
            + up * (height * t)
            + forward * (params.bend * t2)
            + right * (params.lean * t2);
        spine_points.push(spine);

        let tangent_raw =
            up * height + forward * (2.0 * params.bend * t) + right * (2.0 * params.lean * t);
        let tangent = if tangent_raw.length_squared() > EPSILON * EPSILON {
            tangent_raw.normalize()
        } else {
            up
        };

        let twist = params.twist_radians * t;
        let (sin_t, cos_t) = twist.sin_cos();
        let twisted_right_raw = right * cos_t + forward * sin_t;
        // Project onto plane perpendicular to tangent for a clean normal/width frame.
        let ortho_right = twisted_right_raw - tangent * twisted_right_raw.dot(tangent);
        let row_right = if ortho_right.length_squared() > EPSILON * EPSILON {
            ortho_right.normalize()
        } else {
            orthogonal_fallback(tangent)
        };
        let normal = row_right.cross(tangent).normalize_or(forward);

        if pointed_tip && i == segments {
            vertices.push(BillboardVertex {
                position: spine,
                normal,
                uv: Vec2::new(0.5, 1.0),
            });
        } else {
            let taper = (1.0 - t).powf(width_curve);
            let half_w = 0.5 * (tip_width + (base_width - tip_width) * taper);
            vertices.push(BillboardVertex {
                position: spine - row_right * half_w,
                normal,
                uv: Vec2::new(0.0, t),
            });
            vertices.push(BillboardVertex {
                position: spine + row_right * half_w,
                normal,
                uv: Vec2::new(1.0, t),
            });
        }
    }

    for i in 0..segments {
        let bl = 2 * i;
        let br = bl + 1;
        if pointed_tip && i == segments - 1 {
            let tip = bl + 2;
            indices.extend_from_slice(&[bl, br, tip]);
        } else {
            let tl = bl + 2;
            let tr = bl + 3;
            indices.extend_from_slice(&[bl, br, tr, bl, tr, tl]);
        }
    }

    GrassBladeArc {
        vertices,
        indices,
        spine_points,
    }
}

/// Small deterministic SplitMix64 helper for clump generation (no external RNG dependency).
struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) * (1.0 / ((1u32 << 24) as f32))
    }
}

/// Generates a deterministic clump of grass blades distributed within `radius` around `center`.
pub fn generate_grass_clump(
    center: Vec3,
    count: usize,
    radius: f32,
    template: &GrassBladeParams,
    seed: u64,
) -> BillboardMesh {
    let mut rng = SplitMix64(seed);
    let mut mesh = BillboardMesh::new();

    let up = if template.up.length_squared() > EPSILON * EPSILON {
        template.up.normalize()
    } else {
        Vec3::Y
    };
    let basis_fwd = {
        let p = template.facing - up * template.facing.dot(up);
        if p.length_squared() > EPSILON * EPSILON {
            p.normalize()
        } else {
            orthogonal_fallback(up)
        }
    };
    let basis_right = up.cross(basis_fwd).normalize();
    let r_max = radius.max(0.0);

    for _ in 0..count {
        let angle = rng.next_f32() * std::f32::consts::TAU;
        let dist = rng.next_f32().sqrt() * r_max;
        let (sin_a, cos_a) = angle.sin_cos();
        let offset = (basis_fwd * cos_a + basis_right * sin_a) * dist;

        let yaw = rng.next_f32() * std::f32::consts::TAU;
        let (sin_y, cos_y) = yaw.sin_cos();
        let facing = basis_fwd * cos_y + basis_right * sin_y;

        let height_scale = 0.75 + rng.next_f32() * 0.5;
        let bend_scale = 0.6 + rng.next_f32() * 0.8;

        let blade_params = GrassBladeParams {
            base: center + offset,
            height: template.height * height_scale,
            bend: template.bend * bend_scale,
            facing,
            up,
            ..*template
        };
        let blade = generate_grass_blade(&blade_params);
        mesh.append(&blade.to_mesh());
    }

    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_vec3_close(a: Vec3, b: Vec3, tol: f32) {
        assert!(
            (a - b).length() <= tol,
            "expected {a:?} ≈ {b:?} (diff={})",
            (a - b).length()
        );
    }

    fn assert_orthonormal_rh(basis: BillboardBasis, tol: f32) {
        assert!((basis.right.length() - 1.0).abs() <= tol);
        assert!((basis.up.length() - 1.0).abs() <= tol);
        assert!((basis.forward.length() - 1.0).abs() <= tol);
        assert!(basis.right.dot(basis.up).abs() <= tol);
        assert!(basis.right.dot(basis.forward).abs() <= tol);
        assert!(basis.up.dot(basis.forward).abs() <= tol);
        assert_vec3_close(basis.right.cross(basis.up), basis.forward, tol);
    }

    #[test]
    fn spherical_basis_faces_camera_and_is_orthonormal() {
        let center = Vec3::new(1.0, 2.0, -3.0);
        let cam = Vec3::new(4.0, 6.0, 2.0);
        let basis = spherical_basis(center, cam, Vec3::Y);

        assert_orthonormal_rh(basis, 1e-5);
        assert_vec3_close(basis.forward, (cam - center).normalize(), 1e-5);
    }

    #[test]
    fn spherical_basis_handles_collinear_up_and_coincident_camera() {
        // Camera directly above center.
        let top_down = spherical_basis(Vec3::ZERO, Vec3::new(0.0, 10.0, 0.0), Vec3::Y);
        assert_orthonormal_rh(top_down, 1e-5);
        assert_vec3_close(top_down.forward, Vec3::Y, 1e-5);

        // Camera coincident with center.
        let coincident = spherical_basis(Vec3::splat(3.0), Vec3::splat(3.0), Vec3::Y);
        assert_orthonormal_rh(coincident, 1e-5);

        // Zero up hint.
        let zero_up = spherical_basis(Vec3::ZERO, Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO);
        assert_orthonormal_rh(zero_up, 1e-5);
    }

    #[test]
    fn cylindrical_basis_locks_up_axis() {
        let center = Vec3::ZERO;
        let cam = Vec3::new(5.0, 20.0, 5.0);
        let basis = cylindrical_basis(center, cam, Vec3::Y);

        assert_orthonormal_rh(basis, 1e-5);
        assert_vec3_close(basis.up, Vec3::Y, 1e-5);
        // Forward must be purely horizontal (zero Y component).
        assert!(basis.forward.y.abs() <= 1e-5);
        let expected_fwd = Vec3::new(5.0, 0.0, 5.0).normalize();
        assert_vec3_close(basis.forward, expected_fwd, 1e-5);
    }

    #[test]
    fn cylindrical_basis_handles_directly_overhead_and_tilted_axis() {
        let overhead = cylindrical_basis(Vec3::ZERO, Vec3::new(0.0, 12.0, 0.0), Vec3::Y);
        assert_orthonormal_rh(overhead, 1e-5);
        assert_vec3_close(overhead.up, Vec3::Y, 1e-5);

        let tilted_up = Vec3::new(1.0, 1.0, 0.0).normalize();
        let tilted = cylindrical_basis(Vec3::ZERO, Vec3::new(0.0, 0.0, 5.0), tilted_up);
        assert_orthonormal_rh(tilted, 1e-5);
        assert_vec3_close(tilted.up, tilted_up, 1e-5);
    }

    #[test]
    fn billboard_quad_winding_and_dimensions() {
        let quad = build_spherical_quad(
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(2.0, 3.0),
            Vec3::new(0.0, 1.0, 5.0),
            Vec3::Y,
        );

        assert_eq!(quad.indices, [0, 1, 2, 0, 2, 3]);
        assert_vec3_close(quad.triangle_normal(), quad.basis.forward, 1e-5);
        assert_vec3_close(quad.triangle_normal(), Vec3::Z, 1e-5);

        let width = (quad.vertices[1].position - quad.vertices[0].position).length();
        let height = (quad.vertices[3].position - quad.vertices[0].position).length();
        assert!((width - 2.0).abs() <= 1e-5);
        assert!((height - 3.0).abs() <= 1e-5);

        // Centered anchor puts average vertex position at center.
        let avg = quad
            .vertices
            .iter()
            .fold(Vec3::ZERO, |acc, v| acc + v.position)
            * 0.25;
        assert_vec3_close(avg, Vec3::new(0.0, 1.0, 0.0), 1e-5);
    }

    #[test]
    fn cylindrical_bottom_center_anchor_keeps_base_grounded() {
        let params = BillboardParams::new(
            Vec3::new(3.0, 0.0, -2.0),
            Vec2::new(1.5, 4.0),
            BillboardMode::Cylindrical,
        )
        .with_anchor(BillboardParams::ANCHOR_BOTTOM_CENTER);

        let quad = build_billboard_quad(&params, Vec3::new(10.0, 5.0, 4.0), Vec3::Y);
        assert!(quad.vertices[0].position.y.abs() <= 1e-5);
        assert!(quad.vertices[1].position.y.abs() <= 1e-5);
        assert!((quad.vertices[2].position.y - 4.0).abs() <= 1e-5);
        assert!((quad.vertices[3].position.y - 4.0).abs() <= 1e-5);
    }

    #[test]
    fn billboard_basis_transform_maps_unit_quad() {
        let center = Vec3::new(2.0, -1.0, 4.0);
        let size = Vec2::new(3.0, 5.0);
        let basis = spherical_basis(center, Vec3::new(5.0, 2.0, 10.0), Vec3::Y);
        let mat = basis.to_transform(center, size);

        let mapped_tr = mat.transform_point3(Vec3::new(0.5, 0.5, 0.0));
        let quad = build_quad_from_basis(
            center,
            size,
            basis,
            BillboardParams::ANCHOR_CENTER,
            Vec2::new(0.0, 1.0),
            Vec2::new(1.0, 0.0),
        );
        assert_vec3_close(mapped_tr, quad.vertices[2].position, 1e-5);
    }

    #[test]
    fn billboard_batch_rebases_indices() {
        let instances = [
            BillboardParams::new(Vec3::ZERO, Vec2::ONE, BillboardMode::Spherical),
            BillboardParams::new(
                Vec3::new(2.0, 0.0, 0.0),
                Vec2::ONE,
                BillboardMode::Cylindrical,
            ),
        ];
        let mesh = build_billboard_batch(&instances, Vec3::new(0.0, 0.0, 5.0), Vec3::Y);
        assert_eq!(mesh.vertices.len(), 8);
        assert_eq!(mesh.indices.len(), 12);
        assert_eq!(mesh.triangle_count(), 4);
        assert_eq!(&mesh.indices[6..12], &[4, 5, 6, 4, 6, 7]);
    }

    #[test]
    fn grass_blade_pointed_tip_topology_and_curve() {
        let params = GrassBladeParams {
            base: Vec3::new(1.0, 0.0, 2.0),
            height: 0.8,
            base_width: 0.08,
            tip_width: 0.0,
            segments: 4,
            bend: 0.25,
            lean: 0.05,
            facing: Vec3::Z,
            up: Vec3::Y,
            twist_radians: 0.0,
            width_curve: 1.0,
        };
        let blade = generate_grass_blade(&params);

        assert_eq!(blade.spine_points.len(), 5);
        assert_eq!(blade.vertices.len(), 2 * 4 + 1);
        assert_eq!(blade.triangle_count(), 2 * 4 - 1);
        assert_vec3_close(blade.spine_points[0], params.base, 1e-5);
        assert_vec3_close(
            blade.tip_position(),
            params.base + Vec3::new(0.05, 0.8, 0.25),
            1e-5,
        );
        // Tip UV is centered at top.
        let tip_v = blade.vertices.last().unwrap();
        assert_eq!(tip_v.uv, Vec2::new(0.5, 1.0));
        // Every index must be in bounds.
        assert!(
            blade
                .indices
                .iter()
                .all(|&i| (i as usize) < blade.vertices.len())
        );
    }

    #[test]
    fn grass_blade_flat_tip_and_segment_clamp() {
        let params = GrassBladeParams {
            segments: 0, // should clamp to 1
            tip_width: 0.02,
            ..Default::default()
        };
        let blade = generate_grass_blade(&params);
        assert_eq!(blade.spine_points.len(), 2);
        assert_eq!(blade.vertices.len(), 4);
        assert_eq!(blade.triangle_count(), 2);

        let top_width = (blade.vertices[3].position - blade.vertices[2].position).length();
        assert!((top_width - 0.02).abs() <= 1e-5);
    }

    #[test]
    fn grass_blade_twist_and_normals_are_unit_and_front_facing() {
        let params = GrassBladeParams {
            segments: 6,
            bend: 0.1,
            twist_radians: std::f32::consts::FRAC_PI_2,
            ..Default::default()
        };
        let blade = generate_grass_blade(&params);

        for v in &blade.vertices {
            assert!((v.normal.length() - 1.0).abs() <= 1e-5);
            assert!(v.position.is_finite());
            assert!(v.normal.is_finite());
        }

        // First segment quad should face roughly along +facing (+Z).
        let e1 = blade.vertices[1].position - blade.vertices[0].position;
        let e2 = blade.vertices[2].position - blade.vertices[0].position;
        assert!(e1.cross(e2).dot(Vec3::Z) > 0.0);
    }

    #[test]
    fn grass_clump_is_deterministic_and_bounded() {
        let template = GrassBladeParams {
            segments: 3,
            height: 0.5,
            bend: 0.1,
            ..Default::default()
        };
        let center = Vec3::new(2.0, 0.0, -1.0);
        let radius = 0.4;

        let a = generate_grass_clump(center, 12, radius, &template, 42);
        let b = generate_grass_clump(center, 12, radius, &template, 42);
        assert_eq!(a, b);
        assert_eq!(a.vertices.len(), 12 * (2 * 3 + 1));
        assert_eq!(a.triangle_count(), 12 * (2 * 3 - 1));
        assert!(a.indices.iter().all(|&i| (i as usize) < a.vertices.len()));

        // Base root vertices should stay within radius + half base_width of center on XZ.
        let max_dist = radius + template.base_width;
        for blade_idx in 0..12 {
            let root = a.vertices[blade_idx * 7].position;
            let xz_dist = Vec2::new(root.x - center.x, root.z - center.z).length();
            assert!(xz_dist <= max_dist + 1e-5, "xz_dist={xz_dist} > {max_dist}");
        }
    }
}
