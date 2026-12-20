//! CPU/reference HDR tonemapping and post-process RGBA buffer pass.
//!
//! Provides four industry-standard tonemapping operators ([`TonemapOperator::AcesFilmic`],
//! [`TonemapOperator::AgX`], [`TonemapOperator::Reinhard`], and [`TonemapOperator::Neutral`]),
//! paired with EV exposure adjustment, saturation control, radial vignette, deterministic film
//! grain, and optional linear-to-sRGB encoding.

use glam::{Mat3, Vec3};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Supported HDR-to-LDR tonemapping operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TonemapOperator {
    /// Narkowicz (2015) fitted ACES Filmic curve.
    #[default]
    AcesFilmic,
    /// Troy Sobotka's AgX tonemapper with default contrast sigmoid.
    AgX,
    /// Reinhard (or extended Reinhard with configurable white point).
    Reinhard,
    /// Khronos PBR Neutral tonemapper for hue-preserving highlight rolloff.
    Neutral,
}

/// Radial vignette post-process settings.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VignetteSettings {
    /// Whether the vignette effect is applied.
    pub enabled: bool,
    /// Darkening strength in `[0.0, 1.0]`.
    pub intensity: f32,
    /// Falloff softness in `[0.01, 1.0]`.
    pub smoothness: f32,
    /// Shape roundness in `[0.0, 1.0]`, where `1.0` is circular and `0.0` matches aspect ratio.
    pub roundness: f32,
}

impl Default for VignetteSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            intensity: 0.35,
            smoothness: 0.5,
            roundness: 1.0,
        }
    }
}

/// Deterministic film grain post-process settings.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FilmGrainSettings {
    /// Whether film grain is applied.
    pub enabled: bool,
    /// Noise amplitude in `[0.0, 1.0]`.
    pub intensity: f32,
    /// Deterministic per-frame seed.
    pub seed: u32,
    /// When `true`, adds independent RGB channel grain; otherwise monochrome luminance grain.
    pub colored: bool,
}

impl Default for FilmGrainSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            intensity: 0.04,
            seed: 0,
            colored: false,
        }
    }
}

/// Complete configuration for the tonemap, exposure, vignette, and film grain pass.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TonemapParams {
    /// Active tonemapping operator.
    pub operator: TonemapOperator,
    /// Exposure compensation in EV stops (`multiplier = 2^exposure_ev`).
    pub exposure_ev: f32,
    /// White point used by [`TonemapOperator::Reinhard`]. Non-positive or non-finite values use
    /// the classic unbounded `x / (1 + x)` curve.
    pub white_point: f32,
    /// Post-tonemap saturation multiplier (`1.0` = neutral, `0.0` = grayscale).
    pub saturation: f32,
    /// Vignette configuration.
    pub vignette: VignetteSettings,
    /// Film grain configuration.
    pub grain: FilmGrainSettings,
    /// Encode linear output to sRGB after post-processing.
    pub apply_srgb: bool,
}

impl Default for TonemapParams {
    fn default() -> Self {
        Self {
            operator: TonemapOperator::AcesFilmic,
            exposure_ev: 0.0,
            white_point: 4.0,
            saturation: 1.0,
            vignette: VignetteSettings::default(),
            grain: FilmGrainSettings::default(),
            apply_srgb: true,
        }
    }
}

/// Error returned when a flat RGBA buffer does not match the declared image dimensions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TonemapError {
    /// Image dimensions overflowed `usize` when computing the expected buffer length.
    DimensionOverflow { width: u32, height: u32 },
    /// Buffer length did not match `width * height * 4`.
    InvalidBufferLength { expected: usize, actual: usize },
}

impl fmt::Display for TonemapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DimensionOverflow { width, height } => {
                write!(f, "RGBA buffer dimensions overflow usize: {width}x{height}")
            }
            Self::InvalidBufferLength { expected, actual } => {
                write!(
                    f,
                    "invalid RGBA buffer length: expected {expected} floats, got {actual}"
                )
            }
        }
    }
}

impl std::error::Error for TonemapError {}

// AgX inset/outset matrices in column-major order matching GLSL mat3 layout.
const AGX_INSET: Mat3 = Mat3::from_cols_array(&[
    0.842479, 0.078434, 0.079224, // col 0
    0.042328, 0.878469, 0.079166, // col 1
    0.042376, 0.078434, 0.879143, // col 2
]);

const AGX_OUTSET: Mat3 = Mat3::from_cols_array(&[
    1.196879, -0.098021, -0.099030, // col 0
    -0.052897, 1.151903, -0.098961, // col 1
    -0.052972, -0.098043, 1.151074, // col 2
]);

const AGX_MIN_EV: f32 = -12.47393;
const AGX_MAX_EV: f32 = 4.026069;

const LUMA_REC709: Vec3 = Vec3::new(0.2126, 0.7152, 0.0722);

#[inline]
fn sanitize_non_neg(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

#[inline]
fn sanitize_vec3(v: Vec3) -> Vec3 {
    Vec3::new(
        sanitize_non_neg(v.x),
        sanitize_non_neg(v.y),
        sanitize_non_neg(v.z),
    )
}

/// Converts an exposure value in EV stops to a linear light multiplier.
#[inline]
#[must_use]
pub fn exposure_multiplier(exposure_ev: f32) -> f32 {
    if exposure_ev.is_finite() {
        exposure_ev.clamp(-32.0, 32.0).exp2()
    } else {
        1.0
    }
}

/// Encodes a single linear channel in `[0.0, 1.0]` to sRGB.
#[inline]
#[must_use]
pub fn linear_to_srgb(channel: f32) -> f32 {
    let c = sanitize_non_neg(channel).min(1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Encodes a linear RGB color to sRGB.
#[inline]
#[must_use]
pub fn linear_to_srgb_vec3(rgb: Vec3) -> Vec3 {
    Vec3::new(
        linear_to_srgb(rgb.x),
        linear_to_srgb(rgb.y),
        linear_to_srgb(rgb.z),
    )
}

/// Applies the Narkowicz (2015) ACES Filmic tonemapping curve to a linear RGB color.
#[inline]
#[must_use]
pub fn tonemap_aces_filmic(rgb: Vec3) -> Vec3 {
    let x = sanitize_vec3(rgb);
    let numerator = x * (2.51 * x + 0.03);
    let denominator = x * (2.43 * x + 0.59) + 0.14;
    (numerator / denominator).clamp(Vec3::ZERO, Vec3::ONE)
}

#[inline]
fn agx_default_contrast_approx(x: Vec3) -> Vec3 {
    let x2 = x * x;
    let x4 = x2 * x2;
    15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2 + 0.1191 * x
        - 0.00232
}

/// Applies the AgX tonemapping curve and returns a linear RGB color in `[0.0, 1.0]`.
#[inline]
#[must_use]
pub fn tonemap_agx(rgb: Vec3) -> Vec3 {
    let x = sanitize_vec3(rgb);
    let inset = AGX_INSET * x;
    let log_range = AGX_MAX_EV - AGX_MIN_EV;
    let encoded = Vec3::new(
        ((inset.x.max(1e-10).log2() - AGX_MIN_EV) / log_range).clamp(0.0, 1.0),
        ((inset.y.max(1e-10).log2() - AGX_MIN_EV) / log_range).clamp(0.0, 1.0),
        ((inset.z.max(1e-10).log2() - AGX_MIN_EV) / log_range).clamp(0.0, 1.0),
    );
    let curved = agx_default_contrast_approx(encoded);
    let outset = (AGX_OUTSET * curved).clamp(Vec3::ZERO, Vec3::ONE);
    // AgX default contrast polynomial outputs display-referred (~2.2 gamma) values.
    Vec3::new(outset.x.powf(2.2), outset.y.powf(2.2), outset.z.powf(2.2))
}

/// Applies the Reinhard tonemapping curve to a linear RGB color.
///
/// When `white_point` is finite and strictly positive, the extended Reinhard operator is used.
#[inline]
#[must_use]
pub fn tonemap_reinhard(rgb: Vec3, white_point: f32) -> Vec3 {
    let x = sanitize_vec3(rgb);
    let mapped = if white_point.is_finite() && white_point > 0.0 {
        let w2 = white_point * white_point;
        x * (Vec3::ONE + x / w2) / (Vec3::ONE + x)
    } else {
        x / (Vec3::ONE + x)
    };
    mapped.clamp(Vec3::ZERO, Vec3::ONE)
}

/// Applies the Khronos PBR Neutral tonemapping curve to a linear RGB color.
#[inline]
#[must_use]
pub fn tonemap_neutral(rgb: Vec3) -> Vec3 {
    const START_COMPRESSION: f32 = 0.76;
    const DESATURATION: f32 = 0.15;

    let color = sanitize_vec3(rgb);
    let min_c = color.x.min(color.y).min(color.z);
    let offset = if min_c < 0.08 {
        min_c - 6.25 * min_c * min_c
    } else {
        0.04
    };
    let mut c = (color - Vec3::splat(offset)).max(Vec3::ZERO);
    let peak = c.x.max(c.y).max(c.z);
    if peak < START_COMPRESSION {
        return c.clamp(Vec3::ZERO, Vec3::ONE);
    }

    let d = 1.0 - START_COMPRESSION;
    let new_peak = 1.0 - (d * d) / (peak + d - START_COMPRESSION);
    c *= new_peak / peak;
    let g = 1.0 - 1.0 / (DESATURATION * (peak - new_peak) + 1.0);
    c.lerp(Vec3::splat(new_peak), g)
        .clamp(Vec3::ZERO, Vec3::ONE)
}

/// Dispatches to the selected [`TonemapOperator`].
#[inline]
#[must_use]
pub fn apply_tonemap_operator(rgb: Vec3, operator: TonemapOperator, white_point: f32) -> Vec3 {
    match operator {
        TonemapOperator::AcesFilmic => tonemap_aces_filmic(rgb),
        TonemapOperator::AgX => tonemap_agx(rgb),
        TonemapOperator::Reinhard => tonemap_reinhard(rgb, white_point),
        TonemapOperator::Neutral => tonemap_neutral(rgb),
    }
}

/// Computes a multiplicative radial vignette attenuation factor in `[0.0, 1.0]`.
#[must_use]
pub fn compute_vignette_factor(u: f32, v: f32, aspect: f32, settings: &VignetteSettings) -> f32 {
    if !settings.enabled {
        return 1.0;
    }
    let intensity = settings.intensity.clamp(0.0, 1.0);
    if intensity == 0.0 {
        return 1.0;
    }
    let smoothness = settings.smoothness.clamp(0.01, 1.0);
    let roundness = settings.roundness.clamp(0.0, 1.0);
    let safe_aspect = if aspect.is_finite() && aspect > 0.0 {
        aspect
    } else {
        1.0
    };

    let mut dx = (u - 0.5) * 2.0;
    let dy = (v - 0.5) * 2.0;
    let x_scale = safe_aspect * roundness + (1.0 - roundness);
    dx *= x_scale;
    let dist = (dx * dx + dy * dy).sqrt();

    let inner = (1.0 - intensity).clamp(0.0, 1.0);
    let edge = (inner + smoothness).max(inner + 1e-4);
    let t = ((dist - inner) / (edge - inner)).clamp(0.0, 1.0);
    let smooth = t * t * (3.0 - 2.0 * t);
    (1.0 - smooth * intensity).clamp(0.0, 1.0)
}

/// Produces a deterministic pseudo-random grain offset in `[-1.0, 1.0]`.
#[inline]
#[must_use]
pub fn hash_grain(x: u32, y: u32, seed: u32) -> f32 {
    let mut h =
        x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7FEB_352D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846C_A68B);
    h ^= h >> 16;
    let normalized = (h as f32) / (u32::MAX as f32);
    normalized * 2.0 - 1.0
}

/// Processes a single HDR RGBA pixel through exposure, tonemapping, saturation, vignette,
/// film grain, and optional sRGB encoding.
#[must_use]
pub fn tonemap_pixel(
    rgba: [f32; 4],
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    params: &TonemapParams,
) -> [f32; 4] {
    let exp = exposure_multiplier(params.exposure_ev);
    let exposed = Vec3::new(rgba[0], rgba[1], rgba[2]) * exp;
    let mut color = apply_tonemap_operator(exposed, params.operator, params.white_point);

    let sat = if params.saturation.is_finite() {
        params.saturation.max(0.0)
    } else {
        1.0
    };
    if (sat - 1.0).abs() > f32::EPSILON {
        let luma = color.dot(LUMA_REC709);
        color = Vec3::splat(luma)
            .lerp(color, sat)
            .clamp(Vec3::ZERO, Vec3::ONE);
    }

    if params.vignette.enabled && width > 0 && height > 0 {
        let u = (x as f32 + 0.5) / (width as f32);
        let v = (y as f32 + 0.5) / (height as f32);
        let aspect = (width as f32) / (height as f32);
        color *= compute_vignette_factor(u, v, aspect, &params.vignette);
    }

    if params.grain.enabled {
        let amount = params.grain.intensity.clamp(0.0, 1.0);
        if amount > 0.0 {
            let noise = if params.grain.colored {
                Vec3::new(
                    hash_grain(x, y, params.grain.seed),
                    hash_grain(x, y, params.grain.seed.wrapping_add(1)),
                    hash_grain(x, y, params.grain.seed.wrapping_add(2)),
                )
            } else {
                Vec3::splat(hash_grain(x, y, params.grain.seed))
            };
            color = (color + noise * amount).clamp(Vec3::ZERO, Vec3::ONE);
        }
    }

    if params.apply_srgb {
        color = linear_to_srgb_vec3(color);
    }

    let alpha = if rgba[3].is_finite() {
        rgba[3].clamp(0.0, 1.0)
    } else {
        1.0
    };
    [color.x, color.y, color.z, alpha]
}

/// Applies the tonemap pass in place over a slice of `[f32; 4]` RGBA pixels.
///
/// Pixels beyond `width * height` (if any) are left untouched; if `pixels` is shorter than
/// `width * height`, only the available pixels are processed.
pub fn apply_tonemap_rgba_f32(
    pixels: &mut [[f32; 4]],
    width: u32,
    height: u32,
    params: &TonemapParams,
) {
    if width == 0 || height == 0 {
        return;
    }
    let w = width as usize;
    let total = w.saturating_mul(height as usize).min(pixels.len());
    for (idx, px) in pixels.iter_mut().take(total).enumerate() {
        let x = (idx % w) as u32;
        let y = (idx / w) as u32;
        *px = tonemap_pixel(*px, x, y, width, height, params);
    }
}

/// Applies the tonemap pass from an HDR `[f32; 4]` RGBA buffer into an 8-bit UNORM `[u8; 4]` buffer.
pub fn apply_tonemap_rgba_f32_to_u8(
    src: &[[f32; 4]],
    dst: &mut [[u8; 4]],
    width: u32,
    height: u32,
    params: &TonemapParams,
) {
    if width == 0 || height == 0 {
        return;
    }
    let w = width as usize;
    let total = w
        .saturating_mul(height as usize)
        .min(src.len())
        .min(dst.len());
    for idx in 0..total {
        let x = (idx % w) as u32;
        let y = (idx / w) as u32;
        let out = tonemap_pixel(src[idx], x, y, width, height, params);
        dst[idx] = [
            (out[0].clamp(0.0, 1.0) * 255.0).round() as u8,
            (out[1].clamp(0.0, 1.0) * 255.0).round() as u8,
            (out[2].clamp(0.0, 1.0) * 255.0).round() as u8,
            (out[3].clamp(0.0, 1.0) * 255.0).round() as u8,
        ];
    }
}

/// Applies the tonemap pass in place over a tightly packed flat RGBA `f32` buffer.
///
/// # Errors
///
/// Returns [`TonemapError::DimensionOverflow`] if `width * height * 4` overflows `usize`, or
/// [`TonemapError::InvalidBufferLength`] if `buffer.len()` does not match `width * height * 4`.
pub fn apply_tonemap_flat_f32(
    buffer: &mut [f32],
    width: u32,
    height: u32,
    params: &TonemapParams,
) -> Result<(), TonemapError> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or(TonemapError::DimensionOverflow { width, height })?;
    if buffer.len() != expected {
        return Err(TonemapError::InvalidBufferLength {
            expected,
            actual: buffer.len(),
        });
    }
    if expected == 0 {
        return Ok(());
    }

    let w = width as usize;
    for (idx, chunk) in buffer.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x = (idx % w) as u32;
        let y = (idx / w) as u32;
        let out = tonemap_pixel(
            [chunk[0], chunk[1], chunk[2], chunk[3]],
            x,
            y,
            width,
            height,
            params,
        );
        chunk.copy_from_slice(&out);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_operators() -> [TonemapOperator; 4] {
        [
            TonemapOperator::AcesFilmic,
            TonemapOperator::AgX,
            TonemapOperator::Reinhard,
            TonemapOperator::Neutral,
        ]
    }

    #[test]
    fn operators_map_black_to_black_and_stay_bounded() {
        let samples = [
            Vec3::ZERO,
            Vec3::splat(0.18),
            Vec3::splat(1.0),
            Vec3::splat(10.0),
            Vec3::splat(1000.0),
            Vec3::new(-1.0, f32::NAN, f32::INFINITY),
        ];

        for op in all_operators() {
            let black = apply_tonemap_operator(Vec3::ZERO, op, 4.0);
            assert!(black.length() < 1e-4, "{op:?} mapped black to {black:?}");
            for sample in samples {
                let out = apply_tonemap_operator(sample, op, 4.0);
                for c in out.to_array() {
                    assert!(
                        c.is_finite() && (0.0..=1.0).contains(&c),
                        "{op:?} produced out-of-range channel {c} for {sample:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn operators_are_monotonic_for_achromatic_ramps() {
        let ramp = [0.0, 0.05, 0.18, 0.5, 1.0, 2.0, 8.0, 32.0];
        for op in all_operators() {
            let mut prev = -1.0_f32;
            for v in ramp {
                let out = apply_tonemap_operator(Vec3::splat(v), op, 4.0);
                assert!(
                    out.x + 1e-4 >= prev,
                    "{op:?} was not monotonic at {v}: {prev} -> {}",
                    out.x
                );
                prev = out.x;
            }
        }
    }

    #[test]
    fn exposure_doubles_linear_input_per_stop() {
        assert!((exposure_multiplier(0.0) - 1.0).abs() < 1e-6);
        assert!((exposure_multiplier(1.0) - 2.0).abs() < 1e-6);
        assert!((exposure_multiplier(-2.0) - 0.25).abs() < 1e-6);
        assert!((exposure_multiplier(f32::NAN) - 1.0).abs() < 1e-6);

        let dark = tonemap_pixel(
            [0.2, 0.2, 0.2, 1.0],
            0,
            0,
            1,
            1,
            &TonemapParams {
                exposure_ev: -1.0,
                apply_srgb: false,
                ..TonemapParams::default()
            },
        );
        let bright = tonemap_pixel(
            [0.2, 0.2, 0.2, 1.0],
            0,
            0,
            1,
            1,
            &TonemapParams {
                exposure_ev: 1.0,
                apply_srgb: false,
                ..TonemapParams::default()
            },
        );
        assert!(bright[0] > dark[0]);
    }

    #[test]
    fn reinhard_classic_and_extended_behave_correctly() {
        let mid = tonemap_reinhard(Vec3::splat(1.0), 0.0);
        assert!((mid.x - 0.5).abs() < 1e-6);

        let white = tonemap_reinhard(Vec3::splat(4.0), 4.0);
        assert!((white.x - 1.0).abs() < 1e-6);
    }

    #[test]
    fn neutral_preserves_midtones_and_compresses_highlights() {
        let mid = tonemap_neutral(Vec3::splat(0.5));
        assert!((mid.x - 0.46).abs() < 1e-5);

        let bright = tonemap_neutral(Vec3::new(100.0, 20.0, 5.0));
        assert!(bright.x > 0.98);
        assert!(
            bright.z > 0.5,
            "bright highlights should desaturate toward white"
        );
    }

    #[test]
    fn vignette_darkens_corners_relative_to_center() {
        let settings = VignetteSettings {
            enabled: true,
            intensity: 0.7,
            smoothness: 0.5,
            roundness: 1.0,
        };
        let center = compute_vignette_factor(0.5, 0.5, 16.0 / 9.0, &settings);
        let corner = compute_vignette_factor(0.0, 0.0, 16.0 / 9.0, &settings);
        assert!((center - 1.0).abs() < 1e-6);
        assert!(corner < center);
        assert!(corner >= 0.0);

        let disabled = VignetteSettings {
            enabled: false,
            ..settings
        };
        assert!((compute_vignette_factor(0.0, 0.0, 1.0, &disabled) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn film_grain_is_deterministic_and_respects_mode() {
        let a = hash_grain(12, 34, 7);
        let b = hash_grain(12, 34, 7);
        let c = hash_grain(12, 34, 8);
        assert!((a - b).abs() < f32::EPSILON);
        assert!((a - c).abs() > 1e-6);
        assert!((-1.0..=1.0).contains(&a));

        let mono = tonemap_pixel(
            [0.5, 0.5, 0.5, 1.0],
            10,
            20,
            64,
            64,
            &TonemapParams {
                operator: TonemapOperator::Reinhard,
                white_point: 0.0,
                apply_srgb: false,
                grain: FilmGrainSettings {
                    enabled: true,
                    intensity: 0.1,
                    seed: 42,
                    colored: false,
                },
                ..TonemapParams::default()
            },
        );
        assert!((mono[0] - mono[1]).abs() < 1e-6);
        assert!((mono[1] - mono[2]).abs() < 1e-6);

        let colored = tonemap_pixel(
            [0.5, 0.5, 0.5, 1.0],
            10,
            20,
            64,
            64,
            &TonemapParams {
                operator: TonemapOperator::Reinhard,
                white_point: 0.0,
                apply_srgb: false,
                grain: FilmGrainSettings {
                    enabled: true,
                    intensity: 0.1,
                    seed: 42,
                    colored: true,
                },
                ..TonemapParams::default()
            },
        );
        assert!((colored[0] - colored[1]).abs() > 1e-5 || (colored[1] - colored[2]).abs() > 1e-5);
    }

    #[test]
    fn buffer_passes_and_error_handling() {
        let params = TonemapParams {
            operator: TonemapOperator::Neutral,
            vignette: VignetteSettings {
                enabled: true,
                intensity: 0.6,
                smoothness: 0.5,
                roundness: 1.0,
            },
            ..TonemapParams::default()
        };

        let src = vec![[0.5_f32, 0.5, 0.5, 0.75]; 4 * 4];
        let mut dst = vec![[0_u8; 4]; 4 * 4];
        apply_tonemap_rgba_f32_to_u8(&src, &mut dst, 4, 4, &params);
        assert_eq!(dst[0][3], 191);
        assert!(dst[5][0] >= dst[0][0]);

        let mut flat = vec![0.5_f32; 2 * 2 * 4];
        apply_tonemap_flat_f32(&mut flat, 2, 2, &params).expect("valid flat buffer");
        assert!(
            flat.iter()
                .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
        );

        let mut bad = vec![0.0_f32; 12];
        let err = apply_tonemap_flat_f32(&mut bad, 2, 2, &params).unwrap_err();
        assert_eq!(
            err,
            TonemapError::InvalidBufferLength {
                expected: 16,
                actual: 12,
            }
        );
    }

    #[test]
    fn srgb_encoding_matches_reference_points() {
        assert!((linear_to_srgb(0.0) - 0.0).abs() < 1e-6);
        assert!((linear_to_srgb(1.0) - 1.0).abs() < 1e-6);
        assert!((linear_to_srgb(0.5) - 0.735_357).abs() < 1e-4);
    }

    #[test]
    fn params_roundtrip_through_serde_json() {
        let params = TonemapParams {
            operator: TonemapOperator::AgX,
            exposure_ev: 1.25,
            white_point: 6.0,
            saturation: 1.1,
            vignette: VignetteSettings {
                enabled: true,
                intensity: 0.4,
                smoothness: 0.6,
                roundness: 0.8,
            },
            grain: FilmGrainSettings {
                enabled: true,
                intensity: 0.03,
                seed: 99,
                colored: true,
            },
            apply_srgb: true,
        };
        let json = serde_json::to_string(&params).expect("serialize params");
        let back: TonemapParams = serde_json::from_str(&json).expect("deserialize params");
        assert_eq!(params, back);
    }
}
