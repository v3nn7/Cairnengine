//! Analytical Rayleigh and Mie single-scattering sky atmosphere evaluator.
//!
//! Provides a CPU-side physically based atmosphere model with exponential
//! Rayleigh and Mie density profiles, optional Chappuis-band ozone absorption,
//! Henyey-Greenstein aerosol scattering parameterized by turbidity, Beer-Lambert
//! transmittance, and a limb-darkened solar disc.

use std::f32::consts::{PI, TAU};

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Default Earth-like sea-level planet radius in meters.
pub const DEFAULT_PLANET_RADIUS_M: f32 = 6_360_000.0;
/// Default outer atmosphere radius in meters (100 km above sea level).
pub const DEFAULT_ATMOSPHERE_RADIUS_M: f32 = 6_460_000.0;
/// Default Rayleigh scale height in meters.
pub const DEFAULT_RAYLEIGH_SCALE_HEIGHT_M: f32 = 8_000.0;
/// Default Mie scale height in meters.
pub const DEFAULT_MIE_SCALE_HEIGHT_M: f32 = 1_200.0;
/// Default solar angular half-angle in radians (~0.267 degrees).
pub const DEFAULT_SUN_ANGULAR_RADIUS_RAD: f32 = 0.004_65;

/// Minimum allowed turbidity value (ultra-clear molecular atmosphere).
pub const MIN_TURBIDITY: f32 = 1.0;
/// Maximum allowed Henyey-Greenstein anisotropy magnitude to avoid singularities.
const MAX_MIE_G: f32 = 0.999;

/// Error returned when validating [`AtmosphereParams`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AtmosphereError {
    /// Planet radius must be positive and finite.
    InvalidPlanetRadius,
    /// Atmosphere radius must be strictly greater than planet radius and finite.
    InvalidAtmosphereRadius,
    /// Scale heights must be positive and finite.
    InvalidScaleHeight,
    /// Turbidity must be finite and at least `1.0`.
    InvalidTurbidity,
    /// Mie anisotropy `g` must be finite and in `(-1.0, 1.0)`.
    InvalidMieAnisotropy,
    /// Scattering or absorption coefficients must be finite and non-negative.
    InvalidCoefficient,
    /// Integration step counts must be greater than zero.
    InvalidStepCount,
}

impl std::fmt::Display for AtmosphereError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidPlanetRadius => f.write_str("planet radius must be finite and positive"),
            Self::InvalidAtmosphereRadius => {
                f.write_str("atmosphere radius must be finite and greater than planet radius")
            }
            Self::InvalidScaleHeight => f.write_str("scale heights must be finite and positive"),
            Self::InvalidTurbidity => f.write_str("turbidity must be finite and >= 1.0"),
            Self::InvalidMieAnisotropy => {
                f.write_str("mie_g must be finite and strictly inside (-1.0, 1.0)")
            }
            Self::InvalidCoefficient => {
                f.write_str("scattering and absorption coefficients must be finite and >= 0")
            }
            Self::InvalidStepCount => f.write_str("integration step counts must be >= 1"),
        }
    }
}

impl std::error::Error for AtmosphereError {}

/// Physical and artistic parameters defining a planetary sky atmosphere.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AtmosphereParams {
    /// Planet surface radius in meters.
    pub planet_radius_m: f32,
    /// Top-of-atmosphere radius in meters.
    pub atmosphere_radius_m: f32,
    /// Sea-level Rayleigh scattering coefficients (RGB, m⁻¹).
    pub rayleigh_scattering: Vec3,
    /// Exponential scale height for Rayleigh molecules in meters.
    pub rayleigh_scale_height_m: f32,
    /// Base sea-level Mie scattering coefficient (m⁻¹) at `turbidity = 2.0`.
    pub mie_scattering: f32,
    /// Base sea-level Mie absorption coefficient (m⁻¹) at `turbidity = 2.0`.
    pub mie_absorption: f32,
    /// Exponential scale height for Mie aerosols in meters.
    pub mie_scale_height_m: f32,
    /// Henyey-Greenstein phase anisotropy parameter in `(-1, 1)`.
    pub mie_g: f32,
    /// Atmospheric turbidity (`>= 1.0`), controlling aerosol haze density.
    pub turbidity: f32,
    /// Peak Chappuis-band ozone absorption coefficients (RGB, m⁻¹).
    pub ozone_absorption: Vec3,
    /// Altitude of peak ozone density in meters.
    pub ozone_layer_height_m: f32,
    /// Half-width of the triangular ozone density layer in meters.
    pub ozone_layer_width_m: f32,
    /// Extraterrestrial solar irradiance (RGB, linear units).
    pub sun_irradiance: Vec3,
    /// Angular radius of the solar disc in radians.
    pub sun_angular_radius_rad: f32,
    /// Artistic intensity multiplier applied to the solar disc radiance.
    pub sun_disc_intensity: f32,
    /// Number of ray-marching segments along the primary view ray.
    pub primary_steps: usize,
    /// Number of ray-marching segments along each secondary sun ray.
    pub light_steps: usize,
    /// Linear exposure multiplier applied to evaluated sky radiance.
    pub exposure: f32,
}

impl Default for AtmosphereParams {
    fn default() -> Self {
        Self {
            planet_radius_m: DEFAULT_PLANET_RADIUS_M,
            atmosphere_radius_m: DEFAULT_ATMOSPHERE_RADIUS_M,
            rayleigh_scattering: Vec3::new(5.8e-6, 13.5e-6, 33.1e-6),
            rayleigh_scale_height_m: DEFAULT_RAYLEIGH_SCALE_HEIGHT_M,
            mie_scattering: 2.1e-5,
            mie_absorption: 2.3e-6,
            mie_scale_height_m: DEFAULT_MIE_SCALE_HEIGHT_M,
            mie_g: 0.76,
            turbidity: 2.0,
            ozone_absorption: Vec3::new(0.65e-6, 1.881e-6, 0.085e-6),
            ozone_layer_height_m: 25_000.0,
            ozone_layer_width_m: 15_000.0,
            sun_irradiance: Vec3::splat(20.0),
            sun_angular_radius_rad: DEFAULT_SUN_ANGULAR_RADIUS_RAD,
            sun_disc_intensity: 1.0,
            primary_steps: 16,
            light_steps: 8,
            exposure: 1.0,
        }
    }
}

impl AtmosphereParams {
    /// Preset representing a crisp, low-aerosol clear sky.
    #[must_use]
    pub fn clear_day() -> Self {
        Self {
            turbidity: 1.25,
            mie_g: 0.72,
            ..Self::default()
        }
    }

    /// Preset representing a hazy, high-turbidity atmosphere with strong forward glow.
    #[must_use]
    pub fn hazy() -> Self {
        Self {
            turbidity: 6.0,
            mie_g: 0.84,
            ..Self::default()
        }
    }

    /// Validates parameter ranges and finiteness.
    pub fn validate(&self) -> Result<(), AtmosphereError> {
        if !self.planet_radius_m.is_finite() || self.planet_radius_m <= 0.0 {
            return Err(AtmosphereError::InvalidPlanetRadius);
        }
        if !self.atmosphere_radius_m.is_finite() || self.atmosphere_radius_m <= self.planet_radius_m
        {
            return Err(AtmosphereError::InvalidAtmosphereRadius);
        }
        if !self.rayleigh_scale_height_m.is_finite()
            || self.rayleigh_scale_height_m <= 0.0
            || !self.mie_scale_height_m.is_finite()
            || self.mie_scale_height_m <= 0.0
        {
            return Err(AtmosphereError::InvalidScaleHeight);
        }
        if !self.turbidity.is_finite() || self.turbidity < MIN_TURBIDITY {
            return Err(AtmosphereError::InvalidTurbidity);
        }
        if !self.mie_g.is_finite() || self.mie_g.abs() >= 1.0 {
            return Err(AtmosphereError::InvalidMieAnisotropy);
        }
        if !is_non_negative_finite_vec3(self.rayleigh_scattering)
            || !is_non_negative_finite_vec3(self.ozone_absorption)
            || !is_non_negative_finite_vec3(self.sun_irradiance)
            || !self.mie_scattering.is_finite()
            || self.mie_scattering < 0.0
            || !self.mie_absorption.is_finite()
            || self.mie_absorption < 0.0
        {
            return Err(AtmosphereError::InvalidCoefficient);
        }
        if self.primary_steps == 0 || self.light_steps == 0 {
            return Err(AtmosphereError::InvalidStepCount);
        }
        Ok(())
    }

    /// Effective Mie scattering coefficient after applying turbidity scaling.
    #[must_use]
    pub fn effective_mie_scattering(&self) -> f32 {
        self.mie_scattering.max(0.0) * turbidity_mie_scale(self.turbidity)
    }

    /// Effective Mie extinction (scattering + absorption) coefficient after turbidity scaling.
    #[must_use]
    pub fn effective_mie_extinction(&self) -> f32 {
        let scale = turbidity_mie_scale(self.turbidity);
        (self.mie_scattering.max(0.0) + self.mie_absorption.max(0.0)) * scale
    }
}

/// Integrated optical depth components along a ray segment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct OpticalDepth {
    /// Integrated dimensionless Rayleigh density path length (m).
    pub rayleigh: f32,
    /// Integrated dimensionless Mie density path length (m).
    pub mie: f32,
    /// Integrated dimensionless ozone density path length (m).
    pub ozone: f32,
}

impl OpticalDepth {
    /// Adds another optical depth contribution component-wise.
    #[must_use]
    pub fn add(self, other: Self) -> Self {
        Self {
            rayleigh: self.rayleigh + other.rayleigh,
            mie: self.mie + other.mie,
            ozone: self.ozone + other.ozone,
        }
    }
}

/// Breakdown of a single sky atmosphere radiance evaluation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SkySample {
    /// In-scattered Rayleigh (molecular) radiance (RGB, linear).
    pub rayleigh_radiance: Vec3,
    /// In-scattered Mie (aerosol) radiance (RGB, linear).
    pub mie_radiance: Vec3,
    /// Direct attenuated solar disc radiance (RGB, linear).
    pub solar_disc_radiance: Vec3,
    /// Spectral transmittance along the primary view ray.
    pub transmittance: Vec3,
}

impl SkySample {
    /// Total sky radiance combining Rayleigh, Mie, and solar disc contributions.
    #[must_use]
    pub fn total_radiance(&self) -> Vec3 {
        self.rayleigh_radiance + self.mie_radiance + self.solar_disc_radiance
    }
}

/// Analytical single-scattering sky atmosphere evaluator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkyAtmosphere {
    /// Active atmosphere configuration parameters.
    pub params: AtmosphereParams,
}

impl Default for SkyAtmosphere {
    fn default() -> Self {
        Self::new(AtmosphereParams::default())
    }
}

impl SkyAtmosphere {
    /// Creates a new evaluator from the given parameters.
    #[must_use]
    pub fn new(params: AtmosphereParams) -> Self {
        Self { params }
    }

    /// Returns a copy with updated turbidity (clamped to `>= 1.0`).
    #[must_use]
    pub fn with_turbidity(mut self, turbidity: f32) -> Self {
        self.params.turbidity = if turbidity.is_finite() {
            turbidity.max(MIN_TURBIDITY)
        } else {
            MIN_TURBIDITY
        };
        self
    }

    /// Returns a copy with updated linear exposure multiplier (clamped to `>= 0.0`).
    #[must_use]
    pub fn with_exposure(mut self, exposure: f32) -> Self {
        self.params.exposure = if exposure.is_finite() {
            exposure.max(0.0)
        } else {
            0.0
        };
        self
    }

    /// Evaluates sky radiance for a view ray starting above the planet pole (`+Y` up).
    ///
    /// Returns a zero sample if `view_dir` or `sun_dir` is zero-length or non-finite.
    #[must_use]
    pub fn evaluate(&self, view_dir: Vec3, sun_dir: Vec3, altitude_m: f32) -> SkySample {
        let clamped_alt = if altitude_m.is_finite() {
            altitude_m.max(0.0)
        } else {
            0.0
        };
        let origin = Vec3::new(0.0, self.params.planet_radius_m + clamped_alt, 0.0);
        self.evaluate_from_origin(origin, view_dir, sun_dir)
    }

    /// Convenience wrapper returning only the combined RGB sky radiance.
    #[must_use]
    pub fn evaluate_radiance(&self, view_dir: Vec3, sun_dir: Vec3, altitude_m: f32) -> Vec3 {
        self.evaluate(view_dir, sun_dir, altitude_m)
            .total_radiance()
    }

    /// Evaluates sky radiance from an arbitrary planet-centered origin (`Vec3::ZERO` = planet center).
    #[must_use]
    pub fn evaluate_from_origin(
        &self,
        origin_planet_space: Vec3,
        view_dir: Vec3,
        sun_dir: Vec3,
    ) -> SkySample {
        if !origin_planet_space.is_finite() || !view_dir.is_finite() || !sun_dir.is_finite() {
            return SkySample::default();
        }
        let dir = view_dir.normalize_or_zero();
        let sun = sun_dir.normalize_or_zero();
        if dir == Vec3::ZERO || sun == Vec3::ZERO {
            return SkySample::default();
        }

        let p = &self.params;
        let Some((atmo_near, atmo_far)) =
            ray_sphere_intersect(origin_planet_space, dir, p.atmosphere_radius_m)
        else {
            return SkySample::default();
        };

        if atmo_far <= 0.0 {
            return SkySample::default();
        }

        let t_start = atmo_near.max(0.0);
        let mut t_end = atmo_far;
        let mut hit_planet = false;

        if let Some((ground_near, _)) =
            ray_sphere_intersect(origin_planet_space, dir, p.planet_radius_m)
        {
            if ground_near > t_start && ground_near < t_end {
                t_end = ground_near;
                hit_planet = true;
            }
        }

        let segment_len = t_end - t_start;
        if segment_len <= 0.0 || p.primary_steps == 0 || p.light_steps == 0 {
            return SkySample::default();
        }

        let step_len = segment_len / p.primary_steps as f32;
        let beta_r = p.rayleigh_scattering.max(Vec3::ZERO);
        let beta_m_scat = Vec3::splat(p.effective_mie_scattering());
        let beta_m_ext = Vec3::splat(p.effective_mie_extinction());
        let beta_o = p.ozone_absorption.max(Vec3::ZERO);

        let cos_theta = dir.dot(sun).clamp(-1.0, 1.0);
        let phase_r = rayleigh_phase(cos_theta);
        let phase_m = mie_phase_hg(cos_theta, p.mie_g);

        let mut view_od = OpticalDepth::default();
        let mut sum_r = Vec3::ZERO;
        let mut sum_m = Vec3::ZERO;

        for i in 0..p.primary_steps {
            let t = t_start + (i as f32 + 0.5) * step_len;
            let sample_pos = origin_planet_space + dir * t;
            let alt = (sample_pos.length() - p.planet_radius_m).max(0.0);

            let d_r = rayleigh_density(alt, p.rayleigh_scale_height_m) * step_len;
            let d_m = mie_density(alt, p.mie_scale_height_m) * step_len;
            let d_o = ozone_density(alt, p.ozone_layer_height_m, p.ozone_layer_width_m) * step_len;

            // Accumulate half-step optical depth to the sample midpoint for better accuracy.
            let mid_od = OpticalDepth {
                rayleigh: view_od.rayleigh + 0.5 * d_r,
                mie: view_od.mie + 0.5 * d_m,
                ozone: view_od.ozone + 0.5 * d_o,
            };
            view_od.rayleigh += d_r;
            view_od.mie += d_m;
            view_od.ozone += d_o;

            if let Some(sun_od) = sample_sun_optical_depth(p, sample_pos, sun) {
                let total_od = mid_od.add(sun_od);
                let attenuation =
                    transmittance_from_optical_depth_precomp(beta_r, beta_m_ext, beta_o, total_od);
                sum_r += d_r * attenuation;
                sum_m += d_m * attenuation;
            }
        }

        let exposure = if p.exposure.is_finite() {
            p.exposure.max(0.0)
        } else {
            0.0
        };
        let irradiance = p.sun_irradiance.max(Vec3::ZERO) * exposure;
        let rayleigh_radiance = sanitize_vec3(sum_r * beta_r * phase_r * irradiance);
        let mie_radiance = sanitize_vec3(sum_m * beta_m_scat * phase_m * irradiance);
        let transmittance = sanitize_vec3(transmittance_from_optical_depth_precomp(
            beta_r, beta_m_ext, beta_o, view_od,
        ));

        let solar_disc_radiance = if !hit_planet && p.sun_disc_intensity > 0.0 {
            let mask = solar_disc(dir, sun, p.sun_angular_radius_rad);
            if mask > 0.0 {
                // Convert solar irradiance to a bright disc radiance scaled inversely by solid angle.
                let half_angle = p.sun_angular_radius_rad.clamp(1.0e-5, PI * 0.5);
                let solid_angle = (TAU * (1.0 - half_angle.cos())).max(1.0e-8);
                let disc_scale = p.sun_disc_intensity.max(0.0) / solid_angle;
                sanitize_vec3(irradiance * transmittance * (mask * disc_scale))
            } else {
                Vec3::ZERO
            }
        } else {
            Vec3::ZERO
        };

        SkySample {
            rayleigh_radiance,
            mie_radiance,
            solar_disc_radiance,
            transmittance,
        }
    }

    /// Evaluates radiance looking straight up at the zenith (`+Y`).
    #[must_use]
    pub fn zenith_radiance(&self, sun_dir: Vec3, altitude_m: f32) -> Vec3 {
        self.evaluate_radiance(Vec3::Y, sun_dir, altitude_m)
    }

    /// Computes Beer-Lambert transmittance from the given altitude toward the sun.
    #[must_use]
    pub fn sun_transmittance(&self, altitude_m: f32, sun_dir: Vec3) -> Vec3 {
        transmittance_to_sun(&self.params, altitude_m, sun_dir)
    }

    /// Estimates average upper-hemisphere cosine-weighted sky irradiance (excluding the solar disc).
    #[must_use]
    pub fn sample_hemisphere_ambient(
        &self,
        sun_dir: Vec3,
        altitude_m: f32,
        azimuth_steps: usize,
        elevation_steps: usize,
    ) -> Vec3 {
        if azimuth_steps == 0 || elevation_steps == 0 {
            return Vec3::ZERO;
        }

        let mut weighted_sum = Vec3::ZERO;
        let mut weight_total = 0.0f32;

        for e in 0..elevation_steps {
            let v = (e as f32 + 0.5) / elevation_steps as f32;
            let elevation = v * (PI * 0.5);
            let cos_el = elevation.cos();
            let sin_el = elevation.sin();
            // Solid angle factor d(omega) = cos(el) d(el) d(az), weighted by sin(el) for cosine irradiance.
            let weight = cos_el * sin_el;

            for a in 0..azimuth_steps {
                let u = (a as f32 + 0.5) / azimuth_steps as f32;
                let azimuth = u * TAU;
                let dir = Vec3::new(cos_el * azimuth.sin(), sin_el, cos_el * azimuth.cos());
                let sample = self.evaluate(dir, sun_dir, altitude_m);
                weighted_sum += (sample.rayleigh_radiance + sample.mie_radiance) * weight;
                weight_total += weight;
            }
        }

        if weight_total > 0.0 {
            weighted_sum / weight_total
        } else {
            Vec3::ZERO
        }
    }

    /// Bakes a linear RGB equirectangular panorama of the sky (`width * height` pixels, row-major).
    #[must_use]
    pub fn bake_equirectangular(
        &self,
        width: usize,
        height: usize,
        sun_dir: Vec3,
        altitude_m: f32,
    ) -> Vec<Vec3> {
        let mut pixels = Vec::with_capacity(width.saturating_mul(height));
        if width == 0 || height == 0 {
            return pixels;
        }

        for y in 0..height {
            let v = (y as f32 + 0.5) / height as f32;
            let elevation = (0.5 - v) * PI;
            let cos_el = elevation.cos();
            let sin_el = elevation.sin();

            for x in 0..width {
                let u = (x as f32 + 0.5) / width as f32;
                let azimuth = (u - 0.5) * TAU;
                let dir = Vec3::new(cos_el * azimuth.sin(), sin_el, cos_el * azimuth.cos());
                pixels.push(self.evaluate_radiance(dir, sun_dir, altitude_m));
            }
        }

        pixels
    }
}

/// Converts elevation and azimuth angles (radians, Y-up) into a unit direction vector.
#[must_use]
pub fn sun_direction_from_angles(elevation_rad: f32, azimuth_rad: f32) -> Vec3 {
    let cos_el = elevation_rad.cos();
    Vec3::new(
        cos_el * azimuth_rad.sin(),
        elevation_rad.sin(),
        cos_el * azimuth_rad.cos(),
    )
    .normalize_or_zero()
}

/// Intersects a ray `origin + t * dir` with a sphere centered at the origin.
///
/// Assumes `dir` is normalized. Returns `Some((t_near, t_far))` with `t_near <= t_far`.
#[must_use]
pub fn ray_sphere_intersect(origin: Vec3, dir: Vec3, radius: f32) -> Option<(f32, f32)> {
    if !radius.is_finite() || radius < 0.0 {
        return None;
    }
    let b = origin.dot(dir);
    let c = origin.length_squared() - radius * radius;
    let discriminant = b * b - c;
    if discriminant < 0.0 {
        return None;
    }
    let sqrt_d = discriminant.sqrt();
    Some((-b - sqrt_d, -b + sqrt_d))
}

/// Normalized Rayleigh scattering phase function.
#[must_use]
pub fn rayleigh_phase(cos_theta: f32) -> f32 {
    let c = cos_theta.clamp(-1.0, 1.0);
    (3.0 / (16.0 * PI)) * (1.0 + c * c)
}

/// Normalized Henyey-Greenstein phase function for Mie aerosol scattering.
#[must_use]
pub fn mie_phase_hg(cos_theta: f32, g: f32) -> f32 {
    let c = cos_theta.clamp(-1.0, 1.0);
    let g_clamped = if g.is_finite() {
        g.clamp(-MAX_MIE_G, MAX_MIE_G)
    } else {
        0.0
    };
    let g2 = g_clamped * g_clamped;
    let denom = (1.0 + g2 - 2.0 * g_clamped * c).max(1.0e-6);
    (1.0 - g2) / (4.0 * PI * denom * denom.sqrt())
}

/// Maps atmospheric turbidity (`>= 1.0`) to a Mie coefficient multiplier.
///
/// `turbidity = 1.0` yields `0.5` (very clear air), `turbidity = 2.0` yields `1.0`,
/// and higher values scale linearly to represent denser haze.
#[must_use]
pub fn turbidity_mie_scale(turbidity: f32) -> f32 {
    let t = if turbidity.is_finite() {
        turbidity.max(MIN_TURBIDITY)
    } else {
        MIN_TURBIDITY
    };
    0.5 * t
}

/// Exponential Rayleigh molecular density factor at `altitude_m`.
#[must_use]
pub fn rayleigh_density(altitude_m: f32, scale_height_m: f32) -> f32 {
    if !scale_height_m.is_finite() || scale_height_m <= 0.0 || !altitude_m.is_finite() {
        return 0.0;
    }
    (-altitude_m.max(0.0) / scale_height_m).exp()
}

/// Exponential Mie aerosol density factor at `altitude_m`.
#[must_use]
pub fn mie_density(altitude_m: f32, scale_height_m: f32) -> f32 {
    if !scale_height_m.is_finite() || scale_height_m <= 0.0 || !altitude_m.is_finite() {
        return 0.0;
    }
    (-altitude_m.max(0.0) / scale_height_m).exp()
}

/// Triangular ozone density factor centered at `center_m` with half-width `half_width_m`.
#[must_use]
pub fn ozone_density(altitude_m: f32, center_m: f32, half_width_m: f32) -> f32 {
    if !altitude_m.is_finite()
        || !center_m.is_finite()
        || !half_width_m.is_finite()
        || half_width_m <= 0.0
    {
        return 0.0;
    }
    (1.0 - (altitude_m.max(0.0) - center_m).abs() / half_width_m).max(0.0)
}

/// Integrates optical depth components along a ray segment of length `max_dist`.
#[must_use]
pub fn optical_depth(
    params: &AtmosphereParams,
    origin: Vec3,
    dir: Vec3,
    max_dist: f32,
    steps: usize,
) -> OpticalDepth {
    if steps == 0 || !max_dist.is_finite() || max_dist <= 0.0 {
        return OpticalDepth::default();
    }
    let unit_dir = dir.normalize_or_zero();
    if unit_dir == Vec3::ZERO {
        return OpticalDepth::default();
    }

    let step_len = max_dist / steps as f32;
    let mut od = OpticalDepth::default();

    for i in 0..steps {
        let t = (i as f32 + 0.5) * step_len;
        let alt = ((origin + unit_dir * t).length() - params.planet_radius_m).max(0.0);
        od.rayleigh += rayleigh_density(alt, params.rayleigh_scale_height_m) * step_len;
        od.mie += mie_density(alt, params.mie_scale_height_m) * step_len;
        od.ozone +=
            ozone_density(alt, params.ozone_layer_height_m, params.ozone_layer_width_m) * step_len;
    }

    od
}

/// Converts integrated optical depth into spectral RGB Beer-Lambert transmittance.
#[must_use]
pub fn transmittance_from_optical_depth(params: &AtmosphereParams, od: OpticalDepth) -> Vec3 {
    let beta_r = params.rayleigh_scattering.max(Vec3::ZERO);
    let beta_m_ext = Vec3::splat(params.effective_mie_extinction());
    let beta_o = params.ozone_absorption.max(Vec3::ZERO);
    transmittance_from_optical_depth_precomp(beta_r, beta_m_ext, beta_o, od)
}

/// Computes transmittance from `altitude_m` toward `sun_dir` (returns zero if occluded by planet).
#[must_use]
pub fn transmittance_to_sun(params: &AtmosphereParams, altitude_m: f32, sun_dir: Vec3) -> Vec3 {
    let sun = sun_dir.normalize_or_zero();
    if sun == Vec3::ZERO {
        return Vec3::ZERO;
    }
    let clamped_alt = if altitude_m.is_finite() {
        altitude_m.max(0.0)
    } else {
        0.0
    };
    let origin = Vec3::new(0.0, params.planet_radius_m + clamped_alt, 0.0);
    match sample_sun_optical_depth(params, origin, sun) {
        Some(od) => transmittance_from_optical_depth(params, od),
        None => Vec3::ZERO,
    }
}

/// Smooth limb-darkened solar disc mask in `[0.0, 1.0]`.
#[must_use]
pub fn solar_disc(view_dir: Vec3, sun_dir: Vec3, angular_radius_rad: f32) -> f32 {
    if !angular_radius_rad.is_finite() || angular_radius_rad <= 0.0 {
        return 0.0;
    }
    let dir = view_dir.normalize_or_zero();
    let sun = sun_dir.normalize_or_zero();
    if dir == Vec3::ZERO || sun == Vec3::ZERO {
        return 0.0;
    }

    let cos_angle = dir.dot(sun).clamp(-1.0, 1.0);
    let angle = cos_angle.acos();
    if angle >= angular_radius_rad {
        return 0.0;
    }

    let r = (angle / angular_radius_rad).clamp(0.0, 1.0);
    // Subtle anti-aliased edge combined with gentle limb darkening.
    let edge = 1.0 - smoothstep(0.85, 1.0, r);
    let mu = (1.0 - r * r).max(0.0).sqrt();
    let limb = 0.4 + 0.6 * mu;
    edge * limb
}

fn sample_sun_optical_depth(
    params: &AtmosphereParams,
    origin: Vec3,
    sun_dir: Vec3,
) -> Option<OpticalDepth> {
    if let Some((ground_near, _)) = ray_sphere_intersect(origin, sun_dir, params.planet_radius_m) {
        if ground_near > 0.0 {
            return None;
        }
    }

    let (_, atmo_far) = ray_sphere_intersect(origin, sun_dir, params.atmosphere_radius_m)?;
    if atmo_far <= 0.0 {
        return None;
    }

    Some(optical_depth(
        params,
        origin,
        sun_dir,
        atmo_far,
        params.light_steps,
    ))
}

fn transmittance_from_optical_depth_precomp(
    beta_r: Vec3,
    beta_m_ext: Vec3,
    beta_o: Vec3,
    od: OpticalDepth,
) -> Vec3 {
    let tau = beta_r * od.rayleigh + beta_m_ext * od.mie + beta_o * od.ozone;
    Vec3::new((-tau.x).exp(), (-tau.y).exp(), (-tau.z).exp())
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(1.0e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn is_non_negative_finite_vec3(v: Vec3) -> bool {
    v.is_finite() && v.x >= 0.0 && v.y >= 0.0 && v.z >= 0.0
}

fn sanitize_vec3(v: Vec3) -> Vec3 {
    Vec3::new(
        if v.x.is_finite() { v.x.max(0.0) } else { 0.0 },
        if v.y.is_finite() { v.y.max(0.0) } else { 0.0 },
        if v.z.is_finite() { v.z.max(0.0) } else { 0.0 },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn default_params_are_valid_and_serde_roundtrip() {
        let params = AtmosphereParams::default();
        assert!(params.validate().is_ok());

        let json = serde_json::to_string(&params).expect("serialize params");
        let back: AtmosphereParams = serde_json::from_str(&json).expect("deserialize params");
        assert_eq!(params, back);
    }

    #[test]
    fn validation_rejects_bad_parameters() {
        let bad_planet = AtmosphereParams {
            planet_radius_m: -1.0,
            ..Default::default()
        };
        assert_eq!(
            bad_planet.validate(),
            Err(AtmosphereError::InvalidPlanetRadius)
        );

        let bad_atmo = AtmosphereParams {
            atmosphere_radius_m: DEFAULT_PLANET_RADIUS_M,
            ..Default::default()
        };
        assert_eq!(
            bad_atmo.validate(),
            Err(AtmosphereError::InvalidAtmosphereRadius)
        );

        let bad_turbidity = AtmosphereParams {
            turbidity: 0.5,
            ..Default::default()
        };
        assert_eq!(
            bad_turbidity.validate(),
            Err(AtmosphereError::InvalidTurbidity)
        );

        let bad_g = AtmosphereParams {
            mie_g: 1.0,
            ..Default::default()
        };
        assert_eq!(bad_g.validate(), Err(AtmosphereError::InvalidMieAnisotropy));

        let bad_steps = AtmosphereParams {
            light_steps: 0,
            ..Default::default()
        };
        assert_eq!(bad_steps.validate(), Err(AtmosphereError::InvalidStepCount));
    }

    #[test]
    fn rayleigh_phase_normalizes_over_sphere() {
        let steps = 2048;
        let mut integral = 0.0f32;
        for i in 0..steps {
            let mu = -1.0 + 2.0 * (i as f32 + 0.5) / steps as f32;
            integral += rayleigh_phase(mu) * (2.0 / steps as f32);
        }
        // Integral over full sphere is 2*PI * integral_{-1}^{1} p(mu) d(mu) == 1.0.
        assert!(approx_eq(TAU * integral, 1.0, 1.0e-3));
    }

    #[test]
    fn mie_phase_normalizes_and_peaks_forward() {
        let g = 0.76;
        let steps = 4096;
        let mut integral = 0.0f32;
        for i in 0..steps {
            let mu = -1.0 + 2.0 * (i as f32 + 0.5) / steps as f32;
            integral += mie_phase_hg(mu, g) * (2.0 / steps as f32);
        }
        assert!(approx_eq(TAU * integral, 1.0, 5.0e-3));
        assert!(mie_phase_hg(1.0, g) > mie_phase_hg(0.0, g));
        assert!(mie_phase_hg(0.0, g) > mie_phase_hg(-1.0, g));
        assert!(mie_phase_hg(0.5, 5.0).is_finite());
    }

    #[test]
    fn ray_sphere_intersect_cases() {
        let hit = ray_sphere_intersect(Vec3::new(0.0, 0.0, -5.0), Vec3::Z, 1.0).unwrap();
        assert!(approx_eq(hit.0, 4.0, 1.0e-5));
        assert!(approx_eq(hit.1, 6.0, 1.0e-5));

        let inside = ray_sphere_intersect(Vec3::ZERO, Vec3::Y, 10.0).unwrap();
        assert!(approx_eq(inside.0, -10.0, 1.0e-5));
        assert!(approx_eq(inside.1, 10.0, 1.0e-5));

        assert!(ray_sphere_intersect(Vec3::new(0.0, 2.0, -5.0), Vec3::Z, 1.0).is_none());
    }

    #[test]
    fn densities_behave_monotonically_and_handle_invalid_inputs() {
        assert!(approx_eq(rayleigh_density(0.0, 8000.0), 1.0, 1.0e-6));
        assert!(rayleigh_density(8000.0, 8000.0) < rayleigh_density(0.0, 8000.0));
        assert_eq!(rayleigh_density(100.0, 0.0), 0.0);

        assert!(approx_eq(mie_density(0.0, 1200.0), 1.0, 1.0e-6));
        assert!(mie_density(1200.0, 1200.0) < mie_density(0.0, 1200.0));

        assert!(approx_eq(
            ozone_density(25_000.0, 25_000.0, 15_000.0),
            1.0,
            1.0e-6
        ));
        assert_eq!(ozone_density(0.0, 25_000.0, 15_000.0), 0.0);
        assert_eq!(ozone_density(50_000.0, 25_000.0, 15_000.0), 0.0);
    }

    #[test]
    fn zenith_sky_is_bluer_than_red_at_noon() {
        let sky = SkyAtmosphere::default();
        let sun = sun_direction_from_angles(60.0f32.to_radians(), 0.0);
        let sample = sky.evaluate(Vec3::Y, sun, 0.0);

        assert!(sample.rayleigh_radiance.z > sample.rayleigh_radiance.x);
        assert!(sample.rayleigh_radiance.z > sample.rayleigh_radiance.y);
        assert!(sample.total_radiance().is_finite());
        assert!(sample.transmittance.x <= 1.0 && sample.transmittance.x > 0.0);
    }

    #[test]
    fn sunset_transmittance_attenuates_blue_more_than_red() {
        let sky = SkyAtmosphere::default();
        let noon_sun = sun_direction_from_angles(70.0f32.to_radians(), 0.0);
        let low_sun = sun_direction_from_angles(3.0f32.to_radians(), 0.0);

        let noon_t = sky.sun_transmittance(0.0, noon_sun);
        let low_t = sky.sun_transmittance(0.0, low_sun);

        assert!(low_t.x > low_t.z);
        assert!(low_t.z < noon_t.z);
    }

    #[test]
    fn higher_turbidity_increases_forward_mie_glow() {
        let clear = SkyAtmosphere::new(AtmosphereParams::clear_day());
        let hazy = SkyAtmosphere::new(AtmosphereParams::hazy());
        let sun = sun_direction_from_angles(25.0f32.to_radians(), 0.0);
        // Look slightly away from sun disc to isolate the Mie aureole.
        let view = sun_direction_from_angles(28.0f32.to_radians(), 2.0f32.to_radians());

        let clear_sample = clear.evaluate(view, sun, 0.0);
        let hazy_sample = hazy.evaluate(view, sun, 0.0);

        assert!(hazy_sample.mie_radiance.length() > clear_sample.mie_radiance.length());
    }

    #[test]
    fn solar_disc_mask_and_radiance_work() {
        let radius = DEFAULT_SUN_ANGULAR_RADIUS_RAD;
        let sun = sun_direction_from_angles(30.0f32.to_radians(), 0.0);
        assert!(approx_eq(solar_disc(sun, sun, radius), 1.0, 1.0e-5));

        let edge_dir = sun_direction_from_angles(30.0f32.to_radians() + radius * 0.92, 0.0);
        let edge_val = solar_disc(edge_dir, sun, radius);
        assert!(edge_val > 0.0 && edge_val < 1.0);

        let outside = sun_direction_from_angles(30.0f32.to_radians() + radius * 1.5, 0.0);
        assert_eq!(solar_disc(outside, sun, radius), 0.0);
        assert_eq!(solar_disc(sun, sun, 0.0), 0.0);

        let sky = SkyAtmosphere::default();
        let on_sun = sky.evaluate(sun, sun, 0.0);
        let off_sun = sky.evaluate(outside, sun, 0.0);
        assert!(on_sun.solar_disc_radiance.length() > 0.0);
        assert_eq!(off_sun.solar_disc_radiance, Vec3::ZERO);
    }

    #[test]
    fn night_and_earth_occluded_rays_are_safe() {
        let sky = SkyAtmosphere::default();
        let sun_below = sun_direction_from_angles(-40.0f32.to_radians(), 0.0);
        let night = sky.evaluate(Vec3::Y, sun_below, 0.0);
        assert!(night.total_radiance().is_finite());
        assert_eq!(night.solar_disc_radiance, Vec3::ZERO);
        assert_eq!(sky.sun_transmittance(0.0, sun_below), Vec3::ZERO);

        // Zero direction edge cases return zero instead of NaN.
        let zero_view = sky.evaluate(Vec3::ZERO, Vec3::Y, 0.0);
        assert_eq!(zero_view.total_radiance(), Vec3::ZERO);
        let zero_sun = sky.evaluate(Vec3::Y, Vec3::ZERO, 0.0);
        assert_eq!(zero_sun.total_radiance(), Vec3::ZERO);
    }

    #[test]
    fn bake_equirectangular_and_hemisphere_ambient() {
        let sky = SkyAtmosphere::default();
        let sun = sun_direction_from_angles(45.0f32.to_radians(), 0.0);

        let ambient = sky.sample_hemisphere_ambient(sun, 0.0, 8, 4);
        assert!(ambient.is_finite());
        assert!(ambient.length() > 0.0);

        let img = sky.bake_equirectangular(8, 4, sun, 0.0);
        assert_eq!(img.len(), 32);
        assert!(img.iter().all(|px| px.is_finite() && px.x >= 0.0));
        assert!(sky.bake_equirectangular(0, 4, sun, 0.0).is_empty());
    }
}
