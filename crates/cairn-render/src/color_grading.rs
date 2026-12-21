//! CPU color grading pipeline and 3D LUT lattice generator.
//!
//! Provides composable linear-space color grading operations:
//! - Exposure (EV stops)
//! - White balance (temperature & tint via CAT02 LMS chromatic adaptation)
//! - Lift / Gamma / Gain (ASC-CDL style shadows, midtones, highlights)
//! - Contrast (pivoted around linear middle gray)
//! - Saturation (Rec. 709 luminance preserving)
//! - ACES filmic tone mapping (Narkowicz approximation and Stephen Hill fitted curve)
//! - sRGB <-> Linear transfer functions
//! - 3D LUT lattice generation, trilinear sampling, GPU RGBA conversion, and `.cube` export.

use std::fmt;

use glam::{Mat3, Vec3};
use serde::{Deserialize, Serialize};

/// Rec. 709 luminance coefficients for linear sRGB.
pub const LUMA_WEIGHTS_REC709: Vec3 = Vec3::new(0.2126, 0.7152, 0.0722);

/// Default linear middle-gray contrast pivot (18% reflectance).
pub const DEFAULT_CONTRAST_PIVOT: f32 = 0.18;

/// Minimum allowed gamma value to prevent division by zero or NaN exponents.
const MIN_GAMMA: f32 = 1e-4;

/// Maximum supported 3D LUT edge dimension (guards against accidental OOM).
pub const MAX_LUT_SIZE: usize = 128;

/// Minimum supported 3D LUT edge dimension.
pub const MIN_LUT_SIZE: usize = 2;

/// CAT02 linear sRGB -> LMS matrix (row-major coefficients stored column-wise).
const LINEAR_SRGB_TO_LMS: Mat3 = Mat3::from_cols(
    Vec3::new(0.390_405, 0.070_84, 0.023_108),
    Vec3::new(0.549_941, 0.963_172, 0.128_021),
    Vec3::new(0.008_926, 0.001_358, 0.936_245),
);

/// Inverse CAT02 LMS -> linear sRGB matrix.
const LMS_TO_LINEAR_SRGB: Mat3 = Mat3::from_cols(
    Vec3::new(2.858_47, -0.210_182, -0.041_812),
    Vec3::new(-1.628_79, 1.158_2, -0.118_169),
    Vec3::new(-0.024_891, 0.000_324, 1.068_67),
);

/// Tone mapping operator applied at the end of the grading pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ToneMapper {
    /// No tone mapping (linear output preserved).
    None,
    /// Krzysztof Narkowicz (2015) ACES filmic approximation.
    #[default]
    AcesFilmic,
    /// Stephen Hill's ACES fitted RRT/ODT curve with gamut matrices.
    AcesFitted,
}

/// Complete set of color grading parameters.
///
/// The default values produce an identity grade except for `tone_mapper`,
/// which defaults to [`ToneMapper::AcesFilmic`]. Use
/// [`ColorGradingParams::identity`] for a strict pass-through configuration.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ColorGradingParams {
    /// Exposure adjustment in EV stops (`0.0` = neutral, `+1.0` = 2x brighter).
    pub exposure: f32,
    /// White balance warm/cool shift in `[-1.0, 1.0]` (`0.0` = D65 neutral, positive = warmer).
    pub temperature: f32,
    /// White balance green/magenta shift in `[-1.0, 1.0]` (`0.0` = neutral, positive = magenta).
    pub tint: f32,
    /// Additive shadow offset (neutral = `Vec3::ZERO`).
    pub lift: Vec3,
    /// Midtone gamma exponent divisor (neutral = `Vec3::ONE`).
    pub gamma: Vec3,
    /// Highlight gain multiplier (neutral = `Vec3::ONE`).
    pub gain: Vec3,
    /// Saturation multiplier (`0.0` = grayscale, `1.0` = neutral).
    pub saturation: f32,
    /// Contrast multiplier around `contrast_pivot` (`1.0` = neutral).
    pub contrast: f32,
    /// Linear pivot value for contrast adjustment (default = `0.18`).
    pub contrast_pivot: f32,
    /// Tone mapping operator applied after grading.
    pub tone_mapper: ToneMapper,
}

impl Default for ColorGradingParams {
    fn default() -> Self {
        Self {
            exposure: 0.0,
            temperature: 0.0,
            tint: 0.0,
            lift: Vec3::ZERO,
            gamma: Vec3::ONE,
            gain: Vec3::ONE,
            saturation: 1.0,
            contrast: 1.0,
            contrast_pivot: DEFAULT_CONTRAST_PIVOT,
            tone_mapper: ToneMapper::AcesFilmic,
        }
    }
}

impl ColorGradingParams {
    /// Returns parameters that perform an exact identity transform on non-negative RGB values.
    pub const fn identity() -> Self {
        Self {
            exposure: 0.0,
            temperature: 0.0,
            tint: 0.0,
            lift: Vec3::ZERO,
            gamma: Vec3::ONE,
            gain: Vec3::ONE,
            saturation: 1.0,
            contrast: 1.0,
            contrast_pivot: DEFAULT_CONTRAST_PIVOT,
            tone_mapper: ToneMapper::None,
        }
    }

    /// Returns `true` when all grading adjustments and tone mapping are neutral.
    pub fn is_identity(&self) -> bool {
        self.exposure == 0.0
            && self.temperature == 0.0
            && self.tint == 0.0
            && self.lift == Vec3::ZERO
            && self.gamma == Vec3::ONE
            && self.gain == Vec3::ONE
            && self.saturation == 1.0
            && self.contrast == 1.0
            && self.tone_mapper == ToneMapper::None
    }

    /// Evaluates the full grading pipeline for a single linear RGB color.
    pub fn evaluate(&self, color: Vec3) -> Vec3 {
        evaluate(color, self)
    }
}

/// Errors produced by 3D LUT construction or validation.
#[derive(Debug, Clone, PartialEq)]
pub enum ColorGradingError {
    /// Requested LUT edge dimension is outside `[MIN_LUT_SIZE, MAX_LUT_SIZE]`.
    InvalidLutSize { size: usize },
    /// Input domain minimum is not strictly less than domain maximum on every axis.
    InvalidDomain { min: Vec3, max: Vec3 },
}

impl fmt::Display for ColorGradingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLutSize { size } => write!(
                f,
                "invalid 3D LUT size {size}: must be in [{MIN_LUT_SIZE}, {MAX_LUT_SIZE}]"
            ),
            Self::InvalidDomain { min, max } => write!(
                f,
                "invalid LUT domain: min ({min:?}) must be strictly less than max ({max:?}) on all axes"
            ),
        }
    }
}

impl std::error::Error for ColorGradingError {}

/// Computes Rec. 709 luminance of a linear RGB color.
#[inline]
pub fn luminance_rec709(color: Vec3) -> f32 {
    color.dot(LUMA_WEIGHTS_REC709)
}

/// Applies exposure compensation in EV stops to a linear RGB color.
#[inline]
pub fn apply_exposure(color: Vec3, exposure_ev: f32) -> Vec3 {
    color * exposure_ev.exp2()
}

/// Computes CIE D-illuminant-inspired LMS balance factors from normalized
/// `temperature` and `tint` offsets in `[-1.0, 1.0]`.
///
/// Returns `Vec3::ONE` when both inputs are `0.0`.
pub fn white_balance_lms_gains(temperature: f32, tint: f32) -> Vec3 {
    if temperature == 0.0 && tint == 0.0 {
        return Vec3::ONE;
    }

    let t1 = temperature.clamp(-1.0, 1.0) * 10.0 / 6.0;
    let t2 = tint.clamp(-1.0, 1.0) * 10.0 / 6.0;

    // Approximate CIE xy chromaticity shift relative to D65 (0.31271, 0.32902).
    let x = 0.312_71 - t1 * if t1 < 0.0 { 0.1 } else { 0.05 };
    let y = standard_illuminant_y(x) + t2 * 0.05;

    let white_lms = cie_xy_to_lms(x, y);
    // D65 reference LMS derived from exact chromaticity (0.31271, 0.32902).
    let d65_lms = cie_xy_to_lms(0.312_71, standard_illuminant_y(0.312_71));

    // Guard against degenerate chromaticity producing zero LMS components.
    Vec3::new(
        d65_lms.x / white_lms.x.max(1e-5),
        d65_lms.y / white_lms.y.max(1e-5),
        d65_lms.z / white_lms.z.max(1e-5),
    )
}

#[inline]
fn standard_illuminant_y(x: f32) -> f32 {
    2.87 * x - 3.0 * x * x - 0.275_095_07
}

#[inline]
fn cie_xy_to_lms(x: f32, y: f32) -> Vec3 {
    let y_safe = y.max(1e-5);
    let capital_y = 1.0;
    let capital_x = capital_y * x / y_safe;
    let capital_z = capital_y * (1.0 - x - y_safe) / y_safe;

    Vec3::new(
        0.7328 * capital_x + 0.4296 * capital_y - 0.1624 * capital_z,
        -0.7036 * capital_x + 1.6975 * capital_y + 0.0061 * capital_z,
        0.0030 * capital_x + 0.0136 * capital_y + 0.9834 * capital_z,
    )
}

/// Applies white balance adjustment using CAT02 LMS chromatic adaptation.
pub fn apply_white_balance(color: Vec3, temperature: f32, tint: f32) -> Vec3 {
    if temperature == 0.0 && tint == 0.0 {
        return color;
    }

    let balance = white_balance_lms_gains(temperature, tint);
    let lms = LINEAR_SRGB_TO_LMS * color;
    let adapted = lms * balance;
    (LMS_TO_LINEAR_SRGB * adapted).max(Vec3::ZERO)
}

/// Applies Lift / Gamma / Gain (shadows / midtones / highlights).
///
/// Formula per channel:
/// `pow(max(color * gain + lift, 0.0), 1.0 / max(gamma, MIN_GAMMA))`.
///
/// Neutral values are `lift = Vec3::ZERO`, `gamma = Vec3::ONE`, `gain = Vec3::ONE`.
#[inline]
pub fn apply_lift_gamma_gain(color: Vec3, lift: Vec3, gamma: Vec3, gain: Vec3) -> Vec3 {
    let lifted = (color * gain + lift).max(Vec3::ZERO);
    let inv_gamma = Vec3::ONE / gamma.max(Vec3::splat(MIN_GAMMA));
    Vec3::new(
        lifted.x.powf(inv_gamma.x),
        lifted.y.powf(inv_gamma.y),
        lifted.z.powf(inv_gamma.z),
    )
}

/// Applies linear contrast around `pivot`, clamping negative results to zero.
///
/// Values exactly equal to `pivot` remain unchanged for any `contrast`.
#[inline]
pub fn apply_contrast(color: Vec3, contrast: f32, pivot: f32) -> Vec3 {
    let p = Vec3::splat(pivot);
    ((color - p) * contrast + p).max(Vec3::ZERO)
}

/// Applies Rec. 709 saturation adjustment (`0.0` = grayscale, `1.0` = unchanged).
#[inline]
pub fn apply_saturation(color: Vec3, saturation: f32) -> Vec3 {
    let luma = Vec3::splat(luminance_rec709(color));
    luma.lerp(color, saturation).max(Vec3::ZERO)
}

/// Narkowicz (2015) ACES filmic tone mapping curve for a single channel.
///
/// Maps `[0, +inf)` smoothly into `[0, 1]`. Negative and NaN inputs map to `0.0`,
/// and positive infinity maps to `1.0`.
#[inline]
pub fn aces_filmic_scalar(x: f32) -> f32 {
    if x.is_nan() || x <= 0.0 {
        return 0.0;
    }
    if x.is_infinite() {
        return 1.0;
    }
    const A: f32 = 2.51;
    const B: f32 = 0.03;
    const C: f32 = 2.43;
    const D: f32 = 0.59;
    const E: f32 = 0.14;
    ((x * (A * x + B)) / (x * (C * x + D) + E)).clamp(0.0, 1.0)
}

/// Applies Narkowicz (2015) ACES filmic tone mapping per RGB channel.
#[inline]
pub fn aces_filmic(color: Vec3) -> Vec3 {
    Vec3::new(
        aces_filmic_scalar(color.x),
        aces_filmic_scalar(color.y),
        aces_filmic_scalar(color.z),
    )
}

/// Stephen Hill's ACES fitted RRT + ODT curve applied to a linear sRGB color.
pub fn aces_fitted(color: Vec3) -> Vec3 {
    // sRGB -> ACEScg/RRT input transform (column-major).
    const ACES_INPUT: Mat3 = Mat3::from_cols(
        Vec3::new(0.59719, 0.07600, 0.02840),
        Vec3::new(0.35458, 0.90834, 0.13383),
        Vec3::new(0.04823, 0.01566, 0.83777),
    );
    // ODT -> sRGB output transform (column-major).
    const ACES_OUTPUT: Mat3 = Mat3::from_cols(
        Vec3::new(1.60475, -0.10208, -0.00327),
        Vec3::new(-0.53108, 1.10813, -0.07276),
        Vec3::new(-0.07367, -0.00605, 1.07602),
    );

    let sanitized = Vec3::new(
        sanitize_non_negative_finite(color.x),
        sanitize_non_negative_finite(color.y),
        sanitize_non_negative_finite(color.z),
    );
    if sanitized.x.is_infinite() || sanitized.y.is_infinite() || sanitized.z.is_infinite() {
        return Vec3::new(
            if color.x.is_infinite() && color.x.is_sign_positive() {
                1.0
            } else {
                0.0
            },
            if color.y.is_infinite() && color.y.is_sign_positive() {
                1.0
            } else {
                0.0
            },
            if color.z.is_infinite() && color.z.is_sign_positive() {
                1.0
            } else {
                0.0
            },
        );
    }

    let c = ACES_INPUT * sanitized;
    let fitted = Vec3::new(rrt_odt_fit(c.x), rrt_odt_fit(c.y), rrt_odt_fit(c.z));
    (ACES_OUTPUT * fitted).clamp(Vec3::ZERO, Vec3::ONE)
}

#[inline]
fn sanitize_non_negative_finite(v: f32) -> f32 {
    if v.is_nan() || v <= 0.0 { 0.0 } else { v }
}

#[inline]
fn rrt_odt_fit(v: f32) -> f32 {
    let a = v * (v + 0.024_578_6) - 0.000_090_537;
    let b = v * (0.983_729 * v + 0.432_951) + 0.238_081;
    a / b
}

/// Converts a single linear channel in `[0, 1]` to sRGB.
#[inline]
pub fn linear_to_srgb_scalar(x: f32) -> f32 {
    let c = x.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Converts a linear RGB color to sRGB (clamped to `[0, 1]`).
#[inline]
pub fn linear_to_srgb(color: Vec3) -> Vec3 {
    Vec3::new(
        linear_to_srgb_scalar(color.x),
        linear_to_srgb_scalar(color.y),
        linear_to_srgb_scalar(color.z),
    )
}

/// Converts a single sRGB channel in `[0, 1]` to linear.
#[inline]
pub fn srgb_to_linear_scalar(x: f32) -> f32 {
    let c = x.clamp(0.0, 1.0);
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Converts an sRGB color to linear RGB (clamped to `[0, 1]`).
#[inline]
pub fn srgb_to_linear(color: Vec3) -> Vec3 {
    Vec3::new(
        srgb_to_linear_scalar(color.x),
        srgb_to_linear_scalar(color.y),
        srgb_to_linear_scalar(color.z),
    )
}

/// Evaluates the full color grading pipeline for a linear RGB input color.
///
/// Stage order:
/// 1. Exposure
/// 2. White balance
/// 3. Lift / Gamma / Gain
/// 4. Contrast around `contrast_pivot`
/// 5. Saturation
/// 6. Tone mapping (`params.tone_mapper`)
pub fn evaluate(color: Vec3, params: &ColorGradingParams) -> Vec3 {
    let mut c = color.max(Vec3::ZERO);

    if params.exposure != 0.0 {
        c = apply_exposure(c, params.exposure);
    }

    if params.temperature != 0.0 || params.tint != 0.0 {
        c = apply_white_balance(c, params.temperature, params.tint);
    }

    if params.lift != Vec3::ZERO || params.gamma != Vec3::ONE || params.gain != Vec3::ONE {
        c = apply_lift_gamma_gain(c, params.lift, params.gamma, params.gain);
    }

    if params.contrast != 1.0 {
        c = apply_contrast(c, params.contrast, params.contrast_pivot);
    }

    if params.saturation != 1.0 {
        c = apply_saturation(c, params.saturation);
    }

    match params.tone_mapper {
        ToneMapper::None => c,
        ToneMapper::AcesFilmic => aces_filmic(c),
        ToneMapper::AcesFitted => aces_fitted(c),
    }
}

/// A dense cubic 3D lookup table (`size x size x size`) in standard `.cube` order
/// where the red index varies fastest, followed by green, then blue:
/// `index = (b * size + g) * size + r`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lut3D {
    /// Edge dimension of the cubic lattice (`size >= 2`).
    pub size: usize,
    /// Minimum input RGB coordinate mapped to lattice index `0`.
    pub domain_min: [f32; 3],
    /// Maximum input RGB coordinate mapped to lattice index `size - 1`.
    pub domain_max: [f32; 3],
    /// Flattened RGB texels in `(b, g, r)` loop order (`size^3` elements).
    pub data: Vec<[f32; 3]>,
}

impl Lut3D {
    /// Generates an identity 3D LUT over the unit cube `[0, 1]^3`.
    pub fn identity(size: usize) -> Result<Self, ColorGradingError> {
        Self::generate(size, &ColorGradingParams::identity())
    }

    /// Generates a 3D LUT over `[0, 1]^3` by baking `params` at every lattice node.
    pub fn generate(size: usize, params: &ColorGradingParams) -> Result<Self, ColorGradingError> {
        Self::generate_with_domain(size, Vec3::ZERO, Vec3::ONE, params)
    }

    /// Generates a 3D LUT over a custom linear input domain `[domain_min, domain_max]`.
    pub fn generate_with_domain(
        size: usize,
        domain_min: Vec3,
        domain_max: Vec3,
        params: &ColorGradingParams,
    ) -> Result<Self, ColorGradingError> {
        if !(MIN_LUT_SIZE..=MAX_LUT_SIZE).contains(&size) {
            return Err(ColorGradingError::InvalidLutSize { size });
        }
        if domain_min.x >= domain_max.x
            || domain_min.y >= domain_max.y
            || domain_min.z >= domain_max.z
            || !domain_min.is_finite()
            || !domain_max.is_finite()
        {
            return Err(ColorGradingError::InvalidDomain {
                min: domain_min,
                max: domain_max,
            });
        }

        let inv_max_index = 1.0 / (size - 1) as f32;
        let range = domain_max - domain_min;
        let mut data = Vec::with_capacity(size * size * size);

        for b in 0..size {
            let fb = b as f32 * inv_max_index;
            for g in 0..size {
                let fg = g as f32 * inv_max_index;
                for r in 0..size {
                    let fr = r as f32 * inv_max_index;
                    let input = domain_min + Vec3::new(fr, fg, fb) * range;
                    let graded = evaluate(input, params);
                    data.push(graded.to_array());
                }
            }
        }

        Ok(Self {
            size,
            domain_min: domain_min.to_array(),
            domain_max: domain_max.to_array(),
            data,
        })
    }

    /// Returns the flat array index for integer lattice coordinates `(r, g, b)`.
    #[inline]
    pub const fn index(&self, r: usize, g: usize, b: usize) -> usize {
        (b * self.size + g) * self.size + r
    }

    /// Returns the RGB value stored at integer lattice coordinates `(r, g, b)`.
    #[inline]
    pub fn get(&self, r: usize, g: usize, b: usize) -> Vec3 {
        Vec3::from_array(self.data[self.index(r, g, b)])
    }

    /// Samples the LUT at `color` using trilinear interpolation.
    ///
    /// Inputs outside `[domain_min, domain_max]` are clamped to the boundary.
    pub fn sample_trilinear(&self, color: Vec3) -> Vec3 {
        let d_min = Vec3::from_array(self.domain_min);
        let d_max = Vec3::from_array(self.domain_max);
        let uvw = ((color - d_min) / (d_max - d_min)).clamp(Vec3::ZERO, Vec3::ONE);
        let max_idx = (self.size - 1) as f32;
        let scaled = uvw * max_idx;

        let max_i = self.size - 1;
        let r0 = (scaled.x.floor() as usize).min(max_i);
        let g0 = (scaled.y.floor() as usize).min(max_i);
        let b0 = (scaled.z.floor() as usize).min(max_i);
        let r1 = (r0 + 1).min(max_i);
        let g1 = (g0 + 1).min(max_i);
        let b1 = (b0 + 1).min(max_i);

        let tr = scaled.x - r0 as f32;
        let tg = scaled.y - g0 as f32;
        let tb = scaled.z - b0 as f32;

        let c000 = self.get(r0, g0, b0);
        let c100 = self.get(r1, g0, b0);
        let c010 = self.get(r0, g1, b0);
        let c110 = self.get(r1, g1, b0);
        let c001 = self.get(r0, g0, b1);
        let c101 = self.get(r1, g0, b1);
        let c011 = self.get(r0, g1, b1);
        let c111 = self.get(r1, g1, b1);

        let c00 = c000.lerp(c100, tr);
        let c10 = c010.lerp(c110, tr);
        let c01 = c001.lerp(c101, tr);
        let c11 = c011.lerp(c111, tr);

        let c0 = c00.lerp(c10, tg);
        let c1 = c01.lerp(c11, tg);

        c0.lerp(c1, tb)
    }

    /// Converts the lattice to `RGBA32F`-compatible texels with alpha `1.0`.
    pub fn to_rgba_f32(&self) -> Vec<[f32; 4]> {
        self.data.iter().map(|&[r, g, b]| [r, g, b, 1.0]).collect()
    }

    /// Converts the lattice to clamped `RGBA8` texels with alpha `255`.
    pub fn to_rgba_u8(&self) -> Vec<[u8; 4]> {
        self.data
            .iter()
            .map(|&[r, g, b]| [float_to_u8(r), float_to_u8(g), float_to_u8(b), 255])
            .collect()
    }

    /// Serializes the LUT as an Adobe `.cube` 3D LUT file string.
    pub fn to_cube_string(&self, title: &str) -> String {
        let mut out = String::with_capacity(self.data.len() * 32 + 128);
        if !title.is_empty() {
            out.push_str(&format!("TITLE \"{title}\"\n"));
        }
        out.push_str(&format!("LUT_3D_SIZE {}\n", self.size));
        out.push_str(&format!(
            "DOMAIN_MIN {:.6} {:.6} {:.6}\n",
            self.domain_min[0], self.domain_min[1], self.domain_min[2]
        ));
        out.push_str(&format!(
            "DOMAIN_MAX {:.6} {:.6} {:.6}\n",
            self.domain_max[0], self.domain_max[1], self.domain_max[2]
        ));
        for &[r, g, b] in &self.data {
            out.push_str(&format!("{r:.6} {g:.6} {b:.6}\n"));
        }
        out
    }

    /// Serializes the LUT to JSON.
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }

    /// Deserializes a LUT from JSON.
    pub fn from_json(json: &str) -> serde_json::Result<Self> {
        serde_json::from_str(json)
    }
}

#[inline]
fn float_to_u8(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_vec3_approx(actual: Vec3, expected: Vec3, eps: f32) {
        assert!(
            (actual - expected).abs().max_element() <= eps,
            "expected {expected:?}, got {actual:?} (eps={eps})"
        );
    }

    #[test]
    fn identity_params_preserve_color() {
        let params = ColorGradingParams::identity();
        assert!(params.is_identity());

        let samples = [
            Vec3::ZERO,
            Vec3::splat(0.18),
            Vec3::new(0.25, 0.5, 0.9),
            Vec3::ONE,
            Vec3::new(2.5, 0.01, 4.0),
        ];
        for c in samples {
            assert_vec3_approx(params.evaluate(c), c, 1e-6);
        }
    }

    #[test]
    fn exposure_scales_by_power_of_two() {
        let c = Vec3::new(0.1, 0.2, 0.4);
        assert_vec3_approx(apply_exposure(c, 0.0), c, 1e-6);
        assert_vec3_approx(apply_exposure(c, 1.0), c * 2.0, 1e-6);
        assert_vec3_approx(apply_exposure(c, -2.0), c * 0.25, 1e-6);
    }

    #[test]
    fn white_balance_neutral_and_directional() {
        let gray = Vec3::splat(0.5);
        assert_eq!(white_balance_lms_gains(0.0, 0.0), Vec3::ONE);
        assert_vec3_approx(apply_white_balance(gray, 0.0, 0.0), gray, 1e-6);

        let warmer = apply_white_balance(gray, 0.6, 0.0);
        assert!(
            warmer.x > warmer.z,
            "positive temperature should warm (R > B), got {warmer:?}"
        );

        let cooler = apply_white_balance(gray, -0.6, 0.0);
        assert!(
            cooler.z > cooler.x,
            "negative temperature should cool (B > R), got {cooler:?}"
        );

        let magenta = apply_white_balance(gray, 0.0, 0.6);
        let green = apply_white_balance(gray, 0.0, -0.6);
        assert!(
            magenta.y < green.y,
            "positive tint should reduce G relative to negative tint"
        );
    }

    #[test]
    fn white_balance_clamps_extreme_inputs() {
        let c = Vec3::splat(0.5);
        let a = apply_white_balance(c, 1.0, 1.0);
        let b = apply_white_balance(c, 5.0, 5.0);
        assert_vec3_approx(a, b, 1e-6);
        assert!(a.is_finite());
    }

    #[test]
    fn lift_gamma_gain_neutral_and_behavior() {
        let c = Vec3::new(0.2, 0.5, 0.8);
        assert_vec3_approx(
            apply_lift_gamma_gain(c, Vec3::ZERO, Vec3::ONE, Vec3::ONE),
            c,
            1e-6,
        );

        let lifted = apply_lift_gamma_gain(Vec3::ZERO, Vec3::splat(0.1), Vec3::ONE, Vec3::ONE);
        assert_vec3_approx(lifted, Vec3::splat(0.1), 1e-6);

        let brighter_mids =
            apply_lift_gamma_gain(Vec3::splat(0.25), Vec3::ZERO, Vec3::splat(2.0), Vec3::ONE);
        assert_vec3_approx(brighter_mids, Vec3::splat(0.5), 1e-5);

        let gained = apply_lift_gamma_gain(c, Vec3::ZERO, Vec3::ONE, Vec3::new(2.0, 1.0, 0.5));
        assert_vec3_approx(gained, Vec3::new(0.4, 0.5, 0.4), 1e-6);

        // Zero/negative gamma should never produce NaN or infinity.
        let safe = apply_lift_gamma_gain(c, Vec3::ZERO, Vec3::ZERO, Vec3::ONE);
        assert!(safe.is_finite());
    }

    #[test]
    fn contrast_preserves_pivot_and_clamps_negative() {
        let pivot = DEFAULT_CONTRAST_PIVOT;
        let gray = Vec3::splat(pivot);
        assert_vec3_approx(apply_contrast(gray, 2.5, pivot), gray, 1e-6);
        assert_vec3_approx(apply_contrast(gray, 0.25, pivot), gray, 1e-6);

        let dark = Vec3::splat(0.01);
        assert_eq!(apply_contrast(dark, 4.0, pivot), Vec3::ZERO);

        let bright = Vec3::splat(0.5);
        assert!(apply_contrast(bright, 1.5, pivot).x > bright.x);
    }

    #[test]
    fn saturation_grayscale_and_identity() {
        let c = Vec3::new(0.9, 0.2, 0.1);
        assert_vec3_approx(apply_saturation(c, 1.0), c, 1e-6);

        let gray = apply_saturation(c, 0.0);
        let luma = luminance_rec709(c);
        assert_vec3_approx(gray, Vec3::splat(luma), 1e-6);

        let boosted = apply_saturation(c, 1.5);
        assert!(
            boosted.x > c.x,
            "dominant channel should increase with saturation boost"
        );
    }

    #[test]
    fn aces_filmic_edge_cases_and_monotonicity() {
        assert_eq!(aces_filmic_scalar(-1.0), 0.0);
        assert_eq!(aces_filmic_scalar(0.0), 0.0);
        assert_eq!(aces_filmic_scalar(f32::NAN), 0.0);
        assert_eq!(aces_filmic_scalar(f32::NEG_INFINITY), 0.0);
        assert_eq!(aces_filmic_scalar(f32::INFINITY), 1.0);

        let mut prev = -1.0_f32;
        for i in 0..=100 {
            let x = (i as f32) * 0.25;
            let y = aces_filmic_scalar(x);
            assert!(
                y >= prev,
                "aces_filmic must be monotonic at x={x}: {y} < {prev}"
            );
            assert!((0.0..=1.0).contains(&y));
            prev = y;
        }
        assert!(aces_filmic_scalar(100.0) > 0.99);
    }

    #[test]
    fn aces_fitted_handles_hdr_and_invalid_inputs() {
        assert_eq!(aces_fitted(Vec3::ZERO), Vec3::ZERO);
        let hdr = aces_fitted(Vec3::new(10.0, 2.0, 0.5));
        assert!(hdr.is_finite());
        assert!(hdr.min_element() >= 0.0 && hdr.max_element() <= 1.0);
        assert!(hdr.x > hdr.y && hdr.y > hdr.z);

        let weird = aces_fitted(Vec3::new(f32::NAN, f32::NEG_INFINITY, f32::INFINITY));
        assert_eq!(weird, Vec3::new(0.0, 0.0, 1.0));
    }

    #[test]
    fn srgb_roundtrip() {
        for i in 0..=100 {
            let v = i as f32 / 100.0;
            let roundtrip = srgb_to_linear_scalar(linear_to_srgb_scalar(v));
            assert!((roundtrip - v).abs() < 1e-5, "v={v}, roundtrip={roundtrip}");
        }
        let c = Vec3::new(0.001, 0.18, 0.95);
        assert_vec3_approx(srgb_to_linear(linear_to_srgb(c)), c, 1e-5);
    }

    #[test]
    fn lut_validation_rejects_bad_size_and_domain() {
        assert!(matches!(
            Lut3D::identity(0),
            Err(ColorGradingError::InvalidLutSize { size: 0 })
        ));
        assert!(matches!(
            Lut3D::identity(1),
            Err(ColorGradingError::InvalidLutSize { size: 1 })
        ));
        assert!(matches!(
            Lut3D::identity(MAX_LUT_SIZE + 1),
            Err(ColorGradingError::InvalidLutSize { .. })
        ));
        assert!(matches!(
            Lut3D::generate_with_domain(4, Vec3::ONE, Vec3::ZERO, &ColorGradingParams::identity()),
            Err(ColorGradingError::InvalidDomain { .. })
        ));
    }

    #[test]
    fn lut_identity_trilinear_exact() {
        let lut = Lut3D::identity(17).expect("valid LUT size");
        assert_eq!(lut.data.len(), 17 * 17 * 17);
        assert_vec3_approx(lut.get(0, 0, 0), Vec3::ZERO, 1e-6);
        assert_vec3_approx(lut.get(16, 16, 16), Vec3::ONE, 1e-6);
        assert_vec3_approx(lut.get(16, 0, 0), Vec3::X, 1e-6);
        assert_vec3_approx(lut.get(0, 16, 0), Vec3::Y, 1e-6);
        assert_vec3_approx(lut.get(0, 0, 16), Vec3::Z, 1e-6);

        let probes = [
            Vec3::new(0.123, 0.456, 0.789),
            Vec3::new(0.0, 0.5, 1.0),
            Vec3::splat(0.3333),
        ];
        for p in probes {
            assert_vec3_approx(lut.sample_trilinear(p), p, 1e-5);
        }

        // Out-of-domain inputs clamp cleanly to the boundary.
        assert_vec3_approx(lut.sample_trilinear(Vec3::splat(-0.5)), Vec3::ZERO, 1e-6);
        assert_vec3_approx(lut.sample_trilinear(Vec3::splat(2.0)), Vec3::ONE, 1e-6);
    }

    #[test]
    fn lut_graded_export_and_json_roundtrip() {
        let params = ColorGradingParams {
            exposure: 0.5,
            temperature: 0.25,
            saturation: 1.15,
            tone_mapper: ToneMapper::AcesFilmic,
            ..Default::default()
        };
        let lut = Lut3D::generate(4, &params).expect("valid LUT");

        let rgba_f32 = lut.to_rgba_f32();
        assert_eq!(rgba_f32.len(), 64);
        assert!(rgba_f32.iter().all(|px| px[3] == 1.0));

        let rgba_u8 = lut.to_rgba_u8();
        assert_eq!(rgba_u8.len(), 64);
        assert!(rgba_u8.iter().all(|px| px[3] == 255));

        let cube = lut.to_cube_string("Test Grade");
        assert!(cube.contains("TITLE \"Test Grade\""));
        assert!(cube.contains("LUT_3D_SIZE 4"));
        assert!(cube.contains("DOMAIN_MIN 0.000000 0.000000 0.000000"));
        assert!(cube.contains("DOMAIN_MAX 1.000000 1.000000 1.000000"));

        let json = lut.to_json().expect("serialize LUT");
        let parsed = Lut3D::from_json(&json).expect("deserialize LUT");
        assert_eq!(parsed, lut);
    }
}
