//! Stable directional cascades for the existing single-texture sun pass.
//! See README.md for the atlas viewport and forward shader contracts.

use crate::shadow_atlas::AtlasRect;
use crate::shadow_cascade::{
    ShadowCascade, compute_csm_splits, fit_light_view_proj, select_cascade,
};
use cairn_scene::FlyCamera;
use glam::{Mat4, Vec2, Vec3, Vec4};

pub const WGSL: &str = include_str!("cascade.wgsl");
pub const BIND_GROUP: u32 = 1;
pub const BINDING: u32 = 3;
pub const MAX_CASCADES: usize = 4;

// Four column-major matrices, four safe UV rectangles and four vec4s.
// Plain vec4 columns can go directly to bytemuck::cast_slice.
const SAFE_UV: usize = 4 * MAX_CASCADES;
const SPLITS: usize = SAFE_UV + MAX_CASCADES;
const BLEND_START: usize = SPLITS + 1;
const FORWARD_NEAR: usize = BLEND_START + 1;
const EYE_COUNT: usize = FORWARD_NEAR + 1;
pub type CascadeUniform = [[f32; 4]; EYE_COUNT + 1];
pub const UNIFORM_BYTES: u64 = size_of::<CascadeUniform>() as u64;

// transport_sun_shadow reaches 12 texels. Keep another texel for bilinear
// footprints and reserve one more during fitting for rounding the center.
const FILTER_GUARD: u32 = 13;
const FIT_BORDER: u32 = FILTER_GUARD + 1;

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// Positive distance along the view axis, capped by the camera far plane.
    pub max_distance: f32,
    /// PSSM linear/logarithmic mix, in [0, 1].
    pub lambda: f32,
    /// Fraction of each logical slice blended into its successor or daylight.
    pub blend_fraction: f32,
    /// Extra world units along the light axis on each side of the receiver sphere.
    pub depth_padding: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            max_distance: 120.0,
            lambda: 0.75,
            blend_fraction: 0.12,
            depth_padding: 24.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blend {
    pub current: usize,
    /// None means unshadowed visibility (1.0) beyond the last slice.
    pub next: Option<usize>,
    pub weight: f32,
}

#[derive(Debug)]
pub struct Frame {
    cascades: Vec<ShadowCascade>,
    uniform: CascadeUniform,
}

impl Frame {
    /// Pass these local matrices to vs_shadow, one per full tile viewport.
    pub fn cascades(&self) -> &[ShadowCascade] {
        &self.cascades
    }

    /// Atlas-space receiver matrices and split data for the fragment stage.
    pub fn uniform(&self) -> &CascadeUniform {
        &self.uniform
    }

    /// CPU equivalent of csm_shadow's selection for debugging and tests.
    /// Input is positive linear view depth, never radial distance or NDC z.
    pub fn blend(&self, view_depth: f32) -> Option<Blend> {
        let current = select_cascade(&self.cascades, view_depth)?;
        let start = self.uniform[BLEND_START][current];
        let end = self.cascades[current].far_plane;
        let weight = if start < end && view_depth > start {
            let t = (view_depth - start) / (end - start);
            t * t * (3.0 - 2.0 * t)
        } else {
            0.0
        };
        Some(Blend {
            current,
            next: (current + 1 < self.cascades.len()).then_some(current + 1),
            weight,
        })
    }
}

impl Settings {
    /// Prepare 1..=4 near-to-far tiles. Use the unjittered camera and the
    /// direction in which sunlight travels (scene.sun_direction).
    /// Invalid inputs return None so the caller can keep its legacy pass.
    pub fn prepare(
        self,
        camera: &FlyCamera,
        aspect: f32,
        sun_direction: Vec3,
        atlas_size: u32,
        tiles: &[AtlasRect],
    ) -> Option<Frame> {
        if !(1..=MAX_CASCADES).contains(&tiles.len())
            || !self.max_distance.is_finite()
            || !(0.0..=1.0).contains(&self.lambda)
            || !(0.0..=1.0).contains(&self.blend_fraction)
            || !(2.0 * self.depth_padding).is_finite()
            || self.depth_padding < 0.0
            || !aspect.is_finite()
            || aspect <= 0.0
            || !camera.position.is_finite()
            || !camera.yaw.is_finite()
            || !camera.pitch.is_finite()
            || !camera.far.is_finite()
            || (camera.is_2d && !camera.ortho_half_height.is_finite())
            || (!camera.is_2d
                && !(camera.fov_y_radians > 0.0 && camera.fov_y_radians < std::f32::consts::PI))
        {
            return None;
        }
        for (i, tile) in tiles.iter().enumerate() {
            let limit = atlas_size.checked_sub(tile.size)?;
            if tile.size <= 2 * FIT_BORDER
                || tile.x > limit
                || tile.y > limit
                || tiles[..i].iter().any(|other| tile.intersects(*other))
            {
                return None;
            }
        }

        let light = sun_direction.try_normalize()?;
        let far = camera.far.min(self.max_distance);
        let splits = compute_csm_splits(tiles.len(), camera.near, far, self.lambda);
        if splits.len() != tiles.len() {
            return None;
        }
        let projection = camera.projection_matrix(aspect);
        let half_extent = Vec2::new(projection.x_axis.x, projection.y_axis.y).recip();
        if !projection.is_finite() || !half_extent.is_finite() || half_extent.min_element() <= 0.0 {
            return None;
        }

        let forward = camera.forward();
        let mut uniform = [[0.0; 4]; EYE_COUNT + 1];
        uniform[FORWARD_NEAR] = forward.extend(camera.near).to_array();
        uniform[EYE_COUNT] = camera.position.extend(tiles.len() as f32).to_array();
        let mut cascades = Vec::with_capacity(tiles.len());
        let mut near = camera.near;
        let mut fit_near = near;
        for (i, (&tile, end)) in tiles.iter().zip(splits).enumerate() {
            if !end.is_finite() || end <= near || end > far {
                return None;
            }
            // The next projection starts where this blend starts. Logical
            // depths keep their original shared endpoints for select_cascade.
            let blend_start = (end - (end - near) * self.blend_fraction).max(near);
            let half_depth = (end - fit_near) * 0.5;
            let center = camera.position + forward * (fit_near + half_depth);
            let extent = if camera.is_2d {
                half_extent
            } else {
                half_extent * end
            };
            let (local, pitch) = fit_tile(
                center,
                extent,
                half_depth,
                light,
                tile.size,
                self.depth_padding,
            )?;
            let atlas = atlas_transform(tile, atlas_size) * local;
            if !atlas.is_finite() {
                return None;
            }
            cascades.push(ShadowCascade::new(i, near, end, local, pitch));
            uniform[i * 4..i * 4 + 4].copy_from_slice(&atlas.to_cols_array_2d());
            let safe = tile.uv_rect_with_gutter(atlas_size, FILTER_GUARD);
            uniform[SAFE_UV + i] = [safe.x, safe.y, safe.x + safe.z, safe.y + safe.w];
            uniform[SPLITS][i] = end;
            uniform[BLEND_START][i] = blend_start;
            near = end;
            fit_near = blend_start;
        }
        Some(Frame { cascades, uniform })
    }
}

fn fit_tile(
    center: Vec3,
    extent: Vec2,
    half_depth: f32,
    light: Vec3,
    resolution: u32,
    padding: f32,
) -> Option<(Mat4, f32)> {
    // The far rectangle bounds both ends of a symmetric camera frustum.
    // Fit its centered box in camera coordinates. The existing sphere fitter
    // then gives identical radii for all poses and ignores TAA jitter.
    let half = extent.extend(half_depth);
    if !center.is_finite() || !half.length_squared().is_finite() || half.length_squared() == 0.0 {
        return None;
    }
    let corners = std::array::from_fn(|i| {
        let sign = |bit: usize| if i & bit == 0 { -1.0 } else { 1.0 };
        half * Vec3::new(sign(1), sign(2), sign(4))
    });
    let inner = resolution - 2 * FIT_BORDER;
    let (fitted, pitch) = fit_light_view_proj(&corners, light, inner, padding);
    if !pitch.is_finite() || pitch <= 0.0 {
        return None;
    }

    // Expand XY by the guard without changing world units per texel. Snap
    // the translation against a world-fixed light basis. Transforming the
    // center through an already centered view would always round zero.
    let scale = inner as f32 / resolution as f32;
    let mut local = Mat4::from_scale(Vec3::new(scale, scale, 1.0)) * fitted;
    let offset = local.transform_vector3(-center);
    let pixels = resolution as f32 * 0.5;
    let snapped = (offset.truncate() * pixels).round() / pixels;
    local.w_axis = Vec4::new(snapped.x, snapped.y, 0.5 + offset.z, 1.0);
    local.is_finite().then_some((local, pitch))
}

// Convert local clip XY to the tile's atlas clip XY. UV grows down in wgpu.
// Preserve Z so the transport filter measures the true blocker distance.
fn atlas_transform(tile: AtlasRect, atlas_size: u32) -> Mat4 {
    let uv = tile.uv_rect(atlas_size);
    Mat4::from_cols(
        Vec4::X * uv.z,
        Vec4::Y * uv.w,
        Vec4::Z,
        Vec4::new(2.0 * uv.x + uv.z - 1.0, 1.0 - 2.0 * uv.y - uv.w, 0.0, 1.0),
    )
}

#[cfg(test)]
mod tests;
