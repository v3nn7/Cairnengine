//! Screen-space ambient occlusion (SSAO) configuration, hemisphere kernel, and noise helpers.

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

const DEFAULT_SAMPLE_COUNT: u32 = 32;
const DEFAULT_RADIUS: f32 = 0.5;
const DEFAULT_BIAS: f32 = 0.025;
const DEFAULT_INTENSITY: f32 = 1.0;
const DEFAULT_NOISE_SIZE: u32 = 4;

const KERNEL_SEED: u64 = 0x51A0_CE32_B79F_1021;
const NOISE_SEED: u64 = 0x9E37_79B9_7F4A_7C15;
const KERNEL_MIN_SCALE: f32 = 0.1;
const KERNEL_MAX_SCALE: f32 = 1.0;
const MIN_DIR_LENGTH_SQ: f32 = 1.0e-6;

/// Configuration parameters for screen-space ambient occlusion (SSAO).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SsaoConfig {
    /// Number of hemisphere kernel samples taken per pixel.
    pub sample_count: u32,
    /// Sampling radius in view-space units.
    pub radius: f32,
    /// Depth bias in view-space units to prevent self-occlusion acne.
    pub bias: f32,
    /// Strength multiplier applied to the computed occlusion factor.
    pub intensity: f32,
    /// Edge length (in pixels) of the square rotation noise texture (`size x size`).
    pub noise_size: u32,
}

impl Default for SsaoConfig {
    fn default() -> Self {
        Self {
            sample_count: DEFAULT_SAMPLE_COUNT,
            radius: DEFAULT_RADIUS,
            bias: DEFAULT_BIAS,
            intensity: DEFAULT_INTENSITY,
            noise_size: DEFAULT_NOISE_SIZE,
        }
    }
}

impl SsaoConfig {
    /// Returns a copy with finite, valid bounds enforced.
    pub fn sanitized(&self) -> Self {
        Self {
            sample_count: self.sample_count.max(1),
            radius: if self.radius.is_finite() {
                self.radius.max(0.0)
            } else {
                DEFAULT_RADIUS
            },
            bias: if self.bias.is_finite() {
                self.bias.max(0.0)
            } else {
                DEFAULT_BIAS
            },
            intensity: if self.intensity.is_finite() {
                self.intensity.max(0.0)
            } else {
                DEFAULT_INTENSITY
            },
            noise_size: self.noise_size.max(1),
        }
    }
}

/// Deterministic SplitMix64 generator for reproducible kernel and noise tables.
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Returns a uniform `f32` in `[0.0, 1.0)`.
    fn next_f32(&mut self) -> f32 {
        let bits = self.next_u64() >> 40;
        (bits as f32) * (1.0 / (1u32 << 24) as f32)
    }

    /// Returns a uniform `f32` in `[-1.0, 1.0)`.
    fn next_signed_f32(&mut self) -> f32 {
        self.next_f32() * 2.0 - 1.0
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Generates a deterministic tangent-space SSAO sample kernel in the `+Z` unit hemisphere.
///
/// Every returned vector satisfies `0.0 < v.length() <= 1.0` and `v.z >= 0.0`.
/// Sample distances follow an accelerating quadratic falloff (`lerp(0.1, 1.0, t * t)`)
/// so more samples are concentrated close to the shading point.
pub fn generate_ssao_kernel(sample_count: u32) -> Vec<Vec3> {
    if sample_count == 0 {
        return Vec::new();
    }

    let mut rng = SplitMix64::new(KERNEL_SEED);
    let mut kernel = Vec::with_capacity(sample_count as usize);

    for i in 0..sample_count {
        let dir = loop {
            let candidate = Vec3::new(rng.next_signed_f32(), rng.next_signed_f32(), rng.next_f32());
            let len_sq = candidate.length_squared();
            if len_sq > MIN_DIR_LENGTH_SQ {
                break candidate / len_sq.sqrt();
            }
        };

        let t = i as f32 / sample_count as f32;
        let scale = lerp(KERNEL_MIN_SCALE, KERNEL_MAX_SCALE, t * t);
        kernel.push(dir * scale);
    }

    kernel
}

/// Generates a deterministic `size * size` grid of unit-length XY-plane rotation vectors
/// `(cos(theta), sin(theta), 0.0)` used to jitter the SSAO hemisphere tangent basis.
pub fn generate_noise_rotation(size: u32) -> Vec<Vec3> {
    let Some(count) = (size as usize).checked_mul(size as usize) else {
        return Vec::new();
    };
    if count == 0 {
        return Vec::new();
    }

    let mut rng = SplitMix64::new(NOISE_SEED);
    let mut rotations = Vec::with_capacity(count);

    for _ in 0..count {
        let angle = rng.next_f32() * TAU;
        rotations.push(Vec3::new(angle.cos(), angle.sin(), 0.0));
    }

    rotations
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid() {
        let cfg = SsaoConfig::default();
        assert!(cfg.sample_count >= 1);
        assert!(cfg.radius > 0.0 && cfg.radius.is_finite());
        assert!(cfg.bias >= 0.0 && cfg.bias.is_finite());
        assert!(cfg.intensity > 0.0 && cfg.intensity.is_finite());
        assert!(cfg.noise_size >= 1);
        assert_eq!(cfg.sanitized(), cfg);
    }

    #[test]
    fn sanitized_config_clamps_invalid_values() {
        let bad = SsaoConfig {
            sample_count: 0,
            radius: f32::NAN,
            bias: -0.5,
            intensity: f32::INFINITY,
            noise_size: 0,
        };
        let fixed = bad.sanitized();
        assert_eq!(fixed.sample_count, 1);
        assert_eq!(fixed.radius, DEFAULT_RADIUS);
        assert_eq!(fixed.bias, 0.0);
        assert_eq!(fixed.intensity, DEFAULT_INTENSITY);
        assert_eq!(fixed.noise_size, 1);
    }

    #[test]
    fn kernel_zero_samples_is_empty() {
        assert!(generate_ssao_kernel(0).is_empty());
    }

    #[test]
    fn kernel_is_deterministic() {
        let a = generate_ssao_kernel(32);
        let b = generate_ssao_kernel(32);
        assert_eq!(a.len(), 32);
        assert_eq!(a, b);
    }

    #[test]
    fn kernel_samples_lie_in_unit_hemisphere() {
        for sample in generate_ssao_kernel(64) {
            assert!(sample.is_finite());
            assert!(sample.z >= 0.0, "expected z >= 0, got {}", sample.z);
            let len = sample.length();
            assert!(
                len > 0.0 && len <= 1.0 + 1.0e-5,
                "expected 0 < len <= 1, got {len}"
            );
        }
    }

    #[test]
    fn kernel_has_accelerating_distance_falloff() {
        let kernel = generate_ssao_kernel(64);
        let lengths: Vec<f32> = kernel.iter().map(|v| v.length()).collect();

        // Distances monotonically increase from KERNEL_MIN_SCALE toward 1.0.
        for pair in lengths.windows(2) {
            assert!(pair[1] >= pair[0] - 1.0e-6);
        }

        // More samples cluster near the origin: first-half mean < 0.5 * second-half mean.
        let mid = lengths.len() / 2;
        let first_half_mean: f32 = lengths[..mid].iter().sum::<f32>() / mid as f32;
        let second_half_mean: f32 =
            lengths[mid..].iter().sum::<f32>() / (lengths.len() - mid) as f32;
        assert!(first_half_mean < second_half_mean * 0.5);

        // Quadratic acceleration: later step sizes exceed earlier step sizes.
        let early_step = lengths[1] - lengths[0];
        let late_step = lengths[lengths.len() - 1] - lengths[lengths.len() - 2];
        assert!(late_step > early_step);
    }

    #[test]
    fn noise_rotation_zero_size_is_empty() {
        assert!(generate_noise_rotation(0).is_empty());
    }

    #[test]
    fn noise_rotation_is_deterministic_and_sized() {
        let a = generate_noise_rotation(4);
        let b = generate_noise_rotation(4);
        assert_eq!(a.len(), 16);
        assert_eq!(a, b);
    }

    #[test]
    fn noise_rotation_vectors_are_unit_xy_plane() {
        for v in generate_noise_rotation(8) {
            assert!(v.is_finite());
            assert_eq!(v.z, 0.0);
            assert!(
                (v.length() - 1.0).abs() < 1.0e-5,
                "expected unit length, got {}",
                v.length()
            );
        }
    }
}
