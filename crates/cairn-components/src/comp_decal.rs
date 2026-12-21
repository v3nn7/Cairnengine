//! Decal projection component for projecting materials/textures onto scene surfaces.

use glam::{Vec2, Vec3, Vec4};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

/// Blending mode used when compositing a decal onto the receiving surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum DecalBlendMode {
    /// Standard alpha compositing.
    #[default]
    Alpha,
    /// Multiplicative compositing for grime, stains, and scorch marks.
    Multiply,
    /// Additive compositing for emissive markings and light pools.
    Additive,
}

/// Component describing an oriented box decal projector.
///
/// The decal projects along its local `-Z` axis (with surface alignment measured
/// against the supplied projection normal) within `[-half_extents, +half_extents]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DecalComponent {
    /// Half-size of the local projection box `(x, y, z)`.
    pub half_extents: Vec3,
    /// Optional material asset reference or path.
    pub material_ref: Option<String>,
    /// Optional base-color texture asset reference or path.
    pub texture_ref: Option<String>,
    /// Optional normal map texture asset reference or path.
    pub normal_texture_ref: Option<String>,
    /// Overall opacity multiplier in `[0.0, 1.0]`.
    pub opacity: f32,
    /// Linear RGBA color tint applied to the decal.
    pub color_tint: Vec4,
    /// Angle (in degrees, `[0.0, 90.0]`) between the projection normal and the
    /// receiving surface normal at which fading begins.
    pub normal_angle_fade_start_deg: f32,
    /// Angle (in degrees, `[0.0, 90.0]`) at which the decal fades to zero opacity.
    pub normal_angle_fade_end_deg: f32,
    /// Draw sort order; higher values render on top of lower values.
    pub sort_order: i32,
    /// Blending mode used when compositing onto the surface.
    pub blend_mode: DecalBlendMode,
    /// Whether the decal is enabled for rendering.
    pub enabled: bool,
    /// Optional maximum camera distance before fading out (`0.0` disables distance fade).
    pub fade_distance: f32,
    /// Whether the decal receives scene shadows.
    pub receives_shadows: bool,
    /// UV scale applied to projected coordinates.
    pub uv_scale: Vec2,
    /// UV offset applied to projected coordinates.
    pub uv_offset: Vec2,
}

impl Default for DecalComponent {
    fn default() -> Self {
        Self {
            half_extents: Vec3::splat(0.5),
            material_ref: None,
            texture_ref: None,
            normal_texture_ref: None,
            opacity: 1.0,
            color_tint: Vec4::ONE,
            normal_angle_fade_start_deg: 45.0,
            normal_angle_fade_end_deg: 75.0,
            sort_order: 0,
            blend_mode: DecalBlendMode::Alpha,
            enabled: true,
            fade_distance: 0.0,
            receives_shadows: true,
            uv_scale: Vec2::ONE,
            uv_offset: Vec2::ZERO,
        }
    }
}

impl DecalComponent {
    /// Creates a new decal with sanitized non-negative `half_extents`.
    pub fn new(half_extents: Vec3) -> Self {
        let mut decal = Self::default();
        decal.set_half_extents(half_extents);
        decal
    }

    /// Assigns a material asset reference.
    pub fn with_material(mut self, material_ref: impl Into<String>) -> Self {
        self.material_ref = Some(material_ref.into());
        self
    }

    /// Assigns a base-color texture asset reference.
    pub fn with_texture(mut self, texture_ref: impl Into<String>) -> Self {
        self.texture_ref = Some(texture_ref.into());
        self
    }

    /// Assigns a clamped opacity in `[0.0, 1.0]`.
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.set_opacity(opacity);
        self
    }

    /// Assigns the draw sort order.
    pub fn with_sort_order(mut self, sort_order: i32) -> Self {
        self.sort_order = sort_order;
        self
    }

    /// Assigns the normal angle fade range in degrees, clamped to `[0.0, 90.0]`.
    pub fn with_normal_angle_fade(mut self, start_deg: f32, end_deg: f32) -> Self {
        self.set_normal_angle_fade(start_deg, end_deg);
        self
    }

    /// Returns the full width, height, and depth of the projection box.
    pub fn full_extents(&self) -> Vec3 {
        self.half_extents * 2.0
    }

    /// Returns the volume of the projection box.
    pub fn volume(&self) -> f32 {
        let full = self.full_extents();
        full.x.max(0.0) * full.y.max(0.0) * full.z.max(0.0)
    }

    /// Sets the projection box half-extents, clamping negative or non-finite values to `0.0`.
    pub fn set_half_extents(&mut self, half_extents: Vec3) {
        self.half_extents = Vec3::new(
            non_negative_finite(half_extents.x),
            non_negative_finite(half_extents.y),
            non_negative_finite(half_extents.z),
        );
    }

    /// Sets opacity, clamped to `[0.0, 1.0]`. Non-finite values become `0.0`.
    pub fn set_opacity(&mut self, opacity: f32) {
        self.opacity = clamp_finite(opacity, 0.0, 1.0);
    }

    /// Sets the normal angle fade range in degrees, clamped to `[0.0, 90.0]`
    /// and guaranteeing `end_deg >= start_deg`.
    pub fn set_normal_angle_fade(&mut self, start_deg: f32, end_deg: f32) {
        let start = clamp_finite(start_deg, 0.0, 90.0);
        let end = clamp_finite(end_deg, start, 90.0);
        self.normal_angle_fade_start_deg = start;
        self.normal_angle_fade_end_deg = end;
    }

    /// Sanitizes all numeric fields in place.
    pub fn sanitize(&mut self) {
        self.set_half_extents(self.half_extents);
        self.set_opacity(self.opacity);
        self.color_tint = Vec4::new(
            non_negative_finite(self.color_tint.x),
            non_negative_finite(self.color_tint.y),
            non_negative_finite(self.color_tint.z),
            clamp_finite(self.color_tint.w, 0.0, 1.0),
        );
        self.set_normal_angle_fade(
            self.normal_angle_fade_start_deg,
            self.normal_angle_fade_end_deg,
        );
        self.fade_distance = non_negative_finite(self.fade_distance);
        self.uv_scale = Vec2::new(
            if self.uv_scale.x.is_finite() {
                self.uv_scale.x
            } else {
                1.0
            },
            if self.uv_scale.y.is_finite() {
                self.uv_scale.y
            } else {
                1.0
            },
        );
        self.uv_offset = Vec2::new(
            if self.uv_offset.x.is_finite() {
                self.uv_offset.x
            } else {
                0.0
            },
            if self.uv_offset.y.is_finite() {
                self.uv_offset.y
            } else {
                0.0
            },
        );
    }

    /// Returns `true` if either a non-empty material ref or texture ref is assigned.
    pub fn has_visual_asset(&self) -> bool {
        self.material_ref.as_deref().is_some_and(|s| !s.is_empty())
            || self.texture_ref.as_deref().is_some_and(|s| !s.is_empty())
    }

    /// Returns `true` if the decal is enabled, has positive opacity/alpha, and has non-zero volume.
    pub fn is_visible(&self) -> bool {
        self.enabled
            && self.opacity > 0.0
            && self.color_tint.w > 0.0
            && self.half_extents.x > 0.0
            && self.half_extents.y > 0.0
            && self.half_extents.z > 0.0
    }

    /// Returns `true` if `local_point` lies within `[-half_extents, +half_extents]`.
    pub fn contains_local_point(&self, local_point: Vec3) -> bool {
        local_point.is_finite()
            && local_point.x.abs() <= self.half_extents.x
            && local_point.y.abs() <= self.half_extents.y
            && local_point.z.abs() <= self.half_extents.z
    }

    /// Projects a point in decal-local space into decal UV coordinates.
    ///
    /// Returns `None` if the point lies outside the projection box or if the
    /// X/Y projection extents are zero.
    pub fn project_local_uv(&self, local_point: Vec3) -> Option<Vec2> {
        if self.half_extents.x <= 0.0
            || self.half_extents.y <= 0.0
            || !self.contains_local_point(local_point)
        {
            return None;
        }
        let u = (local_point.x / (self.half_extents.x * 2.0)) + 0.5;
        let v = (local_point.y / (self.half_extents.y * 2.0)) + 0.5;
        Some(Vec2::new(u, v) * self.uv_scale + self.uv_offset)
    }

    /// Computes a smooth normal-angle fade factor in `[0.0, 1.0]`.
    ///
    /// Returns `0.0` for zero-length or non-finite normals. When `start == end`,
    /// acts as a sharp threshold at that angle.
    pub fn normal_fade_factor(&self, projection_normal: Vec3, surface_normal: Vec3) -> f32 {
        let proj = projection_normal.normalize_or_zero();
        let surf = surface_normal.normalize_or_zero();
        if proj == Vec3::ZERO || surf == Vec3::ZERO {
            return 0.0;
        }

        let cos_angle = proj.dot(surf).clamp(-1.0, 1.0);
        let angle_deg = cos_angle.acos().to_degrees();
        let start = clamp_finite(self.normal_angle_fade_start_deg, 0.0, 90.0);
        let end = clamp_finite(self.normal_angle_fade_end_deg, start, 90.0);

        if angle_deg <= start {
            1.0
        } else if angle_deg >= end {
            0.0
        } else {
            let t = (angle_deg - start) / (end - start);
            // Smoothstep falloff from 1.0 to 0.0.
            let smooth = t * t * (3.0 - 2.0 * t);
            (1.0 - smooth).clamp(0.0, 1.0)
        }
    }

    /// Computes the camera distance fade factor in `[0.0, 1.0]`.
    ///
    /// When `fade_distance <= 0.0`, distance fading is disabled and `1.0` is returned.
    /// Otherwise, opacity stays at `1.0` until 75% of `fade_distance`, then fades
    /// linearly to `0.0` at `fade_distance`.
    pub fn distance_fade_factor(&self, distance: f32) -> f32 {
        let max_dist = non_negative_finite(self.fade_distance);
        if max_dist <= 0.0 {
            return 1.0;
        }
        let dist = non_negative_finite(distance);
        let fade_start = max_dist * 0.75;
        if dist <= fade_start {
            1.0
        } else if dist >= max_dist {
            0.0
        } else {
            ((max_dist - dist) / (max_dist - fade_start)).clamp(0.0, 1.0)
        }
    }

    /// Computes the combined effective opacity at a receiving surface point.
    pub fn effective_opacity(
        &self,
        projection_normal: Vec3,
        surface_normal: Vec3,
        distance: f32,
    ) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        clamp_finite(self.opacity, 0.0, 1.0)
            * clamp_finite(self.color_tint.w, 0.0, 1.0)
            * self.normal_fade_factor(projection_normal, surface_normal)
            * self.distance_fade_factor(distance)
    }

    /// Compares two decals by their draw `sort_order`.
    pub fn compare_sort_order(&self, other: &Self) -> Ordering {
        self.sort_order.cmp(&other.sort_order)
    }
}

fn clamp_finite(value: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        min
    }
}

fn non_negative_finite(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_values_are_sensible() {
        let decal = DecalComponent::default();
        assert_eq!(decal.half_extents, Vec3::splat(0.5));
        assert_eq!(decal.full_extents(), Vec3::ONE);
        assert!((decal.volume() - 1.0).abs() < 1e-6);
        assert_eq!(decal.opacity, 1.0);
        assert_eq!(decal.color_tint, Vec4::ONE);
        assert_eq!(decal.normal_angle_fade_start_deg, 45.0);
        assert_eq!(decal.normal_angle_fade_end_deg, 75.0);
        assert_eq!(decal.sort_order, 0);
        assert_eq!(decal.blend_mode, DecalBlendMode::Alpha);
        assert!(decal.enabled);
        assert!(decal.is_visible());
        assert!(!decal.has_visual_asset());
    }

    #[test]
    fn builder_methods_and_asset_check() {
        let decal = DecalComponent::new(Vec3::new(1.0, 2.0, 0.25))
            .with_material("materials/bullet_hole.mat")
            .with_texture("textures/bullet_hole.png")
            .with_opacity(0.8)
            .with_sort_order(12)
            .with_normal_angle_fade(30.0, 60.0);

        assert_eq!(decal.half_extents, Vec3::new(1.0, 2.0, 0.25));
        assert_eq!(
            decal.material_ref.as_deref(),
            Some("materials/bullet_hole.mat")
        );
        assert_eq!(
            decal.texture_ref.as_deref(),
            Some("textures/bullet_hole.png")
        );
        assert!((decal.opacity - 0.8).abs() < 1e-6);
        assert_eq!(decal.sort_order, 12);
        assert_eq!(decal.normal_angle_fade_start_deg, 30.0);
        assert_eq!(decal.normal_angle_fade_end_deg, 60.0);
        assert!(decal.has_visual_asset());

        let empty_ref = DecalComponent::default().with_texture("");
        assert!(!empty_ref.has_visual_asset());
    }

    #[test]
    fn sanitize_clamps_invalid_and_nan_values() {
        let mut decal = DecalComponent {
            half_extents: Vec3::new(-2.0, f32::NAN, 1.5),
            opacity: 2.5,
            color_tint: Vec4::new(-1.0, f32::INFINITY, 0.5, f32::NAN),
            normal_angle_fade_start_deg: 80.0,
            normal_angle_fade_end_deg: 20.0,
            fade_distance: -10.0,
            uv_scale: Vec2::new(f32::NAN, 2.0),
            uv_offset: Vec2::new(f32::INFINITY, -0.5),
            ..Default::default()
        };

        decal.sanitize();

        assert_eq!(decal.half_extents, Vec3::new(0.0, 0.0, 1.5));
        assert_eq!(decal.opacity, 1.0);
        assert_eq!(decal.color_tint, Vec4::new(0.0, 0.0, 0.5, 0.0));
        assert_eq!(decal.normal_angle_fade_start_deg, 80.0);
        assert_eq!(decal.normal_angle_fade_end_deg, 80.0);
        assert_eq!(decal.fade_distance, 0.0);
        assert_eq!(decal.uv_scale, Vec2::new(1.0, 2.0));
        assert_eq!(decal.uv_offset, Vec2::new(0.0, -0.5));
    }

    #[test]
    fn projection_bounds_and_uv_mapping() {
        let mut decal = DecalComponent::new(Vec3::new(1.0, 2.0, 0.5));
        assert!(decal.contains_local_point(Vec3::ZERO));
        assert!(decal.contains_local_point(Vec3::new(1.0, -2.0, 0.5)));
        assert!(!decal.contains_local_point(Vec3::new(1.01, 0.0, 0.0)));
        assert!(!decal.contains_local_point(Vec3::new(f32::NAN, 0.0, 0.0)));

        assert_eq!(decal.project_local_uv(Vec3::ZERO), Some(Vec2::splat(0.5)));
        assert_eq!(
            decal.project_local_uv(Vec3::new(-1.0, -2.0, 0.0)),
            Some(Vec2::ZERO)
        );
        assert_eq!(
            decal.project_local_uv(Vec3::new(1.0, 2.0, 0.0)),
            Some(Vec2::ONE)
        );
        assert_eq!(decal.project_local_uv(Vec3::new(0.0, 0.0, 0.6)), None);

        decal.uv_scale = Vec2::new(2.0, 4.0);
        decal.uv_offset = Vec2::new(0.25, -0.5);
        assert_eq!(
            decal.project_local_uv(Vec3::ZERO),
            Some(Vec2::new(1.25, 1.5))
        );

        decal.set_half_extents(Vec3::new(0.0, 1.0, 1.0));
        assert_eq!(decal.project_local_uv(Vec3::ZERO), None);
    }

    #[test]
    fn normal_angle_fade_smooth_and_hard_thresholds() {
        let decal = DecalComponent::default().with_normal_angle_fade(30.0, 60.0);

        let proj = Vec3::Z;
        // Aligned (0 deg) -> full opacity.
        assert!((decal.normal_fade_factor(proj, Vec3::Z) - 1.0).abs() < 1e-5);
        // Midpoint (45 deg) -> smoothstep(0.5) = 0.5.
        let mid_normal = Vec3::new(
            45.0_f32.to_radians().sin(),
            0.0,
            45.0_f32.to_radians().cos(),
        );
        assert!((decal.normal_fade_factor(proj, mid_normal) - 0.5).abs() < 1e-4);
        // Beyond end (90 deg) -> 0.0.
        assert_eq!(decal.normal_fade_factor(proj, Vec3::X), 0.0);
        // Zero normal -> 0.0.
        assert_eq!(decal.normal_fade_factor(proj, Vec3::ZERO), 0.0);

        // Hard threshold when start == end.
        let hard = DecalComponent::default().with_normal_angle_fade(45.0, 45.0);
        let below = Vec3::new(
            44.0_f32.to_radians().sin(),
            0.0,
            44.0_f32.to_radians().cos(),
        );
        let above = Vec3::new(
            46.0_f32.to_radians().sin(),
            0.0,
            46.0_f32.to_radians().cos(),
        );
        assert_eq!(hard.normal_fade_factor(proj, below), 1.0);
        assert_eq!(hard.normal_fade_factor(proj, above), 0.0);
    }

    #[test]
    fn distance_fade_and_effective_opacity() {
        let mut decal = DecalComponent::default().with_opacity(0.5);
        decal.color_tint.w = 0.8;
        decal.fade_distance = 100.0;

        assert_eq!(decal.distance_fade_factor(0.0), 1.0);
        assert_eq!(decal.distance_fade_factor(75.0), 1.0);
        assert!((decal.distance_fade_factor(87.5) - 0.5).abs() < 1e-5);
        assert_eq!(decal.distance_fade_factor(100.0), 0.0);
        assert_eq!(decal.distance_fade_factor(150.0), 0.0);

        let eff = decal.effective_opacity(Vec3::Z, Vec3::Z, 87.5);
        assert!((eff - 0.2).abs() < 1e-5);

        decal.enabled = false;
        assert_eq!(decal.effective_opacity(Vec3::Z, Vec3::Z, 0.0), 0.0);
    }

    #[test]
    fn sort_order_and_visibility() {
        let back = DecalComponent::default().with_sort_order(-5);
        let front = DecalComponent::default().with_sort_order(10);
        assert_eq!(back.compare_sort_order(&front), Ordering::Less);
        assert_eq!(front.compare_sort_order(&back), Ordering::Greater);
        assert_eq!(back.compare_sort_order(&back), Ordering::Equal);

        let hidden = DecalComponent {
            opacity: 0.0,
            ..Default::default()
        };
        assert!(!hidden.is_visible());

        let mut flat = DecalComponent::default();
        flat.half_extents.z = 0.0;
        assert!(!flat.is_visible());
    }

    #[test]
    fn serde_json_roundtrip() {
        let decal = DecalComponent::new(Vec3::new(0.75, 1.25, 0.4))
            .with_material("mat/scorch")
            .with_texture("tex/scorch.png")
            .with_opacity(0.65)
            .with_sort_order(3)
            .with_normal_angle_fade(25.0, 70.0);

        let json = serde_json::to_string(&decal).expect("serialize decal");
        let parsed: DecalComponent = serde_json::from_str(&json).expect("deserialize decal");
        assert_eq!(decal, parsed);

        // Missing fields should fall back to Default via #[serde(default)].
        let minimal: DecalComponent =
            serde_json::from_str("{}").expect("deserialize minimal decal");
        assert_eq!(minimal, DecalComponent::default());
    }
}
