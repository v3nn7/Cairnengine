//! Separable Gaussian bloom pyramid executor on linear RGBA float buffers.
//!
//! Executes the full CPU-side HDR bloom pipeline:
//! 1. Soft-knee luminance **threshold** extraction (Rec. 709) with firefly clamping.
//! 2. Progressive **downsample** mip pyramid construction.
//! 3. Separable 1D **Gaussian blur** (horizontal then vertical) per mip level.
//! 4. Progressive bilinear **upsample** accumulation with configurable scatter weight.
//! 5. Final **composite** back onto the source linear HDR buffer (additive or lerp blend).
//!
//! This module is self-contained and operates purely on [`BloomBuffer`] values so it
//! can be used for software reference rendering, offline baking, and golden-image tests.

use std::fmt;

use glam::{Vec3, Vec4};
use serde::{Deserialize, Serialize};

/// Rec. 709 linear RGB luminance weights.
const REC709_LUMA: Vec3 = Vec3::new(0.2126, 0.7152, 0.0722);

/// Error returned when a bloom pass receives invalid buffer dimensions or data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BloomError {
    /// Provided pixel slice length does not match `width * height`.
    PixelCountMismatch { expected: usize, actual: usize },
    /// Input buffer has zero width or zero height.
    EmptyInput,
    /// Two full-resolution buffers expected to share dimensions did not match.
    DimensionMismatch {
        dst_width: usize,
        dst_height: usize,
        src_width: usize,
        src_height: usize,
    },
}

impl fmt::Display for BloomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PixelCountMismatch { expected, actual } => {
                write!(
                    f,
                    "pixel count mismatch: expected {expected} pixels, got {actual}"
                )
            }
            Self::EmptyInput => write!(f, "bloom input buffer must have non-zero dimensions"),
            Self::DimensionMismatch {
                dst_width,
                dst_height,
                src_width,
                src_height,
            } => write!(
                f,
                "buffer dimension mismatch: expected {dst_width}x{dst_height}, got {src_width}x{src_height}"
            ),
        }
    }
}

impl std::error::Error for BloomError {}

/// Individual stage identifiers within the bloom execution pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BloomStage {
    Threshold,
    Downsample,
    BlurHorizontal,
    BlurVertical,
    Upsample,
    Composite,
}

/// Linear RGBA floating-point image buffer stored in row-major order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BloomBuffer {
    width: usize,
    height: usize,
    pixels: Vec<[f32; 4]>,
}

impl BloomBuffer {
    /// Allocates a zero-initialized (`[0.0; 4]`) buffer of size `width x height`.
    pub fn new(width: usize, height: usize) -> Self {
        Self::filled(width, height, [0.0; 4])
    }

    /// Allocates a buffer of size `width x height` filled with `color`.
    pub fn filled(width: usize, height: usize, color: [f32; 4]) -> Self {
        Self {
            width,
            height,
            pixels: vec![color; width.saturating_mul(height)],
        }
    }

    /// Constructs a buffer from an existing row-major pixel vector.
    pub fn from_pixels(
        width: usize,
        height: usize,
        pixels: Vec<[f32; 4]>,
    ) -> Result<Self, BloomError> {
        let expected = width.saturating_mul(height);
        if pixels.len() != expected {
            return Err(BloomError::PixelCountMismatch {
                expected,
                actual: pixels.len(),
            });
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    /// Buffer width in texels.
    pub const fn width(&self) -> usize {
        self.width
    }

    /// Buffer height in texels.
    pub const fn height(&self) -> usize {
        self.height
    }

    /// Total number of texels (`width * height`).
    pub const fn len(&self) -> usize {
        self.pixels.len()
    }

    /// Returns `true` if the buffer has zero width, zero height, or no pixels.
    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0 || self.pixels.is_empty()
    }

    /// Immutable slice view of the row-major RGBA texels.
    pub fn pixels(&self) -> &[[f32; 4]] {
        &self.pixels
    }

    /// Mutable slice view of the row-major RGBA texels.
    pub fn pixels_mut(&mut self) -> &mut [[f32; 4]] {
        &mut self.pixels
    }

    /// Returns the texel at `(x, y)`.
    ///
    /// # Panics
    ///
    /// Panics if `x >= self.width` or `y >= self.height`.
    pub fn get(&self, x: usize, y: usize) -> [f32; 4] {
        debug_assert!(x < self.width && y < self.height);
        self.pixels[y * self.width + x]
    }

    /// Returns the texel at signed coordinates `(x, y)` clamped to buffer edges.
    pub fn get_clamped(&self, x: isize, y: isize) -> [f32; 4] {
        if self.is_empty() {
            return [0.0; 4];
        }
        let max_x = self.width.saturating_sub(1) as isize;
        let max_y = self.height.saturating_sub(1) as isize;
        let cx = x.clamp(0, max_x) as usize;
        let cy = y.clamp(0, max_y) as usize;
        self.pixels[cy * self.width + cx]
    }

    /// Writes `color` to texel `(x, y)`.
    ///
    /// # Panics
    ///
    /// Panics if `x >= self.width` or `y >= self.height`.
    pub fn set(&mut self, x: usize, y: usize, color: [f32; 4]) {
        debug_assert!(x < self.width && y < self.height);
        self.pixels[y * self.width + x] = color;
    }

    /// Bilinearly samples the buffer at normalized UV coordinates `(u, v)` in `[0, 1]`.
    ///
    /// Coordinates outside `[0, 1]` are clamped to edge texel centers.
    pub fn sample_bilinear(&self, u: f32, v: f32) -> [f32; 4] {
        if self.is_empty() {
            return [0.0; 4];
        }
        let fx = (u.clamp(0.0, 1.0) * self.width as f32 - 0.5).clamp(0.0, (self.width - 1) as f32);
        let fy =
            (v.clamp(0.0, 1.0) * self.height as f32 - 0.5).clamp(0.0, (self.height - 1) as f32);

        let x0 = fx.floor() as usize;
        let y0 = fy.floor() as usize;
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);

        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;

        let p00 = Vec4::from_array(self.get(x0, y0));
        let p10 = Vec4::from_array(self.get(x1, y0));
        let p01 = Vec4::from_array(self.get(x0, y1));
        let p11 = Vec4::from_array(self.get(x1, y1));

        let top = p00.lerp(p10, tx);
        let bottom = p01.lerp(p11, tx);
        top.lerp(bottom, ty).to_array()
    }

    /// Computes the sum of Rec. 709 linear luminance across all texels.
    pub fn total_luminance(&self) -> f64 {
        self.pixels
            .iter()
            .map(|p| f64::from(luminance_rec709([p[0], p[1], p[2]])))
            .sum()
    }

    /// Returns the maximum Rec. 709 linear luminance across all texels.
    pub fn peak_luminance(&self) -> f32 {
        self.pixels
            .iter()
            .map(|p| luminance_rec709([p[0], p[1], p[2]]))
            .fold(0.0_f32, f32::max)
    }

    /// Returns the maximum finite RGB channel value across all texels.
    pub fn max_channel(&self) -> f32 {
        self.pixels
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]])
            .filter(|v| v.is_finite())
            .fold(0.0_f32, f32::max)
    }
}

/// Configuration for the separable Gaussian bloom pyramid pass.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BloomPassConfig {
    /// Luminance threshold where bloom extraction begins.
    pub threshold: f32,
    /// Half-width of the smooth quadratic knee transition around `threshold`.
    pub knee: f32,
    /// Strength of the final bloom contribution during compositing.
    pub intensity: f32,
    /// Weight applied to each upsampled coarser mip when blending into the finer mip.
    pub scatter: f32,
    /// Standard deviation of the 1D separable Gaussian blur kernel (in texels).
    pub blur_sigma: f32,
    /// Half-width of the 1D Gaussian kernel (total tap count is `2 * blur_radius + 1`).
    pub blur_radius: usize,
    /// Maximum number of mip levels in the downsample/upsample chain.
    pub max_mips: usize,
    /// Minimum dimension threshold at which pyramid generation stops.
    pub min_mip_extent: usize,
    /// Upper clamp applied to extracted HDR channels to suppress fireflies and Inf values.
    pub clamp_max: f32,
    /// If `true`, composite as `base + bloom * intensity`; otherwise lerp blend.
    pub additive_composite: bool,
}

impl Default for BloomPassConfig {
    fn default() -> Self {
        Self {
            threshold: 1.0,
            knee: 0.5,
            intensity: 0.15,
            scatter: 0.7,
            blur_sigma: 1.5,
            blur_radius: 3,
            max_mips: 5,
            min_mip_extent: 2,
            clamp_max: 65_504.0,
            additive_composite: true,
        }
    }
}

impl BloomPassConfig {
    /// Returns a copy with all floating-point parameters sanitized to finite non-negative ranges.
    pub fn sanitized(self) -> Self {
        let finite_non_neg = |v: f32, fallback: f32| {
            if v.is_finite() { v.max(0.0) } else { fallback }
        };
        Self {
            threshold: finite_non_neg(self.threshold, 1.0),
            knee: finite_non_neg(self.knee, 0.0),
            intensity: finite_non_neg(self.intensity, 0.0),
            scatter: finite_non_neg(self.scatter, 0.0),
            blur_sigma: finite_non_neg(self.blur_sigma, 0.0),
            blur_radius: self.blur_radius,
            max_mips: self.max_mips,
            min_mip_extent: self.min_mip_extent.max(1),
            clamp_max: finite_non_neg(self.clamp_max, 65_504.0),
            additive_composite: self.additive_composite,
        }
    }
}

/// Intermediate and final outputs produced by [`BloomPassExecutor::execute`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BloomPyramidResult {
    /// Full-resolution thresholded bright-pass buffer.
    pub thresholded: BloomBuffer,
    /// Blurred mip levels generated during the downsample stage (index 0 is largest mip).
    pub downsample_mips: Vec<BloomBuffer>,
    /// Accumulated mip levels produced during the upsample stage (aligned with `downsample_mips`).
    pub upsample_mips: Vec<BloomBuffer>,
    /// Final composited HDR buffer at the source resolution.
    pub output: BloomBuffer,
}

impl BloomPyramidResult {
    /// Number of mip levels built during execution.
    pub const fn mip_count(&self) -> usize {
        self.downsample_mips.len()
    }
}

/// Computes Rec. 709 linear luminance for an RGB triplet.
#[inline]
pub fn luminance_rec709(rgb: [f32; 3]) -> f32 {
    let v = Vec3::from_array(rgb);
    if !v.is_finite() {
        return 0.0;
    }
    v.dot(REC709_LUMA).max(0.0)
}

/// Computes the soft-knee excess luminance above `threshold` with transition half-width `knee`.
///
/// - For `luminance <= threshold - knee`, returns `0.0`.
/// - Inside `(threshold - knee, threshold + knee)`, smoothly ramps with a quadratic curve.
/// - Above `threshold + knee`, returns `luminance - threshold`.
/// - When `knee == 0.0`, degenerates to a hard threshold `(luminance - threshold).max(0.0)`.
pub fn soft_knee_weight(luminance: f32, threshold: f32, knee: f32) -> f32 {
    if !luminance.is_finite() || luminance <= 0.0 {
        return 0.0;
    }
    let threshold = if threshold.is_finite() {
        threshold.max(0.0)
    } else {
        0.0
    };
    let knee = if knee.is_finite() { knee.max(0.0) } else { 0.0 };

    if knee == 0.0 {
        return (luminance - threshold).max(0.0);
    }

    let soft = (luminance - threshold + knee).clamp(0.0, 2.0 * knee);
    let soft_term = (soft * soft) / (4.0 * knee + 1e-5);
    soft_term.max(luminance - threshold).max(0.0)
}

/// Builds a normalized symmetric 1D Gaussian kernel of length `2 * radius + 1`.
///
/// If `radius == 0` or `sigma <= 0.0`, returns an identity impulse kernel (`[1.0]` for
/// `radius == 0`, or zeros with `1.0` at the center tap).
pub fn gaussian_kernel_1d(sigma: f32, radius: usize) -> Vec<f32> {
    let len = radius.saturating_mul(2).saturating_add(1);
    if radius == 0 || !sigma.is_finite() || sigma <= 0.0 {
        let mut impulse = vec![0.0; len];
        impulse[radius] = 1.0;
        return impulse;
    }

    let two_sigma_sq = 2.0 * sigma * sigma;
    let mut kernel = Vec::with_capacity(len);
    let mut sum = 0.0_f64;

    for i in 0..len {
        let d = i as f32 - radius as f32;
        let w = (-(d * d) / two_sigma_sq).exp();
        kernel.push(w);
        sum += f64::from(w);
    }

    if sum > 0.0 {
        let inv = (1.0 / sum) as f32;
        for w in &mut kernel {
            *w *= inv;
        }
    } else {
        kernel[radius] = 1.0;
    }

    kernel
}

/// Extracts bright regions from `src` using the Rec. 709 soft-knee threshold curve.
///
/// Non-finite and negative input channels are clamped to `0.0`, and extracted RGB channels
/// are clamped to `clamp_max` to suppress single-pixel HDR fireflies. Alpha is preserved.
pub fn threshold_pass(src: &BloomBuffer, threshold: f32, knee: f32, clamp_max: f32) -> BloomBuffer {
    let limit = if clamp_max.is_finite() {
        clamp_max.max(0.0)
    } else {
        65_504.0
    };
    let mut out = BloomBuffer::new(src.width, src.height);

    for (dst_px, src_px) in out.pixels.iter_mut().zip(src.pixels.iter()) {
        let r = sanitize_channel(src_px[0], limit);
        let g = sanitize_channel(src_px[1], limit);
        let b = sanitize_channel(src_px[2], limit);
        let a = if src_px[3].is_finite() {
            src_px[3]
        } else {
            1.0
        };

        let luma = luminance_rec709([r, g, b]);
        let contribution = soft_knee_weight(luma, threshold, knee);
        if contribution <= 0.0 || luma <= 1e-6 {
            *dst_px = [0.0, 0.0, 0.0, a];
        } else {
            let scale = (contribution / luma).max(0.0);
            let rgb = (Vec3::new(r, g, b) * scale).min(Vec3::splat(limit));
            *dst_px = [rgb.x, rgb.y, rgb.z, a];
        }
    }

    out
}

/// Downsamples `src` by roughly 2x along each axis using 4-tap bilinear filtering.
///
/// Odd dimensions are handled cleanly via texel-center UV offsets so energy stays balanced.
pub fn downsample_2x_box(src: &BloomBuffer) -> BloomBuffer {
    if src.is_empty() {
        return BloomBuffer::new(0, 0);
    }
    let dst_w = (src.width / 2).max(1);
    let dst_h = (src.height / 2).max(1);
    let mut out = BloomBuffer::new(dst_w, dst_h);

    let inv_w = 1.0 / dst_w as f32;
    let inv_h = 1.0 / dst_h as f32;
    let off_u = 0.25 * inv_w;
    let off_v = 0.25 * inv_h;

    for y in 0..dst_h {
        let v = (y as f32 + 0.5) * inv_h;
        for x in 0..dst_w {
            let u = (x as f32 + 0.5) * inv_w;
            let s0 = Vec4::from_array(src.sample_bilinear(u - off_u, v - off_v));
            let s1 = Vec4::from_array(src.sample_bilinear(u + off_u, v - off_v));
            let s2 = Vec4::from_array(src.sample_bilinear(u - off_u, v + off_v));
            let s3 = Vec4::from_array(src.sample_bilinear(u + off_u, v + off_v));
            let avg = (s0 + s1 + s2 + s3) * 0.25;
            out.set(x, y, avg.to_array());
        }
    }

    out
}

/// Applies a horizontal 1D convolution with `kernel` using clamp-to-edge addressing.
pub fn blur_horizontal(src: &BloomBuffer, kernel: &[f32]) -> BloomBuffer {
    if src.is_empty() || kernel.is_empty() {
        return src.clone();
    }
    let radius = (kernel.len() / 2) as isize;
    let mut out = BloomBuffer::new(src.width, src.height);

    for y in 0..src.height {
        let yi = y as isize;
        for x in 0..src.width {
            let xi = x as isize;
            let mut acc = Vec4::ZERO;
            for (k, &weight) in kernel.iter().enumerate() {
                let offset = k as isize - radius;
                acc += Vec4::from_array(src.get_clamped(xi + offset, yi)) * weight;
            }
            out.set(x, y, acc.to_array());
        }
    }

    out
}

/// Applies a vertical 1D convolution with `kernel` using clamp-to-edge addressing.
pub fn blur_vertical(src: &BloomBuffer, kernel: &[f32]) -> BloomBuffer {
    if src.is_empty() || kernel.is_empty() {
        return src.clone();
    }
    let radius = (kernel.len() / 2) as isize;
    let mut out = BloomBuffer::new(src.width, src.height);

    for y in 0..src.height {
        let yi = y as isize;
        for x in 0..src.width {
            let xi = x as isize;
            let mut acc = Vec4::ZERO;
            for (k, &weight) in kernel.iter().enumerate() {
                let offset = k as isize - radius;
                acc += Vec4::from_array(src.get_clamped(xi, yi + offset)) * weight;
            }
            out.set(x, y, acc.to_array());
        }
    }

    out
}

/// Runs a full separable 2D Gaussian blur (horizontal pass followed by vertical pass).
pub fn gaussian_blur_separable(src: &BloomBuffer, sigma: f32, radius: usize) -> BloomBuffer {
    if src.is_empty() || radius == 0 || !sigma.is_finite() || sigma <= 0.0 {
        return src.clone();
    }
    let kernel = gaussian_kernel_1d(sigma, radius);
    let temp = blur_horizontal(src, &kernel);
    blur_vertical(&temp, &kernel)
}

/// Bilinearly upsamples `coarse` to match `fine` and combines them as `fine + coarse * scatter`.
pub fn upsample_add(coarse: &BloomBuffer, fine: &BloomBuffer, scatter: f32) -> BloomBuffer {
    if fine.is_empty() {
        return BloomBuffer::new(0, 0);
    }
    if coarse.is_empty() {
        return fine.clone();
    }

    let weight = if scatter.is_finite() {
        scatter.max(0.0)
    } else {
        0.0
    };
    let mut out = BloomBuffer::new(fine.width, fine.height);
    let inv_w = 1.0 / fine.width as f32;
    let inv_h = 1.0 / fine.height as f32;

    for y in 0..fine.height {
        let v = (y as f32 + 0.5) * inv_h;
        for x in 0..fine.width {
            let u = (x as f32 + 0.5) * inv_w;
            let f = Vec4::from_array(fine.get(x, y));
            let c = Vec4::from_array(coarse.sample_bilinear(u, v));
            out.set(x, y, (f + c * weight).to_array());
        }
    }

    out
}

/// Composites a bloom buffer onto `base` at `base`'s resolution.
///
/// If `base` is empty, returns [`BloomError::EmptyInput`]. When `additive` is `true`,
/// RGB channels are combined as `base + bloom * intensity`; otherwise they are linearly
/// interpolated with `intensity.clamp(0.0, 1.0)`. Source alpha is preserved.
pub fn composite_bloom(
    base: &BloomBuffer,
    bloom: &BloomBuffer,
    intensity: f32,
    additive: bool,
) -> Result<BloomBuffer, BloomError> {
    if base.is_empty() {
        return Err(BloomError::EmptyInput);
    }
    if bloom.is_empty() {
        return Ok(base.clone());
    }

    let strength = if intensity.is_finite() {
        intensity.max(0.0)
    } else {
        0.0
    };
    let mut out = BloomBuffer::new(base.width, base.height);
    let inv_w = 1.0 / base.width as f32;
    let inv_h = 1.0 / base.height as f32;

    for y in 0..base.height {
        let v = (y as f32 + 0.5) * inv_h;
        for x in 0..base.width {
            let u = (x as f32 + 0.5) * inv_w;
            let b = base.get(x, y);
            let bl = bloom.sample_bilinear(u, v);

            let base_rgb = Vec3::new(b[0], b[1], b[2]);
            let bloom_rgb = Vec3::new(bl[0], bl[1], bl[2]);
            let rgb = if additive {
                base_rgb + bloom_rgb * strength
            } else {
                base_rgb.lerp(bloom_rgb, strength.clamp(0.0, 1.0))
            };
            out.set(x, y, [rgb.x, rgb.y, rgb.z, b[3]]);
        }
    }

    Ok(out)
}

/// Stateless executor for the full separable Gaussian bloom pyramid pipeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BloomPassExecutor {
    /// Pipeline configuration parameters.
    pub config: BloomPassConfig,
}

impl Default for BloomPassExecutor {
    fn default() -> Self {
        Self::new(BloomPassConfig::default())
    }
}

impl BloomPassExecutor {
    /// Creates a new executor with the given configuration.
    pub const fn new(config: BloomPassConfig) -> Self {
        Self { config }
    }

    /// Executes the full bloom pyramid pipeline and returns all intermediate stages.
    pub fn execute(&self, src: &BloomBuffer) -> Result<BloomPyramidResult, BloomError> {
        if src.is_empty() {
            return Err(BloomError::EmptyInput);
        }

        let cfg = self.config.sanitized();
        let thresholded = threshold_pass(src, cfg.threshold, cfg.knee, cfg.clamp_max);
        let kernel = gaussian_kernel_1d(cfg.blur_sigma, cfg.blur_radius);

        // Downsample + separable Gaussian blur chain.
        let mut downsample_mips = Vec::with_capacity(cfg.max_mips);
        let mut prev = &thresholded;
        for level in 0..cfg.max_mips {
            if level > 0
                && prev.width() <= cfg.min_mip_extent
                && prev.height() <= cfg.min_mip_extent
            {
                break;
            }
            let down = downsample_2x_box(prev);
            let blurred_h = blur_horizontal(&down, &kernel);
            let blurred = blur_vertical(&blurred_h, &kernel);
            downsample_mips.push(blurred);
            prev = downsample_mips.last().expect("just pushed a mip level");
        }

        // Progressive upsample accumulation from coarsest back to finest mip.
        let mut upsample_mips = downsample_mips.clone();
        if upsample_mips.len() > 1 {
            for level in (0..upsample_mips.len() - 1).rev() {
                let coarse = &upsample_mips[level + 1];
                let fine = &downsample_mips[level];
                let combined = upsample_add(coarse, fine, cfg.scatter);
                upsample_mips[level] = combined;
            }
        }

        let bloom_final = upsample_mips.first().unwrap_or(&thresholded);
        let output = composite_bloom(src, bloom_final, cfg.intensity, cfg.additive_composite)?;

        Ok(BloomPyramidResult {
            thresholded,
            downsample_mips,
            upsample_mips,
            output,
        })
    }

    /// Executes the bloom pipeline and returns only the final composited buffer.
    pub fn apply(&self, src: &BloomBuffer) -> Result<BloomBuffer, BloomError> {
        Ok(self.execute(src)?.output)
    }
}

#[inline]
fn sanitize_channel(value: f32, limit: f32) -> f32 {
    if !value.is_finite() || value <= 0.0 {
        0.0
    } else {
        value.min(limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn buffer_from_pixels_validates_length() {
        let err = BloomBuffer::from_pixels(2, 2, vec![[0.0; 4]; 3]).unwrap_err();
        assert_eq!(
            err,
            BloomError::PixelCountMismatch {
                expected: 4,
                actual: 3
            }
        );

        let ok = BloomBuffer::from_pixels(2, 2, vec![[1.0; 4]; 4]).unwrap();
        assert_eq!(ok.width(), 2);
        assert_eq!(ok.height(), 2);
        assert_eq!(ok.len(), 4);
    }

    #[test]
    fn gaussian_kernel_is_normalized_and_symmetric() {
        let kernel = gaussian_kernel_1d(1.5, 4);
        assert_eq!(kernel.len(), 9);

        let sum: f32 = kernel.iter().sum();
        assert!(approx_eq(sum, 1.0, 1e-5), "kernel sum was {sum}");

        for i in 0..4 {
            assert!(approx_eq(kernel[i], kernel[8 - i], 1e-6));
        }
        assert!(kernel[4] > kernel[3] && kernel[3] > kernel[2]);
    }

    #[test]
    fn gaussian_kernel_handles_zero_sigma_and_radius() {
        assert_eq!(gaussian_kernel_1d(1.5, 0), vec![1.0]);
        assert_eq!(gaussian_kernel_1d(0.0, 2), vec![0.0, 0.0, 1.0, 0.0, 0.0]);
        assert_eq!(gaussian_kernel_1d(f32::NAN, 1), vec![0.0, 1.0, 0.0]);
    }

    #[test]
    fn soft_knee_threshold_behavior() {
        assert_eq!(soft_knee_weight(0.0, 1.0, 0.5), 0.0);
        assert_eq!(soft_knee_weight(0.5, 1.0, 0.5), 0.0);
        assert_eq!(soft_knee_weight(f32::NAN, 1.0, 0.5), 0.0);

        // Inside knee should be positive and smaller than hard excess at threshold+knee.
        let mid = soft_knee_weight(1.0, 1.0, 0.5);
        assert!(mid > 0.0 && mid < 0.5);

        // Above knee should equal luminance - threshold.
        assert!(approx_eq(soft_knee_weight(2.5, 1.0, 0.5), 1.5, 1e-5));

        // Zero knee degenerates to hard threshold.
        assert_eq!(soft_knee_weight(0.99, 1.0, 0.0), 0.0);
        assert!(approx_eq(soft_knee_weight(1.75, 1.0, 0.0), 0.75, 1e-6));
    }

    #[test]
    fn threshold_pass_sanitizes_and_clamps_fireflies() {
        let pixels = vec![
            [0.2, 0.2, 0.2, 1.0],
            [f32::NAN, f32::INFINITY, -5.0, 0.5],
            [100_000.0, 100_000.0, 100_000.0, 0.8],
            [4.0, 4.0, 4.0, 1.0],
        ];
        let src = BloomBuffer::from_pixels(2, 2, pixels).unwrap();
        let out = threshold_pass(&src, 1.0, 0.0, 10.0);

        // Below threshold -> zeroed, alpha preserved.
        assert_eq!(out.get(0, 0), [0.0, 0.0, 0.0, 1.0]);
        // Non-finite/negative -> zeroed, alpha preserved.
        assert_eq!(out.get(1, 0), [0.0, 0.0, 0.0, 0.5]);
        // Firefly clamped to clamp_max - threshold = 9.0.
        let ff = out.get(0, 1);
        assert!(approx_eq(ff[0], 9.0, 1e-4));
        assert!(approx_eq(ff[3], 0.8, 1e-6));
        // Linear bright pixel -> 4.0 - 1.0 = 3.0.
        let bright = out.get(1, 1);
        assert!(approx_eq(bright[0], 3.0, 1e-4));
    }

    #[test]
    fn downsample_handles_even_and_odd_dimensions() {
        let even = BloomBuffer::filled(16, 12, [2.0, 1.0, 0.5, 1.0]);
        let d_even = downsample_2x_box(&even);
        assert_eq!(d_even.width(), 8);
        assert_eq!(d_even.height(), 6);
        assert!(approx_eq(d_even.get(3, 2)[0], 2.0, 1e-5));

        let odd = BloomBuffer::filled(7, 5, [1.5, 0.5, 0.25, 1.0]);
        let d_odd = downsample_2x_box(&odd);
        assert_eq!(d_odd.width(), 3);
        assert_eq!(d_odd.height(), 2);
        assert!(approx_eq(d_odd.get(1, 1)[0], 1.5, 1e-5));

        let tiny = BloomBuffer::filled(1, 1, [3.0, 3.0, 3.0, 1.0]);
        let d_tiny = downsample_2x_box(&tiny);
        assert_eq!(d_tiny.width(), 1);
        assert_eq!(d_tiny.height(), 1);
        assert!(approx_eq(d_tiny.get(0, 0)[0], 3.0, 1e-5));
    }

    #[test]
    fn separable_blur_preserves_constant_field_and_spreads_impulse() {
        let constant = BloomBuffer::filled(10, 10, [1.25, 0.5, 0.25, 1.0]);
        let blurred_const = gaussian_blur_separable(&constant, 1.5, 3);
        for px in blurred_const.pixels() {
            assert!(approx_eq(px[0], 1.25, 1e-5));
            assert!(approx_eq(px[1], 0.5, 1e-5));
            assert!(approx_eq(px[2], 0.25, 1e-5));
            assert!(approx_eq(px[3], 1.0, 1e-5));
        }

        let mut impulse = BloomBuffer::new(9, 9);
        impulse.set(4, 4, [10.0, 10.0, 10.0, 1.0]);
        let total_before = impulse.total_luminance();
        let blurred = gaussian_blur_separable(&impulse, 1.2, 3);
        let total_after = blurred.total_luminance();

        // Center drops while neighbors gain energy.
        assert!(blurred.get(4, 4)[0] < 10.0);
        assert!(blurred.get(3, 4)[0] > 0.0);
        assert!(blurred.get(4, 5)[0] > 0.0);
        // Energy should be conserved for an interior impulse.
        assert!((total_before - total_after).abs() < 1e-2);
    }

    #[test]
    fn upsample_add_combines_coarse_and_fine() {
        let coarse = BloomBuffer::filled(4, 4, [2.0, 2.0, 2.0, 1.0]);
        let fine = BloomBuffer::filled(8, 8, [1.0, 1.0, 1.0, 1.0]);
        let combined = upsample_add(&coarse, &fine, 0.5);
        assert_eq!(combined.width(), 8);
        assert_eq!(combined.height(), 8);
        assert!(approx_eq(combined.get(4, 4)[0], 2.0, 1e-5));
    }

    #[test]
    fn composite_supports_additive_and_lerp_modes() {
        let base = BloomBuffer::filled(4, 4, [1.0, 0.5, 0.0, 0.75]);
        let bloom = BloomBuffer::filled(2, 2, [2.0, 2.0, 2.0, 1.0]);

        let add = composite_bloom(&base, &bloom, 0.25, true).unwrap();
        assert!(approx_eq(add.get(1, 1)[0], 1.5, 1e-5));
        assert!(approx_eq(add.get(1, 1)[1], 1.0, 1e-5));
        assert!(approx_eq(add.get(1, 1)[2], 0.5, 1e-5));
        assert!(approx_eq(add.get(1, 1)[3], 0.75, 1e-5));

        let lerp = composite_bloom(&base, &bloom, 0.5, false).unwrap();
        assert!(approx_eq(lerp.get(1, 1)[0], 1.5, 1e-5));
        assert!(approx_eq(lerp.get(1, 1)[1], 1.25, 1e-5));
        assert!(approx_eq(lerp.get(1, 1)[2], 1.0, 1e-5));
        assert!(approx_eq(lerp.get(1, 1)[3], 0.75, 1e-5));
    }

    #[test]
    fn executor_rejects_empty_input() {
        let executor = BloomPassExecutor::default();
        let empty = BloomBuffer::new(0, 8);
        assert_eq!(
            executor.execute(&empty).unwrap_err(),
            BloomError::EmptyInput
        );
    }

    #[test]
    fn executor_zero_intensity_preserves_source() {
        let mut src = BloomBuffer::filled(16, 16, [0.4, 0.4, 0.4, 1.0]);
        src.set(8, 8, [12.0, 8.0, 4.0, 1.0]);

        let executor = BloomPassExecutor::new(BloomPassConfig {
            intensity: 0.0,
            ..BloomPassConfig::default()
        });
        let result = executor.execute(&src).unwrap();
        assert_eq!(result.output, src);
    }

    #[test]
    fn executor_full_pipeline_creates_halo_around_hdr_highlight() {
        let mut src = BloomBuffer::filled(32, 32, [0.1, 0.1, 0.1, 1.0]);
        src.set(16, 16, [20.0, 10.0, 2.0, 1.0]);

        let executor = BloomPassExecutor::new(BloomPassConfig {
            threshold: 1.0,
            knee: 0.5,
            intensity: 0.3,
            scatter: 0.7,
            blur_sigma: 1.5,
            blur_radius: 3,
            max_mips: 4,
            min_mip_extent: 2,
            clamp_max: 100.0,
            additive_composite: true,
        });

        let result = executor.execute(&src).unwrap();
        assert!(result.mip_count() >= 3);
        assert_eq!(result.downsample_mips.len(), result.upsample_mips.len());

        // Surrounding pixels should be brightened by bloom halo while staying warm-tinted.
        let halo_near = result.output.get(17, 16);
        let halo_far = result.output.get(2, 2);
        assert!(halo_near[0] > 0.1);
        assert!(halo_near[0] > halo_near[2]);
        assert!(halo_near[0] > halo_far[0]);

        // Output stays finite and strictly non-negative.
        for px in result.output.pixels() {
            assert!(px.iter().all(|v| v.is_finite() && *v >= 0.0));
        }
    }

    #[test]
    fn executor_handles_max_mips_zero_and_serializes_config() {
        let src = BloomBuffer::filled(8, 8, [3.0, 3.0, 3.0, 1.0]);
        let config = BloomPassConfig {
            max_mips: 0,
            intensity: 0.5,
            ..BloomPassConfig::default()
        };

        let json = serde_json::to_string(&config).unwrap();
        let decoded: BloomPassConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, config);

        let result = BloomPassExecutor::new(decoded).execute(&src).unwrap();
        assert_eq!(result.mip_count(), 0);
        // With 0 mips it composites directly from the thresholded buffer (3.0 - 1.0 = 2.0).
        assert!(approx_eq(result.output.get(0, 0)[0], 3.0 + 2.0 * 0.5, 1e-4));
    }
}
