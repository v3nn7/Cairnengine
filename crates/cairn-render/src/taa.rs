//! Temporal Anti-Aliasing (TAA) math utilities.
//!
//! Provides a Halton(2, 3) subpixel jitter generator, clip-space subpixel offset
//! matrix helpers, Salvi-style variance clipping (in linear RGB or YCoCg), and
//! velocity/reprojection history rejection weights.

use glam::{Mat4, Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Configuration parameters for Temporal Anti-Aliasing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TaaConfig {
    /// Number of samples in the repeating Halton(2, 3) jitter sequence.
    pub sample_count: u32,
    /// Scalar multiplier applied to the raw `[-0.5, 0.5)` pixel jitter.
    pub jitter_scale: f32,
    /// Standard-deviation multiplier for variance clipping (`gamma`).
    pub variance_gamma: f32,
    /// Blend weight of the current frame when motion is zero.
    pub base_blend: f32,
    /// Maximum blend weight of the current frame under rapid motion.
    pub max_blend: f32,
    /// Multiplier applied to velocity magnitude before rejection mapping.
    pub velocity_scale: f32,
}

impl Default for TaaConfig {
    fn default() -> Self {
        Self {
            sample_count: 8,
            jitter_scale: 1.0,
            variance_gamma: 1.0,
            base_blend: 0.1,
            max_blend: 0.95,
            velocity_scale: 1.0,
        }
    }
}

/// Computes the Van der Corput radical inverse of `index` in the given `base`.
///
/// Returns `0.0` when `index == 0` or `base < 2`. For valid inputs the result
/// lies strictly in `[0.0, 1.0)`.
#[inline]
pub fn halton(mut index: u32, base: u32) -> f32 {
    if index == 0 || base < 2 {
        return 0.0;
    }

    let inv_base = 1.0_f32 / base as f32;
    let mut f = inv_base;
    let mut result = 0.0_f32;

    while index > 0 {
        result += f * (index % base) as f32;
        index /= base;
        f *= inv_base;
    }

    result
}

/// Returns the 2D Halton(2, 3) sample at `index` in `[0.0, 1.0) x [0.0, 1.0)`.
#[inline]
pub fn halton_2_3(index: u32) -> Vec2 {
    Vec2::new(halton(index, 2), halton(index, 3))
}

/// Returns the centered Halton(2, 3) subpixel jitter offset in pixels.
///
/// The returned offset lies in `[-0.5 * scale, 0.5 * scale)` per axis.
#[inline]
pub fn halton_jitter_pixel(index: u32, scale: f32) -> Vec2 {
    (halton_2_3(index) - Vec2::splat(0.5)) * scale
}

/// Generates a repeating sequence of centered Halton(2, 3) pixel offsets.
///
/// Uses 1-based Halton indices `1..=sample_count` so the first sample is
/// well-distributed rather than `(-0.5, -0.5)`.
pub fn halton_jitter_sequence(sample_count: u32, scale: f32) -> Vec<Vec2> {
    (1..=sample_count)
        .map(|i| halton_jitter_pixel(i, scale))
        .collect()
}

/// Stateful per-frame Halton(2, 3) subpixel jitter generator.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TaaJitter {
    sample_count: u32,
    frame_index: u32,
    jitter_scale: f32,
    current_pixel: Vec2,
    previous_pixel: Vec2,
}

impl TaaJitter {
    /// Creates a new jitter generator with the given period and pixel scale.
    ///
    /// A `sample_count` of `0` is clamped to `1`.
    pub fn new(sample_count: u32, jitter_scale: f32) -> Self {
        Self {
            sample_count: sample_count.max(1),
            frame_index: 0,
            jitter_scale,
            current_pixel: Vec2::ZERO,
            previous_pixel: Vec2::ZERO,
        }
    }

    /// Creates a jitter generator initialized from a [`TaaConfig`].
    pub fn from_config(config: &TaaConfig) -> Self {
        Self::new(config.sample_count, config.jitter_scale)
    }

    /// Advances to the next frame and returns the new subpixel offset in pixels.
    pub fn advance(&mut self) -> Vec2 {
        self.previous_pixel = self.current_pixel;
        let halton_index = (self.frame_index % self.sample_count) + 1;
        self.current_pixel = halton_jitter_pixel(halton_index, self.jitter_scale);
        self.frame_index = self.frame_index.wrapping_add(1);
        self.current_pixel
    }

    /// Resets the frame counter and clears current/previous jitter offsets.
    pub fn reset(&mut self) {
        self.frame_index = 0;
        self.current_pixel = Vec2::ZERO;
        self.previous_pixel = Vec2::ZERO;
    }

    /// Returns the number of frames in the repeating sequence.
    #[inline]
    pub fn sample_count(&self) -> u32 {
        self.sample_count
    }

    /// Returns the total number of times [`Self::advance`] has been called since reset.
    #[inline]
    pub fn frame_index(&self) -> u32 {
        self.frame_index
    }

    /// Returns the current frame's subpixel offset in pixels.
    #[inline]
    pub fn current_pixel(&self) -> Vec2 {
        self.current_pixel
    }

    /// Returns the previous frame's subpixel offset in pixels.
    #[inline]
    pub fn previous_pixel(&self) -> Vec2 {
        self.previous_pixel
    }

    /// Returns the jitter delta (`current - previous`) in pixels.
    #[inline]
    pub fn delta_pixel(&self) -> Vec2 {
        self.current_pixel - self.previous_pixel
    }

    /// Returns the current jitter offset converted to normalized UV coordinates.
    #[inline]
    pub fn current_uv(&self, viewport: Vec2) -> Vec2 {
        pixel_offset_to_uv(self.current_pixel, viewport)
    }

    /// Returns the current jitter offset converted to NDC coordinates.
    #[inline]
    pub fn current_ndc(&self, viewport: Vec2) -> Vec2 {
        pixel_offset_to_ndc(self.current_pixel, viewport)
    }
}

/// Converts a subpixel offset in pixels to UV space (`pixel / viewport`).
///
/// Returns [`Vec2::ZERO`] if either viewport dimension is non-positive or non-finite.
#[inline]
pub fn pixel_offset_to_uv(pixel_offset: Vec2, viewport: Vec2) -> Vec2 {
    if !is_valid_viewport(viewport) {
        return Vec2::ZERO;
    }
    Vec2::new(pixel_offset.x / viewport.x, pixel_offset.y / viewport.y)
}

/// Converts a subpixel offset in pixels to NDC space (`2.0 * pixel / viewport`).
///
/// Returns [`Vec2::ZERO`] if either viewport dimension is non-positive or non-finite.
#[inline]
pub fn pixel_offset_to_ndc(pixel_offset: Vec2, viewport: Vec2) -> Vec2 {
    if !is_valid_viewport(viewport) {
        return Vec2::ZERO;
    }
    Vec2::new(
        2.0 * pixel_offset.x / viewport.x,
        2.0 * pixel_offset.y / viewport.y,
    )
}

/// Builds a clip-space translation matrix that applies a subpixel jitter offset.
///
/// Pre-multiplying a projection matrix (`subpixel_offset_matrix(offset, viewport) * proj`)
/// shifts every projected point in NDC space by `2.0 * offset / viewport` after the
/// perspective divide, for both perspective and orthographic projections.
///
/// Returns [`Mat4::IDENTITY`] if `viewport` has non-positive or non-finite dimensions.
#[inline]
pub fn subpixel_offset_matrix(pixel_offset: Vec2, viewport: Vec2) -> Mat4 {
    if !is_valid_viewport(viewport) {
        return Mat4::IDENTITY;
    }
    let ndc = pixel_offset_to_ndc(pixel_offset, viewport);
    Mat4::from_translation(Vec3::new(ndc.x, ndc.y, 0.0))
}

/// Applies a subpixel jitter offset to `projection` for the given `viewport`.
#[inline]
pub fn jitter_projection(projection: Mat4, pixel_offset: Vec2, viewport: Vec2) -> Mat4 {
    subpixel_offset_matrix(pixel_offset, viewport) * projection
}

#[inline]
fn is_valid_viewport(viewport: Vec2) -> bool {
    viewport.x.is_finite() && viewport.y.is_finite() && viewport.x > 0.0 && viewport.y > 0.0
}

/// Axis-aligned bounding box derived from neighborhood mean and standard deviation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VarianceAabb {
    /// Component-wise arithmetic mean of the neighborhood samples.
    pub mean: Vec3,
    /// Component-wise population standard deviation of the neighborhood samples.
    pub std_dev: Vec3,
    /// Lower corner of the variance bounding box (`mean - gamma * std_dev`).
    pub min: Vec3,
    /// Upper corner of the variance bounding box (`mean + gamma * std_dev`).
    pub max: Vec3,
}

/// Computes the variance-based color bounding box for a neighborhood of samples.
///
/// Uses a two-pass mean/variance computation for numerical stability with HDR values.
/// Negative `gamma` values are clamped to `0.0`. Returns a zeroed [`VarianceAabb`]
/// if `samples` is empty.
pub fn compute_variance_aabb(samples: &[Vec3], gamma: f32) -> VarianceAabb {
    if samples.is_empty() {
        return VarianceAabb {
            mean: Vec3::ZERO,
            std_dev: Vec3::ZERO,
            min: Vec3::ZERO,
            max: Vec3::ZERO,
        };
    }

    let inv_n = 1.0_f32 / samples.len() as f32;
    let mut sum = Vec3::ZERO;
    for &s in samples {
        sum += s;
    }
    let mean = sum * inv_n;

    let mut var_sum = Vec3::ZERO;
    for &s in samples {
        let diff = s - mean;
        var_sum += diff * diff;
    }
    let variance = (var_sum * inv_n).max(Vec3::ZERO);
    let std_dev = Vec3::new(variance.x.sqrt(), variance.y.sqrt(), variance.z.sqrt());
    let g = gamma.max(0.0);

    VarianceAabb {
        mean,
        std_dev,
        min: mean - std_dev * g,
        max: mean + std_dev * g,
    }
}

/// Clips `color` toward the center of the AABB `[aabb_min, aabb_max]`.
///
/// Preserves chromaticity direction better than simple per-axis clamping while
/// guaranteeing the result lies within the bounding box. Degenerate (zero-extent)
/// axes are clamped directly.
pub fn clip_to_aabb(color: Vec3, aabb_min: Vec3, aabb_max: Vec3) -> Vec3 {
    const EPS: f32 = 1e-6;

    let min = aabb_min.min(aabb_max);
    let max = aabb_min.max(aabb_max);

    let center = 0.5 * (max + min);
    let extents = 0.5 * (max - min);

    // Clamp degenerate axes directly so ray clipping only scales non-degenerate axes.
    let mut clamped = color;
    let mut max_ratio = 0.0_f32;

    if extents.x <= EPS {
        clamped.x = center.x;
    } else {
        max_ratio = max_ratio.max(((color.x - center.x) / extents.x).abs());
    }

    if extents.y <= EPS {
        clamped.y = center.y;
    } else {
        max_ratio = max_ratio.max(((color.y - center.y) / extents.y).abs());
    }

    if extents.z <= EPS {
        clamped.z = center.z;
    } else {
        max_ratio = max_ratio.max(((color.z - center.z) / extents.z).abs());
    }

    if max_ratio > 1.0 {
        let mut result = center + (clamped - center) / max_ratio;
        if extents.x <= EPS {
            result.x = center.x;
        }
        if extents.y <= EPS {
            result.y = center.y;
        }
        if extents.z <= EPS {
            result.z = center.z;
        }
        result.clamp(min, max)
    } else {
        clamped
    }
}

/// Clips a `history` color against the variance bounding box of `neighborhood`.
///
/// Returns `history` unchanged if `neighborhood` is empty.
#[inline]
pub fn variance_clip(history: Vec3, neighborhood: &[Vec3], gamma: f32) -> Vec3 {
    if neighborhood.is_empty() {
        return history;
    }
    let aabb = compute_variance_aabb(neighborhood, gamma);
    clip_to_aabb(history, aabb.min, aabb.max)
}

/// Converts linear RGB to reversible YCoCg space.
#[inline]
pub fn rgb_to_ycocg(rgb: Vec3) -> Vec3 {
    let y = 0.25 * rgb.x + 0.5 * rgb.y + 0.25 * rgb.z;
    let co = 0.5 * rgb.x - 0.5 * rgb.z;
    let cg = -0.25 * rgb.x + 0.5 * rgb.y - 0.25 * rgb.z;
    Vec3::new(y, co, cg)
}

/// Converts YCoCg space back to linear RGB.
#[inline]
pub fn ycocg_to_rgb(ycocg: Vec3) -> Vec3 {
    let r = ycocg.x + ycocg.y - ycocg.z;
    let g = ycocg.x + ycocg.z;
    let b = ycocg.x - ycocg.y - ycocg.z;
    Vec3::new(r, g, b)
}

/// Performs variance clipping in YCoCg space and converts the result back to RGB.
pub fn variance_clip_ycocg(history_rgb: Vec3, neighborhood_rgb: &[Vec3], gamma: f32) -> Vec3 {
    if neighborhood_rgb.is_empty() {
        return history_rgb;
    }
    let history_y = rgb_to_ycocg(history_rgb);
    let neighborhood_y: Vec<Vec3> = neighborhood_rgb.iter().copied().map(rgb_to_ycocg).collect();
    let clipped_y = variance_clip(history_y, &neighborhood_y, gamma);
    ycocg_to_rgb(clipped_y)
}

/// Returns `true` if `uv` is finite and lies within the inclusive `[0.0, 1.0]` square.
#[inline]
pub fn is_uv_in_bounds(uv: Vec2) -> bool {
    uv.x.is_finite()
        && uv.y.is_finite()
        && (0.0..=1.0).contains(&uv.x)
        && (0.0..=1.0).contains(&uv.y)
}

/// Computes the current-frame blend weight induced by screen-space motion.
///
/// The returned weight lies in `[base_blend, max_blend]` (both clamped to `[0.0, 1.0]`):
/// - Zero velocity yields `base_blend`.
/// - Larger velocity smoothly increases the weight toward `max_blend` via
///   `1.0 - exp(-speed)`.
/// - Non-finite velocity safely rejects history by returning `max_blend`.
#[inline]
pub fn velocity_rejection_weight(
    velocity: Vec2,
    velocity_scale: f32,
    base_blend: f32,
    max_blend: f32,
) -> f32 {
    let lo = base_blend.clamp(0.0, 1.0);
    let hi = max_blend.clamp(lo, 1.0);

    if !velocity.x.is_finite() || !velocity.y.is_finite() {
        return hi;
    }

    let scale = velocity_scale.max(0.0);
    let speed = velocity.length() * scale;
    if !speed.is_finite() {
        return hi;
    }

    let factor = (1.0 - (-speed).exp()).clamp(0.0, 1.0);
    lo + (hi - lo) * factor
}

/// Computes the remaining history confidence weight in `[0.0, 1.0]`.
///
/// Returns `0.0` when `prev_uv` falls outside `[0.0, 1.0]` (disocclusion/off-screen).
#[inline]
pub fn history_confidence(
    velocity: Vec2,
    prev_uv: Vec2,
    velocity_scale: f32,
    base_blend: f32,
    max_blend: f32,
) -> f32 {
    if !is_uv_in_bounds(prev_uv) {
        return 0.0;
    }
    let blend = velocity_rejection_weight(velocity, velocity_scale, base_blend, max_blend);
    (1.0 - blend).clamp(0.0, 1.0)
}

/// Resolves a single TAA sample by variance-clipping history and blending with `current`.
///
/// If `prev_uv` is out of bounds (or non-finite), `current` is returned directly.
pub fn resolve_sample(
    current: Vec3,
    history: Vec3,
    neighborhood: &[Vec3],
    velocity: Vec2,
    prev_uv: Vec2,
    config: &TaaConfig,
) -> Vec3 {
    if !is_uv_in_bounds(prev_uv) {
        return current;
    }

    let clipped_history = variance_clip(history, neighborhood, config.variance_gamma);
    let alpha = velocity_rejection_weight(
        velocity,
        config.velocity_scale,
        config.base_blend,
        config.max_blend,
    );
    clipped_history.lerp(current, alpha)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1e-5;

    #[test]
    fn halton_edge_cases_and_known_values() {
        assert_eq!(halton(0, 2), 0.0);
        assert_eq!(halton(1, 0), 0.0);
        assert_eq!(halton(1, 1), 0.0);

        // Base 2: 1/2, 1/4, 3/4, 1/8
        assert!((halton(1, 2) - 0.5).abs() < EPS);
        assert!((halton(2, 2) - 0.25).abs() < EPS);
        assert!((halton(3, 2) - 0.75).abs() < EPS);
        assert!((halton(4, 2) - 0.125).abs() < EPS);

        // Base 3: 1/3, 2/3, 1/9, 4/9
        assert!((halton(1, 3) - (1.0 / 3.0)).abs() < EPS);
        assert!((halton(2, 3) - (2.0 / 3.0)).abs() < EPS);
        assert!((halton(3, 3) - (1.0 / 9.0)).abs() < EPS);
        assert!((halton(4, 3) - (4.0 / 9.0)).abs() < EPS);
    }

    #[test]
    fn halton_jitter_stays_within_half_pixel_bounds() {
        let seq = halton_jitter_sequence(16, 1.0);
        assert_eq!(seq.len(), 16);
        for offset in seq {
            assert!(offset.x >= -0.5 && offset.x < 0.5);
            assert!(offset.y >= -0.5 && offset.y < 0.5);
        }

        let scaled = halton_jitter_pixel(1, 2.0);
        assert!((scaled.x - 0.0).abs() < EPS);
        assert!((scaled.y - (2.0 * (1.0 / 3.0 - 0.5))).abs() < EPS);
    }

    #[test]
    fn taa_jitter_cycles_and_resets() {
        let mut jitter = TaaJitter::new(4, 1.0);
        assert_eq!(jitter.sample_count(), 4);
        assert_eq!(jitter.frame_index(), 0);
        assert_eq!(jitter.current_pixel(), Vec2::ZERO);

        let first = jitter.advance();
        assert_eq!(jitter.frame_index(), 1);
        assert_eq!(jitter.previous_pixel(), Vec2::ZERO);
        assert_eq!(jitter.current_pixel(), first);

        let second = jitter.advance();
        assert_eq!(jitter.previous_pixel(), first);
        assert_eq!(jitter.delta_pixel(), second - first);

        let _ = jitter.advance();
        let _ = jitter.advance();

        // Fifth advance wraps back to the first sample.
        let wrapped = jitter.advance();
        assert!((wrapped - first).length() < EPS);

        jitter.reset();
        assert_eq!(jitter.frame_index(), 0);
        assert_eq!(jitter.current_pixel(), Vec2::ZERO);
        assert_eq!(jitter.previous_pixel(), Vec2::ZERO);
    }

    #[test]
    fn taa_jitter_zero_sample_count_clamps_to_one() {
        let mut jitter = TaaJitter::new(0, 1.0);
        assert_eq!(jitter.sample_count(), 1);
        let a = jitter.advance();
        let b = jitter.advance();
        assert!((a - b).length() < EPS);
    }

    #[test]
    fn subpixel_offset_matrix_shifts_perspective_and_ortho() {
        let viewport = Vec2::new(1920.0, 1080.0);
        let offset_px = Vec2::new(0.25, -0.5);
        let expected_ndc = Vec2::new(2.0 * 0.25 / 1920.0, 2.0 * -0.5 / 1080.0);

        let p = Vec3::new(0.3, -0.2, -5.0);

        let persp = Mat4::perspective_rh(60.0_f32.to_radians(), 16.0 / 9.0, 0.1, 100.0);
        let persp_base = persp.project_point3(p);
        let persp_jittered = jitter_projection(persp, offset_px, viewport).project_point3(p);
        assert!((persp_jittered.x - persp_base.x - expected_ndc.x).abs() < 1e-4);
        assert!((persp_jittered.y - persp_base.y - expected_ndc.y).abs() < 1e-4);
        assert!((persp_jittered.z - persp_base.z).abs() < 1e-4);

        let ortho = Mat4::orthographic_rh(-10.0, 10.0, -5.0, 5.0, 0.1, 50.0);
        let ortho_base = ortho.project_point3(p);
        let ortho_jittered = jitter_projection(ortho, offset_px, viewport).project_point3(p);
        assert!((ortho_jittered.x - ortho_base.x - expected_ndc.x).abs() < 1e-4);
        assert!((ortho_jittered.y - ortho_base.y - expected_ndc.y).abs() < 1e-4);
        assert!((ortho_jittered.z - ortho_base.z).abs() < 1e-4);
    }

    #[test]
    fn subpixel_offset_handles_invalid_viewport() {
        let offset = Vec2::new(0.5, 0.5);
        assert_eq!(subpixel_offset_matrix(offset, Vec2::ZERO), Mat4::IDENTITY);
        assert_eq!(
            subpixel_offset_matrix(offset, Vec2::new(-100.0, 100.0)),
            Mat4::IDENTITY
        );
        assert_eq!(
            subpixel_offset_matrix(offset, Vec2::new(f32::NAN, 100.0)),
            Mat4::IDENTITY
        );
        assert_eq!(
            pixel_offset_to_uv(offset, Vec2::new(100.0, f32::INFINITY)),
            Vec2::ZERO
        );
        assert_eq!(
            pixel_offset_to_ndc(offset, Vec2::new(100.0, 0.0)),
            Vec2::ZERO
        );
    }

    #[test]
    fn variance_aabb_empty_and_uniform_neighborhood() {
        let empty = compute_variance_aabb(&[], 1.0);
        assert_eq!(empty.mean, Vec3::ZERO);
        assert_eq!(empty.std_dev, Vec3::ZERO);
        assert_eq!(empty.min, Vec3::ZERO);
        assert_eq!(empty.max, Vec3::ZERO);

        let uniform = [Vec3::new(0.5, 0.25, 0.75); 9];
        let aabb = compute_variance_aabb(&uniform, 1.25);
        assert!((aabb.mean - Vec3::new(0.5, 0.25, 0.75)).length() < EPS);
        assert!(aabb.std_dev.length() < EPS);
        assert!((aabb.min - aabb.max).length() < EPS);

        // Clipping an outlier against a uniform neighborhood snaps to that color.
        let clipped = variance_clip(Vec3::new(10.0, -5.0, 3.0), &uniform, 1.0);
        assert!((clipped - Vec3::new(0.5, 0.25, 0.75)).length() < EPS);
    }

    #[test]
    fn variance_clip_preserves_inside_and_clips_outside() {
        let neighborhood = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 1.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 0.0, 1.0),
        ];
        let inside = Vec3::new(0.5, 0.5, 0.5);
        assert!((variance_clip(inside, &neighborhood, 1.0) - inside).length() < EPS);

        let outside = Vec3::new(5.0, 0.5, 0.5);
        let aabb = compute_variance_aabb(&neighborhood, 1.0);
        let clipped = variance_clip(outside, &neighborhood, 1.0);
        assert!(clipped.x <= aabb.max.x + EPS);
        assert!(clipped.x >= aabb.min.x - EPS);
        assert!((clipped.y - 0.5).abs() < EPS);
        assert!((clipped.z - 0.5).abs() < EPS);

        // Empty neighborhood returns history untouched.
        assert_eq!(variance_clip(outside, &[], 1.0), outside);
    }

    #[test]
    fn clip_to_aabb_handles_partial_degenerate_axis_and_swapped_bounds() {
        let min = Vec3::new(0.0, 1.0, 0.0);
        let max = Vec3::new(2.0, 1.0, 2.0);
        let clipped = clip_to_aabb(Vec3::new(1.5, 5.0, 1.0), max, min);
        assert!((clipped - Vec3::new(1.5, 1.0, 1.0)).length() < EPS);
    }

    #[test]
    fn ycocg_roundtrip_and_variance_clip() {
        let rgb = Vec3::new(0.8, 0.35, 0.15);
        let roundtrip = ycocg_to_rgb(rgb_to_ycocg(rgb));
        assert!((roundtrip - rgb).length() < EPS);

        let neighborhood = [
            Vec3::new(0.2, 0.2, 0.2),
            Vec3::new(0.4, 0.4, 0.4),
            Vec3::new(0.3, 0.25, 0.35),
        ];
        let history = Vec3::new(10.0, 0.3, 0.3);
        let clipped = variance_clip_ycocg(history, &neighborhood, 1.0);
        assert!(clipped.x < history.x);
        assert!(clipped.is_finite());
    }

    #[test]
    fn velocity_rejection_weight_monotonic_and_safe() {
        let w0 = velocity_rejection_weight(Vec2::ZERO, 1.0, 0.1, 0.95);
        let w1 = velocity_rejection_weight(Vec2::new(0.5, 0.0), 1.0, 0.1, 0.95);
        let w2 = velocity_rejection_weight(Vec2::new(3.0, 4.0), 1.0, 0.1, 0.95);
        assert!((w0 - 0.1).abs() < EPS);
        assert!(w1 > w0);
        assert!(w2 > w1);
        assert!(w2 <= 0.95);

        // Non-finite velocity rejects history completely (returns max_blend).
        assert_eq!(
            velocity_rejection_weight(Vec2::new(f32::NAN, 0.0), 1.0, 0.1, 0.95),
            0.95
        );
        assert_eq!(
            velocity_rejection_weight(Vec2::new(f32::INFINITY, 0.0), 1.0, 0.1, 0.95),
            0.95
        );

        // Negative velocity scale behaves like zero.
        assert!(
            (velocity_rejection_weight(Vec2::new(10.0, 0.0), -2.0, 0.1, 0.95) - 0.1).abs() < EPS
        );
    }

    #[test]
    fn history_confidence_and_resolve_sample() {
        let config = TaaConfig::default();
        let current = Vec3::new(0.2, 0.4, 0.6);
        let history = Vec3::new(0.8, 0.8, 0.8);
        let neighborhood = [current, Vec3::new(0.25, 0.45, 0.65)];

        // Off-screen UV yields zero confidence and returns current sample unchanged.
        assert_eq!(
            history_confidence(Vec2::ZERO, Vec2::new(-0.01, 0.5), 1.0, 0.1, 0.95),
            0.0
        );
        assert_eq!(
            resolve_sample(
                current,
                history,
                &neighborhood,
                Vec2::ZERO,
                Vec2::new(1.01, 0.5),
                &config
            ),
            current
        );

        // In-bounds stationary sample keeps most of the clipped history.
        let conf = history_confidence(Vec2::ZERO, Vec2::new(0.5, 0.5), 1.0, 0.1, 0.95);
        assert!((conf - 0.9).abs() < EPS);
        let resolved = resolve_sample(
            current,
            history,
            &neighborhood,
            Vec2::ZERO,
            Vec2::new(0.5, 0.5),
            &config,
        );
        let expected_clipped = variance_clip(history, &neighborhood, config.variance_gamma);
        let expected = expected_clipped.lerp(current, config.base_blend);
        assert!((resolved - expected).length() < EPS);
    }

    #[test]
    fn config_and_jitter_serde_roundtrip() {
        let config = TaaConfig::default();
        let json = serde_json::to_string(&config).unwrap();
        let decoded: TaaConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(config, decoded);

        let mut jitter = TaaJitter::from_config(&config);
        jitter.advance();
        let jitter_json = serde_json::to_string(&jitter).unwrap();
        let jitter_decoded: TaaJitter = serde_json::from_str(&jitter_json).unwrap();
        assert_eq!(jitter, jitter_decoded);
    }
}
