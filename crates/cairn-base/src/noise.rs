//! Deterministic procedural noise generators (value, Perlin, FBM, ridged multifractal, Worley).
//!
//! All functions are pure, stateless, and deterministic for a given coordinate and `u64` seed,
//! making them safe to call concurrently from any thread without shared mutable state or table
//! allocations. Non-finite inputs (`NaN`, `±inf`) safely return `0.0` (or a zeroed
//! [`WorleySample`]).

use std::f32::consts::{FRAC_1_SQRT_2, SQRT_2};

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Configuration for Fractal Brownian Motion (FBM) layered noise.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FbmConfig {
    /// Number of noise octaves to accumulate. `0` yields `0.0`.
    pub octaves: u32,
    /// Frequency multiplier applied after each octave (typically `2.0`).
    pub lacunarity: f32,
    /// Amplitude multiplier applied after each octave (typically `0.5`).
    pub persistence: f32,
    /// Base sampling frequency.
    pub frequency: f32,
    /// Deterministic seed shared across octaves (each octave mixes in its index).
    pub seed: u64,
}

impl Default for FbmConfig {
    fn default() -> Self {
        Self {
            octaves: 5,
            lacunarity: 2.0,
            persistence: 0.5,
            frequency: 1.0,
            seed: 0,
        }
    }
}

/// Configuration for Musgrave ridged multifractal noise.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RidgedConfig {
    /// Number of noise octaves to accumulate. `0` yields `0.0`.
    pub octaves: u32,
    /// Frequency multiplier applied after each octave (typically `2.0`).
    pub lacunarity: f32,
    /// Weight amplification factor between octaves (typically `2.0`).
    pub gain: f32,
    /// Ridge inversion offset (typically `1.0`).
    pub offset: f32,
    /// Base sampling frequency.
    pub frequency: f32,
    /// Deterministic seed shared across octaves (each octave mixes in its index).
    pub seed: u64,
}

impl Default for RidgedConfig {
    fn default() -> Self {
        Self {
            octaves: 5,
            lacunarity: 2.0,
            gain: 2.0,
            offset: 1.0,
            frequency: 1.0,
            seed: 0,
        }
    }
}

/// Distance metric used by Worley (cellular) noise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum DistanceMetric {
    /// Standard Euclidean (L2) distance.
    #[default]
    Euclidean,
    /// Taxicab / Manhattan (L1) distance.
    Manhattan,
    /// Chessboard / Chebyshev (L∞) distance.
    Chebyshev,
}

/// Output sample from Worley (cellular) noise.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct WorleySample {
    /// Distance from the sample point to the nearest feature point.
    pub f1: f32,
    /// Distance from the sample point to the second-nearest feature point.
    pub f2: f32,
    /// Deterministic hash identifying the cell containing the nearest feature point.
    pub cell_id: u64,
}

impl WorleySample {
    /// Returns the distance difference `f2 - f1`, which approaches `0.0` along cell borders.
    #[inline]
    pub fn edge(&self) -> f32 {
        (self.f2 - self.f1).max(0.0)
    }
}

// ---------------------------------------------------------------------------
// Internal hashing & interpolation helpers
// ---------------------------------------------------------------------------

/// SplitMix64 finalizer for high-avalanche deterministic hashing.
#[inline]
fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[inline]
fn hash_2d(x: i32, y: i32, seed: u64) -> u64 {
    let hx = (x as u32) as u64;
    let hy = (y as u32) as u64;
    let h = seed
        .wrapping_add(hx.wrapping_mul(0x9e37_79b9_7f4a_7c15))
        .wrapping_add(hy.wrapping_mul(0xc2b2_ae3d_27d4_eb4f));
    mix64(h)
}

#[inline]
fn hash_3d(x: i32, y: i32, z: i32, seed: u64) -> u64 {
    let hx = (x as u32) as u64;
    let hy = (y as u32) as u64;
    let hz = (z as u32) as u64;
    let h = seed
        .wrapping_add(hx.wrapping_mul(0x9e37_79b9_7f4a_7c15))
        .wrapping_add(hy.wrapping_mul(0xc2b2_ae3d_27d4_eb4f))
        .wrapping_add(hz.wrapping_mul(0x1656_67b1_9e37_79f9));
    mix64(h)
}

/// Converts a `u64` hash into a uniformly distributed `f32` in `[0.0, 1.0)`.
#[inline]
fn hash_to_unit_f32(h: u64) -> f32 {
    // Use the top 24 bits to match f32 mantissa precision exactly.
    ((h >> 40) as f32) * (1.0 / (1u64 << 24) as f32)
}

/// Ken Perlin's quintic Hermite fade curve: `6t^5 - 15t^4 + 10t^3`.
#[inline]
fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Splits a finite coordinate into its integer floor cell and fractional offset in `[0.0, 1.0)`.
#[inline]
fn floor_frac(v: f32) -> (i32, f32) {
    let f = v.floor();
    (f as i32, v - f)
}

/// Evaluates the dot product of `(dx, dy)` with a deterministic 2D unit gradient.
#[inline]
fn grad_dot_2d(hash: u64, dx: f32, dy: f32) -> f32 {
    match hash & 7 {
        0 => dx,
        1 => -dx,
        2 => dy,
        3 => -dy,
        4 => (dx + dy) * FRAC_1_SQRT_2,
        5 => (-dx + dy) * FRAC_1_SQRT_2,
        6 => (dx - dy) * FRAC_1_SQRT_2,
        _ => (-dx - dy) * FRAC_1_SQRT_2,
    }
}

/// Evaluates the dot product of `(dx, dy, dz)` with one of Perlin's 12 3D edge gradients.
#[inline]
fn grad_dot_3d(hash: u64, dx: f32, dy: f32, dz: f32) -> f32 {
    match hash & 15 {
        0 | 12 => dx + dy,
        1 | 13 => -dx + dy,
        2 => dx - dy,
        3 => -dx - dy,
        4 => dx + dz,
        5 => -dx + dz,
        6 => dx - dz,
        7 => -dx - dz,
        8 => dy + dz,
        9 | 14 => -dy + dz,
        10 => dy - dz,
        _ => -dy - dz,
    }
}

#[inline]
fn distance_2d(dx: f32, dy: f32, metric: DistanceMetric) -> f32 {
    match metric {
        DistanceMetric::Euclidean => (dx * dx + dy * dy).sqrt(),
        DistanceMetric::Manhattan => dx.abs() + dy.abs(),
        DistanceMetric::Chebyshev => dx.abs().max(dy.abs()),
    }
}

#[inline]
fn distance_3d(dx: f32, dy: f32, dz: f32, metric: DistanceMetric) -> f32 {
    match metric {
        DistanceMetric::Euclidean => (dx * dx + dy * dy + dz * dz).sqrt(),
        DistanceMetric::Manhattan => dx.abs() + dy.abs() + dz.abs(),
        DistanceMetric::Chebyshev => dx.abs().max(dy.abs()).max(dz.abs()),
    }
}

// ---------------------------------------------------------------------------
// Value Noise
// ---------------------------------------------------------------------------

/// Deterministic 2D value noise returning a smoothly interpolated value in `[0.0, 1.0]`.
pub fn value_noise_2d(x: f32, y: f32, seed: u64) -> f32 {
    if !x.is_finite() || !y.is_finite() {
        return 0.0;
    }

    let (x0, fx) = floor_frac(x);
    let (y0, fy) = floor_frac(y);
    let x1 = x0.wrapping_add(1);
    let y1 = y0.wrapping_add(1);

    let u = fade(fx);
    let v = fade(fy);

    let c00 = hash_to_unit_f32(hash_2d(x0, y0, seed));
    let c10 = hash_to_unit_f32(hash_2d(x1, y0, seed));
    let c01 = hash_to_unit_f32(hash_2d(x0, y1, seed));
    let c11 = hash_to_unit_f32(hash_2d(x1, y1, seed));

    let nx0 = lerp(c00, c10, u);
    let nx1 = lerp(c01, c11, u);
    lerp(nx0, nx1, v).clamp(0.0, 1.0)
}

/// Deterministic 3D value noise returning a smoothly interpolated value in `[0.0, 1.0]`.
pub fn value_noise_3d(x: f32, y: f32, z: f32, seed: u64) -> f32 {
    if !x.is_finite() || !y.is_finite() || !z.is_finite() {
        return 0.0;
    }

    let (x0, fx) = floor_frac(x);
    let (y0, fy) = floor_frac(y);
    let (z0, fz) = floor_frac(z);
    let x1 = x0.wrapping_add(1);
    let y1 = y0.wrapping_add(1);
    let z1 = z0.wrapping_add(1);

    let u = fade(fx);
    let v = fade(fy);
    let w = fade(fz);

    let c000 = hash_to_unit_f32(hash_3d(x0, y0, z0, seed));
    let c100 = hash_to_unit_f32(hash_3d(x1, y0, z0, seed));
    let c010 = hash_to_unit_f32(hash_3d(x0, y1, z0, seed));
    let c110 = hash_to_unit_f32(hash_3d(x1, y1, z0, seed));
    let c001 = hash_to_unit_f32(hash_3d(x0, y0, z1, seed));
    let c101 = hash_to_unit_f32(hash_3d(x1, y0, z1, seed));
    let c011 = hash_to_unit_f32(hash_3d(x0, y1, z1, seed));
    let c111 = hash_to_unit_f32(hash_3d(x1, y1, z1, seed));

    let x00 = lerp(c000, c100, u);
    let x10 = lerp(c010, c110, u);
    let x01 = lerp(c001, c101, u);
    let x11 = lerp(c011, c111, u);

    let y0_val = lerp(x00, x10, v);
    let y1_val = lerp(x01, x11, v);

    lerp(y0_val, y1_val, w).clamp(0.0, 1.0)
}

// ---------------------------------------------------------------------------
// Perlin Gradient Noise
// ---------------------------------------------------------------------------

/// Deterministic 2D improved Perlin gradient noise returning a value in `[-1.0, 1.0]`.
pub fn perlin_2d(x: f32, y: f32, seed: u64) -> f32 {
    if !x.is_finite() || !y.is_finite() {
        return 0.0;
    }

    let (x0, fx) = floor_frac(x);
    let (y0, fy) = floor_frac(y);
    let x1 = x0.wrapping_add(1);
    let y1 = y0.wrapping_add(1);

    let u = fade(fx);
    let v = fade(fy);

    let n00 = grad_dot_2d(hash_2d(x0, y0, seed), fx, fy);
    let n10 = grad_dot_2d(hash_2d(x1, y0, seed), fx - 1.0, fy);
    let n01 = grad_dot_2d(hash_2d(x0, y1, seed), fx, fy - 1.0);
    let n11 = grad_dot_2d(hash_2d(x1, y1, seed), fx - 1.0, fy - 1.0);

    let nx0 = lerp(n00, n10, u);
    let nx1 = lerp(n01, n11, u);
    // Unit gradients in 2D have a theoretical peak of 1/sqrt(2); scale by sqrt(2) to fill [-1, 1].
    (lerp(nx0, nx1, v) * SQRT_2).clamp(-1.0, 1.0)
}

/// Convenience wrapper for [`perlin_2d`] accepting a [`Vec2`].
#[inline]
pub fn perlin_vec2(p: Vec2, seed: u64) -> f32 {
    perlin_2d(p.x, p.y, seed)
}

/// Deterministic 3D improved Perlin gradient noise returning a value in `[-1.0, 1.0]`.
pub fn perlin_3d(x: f32, y: f32, z: f32, seed: u64) -> f32 {
    if !x.is_finite() || !y.is_finite() || !z.is_finite() {
        return 0.0;
    }

    let (x0, fx) = floor_frac(x);
    let (y0, fy) = floor_frac(y);
    let (z0, fz) = floor_frac(z);
    let x1 = x0.wrapping_add(1);
    let y1 = y0.wrapping_add(1);
    let z1 = z0.wrapping_add(1);

    let u = fade(fx);
    let v = fade(fy);
    let w = fade(fz);

    let n000 = grad_dot_3d(hash_3d(x0, y0, z0, seed), fx, fy, fz);
    let n100 = grad_dot_3d(hash_3d(x1, y0, z0, seed), fx - 1.0, fy, fz);
    let n010 = grad_dot_3d(hash_3d(x0, y1, z0, seed), fx, fy - 1.0, fz);
    let n110 = grad_dot_3d(hash_3d(x1, y1, z0, seed), fx - 1.0, fy - 1.0, fz);
    let n001 = grad_dot_3d(hash_3d(x0, y0, z1, seed), fx, fy, fz - 1.0);
    let n101 = grad_dot_3d(hash_3d(x1, y0, z1, seed), fx - 1.0, fy, fz - 1.0);
    let n011 = grad_dot_3d(hash_3d(x0, y1, z1, seed), fx, fy - 1.0, fz - 1.0);
    let n111 = grad_dot_3d(hash_3d(x1, y1, z1, seed), fx - 1.0, fy - 1.0, fz - 1.0);

    let x00 = lerp(n000, n100, u);
    let x10 = lerp(n010, n110, u);
    let x01 = lerp(n001, n101, u);
    let x11 = lerp(n011, n111, u);

    let y0_val = lerp(x00, x10, v);
    let y1_val = lerp(x01, x11, v);

    lerp(y0_val, y1_val, w).clamp(-1.0, 1.0)
}

/// Convenience wrapper for [`perlin_3d`] accepting a [`Vec3`].
#[inline]
pub fn perlin_vec3(p: Vec3, seed: u64) -> f32 {
    perlin_3d(p.x, p.y, p.z, seed)
}

// ---------------------------------------------------------------------------
// Fractal Brownian Motion (FBM)
// ---------------------------------------------------------------------------

/// 2D Fractal Brownian Motion using Perlin noise, normalized to `[-1.0, 1.0]`.
pub fn fbm_2d(x: f32, y: f32, config: &FbmConfig) -> f32 {
    if !x.is_finite()
        || !y.is_finite()
        || config.octaves == 0
        || !config.frequency.is_finite()
        || !config.lacunarity.is_finite()
        || !config.persistence.is_finite()
    {
        return 0.0;
    }

    let mut sum = 0.0_f32;
    let mut amplitude = 1.0_f32;
    let mut frequency = config.frequency;
    let mut norm = 0.0_f32;

    for octave in 0..config.octaves {
        let octave_seed = mix64(config.seed.wrapping_add(octave as u64));
        sum += perlin_2d(x * frequency, y * frequency, octave_seed) * amplitude;
        norm += amplitude.abs();
        frequency *= config.lacunarity;
        amplitude *= config.persistence;
        if !frequency.is_finite() || !amplitude.is_finite() || norm == 0.0 {
            break;
        }
    }

    if norm <= 0.0 {
        0.0
    } else {
        (sum / norm).clamp(-1.0, 1.0)
    }
}

/// 3D Fractal Brownian Motion using Perlin noise, normalized to `[-1.0, 1.0]`.
pub fn fbm_3d(x: f32, y: f32, z: f32, config: &FbmConfig) -> f32 {
    if !x.is_finite()
        || !y.is_finite()
        || !z.is_finite()
        || config.octaves == 0
        || !config.frequency.is_finite()
        || !config.lacunarity.is_finite()
        || !config.persistence.is_finite()
    {
        return 0.0;
    }

    let mut sum = 0.0_f32;
    let mut amplitude = 1.0_f32;
    let mut frequency = config.frequency;
    let mut norm = 0.0_f32;

    for octave in 0..config.octaves {
        let octave_seed = mix64(config.seed.wrapping_add(octave as u64));
        sum += perlin_3d(x * frequency, y * frequency, z * frequency, octave_seed) * amplitude;
        norm += amplitude.abs();
        frequency *= config.lacunarity;
        amplitude *= config.persistence;
        if !frequency.is_finite() || !amplitude.is_finite() || norm == 0.0 {
            break;
        }
    }

    if norm <= 0.0 {
        0.0
    } else {
        (sum / norm).clamp(-1.0, 1.0)
    }
}

/// 2D Fractal Brownian Motion using value noise, normalized to `[0.0, 1.0]`.
pub fn fbm_value_2d(x: f32, y: f32, config: &FbmConfig) -> f32 {
    if !x.is_finite()
        || !y.is_finite()
        || config.octaves == 0
        || !config.frequency.is_finite()
        || !config.lacunarity.is_finite()
        || !config.persistence.is_finite()
    {
        return 0.0;
    }

    let mut sum = 0.0_f32;
    let mut amplitude = 1.0_f32;
    let mut frequency = config.frequency;
    let mut norm = 0.0_f32;

    for octave in 0..config.octaves {
        let octave_seed = mix64(config.seed.wrapping_add(octave as u64));
        sum += value_noise_2d(x * frequency, y * frequency, octave_seed) * amplitude;
        norm += amplitude.abs();
        frequency *= config.lacunarity;
        amplitude *= config.persistence;
        if !frequency.is_finite() || !amplitude.is_finite() || norm == 0.0 {
            break;
        }
    }

    if norm <= 0.0 {
        0.0
    } else {
        (sum / norm).clamp(0.0, 1.0)
    }
}

/// 3D Fractal Brownian Motion using value noise, normalized to `[0.0, 1.0]`.
pub fn fbm_value_3d(x: f32, y: f32, z: f32, config: &FbmConfig) -> f32 {
    if !x.is_finite()
        || !y.is_finite()
        || !z.is_finite()
        || config.octaves == 0
        || !config.frequency.is_finite()
        || !config.lacunarity.is_finite()
        || !config.persistence.is_finite()
    {
        return 0.0;
    }

    let mut sum = 0.0_f32;
    let mut amplitude = 1.0_f32;
    let mut frequency = config.frequency;
    let mut norm = 0.0_f32;

    for octave in 0..config.octaves {
        let octave_seed = mix64(config.seed.wrapping_add(octave as u64));
        sum += value_noise_3d(x * frequency, y * frequency, z * frequency, octave_seed) * amplitude;
        norm += amplitude.abs();
        frequency *= config.lacunarity;
        amplitude *= config.persistence;
        if !frequency.is_finite() || !amplitude.is_finite() || norm == 0.0 {
            break;
        }
    }

    if norm <= 0.0 {
        0.0
    } else {
        (sum / norm).clamp(0.0, 1.0)
    }
}

// ---------------------------------------------------------------------------
// Ridged Multifractal Noise
// ---------------------------------------------------------------------------

/// 2D Musgrave ridged multifractal noise using Perlin noise.
///
/// With the default `offset = 1.0`, the normalized output lies in `[0.0, 1.0]`, with sharp
/// creases peaking near `1.0` where the underlying Perlin noise crosses zero.
pub fn ridged_multifractal_2d(x: f32, y: f32, config: &RidgedConfig) -> f32 {
    if !x.is_finite()
        || !y.is_finite()
        || config.octaves == 0
        || !config.frequency.is_finite()
        || !config.lacunarity.is_finite()
        || !config.gain.is_finite()
        || !config.offset.is_finite()
        || config.lacunarity <= 0.0
    {
        return 0.0;
    }

    let mut sum = 0.0_f32;
    let mut frequency = config.frequency;
    let mut weight = 1.0_f32;
    let mut amplitude = 1.0_f32;
    let mut norm = 0.0_f32;
    let max_signal = (config.offset * config.offset).max(1.0);

    for octave in 0..config.octaves {
        let octave_seed = mix64(config.seed.wrapping_add(octave as u64));
        let mut signal = config.offset - perlin_2d(x * frequency, y * frequency, octave_seed).abs();
        signal = signal.max(0.0);
        signal *= signal;
        signal *= weight;
        weight = (signal * config.gain).clamp(0.0, 1.0);

        sum += signal * amplitude;
        norm += amplitude * max_signal;

        frequency *= config.lacunarity;
        amplitude /= config.lacunarity;
        if !frequency.is_finite() || !amplitude.is_finite() {
            break;
        }
    }

    if norm <= 0.0 {
        0.0
    } else {
        (sum / norm).clamp(0.0, 1.0)
    }
}

/// 3D Musgrave ridged multifractal noise using Perlin noise.
///
/// With the default `offset = 1.0`, the normalized output lies in `[0.0, 1.0]`.
pub fn ridged_multifractal_3d(x: f32, y: f32, z: f32, config: &RidgedConfig) -> f32 {
    if !x.is_finite()
        || !y.is_finite()
        || !z.is_finite()
        || config.octaves == 0
        || !config.frequency.is_finite()
        || !config.lacunarity.is_finite()
        || !config.gain.is_finite()
        || !config.offset.is_finite()
        || config.lacunarity <= 0.0
    {
        return 0.0;
    }

    let mut sum = 0.0_f32;
    let mut frequency = config.frequency;
    let mut weight = 1.0_f32;
    let mut amplitude = 1.0_f32;
    let mut norm = 0.0_f32;
    let max_signal = (config.offset * config.offset).max(1.0);

    for octave in 0..config.octaves {
        let octave_seed = mix64(config.seed.wrapping_add(octave as u64));
        let mut signal = config.offset
            - perlin_3d(x * frequency, y * frequency, z * frequency, octave_seed).abs();
        signal = signal.max(0.0);
        signal *= signal;
        signal *= weight;
        weight = (signal * config.gain).clamp(0.0, 1.0);

        sum += signal * amplitude;
        norm += amplitude * max_signal;

        frequency *= config.lacunarity;
        amplitude /= config.lacunarity;
        if !frequency.is_finite() || !amplitude.is_finite() {
            break;
        }
    }

    if norm <= 0.0 {
        0.0
    } else {
        (sum / norm).clamp(0.0, 1.0)
    }
}

// ---------------------------------------------------------------------------
// Worley (Cellular) Noise
// ---------------------------------------------------------------------------

/// Deterministic 2D Worley (cellular) noise returning nearest/second-nearest distances and cell ID.
pub fn worley_2d(x: f32, y: f32, seed: u64, metric: DistanceMetric) -> WorleySample {
    if !x.is_finite() || !y.is_finite() {
        return WorleySample::default();
    }

    let (base_x, fx) = floor_frac(x);
    let (base_y, fy) = floor_frac(y);

    let mut f1 = f32::INFINITY;
    let mut f2 = f32::INFINITY;
    let mut cell_id = 0_u64;

    for dy in -1..=1 {
        let cy = base_y.wrapping_add(dy);
        for dx in -1..=1 {
            let cx = base_x.wrapping_add(dx);
            let h = hash_2d(cx, cy, seed);
            let jx = hash_to_unit_f32(h);
            let jy = hash_to_unit_f32(mix64(h));

            let px = (dx as f32) + jx - fx;
            let py = (dy as f32) + jy - fy;
            let dist = distance_2d(px, py, metric);

            if dist < f1 {
                f2 = f1;
                f1 = dist;
                cell_id = h;
            } else if dist < f2 {
                f2 = dist;
            }
        }
    }

    WorleySample { f1, f2, cell_id }
}

/// Deterministic 3D Worley (cellular) noise returning nearest/second-nearest distances and cell ID.
pub fn worley_3d(x: f32, y: f32, z: f32, seed: u64, metric: DistanceMetric) -> WorleySample {
    if !x.is_finite() || !y.is_finite() || !z.is_finite() {
        return WorleySample::default();
    }

    let (base_x, fx) = floor_frac(x);
    let (base_y, fy) = floor_frac(y);
    let (base_z, fz) = floor_frac(z);

    let mut f1 = f32::INFINITY;
    let mut f2 = f32::INFINITY;
    let mut cell_id = 0_u64;

    for dz in -1..=1 {
        let cz = base_z.wrapping_add(dz);
        for dy in -1..=1 {
            let cy = base_y.wrapping_add(dy);
            for dx in -1..=1 {
                let cx = base_x.wrapping_add(dx);
                let h = hash_3d(cx, cy, cz, seed);
                let h2 = mix64(h);
                let h3 = mix64(h2);
                let jx = hash_to_unit_f32(h);
                let jy = hash_to_unit_f32(h2);
                let jz = hash_to_unit_f32(h3);

                let px = (dx as f32) + jx - fx;
                let py = (dy as f32) + jy - fy;
                let pz = (dz as f32) + jz - fz;
                let dist = distance_3d(px, py, pz, metric);

                if dist < f1 {
                    f2 = f1;
                    f1 = dist;
                    cell_id = h;
                } else if dist < f2 {
                    f2 = dist;
                }
            }
        }
    }

    WorleySample { f1, f2, cell_id }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_noise_2d_and_3d_are_deterministic_and_bounded() {
        for iy in -20..=20 {
            for ix in -20..=20 {
                let x = ix as f32 * 0.37;
                let y = iy as f32 * 0.53;
                let v1 = value_noise_2d(x, y, 42);
                let v2 = value_noise_2d(x, y, 42);
                assert_eq!(v1, v2);
                assert!((0.0..=1.0).contains(&v1), "out of range: {v1}");

                let z = (ix + iy) as f32 * 0.19;
                let v3 = value_noise_3d(x, y, z, 42);
                assert_eq!(v3, value_noise_3d(x, y, z, 42));
                assert!((0.0..=1.0).contains(&v3), "out of range: {v3}");
            }
        }

        // Different seeds produce different fields.
        assert_ne!(value_noise_2d(1.25, 3.75, 1), value_noise_2d(1.25, 3.75, 2));
        assert_ne!(
            value_noise_3d(1.25, 3.75, 2.5, 1),
            value_noise_3d(1.25, 3.75, 2.5, 2)
        );
    }

    #[test]
    fn perlin_is_zero_on_integer_lattice_and_bounded() {
        for iy in -5..=5 {
            for ix in -5..=5 {
                let v2 = perlin_2d(ix as f32, iy as f32, 99);
                assert!(
                    v2.abs() < 1e-6,
                    "expected 0 at lattice ({ix},{iy}), got {v2}"
                );

                for iz in -2..=2 {
                    let v3 = perlin_3d(ix as f32, iy as f32, iz as f32, 99);
                    assert!(
                        v3.abs() < 1e-6,
                        "expected 0 at lattice ({ix},{iy},{iz}), got {v3}"
                    );
                }
            }
        }

        let mut min_v = f32::INFINITY;
        let mut max_v = f32::NEG_INFINITY;
        for iy in -40..=40 {
            for ix in -40..=40 {
                let x = ix as f32 * 0.17;
                let y = iy as f32 * 0.23;
                let v = perlin_2d(x, y, 7);
                assert!((-1.0..=1.0).contains(&v), "perlin_2d out of range: {v}");
                min_v = min_v.min(v);
                max_v = max_v.max(v);

                let v3 = perlin_3d(x, y, (ix - iy) as f32 * 0.13, 7);
                assert!((-1.0..=1.0).contains(&v3), "perlin_3d out of range: {v3}");
            }
        }

        assert!(
            min_v < -0.25 && max_v > 0.25,
            "perlin_2d range too narrow: [{min_v}, {max_v}]"
        );
        assert_eq!(
            perlin_vec2(Vec2::new(1.3, -2.7), 11),
            perlin_2d(1.3, -2.7, 11)
        );
        assert_eq!(
            perlin_vec3(Vec3::new(1.3, -2.7, 4.1), 11),
            perlin_3d(1.3, -2.7, 4.1, 11)
        );
    }

    #[test]
    fn fbm_and_ridged_respect_configs_and_zero_octaves() {
        let mut fbm = FbmConfig::default();
        for iy in -10..=10 {
            for ix in -10..=10 {
                let x = ix as f32 * 0.31;
                let y = iy as f32 * 0.29;
                let z = (ix + iy) as f32 * 0.17;
                let v2 = fbm_2d(x, y, &fbm);
                let v3 = fbm_3d(x, y, z, &fbm);
                let vv2 = fbm_value_2d(x, y, &fbm);
                let vv3 = fbm_value_3d(x, y, z, &fbm);
                assert!((-1.0..=1.0).contains(&v2));
                assert!((-1.0..=1.0).contains(&v3));
                assert!((0.0..=1.0).contains(&vv2));
                assert!((0.0..=1.0).contains(&vv3));
            }
        }

        fbm.octaves = 0;
        assert_eq!(fbm_2d(1.2, 3.4, &fbm), 0.0);
        assert_eq!(fbm_3d(1.2, 3.4, 5.6, &fbm), 0.0);
        assert_eq!(fbm_value_2d(1.2, 3.4, &fbm), 0.0);
        assert_eq!(fbm_value_3d(1.2, 3.4, 5.6, &fbm), 0.0);

        let mut ridged = RidgedConfig::default();
        for iy in -10..=10 {
            for ix in -10..=10 {
                let x = ix as f32 * 0.31;
                let y = iy as f32 * 0.29;
                let z = (ix - iy) as f32 * 0.19;
                let r2 = ridged_multifractal_2d(x, y, &ridged);
                let r3 = ridged_multifractal_3d(x, y, z, &ridged);
                assert!((0.0..=1.0).contains(&r2), "r2 out of range: {r2}");
                assert!((0.0..=1.0).contains(&r3), "r3 out of range: {r3}");
            }
        }

        ridged.octaves = 0;
        assert_eq!(ridged_multifractal_2d(1.2, 3.4, &ridged), 0.0);
        assert_eq!(ridged_multifractal_3d(1.2, 3.4, 5.6, &ridged), 0.0);

        ridged.octaves = 4;
        ridged.lacunarity = 0.0;
        assert_eq!(ridged_multifractal_2d(1.2, 3.4, &ridged), 0.0);
    }

    #[test]
    fn worley_2d_and_3d_ordering_metrics_and_determinism() {
        let metrics = [
            DistanceMetric::Euclidean,
            DistanceMetric::Manhattan,
            DistanceMetric::Chebyshev,
        ];

        for metric in metrics {
            for i in -12..=12 {
                let x = i as f32 * 0.43;
                let y = (i as f32 * -0.29) + 0.15;
                let z = i as f32 * 0.21;

                let s2 = worley_2d(x, y, 123, metric);
                assert_eq!(s2, worley_2d(x, y, 123, metric));
                assert!(s2.f1 >= 0.0 && s2.f1.is_finite());
                assert!(s2.f2 >= s2.f1 && s2.f2.is_finite());
                assert!(s2.edge() >= 0.0);

                let s3 = worley_3d(x, y, z, 123, metric);
                assert_eq!(s3, worley_3d(x, y, z, 123, metric));
                assert!(s3.f1 >= 0.0 && s3.f1.is_finite());
                assert!(s3.f2 >= s3.f1 && s3.f2.is_finite());
                assert!(s3.edge() >= 0.0);
            }
        }
    }

    #[test]
    fn non_finite_inputs_return_zero_safely() {
        let fbm = FbmConfig::default();
        let ridged = RidgedConfig::default();

        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(value_noise_2d(bad, 1.0, 0), 0.0);
            assert_eq!(value_noise_3d(1.0, bad, 2.0, 0), 0.0);
            assert_eq!(perlin_2d(1.0, bad, 0), 0.0);
            assert_eq!(perlin_3d(1.0, 2.0, bad, 0), 0.0);
            assert_eq!(fbm_2d(bad, 0.0, &fbm), 0.0);
            assert_eq!(fbm_3d(0.0, bad, 0.0, &fbm), 0.0);
            assert_eq!(ridged_multifractal_2d(bad, 0.0, &ridged), 0.0);
            assert_eq!(ridged_multifractal_3d(0.0, 0.0, bad, &ridged), 0.0);
            assert_eq!(
                worley_2d(bad, 0.0, 0, DistanceMetric::Euclidean),
                WorleySample::default()
            );
            assert_eq!(
                worley_3d(0.0, bad, 0.0, 0, DistanceMetric::Euclidean),
                WorleySample::default()
            );
        }
    }

    #[test]
    fn configs_round_trip_serde_json() {
        let fbm = FbmConfig {
            octaves: 6,
            lacunarity: 2.15,
            persistence: 0.45,
            frequency: 0.08,
            seed: 9001,
        };
        let json = serde_json::to_string(&fbm).unwrap();
        let back: FbmConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(fbm, back);

        let ridged = RidgedConfig {
            octaves: 4,
            lacunarity: 2.0,
            gain: 2.2,
            offset: 1.1,
            frequency: 0.05,
            seed: 77,
        };
        let rjson = serde_json::to_string(&ridged).unwrap();
        let rback: RidgedConfig = serde_json::from_str(&rjson).unwrap();
        assert_eq!(ridged, rback);

        let sample = worley_2d(0.4, 0.6, 5, DistanceMetric::Manhattan);
        let sjson = serde_json::to_string(&sample).unwrap();
        let sback: WorleySample = serde_json::from_str(&sjson).unwrap();
        assert_eq!(sample, sback);
    }

    #[test]
    fn noise_is_continuous_for_small_steps() {
        let a = perlin_2d(1.500, -2.250, 55);
        let b = perlin_2d(1.501, -2.250, 55);
        assert!(
            (a - b).abs() < 0.02,
            "expected continuity, delta = {}",
            (a - b).abs()
        );

        let va = value_noise_2d(1.500, -2.250, 55);
        let vb = value_noise_2d(1.501, -2.250, 55);
        assert!(
            (va - vb).abs() < 0.02,
            "expected continuity, delta = {}",
            (va - vb).abs()
        );
    }
}
