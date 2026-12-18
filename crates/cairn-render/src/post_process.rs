use glam::{Mat3, Vec3};
use serde::{Deserialize, Serialize};

/// Tone-mapping operator applied when converting linear HDR radiance to `[0, 1]` display space.
#[allow(clippy::upper_case_acronyms)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Tonemapper {
    /// Narkowicz ACES filmic approximation (matches `shader.wgsl`).
    #[default]
    ACES,
    /// Classic per-channel Reinhard operator: `x / (1 + x)`.
    Reinhard,
    /// Troy Sobotka's AgX default contrast approximation.
    AgX,
}

/// CPU-side post-processing configuration and reference evaluation helpers.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PostProcessSettings {
    pub bloom_enabled: bool,
    pub bloom_intensity: f32,
    pub vignette_intensity: f32,
    pub chromatic_aberration: f32,
    pub exposure_ev: f32,
    pub tonemapper: Tonemapper,
}

impl Default for PostProcessSettings {
    fn default() -> Self {
        Self {
            bloom_enabled: true,
            bloom_intensity: 0.15,
            vignette_intensity: 0.25,
            chromatic_aberration: 0.0,
            exposure_ev: 0.0,
            tonemapper: Tonemapper::ACES,
        }
    }
}

impl PostProcessSettings {
    /// Returns a sanitized copy with non-finite values replaced and intensities clamped.
    pub fn clamped(self) -> Self {
        Self {
            bloom_enabled: self.bloom_enabled,
            bloom_intensity: sanitize_non_negative(self.bloom_intensity).clamp(0.0, 4.0),
            vignette_intensity: sanitize_non_negative(self.vignette_intensity).clamp(0.0, 1.0),
            chromatic_aberration: sanitize_non_negative(self.chromatic_aberration).clamp(0.0, 1.0),
            exposure_ev: if self.exposure_ev.is_finite() {
                self.exposure_ev.clamp(-16.0, 16.0)
            } else {
                0.0
            },
            tonemapper: self.tonemapper,
        }
    }

    /// Computes the linear exposure multiplier `2^exposure_ev`.
    pub fn exposure_multiplier(&self) -> f32 {
        exposure_multiplier(self.exposure_ev)
    }

    /// Applies exposure scaling to a linear HDR RGB color without tone-mapping.
    pub fn apply_exposure(&self, linear_rgb: Vec3) -> Vec3 {
        sanitize_color(linear_rgb) * self.exposure_multiplier()
    }

    /// Applies exposure and the configured tone-mapper to a linear HDR RGB color.
    pub fn tonemap(&self, linear_rgb: Vec3) -> Vec3 {
        let exposed = self.apply_exposure(linear_rgb);
        tonemap_rgb(self.tonemapper, exposed)
    }

    /// Applies exposure and the configured tone-mapper to a single grayscale HDR value.
    pub fn tonemap_scalar(&self, value: f32) -> f32 {
        let exposed = sanitize_non_negative(value) * self.exposure_multiplier();
        tonemap_scalar(self.tonemapper, exposed)
    }

    /// Evaluates a simple radial vignette multiplier in `[0, 1]` for normalized UVs in `[0, 1]^2`.
    pub fn vignette_factor(&self, uv: [f32; 2]) -> f32 {
        let intensity = sanitize_non_negative(self.vignette_intensity).clamp(0.0, 1.0);
        if intensity == 0.0 {
            return 1.0;
        }
        let u = if uv[0].is_finite() { uv[0] } else { 0.5 };
        let v = if uv[1].is_finite() { uv[1] } else { 0.5 };
        let dx = u - 0.5;
        let dy = v - 0.5;
        // Distance normalized so screen corners (dx=0.5, dy=0.5) map to 1.0.
        let dist_sq = (dx * dx + dy * dy) * 2.0;
        (1.0 - intensity * dist_sq).clamp(0.0, 1.0)
    }
}

/// Computes the linear exposure multiplier `2^exposure_ev` (returns `1.0` for non-finite inputs).
pub fn exposure_multiplier(exposure_ev: f32) -> f32 {
    if !exposure_ev.is_finite() {
        return 1.0;
    }
    let scale = 2.0_f32.powf(exposure_ev);
    if scale.is_finite() && scale >= 0.0 {
        scale
    } else if exposure_ev > 0.0 {
        f32::MAX
    } else {
        0.0
    }
}

/// Applies the selected tone-mapping operator to a linear HDR RGB color (without exposure).
pub fn tonemap_rgb(tonemapper: Tonemapper, linear_rgb: Vec3) -> Vec3 {
    let c = sanitize_color(linear_rgb);
    match tonemapper {
        Tonemapper::ACES => tonemap_aces_rgb(c),
        Tonemapper::Reinhard => tonemap_reinhard_rgb(c),
        Tonemapper::AgX => tonemap_agx_rgb(c),
    }
}

/// Applies the selected tone-mapping operator to a neutral scalar luminance value.
pub fn tonemap_scalar(tonemapper: Tonemapper, value: f32) -> f32 {
    let v = sanitize_non_negative(value);
    tonemap_rgb(tonemapper, Vec3::splat(v)).x
}

/// Narkowicz ACES filmic approximation (matches `crates/cairn-render/src/shader.wgsl`).
pub fn tonemap_aces_rgb(color: Vec3) -> Vec3 {
    let x = sanitize_color(color);
    let num = x * (2.51 * x + Vec3::splat(0.03));
    let den = x * (2.43 * x + Vec3::splat(0.59)) + Vec3::splat(0.14);
    (num / den).clamp(Vec3::ZERO, Vec3::ONE)
}

/// Classic per-channel Reinhard tone-mapping: `x / (1 + x)`.
pub fn tonemap_reinhard_rgb(color: Vec3) -> Vec3 {
    let x = sanitize_color(color);
    (x / (x + Vec3::ONE)).clamp(Vec3::ZERO, Vec3::ONE)
}

/// AgX default contrast approximation (inset matrix -> log2 encoding -> sigmoid -> outset matrix).
pub fn tonemap_agx_rgb(color: Vec3) -> Vec3 {
    // Column-major matrices matching the standard sRGB/Rec.709 AgX inset and outset transforms.
    #[allow(clippy::excessive_precision)]
    const AGX_INSET: Mat3 = Mat3::from_cols(
        Vec3::new(0.842479062253094, 0.0423282422610123, 0.0423756549057051),
        Vec3::new(0.0784335999999992, 0.878468636469772, 0.0784336),
        Vec3::new(0.0792237451477643, 0.0791661274605434, 0.879142973793104),
    );
    #[allow(clippy::excessive_precision)]
    const AGX_OUTSET: Mat3 = Mat3::from_cols(
        Vec3::new(1.19687900512017, -0.0528968517574562, -0.0529716355144438),
        Vec3::new(-0.0980208811401368, 1.15190312990417, -0.0980434501171241),
        Vec3::new(-0.0990297440797205, -0.0989611768448433, 1.15107367264116),
    );
    const MIN_EV: f32 = -12.47393;
    const MAX_EV: f32 = 4.026069;

    let x = sanitize_color(color);
    let mut val = AGX_INSET * x;
    val = val.max(Vec3::splat(1.0e-10));
    val = Vec3::new(val.x.log2(), val.y.log2(), val.z.log2());
    val = ((val - Vec3::splat(MIN_EV)) / (MAX_EV - MIN_EV)).clamp(Vec3::ZERO, Vec3::ONE);
    val = Vec3::new(
        agx_default_contrast_approx(val.x),
        agx_default_contrast_approx(val.y),
        agx_default_contrast_approx(val.z),
    );
    val = AGX_OUTSET * val;
    val.clamp(Vec3::ZERO, Vec3::ONE)
}

fn agx_default_contrast_approx(x: f32) -> f32 {
    let x2 = x * x;
    let x4 = x2 * x2;
    15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2 + 0.1191 * x
        - 0.00232
}

fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

fn sanitize_color(color: Vec3) -> Vec3 {
    Vec3::new(
        sanitize_non_negative(color.x),
        sanitize_non_negative(color.y),
        sanitize_non_negative(color.z),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_approx(a: f32, b: f32, eps: f32) {
        assert!(
            (a - b).abs() <= eps,
            "expected {a} to be within {eps} of {b}"
        );
    }

    #[test]
    fn default_settings_values() {
        let s = PostProcessSettings::default();
        assert!(s.bloom_enabled);
        assert_approx(s.bloom_intensity, 0.15, 1e-6);
        assert_approx(s.vignette_intensity, 0.25, 1e-6);
        assert_approx(s.chromatic_aberration, 0.0, 1e-6);
        assert_approx(s.exposure_ev, 0.0, 1e-6);
        assert_eq!(s.tonemapper, Tonemapper::ACES);
        assert_approx(s.exposure_multiplier(), 1.0, 1e-6);
    }

    #[test]
    fn exposure_multiplier_matches_powers_of_two() {
        assert_approx(exposure_multiplier(0.0), 1.0, 1e-6);
        assert_approx(exposure_multiplier(1.0), 2.0, 1e-6);
        assert_approx(exposure_multiplier(3.0), 8.0, 1e-6);
        assert_approx(exposure_multiplier(-1.0), 0.5, 1e-6);
        assert_approx(exposure_multiplier(-2.0), 0.25, 1e-6);
        assert_approx(exposure_multiplier(f32::NAN), 1.0, 1e-6);
        assert_approx(exposure_multiplier(f32::INFINITY), 1.0, 1e-6);
    }

    #[test]
    fn reinhard_matches_analytic_curve() {
        assert_eq!(tonemap_reinhard_rgb(Vec3::ZERO), Vec3::ZERO);
        let mid = tonemap_reinhard_rgb(Vec3::splat(1.0));
        assert_approx(mid.x, 0.5, 1e-6);
        assert_approx(mid.y, 0.5, 1e-6);
        assert_approx(mid.z, 0.5, 1e-6);
        let bright = tonemap_reinhard_rgb(Vec3::splat(9.0));
        assert_approx(bright.x, 0.9, 1e-6);
    }

    #[test]
    fn aces_maps_black_to_zero_and_saturates_highlights() {
        assert_eq!(tonemap_aces_rgb(Vec3::ZERO), Vec3::ZERO);
        let one = tonemap_aces_rgb(Vec3::splat(1.0));
        // (2.54) / (3.16) ≈ 0.8037975
        assert_approx(one.x, 2.54 / 3.16, 1e-5);
        let high = tonemap_aces_rgb(Vec3::splat(100.0));
        assert!(high.x <= 1.0 && high.x > 0.99);
    }

    #[test]
    fn agx_is_monotonic_and_bounded() {
        let samples = [0.0, 0.01, 0.18, 0.5, 1.0, 4.0, 16.0, 100.0];
        let mut prev = -1.0_f32;
        for &v in &samples {
            let mapped = tonemap_agx_rgb(Vec3::splat(v));
            assert!(mapped.x >= 0.0 && mapped.x <= 1.0);
            assert!(mapped.y >= 0.0 && mapped.y <= 1.0);
            assert!(mapped.z >= 0.0 && mapped.z <= 1.0);
            assert!(
                mapped.x >= prev,
                "AgX should be monotonic for neutral ramp: {prev} -> {}",
                mapped.x
            );
            prev = mapped.x;
        }
    }

    #[test]
    fn settings_tonemap_applies_exposure_and_sanitizes_inputs() {
        let s = PostProcessSettings {
            exposure_ev: 1.0,
            tonemapper: Tonemapper::Reinhard,
            ..Default::default()
        };
        // Input 0.5 * 2^1 = 1.0 -> Reinhard(1.0) = 0.5
        let out = s.tonemap(Vec3::splat(0.5));
        assert_approx(out.x, 0.5, 1e-6);
        assert_approx(s.tonemap_scalar(0.5), 0.5, 1e-6);

        let sanitized = s.tonemap(Vec3::new(-5.0, f32::NAN, f32::INFINITY));
        assert_eq!(sanitized, Vec3::ZERO);
    }

    #[test]
    fn clamped_sanitizes_out_of_range_and_non_finite_values() {
        let raw = PostProcessSettings {
            bloom_enabled: false,
            bloom_intensity: 99.0,
            vignette_intensity: -1.0,
            chromatic_aberration: f32::NAN,
            exposure_ev: f32::INFINITY,
            tonemapper: Tonemapper::AgX,
        };
        let c = raw.clamped();
        assert!(!c.bloom_enabled);
        assert_approx(c.bloom_intensity, 4.0, 1e-6);
        assert_approx(c.vignette_intensity, 0.0, 1e-6);
        assert_approx(c.chromatic_aberration, 0.0, 1e-6);
        assert_approx(c.exposure_ev, 0.0, 1e-6);
        assert_eq!(c.tonemapper, Tonemapper::AgX);
    }

    #[test]
    fn vignette_center_is_one_and_corners_attenuate() {
        let s = PostProcessSettings {
            vignette_intensity: 0.4,
            ..Default::default()
        };
        assert_approx(s.vignette_factor([0.5, 0.5]), 1.0, 1e-6);
        assert_approx(s.vignette_factor([0.0, 0.0]), 0.6, 1e-6);
        assert_approx(s.vignette_factor([1.0, 1.0]), 0.6, 1e-6);
    }

    #[test]
    fn settings_serde_roundtrip() {
        let original = PostProcessSettings {
            bloom_enabled: false,
            bloom_intensity: 0.35,
            vignette_intensity: 0.5,
            chromatic_aberration: 0.02,
            exposure_ev: -0.75,
            tonemapper: Tonemapper::AgX,
        };
        let json = serde_json::to_string(&original).expect("serialize");
        let decoded: PostProcessSettings = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded, original);
    }
}
