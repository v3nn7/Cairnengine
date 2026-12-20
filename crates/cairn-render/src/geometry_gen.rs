//! Procedural 3D primitive mesh generators with unit outward normals and UVs.
//!
//! All generated meshes use a right-handed Y-up coordinate system with
//! counter-clockwise (CCW) front-face winding, so closed primitives always have
//! positive signed volume and vertex normals pointing outward.

use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::fmt;

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Maximum icosphere subdivision level permitted by [`generate_icosphere`].
pub const MAX_ICOSPHERE_SUBDIVISIONS: u32 = 6;

/// Single vertex produced by procedural geometry generators.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GeometryVertex {
    /// Local-space vertex position.
    pub position: Vec3,
    /// Outward-facing unit surface normal.
    pub normal: Vec3,
    /// Texture coordinates in `[0, 1]`.
    pub uv: Vec2,
}

impl GeometryVertex {
    /// Creates a vertex with the given position, normal, and UV coordinates.
    #[inline]
    pub const fn new(position: Vec3, normal: Vec3, uv: Vec2) -> Self {
        Self {
            position,
            normal,
            uv,
        }
    }
}

/// Validation failure returned by [`GeneratedMesh::validate`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GeometryError {
    /// The index buffer length is not a multiple of 3.
    InvalidIndexCount(usize),
    /// An index references a vertex beyond `vertices.len()`.
    IndexOutOfBounds { index: u32, vertex_count: usize },
    /// A vertex contains a NaN or infinite position, normal, or UV component.
    NonFiniteVertex { vertex: usize },
    /// A vertex normal is not close to unit length.
    NonUnitNormal { vertex: usize },
}

impl fmt::Display for GeometryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidIndexCount(count) => {
                write!(f, "index count {count} is not a multiple of 3")
            }
            Self::IndexOutOfBounds {
                index,
                vertex_count,
            } => {
                write!(
                    f,
                    "index {index} is out of bounds for {vertex_count} vertices"
                )
            }
            Self::NonFiniteVertex { vertex } => {
                write!(f, "vertex {vertex} contains non-finite coordinates")
            }
            Self::NonUnitNormal { vertex } => {
                write!(f, "vertex {vertex} normal is not unit length")
            }
        }
    }
}

impl std::error::Error for GeometryError {}

/// Indexed triangle mesh returned by procedural geometry generators.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct GeneratedMesh {
    /// Interleaved vertex attributes.
    pub vertices: Vec<GeometryVertex>,
    /// Triangle index list (CCW front-facing winding).
    pub indices: Vec<u32>,
}

impl GeneratedMesh {
    /// Creates an empty generated mesh.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the number of vertices in this mesh.
    #[inline]
    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }

    /// Returns the number of triangles in this mesh.
    #[inline]
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Returns `true` if the mesh has no vertices or no indices.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty() || self.indices.is_empty()
    }

    /// Appends a vertex and returns its `u32` index.
    #[inline]
    pub fn push_vertex(&mut self, position: Vec3, normal: Vec3, uv: Vec2) -> u32 {
        let index = self.vertices.len() as u32;
        self.vertices
            .push(GeometryVertex::new(position, normal, uv));
        index
    }

    /// Appends a single triangle `(a, b, c)`.
    #[inline]
    pub fn push_triangle(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend_from_slice(&[a, b, c]);
    }

    /// Computes the axis-aligned bounding box `(min, max)` of all vertex positions.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let first = self.vertices.first()?.position;
        let mut min = first;
        let mut max = first;
        for vertex in &self.vertices[1..] {
            min = min.min(vertex.position);
            max = max.max(vertex.position);
        }
        Some((min, max))
    }

    /// Computes the signed volume of the mesh assuming closed CCW triangles.
    ///
    /// Positive values indicate outward-facing winding.
    pub fn signed_volume(&self) -> f32 {
        let mut sum = 0.0_f32;
        for tri in self.indices.as_chunks::<3>().0 {
            let p0 = self.vertices[tri[0] as usize].position;
            let p1 = self.vertices[tri[1] as usize].position;
            let p2 = self.vertices[tri[2] as usize].position;
            sum += p0.dot(p1.cross(p2));
        }
        sum / 6.0
    }

    /// Validates index integrity, finiteness, and unit-length normals.
    pub fn validate(&self) -> Result<(), GeometryError> {
        if !self.indices.len().is_multiple_of(3) {
            return Err(GeometryError::InvalidIndexCount(self.indices.len()));
        }

        let vertex_count = self.vertices.len();
        for &index in &self.indices {
            if (index as usize) >= vertex_count {
                return Err(GeometryError::IndexOutOfBounds {
                    index,
                    vertex_count,
                });
            }
        }

        for (i, vertex) in self.vertices.iter().enumerate() {
            if !vertex.position.is_finite() || !vertex.normal.is_finite() || !vertex.uv.is_finite()
            {
                return Err(GeometryError::NonFiniteVertex { vertex: i });
            }
            let len = vertex.normal.length();
            if (len - 1.0).abs() > 1e-3 {
                return Err(GeometryError::NonUnitNormal { vertex: i });
            }
        }

        Ok(())
    }

    /// Recomputes area-weighted smooth vertex normals from the triangle list.
    ///
    /// Vertices with zero accumulated area fall back to `Vec3::Y`.
    pub fn recompute_normals(&mut self) {
        let mut accum = vec![Vec3::ZERO; self.vertices.len()];
        for tri in self.indices.as_chunks::<3>().0 {
            let i0 = tri[0] as usize;
            let i1 = tri[1] as usize;
            let i2 = tri[2] as usize;
            if i0 >= accum.len() || i1 >= accum.len() || i2 >= accum.len() {
                continue;
            }
            let p0 = self.vertices[i0].position;
            let p1 = self.vertices[i1].position;
            let p2 = self.vertices[i2].position;
            let face = (p1 - p0).cross(p2 - p0);
            accum[i0] += face;
            accum[i1] += face;
            accum[i2] += face;
        }
        for (vertex, normal) in self.vertices.iter_mut().zip(accum) {
            vertex.normal = normal.try_normalize().unwrap_or(Vec3::Y);
        }
    }
}

/// Emits outward-facing CCW quads for a `(ring_count) x (segments + 1)` grid
/// where increasing ring index moves toward `+Y` and increasing segment index
/// advances `theta` in `x = cos(theta), z = sin(theta)`.
fn push_grid_indices(
    mesh: &mut GeneratedMesh,
    rings: u32,
    segments: u32,
    skip_bottom_degen: bool,
    skip_top_degen: bool,
) {
    let stride = segments + 1;
    for r in 0..rings {
        for s in 0..segments {
            let a = r * stride + s;
            let b = a + 1;
            let d = (r + 1) * stride + s;
            let c = d + 1;

            if !(skip_bottom_degen && r == 0) {
                mesh.push_triangle(a, d, b);
            }
            if !(skip_top_degen && r + 1 == rings) {
                mesh.push_triangle(b, d, c);
            }
        }
    }
}

/// Generates a UV sphere centered at the origin.
///
/// `segments` is clamped to at least 3 and `rings` to at least 2.
/// Negative `radius` is treated as its absolute value.
pub fn generate_uv_sphere(radius: f32, segments: u32, rings: u32) -> GeneratedMesh {
    let radius = radius.abs();
    let segments = segments.max(3);
    let rings = rings.max(2);

    let vertex_count = ((rings + 1) * (segments + 1)) as usize;
    let index_count = ((rings - 1) * segments * 6) as usize;
    let mut mesh = GeneratedMesh {
        vertices: Vec::with_capacity(vertex_count),
        indices: Vec::with_capacity(index_count),
    };

    for r in 0..=rings {
        let v = r as f32 / rings as f32;
        let phi = v * PI;
        let (sin_phi, cos_phi) = phi.sin_cos();

        for s in 0..=segments {
            let u = s as f32 / segments as f32;
            let theta = u * TAU;
            let (sin_theta, cos_theta) = theta.sin_cos();

            let normal = if r == 0 {
                Vec3::NEG_Y
            } else if r == rings {
                Vec3::Y
            } else {
                Vec3::new(sin_phi * cos_theta, -cos_phi, sin_phi * sin_theta).normalize()
            };
            let position = normal * radius;
            mesh.push_vertex(position, normal, Vec2::new(u, v));
        }
    }

    push_grid_indices(&mut mesh, rings, segments, true, true);
    mesh
}

/// Generates a cylinder aligned with the Y axis and centered at the origin.
///
/// `segments` is clamped to at least 3 and `height_segments` to at least 1.
/// Negative `radius` or `height` values are treated as their absolute values.
pub fn generate_cylinder(
    radius: f32,
    height: f32,
    segments: u32,
    height_segments: u32,
    capped: bool,
) -> GeneratedMesh {
    let radius = radius.abs();
    let height = height.abs();
    let segments = segments.max(3);
    let height_segments = height_segments.max(1);
    let half_h = height * 0.5;

    let mut mesh = GeneratedMesh::new();

    for r in 0..=height_segments {
        let v = r as f32 / height_segments as f32;
        let y = -half_h + v * height;

        for s in 0..=segments {
            let u = s as f32 / segments as f32;
            let theta = u * TAU;
            let (sin_theta, cos_theta) = theta.sin_cos();
            let normal = Vec3::new(cos_theta, 0.0, sin_theta);
            let position = Vec3::new(cos_theta * radius, y, sin_theta * radius);
            mesh.push_vertex(position, normal, Vec2::new(u, v));
        }
    }

    push_grid_indices(&mut mesh, height_segments, segments, false, false);

    if capped {
        push_cap(&mut mesh, radius, half_h, segments, true);
        push_cap(&mut mesh, radius, -half_h, segments, false);
    }

    mesh
}

/// Generates a cone aligned with the Y axis, base at `-height/2` and apex at `+height/2`.
///
/// `segments` is clamped to at least 3 and `height_segments` to at least 1.
/// Negative `radius` or `height` values are treated as their absolute values.
pub fn generate_cone(
    radius: f32,
    height: f32,
    segments: u32,
    height_segments: u32,
    capped: bool,
) -> GeneratedMesh {
    let radius = radius.abs();
    let height = height.abs();
    let segments = segments.max(3);
    let height_segments = height_segments.max(1);
    let half_h = height * 0.5;

    let slope_len = radius.hypot(height);
    let (slope_r, slope_y) = if slope_len > 0.0 {
        (height / slope_len, radius / slope_len)
    } else {
        (1.0, 0.0)
    };

    let mut mesh = GeneratedMesh::new();

    for r in 0..=height_segments {
        let v = r as f32 / height_segments as f32;
        let y = -half_h + v * height;
        let ring_radius = radius * (1.0 - v);

        for s in 0..=segments {
            let u = s as f32 / segments as f32;
            let theta = u * TAU;
            let (sin_theta, cos_theta) = theta.sin_cos();
            let normal = Vec3::new(cos_theta * slope_r, slope_y, sin_theta * slope_r).normalize();
            let position = Vec3::new(cos_theta * ring_radius, y, sin_theta * ring_radius);
            mesh.push_vertex(position, normal, Vec2::new(u, v));
        }
    }

    push_grid_indices(&mut mesh, height_segments, segments, false, true);

    if capped {
        push_cap(&mut mesh, radius, -half_h, segments, false);
    }

    mesh
}

/// Appends a flat circular cap at `y` facing `+Y` (`top = true`) or `-Y` (`top = false`).
fn push_cap(mesh: &mut GeneratedMesh, radius: f32, y: f32, segments: u32, top: bool) {
    let normal = if top { Vec3::Y } else { Vec3::NEG_Y };
    let center = mesh.push_vertex(Vec3::new(0.0, y, 0.0), normal, Vec2::splat(0.5));
    let ring_start = mesh.vertices.len() as u32;

    for s in 0..=segments {
        let u = s as f32 / segments as f32;
        let theta = u * TAU;
        let (sin_theta, cos_theta) = theta.sin_cos();
        let position = Vec3::new(cos_theta * radius, y, sin_theta * radius);
        let uv = Vec2::new(0.5 + cos_theta * 0.5, 0.5 + sin_theta * 0.5);
        mesh.push_vertex(position, normal, uv);
    }

    for s in 0..segments {
        let curr = ring_start + s;
        let next = curr + 1;
        if top {
            mesh.push_triangle(center, next, curr);
        } else {
            mesh.push_triangle(center, curr, next);
        }
    }
}

/// Generates a torus lying in the XZ plane with its central axis along `+Y`.
///
/// `major_segments` and `minor_segments` are clamped to at least 3.
/// Negative radii are treated as their absolute values.
pub fn generate_torus(
    major_radius: f32,
    minor_radius: f32,
    major_segments: u32,
    minor_segments: u32,
) -> GeneratedMesh {
    let major_radius = major_radius.abs();
    let minor_radius = minor_radius.abs();
    let major_segments = major_segments.max(3);
    let minor_segments = minor_segments.max(3);

    let vertex_count = ((minor_segments + 1) * (major_segments + 1)) as usize;
    let index_count = (minor_segments * major_segments * 6) as usize;
    let mut mesh = GeneratedMesh {
        vertices: Vec::with_capacity(vertex_count),
        indices: Vec::with_capacity(index_count),
    };

    for r in 0..=minor_segments {
        let v = r as f32 / minor_segments as f32;
        let phi = v * TAU;
        let (sin_phi, cos_phi) = phi.sin_cos();

        for s in 0..=major_segments {
            let u = s as f32 / major_segments as f32;
            let theta = u * TAU;
            let (sin_theta, cos_theta) = theta.sin_cos();

            let major_dir = Vec3::new(cos_theta, 0.0, sin_theta);
            let normal = (major_dir * cos_phi + Vec3::Y * sin_phi).normalize();
            let position = major_dir * major_radius + normal * minor_radius;
            mesh.push_vertex(position, normal, Vec2::new(u, v));
        }
    }

    push_grid_indices(&mut mesh, minor_segments, major_segments, false, false);
    mesh
}

/// Generates a subdivided icosphere centered at the origin.
///
/// `subdivisions` is clamped to [`MAX_ICOSPHERE_SUBDIVISIONS`].
/// Negative `radius` is treated as its absolute value.
pub fn generate_icosphere(radius: f32, subdivisions: u32) -> GeneratedMesh {
    let radius = radius.abs();
    let subdivisions = subdivisions.min(MAX_ICOSPHERE_SUBDIVISIONS);

    let t = (1.0 + 5.0_f32.sqrt()) * 0.5;
    let mut unit_verts = vec![
        Vec3::new(-1.0, t, 0.0).normalize(),
        Vec3::new(1.0, t, 0.0).normalize(),
        Vec3::new(-1.0, -t, 0.0).normalize(),
        Vec3::new(1.0, -t, 0.0).normalize(),
        Vec3::new(0.0, -1.0, t).normalize(),
        Vec3::new(0.0, 1.0, t).normalize(),
        Vec3::new(0.0, -1.0, -t).normalize(),
        Vec3::new(0.0, 1.0, -t).normalize(),
        Vec3::new(t, 0.0, -1.0).normalize(),
        Vec3::new(t, 0.0, 1.0).normalize(),
        Vec3::new(-t, 0.0, -1.0).normalize(),
        Vec3::new(-t, 0.0, 1.0).normalize(),
    ];

    let mut faces: Vec<[u32; 3]> = vec![
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];

    for _ in 0..subdivisions {
        let mut midpoint_cache: HashMap<(u32, u32), u32> =
            HashMap::with_capacity(faces.len() * 3 / 2);
        let mut next_faces = Vec::with_capacity(faces.len() * 4);

        let mut get_midpoint = |a: u32, b: u32, verts: &mut Vec<Vec3>| -> u32 {
            let key = if a < b { (a, b) } else { (b, a) };
            if let Some(&idx) = midpoint_cache.get(&key) {
                return idx;
            }
            let mid = (verts[a as usize] + verts[b as usize]).normalize();
            let idx = verts.len() as u32;
            verts.push(mid);
            midpoint_cache.insert(key, idx);
            idx
        };

        for [a, b, c] in faces {
            let ab = get_midpoint(a, b, &mut unit_verts);
            let bc = get_midpoint(b, c, &mut unit_verts);
            let ca = get_midpoint(c, a, &mut unit_verts);
            next_faces.push([a, ab, ca]);
            next_faces.push([b, bc, ab]);
            next_faces.push([c, ca, bc]);
            next_faces.push([ab, bc, ca]);
        }
        faces = next_faces;
    }

    let mut mesh = GeneratedMesh {
        vertices: Vec::with_capacity(unit_verts.len()),
        indices: Vec::with_capacity(faces.len() * 3),
    };

    for normal in unit_verts {
        let u = 0.5 + normal.z.atan2(normal.x) / TAU;
        let v = 0.5 + normal.y.clamp(-1.0, 1.0).asin() / PI;
        mesh.push_vertex(normal * radius, normal, Vec2::new(u, v));
    }

    for [a, b, c] in faces {
        mesh.push_triangle(a, b, c);
    }

    mesh
}

/// Generates a capsule aligned with the Y axis and centered at the origin.
///
/// The total height is `cylinder_height + 2.0 * radius`.
/// `segments` is clamped to at least 3, `hemisphere_rings` to at least 1, and
/// `cylinder_rings` to at least 1. Negative dimensions use their absolute value.
pub fn generate_capsule(
    radius: f32,
    cylinder_height: f32,
    segments: u32,
    hemisphere_rings: u32,
    cylinder_rings: u32,
) -> GeneratedMesh {
    let radius = radius.abs();
    let cylinder_height = cylinder_height.abs();
    let segments = segments.max(3);
    let hemisphere_rings = hemisphere_rings.max(1);
    let cylinder_rings = cylinder_rings.max(1);
    let half_cyl = cylinder_height * 0.5;
    let total_height = cylinder_height + 2.0 * radius;
    let y_min = -half_cyl - radius;

    // Profile rings: (y, ring_radius, radial_normal, vertical_normal).
    let mut profile: Vec<(f32, f32, f32, f32)> =
        Vec::with_capacity((hemisphere_rings * 2 + cylinder_rings + 1) as usize);

    for i in 0..=hemisphere_rings {
        let phi = (i as f32 / hemisphere_rings as f32) * FRAC_PI_2;
        let (sin_phi, cos_phi) = phi.sin_cos();
        let (nr, ny) = if i == 0 {
            (0.0, -1.0)
        } else if i == hemisphere_rings {
            (1.0, 0.0)
        } else {
            (sin_phi, -cos_phi)
        };
        profile.push((-half_cyl + ny * radius, nr * radius, nr, ny));
    }

    for i in 1..cylinder_rings {
        let t = i as f32 / cylinder_rings as f32;
        let y = -half_cyl + t * cylinder_height;
        profile.push((y, radius, 1.0, 0.0));
    }

    for i in 0..=hemisphere_rings {
        let phi = FRAC_PI_2 + (i as f32 / hemisphere_rings as f32) * FRAC_PI_2;
        let (sin_phi, cos_phi) = phi.sin_cos();
        let (nr, ny) = if i == 0 {
            (1.0, 0.0)
        } else if i == hemisphere_rings {
            (0.0, 1.0)
        } else {
            (sin_phi, -cos_phi)
        };
        profile.push((half_cyl + ny * radius, nr * radius, nr, ny));
    }

    let ring_count = (profile.len() - 1) as u32;
    let mut mesh = GeneratedMesh {
        vertices: Vec::with_capacity(profile.len() * (segments as usize + 1)),
        indices: Vec::with_capacity((ring_count * segments * 6) as usize),
    };

    for (r_idx, &(y, ring_radius, nr, ny)) in profile.iter().enumerate() {
        let v = if total_height > 0.0 {
            ((y - y_min) / total_height).clamp(0.0, 1.0)
        } else {
            r_idx as f32 / ring_count as f32
        };

        for s in 0..=segments {
            let u = s as f32 / segments as f32;
            let theta = u * TAU;
            let (sin_theta, cos_theta) = theta.sin_cos();

            let normal = if nr == 0.0 {
                Vec3::new(0.0, ny.signum(), 0.0)
            } else {
                Vec3::new(nr * cos_theta, ny, nr * sin_theta).normalize()
            };
            let position = Vec3::new(ring_radius * cos_theta, y, ring_radius * sin_theta);
            mesh.push_vertex(position, normal, Vec2::new(u, v));
        }
    }

    push_grid_indices(&mut mesh, ring_count, segments, true, true);
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_outward_winding(mesh: &GeneratedMesh, name: &str) {
        for tri in mesh.indices.as_chunks::<3>().0 {
            let v0 = mesh.vertices[tri[0] as usize];
            let v1 = mesh.vertices[tri[1] as usize];
            let v2 = mesh.vertices[tri[2] as usize];
            let face = (v1.position - v0.position).cross(v2.position - v0.position);
            if face.length_squared() < 1e-10 {
                continue;
            }
            let avg_normal = (v0.normal + v1.normal + v2.normal).normalize();
            assert!(
                face.normalize().dot(avg_normal) > 0.0,
                "{name}: triangle {tri:?} faces inward (face={face:?}, normal={avg_normal:?})"
            );
        }
    }

    fn assert_valid_bounds(mesh: &GeneratedMesh, expected_min: Vec3, expected_max: Vec3, eps: f32) {
        let (min, max) = mesh.bounds().expect("non-empty mesh bounds");
        assert!(
            (min - expected_min).abs().max_element() < eps,
            "min mismatch: got {min:?}, expected {expected_min:?}"
        );
        assert!(
            (max - expected_max).abs().max_element() < eps,
            "max mismatch: got {max:?}, expected {expected_max:?}"
        );
    }

    #[test]
    fn uv_sphere_geometry_and_normals() {
        let r = 2.0;
        let mesh = generate_uv_sphere(r, 24, 16);
        assert_eq!(mesh.validate(), Ok(()));
        assert!(!mesh.is_empty());
        assert_outward_winding(&mesh, "uv_sphere");

        let expected_vol = (4.0 / 3.0) * PI * r * r * r;
        let vol = mesh.signed_volume();
        assert!(
            (vol - expected_vol).abs() / expected_vol < 0.05,
            "sphere volume {vol} too far from {expected_vol}"
        );

        for v in &mesh.vertices {
            assert!((v.position.length() - r).abs() < 1e-4);
            assert!((v.normal.length() - 1.0).abs() < 1e-5);
            assert!((v.position.normalize().dot(v.normal) - 1.0).abs() < 1e-4);
        }
    }

    #[test]
    fn uv_sphere_clamps_minimum_tessellation_and_zero_radius() {
        let minimal = generate_uv_sphere(1.0, 0, 0);
        assert_eq!(minimal.validate(), Ok(()));
        assert_eq!(minimal.vertex_count(), 3 * 4);
        assert_eq!(minimal.triangle_count(), 6);

        let zero = generate_uv_sphere(0.0, 8, 6);
        assert_eq!(zero.validate(), Ok(()));
        assert_eq!(zero.signed_volume(), 0.0);

        let negative = generate_uv_sphere(-1.5, 8, 6);
        assert_eq!(negative.validate(), Ok(()));
        assert!(negative.signed_volume() > 0.0);
    }

    #[test]
    fn cylinder_capped_and_uncapped() {
        let r = 1.25;
        let h = 3.0;
        let capped = generate_cylinder(r, h, 32, 3, true);
        assert_eq!(capped.validate(), Ok(()));
        assert_outward_winding(&capped, "cylinder_capped");
        assert_valid_bounds(
            &capped,
            Vec3::new(-r, -h * 0.5, -r),
            Vec3::new(r, h * 0.5, r),
            1e-4,
        );

        let expected_vol = PI * r * r * h;
        let vol = capped.signed_volume();
        assert!(
            (vol - expected_vol).abs() / expected_vol < 0.02,
            "cylinder volume {vol} too far from {expected_vol}"
        );

        let open = generate_cylinder(r, h, 16, 1, false);
        assert_eq!(open.validate(), Ok(()));
        assert_outward_winding(&open, "cylinder_open");
        assert!(open.vertex_count() < capped.vertex_count());
        assert!(open.triangle_count() < capped.triangle_count());
    }

    #[test]
    fn cylinder_clamps_and_handles_degenerate_dimensions() {
        let mesh = generate_cylinder(0.0, 0.0, 1, 0, true);
        assert_eq!(mesh.validate(), Ok(()));
        assert!(!mesh.is_empty());
    }

    #[test]
    fn cone_capped_and_uncapped() {
        let r = 1.5;
        let h = 2.5;
        let capped = generate_cone(r, h, 32, 4, true);
        assert_eq!(capped.validate(), Ok(()));
        assert_outward_winding(&capped, "cone_capped");
        assert_valid_bounds(
            &capped,
            Vec3::new(-r, -h * 0.5, -r),
            Vec3::new(r, h * 0.5, r),
            1e-4,
        );

        let expected_vol = (1.0 / 3.0) * PI * r * r * h;
        let vol = capped.signed_volume();
        assert!(
            (vol - expected_vol).abs() / expected_vol < 0.02,
            "cone volume {vol} too far from {expected_vol}"
        );

        let open = generate_cone(r, h, 12, 1, false);
        assert_eq!(open.validate(), Ok(()));
        assert_outward_winding(&open, "cone_open");
        assert_eq!(open.triangle_count(), 12);
    }

    #[test]
    fn cone_handles_zero_and_negative_dimensions() {
        let zero = generate_cone(0.0, 0.0, 2, 0, true);
        assert_eq!(zero.validate(), Ok(()));

        let neg = generate_cone(-1.0, -2.0, 16, 2, true);
        assert_eq!(neg.validate(), Ok(()));
        assert!(neg.signed_volume() > 0.0);
    }

    #[test]
    fn torus_geometry_volume_and_normals() {
        let major = 2.0;
        let minor = 0.5;
        let mesh = generate_torus(major, minor, 32, 20);
        assert_eq!(mesh.validate(), Ok(()));
        assert_outward_winding(&mesh, "torus");
        assert_valid_bounds(
            &mesh,
            Vec3::new(-(major + minor), -minor, -(major + minor)),
            Vec3::new(major + minor, minor, major + minor),
            1e-3,
        );

        let expected_vol = 2.0 * PI * PI * major * minor * minor;
        let vol = mesh.signed_volume();
        assert!(
            (vol - expected_vol).abs() / expected_vol < 0.05,
            "torus volume {vol} too far from {expected_vol}"
        );
    }

    #[test]
    fn torus_clamps_minimum_segments() {
        let mesh = generate_torus(1.0, 0.25, 0, 1);
        assert_eq!(mesh.validate(), Ok(()));
        assert_eq!(mesh.triangle_count(), 3 * 3 * 2);
    }

    #[test]
    fn icosphere_subdivision_counts_and_volume() {
        let r = 1.5;
        let base = generate_icosphere(r, 0);
        assert_eq!(base.validate(), Ok(()));
        assert_eq!(base.vertex_count(), 12);
        assert_eq!(base.triangle_count(), 20);
        assert_outward_winding(&base, "icosphere_0");

        let sub2 = generate_icosphere(r, 2);
        assert_eq!(sub2.validate(), Ok(()));
        assert_eq!(sub2.vertex_count(), 162);
        assert_eq!(sub2.triangle_count(), 320);
        assert_outward_winding(&sub2, "icosphere_2");

        let expected_vol = (4.0 / 3.0) * PI * r * r * r;
        let vol = sub2.signed_volume();
        assert!(
            (vol - expected_vol).abs() / expected_vol < 0.05,
            "icosphere volume {vol} too far from {expected_vol}"
        );

        for v in &sub2.vertices {
            assert!((v.position.length() - r).abs() < 1e-4);
            assert!((v.normal.length() - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn capsule_geometry_volume_and_normals() {
        let r = 0.75;
        let cyl_h = 2.0;
        let mesh = generate_capsule(r, cyl_h, 24, 8, 2);
        assert_eq!(mesh.validate(), Ok(()));
        assert_outward_winding(&mesh, "capsule");
        let half_total = cyl_h * 0.5 + r;
        assert_valid_bounds(
            &mesh,
            Vec3::new(-r, -half_total, -r),
            Vec3::new(r, half_total, r),
            1e-4,
        );

        let expected_vol = PI * r * r * cyl_h + (4.0 / 3.0) * PI * r * r * r;
        let vol = mesh.signed_volume();
        assert!(
            (vol - expected_vol).abs() / expected_vol < 0.05,
            "capsule volume {vol} too far from {expected_vol}"
        );
    }

    #[test]
    fn capsule_zero_cylinder_height_behaves_like_sphere() {
        let r = 1.0;
        let mesh = generate_capsule(r, 0.0, 24, 8, 1);
        assert_eq!(mesh.validate(), Ok(()));
        let expected_vol = (4.0 / 3.0) * PI * r * r * r;
        let vol = mesh.signed_volume();
        assert!(
            (vol - expected_vol).abs() / expected_vol < 0.05,
            "degenerate capsule volume {vol} too far from {expected_vol}"
        );
    }

    #[test]
    fn validate_catches_bad_meshes_and_recompute_normals_works() {
        let mut mesh = generate_icosphere(1.0, 1);
        mesh.recompute_normals();
        assert_eq!(mesh.validate(), Ok(()));

        let mut bad_count = GeneratedMesh::new();
        bad_count.push_vertex(Vec3::ZERO, Vec3::Y, Vec2::ZERO);
        bad_count.indices.push(0);
        assert_eq!(
            bad_count.validate(),
            Err(GeometryError::InvalidIndexCount(1))
        );

        let mut oob = GeneratedMesh::new();
        oob.push_vertex(Vec3::ZERO, Vec3::Y, Vec2::ZERO);
        oob.push_triangle(0, 0, 5);
        assert_eq!(
            oob.validate(),
            Err(GeometryError::IndexOutOfBounds {
                index: 5,
                vertex_count: 1,
            })
        );

        let mut non_unit = GeneratedMesh::new();
        non_unit.push_vertex(Vec3::ZERO, Vec3::new(0.0, 2.0, 0.0), Vec2::ZERO);
        assert_eq!(
            non_unit.validate(),
            Err(GeometryError::NonUnitNormal { vertex: 0 })
        );

        let mut nan_vert = GeneratedMesh::new();
        nan_vert.push_vertex(Vec3::new(f32::NAN, 0.0, 0.0), Vec3::Y, Vec2::ZERO);
        assert_eq!(
            nan_vert.validate(),
            Err(GeometryError::NonFiniteVertex { vertex: 0 })
        );
    }

    #[test]
    fn generated_mesh_serde_roundtrip() {
        let mesh = generate_icosphere(1.0, 0);
        let json = serde_json::to_string(&mesh).expect("serialize mesh");
        let back: GeneratedMesh = serde_json::from_str(&json).expect("deserialize mesh");
        assert_eq!(mesh, back);
    }
}
