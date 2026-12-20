//! Terrain foliage scatter component with deterministic instance generation.
//!
//! Provides [`FoliageScatterComponent`] for describing procedural foliage
//! distribution across terrain bounds using density, slope/altitude masks,
//! scale/yaw jitter, optional minimum spacing, and a deterministic PRNG.

use glam::{Mat4, Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// Default seed used by [`FoliageScatterComponent::default`].
pub const DEFAULT_FOLIAGE_SEED: u64 = 0x5EED_F011_A6E0_0001;

/// World-space XZ rectangle used to bound foliage scatter generation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScatterBounds {
    /// Minimum `(x, z)` corner in world units.
    pub min_xz: Vec2,
    /// Maximum `(x, z)` corner in world units.
    pub max_xz: Vec2,
}

impl Default for ScatterBounds {
    fn default() -> Self {
        Self {
            min_xz: Vec2::new(-16.0, -16.0),
            max_xz: Vec2::new(16.0, 16.0),
        }
    }
}

impl ScatterBounds {
    /// Creates new scatter bounds from minimum and maximum XZ corners.
    #[must_use]
    pub const fn new(min_xz: Vec2, max_xz: Vec2) -> Self {
        Self { min_xz, max_xz }
    }

    /// Returns the `(width, depth)` extent of the bounds.
    #[must_use]
    pub fn size(&self) -> Vec2 {
        (self.max_xz - self.min_xz).max(Vec2::ZERO)
    }

    /// Returns the surface area in square world units (`width * depth`).
    #[must_use]
    pub fn area(&self) -> f32 {
        let size = self.size();
        let area = size.x * size.y;
        if area.is_finite() { area.max(0.0) } else { 0.0 }
    }

    /// Returns `true` when all coordinates are finite and `max_xz > min_xz`.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.min_xz.is_finite()
            && self.max_xz.is_finite()
            && self.max_xz.x > self.min_xz.x
            && self.max_xz.y > self.min_xz.y
    }
}

/// Slope-angle filter expressed in degrees relative to world up (`Vec3::Y`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SlopeMask {
    /// Minimum allowed slope angle in degrees (0 = flat).
    pub min_degrees: f32,
    /// Maximum allowed slope angle in degrees (90 = vertical cliff).
    pub max_degrees: f32,
    /// Soft transition width in degrees at the lower and upper boundaries.
    pub feather_degrees: f32,
}

impl Default for SlopeMask {
    fn default() -> Self {
        Self {
            min_degrees: 0.0,
            max_degrees: 35.0,
            feather_degrees: 5.0,
        }
    }
}

impl SlopeMask {
    /// Creates a new slope mask with the given angle range and feather width.
    #[must_use]
    pub const fn new(min_degrees: f32, max_degrees: f32, feather_degrees: f32) -> Self {
        Self {
            min_degrees,
            max_degrees,
            feather_degrees,
        }
    }

    /// Returns the slope angle in degrees between `normal` and `Vec3::Y`.
    ///
    /// Returns `None` if `normal` is zero-length or non-finite.
    #[must_use]
    pub fn slope_degrees(normal: Vec3) -> Option<f32> {
        let len_sq = normal.length_squared();
        if !len_sq.is_finite() || len_sq <= 1e-12 {
            return None;
        }
        let unit = normal / len_sq.sqrt();
        let dot = unit.dot(Vec3::Y).clamp(-1.0, 1.0);
        Some(dot.acos().to_degrees())
    }

    /// Evaluates the slope mask weight in `[0.0, 1.0]` for the given surface normal.
    #[must_use]
    pub fn evaluate(&self, normal: Vec3) -> f32 {
        let Some(angle) = Self::slope_degrees(normal) else {
            return 0.0;
        };
        let (min_d, max_d) = ordered_pair(self.min_degrees, self.max_degrees);
        let min_d = min_d.clamp(0.0, 180.0);
        let max_d = max_d.clamp(0.0, 180.0);
        let feather = self.feather_degrees.max(0.0);

        evaluate_band(angle, min_d, max_d, feather)
    }

    /// Returns `true` if the slope angle evaluates to a positive weight.
    #[must_use]
    pub fn contains(&self, normal: Vec3) -> bool {
        self.evaluate(normal) > 0.0
    }

    /// Clamps and orders mask bounds to valid ranges.
    pub fn sanitize(&mut self) {
        let (min_d, max_d) = ordered_pair(self.min_degrees, self.max_degrees);
        self.min_degrees = min_d.clamp(0.0, 180.0);
        self.max_degrees = max_d.clamp(0.0, 180.0);
        self.feather_degrees = if self.feather_degrees.is_finite() {
            self.feather_degrees.max(0.0)
        } else {
            0.0
        };
    }
}

/// World-space altitude filter along the Y axis.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AltitudeMask {
    /// Minimum allowed terrain height in world units.
    pub min_height: f32,
    /// Maximum allowed terrain height in world units.
    pub max_height: f32,
    /// Soft transition width in world units at the lower and upper boundaries.
    pub feather: f32,
}

impl Default for AltitudeMask {
    fn default() -> Self {
        Self {
            min_height: -1000.0,
            max_height: 1000.0,
            feather: 0.0,
        }
    }
}

impl AltitudeMask {
    /// Creates a new altitude mask with the given height range and feather width.
    #[must_use]
    pub const fn new(min_height: f32, max_height: f32, feather: f32) -> Self {
        Self {
            min_height,
            max_height,
            feather,
        }
    }

    /// Evaluates the altitude mask weight in `[0.0, 1.0]` for the given world Y height.
    #[must_use]
    pub fn evaluate(&self, height: f32) -> f32 {
        if !height.is_finite() {
            return 0.0;
        }
        let (min_h, max_h) = ordered_pair(self.min_height, self.max_height);
        let feather = self.feather.max(0.0);

        evaluate_band(height, min_h, max_h, feather)
    }

    /// Returns `true` if the altitude evaluates to a positive weight.
    #[must_use]
    pub fn contains(&self, height: f32) -> bool {
        self.evaluate(height) > 0.0
    }

    /// Orders height bounds and ensures `feather` is finite and non-negative.
    pub fn sanitize(&mut self) {
        let (min_h, max_h) = ordered_pair(self.min_height, self.max_height);
        self.min_height = min_h;
        self.max_height = max_h;
        self.feather = if self.feather.is_finite() {
            self.feather.max(0.0)
        } else {
            0.0
        };
    }
}

/// A single generated foliage instance placed on terrain.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FoliageInstance {
    /// World-space placement position (including any vertical offset).
    pub position: Vec3,
    /// Normalized terrain surface normal at the placement point.
    pub normal: Vec3,
    /// Rotation around the local up axis in radians.
    pub yaw_radians: f32,
    /// Uniform instance scale factor.
    pub scale: f32,
    /// Deterministic per-instance tint factor in `[0.0, 1.0)`.
    pub color_tint: f32,
    /// Variant index in `0..variant_count`.
    pub variant: u32,
}

impl FoliageInstance {
    /// Builds a model-to-world transform matrix for this foliage instance.
    ///
    /// When `align_to_normal` is `true`, the local `+Y` axis is rotated to
    /// match [`Self::normal`] before applying yaw rotation.
    #[must_use]
    pub fn to_transform(&self, align_to_normal: bool) -> Mat4 {
        let yaw = Quat::from_rotation_y(self.yaw_radians);
        let rotation = if align_to_normal {
            let len_sq = self.normal.length_squared();
            if len_sq.is_finite() && len_sq > 1e-12 {
                let unit = self.normal / len_sq.sqrt();
                Quat::from_rotation_arc(Vec3::Y, unit) * yaw
            } else {
                yaw
            }
        } else {
            yaw
        };
        Mat4::from_scale_rotation_translation(Vec3::splat(self.scale), rotation, self.position)
    }
}

/// Component describing procedural foliage scattering rules for a terrain layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FoliageScatterComponent {
    /// Whether this scatter layer is active.
    pub enabled: bool,
    /// Asset identifier for the foliage mesh or prefab.
    pub mesh_id: String,
    /// Target candidate instances per square world unit.
    pub density: f32,
    /// Deterministic seed controlling placement, jitter, and variant choice.
    pub seed: u64,
    /// Slope angle mask relative to world up.
    pub slope_mask: SlopeMask,
    /// Altitude mask along the world Y axis.
    pub altitude_mask: AltitudeMask,
    /// Minimum uniform instance scale factor.
    pub min_scale: f32,
    /// Maximum uniform instance scale factor.
    pub max_scale: f32,
    /// Base yaw rotation in radians before jitter is applied.
    pub base_yaw_radians: f32,
    /// Symmetric yaw jitter range in radians (`[-jitter/2, +jitter/2]` around base yaw).
    pub yaw_jitter_radians: f32,
    /// Maximum number of candidate samples evaluated per scatter call.
    pub max_instances: usize,
    /// If `true`, generated transforms tilt to align with the terrain normal.
    pub align_to_normal: bool,
    /// Number of mesh/material variants available (`>= 1`).
    pub variant_count: u32,
    /// Minimum XZ distance between accepted instances (`0.0` disables the check).
    pub min_spacing: f32,
    /// Vertical offset applied to each instance position along world Y.
    pub vertical_offset: f32,
}

impl Default for FoliageScatterComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            mesh_id: "foliage_default".to_owned(),
            density: 0.25,
            seed: DEFAULT_FOLIAGE_SEED,
            slope_mask: SlopeMask::default(),
            altitude_mask: AltitudeMask::default(),
            min_scale: 0.85,
            max_scale: 1.25,
            base_yaw_radians: 0.0,
            yaw_jitter_radians: TAU,
            max_instances: 100_000,
            align_to_normal: false,
            variant_count: 1,
            min_spacing: 0.0,
            vertical_offset: 0.0,
        }
    }
}

impl FoliageScatterComponent {
    /// Creates a new scatter component with the given mesh identifier and density.
    #[must_use]
    pub fn new(mesh_id: impl Into<String>, density: f32) -> Self {
        Self {
            mesh_id: mesh_id.into(),
            density: if density.is_finite() {
                density.max(0.0)
            } else {
                0.0
            },
            ..Self::default()
        }
    }

    /// Clamps and normalizes fields so parameters remain self-consistent.
    pub fn sanitize(&mut self) {
        self.density = if self.density.is_finite() {
            self.density.max(0.0)
        } else {
            0.0
        };
        self.slope_mask.sanitize();
        self.altitude_mask.sanitize();

        let (min_s, max_s) = ordered_pair(self.min_scale, self.max_scale);
        self.min_scale = if min_s.is_finite() {
            min_s.max(0.001)
        } else {
            1.0
        };
        self.max_scale = if max_s.is_finite() {
            max_s.max(self.min_scale)
        } else {
            self.min_scale
        };

        self.base_yaw_radians = if self.base_yaw_radians.is_finite() {
            self.base_yaw_radians
        } else {
            0.0
        };
        self.yaw_jitter_radians = if self.yaw_jitter_radians.is_finite() {
            self.yaw_jitter_radians.max(0.0)
        } else {
            0.0
        };
        self.variant_count = self.variant_count.max(1);
        self.min_spacing = if self.min_spacing.is_finite() {
            self.min_spacing.max(0.0)
        } else {
            0.0
        };
        self.vertical_offset = if self.vertical_offset.is_finite() {
            self.vertical_offset
        } else {
            0.0
        };
    }

    /// Evaluates the combined slope and altitude mask weight in `[0.0, 1.0]`.
    #[must_use]
    pub fn evaluate_mask(&self, position: Vec3, normal: Vec3) -> f32 {
        self.slope_mask.evaluate(normal) * self.altitude_mask.evaluate(position.y)
    }

    /// Computes how many candidate positions will be sampled inside `bounds`.
    #[must_use]
    pub fn target_candidate_count(&self, bounds: ScatterBounds) -> usize {
        if !self.enabled || !self.density.is_finite() || self.density <= 0.0 || !bounds.is_valid() {
            return 0;
        }
        let raw = (bounds.area() * self.density).floor();
        if !raw.is_finite() || raw <= 0.0 {
            return 0;
        }
        let capped = raw.min(self.max_instances as f32);
        capped as usize
    }

    /// Derives a deterministic seed for the specified terrain chunk coordinates.
    #[must_use]
    pub fn chunk_seed(&self, chunk_x: i32, chunk_z: i32) -> u64 {
        let mut rng = SplitMix64::new(self.seed);
        let x_bits = (chunk_x as u32) as u64;
        let z_bits = (chunk_z as u32) as u64;
        let mixed = rng.next_u64()
            ^ x_bits.wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ z_bits.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        SplitMix64::new(mixed).next_u64()
    }

    /// Deterministically generates foliage instances inside `bounds` using [`Self::seed`].
    ///
    /// `sample_terrain` receives world `(x, z)` and returns `Option<(height, normal)>`.
    /// Returning `None` skips placement at that coordinate (for example, over holes or water).
    #[must_use]
    pub fn generate_instances<F>(
        &self,
        bounds: ScatterBounds,
        sample_terrain: F,
    ) -> Vec<FoliageInstance>
    where
        F: Fn(f32, f32) -> Option<(f32, Vec3)>,
    {
        self.generate_instances_with_seed(bounds, self.seed, sample_terrain)
    }

    /// Deterministically generates foliage instances inside `bounds` using an explicit `seed`.
    #[must_use]
    pub fn generate_instances_with_seed<F>(
        &self,
        bounds: ScatterBounds,
        seed: u64,
        sample_terrain: F,
    ) -> Vec<FoliageInstance>
    where
        F: Fn(f32, f32) -> Option<(f32, Vec3)>,
    {
        let candidates = self.target_candidate_count(bounds);
        if candidates == 0 {
            return Vec::new();
        }

        let (min_scale, max_scale) = ordered_pair(self.min_scale, self.max_scale);
        let min_scale = if min_scale.is_finite() {
            min_scale.max(0.001)
        } else {
            1.0
        };
        let max_scale = if max_scale.is_finite() {
            max_scale.max(min_scale)
        } else {
            min_scale
        };
        let base_yaw = if self.base_yaw_radians.is_finite() {
            self.base_yaw_radians
        } else {
            0.0
        };
        let half_jitter = if self.yaw_jitter_radians.is_finite() {
            self.yaw_jitter_radians.max(0.0) * 0.5
        } else {
            0.0
        };
        let variants = self.variant_count.max(1);
        let min_spacing_sq = if self.min_spacing.is_finite() && self.min_spacing > 0.0 {
            self.min_spacing * self.min_spacing
        } else {
            0.0
        };
        let vertical_offset = if self.vertical_offset.is_finite() {
            self.vertical_offset
        } else {
            0.0
        };

        let mut rng = SplitMix64::new(seed);
        let mut instances = Vec::with_capacity(candidates);

        for _ in 0..candidates {
            let x = rng.range_f32(bounds.min_xz.x, bounds.max_xz.x);
            let z = rng.range_f32(bounds.min_xz.y, bounds.max_xz.y);
            let mask_roll = rng.next_f32();
            let scale = rng.range_f32(min_scale, max_scale);
            let yaw_offset = rng.range_f32(-half_jitter, half_jitter);
            let color_tint = rng.next_f32();
            let variant = (rng.next_u64() % u64::from(variants)) as u32;

            let Some((height, raw_normal)) = sample_terrain(x, z) else {
                continue;
            };
            if !height.is_finite() {
                continue;
            }
            let norm_len_sq = raw_normal.length_squared();
            if !norm_len_sq.is_finite() || norm_len_sq <= 1e-12 {
                continue;
            }
            let normal = raw_normal / norm_len_sq.sqrt();
            let sample_pos = Vec3::new(x, height, z);

            let weight = self.evaluate_mask(sample_pos, normal);
            if weight <= 0.0 || mask_roll >= weight {
                continue;
            }

            if min_spacing_sq > 0.0 {
                let too_close = instances.iter().any(|existing: &FoliageInstance| {
                    let dx = existing.position.x - x;
                    let dz = existing.position.z - z;
                    dx * dx + dz * dz < min_spacing_sq
                });
                if too_close {
                    continue;
                }
            }

            instances.push(FoliageInstance {
                position: Vec3::new(x, height + vertical_offset, z),
                normal,
                yaw_radians: base_yaw + yaw_offset,
                scale,
                color_tint,
                variant,
            });
        }

        instances
    }

    /// Deterministically generates foliage instances for a square terrain chunk.
    #[must_use]
    pub fn generate_chunk_instances<F>(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        chunk_size: f32,
        sample_terrain: F,
    ) -> Vec<FoliageInstance>
    where
        F: Fn(f32, f32) -> Option<(f32, Vec3)>,
    {
        if !chunk_size.is_finite() || chunk_size <= 0.0 {
            return Vec::new();
        }
        let min_xz = Vec2::new(chunk_x as f32 * chunk_size, chunk_z as f32 * chunk_size);
        let max_xz = min_xz + Vec2::splat(chunk_size);
        let bounds = ScatterBounds::new(min_xz, max_xz);
        let seed = self.chunk_seed(chunk_x, chunk_z);
        self.generate_instances_with_seed(bounds, seed, sample_terrain)
    }

    /// Serializes this component to a JSON string.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Deserializes a component from a JSON string.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}

/// Returns `(min, max)` ordering of two floats, falling back to `0.0` if non-finite.
#[inline]
fn ordered_pair(a: f32, b: f32) -> (f32, f32) {
    let a = if a.is_finite() { a } else { 0.0 };
    let b = if b.is_finite() { b } else { 0.0 };
    if a <= b { (a, b) } else { (b, a) }
}

/// Standard cubic Hermite smoothstep clamped to `[0.0, 1.0]`.
#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if edge1 <= edge0 {
        return if x >= edge0 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Evaluates a band-pass mask `[min_val, max_val]` with symmetric feather falloff.
#[inline]
fn evaluate_band(value: f32, min_val: f32, max_val: f32, feather: f32) -> f32 {
    if feather <= 0.0 {
        return if value >= min_val && value <= max_val {
            1.0
        } else {
            0.0
        };
    }
    let low = smoothstep(min_val - feather, min_val, value);
    let high = 1.0 - smoothstep(max_val, max_val + feather, value);
    (low * high).clamp(0.0, 1.0)
}

/// Fast, deterministic SplitMix64 pseudorandom number generator.
#[derive(Debug, Clone)]
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    #[inline]
    const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    #[inline]
    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    #[inline]
    fn next_f32(&mut self) -> f32 {
        // Use the top 24 bits to produce a uniform float in [0.0, 1.0).
        ((self.next_u64() >> 40) as u32) as f32 * (1.0 / (1u32 << 24) as f32)
    }

    #[inline]
    fn range_f32(&mut self, min: f32, max: f32) -> f32 {
        min + (max - min) * self.next_f32()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat_terrain(_x: f32, _z: f32) -> Option<(f32, Vec3)> {
        Some((10.0, Vec3::Y))
    }

    #[test]
    fn default_component_is_sane() {
        let comp = FoliageScatterComponent::default();
        assert!(comp.enabled);
        assert!(comp.density > 0.0);
        assert!(comp.min_scale <= comp.max_scale);
        assert!(comp.variant_count >= 1);
        assert_eq!(comp.seed, DEFAULT_FOLIAGE_SEED);
    }

    #[test]
    fn scatter_bounds_validation_and_area() {
        let valid = ScatterBounds::new(Vec2::new(-5.0, -2.0), Vec2::new(5.0, 8.0));
        assert!(valid.is_valid());
        assert!((valid.area() - 100.0).abs() < 1e-5);

        let degenerate = ScatterBounds::new(Vec2::new(3.0, 0.0), Vec2::new(3.0, 10.0));
        assert!(!degenerate.is_valid());
        assert_eq!(degenerate.area(), 0.0);

        let inverted = ScatterBounds::new(Vec2::new(10.0, 10.0), Vec2::new(0.0, 0.0));
        assert!(!inverted.is_valid());
        assert_eq!(inverted.area(), 0.0);
    }

    #[test]
    fn slope_mask_handles_angles_and_invalid_normals() {
        let mask = SlopeMask::new(0.0, 30.0, 0.0);
        assert_eq!(mask.evaluate(Vec3::Y), 1.0);
        assert_eq!(mask.evaluate(Vec3::X), 0.0);
        assert_eq!(mask.evaluate(Vec3::ZERO), 0.0);
        assert_eq!(mask.evaluate(Vec3::splat(f32::NAN)), 0.0);

        let angle_45 = Vec3::new(1.0, 1.0, 0.0).normalize();
        assert!(!mask.contains(angle_45));

        let feathered = SlopeMask::new(0.0, 30.0, 20.0);
        let mid_weight = feathered.evaluate(Vec3::new(
            0.0,
            40.0_f32.to_radians().cos(),
            40.0_f32.to_radians().sin(),
        ));
        assert!(mid_weight > 0.0 && mid_weight < 1.0);
    }

    #[test]
    fn altitude_mask_handles_bounds_and_feather() {
        let mask = AltitudeMask::new(10.0, 50.0, 0.0);
        assert_eq!(mask.evaluate(10.0), 1.0);
        assert_eq!(mask.evaluate(30.0), 1.0);
        assert_eq!(mask.evaluate(50.0), 1.0);
        assert_eq!(mask.evaluate(9.99), 0.0);
        assert_eq!(mask.evaluate(50.01), 0.0);
        assert_eq!(mask.evaluate(f32::INFINITY), 0.0);

        let feathered = AltitudeMask::new(10.0, 50.0, 10.0);
        let low_w = feathered.evaluate(5.0);
        let high_w = feathered.evaluate(55.0);
        assert!((low_w - 0.5).abs() < 1e-5);
        assert!((high_w - 0.5).abs() < 1e-5);
    }

    #[test]
    fn generate_instances_is_deterministic() {
        let comp = FoliageScatterComponent {
            density: 0.5,
            seed: 42,
            min_scale: 0.7,
            max_scale: 1.4,
            base_yaw_radians: 0.5,
            yaw_jitter_radians: 1.0,
            variant_count: 3,
            ..Default::default()
        };
        let bounds = ScatterBounds::new(Vec2::ZERO, Vec2::new(20.0, 20.0));

        let run_a = comp.generate_instances(bounds, flat_terrain);
        let run_b = comp.generate_instances(bounds, flat_terrain);
        assert_eq!(run_a, run_b);
        assert_eq!(run_a.len(), 200);

        for inst in &run_a {
            assert!(inst.position.x >= 0.0 && inst.position.x <= 20.0);
            assert!(inst.position.z >= 0.0 && inst.position.z <= 20.0);
            assert!((inst.position.y - 10.0).abs() < 1e-5);
            assert!(inst.scale >= 0.7 && inst.scale <= 1.4);
            assert!(inst.yaw_radians >= 0.0 && inst.yaw_radians <= 1.0);
            assert!(inst.color_tint >= 0.0 && inst.color_tint < 1.0);
            assert!(inst.variant < 3);
        }
    }

    #[test]
    fn disabled_zero_density_and_caps_work() {
        let bounds = ScatterBounds::new(Vec2::ZERO, Vec2::new(100.0, 100.0));

        let disabled = FoliageScatterComponent {
            enabled: false,
            ..Default::default()
        };
        assert!(disabled.generate_instances(bounds, flat_terrain).is_empty());

        let zero_density = FoliageScatterComponent {
            density: 0.0,
            ..Default::default()
        };
        assert!(
            zero_density
                .generate_instances(bounds, flat_terrain)
                .is_empty()
        );

        let capped = FoliageScatterComponent {
            density: 10.0,
            max_instances: 25,
            ..Default::default()
        };
        let out = capped.generate_instances(bounds, flat_terrain);
        assert_eq!(out.len(), 25);
    }

    #[test]
    fn min_spacing_filters_nearby_instances() {
        let comp = FoliageScatterComponent {
            density: 2.0,
            seed: 99,
            min_spacing: 2.5,
            ..Default::default()
        };
        let bounds = ScatterBounds::new(Vec2::ZERO, Vec2::new(15.0, 15.0));
        let out = comp.generate_instances(bounds, flat_terrain);
        assert!(!out.is_empty());

        for i in 0..out.len() {
            for j in (i + 1)..out.len() {
                let dx = out[i].position.x - out[j].position.x;
                let dz = out[i].position.z - out[j].position.z;
                let dist = (dx * dx + dz * dz).sqrt();
                assert!(dist >= 2.5 - 1e-4, "expected >= 2.5, got {dist}");
            }
        }
    }

    #[test]
    fn terrain_sampler_none_and_masks_filter_instances() {
        let comp = FoliageScatterComponent {
            density: 1.0,
            seed: 7,
            slope_mask: SlopeMask::new(0.0, 20.0, 0.0),
            altitude_mask: AltitudeMask::new(5.0, 15.0, 0.0),
            vertical_offset: 0.25,
            ..Default::default()
        };
        let bounds = ScatterBounds::new(Vec2::ZERO, Vec2::new(20.0, 20.0));
        let out = comp.generate_instances(bounds, |x, z| {
            if x < 5.0 {
                None
            } else if x < 10.0 {
                Some((2.0, Vec3::Y)) // below altitude mask
            } else if x < 15.0 {
                Some((10.0, Vec3::X)) // steeper than slope mask
            } else {
                Some((10.0 + z * 0.05, Vec3::Y))
            }
        });
        assert!(!out.is_empty());
        for inst in &out {
            assert!(inst.position.x >= 15.0);
            assert!(inst.position.y >= 10.25 && inst.position.y <= 11.25 + 1e-4);
        }
    }

    #[test]
    fn chunk_generation_is_deterministic_and_spatially_bounded() {
        let comp = FoliageScatterComponent {
            density: 0.5,
            seed: 1234,
            ..Default::default()
        };
        let a = comp.generate_chunk_instances(2, -1, 10.0, flat_terrain);
        let b = comp.generate_chunk_instances(2, -1, 10.0, flat_terrain);
        assert_eq!(a, b);
        assert_eq!(a.len(), 50);
        for inst in &a {
            assert!(inst.position.x >= 20.0 && inst.position.x <= 30.0);
            assert!(inst.position.z >= -10.0 && inst.position.z <= 0.0);
        }
        assert_ne!(comp.chunk_seed(0, 0), comp.chunk_seed(0, 1));
        assert!(
            comp.generate_chunk_instances(0, 0, -5.0, flat_terrain)
                .is_empty()
        );
    }

    #[test]
    fn transform_matrix_and_alignment() {
        let inst = FoliageInstance {
            position: Vec3::new(3.0, 4.0, 5.0),
            normal: Vec3::new(0.0, 1.0, 1.0).normalize(),
            yaw_radians: 0.0,
            scale: 2.0,
            color_tint: 0.5,
            variant: 0,
        };
        let upright = inst.to_transform(false);
        assert!((upright.transform_point3(Vec3::ZERO) - inst.position).length() < 1e-5);
        assert!((upright.transform_vector3(Vec3::Y) - Vec3::new(0.0, 2.0, 0.0)).length() < 1e-5);

        let aligned = inst.to_transform(true);
        let expected_up = inst.normal * inst.scale;
        assert!((aligned.transform_vector3(Vec3::Y) - expected_up).length() < 1e-5);
    }

    #[test]
    fn sanitize_and_serde_roundtrip() {
        let mut comp = FoliageScatterComponent {
            density: -1.0,
            min_scale: 3.0,
            max_scale: 1.0,
            yaw_jitter_radians: -2.0,
            variant_count: 0,
            min_spacing: -5.0,
            slope_mask: SlopeMask::new(40.0, 10.0, -3.0),
            altitude_mask: AltitudeMask::new(100.0, 20.0, -2.0),
            ..Default::default()
        };
        comp.sanitize();

        assert_eq!(comp.density, 0.0);
        assert_eq!(comp.min_scale, 1.0);
        assert_eq!(comp.max_scale, 3.0);
        assert_eq!(comp.yaw_jitter_radians, 0.0);
        assert_eq!(comp.variant_count, 1);
        assert_eq!(comp.min_spacing, 0.0);
        assert_eq!(comp.slope_mask.min_degrees, 10.0);
        assert_eq!(comp.slope_mask.max_degrees, 40.0);
        assert_eq!(comp.slope_mask.feather_degrees, 0.0);
        assert_eq!(comp.altitude_mask.min_height, 20.0);
        assert_eq!(comp.altitude_mask.max_height, 100.0);
        assert_eq!(comp.altitude_mask.feather, 0.0);

        let json = comp.to_json().expect("serialize should succeed");
        let parsed = FoliageScatterComponent::from_json(&json).expect("deserialize should succeed");
        assert_eq!(parsed, comp);
    }
}
