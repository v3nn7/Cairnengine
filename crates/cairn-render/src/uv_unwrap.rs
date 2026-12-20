//! CPU-side UV projection helpers (planar, box/triplanar, cylindrical) and a
//! deterministic shelf UV atlas packer.

use std::fmt;

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Epsilon used to guard against degenerate normals, axes, and extents.
const EPSILON: f32 = 1e-6;

/// Errors returned by UV unwrapping and atlas packing operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum UvUnwrapError {
    /// Triangle index buffer length is not a multiple of 3.
    IndexCountNotMultipleOfThree { count: usize },
    /// An index referenced a vertex outside the positions slice.
    InvalidIndex { index: usize, vertex_count: usize },
    /// Atlas packing configuration is invalid (e.g. zero max dimensions).
    InvalidAtlasConfig(String),
    /// An input atlas rectangle has zero width or height.
    InvalidRect { id: u32, width: u32, height: u32 },
    /// One or more rectangles could not fit within the configured atlas bounds.
    AtlasOverflow { id: u32, width: u32, height: u32 },
}

impl fmt::Display for UvUnwrapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IndexCountNotMultipleOfThree { count } => {
                write!(f, "index count {count} is not a multiple of 3")
            }
            Self::InvalidIndex {
                index,
                vertex_count,
            } => {
                write!(
                    f,
                    "vertex index {index} out of bounds for {vertex_count} vertices"
                )
            }
            Self::InvalidAtlasConfig(msg) => write!(f, "invalid atlas config: {msg}"),
            Self::InvalidRect { id, width, height } => {
                write!(f, "invalid atlas rect {id}: {width}x{height}")
            }
            Self::AtlasOverflow { id, width, height } => {
                write!(
                    f,
                    "atlas rect {id} ({width}x{height}) does not fit in atlas"
                )
            }
        }
    }
}

impl std::error::Error for UvUnwrapError {}

/// Canonical axis-aligned planes for planar UV projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectionPlane {
    /// Project onto the XY plane (Z normal).
    XY,
    /// Project onto the XZ plane (Y normal).
    XZ,
    /// Project onto the YZ plane (X normal).
    YZ,
}

/// The six axis-aligned faces used by box UV projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BoxFace {
    PosX,
    NegX,
    PosY,
    NegY,
    PosZ,
    NegZ,
}

impl BoxFace {
    /// Returns the unit outward normal corresponding to this face.
    #[must_use]
    pub const fn normal(self) -> Vec3 {
        match self {
            Self::PosX => Vec3::X,
            Self::NegX => Vec3::NEG_X,
            Self::PosY => Vec3::Y,
            Self::NegY => Vec3::NEG_Y,
            Self::PosZ => Vec3::Z,
            Self::NegZ => Vec3::NEG_Z,
        }
    }
}

/// 2D affine transform applied to UV coordinates (scale, rotate, then offset).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct UvTransform {
    /// Non-uniform UV scale factor.
    pub scale: Vec2,
    /// Counter-clockwise rotation angle in radians around the origin.
    pub rotation_radians: f32,
    /// Translation applied after scaling and rotation.
    pub offset: Vec2,
}

impl Default for UvTransform {
    fn default() -> Self {
        Self {
            scale: Vec2::ONE,
            rotation_radians: 0.0,
            offset: Vec2::ZERO,
        }
    }
}

impl UvTransform {
    /// Applies this transform to a single UV coordinate.
    #[must_use]
    pub fn apply(&self, uv: Vec2) -> Vec2 {
        let scaled = uv * self.scale;
        let (sin, cos) = self.rotation_radians.sin_cos();
        let rotated = Vec2::new(
            scaled.x * cos - scaled.y * sin,
            scaled.x * sin + scaled.y * cos,
        );
        rotated + self.offset
    }
}

/// Axis-aligned 2D bounding box of a set of UV coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct UvBounds {
    pub min: Vec2,
    pub max: Vec2,
}

impl UvBounds {
    /// Computes the bounding box of `uvs`, returning `None` if empty.
    #[must_use]
    pub fn from_uvs(uvs: &[Vec2]) -> Option<Self> {
        let mut iter = uvs.iter().copied();
        let first = iter.next()?;
        let mut min = first;
        let mut max = first;
        for uv in iter {
            min = min.min(uv);
            max = max.max(uv);
        }
        Some(Self { min, max })
    }

    /// Returns the extent `(max - min)`.
    #[must_use]
    pub fn size(&self) -> Vec2 {
        self.max - self.min
    }

    /// Returns the midpoint of the bounding box.
    #[must_use]
    pub fn center(&self) -> Vec2 {
        (self.min + self.max) * 0.5
    }

    /// Remaps `uv` from this bounding box into `[0, 1]^2`.
    /// Zero-extent axes map to `0.0` to avoid division by zero.
    #[must_use]
    pub fn normalize(&self, uv: Vec2) -> Vec2 {
        let extent = self.size();
        let x = if extent.x.abs() > EPSILON {
            (uv.x - self.min.x) / extent.x
        } else {
            0.0
        };
        let y = if extent.y.abs() > EPSILON {
            (uv.y - self.min.y) / extent.y
        } else {
            0.0
        };
        Vec2::new(x, y)
    }
}

/// Normalizes a slice of UV coordinates into `[0, 1]^2` based on their AABB.
#[must_use]
pub fn normalize_uvs(uvs: &[Vec2]) -> Vec<Vec2> {
    let Some(bounds) = UvBounds::from_uvs(uvs) else {
        return Vec::new();
    };
    uvs.iter().map(|&uv| bounds.normalize(uv)).collect()
}

/// Planar UV projection defined by an origin and tangent/bitangent axes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PlanarProjection {
    pub origin: Vec3,
    pub u_axis: Vec3,
    pub v_axis: Vec3,
    pub transform: UvTransform,
}

impl PlanarProjection {
    /// Creates a planar projection aligned to one of the canonical world planes.
    #[must_use]
    pub fn from_plane(plane: ProjectionPlane, scale: Vec2) -> Self {
        let (u_axis, v_axis) = match plane {
            ProjectionPlane::XY => (Vec3::X, Vec3::Y),
            ProjectionPlane::XZ => (Vec3::X, Vec3::Z),
            ProjectionPlane::YZ => (Vec3::Z, Vec3::Y),
        };
        Self {
            origin: Vec3::ZERO,
            u_axis,
            v_axis,
            transform: UvTransform {
                scale,
                ..UvTransform::default()
            },
        }
    }

    /// Creates a planar projection oriented perpendicular to `normal`.
    /// Falls back to `+Y` if `normal` is near-zero.
    #[must_use]
    pub fn from_normal(origin: Vec3, normal: Vec3, scale: Vec2) -> Self {
        let n = if normal.length_squared() > EPSILON * EPSILON {
            normal.normalize()
        } else {
            Vec3::Y
        };
        let reference = if n.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
        let u_axis = reference.cross(n).normalize_or_zero();
        let v_axis = n.cross(u_axis).normalize_or_zero();
        Self {
            origin,
            u_axis,
            v_axis,
            transform: UvTransform {
                scale,
                ..UvTransform::default()
            },
        }
    }

    /// Projects a single 3D position onto the plane and returns its UV.
    #[must_use]
    pub fn project(&self, position: Vec3) -> Vec2 {
        let rel = position - self.origin;
        let raw = Vec2::new(rel.dot(self.u_axis), rel.dot(self.v_axis));
        self.transform.apply(raw)
    }

    /// Projects a slice of 3D positions onto the plane.
    #[must_use]
    pub fn project_positions(&self, positions: &[Vec3]) -> Vec<Vec2> {
        positions.iter().map(|&p| self.project(p)).collect()
    }

    /// Projects positions and normalizes the resulting UVs to `[0, 1]^2`.
    #[must_use]
    pub fn project_normalized(&self, positions: &[Vec3]) -> Vec<Vec2> {
        let raw = self.project_positions(positions);
        normalize_uvs(&raw)
    }
}

/// Normalized triplanar blend weights summing to `1.0`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TriplanarWeights {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl TriplanarWeights {
    /// Returns the weights as an array `[x, y, z]`.
    #[must_use]
    pub const fn to_array(self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }
}

/// Computes normalized triplanar blend weights for a surface normal.
///
/// Higher `sharpness` values produce crisper transitions between the three
/// projection planes. Near-zero normals fall back to `(0.0, 1.0, 0.0)`.
#[must_use]
pub fn triplanar_weights(normal: Vec3, sharpness: f32) -> TriplanarWeights {
    if normal.length_squared() <= EPSILON * EPSILON {
        return TriplanarWeights {
            x: 0.0,
            y: 1.0,
            z: 0.0,
        };
    }
    let exp = sharpness.max(0.0);
    let n = normal.normalize().abs();
    let wx = n.x.powf(exp);
    let wy = n.y.powf(exp);
    let wz = n.z.powf(exp);
    let sum = wx + wy + wz;
    if sum <= EPSILON {
        return TriplanarWeights {
            x: 0.0,
            y: 1.0,
            z: 0.0,
        };
    }
    TriplanarWeights {
        x: wx / sum,
        y: wy / sum,
        z: wz / sum,
    }
}

/// Determines the dominant axis-aligned box face for `normal`.
/// Near-zero normals default to [`BoxFace::PosY`].
#[must_use]
pub fn dominant_box_face(normal: Vec3) -> BoxFace {
    let a = normal.abs();
    if a.x <= EPSILON && a.y <= EPSILON && a.z <= EPSILON {
        return BoxFace::PosY;
    }
    if a.x >= a.y && a.x >= a.z {
        if normal.x >= 0.0 {
            BoxFace::PosX
        } else {
            BoxFace::NegX
        }
    } else if a.y >= a.x && a.y >= a.z {
        if normal.y >= 0.0 {
            BoxFace::PosY
        } else {
            BoxFace::NegY
        }
    } else if normal.z >= 0.0 {
        BoxFace::PosZ
    } else {
        BoxFace::NegZ
    }
}

/// Output of box-projecting an indexed triangle mesh (unwelded per corner).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoxUnwrapResult {
    /// Unwelded UV coordinates (3 per triangle).
    pub uvs: Vec<Vec2>,
    /// Dominant box face chosen for each triangle.
    pub triangle_faces: Vec<BoxFace>,
}

/// Box and triplanar UV projection helper.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BoxProjection {
    pub origin: Vec3,
    pub transform: UvTransform,
}

impl Default for BoxProjection {
    fn default() -> Self {
        Self {
            origin: Vec3::ZERO,
            transform: UvTransform::default(),
        }
    }
}

impl BoxProjection {
    /// Creates a box projection centered at `origin` with uniform/non-uniform `scale`.
    #[must_use]
    pub fn new(origin: Vec3, scale: Vec2) -> Self {
        Self {
            origin,
            transform: UvTransform {
                scale,
                ..UvTransform::default()
            },
        }
    }

    /// Projects `position` onto a specific box face.
    #[must_use]
    pub fn project_face(&self, position: Vec3, face: BoxFace) -> Vec2 {
        let p = position - self.origin;
        let raw = match face {
            BoxFace::PosX => Vec2::new(-p.z, p.y),
            BoxFace::NegX => Vec2::new(p.z, p.y),
            BoxFace::PosY => Vec2::new(p.x, -p.z),
            BoxFace::NegY => Vec2::new(p.x, p.z),
            BoxFace::PosZ => Vec2::new(p.x, p.y),
            BoxFace::NegZ => Vec2::new(-p.x, p.y),
        };
        self.transform.apply(raw)
    }

    /// Projects `position` using the dominant box face derived from `normal`.
    #[must_use]
    pub fn project_point(&self, position: Vec3, normal: Vec3) -> Vec2 {
        self.project_face(position, dominant_box_face(normal))
    }

    /// Returns the three axis-aligned triplanar UV coordinates `[uv_x, uv_y, uv_z]`.
    #[must_use]
    pub fn project_triplanar(&self, position: Vec3) -> [Vec2; 3] {
        let p = position - self.origin;
        [
            self.transform.apply(Vec2::new(p.z, p.y)),
            self.transform.apply(Vec2::new(p.x, p.z)),
            self.transform.apply(Vec2::new(p.x, p.y)),
        ]
    }

    /// Projects all three vertices of a triangle onto the triangle's dominant box face.
    #[must_use]
    pub fn project_triangle(&self, p0: Vec3, p1: Vec3, p2: Vec3) -> ([Vec2; 3], BoxFace) {
        let face_normal = (p1 - p0).cross(p2 - p0);
        let face = dominant_box_face(face_normal);
        let uvs = [
            self.project_face(p0, face),
            self.project_face(p1, face),
            self.project_face(p2, face),
        ];
        (uvs, face)
    }

    /// Box-unwraps an indexed triangle mesh so every triangle shares a single
    /// dominant projection plane (avoiding seams inside triangles).
    pub fn project_indexed_mesh(
        &self,
        positions: &[Vec3],
        indices: &[u32],
    ) -> Result<BoxUnwrapResult, UvUnwrapError> {
        if indices.len() % 3 != 0 {
            return Err(UvUnwrapError::IndexCountNotMultipleOfThree {
                count: indices.len(),
            });
        }
        let tri_count = indices.len() / 3;
        let mut uvs = Vec::with_capacity(indices.len());
        let mut triangle_faces = Vec::with_capacity(tri_count);

        for chunk in indices.chunks_exact(3) {
            let i0 = chunk[0] as usize;
            let i1 = chunk[1] as usize;
            let i2 = chunk[2] as usize;
            for &idx in &[i0, i1, i2] {
                if idx >= positions.len() {
                    return Err(UvUnwrapError::InvalidIndex {
                        index: idx,
                        vertex_count: positions.len(),
                    });
                }
            }
            let (tri_uvs, face) =
                self.project_triangle(positions[i0], positions[i1], positions[i2]);
            uvs.extend_from_slice(&tri_uvs);
            triangle_faces.push(face);
        }

        Ok(BoxUnwrapResult {
            uvs,
            triangle_faces,
        })
    }
}

/// Cylindrical UV projection around an arbitrary axis.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CylindricalProjection {
    pub origin: Vec3,
    pub axis: Vec3,
    /// Height used to normalize V into `[0, 1]`. When `<= 0`, V uses raw axial distance.
    pub height: f32,
    pub u_scale: f32,
    pub v_scale: f32,
    /// Azimuth offset in radians specifying where the `u = 0` seam sits.
    pub seam_angle_radians: f32,
}

impl Default for CylindricalProjection {
    fn default() -> Self {
        Self {
            origin: Vec3::ZERO,
            axis: Vec3::Y,
            height: 1.0,
            u_scale: 1.0,
            v_scale: 1.0,
            seam_angle_radians: 0.0,
        }
    }
}

impl CylindricalProjection {
    fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let up = if self.axis.length_squared() > EPSILON * EPSILON {
            self.axis.normalize()
        } else {
            Vec3::Y
        };
        let reference = if up.z.abs() > 0.99 { Vec3::X } else { Vec3::Z };
        let right = up.cross(reference).normalize_or_zero();
        let forward = right.cross(up).normalize_or_zero();
        (right, up, forward)
    }

    /// Projects a single 3D point onto the cylinder.
    ///
    /// Points lying directly on the cylinder axis get `u = 0.0`.
    #[must_use]
    pub fn project(&self, position: Vec3) -> Vec2 {
        let (right, up, forward) = self.basis();
        let rel = position - self.origin;
        let axial = rel.dot(up);
        let x = rel.dot(right);
        let z = rel.dot(forward);

        let u_unit = if x * x + z * z <= EPSILON * EPSILON {
            0.0
        } else {
            let angle = z.atan2(x) - self.seam_angle_radians;
            angle.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU
        };
        let v_unit = if self.height > EPSILON {
            axial / self.height
        } else {
            axial
        };

        Vec2::new(u_unit * self.u_scale, v_unit * self.v_scale)
    }

    /// Projects a slice of 3D positions onto the cylinder.
    #[must_use]
    pub fn project_positions(&self, positions: &[Vec3]) -> Vec<Vec2> {
        positions.iter().map(|&p| self.project(p)).collect()
    }

    /// Projects a triangle and fixes U wrap-around across the cylinder seam.
    #[must_use]
    pub fn unwrap_triangle(&self, positions: [Vec3; 3]) -> [Vec2; 3] {
        let mut uvs = [
            self.project(positions[0]),
            self.project(positions[1]),
            self.project(positions[2]),
        ];
        if self.u_scale.abs() > EPSILON {
            let period = self.u_scale.abs();
            let half = period * 0.5;
            let min_u = uvs[0].x.min(uvs[1].x).min(uvs[2].x);
            let max_u = uvs[0].x.max(uvs[1].x).max(uvs[2].x);
            if max_u - min_u > half {
                for uv in &mut uvs {
                    if uv.x < min_u + half {
                        uv.x += period;
                    }
                }
            }
        }
        uvs
    }
}

/// Input rectangle for the shelf UV atlas packer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AtlasRect {
    /// Caller-defined identifier preserved in the output placement.
    pub id: u32,
    /// Width in texels (must be `> 0`).
    pub width: u32,
    /// Height in texels (must be `> 0`).
    pub height: u32,
}

/// Configuration for [`pack_shelf_atlas`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShelfPackConfig {
    pub max_width: u32,
    pub max_height: u32,
    /// Padding inserted between adjacent rectangles.
    pub padding: u32,
    /// Padding reserved around the outer border of the atlas.
    pub border_padding: u32,
    /// Allows rotating rectangles 90 degrees if it improves shelf height or fit.
    pub allow_rotation: bool,
    /// Rounds the final atlas dimensions up to powers of two (clamped to max bounds).
    pub power_of_two: bool,
}

impl Default for ShelfPackConfig {
    fn default() -> Self {
        Self {
            max_width: 1024,
            max_height: 1024,
            padding: 2,
            border_padding: 0,
            allow_rotation: false,
            power_of_two: true,
        }
    }
}

/// Placement result for a single rectangle inside a [`ShelfAtlas`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AtlasPlacement {
    pub id: u32,
    /// Top-left pixel origin `[x, y]`.
    pub px_min: [u32; 2],
    /// Placed pixel dimensions `[w, h]` (swapped if `rotated` is true).
    pub px_size: [u32; 2],
    /// Normalized minimum UV coordinate in `[0, 1]^2`.
    pub uv_min: Vec2,
    /// Normalized maximum UV coordinate in `[0, 1]^2`.
    pub uv_max: Vec2,
    /// True if the input rectangle was rotated 90 degrees during packing.
    pub rotated: bool,
}

/// Output of the shelf UV atlas packer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShelfAtlas {
    pub width: u32,
    pub height: u32,
    pub placements: Vec<AtlasPlacement>,
    /// Ratio of placed rectangle area to total atlas area in `[0, 1]`.
    pub utilization: f32,
}

impl ShelfAtlas {
    /// Looks up a placement by its caller-defined `id`.
    #[must_use]
    pub fn get(&self, id: u32) -> Option<&AtlasPlacement> {
        self.placements.iter().find(|p| p.id == id)
    }

    /// Remaps a normalized UV in `[0, 1]^2` into the atlas space for item `id`.
    #[must_use]
    pub fn remap_uv(&self, id: u32, normalized_uv: Vec2) -> Option<Vec2> {
        let p = self.get(id)?;
        let local = if p.rotated {
            Vec2::new(normalized_uv.y, 1.0 - normalized_uv.x)
        } else {
            normalized_uv
        };
        Some(p.uv_min + local * (p.uv_max - p.uv_min))
    }
}

#[derive(Debug, Clone, Copy)]
struct Shelf {
    y: u32,
    height: u32,
    cursor_x: u32,
}

#[derive(Debug, Clone, Copy)]
struct RawPlacement {
    id: u32,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    rotated: bool,
}

fn round_up_pow2_clamped(value: u32, max_value: u32) -> u32 {
    if value <= 1 {
        return value.min(max_value);
    }
    match value.checked_next_power_of_two() {
        Some(p) if p <= max_value => p,
        _ => value.min(max_value),
    }
}

/// Packs rectangles into a 2D atlas using a deterministic first-fit decreasing
/// shelf algorithm.
///
/// Rectangles are sorted by descending height (ties broken by descending width,
/// then ascending `id`). Returned placements are sorted by ascending `id`.
pub fn pack_shelf_atlas(
    items: &[AtlasRect],
    config: &ShelfPackConfig,
) -> Result<ShelfAtlas, UvUnwrapError> {
    if config.max_width == 0 || config.max_height == 0 {
        return Err(UvUnwrapError::InvalidAtlasConfig(
            "max_width and max_height must be greater than zero".to_string(),
        ));
    }
    if config.border_padding.saturating_mul(2) >= config.max_width
        || config.border_padding.saturating_mul(2) >= config.max_height
    {
        return Err(UvUnwrapError::InvalidAtlasConfig(
            "border_padding leaves no usable space in atlas".to_string(),
        ));
    }
    if items.is_empty() {
        return Ok(ShelfAtlas {
            width: 0,
            height: 0,
            placements: Vec::new(),
            utilization: 0.0,
        });
    }

    let mut ordered: Vec<(AtlasRect, u32, u32, bool)> = Vec::with_capacity(items.len());
    for &rect in items {
        if rect.width == 0 || rect.height == 0 {
            return Err(UvUnwrapError::InvalidRect {
                id: rect.id,
                width: rect.width,
                height: rect.height,
            });
        }
        // Orient tall rects sideways when rotation is allowed to keep shelves compact.
        let (w, h, rotated) = if config.allow_rotation && rect.height > rect.width {
            (rect.height, rect.width, true)
        } else {
            (rect.width, rect.height, false)
        };
        ordered.push((rect, w, h, rotated));
    }

    ordered.sort_by(|a, b| {
        b.2.cmp(&a.2)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.0.id.cmp(&b.0.id))
    });

    let border = config.border_padding;
    let pad = config.padding;
    let max_x = config.max_width - border;
    let max_y = config.max_height - border;

    let mut shelves: Vec<Shelf> = Vec::new();
    let mut raw: Vec<RawPlacement> = Vec::with_capacity(ordered.len());
    let mut used_width: u32 = border;
    let mut used_height: u32 = border;
    let mut total_area: u64 = 0;

    for (rect, mut w, mut h, mut rotated) in ordered {
        let mut placed = false;

        // First-fit into an existing shelf.
        for shelf in &mut shelves {
            let start_x = if shelf.cursor_x == border {
                border
            } else {
                match shelf.cursor_x.checked_add(pad) {
                    Some(v) => v,
                    None => continue,
                }
            };
            let candidates = if config.allow_rotation && w != h {
                [(w, h, rotated), (h, w, !rotated)]
            } else {
                [(w, h, rotated), (w, h, rotated)]
            };
            for (cw, ch, crot) in candidates {
                if ch <= shelf.height {
                    if let Some(end_x) = start_x.checked_add(cw) {
                        if end_x <= max_x {
                            raw.push(RawPlacement {
                                id: rect.id,
                                x: start_x,
                                y: shelf.y,
                                w: cw,
                                h: ch,
                                rotated: crot,
                            });
                            shelf.cursor_x = end_x;
                            used_width = used_width.max(end_x + border);
                            placed = true;
                            break;
                        }
                    }
                }
            }
            if placed {
                break;
            }
        }

        if !placed {
            let shelf_y = match shelves.last() {
                Some(last) => last
                    .y
                    .checked_add(last.height)
                    .and_then(|v| v.checked_add(pad)),
                None => Some(border),
            };
            let Some(shelf_y) = shelf_y else {
                return Err(UvUnwrapError::AtlasOverflow {
                    id: rect.id,
                    width: rect.width,
                    height: rect.height,
                });
            };

            let mut fit = None;
            if let (Some(ex), Some(ey)) = (border.checked_add(w), shelf_y.checked_add(h)) {
                if ex <= max_x && ey <= max_y {
                    fit = Some((w, h, rotated, ex, ey));
                }
            }
            if fit.is_none() && config.allow_rotation && w != h {
                if let (Some(ex), Some(ey)) = (border.checked_add(h), shelf_y.checked_add(w)) {
                    if ex <= max_x && ey <= max_y {
                        fit = Some((h, w, !rotated, ex, ey));
                    }
                }
            }

            let Some((fw, fh, frot, end_x, end_y)) = fit else {
                return Err(UvUnwrapError::AtlasOverflow {
                    id: rect.id,
                    width: rect.width,
                    height: rect.height,
                });
            };

            w = fw;
            h = fh;
            rotated = frot;
            shelves.push(Shelf {
                y: shelf_y,
                height: h,
                cursor_x: end_x,
            });
            raw.push(RawPlacement {
                id: rect.id,
                x: border,
                y: shelf_y,
                w,
                h,
                rotated,
            });
            used_width = used_width.max(end_x + border);
            used_height = used_height.max(end_y + border);
        }

        total_area += u64::from(rect.width) * u64::from(rect.height);
    }

    let (atlas_w, atlas_h) = if config.power_of_two {
        (
            round_up_pow2_clamped(used_width, config.max_width),
            round_up_pow2_clamped(used_height, config.max_height),
        )
    } else {
        (used_width, used_height)
    };

    let inv_w = 1.0 / atlas_w as f32;
    let inv_h = 1.0 / atlas_h as f32;

    raw.sort_by_key(|p| p.id);
    let placements = raw
        .into_iter()
        .map(|p| AtlasPlacement {
            id: p.id,
            px_min: [p.x, p.y],
            px_size: [p.w, p.h],
            uv_min: Vec2::new(p.x as f32 * inv_w, p.y as f32 * inv_h),
            uv_max: Vec2::new((p.x + p.w) as f32 * inv_w, (p.y + p.h) as f32 * inv_h),
            rotated: p.rotated,
        })
        .collect();

    let atlas_area = (u64::from(atlas_w) * u64::from(atlas_h)).max(1) as f32;
    let utilization = (total_area as f32 / atlas_area).clamp(0.0, 1.0);

    Ok(ShelfAtlas {
        width: atlas_w,
        height: atlas_h,
        placements,
        utilization,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    fn approx_vec2(a: Vec2, b: Vec2, eps: f32) -> bool {
        approx_eq(a.x, b.x, eps) && approx_eq(a.y, b.y, eps)
    }

    #[test]
    fn uv_transform_scale_rotate_offset() {
        let tf = UvTransform {
            scale: Vec2::new(2.0, 1.0),
            rotation_radians: std::f32::consts::FRAC_PI_2,
            offset: Vec2::new(0.5, -0.25),
        };
        let out = tf.apply(Vec2::new(1.0, 0.0));
        // Scaled: (2, 0), rotated +90 deg: (0, 2), offset: (0.5, 1.75)
        assert!(approx_vec2(out, Vec2::new(0.5, 1.75), 1e-5));
    }

    #[test]
    fn planar_projection_canonical_and_normalized() {
        let proj = PlanarProjection::from_plane(ProjectionPlane::XZ, Vec2::new(0.5, 0.5));
        assert!(approx_vec2(
            proj.project(Vec3::new(4.0, 99.0, 2.0)),
            Vec2::new(2.0, 1.0),
            1e-5
        ));

        let positions = vec![
            Vec3::new(-2.0, 0.0, -4.0),
            Vec3::new(2.0, 3.0, 4.0),
            Vec3::new(0.0, 1.0, 0.0),
        ];
        let norm = proj.project_normalized(&positions);
        assert_eq!(norm.len(), 3);
        assert!(approx_vec2(norm[0], Vec2::ZERO, 1e-5));
        assert!(approx_vec2(norm[1], Vec2::ONE, 1e-5));
        assert!(approx_vec2(norm[2], Vec2::new(0.5, 0.5), 1e-5));
    }

    #[test]
    fn planar_projection_degenerate_normal_and_zero_extent() {
        let proj = PlanarProjection::from_normal(Vec3::ZERO, Vec3::ZERO, Vec2::ONE);
        assert!(proj.u_axis.length() > 0.99);
        assert!(proj.v_axis.length() > 0.99);

        let same = vec![Vec3::ONE, Vec3::ONE];
        let norm = proj.project_normalized(&same);
        assert_eq!(norm, vec![Vec2::ZERO, Vec2::ZERO]);
        assert!(normalize_uvs(&[]).is_empty());
    }

    #[test]
    fn triplanar_weights_sum_to_one_and_handle_zero() {
        let w = triplanar_weights(Vec3::new(1.0, 2.0, 3.0), 4.0);
        let sum = w.x + w.y + w.z;
        assert!(approx_eq(sum, 1.0, 1e-5));
        assert!(w.z > w.y && w.y > w.x);

        let fallback = triplanar_weights(Vec3::ZERO, 8.0);
        assert_eq!(fallback.to_array(), [0.0, 1.0, 0.0]);
    }

    #[test]
    fn dominant_box_face_all_axes_and_zero() {
        assert_eq!(dominant_box_face(Vec3::new(1.0, 0.2, 0.1)), BoxFace::PosX);
        assert_eq!(dominant_box_face(Vec3::new(-1.0, 0.2, 0.1)), BoxFace::NegX);
        assert_eq!(dominant_box_face(Vec3::new(0.1, 1.0, 0.1)), BoxFace::PosY);
        assert_eq!(dominant_box_face(Vec3::new(0.1, -1.0, 0.1)), BoxFace::NegY);
        assert_eq!(dominant_box_face(Vec3::new(0.1, 0.1, 1.0)), BoxFace::PosZ);
        assert_eq!(dominant_box_face(Vec3::new(0.1, 0.1, -1.0)), BoxFace::NegZ);
        assert_eq!(dominant_box_face(Vec3::ZERO), BoxFace::PosY);
    }

    #[test]
    fn box_projection_triplanar_and_indexed_mesh() {
        let proj = BoxProjection::default();
        let tri = proj.project_triplanar(Vec3::new(1.0, 2.0, 3.0));
        assert!(approx_vec2(tri[0], Vec2::new(3.0, 2.0), 1e-5));
        assert!(approx_vec2(tri[1], Vec2::new(1.0, 3.0), 1e-5));
        assert!(approx_vec2(tri[2], Vec2::new(1.0, 2.0), 1e-5));

        let positions = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ];
        let res = proj.project_indexed_mesh(&positions, &[0, 1, 2]).unwrap();
        assert_eq!(res.triangle_faces, vec![BoxFace::PosZ]);
        assert_eq!(res.uvs.len(), 3);

        assert_eq!(
            proj.project_indexed_mesh(&positions, &[0, 1]),
            Err(UvUnwrapError::IndexCountNotMultipleOfThree { count: 2 })
        );
        assert_eq!(
            proj.project_indexed_mesh(&positions, &[0, 1, 5]),
            Err(UvUnwrapError::InvalidIndex {
                index: 5,
                vertex_count: 3
            })
        );
    }

    #[test]
    fn cylindrical_projection_seam_fix_and_pole() {
        let proj = CylindricalProjection {
            height: 2.0,
            ..CylindricalProjection::default()
        };

        // On-axis point should not produce NaN.
        let pole = proj.project(Vec3::new(0.0, 1.0, 0.0));
        assert!(approx_vec2(pole, Vec2::new(0.0, 0.5), 1e-5));

        // Triangle crossing the seam around angle = 0 / TAU.
        let p0 = Vec3::new(1.0, 0.0, -0.1);
        let p1 = Vec3::new(1.0, 0.0, 0.1);
        let p2 = Vec3::new(1.0, 1.0, 0.0);
        let raw_u: Vec<f32> = [p0, p1, p2].iter().map(|&p| proj.project(p).x).collect();
        let raw_span = raw_u.iter().copied().fold(f32::NEG_INFINITY, f32::max)
            - raw_u.iter().copied().fold(f32::INFINITY, f32::min);
        assert!(raw_span > 0.5);

        let fixed = proj.unwrap_triangle([p0, p1, p2]);
        let fixed_min = fixed[0].x.min(fixed[1].x).min(fixed[2].x);
        let fixed_max = fixed[0].x.max(fixed[1].x).max(fixed[2].x);
        assert!(fixed_max - fixed_min < 0.5);
    }

    #[test]
    fn shelf_atlas_packs_without_overlap_and_remaps() {
        let rects = vec![
            AtlasRect {
                id: 1,
                width: 64,
                height: 32,
            },
            AtlasRect {
                id: 2,
                width: 32,
                height: 64,
            },
            AtlasRect {
                id: 3,
                width: 48,
                height: 48,
            },
            AtlasRect {
                id: 4,
                width: 16,
                height: 16,
            },
        ];
        let cfg = ShelfPackConfig {
            max_width: 256,
            max_height: 256,
            padding: 2,
            border_padding: 2,
            allow_rotation: false,
            power_of_two: true,
        };
        let atlas = pack_shelf_atlas(&rects, &cfg).unwrap();
        assert!(atlas.width.is_power_of_two());
        assert!(atlas.height.is_power_of_two());
        assert_eq!(atlas.placements.len(), rects.len());
        assert!(atlas.utilization > 0.0 && atlas.utilization <= 1.0);

        // Verify pairwise non-overlap.
        for i in 0..atlas.placements.len() {
            let a = atlas.placements[i];
            assert!(a.uv_min.x >= 0.0 && a.uv_max.x <= 1.0);
            assert!(a.uv_min.y >= 0.0 && a.uv_max.y <= 1.0);
            for b in &atlas.placements[(i + 1)..] {
                let overlap_x = a.px_min[0] < b.px_min[0] + b.px_size[0]
                    && a.px_min[0] + a.px_size[0] > b.px_min[0];
                let overlap_y = a.px_min[1] < b.px_min[1] + b.px_size[1]
                    && a.px_min[1] + a.px_size[1] > b.px_min[1];
                assert!(
                    !(overlap_x && overlap_y),
                    "rects {} and {} overlap",
                    a.id,
                    b.id
                );
            }
        }

        let remapped = atlas.remap_uv(1, Vec2::new(0.5, 0.5)).unwrap();
        let p1 = atlas.get(1).unwrap();
        assert!(approx_vec2(remapped, (p1.uv_min + p1.uv_max) * 0.5, 1e-5));
    }

    #[test]
    fn shelf_atlas_rotation_and_edge_cases() {
        let empty = pack_shelf_atlas(&[], &ShelfPackConfig::default()).unwrap();
        assert_eq!(empty.width, 0);
        assert_eq!(empty.height, 0);
        assert_eq!(empty.utilization, 0.0);

        let bad_cfg = ShelfPackConfig {
            max_width: 0,
            ..ShelfPackConfig::default()
        };
        assert!(matches!(
            pack_shelf_atlas(&[], &bad_cfg),
            Err(UvUnwrapError::InvalidAtlasConfig(_))
        ));

        let zero_rect = [AtlasRect {
            id: 9,
            width: 0,
            height: 8,
        }];
        assert_eq!(
            pack_shelf_atlas(&zero_rect, &ShelfPackConfig::default()),
            Err(UvUnwrapError::InvalidRect {
                id: 9,
                width: 0,
                height: 8
            })
        );

        let too_big = [AtlasRect {
            id: 7,
            width: 50,
            height: 50,
        }];
        let small_cfg = ShelfPackConfig {
            max_width: 32,
            max_height: 32,
            ..ShelfPackConfig::default()
        };
        assert_eq!(
            pack_shelf_atlas(&too_big, &small_cfg),
            Err(UvUnwrapError::AtlasOverflow {
                id: 7,
                width: 50,
                height: 50
            })
        );

        // Tall rect rotated to fit a wide, short atlas.
        let tall = [AtlasRect {
            id: 1,
            width: 8,
            height: 60,
        }];
        let wide_cfg = ShelfPackConfig {
            max_width: 64,
            max_height: 16,
            padding: 0,
            border_padding: 0,
            allow_rotation: true,
            power_of_two: false,
        };
        let atlas = pack_shelf_atlas(&tall, &wide_cfg).unwrap();
        let p = atlas.get(1).unwrap();
        assert!(p.rotated);
        assert_eq!(p.px_size, [60, 8]);
    }
}
