//! Multi-wave Gerstner (trochoidal) ocean surface evaluator.
//!
//! Evaluates displaced world-space positions, analytical unit normals,
//! horizontal Jacobian determinants, and Jacobian-based crest foam factors
//! for an arbitrary stack of directional Gerstner waves.
//!
//! Coordinate convention: right-handed Y-up, rest surface on the XZ plane at
//! `y = base_height`.

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// Standard gravitational acceleration in meters per second squared.
pub const DEFAULT_GRAVITY: f32 = 9.81;

/// Minimum squared vector length treated as non-degenerate.
const EPSILON_SQ: f32 = 1.0e-12;

/// Minimum positive value used for safe division.
const MIN_POSITIVE: f32 = 1.0e-6;

/// Parameters for a single directional Gerstner wave.
///
/// The horizontal displacement amplitude is `steepness * amplitude`, so the
/// dimensionless crest-steepness contribution is `k * amplitude * steepness`
/// where `k = 2π / wavelength`. When the sum of `k * amplitude * steepness`
/// across all waves stays at or below `1.0`, the surface does not fold over
/// itself.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GerstnerWave {
    /// Horizontal propagation direction in the XZ plane (normalized during evaluation).
    pub direction: Vec2,
    /// Wavelength in meters (must be finite and positive to contribute).
    pub wavelength: f32,
    /// Vertical wave amplitude in meters (must be finite and positive to contribute).
    pub amplitude: f32,
    /// Dimensionless Gerstner steepness factor scaling horizontal displacement (`>= 0.0`).
    pub steepness: f32,
    /// Multiplier applied to the deep-water dispersion frequency `sqrt(g * k)`.
    pub speed_scale: f32,
    /// Initial phase offset in radians.
    pub phase_offset: f32,
}

impl GerstnerWave {
    /// Creates a new Gerstner wave with `speed_scale = 1.0` and `phase_offset = 0.0`.
    pub fn new(direction: Vec2, wavelength: f32, amplitude: f32, steepness: f32) -> Self {
        Self {
            direction,
            wavelength,
            amplitude,
            steepness,
            speed_scale: 1.0,
            phase_offset: 0.0,
        }
    }

    /// Returns a copy with the specified dispersion speed multiplier.
    pub fn with_speed_scale(mut self, speed_scale: f32) -> Self {
        self.speed_scale = speed_scale;
        self
    }

    /// Returns a copy with the specified initial phase offset in radians.
    pub fn with_phase_offset(mut self, phase_offset: f32) -> Self {
        self.phase_offset = phase_offset;
        self
    }

    /// Returns the unit horizontal propagation direction, or `None` if zero or non-finite.
    pub fn normalized_direction(&self) -> Option<Vec2> {
        let len_sq = self.direction.length_squared();
        if !len_sq.is_finite() || len_sq <= EPSILON_SQ {
            return None;
        }
        Some(self.direction / len_sq.sqrt())
    }

    /// Returns the wavenumber `k = 2π / wavelength`, or `None` if invalid.
    pub fn wavenumber(&self) -> Option<f32> {
        if !self.wavelength.is_finite() || self.wavelength <= MIN_POSITIVE {
            return None;
        }
        Some(TAU / self.wavelength)
    }

    /// Returns the deep-water angular frequency `ω = speed_scale * sqrt(g * k)`.
    pub fn angular_frequency(&self, gravity: f32) -> Option<f32> {
        let k = self.wavenumber()?;
        if !gravity.is_finite() || !self.speed_scale.is_finite() {
            return None;
        }
        let g = gravity.max(0.0);
        Some(self.speed_scale * (g * k).sqrt())
    }

    /// Returns `true` if this wave has finite, positive direction, wavelength, and amplitude.
    pub fn is_valid(&self) -> bool {
        self.normalized_direction().is_some()
            && self.wavenumber().is_some()
            && self.amplitude.is_finite()
            && self.amplitude > 0.0
    }

    /// Returns the dimensionless crest-steepness contribution `k * amplitude * steepness`.
    ///
    /// Returns `0.0` for invalid waves or negative/non-finite steepness.
    pub fn crest_steepness(&self) -> f32 {
        let Some(k) = self.wavenumber() else {
            return 0.0;
        };
        if !self.amplitude.is_finite() || self.amplitude <= 0.0 {
            return 0.0;
        }
        let q = if self.steepness.is_finite() {
            self.steepness.max(0.0)
        } else {
            0.0
        };
        k * self.amplitude * q
    }
}

/// Controls how horizontal Jacobian compression maps to crest foam intensity.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FoamParams {
    /// Jacobian value below which foam starts to appear (flat water has `J = 1.0`).
    pub threshold: f32,
    /// Exponent shaping the ramp from `threshold` down to `0.0` (`> 0.0`).
    pub sharpness: f32,
    /// Overall foam output multiplier, clamped to `[0.0, 1.0]`.
    pub intensity: f32,
}

impl Default for FoamParams {
    fn default() -> Self {
        Self {
            threshold: 0.55,
            sharpness: 1.5,
            intensity: 1.0,
        }
    }
}

impl FoamParams {
    /// Computes the clamped foam factor in `[0.0, 1.0]` from a horizontal Jacobian determinant.
    pub fn factor_from_jacobian(&self, jacobian: f32) -> f32 {
        if !jacobian.is_finite()
            || !self.threshold.is_finite()
            || self.threshold <= MIN_POSITIVE
            || !self.intensity.is_finite()
            || self.intensity <= 0.0
        {
            return 0.0;
        }
        let raw = ((self.threshold - jacobian) / self.threshold).clamp(0.0, 1.0);
        let sharpness = if self.sharpness.is_finite() {
            self.sharpness.max(MIN_POSITIVE)
        } else {
            1.0
        };
        let shaped = if raw <= 0.0 { 0.0 } else { raw.powf(sharpness) };
        (shaped * self.intensity.clamp(0.0, 1.0)).clamp(0.0, 1.0)
    }
}

/// Result of evaluating a [`WaterSurface`] at a single rest XZ coordinate and time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WaterSample {
    /// Displaced world-space surface position.
    pub position: Vec3,
    /// Displacement offset relative to `(rest_xz.x, base_height, rest_xz.y)`.
    pub displacement: Vec3,
    /// Analytical unit upward surface normal (`+Y` for flat water).
    pub normal: Vec3,
    /// Analytical partial derivative `∂P / ∂x₀`.
    pub tangent: Vec3,
    /// Analytical partial derivative `∂P / ∂z₀`.
    pub bitangent: Vec3,
    /// Determinant of the horizontal displacement Jacobian (`1.0` flat, `< 1.0` compressed).
    pub jacobian: f32,
    /// Crest foam factor derived from Jacobian compression, in `[0.0, 1.0]`.
    pub foam: f32,
}

/// Multi-wave Gerstner ocean surface evaluator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WaterSurface {
    /// Rest height of the water plane on the Y axis in meters.
    pub base_height: f32,
    /// Gravitational acceleration used for deep-water dispersion (`m/s²`).
    pub gravity: f32,
    /// Parameters mapping Jacobian compression to foam intensity.
    pub foam: FoamParams,
    /// Stack of directional Gerstner waves summed during evaluation.
    pub waves: Vec<GerstnerWave>,
}

impl Default for WaterSurface {
    fn default() -> Self {
        Self::calm_ocean(0.0)
    }
}

impl WaterSurface {
    /// Creates a water surface at `base_height` with the given waves and default parameters.
    pub fn new(base_height: f32, waves: Vec<GerstnerWave>) -> Self {
        Self {
            base_height,
            gravity: DEFAULT_GRAVITY,
            foam: FoamParams::default(),
            waves,
        }
    }

    /// Creates a gentle, non-self-intersecting multi-wave ocean preset.
    pub fn calm_ocean(base_height: f32) -> Self {
        let waves = vec![
            GerstnerWave::new(Vec2::new(1.0, 0.25), 24.0, 0.35, 0.5),
            GerstnerWave::new(Vec2::new(0.65, 0.76), 14.0, 0.18, 0.45),
            GerstnerWave::new(Vec2::new(-0.35, 0.94), 8.5, 0.10, 0.4),
            GerstnerWave::new(Vec2::new(0.25, -0.97), 4.2, 0.04, 0.35),
        ];
        Self::new(base_height, waves)
    }

    /// Creates a choppy, multi-wave storm ocean preset with pronounced crest compression and foam.
    pub fn stormy_ocean(base_height: f32) -> Self {
        let waves = vec![
            GerstnerWave::new(Vec2::new(0.95, 0.31), 22.0, 1.15, 0.75),
            GerstnerWave::new(Vec2::new(0.72, -0.69), 13.0, 0.65, 0.75),
            GerstnerWave::new(Vec2::new(0.18, 0.98), 7.5, 0.35, 0.70),
            GerstnerWave::new(Vec2::new(-0.48, 0.88), 4.5, 0.18, 0.65),
        ];
        Self::new(base_height, waves).with_foam(FoamParams {
            threshold: 0.65,
            sharpness: 1.25,
            intensity: 1.0,
        })
    }

    /// Returns a copy using the specified gravitational acceleration.
    pub fn with_gravity(mut self, gravity: f32) -> Self {
        self.gravity = gravity;
        self
    }

    /// Returns a copy using the specified foam parameters.
    pub fn with_foam(mut self, foam: FoamParams) -> Self {
        self.foam = foam;
        self
    }

    /// Scales wave steepnesses uniformly so the total crest steepness does not exceed
    /// `max_total_steepness` (clamped to `>= 0.0`).
    pub fn with_normalized_steepness(mut self, max_total_steepness: f32) -> Self {
        let limit = if max_total_steepness.is_finite() {
            max_total_steepness.max(0.0)
        } else {
            1.0
        };
        let total = self.total_crest_steepness();
        if total > limit && total > MIN_POSITIVE {
            let scale = limit / total;
            for wave in &mut self.waves {
                if wave.steepness.is_finite() && wave.steepness > 0.0 {
                    wave.steepness *= scale;
                }
            }
        }
        self
    }

    /// Returns the summed crest-steepness factor `Σ(k_i * A_i * Q_i)`.
    pub fn total_crest_steepness(&self) -> f32 {
        self.waves
            .iter()
            .filter(|w| w.direction.is_finite() && w.direction.length_squared() > 0.0)
            .map(GerstnerWave::crest_steepness)
            .sum()
    }

    /// Returns `true` if the combined wave steepness exceeds `1.0`, allowing folds/loops.
    pub fn is_self_intersecting(&self) -> bool {
        self.total_crest_steepness() > 1.0
    }

    /// Evaluates the displaced position, unit normal, tangent frame, horizontal Jacobian,
    /// and foam factor at rest surface coordinate `rest_xz` and simulation time `time` (seconds).
    pub fn sample(&self, rest_xz: Vec2, time: f32) -> WaterSample {
        let base_height = if self.base_height.is_finite() {
            self.base_height
        } else {
            0.0
        };
        let t = if time.is_finite() { time } else { 0.0 };

        let mut displacement = Vec3::ZERO;
        let mut tangent = Vec3::X;
        let mut bitangent = Vec3::Z;

        for wave in &self.waves {
            let (Some(dir), Some(k), Some(omega)) = (
                wave.normalized_direction(),
                wave.wavenumber(),
                wave.angular_frequency(self.gravity),
            ) else {
                continue;
            };
            if !wave.amplitude.is_finite() || wave.amplitude <= 0.0 {
                continue;
            }

            let amp = wave.amplitude;
            let q = if wave.steepness.is_finite() {
                wave.steepness.max(0.0)
            } else {
                0.0
            };
            let phase_offset = if wave.phase_offset.is_finite() {
                wave.phase_offset
            } else {
                0.0
            };

            let horiz_amp = q * amp;
            let theta = k * dir.dot(rest_xz) - omega * t + phase_offset;
            let (sin_t, cos_t) = theta.sin_cos();

            displacement.x += dir.x * horiz_amp * cos_t;
            displacement.y += amp * sin_t;
            displacement.z += dir.y * horiz_amp * cos_t;

            let kq_a_sin = k * horiz_amp * sin_t;
            let ka_cos = k * amp * cos_t;

            tangent.x -= dir.x * dir.x * kq_a_sin;
            tangent.y += dir.x * ka_cos;
            tangent.z -= dir.x * dir.y * kq_a_sin;

            bitangent.x -= dir.x * dir.y * kq_a_sin;
            bitangent.y += dir.y * ka_cos;
            bitangent.z -= dir.y * dir.y * kq_a_sin;
        }

        // Right-handed Y-up: bitangent (+Z) × tangent (+X) = +Y.
        let raw_normal = bitangent.cross(tangent);
        let normal_len_sq = raw_normal.length_squared();
        let normal = if normal_len_sq.is_finite() && normal_len_sq > EPSILON_SQ {
            raw_normal / normal_len_sq.sqrt()
        } else {
            Vec3::Y
        };

        let jacobian = tangent.x * bitangent.z - bitangent.x * tangent.z;
        let foam = self.foam.factor_from_jacobian(jacobian);
        let position = Vec3::new(rest_xz.x, base_height, rest_xz.y) + displacement;

        WaterSample {
            position,
            displacement,
            normal,
            tangent,
            bitangent,
            jacobian,
            foam,
        }
    }

    /// Evaluates the surface for a slice of rest XZ coordinates.
    pub fn sample_batch(&self, points: &[Vec2], time: f32) -> Vec<WaterSample> {
        points.iter().map(|&p| self.sample(p, time)).collect()
    }

    /// Estimates the water sample whose *displaced* XZ position matches `world_xz` using
    /// fixed-point iteration. Useful for buoyancy and waterline queries.
    pub fn sample_at_world_xz(&self, world_xz: Vec2, time: f32, iterations: u32) -> WaterSample {
        let mut rest_guess = world_xz;
        let mut sample = self.sample(rest_guess, time);
        for _ in 0..iterations {
            let err = Vec2::new(
                sample.position.x - world_xz.x,
                sample.position.z - world_xz.y,
            );
            if !err.is_finite() || err.length_squared() <= EPSILON_SQ {
                break;
            }
            rest_guess -= err;
            sample = self.sample(rest_guess, time);
        }
        sample
    }

    /// Evaluates a regular grid of `(segments_x + 1) * (segments_z + 1)` samples in row-major
    /// order (`z` outer loop, `x` inner loop). Returns an empty vector if either segment count is `0`.
    pub fn eval_grid(
        &self,
        origin_xz: Vec2,
        size_xz: Vec2,
        segments_x: usize,
        segments_z: usize,
        time: f32,
    ) -> Vec<WaterSample> {
        if segments_x == 0 || segments_z == 0 {
            return Vec::new();
        }
        let cols = segments_x + 1;
        let rows = segments_z + 1;
        let mut out = Vec::with_capacity(cols * rows);
        let inv_x = 1.0 / segments_x as f32;
        let inv_z = 1.0 / segments_z as f32;
        for iz in 0..rows {
            let vz = iz as f32 * inv_z;
            let z = origin_xz.y + vz * size_xz.y;
            for ix in 0..cols {
                let vx = ix as f32 * inv_x;
                let x = origin_xz.x + vx * size_xz.x;
                out.push(self.sample(Vec2::new(x, z), time));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    fn assert_near(actual: f32, expected: f32, tol: f32) {
        assert!(
            (actual - expected).abs() <= tol,
            "expected {expected} ± {tol}, got {actual}"
        );
    }

    #[test]
    fn empty_wave_list_is_flat_plane() {
        let surface = WaterSurface::new(3.5, Vec::new());
        let s = surface.sample(Vec2::new(12.0, -7.0), 4.2);

        assert_eq!(s.position, Vec3::new(12.0, 3.5, -7.0));
        assert_eq!(s.displacement, Vec3::ZERO);
        assert_eq!(s.normal, Vec3::Y);
        assert_eq!(s.tangent, Vec3::X);
        assert_eq!(s.bitangent, Vec3::Z);
        assert_near(s.jacobian, 1.0, 1.0e-6);
        assert_near(s.foam, 0.0, 1.0e-6);
    }

    #[test]
    fn single_wave_crest_trough_and_jacobian() {
        let wave = GerstnerWave::new(Vec2::X, 10.0, 0.5, 0.8);
        let k = TAU / 10.0;
        let surface = WaterSurface::new(2.0, vec![wave]);

        // At crest: theta = PI/2 => sin = 1, cos = 0
        let crest_x = FRAC_PI_2 / k;
        let crest = surface.sample(Vec2::new(crest_x, 0.0), 0.0);
        assert_near(crest.displacement.x, 0.0, 1.0e-5);
        assert_near(crest.displacement.y, 0.5, 1.0e-5);
        assert_near(crest.displacement.z, 0.0, 1.0e-5);
        assert_near(crest.position.y, 2.5, 1.0e-5);
        assert_near(crest.normal.x, 0.0, 1.0e-5);
        assert_near(crest.normal.y, 1.0, 1.0e-5);
        assert_near(crest.jacobian, 1.0 - k * 0.5 * 0.8, 1.0e-5);
        assert!(crest.jacobian < 1.0);

        // At trough: theta = 3*PI/2 => sin = -1, cos = 0
        let trough_x = 3.0 * FRAC_PI_2 / k;
        let trough = surface.sample(Vec2::new(trough_x, 0.0), 0.0);
        assert_near(trough.displacement.y, -0.5, 1.0e-5);
        assert_near(trough.jacobian, 1.0 + k * 0.5 * 0.8, 1.0e-5);
        assert!(trough.jacobian > 1.0);
        assert_near(trough.foam, 0.0, 1.0e-6);
    }

    #[test]
    fn analytical_normal_matches_finite_differences() {
        let surface = WaterSurface::calm_ocean(0.0);
        let eps = 1.0e-3;
        let p = Vec2::new(4.3, -2.7);
        let t = 1.85;

        let s = surface.sample(p, t);
        let px_plus = surface.sample(p + Vec2::new(eps, 0.0), t).position;
        let px_minus = surface.sample(p - Vec2::new(eps, 0.0), t).position;
        let pz_plus = surface.sample(p + Vec2::new(0.0, eps), t).position;
        let pz_minus = surface.sample(p - Vec2::new(0.0, eps), t).position;

        let fd_tangent = (px_plus - px_minus) / (2.0 * eps);
        let fd_bitangent = (pz_plus - pz_minus) / (2.0 * eps);
        let fd_normal = fd_bitangent.cross(fd_tangent).normalize();

        assert_near(s.normal.length(), 1.0, 1.0e-5);
        assert!(
            s.normal.dot(fd_normal) > 0.9999,
            "analytical {:?} vs finite-diff {:?}",
            s.normal,
            fd_normal
        );
        assert!(s.tangent.distance(fd_tangent) < 1.0e-3);
        assert!(s.bitangent.distance(fd_bitangent) < 1.0e-3);
    }

    #[test]
    fn zero_steepness_has_unit_jacobian_and_no_foam() {
        let wave = GerstnerWave::new(Vec2::new(1.0, 1.0), 8.0, 0.75, 0.0);
        let surface = WaterSurface::new(0.0, vec![wave]);

        for i in 0..16 {
            let s = surface.sample(Vec2::new(i as f32 * 0.7, -i as f32 * 0.4), 0.9);
            assert_near(s.displacement.x, 0.0, 1.0e-6);
            assert_near(s.displacement.z, 0.0, 1.0e-6);
            assert_near(s.jacobian, 1.0, 1.0e-5);
            assert_near(s.foam, 0.0, 1.0e-6);
        }
    }

    #[test]
    fn foam_activates_on_compressed_crests_and_stays_clamped() {
        let foam = FoamParams {
            threshold: 0.6,
            sharpness: 1.0,
            intensity: 0.9,
        };
        assert_near(foam.factor_from_jacobian(1.2), 0.0, 1.0e-6);
        assert_near(foam.factor_from_jacobian(0.6), 0.0, 1.0e-6);
        assert_near(foam.factor_from_jacobian(0.3), 0.45, 1.0e-6);
        assert_near(foam.factor_from_jacobian(0.0), 0.9, 1.0e-6);
        assert_near(foam.factor_from_jacobian(-2.0), 0.9, 1.0e-6);

        let storm = WaterSurface::stormy_ocean(0.0);
        let grid = storm.eval_grid(Vec2::ZERO, Vec2::new(24.0, 24.0), 32, 32, 0.0);
        let max_foam = grid.iter().map(|s| s.foam).fold(0.0_f32, f32::max);
        assert!(
            max_foam > 0.2,
            "expected foam on stormy crests, got {max_foam}"
        );
        assert!(grid.iter().all(|s| (0.0..=1.0).contains(&s.foam)));
    }

    #[test]
    fn normalized_steepness_prevents_self_intersection() {
        let waves = vec![
            GerstnerWave::new(Vec2::X, 6.0, 0.8, 0.9),
            GerstnerWave::new(Vec2::Y, 5.0, 0.7, 0.9),
        ];
        let steep = WaterSurface::new(0.0, waves);
        assert!(steep.is_self_intersecting());

        let safe = steep.with_normalized_steepness(0.95);
        assert!(!safe.is_self_intersecting());
        assert!(safe.total_crest_steepness() <= 0.95 + 1.0e-5);
    }

    #[test]
    fn invalid_waves_are_safely_ignored() {
        let waves = vec![
            GerstnerWave::new(Vec2::ZERO, 10.0, 0.5, 0.5),
            GerstnerWave::new(Vec2::X, 0.0, 0.5, 0.5),
            GerstnerWave::new(Vec2::X, -5.0, 0.5, 0.5),
            GerstnerWave::new(Vec2::X, 10.0, 0.0, 0.5),
            GerstnerWave::new(Vec2::new(f32::NAN, 1.0), 10.0, 0.5, 0.5),
            GerstnerWave::new(Vec2::Y, f32::INFINITY, 0.5, 0.5),
            GerstnerWave::new(Vec2::X, 10.0, f32::NAN, 0.5),
        ];
        let surface = WaterSurface::new(1.0, waves);
        let s = surface.sample(Vec2::new(2.0, 3.0), 5.0);

        assert_eq!(s.position, Vec3::new(2.0, 1.0, 3.0));
        assert_eq!(s.normal, Vec3::Y);
        assert_near(s.jacobian, 1.0, 1.0e-6);
        assert_near(s.foam, 0.0, 1.0e-6);
        assert_near(surface.total_crest_steepness(), 0.0, 1.0e-6);
    }

    #[test]
    fn wave_propagates_forward_along_direction_with_time() {
        let wavelength = 12.0;
        let k = TAU / wavelength;
        let wave = GerstnerWave::new(Vec2::X, wavelength, 0.4, 0.5);
        let omega = wave.angular_frequency(DEFAULT_GRAVITY).unwrap();
        let phase_speed = omega / k;
        let surface = WaterSurface::new(0.0, vec![wave]);

        let s0 = surface.sample(Vec2::new(1.5, 0.0), 0.0);
        let dt = 2.0;
        let s1 = surface.sample(Vec2::new(1.5 + phase_speed * dt, 0.0), dt);

        assert_near(s0.displacement.x, s1.displacement.x, 1.0e-4);
        assert_near(s0.displacement.y, s1.displacement.y, 1.0e-4);
        assert_near(s0.jacobian, s1.jacobian, 1.0e-4);
    }

    #[test]
    fn sample_at_world_xz_converges_on_target_xz() {
        let surface = WaterSurface::calm_ocean(0.0);
        let target = Vec2::new(7.5, -4.2);
        let s = surface.sample_at_world_xz(target, 1.25, 8);

        assert_near(s.position.x, target.x, 1.0e-4);
        assert_near(s.position.z, target.y, 1.0e-4);
        assert_near(s.normal.length(), 1.0, 1.0e-5);
    }

    #[test]
    fn eval_grid_dimensions_and_empty_edge_cases() {
        let surface = WaterSurface::calm_ocean(0.0);
        assert!(
            surface
                .eval_grid(Vec2::ZERO, Vec2::splat(10.0), 0, 4, 0.0)
                .is_empty()
        );
        assert!(
            surface
                .eval_grid(Vec2::ZERO, Vec2::splat(10.0), 4, 0, 0.0)
                .is_empty()
        );

        let grid = surface.eval_grid(Vec2::new(-5.0, -5.0), Vec2::new(10.0, 10.0), 4, 3, 0.0);
        assert_eq!(grid.len(), 5 * 4);
        assert!(
            grid.iter()
                .all(|s| s.position.is_finite() && s.normal.is_finite())
        );
    }

    #[test]
    fn batch_matches_individual_samples() {
        let surface = WaterSurface::calm_ocean(1.2);
        let pts = [Vec2::ZERO, Vec2::new(3.0, 4.0), Vec2::new(-8.0, 2.5)];
        let batch = surface.sample_batch(&pts, 0.75);
        assert_eq!(batch.len(), pts.len());
        for (p, b) in pts.iter().zip(batch.iter()) {
            assert_eq!(*b, surface.sample(*p, 0.75));
        }
    }

    #[test]
    fn serde_json_roundtrip() {
        let surface = WaterSurface::stormy_ocean(2.5);
        let json = serde_json::to_string(&surface).expect("serialize water surface");
        let restored: WaterSurface =
            serde_json::from_str(&json).expect("deserialize water surface");
        assert_eq!(surface, restored);

        let sample = surface.sample(Vec2::new(1.0, 2.0), 0.5);
        let sjson = serde_json::to_string(&sample).expect("serialize water sample");
        let srestored: WaterSample =
            serde_json::from_str(&sjson).expect("deserialize water sample");
        assert_eq!(sample, srestored);
    }

    #[test]
    fn degenerate_foam_and_non_finite_time_are_safe() {
        let foam = FoamParams {
            threshold: 0.0,
            sharpness: f32::NAN,
            intensity: 1.0,
        };
        assert_eq!(foam.factor_from_jacobian(0.1), 0.0);
        assert_eq!(foam.factor_from_jacobian(f32::NAN), 0.0);

        let surface = WaterSurface::calm_ocean(f32::NAN).with_foam(foam);
        let s = surface.sample(Vec2::ZERO, f32::NAN);
        assert!(s.position.is_finite());
        assert!(s.normal.is_finite());
        assert_near(s.normal.length(), 1.0, 1.0e-5);
        assert_eq!(s.foam, 0.0);
    }
}
