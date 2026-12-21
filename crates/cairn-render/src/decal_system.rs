//! Oriented decal projection, normal-angle fading, and shelf atlas UV allocation.
//!
//! This module provides CPU-side building blocks for deferred or clustered decal rendering:
//! - [`DecalTransform`] and [`DecalProjectionMatrices`] for building oriented decal box
//!   transforms, inverses, world-space AABBs, and UV/depth projection matrices.
//! - [`NormalFadeParams`], [`normal_fade_weight`], and [`box_edge_fade_weight`] for smooth
//!   grazing-angle and box-boundary attenuation.
//! - [`ShelfAtlasAllocator`] for packing variable-sized decal textures into a single atlas
//!   with configurable padding, best-height-fit shelf placement, removal, and compaction.

use std::collections::BTreeMap;
use std::fmt;

use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use serde::{Deserialize, Serialize};

/// Errors produced by decal projection setup, fade configuration, or atlas allocation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DecalError {
    /// Decal box half-extents must all be finite and strictly positive.
    InvalidExtents,
    /// Normal fade parameters must be finite and ordered (`start >= end` in cosine space,
    /// or `0 <= start_deg <= end_deg <= 180` in degree space).
    InvalidNormalFade,
    /// Atlas dimensions must both be greater than zero.
    ZeroAtlasSize,
    /// Requested tile dimensions must both be greater than zero.
    ZeroTileSize,
    /// Tile dimensions (including padding) exceed the atlas dimensions.
    TileExceedsAtlas,
    /// Padding is so large that it overflows dimension arithmetic.
    PaddingTooLarge,
    /// Atlas has no remaining space for the requested tile.
    AtlasFull,
    /// Requested atlas entry ID does not exist or has already been removed.
    UnknownEntry(AtlasEntryId),
}

impl fmt::Display for DecalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidExtents => {
                f.write_str("decal half-extents must be finite and strictly positive")
            }
            Self::InvalidNormalFade => {
                f.write_str("decal normal fade parameters are invalid or out of order")
            }
            Self::ZeroAtlasSize => f.write_str("atlas width and height must be greater than zero"),
            Self::ZeroTileSize => f.write_str("tile width and height must be greater than zero"),
            Self::TileExceedsAtlas => f.write_str("padded tile exceeds atlas dimensions"),
            Self::PaddingTooLarge => f.write_str("atlas padding overflows dimensions"),
            Self::AtlasFull => f.write_str("decal atlas is full"),
            Self::UnknownEntry(id) => write!(f, "unknown atlas entry id {}", id.0),
        }
    }
}

impl std::error::Error for DecalError {}

/// Blending mode describing how a decal composites onto surface G-buffer / material channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DecalBlendMode {
    /// Standard alpha-blended albedo/roughness/normal decal.
    #[default]
    Alpha,
    /// Modifies only the surface normal channel.
    NormalOnly,
    /// Modifies only the albedo/base-color channel.
    AlbedoOnly,
    /// Additive emissive / glow decal.
    Additive,
    /// Multiplicative stain / grime decal.
    Multiply,
}

/// Oriented bounding box (OBB) defining a decal projector volume in world space.
///
/// Convention:
/// - Local `+X` maps to decal texture `U`.
/// - Local `+Y` maps to decal texture `V`.
/// - Local `+Z` points outward along the nominal receiving surface normal;
///   the decal projects along local `-Z`.
/// - `half_extents` defines the half-size along each local axis, so the full volume
///   spans `[-half_extents, +half_extents]` in local unscaled space.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DecalTransform {
    /// World-space center of the decal box.
    pub position: Vec3,
    /// World-space orientation of the decal box.
    pub rotation: Quat,
    /// Positive half-sizes along local X, Y, and Z axes.
    pub half_extents: Vec3,
}

impl Default for DecalTransform {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            half_extents: Vec3::splat(0.5),
        }
    }
}

impl DecalTransform {
    /// Creates a new oriented decal transform.
    #[must_use]
    pub const fn new(position: Vec3, rotation: Quat, half_extents: Vec3) -> Self {
        Self {
            position,
            rotation,
            half_extents,
        }
    }

    /// Creates a decal transform positioned at `position` whose projection normal
    /// (`+Z` local) aligns with `surface_normal`.
    ///
    /// If `surface_normal` is zero-length or non-finite, `Quat::IDENTITY` is used.
    #[must_use]
    pub fn from_normal(position: Vec3, surface_normal: Vec3, half_extents: Vec3) -> Self {
        let rotation = if surface_normal.is_finite() && surface_normal.length_squared() > 1e-8 {
            let n = surface_normal.normalize();
            Quat::from_rotation_arc(Vec3::Z, n)
        } else {
            Quat::IDENTITY
        };
        Self {
            position,
            rotation,
            half_extents,
        }
    }

    /// Returns a safely normalized orientation quaternion, falling back to identity if degenerate.
    #[must_use]
    pub fn normalized_rotation(&self) -> Quat {
        if self.rotation.is_finite() && self.rotation.length_squared() > 1e-8 {
            self.rotation.normalize()
        } else {
            Quat::IDENTITY
        }
    }

    /// Builds the projection matrices for this oriented decal box.
    pub fn build_matrices(&self) -> Result<DecalProjectionMatrices, DecalError> {
        DecalProjectionMatrices::from_transform(self)
    }
}

/// Precomputed matrices for projecting world-space geometry into an oriented decal box.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DecalProjectionMatrices {
    /// Transforms the canonical unit box `[-1, 1]^3` into world space.
    pub local_to_world: Mat4,
    /// Transforms world-space positions into canonical decal box space `[-1, 1]^3`.
    pub world_to_local: Mat4,
    /// Transforms world-space positions directly into normalized `[0, 1]^3` `(u, v, depth)`.
    pub world_to_uv_depth: Mat4,
    /// Unit-length nominal receiving surface normal in world space (local `+Z`).
    pub world_normal_dir: Vec3,
    /// Positive half-extents used to build these matrices.
    pub half_extents: Vec3,
}

impl DecalProjectionMatrices {
    /// Constructs projection matrices from a [`DecalTransform`].
    ///
    /// Returns [`DecalError::InvalidExtents`] if any half-extent is non-finite or `<= 0`.
    pub fn from_transform(transform: &DecalTransform) -> Result<Self, DecalError> {
        let h = transform.half_extents;
        if !h.is_finite() || h.x <= 0.0 || h.y <= 0.0 || h.z <= 0.0 {
            return Err(DecalError::InvalidExtents);
        }

        let pos = if transform.position.is_finite() {
            transform.position
        } else {
            return Err(DecalError::InvalidExtents);
        };

        let rot = transform.normalized_rotation();
        let local_to_world = Mat4::from_scale_rotation_translation(h, rot, pos);
        let world_to_local = local_to_world.inverse();

        // Map canonical [-1, 1]^3 to [0, 1]^3: p_uv = p_local * 0.5 + 0.5
        let local_to_unit_uv = Mat4::from_scale_rotation_translation(
            Vec3::splat(0.5),
            Quat::IDENTITY,
            Vec3::splat(0.5),
        );
        let world_to_uv_depth = local_to_unit_uv * world_to_local;
        let world_normal_dir = (rot * Vec3::Z).normalize();

        Ok(Self {
            local_to_world,
            world_to_local,
            world_to_uv_depth,
            world_normal_dir,
            half_extents: h,
        })
    }

    /// Computes the world-space axis-aligned bounding box `(min, max)` enclosing the decal OBB.
    #[must_use]
    pub fn world_aabb(&self) -> (Vec3, Vec3) {
        let center = self.local_to_world.w_axis.truncate();
        let ax = self.local_to_world.x_axis.truncate().abs();
        let ay = self.local_to_world.y_axis.truncate().abs();
        let az = self.local_to_world.z_axis.truncate().abs();
        let extent = ax + ay + az;
        (center - extent, center + extent)
    }

    /// Transforms a world-space point into canonical decal box space `[-1, 1]^3`.
    #[must_use]
    pub fn world_to_box_local(&self, world_pos: Vec3) -> Vec3 {
        (self.world_to_local * Vec4::from((world_pos, 1.0))).truncate()
    }

    /// Returns `true` if `world_pos` lies inside (or on the boundary of) the decal box.
    #[must_use]
    pub fn contains_world_point(&self, world_pos: Vec3) -> bool {
        if !world_pos.is_finite() {
            return false;
        }
        let local = self.world_to_box_local(world_pos);
        local.x.abs() <= 1.0 && local.y.abs() <= 1.0 && local.z.abs() <= 1.0
    }

    /// Projects a world-space point into normalized `[0, 1]^3` `(u, v, depth)`.
    ///
    /// Returns `None` if the point lies outside the decal box or is non-finite.
    #[must_use]
    pub fn project_world_point(&self, world_pos: Vec3) -> Option<Vec3> {
        if !world_pos.is_finite() {
            return None;
        }
        let local = self.world_to_box_local(world_pos);
        if local.x.abs() > 1.0 || local.y.abs() > 1.0 || local.z.abs() > 1.0 {
            return None;
        }
        let uv_depth = (self.world_to_uv_depth * Vec4::from((world_pos, 1.0))).truncate();
        Some(uv_depth.clamp(Vec3::ZERO, Vec3::ONE))
    }

    /// Projects a world-space point into an atlas UV sub-rectangle and normalized depth.
    ///
    /// Returns `None` if the point lies outside the decal box.
    #[must_use]
    pub fn project_to_atlas_uv(
        &self,
        world_pos: Vec3,
        uv_rect: AtlasUvRect,
    ) -> Option<(Vec2, f32)> {
        let uv_depth = self.project_world_point(world_pos)?;
        let atlas_uv = uv_rect.remap_uv(uv_depth.truncate());
        Some((atlas_uv, uv_depth.z))
    }
}

/// Parameters controlling how a decal fades out at grazing surface angles.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormalFadeParams {
    /// Cosine of the angle at which full decal opacity ends and fading begins.
    /// Surfaces with `dot >= fade_start_cos` receive weight `1.0`.
    pub fade_start_cos: f32,
    /// Cosine of the angle at which decal opacity reaches `0.0`.
    /// Surfaces with `dot <= fade_end_cos` receive weight `0.0`.
    pub fade_end_cos: f32,
    /// If `true`, uses `|dot(surface_normal, decal_normal)|` so back-facing surfaces
    /// facing opposite the decal normal are treated symmetrically.
    pub two_sided: bool,
}

impl Default for NormalFadeParams {
    fn default() -> Self {
        Self {
            fade_start_cos: 0.5, // ~60 degrees
            fade_end_cos: 0.1,   // ~84 degrees
            two_sided: false,
        }
    }
}

impl NormalFadeParams {
    /// Creates validated fade parameters directly from cosine thresholds.
    ///
    /// Requires both values to be finite, in `[-1.0, 1.0]`, and `fade_start_cos >= fade_end_cos`.
    pub fn from_cosines(
        fade_start_cos: f32,
        fade_end_cos: f32,
        two_sided: bool,
    ) -> Result<Self, DecalError> {
        if !fade_start_cos.is_finite()
            || !fade_end_cos.is_finite()
            || !(-1.0..=1.0).contains(&fade_start_cos)
            || !(-1.0..=1.0).contains(&fade_end_cos)
            || fade_start_cos < fade_end_cos
        {
            return Err(DecalError::InvalidNormalFade);
        }
        Ok(Self {
            fade_start_cos,
            fade_end_cos,
            two_sided,
        })
    }

    /// Creates validated fade parameters from incidence angles in degrees.
    ///
    /// `start_deg` is where fade begins (weight `1.0` for angles `<= start_deg`).
    /// `end_deg` is where fade finishes (weight `0.0` for angles `>= end_deg`).
    pub fn from_degrees(start_deg: f32, end_deg: f32, two_sided: bool) -> Result<Self, DecalError> {
        if !start_deg.is_finite()
            || !end_deg.is_finite()
            || start_deg < 0.0
            || end_deg > 180.0
            || start_deg > end_deg
        {
            return Err(DecalError::InvalidNormalFade);
        }
        let fade_start_cos = start_deg.to_radians().cos().clamp(-1.0, 1.0);
        let fade_end_cos = end_deg.to_radians().cos().clamp(-1.0, 1.0);
        Ok(Self {
            fade_start_cos,
            fade_end_cos,
            two_sided,
        })
    }
}

/// Evaluates the smoothstep normal-angle fade weight in `[0.0, 1.0]`.
///
/// Returns `0.0` if either normal is zero-length or non-finite.
#[must_use]
pub fn normal_fade_weight(
    surface_normal: Vec3,
    decal_normal: Vec3,
    params: NormalFadeParams,
) -> f32 {
    if !surface_normal.is_finite()
        || !decal_normal.is_finite()
        || surface_normal.length_squared() <= 1e-8
        || decal_normal.length_squared() <= 1e-8
    {
        return 0.0;
    }

    let s = surface_normal.normalize();
    let d = decal_normal.normalize();
    let mut cos_theta = s.dot(d).clamp(-1.0, 1.0);
    if params.two_sided {
        cos_theta = cos_theta.abs();
    }

    let start = params.fade_start_cos;
    let end = params.fade_end_cos;
    if (start - end).abs() <= 1e-6 {
        return if cos_theta >= start { 1.0 } else { 0.0 };
    }

    let t = ((cos_theta - end) / (start - end)).clamp(0.0, 1.0);
    // Cubic Hermite smoothstep: 3t^2 - 2t^3
    t * t * (3.0 - 2.0 * t)
}

/// Evaluates a smooth attenuation factor near the boundaries of the canonical `[-1, 1]^3` box.
///
/// `edge_fade` specifies the margin in `[0.0, 1.0]` inside each face over which the weight
/// fades smoothly from `0.0` (at the face `|c| == 1`) to `1.0` (at `|c| <= 1 - edge_fade`).
/// Returns `0.0` if `local_pos` is outside the box or non-finite.
#[must_use]
pub fn box_edge_fade_weight(local_pos: Vec3, edge_fade: f32) -> f32 {
    if !local_pos.is_finite() {
        return 0.0;
    }
    let ax = local_pos.x.abs();
    let ay = local_pos.y.abs();
    let az = local_pos.z.abs();
    if ax > 1.0 || ay > 1.0 || az > 1.0 {
        return 0.0;
    }
    let margin = edge_fade.clamp(0.0, 1.0);
    if margin <= 1e-6 {
        return 1.0;
    }

    let axis_weight = |a: f32| -> f32 {
        let dist_to_face = 1.0 - a;
        let t = (dist_to_face / margin).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };

    axis_weight(ax) * axis_weight(ay) * axis_weight(az)
}

/// High-level CPU descriptor for a decal instance.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DecalDescriptor {
    /// Oriented bounding box defining position, rotation, and half-extents.
    pub transform: DecalTransform,
    /// Grazing-angle attenuation parameters.
    pub normal_fade: NormalFadeParams,
    /// Margin in `[0.0, 1.0]` for fading near the decal box boundaries.
    pub edge_fade: f32,
    /// Master opacity multiplier in `[0.0, 1.0]`.
    pub opacity: f32,
    /// Sort priority (higher draws on top of lower).
    pub priority: i32,
    /// Compositing blend mode.
    pub blend_mode: DecalBlendMode,
    /// Normalized sub-rectangle inside the decal texture atlas.
    pub uv_rect: AtlasUvRect,
}

impl Default for DecalDescriptor {
    fn default() -> Self {
        Self {
            transform: DecalTransform::default(),
            normal_fade: NormalFadeParams::default(),
            edge_fade: 0.05,
            opacity: 1.0,
            priority: 0,
            blend_mode: DecalBlendMode::Alpha,
            uv_rect: AtlasUvRect::FULL,
        }
    }
}

/// Result of projecting and shading-weight-testing a world-space surface point against a decal.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DecalSample {
    /// Normalized local UV coordinates in `[0, 1]^2`.
    pub local_uv: Vec2,
    /// UV coordinates remapped into the decal's atlas sub-rectangle.
    pub atlas_uv: Vec2,
    /// Normalized box depth in `[0, 1]`.
    pub depth: f32,
    /// Normal-angle fade weight in `[0, 1]`.
    pub normal_weight: f32,
    /// Box-edge fade weight in `[0, 1]`.
    pub edge_weight: f32,
    /// Final combined opacity (`opacity * normal_weight * edge_weight`).
    pub weight: f32,
}

/// Evaluates whether a world-space surface point receives a decal and computes its UV and weight.
///
/// Returns `None` if the point is outside the decal box or fully faded out (`weight <= 0`).
#[must_use]
pub fn evaluate_decal_sample(
    desc: &DecalDescriptor,
    matrices: &DecalProjectionMatrices,
    world_pos: Vec3,
    world_normal: Vec3,
) -> Option<DecalSample> {
    if !world_pos.is_finite() || desc.opacity <= 0.0 {
        return None;
    }

    let local = matrices.world_to_box_local(world_pos);
    let edge_weight = box_edge_fade_weight(local, desc.edge_fade);
    if edge_weight <= 0.0 {
        return None;
    }

    let normal_weight =
        normal_fade_weight(world_normal, matrices.world_normal_dir, desc.normal_fade);
    if normal_weight <= 0.0 {
        return None;
    }

    let uv_depth = (local * 0.5 + Vec3::splat(0.5)).clamp(Vec3::ZERO, Vec3::ONE);
    let local_uv = uv_depth.truncate();
    let atlas_uv = desc.uv_rect.remap_uv(local_uv);
    let weight = (desc.opacity.clamp(0.0, 1.0) * normal_weight * edge_weight).clamp(0.0, 1.0);
    if weight <= 0.0 {
        return None;
    }

    Some(DecalSample {
        local_uv,
        atlas_uv,
        depth: uv_depth.z,
        normal_weight,
        edge_weight,
        weight,
    })
}

/// Integer pixel rectangle inside a texture atlas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AtlasRect {
    /// Left pixel coordinate.
    pub x: u32,
    /// Top pixel coordinate.
    pub y: u32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl AtlasRect {
    /// Returns the exclusive right pixel coordinate (`x + width`).
    #[must_use]
    pub const fn right(self) -> u32 {
        self.x + self.width
    }

    /// Returns the exclusive bottom pixel coordinate (`y + height`).
    #[must_use]
    pub const fn bottom(self) -> u32 {
        self.y + self.height
    }

    /// Returns the total area in pixels.
    #[must_use]
    pub const fn area(self) -> u64 {
        self.width as u64 * self.height as u64
    }

    /// Returns `true` if `self` and `other` share any interior pixel.
    #[must_use]
    pub const fn overlaps(self, other: Self) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    /// Converts this pixel rectangle into normalized UV coordinates for an atlas of size `(w, h)`.
    #[must_use]
    pub fn to_uv_rect(self, atlas_width: u32, atlas_height: u32) -> AtlasUvRect {
        if atlas_width == 0 || atlas_height == 0 {
            return AtlasUvRect::default();
        }
        let inv_w = 1.0 / atlas_width as f32;
        let inv_h = 1.0 / atlas_height as f32;
        AtlasUvRect {
            min: Vec2::new(self.x as f32 * inv_w, self.y as f32 * inv_h),
            max: Vec2::new(self.right() as f32 * inv_w, self.bottom() as f32 * inv_h),
        }
    }
}

/// Normalized UV sub-rectangle inside a texture atlas.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct AtlasUvRect {
    /// Minimum `(u, v)` coordinate.
    pub min: Vec2,
    /// Maximum `(u, v)` coordinate.
    pub max: Vec2,
}

impl AtlasUvRect {
    /// Full `[0, 1] x [0, 1]` UV rectangle.
    pub const FULL: Self = Self {
        min: Vec2::ZERO,
        max: Vec2::ONE,
    };

    /// Remaps a local UV in `[0, 1]^2` into this atlas sub-rectangle.
    #[must_use]
    pub fn remap_uv(self, local_uv: Vec2) -> Vec2 {
        self.min + (self.max - self.min) * local_uv
    }

    /// Insets this UV rectangle by half a texel on each side to avoid bilinear bleed.
    #[must_use]
    pub fn inset_half_texel(self, atlas_width: u32, atlas_height: u32) -> Self {
        if atlas_width == 0 || atlas_height == 0 {
            return self;
        }
        let half = Vec2::new(0.5 / atlas_width as f32, 0.5 / atlas_height as f32);
        let new_min = self.min + half;
        let new_max = self.max - half;
        if new_min.x > new_max.x || new_min.y > new_max.y {
            let mid = (self.min + self.max) * 0.5;
            Self { min: mid, max: mid }
        } else {
            Self {
                min: new_min,
                max: new_max,
            }
        }
    }

    /// Returns `true` if the UV coordinates are finite, ordered, and within `[0, 1]`.
    #[must_use]
    pub fn is_valid(self) -> bool {
        self.min.is_finite()
            && self.max.is_finite()
            && self.min.x >= 0.0
            && self.min.y >= 0.0
            && self.max.x <= 1.0
            && self.max.y <= 1.0
            && self.min.x <= self.max.x
            && self.min.y <= self.max.y
    }
}

/// Stable handle for an allocated tile inside a [`ShelfAtlasAllocator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct AtlasEntryId(pub u32);

/// Allocation metadata returned by [`ShelfAtlasAllocator::allocate`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AtlasAllocation {
    /// Handle identifying this allocation.
    pub id: AtlasEntryId,
    /// Usable pixel region (excluding padding gutter).
    pub pixel_rect: AtlasRect,
    /// Full reserved pixel region (including padding gutter).
    pub padded_rect: AtlasRect,
    /// Normalized UV rectangle corresponding to `pixel_rect`.
    pub uv_rect: AtlasUvRect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Shelf {
    y: u32,
    height: u32,
    cursor_x: u32,
}

/// Shelf-based 2D rectangle allocator for packing decal textures into an atlas.
///
/// Uses a **best-height-fit** heuristic across open shelves: when allocating a tile,
/// it chooses the existing shelf with enough horizontal room that minimizes unused
/// vertical height (`shelf.height - tile_height`). If none fits, a new shelf is opened.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShelfAtlasAllocator {
    width: u32,
    height: u32,
    padding: u32,
    next_id: u32,
    cursor_y: u32,
    shelves: Vec<Shelf>,
    entries: BTreeMap<AtlasEntryId, AtlasAllocation>,
}

impl ShelfAtlasAllocator {
    /// Creates a new empty shelf atlas allocator.
    ///
    /// `padding` is the pixel gutter reserved between neighboring tiles (on all sides).
    pub fn new(width: u32, height: u32, padding: u32) -> Result<Self, DecalError> {
        if width == 0 || height == 0 {
            return Err(DecalError::ZeroAtlasSize);
        }
        Ok(Self {
            width,
            height,
            padding,
            next_id: 1,
            cursor_y: 0,
            shelves: Vec::new(),
            entries: BTreeMap::new(),
        })
    }

    /// Returns the atlas `(width, height)` in pixels.
    #[must_use]
    pub const fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Returns the configured gutter padding in pixels.
    #[must_use]
    pub const fn padding(&self) -> u32 {
        self.padding
    }

    /// Returns the number of currently open shelves.
    #[must_use]
    pub fn shelf_count(&self) -> usize {
        self.shelves.len()
    }

    /// Returns the number of currently live allocations.
    #[must_use]
    pub fn live_count(&self) -> usize {
        self.entries.len()
    }

    /// Looks up a live allocation by handle.
    #[must_use]
    pub fn get(&self, id: AtlasEntryId) -> Option<&AtlasAllocation> {
        self.entries.get(&id)
    }

    /// Iterates over all live allocations in ID order.
    pub fn iter(&self) -> impl Iterator<Item = &AtlasAllocation> {
        self.entries.values()
    }

    /// Returns the fraction of total atlas area occupied by live usable pixel rects.
    #[must_use]
    pub fn utilization(&self) -> f32 {
        let total = self.width as u64 * self.height as u64;
        if total == 0 {
            return 0.0;
        }
        let used: u64 = self.entries.values().map(|e| e.pixel_rect.area()).sum();
        used as f32 / total as f32
    }

    /// Returns the number of pixels not covered by live usable pixel rects.
    #[must_use]
    pub fn wasted_area(&self) -> u64 {
        let total = self.width as u64 * self.height as u64;
        let used: u64 = self.entries.values().map(|e| e.pixel_rect.area()).sum();
        total.saturating_sub(used)
    }

    /// Allocates a tile of size `(tile_width, tile_height)` in the atlas.
    pub fn allocate(
        &mut self,
        tile_width: u32,
        tile_height: u32,
    ) -> Result<AtlasAllocation, DecalError> {
        if tile_width == 0 || tile_height == 0 {
            return Err(DecalError::ZeroTileSize);
        }

        let id = AtlasEntryId(self.next_id);
        let alloc = self.place_tile(id, tile_width, tile_height)?;
        self.next_id = self.next_id.wrapping_add(1);
        self.entries.insert(id, alloc);
        Ok(alloc)
    }

    /// Removes a live allocation record by handle.
    ///
    /// Note: shelf space is reclaimed when calling [`Self::compact`] or [`Self::clear`].
    pub fn remove(&mut self, id: AtlasEntryId) -> Result<AtlasAllocation, DecalError> {
        self.entries.remove(&id).ok_or(DecalError::UnknownEntry(id))
    }

    /// Clears all allocations and resets all shelves.
    pub fn clear(&mut self) {
        self.shelves.clear();
        self.entries.clear();
        self.cursor_y = 0;
    }

    /// Re-packs all live entries into freshly built shelves sorted by descending height.
    ///
    /// Returns the updated list of allocations in their new positions.
    /// If any previously live entry cannot fit after compaction (should not happen with
    /// shelf packing on valid entries unless height order fragments differently), returns
    /// an error while leaving the previous state untouched.
    pub fn compact(&mut self) -> Result<Vec<AtlasAllocation>, DecalError> {
        let mut items: Vec<(AtlasEntryId, u32, u32)> = self
            .entries
            .values()
            .map(|e| (e.id, e.pixel_rect.width, e.pixel_rect.height))
            .collect();

        // Tallest first reduces vertical waste across shelves; break ties by wider first.
        items.sort_by(|a, b| {
            b.2.cmp(&a.2)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| a.0.cmp(&b.0))
        });

        let mut candidate = Self {
            width: self.width,
            height: self.height,
            padding: self.padding,
            next_id: self.next_id,
            cursor_y: 0,
            shelves: Vec::new(),
            entries: BTreeMap::new(),
        };

        let mut updated = Vec::with_capacity(items.len());
        for (id, w, h) in items {
            let alloc = candidate.place_tile(id, w, h)?;
            candidate.entries.insert(id, alloc);
            updated.push(alloc);
        }

        *self = candidate;
        Ok(updated)
    }

    fn padded_size(&self, w: u32, h: u32) -> Result<(u32, u32), DecalError> {
        let twice_pad = self
            .padding
            .checked_mul(2)
            .ok_or(DecalError::PaddingTooLarge)?;
        let pw = w
            .checked_add(twice_pad)
            .ok_or(DecalError::PaddingTooLarge)?;
        let ph = h
            .checked_add(twice_pad)
            .ok_or(DecalError::PaddingTooLarge)?;
        if pw > self.width || ph > self.height {
            return Err(DecalError::TileExceedsAtlas);
        }
        Ok((pw, ph))
    }

    fn place_tile(
        &mut self,
        id: AtlasEntryId,
        tile_width: u32,
        tile_height: u32,
    ) -> Result<AtlasAllocation, DecalError> {
        let (pw, ph) = self.padded_size(tile_width, tile_height)?;

        // Best-height-fit among existing shelves.
        let mut best_shelf: Option<(usize, u32)> = None;
        for (idx, shelf) in self.shelves.iter().enumerate() {
            if shelf.height >= ph && shelf.cursor_x.saturating_add(pw) <= self.width {
                let waste = shelf.height - ph;
                match best_shelf {
                    Some((_, best_waste)) if waste >= best_waste => {}
                    _ => best_shelf = Some((idx, waste)),
                }
            }
        }

        let (px, py) = if let Some((idx, _)) = best_shelf {
            let shelf = &mut self.shelves[idx];
            let x = shelf.cursor_x;
            let y = shelf.y;
            shelf.cursor_x += pw;
            (x, y)
        } else {
            let new_bottom = self.cursor_y.checked_add(ph).ok_or(DecalError::AtlasFull)?;
            if new_bottom > self.height {
                return Err(DecalError::AtlasFull);
            }
            let y = self.cursor_y;
            self.shelves.push(Shelf {
                y,
                height: ph,
                cursor_x: pw,
            });
            self.cursor_y = new_bottom;
            (0, y)
        };

        let padded_rect = AtlasRect {
            x: px,
            y: py,
            width: pw,
            height: ph,
        };
        let pixel_rect = AtlasRect {
            x: px + self.padding,
            y: py + self.padding,
            width: tile_width,
            height: tile_height,
        };
        let uv_rect = pixel_rect.to_uv_rect(self.width, self.height);

        Ok(AtlasAllocation {
            id,
            pixel_rect,
            padded_rect,
            uv_rect,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    fn vec3_approx_eq(a: Vec3, b: Vec3, eps: f32) -> bool {
        approx_eq(a.x, b.x, eps) && approx_eq(a.y, b.y, eps) && approx_eq(a.z, b.z, eps)
    }

    #[test]
    fn projection_matrix_round_trip_and_center() {
        let t = DecalTransform::new(
            Vec3::new(3.0, -2.0, 5.0),
            Quat::from_euler(glam::EulerRot::YXZ, 0.7, -0.4, 1.1),
            Vec3::new(2.0, 1.5, 0.5),
        );
        let mats = t.build_matrices().expect("valid transform");

        let identity = mats.world_to_local * mats.local_to_world;
        assert!(identity.abs_diff_eq(Mat4::IDENTITY, 1e-4));

        // Center maps to local (0,0,0) and UV-depth (0.5, 0.5, 0.5).
        assert!(vec3_approx_eq(
            mats.world_to_box_local(t.position),
            Vec3::ZERO,
            1e-5
        ));
        let center_uv = mats.project_world_point(t.position).expect("inside");
        assert!(vec3_approx_eq(center_uv, Vec3::splat(0.5), 1e-5));
    }

    #[test]
    fn projection_corners_and_containment() {
        let t = DecalTransform::new(
            Vec3::new(10.0, 0.0, 0.0),
            Quat::IDENTITY,
            Vec3::new(2.0, 4.0, 1.0),
        );
        let mats = t.build_matrices().expect("valid");

        assert!(mats.contains_world_point(Vec3::new(12.0, 4.0, 1.0)));
        assert!(mats.contains_world_point(Vec3::new(8.0, -4.0, -1.0)));
        assert!(!mats.contains_world_point(Vec3::new(12.01, 0.0, 0.0)));
        assert!(!mats.contains_world_point(Vec3::new(f32::NAN, 0.0, 0.0)));

        let uv_min = mats
            .project_world_point(Vec3::new(8.0, -4.0, -1.0))
            .expect("min corner inside");
        let uv_max = mats
            .project_world_point(Vec3::new(12.0, 4.0, 1.0))
            .expect("max corner inside");
        assert!(vec3_approx_eq(uv_min, Vec3::ZERO, 1e-5));
        assert!(vec3_approx_eq(uv_max, Vec3::ONE, 1e-5));
    }

    #[test]
    fn projection_rejects_invalid_extents() {
        for bad in [
            Vec3::new(0.0, 1.0, 1.0),
            Vec3::new(1.0, -0.5, 1.0),
            Vec3::new(1.0, 1.0, f32::NAN),
            Vec3::new(f32::INFINITY, 1.0, 1.0),
        ] {
            let t = DecalTransform::new(Vec3::ZERO, Quat::IDENTITY, bad);
            assert_eq!(t.build_matrices(), Err(DecalError::InvalidExtents));
        }

        let bad_pos = DecalTransform::new(Vec3::new(f32::NAN, 0.0, 0.0), Quat::IDENTITY, Vec3::ONE);
        assert_eq!(bad_pos.build_matrices(), Err(DecalError::InvalidExtents));
    }

    #[test]
    fn projection_handles_zero_quaternion_safely() {
        let t = DecalTransform::new(Vec3::ZERO, Quat::from_xyzw(0.0, 0.0, 0.0, 0.0), Vec3::ONE);
        let mats = t.build_matrices().expect("falls back to identity rotation");
        assert!(vec3_approx_eq(mats.world_normal_dir, Vec3::Z, 1e-5));
    }

    #[test]
    fn world_aabb_rotated_box() {
        let rot = Quat::from_rotation_z(std::f32::consts::FRAC_PI_4);
        let t = DecalTransform::new(Vec3::new(1.0, 2.0, 3.0), rot, Vec3::new(1.0, 1.0, 0.5));
        let mats = t.build_matrices().expect("valid");
        let (min, max) = mats.world_aabb();
        let expected_xy = std::f32::consts::SQRT_2;
        assert!(vec3_approx_eq(
            min,
            Vec3::new(1.0 - expected_xy, 2.0 - expected_xy, 2.5),
            1e-4
        ));
        assert!(vec3_approx_eq(
            max,
            Vec3::new(1.0 + expected_xy, 2.0 + expected_xy, 3.5),
            1e-4
        ));
    }

    #[test]
    fn normal_fade_smoothstep_and_two_sided() {
        let params = NormalFadeParams::from_cosines(0.8, 0.2, false).expect("valid");
        assert!(approx_eq(
            normal_fade_weight(Vec3::Z, Vec3::Z, params),
            1.0,
            1e-5
        ));
        assert!(approx_eq(
            normal_fade_weight(Vec3::X, Vec3::Z, params),
            0.0,
            1e-5
        ));
        assert!(approx_eq(
            normal_fade_weight(-Vec3::Z, Vec3::Z, params),
            0.0,
            1e-5
        ));

        // Midpoint cosine (0.5) should give smoothstep(0.5) = 0.5.
        let mid_normal = Vec3::new((1.0_f32 - 0.25).sqrt(), 0.0, 0.5);
        assert!(approx_eq(
            normal_fade_weight(mid_normal, Vec3::Z, params),
            0.5,
            1e-5
        ));

        // Two-sided accepts opposite normal.
        let two_sided = NormalFadeParams::from_cosines(0.8, 0.2, true).expect("valid");
        assert!(approx_eq(
            normal_fade_weight(-Vec3::Z, Vec3::Z, two_sided),
            1.0,
            1e-5
        ));

        // Zero and NaN normals always produce 0.
        assert_eq!(normal_fade_weight(Vec3::ZERO, Vec3::Z, params), 0.0);
        assert_eq!(normal_fade_weight(Vec3::Z, Vec3::NAN, params), 0.0);
    }

    #[test]
    fn normal_fade_step_and_validation() {
        let step = NormalFadeParams::from_cosines(0.5, 0.5, false).expect("equal allowed");
        assert_eq!(normal_fade_weight(Vec3::Z, Vec3::Z, step), 1.0);
        assert_eq!(normal_fade_weight(Vec3::X, Vec3::Z, step), 0.0);

        let deg = NormalFadeParams::from_degrees(30.0, 75.0, false).expect("valid degrees");
        assert!(deg.fade_start_cos > deg.fade_end_cos);

        assert_eq!(
            NormalFadeParams::from_cosines(0.2, 0.8, false),
            Err(DecalError::InvalidNormalFade)
        );
        assert_eq!(
            NormalFadeParams::from_degrees(80.0, 20.0, false),
            Err(DecalError::InvalidNormalFade)
        );
        assert_eq!(
            NormalFadeParams::from_degrees(-5.0, 45.0, false),
            Err(DecalError::InvalidNormalFade)
        );
    }

    #[test]
    fn box_edge_fade_and_full_sample_eval() {
        assert!(approx_eq(box_edge_fade_weight(Vec3::ZERO, 0.2), 1.0, 1e-5));
        assert_eq!(box_edge_fade_weight(Vec3::new(1.0, 0.0, 0.0), 0.2), 0.0);
        assert_eq!(box_edge_fade_weight(Vec3::new(1.05, 0.0, 0.0), 0.2), 0.0);
        assert_eq!(box_edge_fade_weight(Vec3::new(1.0, 0.0, 0.0), 0.0), 1.0);

        let desc = DecalDescriptor {
            transform: DecalTransform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE),
            normal_fade: NormalFadeParams::from_degrees(45.0, 80.0, false).expect("valid"),
            edge_fade: 0.1,
            opacity: 0.75,
            priority: 10,
            blend_mode: DecalBlendMode::Alpha,
            uv_rect: AtlasUvRect {
                min: Vec2::new(0.25, 0.5),
                max: Vec2::new(0.5, 1.0),
            },
        };
        let mats = desc.transform.build_matrices().expect("valid");
        let sample = evaluate_decal_sample(&desc, &mats, Vec3::ZERO, Vec3::Z).expect("hit");
        assert!(approx_eq(sample.weight, 0.75, 1e-5));
        assert!(approx_eq(sample.atlas_uv.x, 0.375, 1e-5));
        assert!(approx_eq(sample.atlas_uv.y, 0.75, 1e-5));

        // Back-facing normal is culled.
        assert!(evaluate_decal_sample(&desc, &mats, Vec3::ZERO, -Vec3::Z).is_none());
    }

    #[test]
    fn shelf_atlas_basic_packing_and_no_overlap() {
        let mut atlas = ShelfAtlasAllocator::new(128, 128, 2).expect("valid atlas");
        let a = atlas.allocate(32, 24).expect("alloc a");
        let b = atlas.allocate(40, 20).expect("alloc b");
        let c = atlas.allocate(16, 48).expect("alloc c");

        // Padding separates usable and padded bounds cleanly.
        assert_eq!(a.pixel_rect.x, a.padded_rect.x + 2);
        assert_eq!(a.pixel_rect.y, a.padded_rect.y + 2);
        assert!(a.uv_rect.is_valid());
        assert!(b.uv_rect.is_valid());
        assert!(c.uv_rect.is_valid());

        // Best-height-fit places `b` (height 20+4=24) on shelf 0 (height 24+4=28) rather than new shelf.
        assert_eq!(b.padded_rect.y, a.padded_rect.y);

        let all = [a, b, c];
        for i in 0..all.len() {
            for j in (i + 1)..all.len() {
                assert!(!all[i].padded_rect.overlaps(all[j].padded_rect));
            }
        }
        assert_eq!(atlas.live_count(), 3);
        assert!(atlas.utilization() > 0.0 && atlas.utilization() <= 1.0);
    }

    #[test]
    fn shelf_atlas_errors_and_overflow() {
        assert_eq!(
            ShelfAtlasAllocator::new(0, 64, 0).err(),
            Some(DecalError::ZeroAtlasSize)
        );
        let mut atlas = ShelfAtlasAllocator::new(64, 64, 2).expect("valid");
        assert_eq!(atlas.allocate(0, 10).err(), Some(DecalError::ZeroTileSize));
        assert_eq!(
            atlas.allocate(61, 10).err(),
            Some(DecalError::TileExceedsAtlas)
        );
        assert_eq!(
            atlas.allocate(u32::MAX, 1).err(),
            Some(DecalError::PaddingTooLarge)
        );

        // 60 + 2*2 = 64 fills full width and height.
        atlas.allocate(60, 60).expect("fits exactly");
        assert_eq!(atlas.allocate(1, 1).err(), Some(DecalError::AtlasFull));
    }

    #[test]
    fn shelf_atlas_remove_compact_and_serde_round_trip() {
        let mut atlas = ShelfAtlasAllocator::new(128, 64, 0).expect("valid");
        let a = atlas.allocate(64, 20).expect("a");
        let b = atlas.allocate(64, 40).expect("b");
        atlas.remove(a.id).expect("remove a");
        assert_eq!(
            atlas.remove(a.id).err(),
            Some(DecalError::UnknownEntry(a.id))
        );
        assert_eq!(atlas.live_count(), 1);

        let repacked = atlas.compact().expect("compact");
        assert_eq!(repacked.len(), 1);
        assert_eq!(repacked[0].id, b.id);
        assert_eq!(repacked[0].pixel_rect.x, 0);
        assert_eq!(repacked[0].pixel_rect.y, 0);

        // Space is now free for another tile alongside `b`.
        let c = atlas.allocate(64, 40).expect("fits after compact");
        assert!(!c.padded_rect.overlaps(repacked[0].padded_rect));

        let json = serde_json::to_string(&atlas).expect("serialize");
        let decoded: ShelfAtlasAllocator = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded.live_count(), 2);
        assert_eq!(decoded.dimensions(), (128, 64));
    }

    #[test]
    fn atlas_uv_inset_half_texel() {
        let rect = AtlasRect {
            x: 16,
            y: 32,
            width: 32,
            height: 32,
        };
        let uv = rect.to_uv_rect(128, 128);
        let inset = uv.inset_half_texel(128, 128);
        assert!(inset.is_valid());
        assert!(inset.min.x > uv.min.x && inset.min.y > uv.min.y);
        assert!(inset.max.x < uv.max.x && inset.max.y < uv.max.y);

        // Tiny 1x1 region collapses cleanly to midpoint instead of inverting.
        let tiny = AtlasRect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        }
        .to_uv_rect(128, 128);
        let tiny_inset = tiny.inset_half_texel(128, 128);
        assert!(tiny_inset.is_valid());
        assert_eq!(tiny_inset.min, tiny_inset.max);
    }
}
