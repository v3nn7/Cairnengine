//! Heightmap-to-tangent-space normal map generator.
//!
//! Converts 2D scalar heightmaps (`f32` or `u8`) into RGBA8 tangent-space normal
//! maps using normalized 3x3 Sobel or Scharr derivative kernels with configurable
//! strength scaling, edge wrapping, and OpenGL/DirectX Y-channel conventions.

use std::error::Error;
use std::fmt;

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// 3x3 convolution kernel used to estimate heightmap partial derivatives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum FilterKernel {
    /// Standard 3x3 Sobel filter (`[1, 2, 1]` smoothing, divisor `8.0`).
    #[default]
    Sobel,
    /// 3x3 Scharr filter (`[3, 10, 3]` smoothing, divisor `32.0`) with improved
    /// rotational symmetry.
    Scharr,
}

/// Edge sampling policy when the 3x3 kernel extends outside image bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum WrapMode {
    /// Clamp out-of-bounds coordinates to the nearest edge pixel.
    #[default]
    Clamp,
    /// Wrap coordinates toroidally for seamless tiling textures.
    Repeat,
}

/// Tangent-space normal Y-axis (green channel) handedness convention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum NormalConvention {
    /// OpenGL convention (`+Y` points up in UV space).
    #[default]
    OpenGL,
    /// DirectX convention (`+Y` points down in UV space; green channel inverted).
    DirectX,
}

/// Configuration for generating a tangent-space normal map from a heightmap.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormalMapConfig {
    /// Convolution kernel used to compute height gradients.
    pub kernel: FilterKernel,
    /// Non-negative slope scale multiplier. `0.0` yields a flat `(0, 0, 1)` map.
    pub strength: f32,
    /// Boundary sampling mode at image edges.
    pub wrap: WrapMode,
    /// Output green-channel Y orientation.
    pub convention: NormalConvention,
    /// Flip the computed X (red) component before encoding.
    pub invert_x: bool,
    /// Flip the computed Y (green) component after applying `convention`.
    pub invert_y: bool,
}

impl Default for NormalMapConfig {
    fn default() -> Self {
        Self {
            kernel: FilterKernel::Sobel,
            strength: 1.0,
            wrap: WrapMode::Clamp,
            convention: NormalConvention::OpenGL,
            invert_x: false,
            invert_y: false,
        }
    }
}

impl NormalMapConfig {
    /// Creates a configuration with the given kernel and strength and default
    /// clamping/OpenGL settings.
    #[must_use]
    pub fn new(kernel: FilterKernel, strength: f32) -> Self {
        Self {
            kernel,
            strength,
            ..Self::default()
        }
    }
}

/// Errors returned when validating heightmap inputs or generation settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NormalMapError {
    /// Either width or height is zero.
    EmptyDimensions,
    /// The input slice length does not equal `width * height` (or dimensions overflow).
    LengthMismatch {
        /// Expected pixel count (`width * height`), if representable.
        expected: Option<usize>,
        /// Actual length of the provided slice.
        actual: usize,
    },
    /// Strength is negative, `NaN`, or infinite.
    InvalidStrength(f32),
}

impl fmt::Display for NormalMapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyDimensions => write!(f, "heightmap dimensions must be non-zero"),
            Self::LengthMismatch { expected, actual } => match expected {
                Some(exp) => {
                    write!(f, "heightmap length mismatch: expected {exp}, got {actual}")
                }
                None => write!(f, "heightmap dimensions overflow usize (length {actual})"),
            },
            Self::InvalidStrength(s) => {
                write!(f, "strength must be finite and non-negative, got {s}")
            }
        }
    }
}

impl Error for NormalMapError {}

/// Tightly packed RGBA8 tangent-space normal map (`width * height * 4` bytes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalMap {
    /// Map width in pixels.
    pub width: u32,
    /// Map height in pixels.
    pub height: u32,
    /// Row-major RGBA8 pixel buffer with alpha set to `255`.
    pub data: Vec<u8>,
}

impl NormalMap {
    /// Returns the total number of pixels in the map.
    #[must_use]
    pub fn pixel_count(&self) -> usize {
        self.width as usize * self.height as usize
    }

    /// Returns the RGBA8 pixel at `(x, y)`.
    ///
    /// # Panics
    ///
    /// Panics if `x >= self.width` or `y >= self.height`.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        assert!(
            x < self.width && y < self.height,
            "pixel coordinate out of bounds"
        );
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        [
            self.data[idx],
            self.data[idx + 1],
            self.data[idx + 2],
            self.data[idx + 3],
        ]
    }

    /// Decodes the RGBA8 pixel at `(x, y)` back into a tangent-space vector.
    ///
    /// # Panics
    ///
    /// Panics if `x >= self.width` or `y >= self.height`.
    #[must_use]
    pub fn decode_normal(&self, x: u32, y: u32) -> Vec3 {
        decode_normal_rgba8(self.pixel(x, y))
    }

    /// Inverts the green (`Y`) channel in place to convert between OpenGL and
    /// DirectX tangent-space normal conventions.
    pub fn flip_green_channel(&mut self) {
        for px in self.data.as_chunks_mut::<4>().0 {
            px[1] = 255 - px[1];
        }
    }
}

/// Validates dimensions, buffer length, and strength before normal generation.
fn validate_inputs(
    len: usize,
    width: u32,
    height: u32,
    strength: f32,
) -> Result<(), NormalMapError> {
    if width == 0 || height == 0 {
        return Err(NormalMapError::EmptyDimensions);
    }
    if !strength.is_finite() || strength < 0.0 {
        return Err(NormalMapError::InvalidStrength(strength));
    }
    let expected = (width as usize).checked_mul(height as usize);
    if expected != Some(len) {
        return Err(NormalMapError::LengthMismatch {
            expected,
            actual: len,
        });
    }
    Ok(())
}

/// Samples a height value at signed coordinates `(x, y)` according to `wrap`.
///
/// Assumes `width > 0`, `height > 0`, and `heights.len() == width * height`.
#[inline]
#[must_use]
pub fn sample_height(
    heights: &[f32],
    width: usize,
    height: usize,
    x: isize,
    y: isize,
    wrap: WrapMode,
) -> f32 {
    let (sx, sy) = match wrap {
        WrapMode::Clamp => (
            x.clamp(0, width as isize - 1) as usize,
            y.clamp(0, height as isize - 1) as usize,
        ),
        WrapMode::Repeat => (
            x.rem_euclid(width as isize) as usize,
            y.rem_euclid(height as isize) as usize,
        ),
    };
    heights[sy * width + sx]
}

/// Computes the normalized partial derivatives `(dx, dy)` at `(x, y)` using the
/// specified 3x3 filter kernel.
///
/// Both `Sobel` (divisor `8.0`) and `Scharr` (divisor `32.0`) are normalized so
/// a constant unit slope yields the same gradient magnitude regardless of kernel.
#[must_use]
pub fn compute_gradient(
    heights: &[f32],
    width: usize,
    height: usize,
    x: usize,
    y: usize,
    kernel: FilterKernel,
    wrap: WrapMode,
) -> (f32, f32) {
    let ix = x as isize;
    let iy = y as isize;

    let tl = sample_height(heights, width, height, ix - 1, iy - 1, wrap);
    let t = sample_height(heights, width, height, ix, iy - 1, wrap);
    let tr = sample_height(heights, width, height, ix + 1, iy - 1, wrap);
    let l = sample_height(heights, width, height, ix - 1, iy, wrap);
    let r = sample_height(heights, width, height, ix + 1, iy, wrap);
    let bl = sample_height(heights, width, height, ix - 1, iy + 1, wrap);
    let b = sample_height(heights, width, height, ix, iy + 1, wrap);
    let br = sample_height(heights, width, height, ix + 1, iy + 1, wrap);

    match kernel {
        FilterKernel::Sobel => {
            let dx = ((tr + 2.0 * r + br) - (tl + 2.0 * l + bl)) * (1.0 / 8.0);
            let dy = ((bl + 2.0 * b + br) - (tl + 2.0 * t + tr)) * (1.0 / 8.0);
            (dx, dy)
        }
        FilterKernel::Scharr => {
            let dx = ((3.0 * tr + 10.0 * r + 3.0 * br) - (3.0 * tl + 10.0 * l + 3.0 * bl))
                * (1.0 / 32.0);
            let dy = ((3.0 * bl + 10.0 * b + 3.0 * br) - (3.0 * tl + 10.0 * t + 3.0 * tr))
                * (1.0 / 32.0);
            (dx, dy)
        }
    }
}

/// Evaluates the unit tangent-space normal vector at pixel `(x, y)`.
///
/// If the gradient contains non-finite values or cannot be normalized, returns
/// [`Vec3::Z`].
#[must_use]
pub fn evaluate_normal(
    heights: &[f32],
    width: usize,
    height: usize,
    x: usize,
    y: usize,
    config: &NormalMapConfig,
) -> Vec3 {
    let (dx, dy) = compute_gradient(heights, width, height, x, y, config.kernel, config.wrap);

    let x_sign = if config.invert_x { -1.0 } else { 1.0 };
    let base_y_sign = match config.convention {
        NormalConvention::OpenGL => 1.0,
        NormalConvention::DirectX => -1.0,
    };
    let y_sign = if config.invert_y {
        -base_y_sign
    } else {
        base_y_sign
    };

    // Height rising to the right (+x) tilts the normal left (-x).
    // In image space y increases downward, so height rising downward tilts
    // the normal upward (+Y in OpenGL, -Y in DirectX).
    let nx = -dx * config.strength * x_sign;
    let ny = dy * config.strength * y_sign;
    let candidate = Vec3::new(nx, ny, 1.0);

    if candidate.is_finite() {
        candidate.normalize_or(Vec3::Z)
    } else {
        Vec3::Z
    }
}

/// Encodes a tangent-space normal vector into RGBA8 bytes with alpha `255`.
///
/// The vector is normalized first; zero or non-finite vectors fall back to
/// `Vec3::Z` (`[128, 128, 255, 255]`).
#[must_use]
pub fn encode_normal_rgba8(normal: Vec3) -> [u8; 4] {
    let n = if normal.is_finite() {
        normal.normalize_or(Vec3::Z)
    } else {
        Vec3::Z
    };
    let to_u8 = |c: f32| ((c.clamp(-1.0, 1.0) * 0.5 + 0.5) * 255.0).round() as u8;
    [to_u8(n.x), to_u8(n.y), to_u8(n.z), 255]
}

/// Decodes an RGBA8 normal-map texel back into a tangent-space vector in `[-1, 1]`.
#[must_use]
pub fn decode_normal_rgba8(rgba: [u8; 4]) -> Vec3 {
    let to_f32 = |c: u8| (c as f32 / 255.0) * 2.0 - 1.0;
    Vec3::new(to_f32(rgba[0]), to_f32(rgba[1]), to_f32(rgba[2]))
}

/// Generates a tangent-space RGBA8 normal map from a row-major `f32` heightmap.
pub fn generate_normal_map(
    heights: &[f32],
    width: u32,
    height: u32,
    config: &NormalMapConfig,
) -> Result<NormalMap, NormalMapError> {
    validate_inputs(heights.len(), width, height, config.strength)?;

    let data = normal_data_blood(heights, width, config)
        .unwrap_or_else(|| normal_data_rust(heights, width, height, config));
    Ok(NormalMap {
        width,
        height,
        data,
    })
}

/// Same bytes as [`normal_data_rust`], from the optional Blood kernel.
fn normal_data_blood(heights: &[f32], width: u32, config: &NormalMapConfig) -> Option<Vec<u8>> {
    let flip_y = (config.convention == NormalConvention::DirectX) != config.invert_y;
    let signed = |flip: bool| {
        if flip {
            -config.strength
        } else {
            config.strength
        }
    };
    cairn_blood::kernels()?.normal_map(
        heights,
        width,
        config.kernel == FilterKernel::Scharr,
        config.wrap == WrapMode::Repeat,
        [signed(config.invert_x), signed(flip_y)],
    )
}

fn normal_data_rust(heights: &[f32], width: u32, height: u32, config: &NormalMapConfig) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let mut data = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let normal = evaluate_normal(heights, w, h, x, y, config);
            data.extend_from_slice(&encode_normal_rgba8(normal));
        }
    }
    data
}

/// Generates a tangent-space RGBA8 normal map from a row-major `u8` grayscale
/// heightmap (`0..=255` mapped linearly to `0.0..=1.0`).
pub fn generate_normal_map_u8(
    heights: &[u8],
    width: u32,
    height: u32,
    config: &NormalMapConfig,
) -> Result<NormalMap, NormalMapError> {
    validate_inputs(heights.len(), width, height, config.strength)?;

    let normalized: Vec<f32> = heights.iter().map(|&v| v as f32 / 255.0).collect();
    generate_normal_map(&normalized, width, height, config)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_approx(a: f32, b: f32, eps: f32) {
        assert!(
            (a - b).abs() <= eps,
            "expected {a} to be within {eps} of {b} (diff={})",
            (a - b).abs()
        );
    }

    #[test]
    fn flat_heightmap_produces_up_normals() {
        let heights = vec![0.5_f32; 4 * 4];
        for kernel in [FilterKernel::Sobel, FilterKernel::Scharr] {
            let cfg = NormalMapConfig::new(kernel, 4.0);
            let map = generate_normal_map(&heights, 4, 4, &cfg).unwrap();
            assert_eq!(map.pixel_count(), 16);
            assert_eq!(map.data.len(), 64);
            for y in 0..4 {
                for x in 0..4 {
                    assert_eq!(map.pixel(x, y), [128, 128, 255, 255]);
                }
            }
        }
    }

    #[test]
    fn zero_strength_flattens_sloped_heightmap() {
        let heights: Vec<f32> = (0..9).map(|i| i as f32 / 8.0).collect();
        let cfg = NormalMapConfig::new(FilterKernel::Scharr, 0.0);
        let map = generate_normal_map(&heights, 3, 3, &cfg).unwrap();
        for y in 0..3 {
            for x in 0..3 {
                assert_eq!(map.pixel(x, y), [128, 128, 255, 255]);
            }
        }
    }

    #[test]
    fn linear_x_ramp_matches_between_sobel_and_scharr() {
        let w = 5_usize;
        let h = 5_usize;
        let mut heights = vec![0.0_f32; w * h];
        for y in 0..h {
            for x in 0..w {
                heights[y * w + x] = x as f32;
            }
        }

        let (sdx, sdy) =
            compute_gradient(&heights, w, h, 2, 2, FilterKernel::Sobel, WrapMode::Clamp);
        let (cdx, cdy) =
            compute_gradient(&heights, w, h, 2, 2, FilterKernel::Scharr, WrapMode::Clamp);

        assert_approx(sdx, 1.0, 1e-6);
        assert_approx(sdy, 0.0, 1e-6);
        assert_approx(cdx, 1.0, 1e-6);
        assert_approx(cdy, 0.0, 1e-6);

        let cfg = NormalMapConfig::new(FilterKernel::Sobel, 1.0);
        let n = evaluate_normal(&heights, w, h, 2, 2, &cfg);
        assert_approx(n.x, -std::f32::consts::FRAC_1_SQRT_2, 1e-6);
        assert_approx(n.y, 0.0, 1e-6);
        assert_approx(n.z, std::f32::consts::FRAC_1_SQRT_2, 1e-6);
    }

    #[test]
    fn linear_y_ramp_respects_opengl_and_directx_conventions() {
        let w = 5_usize;
        let h = 5_usize;
        let mut heights = vec![0.0_f32; w * h];
        for y in 0..h {
            for x in 0..w {
                heights[y * w + x] = y as f32;
            }
        }

        let gl_cfg = NormalMapConfig {
            convention: NormalConvention::OpenGL,
            ..NormalMapConfig::new(FilterKernel::Scharr, 1.0)
        };
        let dx_cfg = NormalMapConfig {
            convention: NormalConvention::DirectX,
            ..NormalMapConfig::new(FilterKernel::Scharr, 1.0)
        };

        let n_gl = evaluate_normal(&heights, w, h, 2, 2, &gl_cfg);
        let n_dx = evaluate_normal(&heights, w, h, 2, 2, &dx_cfg);

        assert!(n_gl.y > 0.0);
        assert!(n_dx.y < 0.0);
        assert_approx(n_gl.y, -n_dx.y, 1e-6);
        assert_approx(n_gl.z, n_dx.z, 1e-6);

        let mut gl_map = generate_normal_map(&heights, w as u32, h as u32, &gl_cfg).unwrap();
        let dx_map = generate_normal_map(&heights, w as u32, h as u32, &dx_cfg).unwrap();
        gl_map.flip_green_channel();
        for y in 0..h as u32 {
            for x in 0..w as u32 {
                let p1 = gl_map.pixel(x, y);
                let p2 = dx_map.pixel(x, y);
                assert_eq!(p1[0], p2[0]);
                assert!((p1[1] as i16 - p2[1] as i16).abs() <= 1);
                assert_eq!(p1[2], p2[2]);
                assert_eq!(p1[3], 255);
            }
        }
    }

    #[test]
    fn invert_flags_flip_axes() {
        let heights = vec![0.0, 0.5, 1.0, 0.2, 0.7, 0.9, 0.4, 0.8, 1.0];
        let base_cfg = NormalMapConfig::new(FilterKernel::Sobel, 2.0);
        let inv_cfg = NormalMapConfig {
            invert_x: true,
            invert_y: true,
            ..base_cfg
        };
        let a = evaluate_normal(&heights, 3, 3, 1, 1, &base_cfg);
        let b = evaluate_normal(&heights, 3, 3, 1, 1, &inv_cfg);
        assert_approx(a.x, -b.x, 1e-6);
        assert_approx(a.y, -b.y, 1e-6);
        assert_approx(a.z, b.z, 1e-6);
    }

    #[test]
    fn strength_scaling_steepens_normal() {
        let heights = vec![0.0, 1.0, 2.0, 0.0, 1.0, 2.0, 0.0, 1.0, 2.0];
        let weak = evaluate_normal(
            &heights,
            3,
            3,
            1,
            1,
            &NormalMapConfig::new(FilterKernel::Sobel, 0.5),
        );
        let strong = evaluate_normal(
            &heights,
            3,
            3,
            1,
            1,
            &NormalMapConfig::new(FilterKernel::Sobel, 4.0),
        );
        assert!(strong.x.abs() > weak.x.abs());
        assert!(strong.z < weak.z);
        assert_approx(weak.length(), 1.0, 1e-6);
        assert_approx(strong.length(), 1.0, 1e-6);
    }

    #[test]
    fn wrap_mode_repeat_vs_clamp_at_edge() {
        // Horizontal ramp: at x=0, clamp sees [0, 0, 1], repeat sees [2, 0, 1].
        let heights = vec![0.0, 1.0, 2.0, 0.0, 1.0, 2.0, 0.0, 1.0, 2.0];
        let (dx_clamp, _) =
            compute_gradient(&heights, 3, 3, 0, 1, FilterKernel::Sobel, WrapMode::Clamp);
        let (dx_repeat, _) =
            compute_gradient(&heights, 3, 3, 0, 1, FilterKernel::Sobel, WrapMode::Repeat);

        assert!(dx_clamp > 0.0);
        assert!(dx_repeat < 0.0);
    }

    #[test]
    fn single_pixel_heightmap_succeeds_and_is_flat() {
        let cfg = NormalMapConfig::new(FilterKernel::Scharr, 3.0);
        let map = generate_normal_map(&[0.75], 1, 1, &cfg).unwrap();
        assert_eq!(map.pixel(0, 0), [128, 128, 255, 255]);
    }

    #[test]
    fn u8_heightmap_matches_normalized_f32() {
        let raw: Vec<u8> = vec![0, 64, 128, 192, 255, 192, 128, 64, 0];
        let floats: Vec<f32> = raw.iter().map(|&v| v as f32 / 255.0).collect();
        let cfg = NormalMapConfig::new(FilterKernel::Scharr, 5.0);
        let from_u8 = generate_normal_map_u8(&raw, 3, 3, &cfg).unwrap();
        let from_f32 = generate_normal_map(&floats, 3, 3, &cfg).unwrap();
        assert_eq!(from_u8, from_f32);
    }

    #[test]
    fn encode_decode_roundtrip_and_non_finite_fallback() {
        let n = Vec3::new(0.3, -0.4, 0.866_025_4).normalize();
        let encoded = encode_normal_rgba8(n);
        assert_eq!(encoded[3], 255);
        let decoded = decode_normal_rgba8(encoded);
        assert_approx(decoded.x, n.x, 0.01);
        assert_approx(decoded.y, n.y, 0.01);
        assert_approx(decoded.z, n.z, 0.01);

        assert_eq!(encode_normal_rgba8(Vec3::ZERO), [128, 128, 255, 255]);
        assert_eq!(
            encode_normal_rgba8(Vec3::new(f32::NAN, 0.0, 1.0)),
            [128, 128, 255, 255]
        );
    }

    #[test]
    fn non_finite_height_falls_back_to_flat_normal() {
        let heights = vec![0.0, f32::NAN, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.0];
        let map = generate_normal_map(&heights, 3, 3, &NormalMapConfig::default()).unwrap();
        assert_eq!(map.pixel(1, 1), [128, 128, 255, 255]);
    }

    #[test]
    fn validation_rejects_invalid_inputs() {
        let cfg = NormalMapConfig::default();
        assert_eq!(
            generate_normal_map(&[], 0, 4, &cfg),
            Err(NormalMapError::EmptyDimensions)
        );
        assert_eq!(
            generate_normal_map(&[], 4, 0, &cfg),
            Err(NormalMapError::EmptyDimensions)
        );
        assert_eq!(
            generate_normal_map(&[0.0; 3], 2, 2, &cfg),
            Err(NormalMapError::LengthMismatch {
                expected: Some(4),
                actual: 3,
            })
        );
        assert_eq!(
            generate_normal_map(
                &[0.0; 4],
                2,
                2,
                &NormalMapConfig::new(FilterKernel::Sobel, -1.0)
            ),
            Err(NormalMapError::InvalidStrength(-1.0))
        );
        match generate_normal_map(
            &[0.0; 4],
            2,
            2,
            &NormalMapConfig::new(FilterKernel::Sobel, f32::NAN),
        ) {
            Err(NormalMapError::InvalidStrength(s)) => assert!(s.is_nan()),
            other => panic!("expected InvalidStrength(NaN), got {other:?}"),
        }
        assert_eq!(
            generate_normal_map(
                &[0.0; 4],
                2,
                2,
                &NormalMapConfig::new(FilterKernel::Scharr, f32::INFINITY)
            ),
            Err(NormalMapError::InvalidStrength(f32::INFINITY))
        );
    }

    fn bumpy_heights(len: usize) -> Vec<f32> {
        let mut state = 0x2545_f491_u32;
        std::iter::repeat_with(|| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as f32 / u32::MAX as f32
        })
        .take(len)
        .collect()
    }

    // Compares the two paths only where the Blood library has been built.
    #[test]
    fn blood_normals_equal_rust_normals() {
        for (width, height) in [(1, 1), (2, 3), (9, 1), (10, 4), (33, 7), (128, 64)] {
            let mut heights = bumpy_heights((width * height) as usize);
            for broken in [false, true] {
                if broken {
                    let last = heights.len() - 1;
                    heights[last / 2] = f32::NAN;
                    heights[last / 3] = f32::INFINITY;
                    heights[last] = 1.0e30;
                }
                for bits in 0..32 {
                    let flag = |bit: u32| bits >> bit & 1 == 1;
                    let config = NormalMapConfig {
                        kernel: [FilterKernel::Sobel, FilterKernel::Scharr][usize::from(flag(0))],
                        wrap: [WrapMode::Clamp, WrapMode::Repeat][usize::from(flag(1))],
                        convention: [NormalConvention::OpenGL, NormalConvention::DirectX]
                            [usize::from(flag(2))],
                        invert_x: flag(3),
                        invert_y: flag(4),
                        strength: [0.0, 0.7, 40.0][bits as usize % 3],
                    };
                    if let Some(fast) = normal_data_blood(&heights, width, &config) {
                        let slow = normal_data_rust(&heights, width, height, &config);
                        assert!(fast == slow, "{width}x{height} {config:?}");
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "prints timings; run in release"]
    fn time_normal_map() {
        cairn_blood::kernels().expect("run scripts/build-blood first");
        let heights = bumpy_heights(2048 * 2048);
        let config = NormalMapConfig::default();
        for _ in 0..3 {
            let start = std::time::Instant::now();
            std::hint::black_box(normal_data_rust(&heights, 2048, 2048, &config));
            let rust = start.elapsed();
            let start = std::time::Instant::now();
            std::hint::black_box(normal_data_blood(&heights, 2048, &config).unwrap());
            println!(
                "2048x2048 normal map: Rust {rust:?}, Blood {:?}",
                start.elapsed()
            );
        }
    }

    #[test]
    fn config_serde_roundtrip() {
        let cfg = NormalMapConfig {
            kernel: FilterKernel::Scharr,
            strength: 2.5,
            wrap: WrapMode::Repeat,
            convention: NormalConvention::DirectX,
            invert_x: true,
            invert_y: false,
        };
        let json = serde_json::to_string(&cfg).unwrap();
        let parsed: NormalMapConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, cfg);
    }
}
