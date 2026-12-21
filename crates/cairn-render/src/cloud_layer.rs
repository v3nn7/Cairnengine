//! Procedural volumetric cloud layer math.
//!
//! Provides altitude density shaping, deterministic procedural coverage and
//! detail erosion, Beer-Lambert transmittance, the Schneider powder effect,
//! Henyey-Greenstein scattering phase functions, slab intersection, and a
//! lightweight CPU reference raymarcher.

use std::f32::consts::PI;

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Minimum span considered non-degenerate when remapping values.
const REMAP_EPSILON: f32 = 1e-6;

/// Upper bound on Henyey-Greenstein anisotropy magnitude to avoid singularities.
const MAX_ANISOTROPY: f32 = 0.999;

/// Characteristic cloud formation type controlling the altitude density profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CloudType {
    /// Low, flat, layered clouds with a tight vertical band.
    Stratus,
    /// Puffy fair-weather clouds with flat bases and rounded tops.
    #[default]
    Cumulus,
    /// Tall convective anvil clouds spanning most of the layer.
    Cumulonimbus,
    /// High, thin, wispy ice-crystal clouds near the top of the layer.
    Cirrus,
}

impl CloudType {
    /// Evaluates the normalized vertical density gradient in `[0.0, 1.0]` for
    /// a `height_fraction` inside the cloud layer (`0.0` at base, `1.0` at top).
    #[must_use]
    pub fn altitude_profile(self, height_fraction: f32) -> f32 {
        altitude_density_profile(height_fraction, self)
    }
}

/// Configuration parameters for a procedural volumetric cloud layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloudLayerParams {
    /// Bottom altitude of the cloud shell in meters.
    pub base_altitude: f32,
    /// Top altitude of the cloud shell in meters.
    pub top_altitude: f32,
    /// Global sky coverage fraction in `[0.0, 1.0]`.
    pub coverage: f32,
    /// Multiplier applied to shaped cloud density (must be non-negative).
    pub density_multiplier: f32,
    /// Extinction coefficient (`sigma_t`) in inverse meters.
    pub extinction_coeff: f32,
    /// Blend weight for the powder dark-edge effect in `[0.0, 1.0]`.
    pub powder_strength: f32,
    /// Henyey-Greenstein scattering asymmetry factor `g` in `(-1.0, 1.0)`.
    pub scattering_asymmetry: f32,
    /// High-frequency detail erosion strength in `[0.0, 1.0]`.
    pub detail_erosion: f32,
    /// Horizontal world-space period (meters) of the base weather noise.
    pub weather_scale: f32,
    /// Horizontal wind velocity in meters per second.
    pub wind_velocity: Vec2,
    /// Vertical profile preset for the layer.
    pub cloud_type: CloudType,
    /// Planet radius in meters for spherical height fraction queries.
    /// Set to `<= 0.0` to use flat Cartesian `y` altitude.
    pub planet_radius: f32,
}

impl Default for CloudLayerParams {
    fn default() -> Self {
        Self::scattered_cumulus()
    }
}

impl CloudLayerParams {
    /// Fair-weather scattered cumulus layer.
    #[must_use]
    pub fn scattered_cumulus() -> Self {
        Self {
            base_altitude: 1_500.0,
            top_altitude: 4_000.0,
            coverage: 0.5,
            density_multiplier: 0.04,
            extinction_coeff: 0.08,
            powder_strength: 1.0,
            scattering_asymmetry: 0.3,
            detail_erosion: 0.35,
            weather_scale: 10_000.0,
            wind_velocity: Vec2::new(8.0, 3.0),
            cloud_type: CloudType::Cumulus,
            planet_radius: 6_371_000.0,
        }
    }

    /// Dense low-altitude overcast stratus deck.
    #[must_use]
    pub fn overcast() -> Self {
        Self {
            base_altitude: 800.0,
            top_altitude: 2_200.0,
            coverage: 0.85,
            density_multiplier: 0.06,
            extinction_coeff: 0.1,
            powder_strength: 0.6,
            scattering_asymmetry: 0.25,
            detail_erosion: 0.2,
            weather_scale: 14_000.0,
            wind_velocity: Vec2::new(5.0, 2.0),
            cloud_type: CloudType::Stratus,
            planet_radius: 6_371_000.0,
        }
    }

    /// Tall convective storm deck.
    #[must_use]
    pub fn storm_deck() -> Self {
        Self {
            base_altitude: 1_000.0,
            top_altitude: 9_000.0,
            coverage: 0.75,
            density_multiplier: 0.08,
            extinction_coeff: 0.12,
            powder_strength: 1.0,
            scattering_asymmetry: 0.4,
            detail_erosion: 0.45,
            weather_scale: 12_000.0,
            wind_velocity: Vec2::new(18.0, 6.0),
            cloud_type: CloudType::Cumulonimbus,
            planet_radius: 6_371_000.0,
        }
    }

    /// High-altitude wispy cirrus layer.
    #[must_use]
    pub fn high_cirrus() -> Self {
        Self {
            base_altitude: 6_500.0,
            top_altitude: 9_500.0,
            coverage: 0.4,
            density_multiplier: 0.015,
            extinction_coeff: 0.04,
            powder_strength: 0.35,
            scattering_asymmetry: 0.55,
            detail_erosion: 0.5,
            weather_scale: 20_000.0,
            wind_velocity: Vec2::new(25.0, 8.0),
            cloud_type: CloudType::Cirrus,
            planet_radius: 6_371_000.0,
        }
    }

    /// Vertical thickness of the cloud layer in meters (`>= 0.0`).
    #[must_use]
    pub fn thickness(&self) -> f32 {
        (self.top_altitude - self.base_altitude).max(0.0)
    }

    /// Returns a copy with all scalar parameters clamped to safe, finite ranges.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let base = if self.base_altitude.is_finite() {
            self.base_altitude
        } else {
            0.0
        };
        let top = if self.top_altitude.is_finite() {
            self.top_altitude.max(base)
        } else {
            base
        };
        Self {
            base_altitude: base,
            top_altitude: top,
            coverage: finite_or(self.coverage, 0.0).clamp(0.0, 1.0),
            density_multiplier: finite_or(self.density_multiplier, 0.0).max(0.0),
            extinction_coeff: finite_or(self.extinction_coeff, 0.0).max(0.0),
            powder_strength: finite_or(self.powder_strength, 0.0).clamp(0.0, 1.0),
            scattering_asymmetry: finite_or(self.scattering_asymmetry, 0.0)
                .clamp(-MAX_ANISOTROPY, MAX_ANISOTROPY),
            detail_erosion: finite_or(self.detail_erosion, 0.0).clamp(0.0, 1.0),
            weather_scale: finite_or(self.weather_scale, 1.0).max(1.0),
            wind_velocity: Vec2::new(
                finite_or(self.wind_velocity.x, 0.0),
                finite_or(self.wind_velocity.y, 0.0),
            ),
            cloud_type: self.cloud_type,
            planet_radius: finite_or(self.planet_radius, 0.0).max(0.0),
        }
    }

    /// Returns `true` if all parameters are finite and within valid physical bounds.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.base_altitude.is_finite()
            && self.top_altitude.is_finite()
            && self.top_altitude > self.base_altitude
            && (0.0..=1.0).contains(&self.coverage)
            && self.density_multiplier.is_finite()
            && self.density_multiplier >= 0.0
            && self.extinction_coeff.is_finite()
            && self.extinction_coeff >= 0.0
            && (0.0..=1.0).contains(&self.powder_strength)
            && self.scattering_asymmetry.is_finite()
            && self.scattering_asymmetry.abs() < 1.0
            && (0.0..=1.0).contains(&self.detail_erosion)
            && self.weather_scale.is_finite()
            && self.weather_scale > 0.0
            && self.wind_velocity.is_finite()
            && self.planet_radius.is_finite()
            && self.planet_radius >= 0.0
    }

    /// Computes normalized height fraction in `[0.0, 1.0]` for a scalar altitude.
    /// Returns `0.0` if the layer has zero thickness or `altitude` is non-finite.
    #[must_use]
    pub fn height_fraction(&self, altitude: f32) -> f32 {
        let thickness = self.thickness();
        if thickness <= REMAP_EPSILON || !altitude.is_finite() {
            return 0.0;
        }
        ((altitude - self.base_altitude) / thickness).clamp(0.0, 1.0)
    }

    /// Computes normalized height fraction in `[0.0, 1.0]` for a world-space position.
    ///
    /// When `planet_radius > 0.0`, altitude is measured radially from a planet
    /// centered at `(0.0, -planet_radius, 0.0)`. Otherwise, `world_pos.y` is used directly.
    #[must_use]
    pub fn height_fraction_world(&self, world_pos: Vec3) -> f32 {
        let altitude = if self.planet_radius > 0.0 {
            let center = Vec3::new(0.0, -self.planet_radius, 0.0);
            (world_pos - center).length() - self.planet_radius
        } else {
            world_pos.y
        };
        self.height_fraction(altitude)
    }
}

/// Ray intersection interval against a cloud slab in meters along the ray.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CloudLayerHit {
    /// Entry distance (`>= 0.0`).
    pub t_enter: f32,
    /// Exit distance (`>= t_enter`).
    pub t_exit: f32,
}

impl CloudLayerHit {
    /// Length of the ray segment inside the cloud slab.
    #[must_use]
    pub fn length(self) -> f32 {
        (self.t_exit - self.t_enter).max(0.0)
    }
}

/// Result of a CPU reference volumetric cloud raymarch.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CloudMarchResult {
    /// Remaining light transmittance through the cloud layer in `[0.0, 1.0]`.
    pub transmittance: f32,
    /// Accumulated single-scattered radiance (unit sun irradiance, `>= 0.0`).
    pub in_scattered: f32,
    /// Total integrated optical depth (`>= 0.0`).
    pub optical_depth: f32,
    /// Number of primary ray steps evaluated.
    pub sample_count: usize,
}

/// Linearly remaps `value` from `[orig_min, orig_max]` to `[target_min, target_max]`.
///
/// Returns `target_min` if the source range is degenerate.
#[must_use]
pub fn remap(value: f32, orig_min: f32, orig_max: f32, target_min: f32, target_max: f32) -> f32 {
    let span = orig_max - orig_min;
    if span.abs() < REMAP_EPSILON {
        return target_min;
    }
    target_min + ((value - orig_min) / span) * (target_max - target_min)
}

/// Linearly remaps `value` and clamps the result to the `[target_min, target_max]` interval.
#[must_use]
pub fn remap_clamped(
    value: f32,
    orig_min: f32,
    orig_max: f32,
    target_min: f32,
    target_max: f32,
) -> f32 {
    let (lo, hi) = if target_min <= target_max {
        (target_min, target_max)
    } else {
        (target_max, target_min)
    };
    remap(value, orig_min, orig_max, target_min, target_max).clamp(lo, hi)
}

/// Evaluates the altitude density shaping curve in `[0.0, 1.0]` for a cloud type.
///
/// Inputs outside `[0.0, 1.0]` or non-finite values yield `0.0`.
#[must_use]
pub fn altitude_density_profile(height_fraction: f32, cloud_type: CloudType) -> f32 {
    if !height_fraction.is_finite() || !(0.0..=1.0).contains(&height_fraction) {
        return 0.0;
    }
    let h = height_fraction;
    let (b0, b1, t0, t1) = match cloud_type {
        CloudType::Stratus => (0.0, 0.1, 0.2, 0.35),
        CloudType::Cumulus => (0.0, 0.15, 0.65, 0.95),
        CloudType::Cumulonimbus => (0.0, 0.08, 0.8, 1.0),
        CloudType::Cirrus => (0.55, 0.72, 0.85, 0.98),
    };
    let bottom = remap_clamped(h, b0, b1, 0.0, 1.0);
    let top = remap_clamped(h, t0, t1, 1.0, 0.0);
    (bottom * top).clamp(0.0, 1.0)
}

/// Continuously blends the altitude density profile across cloud types:
/// - `0.0` → [`CloudType::Stratus`]
/// - `0.5` → [`CloudType::Cumulus`]
/// - `1.0` → [`CloudType::Cumulonimbus`]
#[must_use]
pub fn blended_altitude_profile(height_fraction: f32, type_blend: f32) -> f32 {
    let t = finite_or(type_blend, 0.0).clamp(0.0, 1.0);
    if t <= 0.5 {
        let w = t * 2.0;
        let a = altitude_density_profile(height_fraction, CloudType::Stratus);
        let b = altitude_density_profile(height_fraction, CloudType::Cumulus);
        a + (b - a) * w
    } else {
        let w = (t - 0.5) * 2.0;
        let a = altitude_density_profile(height_fraction, CloudType::Cumulus);
        let b = altitude_density_profile(height_fraction, CloudType::Cumulonimbus);
        a + (b - a) * w
    }
}

/// Beer-Lambert transmittance `exp(-optical_depth)` in `(0.0, 1.0]`.
///
/// Negative optical depths are clamped to `0.0`.
#[must_use]
pub fn beer_lambert(optical_depth: f32) -> f32 {
    if !optical_depth.is_finite() {
        return if optical_depth.is_sign_positive() {
            0.0
        } else {
            1.0
        };
    }
    (-optical_depth.max(0.0)).exp()
}

/// Schneider powder effect factor `1.0 - exp(-2.0 * optical_depth)` in `[0.0, 1.0]`.
///
/// Darkens thin forward-facing cloud edges to approximate multiple-scattering
/// silver-lining contrast.
#[must_use]
pub fn powder_effect(optical_depth: f32) -> f32 {
    if !optical_depth.is_finite() {
        return if optical_depth.is_sign_positive() {
            1.0
        } else {
            0.0
        };
    }
    (1.0 - (-2.0 * optical_depth.max(0.0)).exp()).clamp(0.0, 1.0)
}

/// Combined Beer-Lambert and powder attenuation.
///
/// `powder_strength` blends smoothly from pure Beer-Lambert (`0.0`) to full
/// `beer_lambert(d) * powder_effect(d)` (`1.0`).
#[must_use]
pub fn beer_powder(optical_depth: f32, powder_strength: f32) -> f32 {
    let beer = beer_lambert(optical_depth);
    let strength = finite_or(powder_strength, 0.0).clamp(0.0, 1.0);
    let powder = powder_effect(optical_depth);
    beer * (1.0 - strength + strength * powder)
}

/// Transmittance across a single homogeneous step.
#[must_use]
pub fn step_transmittance(density: f32, step_length: f32, extinction_coeff: f32) -> f32 {
    let tau = density.max(0.0) * step_length.max(0.0) * extinction_coeff.max(0.0);
    beer_lambert(tau)
}

/// Henyey-Greenstein phase function normalized over the unit sphere.
///
/// `cos_theta` is `dot(view_dir, light_dir)` clamped to `[-1.0, 1.0]`.
/// `g` is the asymmetry factor clamped to `(-0.999, 0.999)`.
#[must_use]
pub fn henyey_greenstein(cos_theta: f32, g: f32) -> f32 {
    let ct = finite_or(cos_theta, 0.0).clamp(-1.0, 1.0);
    let g = finite_or(g, 0.0).clamp(-MAX_ANISOTROPY, MAX_ANISOTROPY);
    let g2 = g * g;
    let denom = (1.0 + g2 - 2.0 * g * ct).max(REMAP_EPSILON);
    (1.0 - g2) / (4.0 * PI * denom * denom.sqrt())
}

/// Dual-lobe Henyey-Greenstein phase function blending forward and backward lobes.
#[must_use]
pub fn dual_lobe_phase(cos_theta: f32, forward_g: f32, back_g: f32, blend: f32) -> f32 {
    let w = finite_or(blend, 0.5).clamp(0.0, 1.0);
    let fwd = henyey_greenstein(cos_theta, forward_g);
    let bck = henyey_greenstein(cos_theta, back_g);
    bck + (fwd - bck) * w
}

/// Procedural horizontal cloud coverage in `[0.0, 1.0]` at world `xz` and `time_sec`.
///
/// Guarantees `0.0` when `coverage <= 0.0` and `1.0` when `coverage >= 1.0`.
#[must_use]
pub fn procedural_coverage(xz: Vec2, params: &CloudLayerParams, time_sec: f32) -> f32 {
    let cov = finite_or(params.coverage, 0.0).clamp(0.0, 1.0);
    if cov <= 0.0 {
        return 0.0;
    }
    if cov >= 1.0 {
        return 1.0;
    }
    let scale = finite_or(params.weather_scale, 1.0).max(1.0);
    let t = finite_or(time_sec, 0.0);
    let drifted = (xz - params.wind_velocity * t) / scale;
    let base_noise = fbm2(drifted, 4);
    remap_clamped(base_noise, 1.0 - cov, 1.0, 0.0, 1.0)
}

/// Samples shaped volumetric cloud density (`>= 0.0`) at `world_pos` and `time_sec`.
#[must_use]
pub fn sample_cloud_density(world_pos: Vec3, params: &CloudLayerParams, time_sec: f32) -> f32 {
    if params.coverage <= 0.0 || params.density_multiplier <= 0.0 || params.thickness() <= 0.0 {
        return 0.0;
    }
    let altitude = if params.planet_radius > 0.0 {
        let center = Vec3::new(0.0, -params.planet_radius, 0.0);
        (world_pos - center).length() - params.planet_radius
    } else {
        world_pos.y
    };
    if !altitude.is_finite() || altitude < params.base_altitude || altitude > params.top_altitude {
        return 0.0;
    }

    let h = params.height_fraction(altitude);
    let profile = altitude_density_profile(h, params.cloud_type);
    if profile <= 0.0 {
        return 0.0;
    }

    let cov = procedural_coverage(Vec2::new(world_pos.x, world_pos.z), params, time_sec);
    if cov <= 0.0 {
        return 0.0;
    }

    let base_shape = cov * profile;
    let erosion = finite_or(params.detail_erosion, 0.0).clamp(0.0, 1.0);
    let shaped = if erosion > 0.0 {
        let scale = finite_or(params.weather_scale, 1.0).max(1.0);
        let t = finite_or(time_sec, 0.0);
        let detail_pos = Vec3::new(
            (world_pos.x - params.wind_velocity.x * t) / (scale * 0.25),
            world_pos.y / params.thickness().max(1.0),
            (world_pos.z - params.wind_velocity.y * t) / (scale * 0.25),
        );
        let detail = fbm3(detail_pos, 3) * erosion;
        remap_clamped(base_shape, detail, 1.0, 0.0, 1.0)
    } else {
        base_shape
    };

    (shaped * params.density_multiplier.max(0.0)).max(0.0)
}

/// Intersects a ray against the flat horizontal cloud slab `[base_altitude, top_altitude]`.
///
/// Returns `None` if the layer has zero thickness, the direction is invalid, or
/// the ray misses the slab in front of the origin.
#[must_use]
pub fn intersect_cloud_slab(
    ray_origin: Vec3,
    ray_dir: Vec3,
    params: &CloudLayerParams,
) -> Option<CloudLayerHit> {
    if params.thickness() <= REMAP_EPSILON || !ray_origin.is_finite() || !ray_dir.is_finite() {
        return None;
    }
    let dir_len = ray_dir.length();
    if dir_len <= REMAP_EPSILON {
        return None;
    }
    let dir = ray_dir / dir_len;

    if dir.y.abs() <= REMAP_EPSILON {
        return None;
    }

    let t0 = (params.base_altitude - ray_origin.y) / dir.y;
    let t1 = (params.top_altitude - ray_origin.y) / dir.y;
    let t_min = t0.min(t1).max(0.0);
    let t_max = t0.max(t1);

    if t_max <= t_min {
        return None;
    }

    Some(CloudLayerHit {
        t_enter: t_min,
        t_exit: t_max,
    })
}

/// Performs a lightweight CPU reference raymarch through a flat cloud slab.
///
/// Uses midpoint sampling along the primary ray, Beer-Lambert transmittance,
/// a short secondary march toward `sun_dir` attenuated by [`beer_powder`], and
/// the [`henyey_greenstein`] phase function.
#[must_use]
pub fn march_cloud_ray(
    ray_origin: Vec3,
    ray_dir: Vec3,
    sun_dir: Vec3,
    params: &CloudLayerParams,
    time_sec: f32,
    steps: usize,
    light_steps: usize,
) -> CloudMarchResult {
    if steps == 0 || params.coverage <= 0.0 || params.density_multiplier <= 0.0 {
        return CloudMarchResult {
            transmittance: 1.0,
            in_scattered: 0.0,
            optical_depth: 0.0,
            sample_count: 0,
        };
    }

    // Use flat slab intersection for the CPU reference marcher.
    let mut flat_params = params.sanitized();
    flat_params.planet_radius = 0.0;

    let Some(hit) = intersect_cloud_slab(ray_origin, ray_dir, &flat_params) else {
        return CloudMarchResult {
            transmittance: 1.0,
            in_scattered: 0.0,
            optical_depth: 0.0,
            sample_count: 0,
        };
    };

    let dir = ray_dir.normalize();
    let sun = if sun_dir.length_squared() > REMAP_EPSILON {
        sun_dir.normalize()
    } else {
        Vec3::Y
    };

    let step_len = hit.length() / steps as f32;
    let phase = henyey_greenstein(dir.dot(sun), flat_params.scattering_asymmetry);
    let sigma_t = flat_params.extinction_coeff;

    let mut transmittance = 1.0_f32;
    let mut in_scattered = 0.0_f32;
    let mut total_tau = 0.0_f32;

    for i in 0..steps {
        let t = hit.t_enter + (i as f32 + 0.5) * step_len;
        let pos = ray_origin + dir * t;
        let density = sample_cloud_density(pos, &flat_params, time_sec);
        if density <= 0.0 {
            continue;
        }

        let step_tau = density * step_len * sigma_t;
        total_tau += step_tau;

        let light_tau = march_light_optical_depth(pos, sun, &flat_params, time_sec, light_steps);
        let light_atten = beer_powder(light_tau, flat_params.powder_strength);
        let step_trans = beer_lambert(step_tau);

        // Energy-conserving scattering integral over the homogeneous step.
        in_scattered += transmittance * light_atten * phase * (1.0 - step_trans);
        transmittance *= step_trans;

        if transmittance < 1e-4 {
            transmittance = 0.0;
            break;
        }
    }

    CloudMarchResult {
        transmittance: transmittance.clamp(0.0, 1.0),
        in_scattered: in_scattered.max(0.0),
        optical_depth: total_tau.max(0.0),
        sample_count: steps,
    }
}

fn march_light_optical_depth(
    origin: Vec3,
    sun_dir: Vec3,
    params: &CloudLayerParams,
    time_sec: f32,
    light_steps: usize,
) -> f32 {
    if light_steps == 0 {
        return 0.0;
    }
    let Some(hit) = intersect_cloud_slab(origin, sun_dir, params) else {
        return 0.0;
    };
    let step_len = hit.length() / light_steps as f32;
    let mut tau = 0.0_f32;
    for i in 0..light_steps {
        let t = hit.t_enter + (i as f32 + 0.5) * step_len;
        let pos = origin + sun_dir * t;
        let density = sample_cloud_density(pos, params, time_sec);
        tau += density * step_len * params.extinction_coeff;
    }
    tau
}

#[inline]
fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

#[inline]
fn smoothstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn hash2(x: i32, y: i32) -> f32 {
    let mut n = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263));
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    n ^= n >> 16;
    (n as f32) / (u32::MAX as f32)
}

fn hash3(x: i32, y: i32, z: i32) -> f32 {
    let mut n = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263))
        .wrapping_add((z as u32).wrapping_mul(2_147_483_647));
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    n ^= n >> 16;
    (n as f32) / (u32::MAX as f32)
}

fn value_noise2(p: Vec2) -> f32 {
    let ix = p.x.floor() as i32;
    let iy = p.y.floor() as i32;
    let fx = smoothstep(p.x - p.x.floor());
    let fy = smoothstep(p.y - p.y.floor());

    let a = hash2(ix, iy);
    let b = hash2(ix + 1, iy);
    let c = hash2(ix, iy + 1);
    let d = hash2(ix + 1, iy + 1);

    lerp(lerp(a, b, fx), lerp(c, d, fx), fy)
}

fn value_noise3(p: Vec3) -> f32 {
    let ix = p.x.floor() as i32;
    let iy = p.y.floor() as i32;
    let iz = p.z.floor() as i32;
    let fx = smoothstep(p.x - p.x.floor());
    let fy = smoothstep(p.y - p.y.floor());
    let fz = smoothstep(p.z - p.z.floor());

    let n000 = hash3(ix, iy, iz);
    let n100 = hash3(ix + 1, iy, iz);
    let n010 = hash3(ix, iy + 1, iz);
    let n110 = hash3(ix + 1, iy + 1, iz);
    let n001 = hash3(ix, iy, iz + 1);
    let n101 = hash3(ix + 1, iy, iz + 1);
    let n011 = hash3(ix, iy + 1, iz + 1);
    let n111 = hash3(ix + 1, iy + 1, iz + 1);

    let nx00 = lerp(n000, n100, fx);
    let nx10 = lerp(n010, n110, fx);
    let nx01 = lerp(n001, n101, fx);
    let nx11 = lerp(n011, n111, fx);

    let nxy0 = lerp(nx00, nx10, fy);
    let nxy1 = lerp(nx01, nx11, fy);

    lerp(nxy0, nxy1, fz)
}

fn fbm2(mut p: Vec2, octaves: usize) -> f32 {
    let mut sum = 0.0_f32;
    let mut amp = 0.5_f32;
    let mut norm = 0.0_f32;
    for _ in 0..octaves {
        sum += amp * value_noise2(p);
        norm += amp;
        p *= 2.02;
        amp *= 0.5;
    }
    if norm > 0.0 { sum / norm } else { 0.0 }
}

fn fbm3(mut p: Vec3, octaves: usize) -> f32 {
    let mut sum = 0.0_f32;
    let mut amp = 0.5_f32;
    let mut norm = 0.0_f32;
    for _ in 0..octaves {
        sum += amp * value_noise3(p);
        norm += amp;
        p *= 2.03;
        amp *= 0.5;
    }
    if norm > 0.0 { sum / norm } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn remap_handles_normal_and_degenerate_ranges() {
        assert!(approx_eq(remap(5.0, 0.0, 10.0, 0.0, 1.0), 0.5, 1e-6));
        assert!(approx_eq(remap(5.0, 3.0, 3.0, 7.0, 9.0), 7.0, 1e-6));
        assert!(approx_eq(
            remap_clamped(15.0, 0.0, 10.0, 0.0, 1.0),
            1.0,
            1e-6
        ));
        assert!(approx_eq(
            remap_clamped(-5.0, 0.0, 10.0, 0.0, 1.0),
            0.0,
            1e-6
        ));
        assert!(approx_eq(
            remap_clamped(-5.0, 0.0, 10.0, 1.0, 0.0),
            1.0,
            1e-6
        ));
    }

    #[test]
    fn altitude_profiles_vanish_outside_bounds_and_peak_inside() {
        for ty in [
            CloudType::Stratus,
            CloudType::Cumulus,
            CloudType::Cumulonimbus,
            CloudType::Cirrus,
        ] {
            assert_eq!(ty.altitude_profile(-0.1), 0.0);
            assert_eq!(ty.altitude_profile(1.1), 0.0);
            assert_eq!(ty.altitude_profile(f32::NAN), 0.0);

            let max_val = (0..=100)
                .map(|i| ty.altitude_profile(i as f32 / 100.0))
                .fold(0.0_f32, f32::max);
            assert!(max_val > 0.9, "profile for {ty:?} should reach near 1.0");
        }

        // Cirrus sits high in the layer, stratus sits low.
        assert_eq!(CloudType::Cirrus.altitude_profile(0.2), 0.0);
        assert!(CloudType::Stratus.altitude_profile(0.15) > 0.9);
        assert_eq!(CloudType::Stratus.altitude_profile(0.8), 0.0);
    }

    #[test]
    fn blended_altitude_profile_interpolates_endpoints() {
        let h = 0.25;
        assert!(approx_eq(
            blended_altitude_profile(h, 0.0),
            altitude_density_profile(h, CloudType::Stratus),
            1e-6
        ));
        assert!(approx_eq(
            blended_altitude_profile(h, 0.5),
            altitude_density_profile(h, CloudType::Cumulus),
            1e-6
        ));
        assert!(approx_eq(
            blended_altitude_profile(h, 1.0),
            altitude_density_profile(h, CloudType::Cumulonimbus),
            1e-6
        ));
    }

    #[test]
    fn beer_lambert_properties() {
        assert!(approx_eq(beer_lambert(0.0), 1.0, 1e-6));
        assert!(approx_eq(beer_lambert(-5.0), 1.0, 1e-6));
        assert_eq!(beer_lambert(f32::INFINITY), 0.0);
        assert_eq!(beer_lambert(f32::NEG_INFINITY), 1.0);

        let t1 = beer_lambert(1.0);
        let t2 = beer_lambert(2.0);
        assert!(approx_eq(t1, (-1.0_f32).exp(), 1e-6));
        assert!(approx_eq(t2, t1 * t1, 1e-6)); // Multiplicativity of Beer-Lambert
        assert!(t2 < t1 && t1 < 1.0);
    }

    #[test]
    fn powder_effect_and_combined_beer_powder() {
        assert!(approx_eq(powder_effect(0.0), 0.0, 1e-6));
        assert!(approx_eq(powder_effect(-1.0), 0.0, 1e-6));
        assert!(approx_eq(powder_effect(f32::INFINITY), 1.0, 1e-6));
        assert!(powder_effect(0.5) > 0.0 && powder_effect(0.5) < 1.0);
        assert!(powder_effect(5.0) > powder_effect(0.5));

        let d = 1.2;
        assert!(approx_eq(beer_powder(d, 0.0), beer_lambert(d), 1e-6));
        assert!(approx_eq(
            beer_powder(d, 1.0),
            beer_lambert(d) * powder_effect(d),
            1e-6
        ));
        assert!(beer_powder(d, 1.0) <= beer_powder(d, 0.5));
        assert!(beer_powder(d, 0.5) <= beer_powder(d, 0.0));
    }

    #[test]
    fn henyey_greenstein_isotropic_and_forward_peaking() {
        let iso = 1.0 / (4.0 * PI);
        assert!(approx_eq(henyey_greenstein(0.0, 0.0), iso, 1e-6));
        assert!(approx_eq(henyey_greenstein(1.0, 0.0), iso, 1e-6));
        assert!(approx_eq(henyey_greenstein(-1.0, 0.0), iso, 1e-6));

        // Positive g scatters strongly forward.
        let fwd = henyey_greenstein(1.0, 0.6);
        let bck = henyey_greenstein(-1.0, 0.6);
        assert!(fwd > bck);
        assert!(henyey_greenstein(0.5, 5.0).is_finite()); // g is clamped safely

        let dual = dual_lobe_phase(0.5, 0.7, -0.3, 0.5);
        assert!(dual.is_finite() && dual > 0.0);
    }

    #[test]
    fn coverage_respects_extrema_and_is_deterministic() {
        let mut params = CloudLayerParams::scattered_cumulus();
        params.coverage = 0.0;
        assert_eq!(
            procedural_coverage(Vec2::new(100.0, 200.0), &params, 0.0),
            0.0
        );

        params.coverage = 1.0;
        assert_eq!(
            procedural_coverage(Vec2::new(100.0, 200.0), &params, 0.0),
            1.0
        );

        params.coverage = 0.55;
        let a = procedural_coverage(Vec2::new(1234.0, -5678.0), &params, 12.0);
        let b = procedural_coverage(Vec2::new(1234.0, -5678.0), &params, 12.0);
        assert_eq!(a, b);
        assert!((0.0..=1.0).contains(&a));

        // Wind advection moves the pattern over time.
        let drifted = procedural_coverage(
            Vec2::new(1234.0, -5678.0) + params.wind_velocity * 10.0,
            &params,
            22.0,
        );
        assert!(approx_eq(a, drifted, 1e-5));
    }

    #[test]
    fn density_zero_outside_slab_and_bounded_inside() {
        let mut params = CloudLayerParams::scattered_cumulus();
        params.planet_radius = 0.0;
        params.coverage = 1.0;

        assert_eq!(
            sample_cloud_density(Vec3::new(0.0, 100.0, 0.0), &params, 0.0),
            0.0
        );
        assert_eq!(
            sample_cloud_density(Vec3::new(0.0, 5_000.0, 0.0), &params, 0.0),
            0.0
        );

        let inside = sample_cloud_density(Vec3::new(100.0, 2_500.0, 200.0), &params, 0.0);
        assert!(inside >= 0.0 && inside <= params.density_multiplier);
    }

    #[test]
    fn slab_intersection_cases() {
        let mut params = CloudLayerParams::scattered_cumulus();
        params.planet_radius = 0.0;

        // Straight up from ground.
        let hit = intersect_cloud_slab(Vec3::ZERO, Vec3::Y, &params).expect("should hit slab");
        assert!(approx_eq(hit.t_enter, 1_500.0, 1e-3));
        assert!(approx_eq(hit.t_exit, 4_000.0, 1e-3));
        assert!(approx_eq(hit.length(), 2_500.0, 1e-3));

        // Starting inside the slab clamps t_enter to 0.
        let inside = intersect_cloud_slab(Vec3::new(0.0, 2_000.0, 0.0), Vec3::Y, &params)
            .expect("should hit from inside");
        assert_eq!(inside.t_enter, 0.0);
        assert!(approx_eq(inside.t_exit, 2_000.0, 1e-3));

        // Looking down from ground misses the slab above.
        assert!(intersect_cloud_slab(Vec3::ZERO, -Vec3::Y, &params).is_none());

        // Horizontal ray is parallel to slab planes.
        assert!(intersect_cloud_slab(Vec3::ZERO, Vec3::X, &params).is_none());

        // Zero direction vector.
        assert!(intersect_cloud_slab(Vec3::ZERO, Vec3::ZERO, &params).is_none());
    }

    #[test]
    fn march_cloud_ray_handles_empty_and_dense_layers() {
        let mut clear = CloudLayerParams::scattered_cumulus();
        clear.coverage = 0.0;
        let res_clear = march_cloud_ray(Vec3::ZERO, Vec3::Y, Vec3::Y, &clear, 0.0, 16, 4);
        assert_eq!(res_clear.transmittance, 1.0);
        assert_eq!(res_clear.in_scattered, 0.0);
        assert_eq!(res_clear.optical_depth, 0.0);

        let mut overcast = CloudLayerParams::overcast();
        overcast.coverage = 1.0;
        let res_dense = march_cloud_ray(Vec3::ZERO, Vec3::Y, Vec3::Y, &overcast, 0.0, 24, 6);
        assert!((0.0..=1.0).contains(&res_dense.transmittance));
        assert!(res_dense.transmittance < 1.0);
        assert!(res_dense.optical_depth > 0.0);
        assert!(res_dense.in_scattered > 0.0);

        // Doubling density multiplier must not increase transmittance.
        let mut denser = overcast.clone();
        denser.density_multiplier *= 2.0;
        let res_denser = march_cloud_ray(Vec3::ZERO, Vec3::Y, Vec3::Y, &denser, 0.0, 24, 6);
        assert!(res_denser.transmittance <= res_dense.transmittance);
        assert!(res_denser.optical_depth >= res_dense.optical_depth);
    }

    #[test]
    fn params_sanitize_validate_and_serde_roundtrip() {
        let bad = CloudLayerParams {
            base_altitude: 5_000.0,
            top_altitude: 1_000.0,
            coverage: 2.5,
            density_multiplier: -1.0,
            extinction_coeff: f32::NAN,
            powder_strength: -0.5,
            scattering_asymmetry: 1.5,
            detail_erosion: 4.0,
            weather_scale: 0.0,
            wind_velocity: Vec2::new(f32::INFINITY, 1.0),
            cloud_type: CloudType::Cumulonimbus,
            planet_radius: -10.0,
        };
        assert!(!bad.is_valid());

        let clean = bad.sanitized();
        assert_eq!(clean.top_altitude, clean.base_altitude);
        assert_eq!(clean.coverage, 1.0);
        assert_eq!(clean.density_multiplier, 0.0);
        assert_eq!(clean.extinction_coeff, 0.0);
        assert_eq!(clean.powder_strength, 0.0);
        assert!(clean.scattering_asymmetry < 1.0);
        assert_eq!(clean.detail_erosion, 1.0);
        assert_eq!(clean.weather_scale, 1.0);
        assert_eq!(clean.wind_velocity, Vec2::new(0.0, 1.0));
        assert_eq!(clean.planet_radius, 0.0);

        for preset in [
            CloudLayerParams::scattered_cumulus(),
            CloudLayerParams::overcast(),
            CloudLayerParams::storm_deck(),
            CloudLayerParams::high_cirrus(),
        ] {
            assert!(preset.is_valid());
            let json = serde_json::to_string(&preset).expect("serialize");
            let decoded: CloudLayerParams = serde_json::from_str(&json).expect("deserialize");
            assert_eq!(preset, decoded);
        }
    }

    #[test]
    fn spherical_height_fraction_matches_radius_offset() {
        let params = CloudLayerParams::scattered_cumulus();
        let at_base = Vec3::new(0.0, params.base_altitude, 0.0);
        let at_top = Vec3::new(0.0, params.top_altitude, 0.0);
        let at_mid = Vec3::new(0.0, 0.5 * (params.base_altitude + params.top_altitude), 0.0);
        assert!(approx_eq(params.height_fraction_world(at_base), 0.0, 1e-4));
        assert!(approx_eq(params.height_fraction_world(at_top), 1.0, 1e-4));
        assert!(approx_eq(params.height_fraction_world(at_mid), 0.5, 1e-4));
    }
}
