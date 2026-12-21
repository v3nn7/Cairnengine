//! Analytical Rayleigh/Mie sky uniform packer and equirectangular sky LUT baker.
//!
//! Designed as a lightweight CPU-side companion for `SceneRenderer`:
//! - Packs validated atmospheric parameters into a 128-byte WGSL-aligned
//!   [`SkyUniform`] ready for direct `wgpu::Queue::write_buffer` uploads.
//! - Tracks dirty state via [`SkyPassUniformPacker`] so buffers are only
//!   re-uploaded when parameters change.
//! - Evaluates a fast analytical Rayleigh + Mie single-scattering sky model
//!   with ozone absorption, ground bounce, and a limb-darkened solar disc.
//! - Bakes equirectangular HDR sky lookup tables ([`EquirectSkyLut`]) suitable
//!   for environment lighting, skybox rendering, and reflection probes.

use std::f32::consts::{FRAC_1_PI, PI, TAU};
use std::fmt;

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Byte size of [`SkyUniform`] (8 × `vec4<f32>`, 16-byte aligned for WGSL).
pub const SKY_UNIFORM_SIZE_BYTES: usize = 128;

/// Reference planet radius in meters used for horizon optical depth.
const PLANET_RADIUS_M: f32 = 6_360_000.0;

/// Reference solar angular half-angle in radians (~0.267°).
pub const DEFAULT_SUN_ANGULAR_RADIUS_RAD: f32 = 0.004_65;

/// Errors produced when validating sky parameters or baking a LUT.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkyPassError {
    /// Sun direction cannot be zero or non-finite.
    InvalidSunDirection,
    /// Sun color channels must be finite and non-negative.
    InvalidSunColor,
    /// Sun intensity must be finite and non-negative.
    InvalidSunIntensity,
    /// Sun angular radius must be finite and strictly positive.
    InvalidSunAngularRadius,
    /// Rayleigh coefficients must be finite and non-negative.
    InvalidRayleighCoefficients,
    /// Mie coefficient must be finite and non-negative.
    InvalidMieCoefficient,
    /// Scale heights must be finite and strictly positive.
    InvalidScaleHeight,
    /// Henyey-Greenstein anisotropy `g` must be finite and strictly inside `(-1, 1)`.
    InvalidMieAnisotropy,
    /// Turbidity must be finite and `>= 1.0`.
    InvalidTurbidity,
    /// Ozone absorption must be finite and non-negative.
    InvalidOzoneAbsorption,
    /// Ground albedo channels must be finite and in `[0.0, 1.0]`.
    InvalidGroundAlbedo,
    /// Exposure must be finite and strictly positive.
    InvalidExposure,
    /// Equirectangular LUT width and height must both be at least 1.
    InvalidLutDimensions,
}

impl fmt::Display for SkyPassError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSunDirection => f.write_str("sun_direction must be finite and non-zero"),
            Self::InvalidSunColor => f.write_str("sun_color must be finite and >= 0"),
            Self::InvalidSunIntensity => f.write_str("sun_intensity must be finite and >= 0"),
            Self::InvalidSunAngularRadius => {
                f.write_str("sun_angular_radius_rad must be finite and > 0")
            }
            Self::InvalidRayleighCoefficients => {
                f.write_str("rayleigh_coefficients must be finite and >= 0")
            }
            Self::InvalidMieCoefficient => f.write_str("mie_coefficient must be finite and >= 0"),
            Self::InvalidScaleHeight => f.write_str("scale heights must be finite and > 0"),
            Self::InvalidMieAnisotropy => {
                f.write_str("mie_g must be finite and strictly inside (-1.0, 1.0)")
            }
            Self::InvalidTurbidity => f.write_str("turbidity must be finite and >= 1.0"),
            Self::InvalidOzoneAbsorption => f.write_str("ozone_absorption must be finite and >= 0"),
            Self::InvalidGroundAlbedo => f.write_str("ground_albedo must be finite and in [0, 1]"),
            Self::InvalidExposure => f.write_str("exposure must be finite and > 0"),
            Self::InvalidLutDimensions => f.write_str("LUT width and height must both be >= 1"),
        }
    }
}

impl std::error::Error for SkyPassError {}

/// High-level configuration for the analytical Rayleigh/Mie sky pass.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkyPassConfig {
    /// Unit direction pointing *toward* the sun (world space, +Y up).
    pub sun_direction: Vec3,
    /// Linear HDR tint of direct sunlight.
    pub sun_color: Vec3,
    /// Radiance scale factor applied to direct solar irradiance.
    pub sun_intensity: f32,
    /// Solar disc angular half-angle in radians.
    pub sun_angular_radius_rad: f32,
    /// Sea-level Rayleigh scattering coefficients (RGB, m⁻¹).
    pub rayleigh_coefficients: Vec3,
    /// Exponential scale height for Rayleigh molecules in meters.
    pub rayleigh_scale_height: f32,
    /// Sea-level Mie scattering coefficient (m⁻¹).
    pub mie_coefficient: f32,
    /// Exponential scale height for Mie aerosols in meters.
    pub mie_scale_height: f32,
    /// Henyey-Greenstein phase anisotropy parameter in `(-1, 1)`.
    pub mie_g: f32,
    /// Atmospheric turbidity multiplier (`>= 1.0`).
    pub turbidity: f32,
    /// Chappuis-band ozone absorption coefficients (RGB, m⁻¹).
    pub ozone_absorption: Vec3,
    /// Diffuse linear albedo of the lower hemisphere (ground bounce).
    pub ground_albedo: Vec3,
    /// Linear exposure scale applied to sky radiance output.
    pub exposure: f32,
}

impl Default for SkyPassConfig {
    fn default() -> Self {
        Self::clear_day()
    }
}

impl SkyPassConfig {
    /// Crisp midday clear sky with sun elevated at ~45°.
    #[must_use]
    pub fn clear_day() -> Self {
        Self {
            sun_direction: Vec3::new(0.45, 0.72, 0.53).normalize(),
            sun_color: Vec3::new(1.0, 0.96, 0.90),
            sun_intensity: 20.0,
            sun_angular_radius_rad: DEFAULT_SUN_ANGULAR_RADIUS_RAD,
            rayleigh_coefficients: Vec3::new(5.8e-6, 1.35e-5, 3.31e-5),
            rayleigh_scale_height: 8_000.0,
            mie_coefficient: 2.1e-5,
            mie_scale_height: 1_200.0,
            mie_g: 0.78,
            turbidity: 2.2,
            ozone_absorption: Vec3::new(0.65e-6, 1.88e-6, 0.085e-6),
            ground_albedo: Vec3::new(0.18, 0.17, 0.15),
            exposure: 1.0,
        }
    }

    /// Low-angle warm golden hour sky with heightened aerosol scattering.
    #[must_use]
    pub fn golden_hour() -> Self {
        Self {
            sun_direction: Vec3::new(0.88, 0.16, 0.45).normalize(),
            sun_color: Vec3::new(1.0, 0.76, 0.50),
            sun_intensity: 18.0,
            turbidity: 4.5,
            mie_g: 0.82,
            mie_coefficient: 3.4e-5,
            ..Self::clear_day()
        }
    }

    /// Hazy overcast sky with strong isotropic Mie scattering.
    #[must_use]
    pub fn overcast() -> Self {
        Self {
            sun_direction: Vec3::new(0.2, 0.88, 0.43).normalize(),
            sun_color: Vec3::new(0.92, 0.94, 0.98),
            sun_intensity: 10.0,
            turbidity: 9.0,
            mie_coefficient: 8.0e-5,
            mie_g: 0.45,
            ground_albedo: Vec3::new(0.14, 0.14, 0.15),
            ..Self::clear_day()
        }
    }

    /// Civil twilight / dusk sky with sun just above the horizon.
    #[must_use]
    pub fn dusk() -> Self {
        Self {
            sun_direction: Vec3::new(-0.92, 0.04, 0.39).normalize(),
            sun_color: Vec3::new(1.0, 0.55, 0.32),
            sun_intensity: 12.0,
            turbidity: 3.8,
            mie_g: 0.84,
            ground_albedo: Vec3::new(0.08, 0.08, 0.10),
            ..Self::clear_day()
        }
    }

    /// Validates all physical parameters before packing or baking.
    pub fn validate(&self) -> Result<(), SkyPassError> {
        let len_sq = self.sun_direction.length_squared();
        if !len_sq.is_finite() || len_sq < 1e-12 {
            return Err(SkyPassError::InvalidSunDirection);
        }
        if !is_finite_non_neg_vec3(self.sun_color) {
            return Err(SkyPassError::InvalidSunColor);
        }
        if !self.sun_intensity.is_finite() || self.sun_intensity < 0.0 {
            return Err(SkyPassError::InvalidSunIntensity);
        }
        if !self.sun_angular_radius_rad.is_finite() || self.sun_angular_radius_rad <= 0.0 {
            return Err(SkyPassError::InvalidSunAngularRadius);
        }
        if !is_finite_non_neg_vec3(self.rayleigh_coefficients) {
            return Err(SkyPassError::InvalidRayleighCoefficients);
        }
        if !self.mie_coefficient.is_finite() || self.mie_coefficient < 0.0 {
            return Err(SkyPassError::InvalidMieCoefficient);
        }
        if !self.rayleigh_scale_height.is_finite()
            || self.rayleigh_scale_height <= 0.0
            || !self.mie_scale_height.is_finite()
            || self.mie_scale_height <= 0.0
        {
            return Err(SkyPassError::InvalidScaleHeight);
        }
        if !self.mie_g.is_finite() || self.mie_g.abs() >= 1.0 {
            return Err(SkyPassError::InvalidMieAnisotropy);
        }
        if !self.turbidity.is_finite() || self.turbidity < 1.0 {
            return Err(SkyPassError::InvalidTurbidity);
        }
        if !is_finite_non_neg_vec3(self.ozone_absorption) {
            return Err(SkyPassError::InvalidOzoneAbsorption);
        }
        if !is_finite_unit_vec3(self.ground_albedo) {
            return Err(SkyPassError::InvalidGroundAlbedo);
        }
        if !self.exposure.is_finite() || self.exposure <= 0.0 {
            return Err(SkyPassError::InvalidExposure);
        }
        Ok(())
    }

    /// Returns a normalized copy of `sun_direction`.
    #[must_use]
    pub fn normalized_sun_dir(&self) -> Vec3 {
        self.sun_direction.normalize_or(Vec3::Y)
    }
}

/// WGSL-aligned 128-byte uniform block for the analytical sky shader.
///
/// Layout matches 8 consecutive `vec4<f32>` fields:
/// 0. `sun_dir_intensity`: `[sun.x, sun.y, sun.z, sun_intensity]`
/// 1. `sun_color_radius`: `[color.r, color.g, color.b, sun_angular_radius_rad]`
/// 2. `rayleigh_scale`: `[beta_r.r, beta_r.g, beta_r.b, rayleigh_scale_height]`
/// 3. `mie_params`: `[mie_coefficient, mie_scale_height, mie_g, turbidity]`
/// 4. `ozone_exposure`: `[ozone.r, ozone.g, ozone.b, exposure]`
/// 5. `ground_albedo_pad`: `[ground.r, ground.g, ground.b, 0.0]`
/// 6. `derived_phase`: `[cos_sun_radius, one_minus_g2, one_plus_g2, 2.0 * g]`
/// 7. `reserved`: `[0.0, 0.0, 0.0, 0.0]`
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SkyUniform {
    pub sun_dir_intensity: [f32; 4],
    pub sun_color_radius: [f32; 4],
    pub rayleigh_scale: [f32; 4],
    pub mie_params: [f32; 4],
    pub ozone_exposure: [f32; 4],
    pub ground_albedo_pad: [f32; 4],
    pub derived_phase: [f32; 4],
    pub reserved: [f32; 4],
}

impl SkyUniform {
    /// Exact serialized byte size matching `SKY_UNIFORM_SIZE_BYTES`.
    pub const SIZE_BYTES: usize = SKY_UNIFORM_SIZE_BYTES;

    /// Packs a validated [`SkyPassConfig`] into a GPU-ready [`SkyUniform`].
    pub fn try_pack(config: &SkyPassConfig) -> Result<Self, SkyPassError> {
        config.validate()?;
        Ok(Self::pack_unchecked(config))
    }

    /// Packs a [`SkyPassConfig`] without running validation.
    #[must_use]
    pub fn pack_unchecked(config: &SkyPassConfig) -> Self {
        let sun = config.normalized_sun_dir();
        let g = config.mie_g.clamp(-0.999, 0.999);
        let g2 = g * g;
        let cos_sun_radius = config.sun_angular_radius_rad.cos();

        Self {
            sun_dir_intensity: [sun.x, sun.y, sun.z, config.sun_intensity],
            sun_color_radius: [
                config.sun_color.x,
                config.sun_color.y,
                config.sun_color.z,
                config.sun_angular_radius_rad,
            ],
            rayleigh_scale: [
                config.rayleigh_coefficients.x,
                config.rayleigh_coefficients.y,
                config.rayleigh_coefficients.z,
                config.rayleigh_scale_height,
            ],
            mie_params: [
                config.mie_coefficient,
                config.mie_scale_height,
                g,
                config.turbidity,
            ],
            ozone_exposure: [
                config.ozone_absorption.x,
                config.ozone_absorption.y,
                config.ozone_absorption.z,
                config.exposure,
            ],
            ground_albedo_pad: [
                config.ground_albedo.x,
                config.ground_albedo.y,
                config.ground_albedo.z,
                0.0,
            ],
            derived_phase: [cos_sun_radius, 1.0 - g2, 1.0 + g2, 2.0 * g],
            reserved: [0.0; 4],
        }
    }

    /// Returns the uniform contents as 8 `vec4<f32>` rows.
    #[must_use]
    pub const fn as_vec4_array(&self) -> [[f32; 4]; 8] {
        [
            self.sun_dir_intensity,
            self.sun_color_radius,
            self.rayleigh_scale,
            self.mie_params,
            self.ozone_exposure,
            self.ground_albedo_pad,
            self.derived_phase,
            self.reserved,
        ]
    }

    /// Serializes the uniform to 128 little-endian bytes for GPU upload.
    #[must_use]
    pub fn to_le_bytes(&self) -> [u8; SKY_UNIFORM_SIZE_BYTES] {
        let mut out = [0u8; SKY_UNIFORM_SIZE_BYTES];
        let rows = self.as_vec4_array();
        let mut offset = 0usize;
        for row in rows {
            for val in row {
                let bytes = val.to_le_bytes();
                out[offset..offset + 4].copy_from_slice(&bytes);
                offset += 4;
            }
        }
        out
    }

    /// Extracts the normalized sun direction vector from the packed uniform.
    #[must_use]
    pub const fn sun_direction(&self) -> Vec3 {
        Vec3::new(
            self.sun_dir_intensity[0],
            self.sun_dir_intensity[1],
            self.sun_dir_intensity[2],
        )
    }
}

/// Stateful uniform packer that tracks dirty state for `SceneRenderer`.
#[derive(Debug, Clone)]
pub struct SkyPassUniformPacker {
    config: SkyPassConfig,
    uniform: SkyUniform,
    dirty: bool,
    revision: u64,
}

impl SkyPassUniformPacker {
    /// Creates a new packer initialized with a validated config.
    pub fn new(config: SkyPassConfig) -> Result<Self, SkyPassError> {
        let uniform = SkyUniform::try_pack(&config)?;
        Ok(Self {
            config,
            uniform,
            dirty: true,
            revision: 1,
        })
    }

    /// Updates the configuration and marks the uniform dirty if it changed.
    ///
    /// Returns `Ok(true)` if the packed uniform changed, or `Ok(false)` if it
    /// matched the previous configuration.
    pub fn update(&mut self, config: SkyPassConfig) -> Result<bool, SkyPassError> {
        config.validate()?;
        if config == self.config {
            return Ok(false);
        }
        self.uniform = SkyUniform::pack_unchecked(&config);
        self.config = config;
        self.dirty = true;
        self.revision = self.revision.saturating_add(1);
        Ok(true)
    }

    /// Returns whether the uniform has not yet been flushed to the GPU.
    #[must_use]
    pub const fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Returns the monotonically increasing update revision counter.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Returns the current validated configuration.
    #[must_use]
    pub const fn config(&self) -> &SkyPassConfig {
        &self.config
    }

    /// Returns the current packed uniform.
    #[must_use]
    pub const fn uniform(&self) -> &SkyUniform {
        &self.uniform
    }

    /// Consumes the dirty flag and returns the bytes to upload if dirty.
    pub fn take_dirty_bytes(&mut self) -> Option<[u8; SKY_UNIFORM_SIZE_BYTES]> {
        if !self.dirty {
            return None;
        }
        self.dirty = false;
        Some(self.uniform.to_le_bytes())
    }
}

/// CPU-side equirectangular HDR RGBA float sky lookup table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EquirectSkyLut {
    /// Horizontal texel count (azimuth).
    pub width: u32,
    /// Vertical texel count (zenith angle).
    pub height: u32,
    /// Row-major linear HDR RGBA pixels (`[r, g, b, 1.0]`).
    pub pixels: Vec<[f32; 4]>,
}

impl EquirectSkyLut {
    /// Converts equirectangular UV coordinates (`u`, `v` in `[0, 1]`) to a unit
    /// direction vector (+Y up).
    ///
    /// - `u = 0` maps to `+X`, increasing counter-clockwise around `+Y`.
    /// - `v = 0` maps to `+Y` (zenith), `v = 0.5` to the horizon, `v = 1` to `-Y` (nadir).
    #[must_use]
    pub fn uv_to_direction(u: f32, v: f32) -> Vec3 {
        let phi = u * TAU;
        let theta = v.clamp(0.0, 1.0) * PI;
        let sin_theta = theta.sin();
        let cos_theta = theta.cos();
        Vec3::new(sin_theta * phi.cos(), cos_theta, sin_theta * phi.sin()).normalize_or(Vec3::Y)
    }

    /// Converts a direction vector (+Y up) to equirectangular UV coordinates
    /// in `[0, 1] × [0, 1]`.
    #[must_use]
    pub fn direction_to_uv(dir: Vec3) -> [f32; 2] {
        let d = dir.normalize_or(Vec3::Y);
        let phi = d.z.atan2(d.x).rem_euclid(TAU);
        let theta = d.y.clamp(-1.0, 1.0).acos();
        [phi / TAU, theta * FRAC_1_PI]
    }

    /// Samples the LUT with nearest-neighbor filtering for a world direction.
    #[must_use]
    pub fn sample_nearest(&self, dir: Vec3) -> Vec3 {
        let [u, v] = Self::direction_to_uv(dir);
        let w = self.width as usize;
        let h = self.height as usize;
        let x = ((u.rem_euclid(1.0) * self.width as f32) as usize).min(w - 1);
        let y = ((v.clamp(0.0, 1.0) * (self.height - 1) as f32).round() as usize).min(h - 1);
        let p = self.pixels[y * w + x];
        Vec3::new(p[0], p[1], p[2])
    }

    /// Samples the LUT with bilinear filtering, wrapping horizontally in `u`
    /// and clamping vertically in `v`.
    #[must_use]
    pub fn sample_bilinear(&self, dir: Vec3) -> Vec3 {
        let [u, v] = Self::direction_to_uv(dir);
        let w = self.width as usize;
        let h = self.height as usize;

        let fx = u.rem_euclid(1.0) * self.width as f32 - 0.5;
        let fy =
            (v.clamp(0.0, 1.0) * (self.height - 1) as f32).clamp(0.0, (self.height - 1) as f32);

        let x0_i = fx.floor() as isize;
        let x0 = x0_i.rem_euclid(w as isize) as usize;
        let x1 = (x0 + 1) % w;
        let tx = fx - fx.floor();

        let y0 = (fy.floor() as usize).min(h - 1);
        let y1 = (y0 + 1).min(h - 1);
        let ty = fy - fy.floor();

        let p00 = Vec3::from_slice(&self.pixels[y0 * w + x0][..3]);
        let p10 = Vec3::from_slice(&self.pixels[y0 * w + x1][..3]);
        let p01 = Vec3::from_slice(&self.pixels[y1 * w + x0][..3]);
        let p11 = Vec3::from_slice(&self.pixels[y1 * w + x1][..3]);

        let top = p00.lerp(p10, tx);
        let bot = p01.lerp(p11, tx);
        top.lerp(bot, ty)
    }

    /// Packs the HDR RGBA pixels as little-endian bytes for an `Rgba32Float` texture.
    #[must_use]
    pub fn to_rgba_f32_le_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.pixels.len() * 16);
        for px in &self.pixels {
            for ch in px {
                bytes.extend_from_slice(&ch.to_le_bytes());
            }
        }
        bytes
    }

    /// Tone-maps the HDR LUT using simple Reinhard + sRGB encoding into RGBA8 bytes.
    #[must_use]
    pub fn to_rgba8_srgb(&self, tone_map_exposure: f32) -> Vec<u8> {
        let exposure = tone_map_exposure.max(0.0);
        let mut out = Vec::with_capacity(self.pixels.len() * 4);
        for px in &self.pixels {
            for ch in &px[..3] {
                let exposed = (ch * exposure).max(0.0);
                let mapped = exposed / (1.0 + exposed);
                let srgb = linear_to_srgb(mapped);
                out.push((srgb * 255.0).round().clamp(0.0, 255.0) as u8);
            }
            out.push(255);
        }
        out
    }

    /// Computes the unweighted average Rec.709 luminance across all texels.
    #[must_use]
    pub fn average_luminance(&self) -> f32 {
        if self.pixels.is_empty() {
            return 0.0;
        }
        let sum: f32 = self
            .pixels
            .iter()
            .map(|p| luminance_rec709(Vec3::new(p[0], p[1], p[2])))
            .sum();
        sum / self.pixels.len() as f32
    }

    /// Computes the maximum Rec.709 luminance across all texels.
    #[must_use]
    pub fn peak_luminance(&self) -> f32 {
        self.pixels
            .iter()
            .map(|p| luminance_rec709(Vec3::new(p[0], p[1], p[2])))
            .fold(0.0_f32, f32::max)
    }
}

/// Rayleigh scattering phase function normalized over the unit sphere.
#[must_use]
pub fn rayleigh_phase(cos_theta: f32) -> f32 {
    let c = cos_theta.clamp(-1.0, 1.0);
    (3.0 / (16.0 * PI)) * (1.0 + c * c)
}

/// Henyey-Greenstein Mie scattering phase function normalized over the unit sphere.
#[must_use]
pub fn mie_phase_hg(cos_theta: f32, g: f32) -> f32 {
    let c = cos_theta.clamp(-1.0, 1.0);
    let g_clamped = g.clamp(-0.999, 0.999);
    let g2 = g_clamped * g_clamped;
    let denom = (1.0 + g2 - 2.0 * g_clamped * c).max(1e-6);
    (1.0 - g2) / (4.0 * PI * denom * denom.sqrt())
}

/// Smooth Chapman-inspired relative optical depth factor along a ray with
/// vertical component `zenith_cos` for an exponential atmosphere layer.
#[must_use]
pub fn optical_depth_factor(zenith_cos: f32, scale_height: f32) -> f32 {
    let h = scale_height.max(1.0);
    let c = zenith_cos.max(0.02);
    // At zenith (c = 1.0) this evaluates to ~h; near horizon it saturates smoothly.
    let r_over_h = PLANET_RADIUS_M / h;
    let inv_airmass = c + 0.15 * (c * r_over_h.sqrt() * 0.015).powf(0.5);
    let airmass = (1.0 / inv_airmass.max(0.025)).min(40.0);
    airmass * h
}

/// Evaluates analytical Rayleigh/Mie sky radiance (linear HDR) for a view direction.
#[must_use]
pub fn evaluate_sky_radiance(dir: Vec3, config: &SkyPassConfig) -> Vec3 {
    let view_dir = dir.normalize_or(Vec3::Y);
    let sun_dir = config.normalized_sun_dir();

    // Lower hemisphere: blend diffuse ground bounce lit by the sun elevation.
    if view_dir.y < 0.0 {
        let horizon_sample = evaluate_upper_sky(
            Vec3::new(view_dir.x, 0.0, view_dir.z).normalize_or(Vec3::X),
            sun_dir,
            config,
            false,
        );
        let sun_wrap = (sun_dir.y * 0.8 + 0.2).clamp(0.05, 1.0);
        let ground =
            config.ground_albedo * config.sun_color * (sun_wrap * config.sun_intensity * 0.08);
        let t = (-view_dir.y * 4.0).clamp(0.0, 1.0);
        return horizon_sample.lerp(ground * config.exposure, t);
    }

    evaluate_upper_sky(view_dir, sun_dir, config, true)
}

/// Bakes an equirectangular HDR sky LUT of size `width × height`.
pub fn bake_equirectangular_lut(
    config: &SkyPassConfig,
    width: u32,
    height: u32,
) -> Result<EquirectSkyLut, SkyPassError> {
    config.validate()?;
    if width == 0 || height == 0 {
        return Err(SkyPassError::InvalidLutDimensions);
    }

    let total = (width as usize) * (height as usize);
    let mut pixels = Vec::with_capacity(total);
    let inv_w = 1.0 / width as f32;
    let inv_h_minus_1 = if height > 1 {
        1.0 / (height - 1) as f32
    } else {
        0.0
    };

    for y in 0..height {
        let v = if height > 1 {
            y as f32 * inv_h_minus_1
        } else {
            0.5
        };
        for x in 0..width {
            let u = (x as f32 + 0.5) * inv_w;
            let dir = EquirectSkyLut::uv_to_direction(u, v);
            let rad = evaluate_sky_radiance(dir, config);
            pixels.push([rad.x, rad.y, rad.z, 1.0]);
        }
    }

    Ok(EquirectSkyLut {
        width,
        height,
        pixels,
    })
}

fn evaluate_upper_sky(
    view_dir: Vec3,
    sun_dir: Vec3,
    config: &SkyPassConfig,
    include_sun_disc: bool,
) -> Vec3 {
    let cos_theta = view_dir.dot(sun_dir).clamp(-1.0, 1.0);

    let beta_r = config.rayleigh_coefficients;
    let beta_m = Vec3::splat(config.mie_coefficient * config.turbidity);
    let beta_o = config.ozone_absorption;

    let od_r_view = optical_depth_factor(view_dir.y, config.rayleigh_scale_height);
    let od_m_view = optical_depth_factor(view_dir.y, config.mie_scale_height);
    let od_r_sun = optical_depth_factor(sun_dir.y, config.rayleigh_scale_height);
    let od_m_sun = optical_depth_factor(sun_dir.y, config.mie_scale_height);

    // Beer-Lambert transmittance along combined optical path.
    let tau_view = beta_r * od_r_view + beta_m * od_m_view * 1.11 + beta_o * od_r_view;
    let tau_sun = beta_r * od_r_sun + beta_m * od_m_sun * 1.11 + beta_o * od_r_sun;

    let t_view = Vec3::new(
        (-tau_view.x).exp(),
        (-tau_view.y).exp(),
        (-tau_view.z).exp(),
    );
    let t_sun = Vec3::new((-tau_sun.x).exp(), (-tau_sun.y).exp(), (-tau_sun.z).exp());

    let p_r = rayleigh_phase(cos_theta);
    let p_m = mie_phase_hg(cos_theta, config.mie_g);

    // Effective scattering weighted by view attenuation to keep horizon finite and warm.
    let in_scatter_r = beta_r * p_r * od_r_view;
    let in_scatter_m = beta_m * p_m * od_m_view;

    let sun_fade = ((sun_dir.y + 0.12) / 0.25).clamp(0.0, 1.0);
    let mut radiance = (in_scatter_r + in_scatter_m)
        * t_sun
        * (Vec3::ONE - t_view).max(Vec3::splat(0.15))
        * config.sun_color
        * config.sun_intensity
        * sun_fade;

    // Subtle twilight/zenith ambient floor so the sky never collapses to hard zero.
    radiance +=
        Vec3::new(0.008, 0.014, 0.028) * (0.3 + 0.7 * view_dir.y.max(0.0)) * (0.2 + 0.8 * sun_fade);

    // Limb-darkened solar disc when sun is above the horizon.
    if include_sun_disc && sun_dir.y > -config.sun_angular_radius_rad {
        let cos_radius = config.sun_angular_radius_rad.cos();
        if cos_theta >= cos_radius {
            let mu = ((cos_theta - cos_radius) / (1.0 - cos_radius).max(1e-7))
                .clamp(0.0, 1.0)
                .sqrt();
            let limb = 0.4 + 0.6 * mu;
            radiance += config.sun_color * t_view * t_sun * config.sun_intensity * 3.0 * limb;
        }
    }

    (radiance * config.exposure).max(Vec3::ZERO)
}

#[inline]
fn is_finite_non_neg_vec3(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite() && v.x >= 0.0 && v.y >= 0.0 && v.z >= 0.0
}

#[inline]
fn is_finite_unit_vec3(v: Vec3) -> bool {
    is_finite_non_neg_vec3(v) && v.x <= 1.0 && v.y <= 1.0 && v.z <= 1.0
}

#[inline]
fn luminance_rec709(rgb: Vec3) -> f32 {
    rgb.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

#[inline]
fn linear_to_srgb(x: f32) -> f32 {
    if x <= 0.003_130_8 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_size_and_alignment_are_128_bytes() {
        assert_eq!(std::mem::size_of::<SkyUniform>(), SKY_UNIFORM_SIZE_BYTES);
        assert_eq!(SkyUniform::SIZE_BYTES, 128);
        assert_eq!(std::mem::size_of::<SkyUniform>() % 16, 0);
    }

    #[test]
    fn uniform_pack_and_le_bytes_round_trip() {
        let cfg = SkyPassConfig::clear_day();
        let uniform = SkyUniform::try_pack(&cfg).expect("clear_day should validate");
        let bytes = uniform.to_le_bytes();
        assert_eq!(bytes.len(), SKY_UNIFORM_SIZE_BYTES);

        let read_f32 = |idx: usize| -> f32 {
            let start = idx * 4;
            f32::from_le_bytes([
                bytes[start],
                bytes[start + 1],
                bytes[start + 2],
                bytes[start + 3],
            ])
        };

        let expected_sun = cfg.normalized_sun_dir();
        assert!((read_f32(0) - expected_sun.x).abs() < 1e-6);
        assert!((read_f32(1) - expected_sun.y).abs() < 1e-6);
        assert!((read_f32(2) - expected_sun.z).abs() < 1e-6);
        assert!((read_f32(3) - cfg.sun_intensity).abs() < 1e-6);
        assert!((read_f32(12) - cfg.mie_coefficient).abs() < 1e-9);
        assert!((read_f32(14) - cfg.mie_g).abs() < 1e-6);
        assert!((read_f32(15) - cfg.turbidity).abs() < 1e-6);
        assert!((read_f32(19) - cfg.exposure).abs() < 1e-6);
        assert_eq!(read_f32(28), 0.0);
        assert_eq!(uniform.sun_direction(), expected_sun);
    }

    #[test]
    fn presets_validate_and_are_distinct() {
        let clear = SkyPassConfig::clear_day();
        let golden = SkyPassConfig::golden_hour();
        let overcast = SkyPassConfig::overcast();
        let dusk = SkyPassConfig::dusk();

        assert!(clear.validate().is_ok());
        assert!(golden.validate().is_ok());
        assert!(overcast.validate().is_ok());
        assert!(dusk.validate().is_ok());

        assert_ne!(clear, golden);
        assert_ne!(golden, overcast);
        assert_ne!(overcast, dusk);
    }

    #[test]
    fn config_validation_rejects_invalid_inputs() {
        let mut cfg = SkyPassConfig::clear_day();
        cfg.sun_direction = Vec3::ZERO;
        assert_eq!(cfg.validate(), Err(SkyPassError::InvalidSunDirection));

        let mut cfg = SkyPassConfig::clear_day();
        cfg.sun_intensity = -1.0;
        assert_eq!(cfg.validate(), Err(SkyPassError::InvalidSunIntensity));

        let mut cfg = SkyPassConfig::clear_day();
        cfg.sun_color = Vec3::new(1.0, f32::NAN, 1.0);
        assert_eq!(cfg.validate(), Err(SkyPassError::InvalidSunColor));

        let mut cfg = SkyPassConfig::clear_day();
        cfg.sun_angular_radius_rad = 0.0;
        assert_eq!(cfg.validate(), Err(SkyPassError::InvalidSunAngularRadius));

        let mut cfg = SkyPassConfig::clear_day();
        cfg.rayleigh_scale_height = -10.0;
        assert_eq!(cfg.validate(), Err(SkyPassError::InvalidScaleHeight));

        let mut cfg = SkyPassConfig::clear_day();
        cfg.mie_g = 1.0;
        assert_eq!(cfg.validate(), Err(SkyPassError::InvalidMieAnisotropy));

        let mut cfg = SkyPassConfig::clear_day();
        cfg.turbidity = 0.5;
        assert_eq!(cfg.validate(), Err(SkyPassError::InvalidTurbidity));

        let mut cfg = SkyPassConfig::clear_day();
        cfg.ground_albedo = Vec3::new(1.2, 0.2, 0.2);
        assert_eq!(cfg.validate(), Err(SkyPassError::InvalidGroundAlbedo));

        let mut cfg = SkyPassConfig::clear_day();
        cfg.exposure = 0.0;
        assert_eq!(cfg.validate(), Err(SkyPassError::InvalidExposure));
    }

    #[test]
    fn serde_json_round_trip() {
        let cfg = SkyPassConfig::golden_hour();
        let json = serde_json::to_string(&cfg).expect("serialize config");
        let decoded: SkyPassConfig = serde_json::from_str(&json).expect("deserialize config");
        assert_eq!(cfg, decoded);

        let uniform = SkyUniform::try_pack(&cfg).expect("pack");
        let u_json = serde_json::to_string(&uniform).expect("serialize uniform");
        let u_decoded: SkyUniform = serde_json::from_str(&u_json).expect("deserialize uniform");
        assert_eq!(uniform, u_decoded);
    }

    #[test]
    fn phase_functions_behave_physically() {
        // Rayleigh is symmetric forward and backward.
        let r_fwd = rayleigh_phase(1.0);
        let r_back = rayleigh_phase(-1.0);
        let r_side = rayleigh_phase(0.0);
        assert!((r_fwd - r_back).abs() < 1e-6);
        assert!(r_fwd > r_side);

        // Henyey-Greenstein with g > 0 peaks sharply in the forward direction.
        let m_fwd = mie_phase_hg(1.0, 0.8);
        let m_side = mie_phase_hg(0.0, 0.8);
        let m_back = mie_phase_hg(-1.0, 0.8);
        assert!(m_fwd > m_side);
        assert!(m_side > m_back);

        // Isotropic limit g = 0 equals 1 / (4 * pi).
        let iso = mie_phase_hg(0.35, 0.0);
        assert!((iso - 1.0 / (4.0 * PI)).abs() < 1e-6);
    }

    #[test]
    fn equirect_uv_direction_round_trip() {
        let dirs = [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Z,
            Vec3::NEG_Z,
            Vec3::new(0.6, 0.6, 0.52).normalize(),
            Vec3::new(-0.4, -0.5, 0.77).normalize(),
        ];
        for dir in dirs {
            let [u, v] = EquirectSkyLut::direction_to_uv(dir);
            let reconstructed = EquirectSkyLut::uv_to_direction(u, v);
            assert!(
                dir.dot(reconstructed) > 0.9999,
                "round-trip mismatch for {dir:?}: got {reconstructed:?}"
            );
        }

        // Zenith and nadir poles map cleanly.
        assert!(EquirectSkyLut::uv_to_direction(0.0, 0.0).y > 0.9999);
        assert!(EquirectSkyLut::uv_to_direction(0.0, 1.0).y < -0.9999);
    }

    #[test]
    fn bake_equirect_lut_produces_valid_hdr_data() {
        let cfg = SkyPassConfig::clear_day();
        assert!(matches!(
            bake_equirectangular_lut(&cfg, 0, 16),
            Err(SkyPassError::InvalidLutDimensions)
        ));

        let lut = bake_equirectangular_lut(&cfg, 32, 16).expect("bake LUT");
        assert_eq!(lut.width, 32);
        assert_eq!(lut.height, 16);
        assert_eq!(lut.pixels.len(), 32 * 16);

        for px in &lut.pixels {
            assert!(px[0].is_finite() && px[0] >= 0.0);
            assert!(px[1].is_finite() && px[1] >= 0.0);
            assert!(px[2].is_finite() && px[2] >= 0.0);
            assert_eq!(px[3], 1.0);
        }

        assert!(lut.average_luminance() > 0.0);
        assert!(lut.peak_luminance() >= lut.average_luminance());

        let f32_bytes = lut.to_rgba_f32_le_bytes();
        assert_eq!(f32_bytes.len(), 32 * 16 * 16);

        let rgba8 = lut.to_rgba8_srgb(1.0);
        assert_eq!(rgba8.len(), 32 * 16 * 4);
        assert!(rgba8.as_chunks::<4>().0.iter().all(|px| px[3] == 255));
    }

    #[test]
    fn clear_day_zenith_is_bluer_and_sun_dir_is_brighter() {
        let cfg = SkyPassConfig::clear_day();
        let zenith = evaluate_sky_radiance(Vec3::Y, &cfg);
        assert!(
            zenith.z > zenith.x,
            "zenith should be bluer than red: {zenith:?}"
        );

        let sun_dir = cfg.normalized_sun_dir();
        let sun_rad = evaluate_sky_radiance(sun_dir, &cfg);
        let anti_sun_rad = evaluate_sky_radiance(Vec3::new(-sun_dir.x, 0.2, -sun_dir.z), &cfg);
        assert!(luminance_rec709(sun_rad) > luminance_rec709(anti_sun_rad));
    }

    #[test]
    fn bilinear_sampling_is_finite_and_wraps_seam() {
        let cfg = SkyPassConfig::golden_hour();
        let lut = bake_equirectangular_lut(&cfg, 32, 16).expect("bake");
        let near_seam_pos = EquirectSkyLut::uv_to_direction(0.001, 0.4);
        let near_seam_neg = EquirectSkyLut::uv_to_direction(0.999, 0.4);

        let s_pos = lut.sample_bilinear(near_seam_pos);
        let s_neg = lut.sample_bilinear(near_seam_neg);
        assert!(
            (s_pos - s_neg).length() < 0.05,
            "seam mismatch: {s_pos:?} vs {s_neg:?}"
        );

        let n = lut.sample_nearest(Vec3::Y);
        assert!(n.is_finite());
    }

    #[test]
    fn uniform_packer_tracks_dirty_state_and_revision() {
        let mut packer = SkyPassUniformPacker::new(SkyPassConfig::clear_day()).expect("packer");
        assert!(packer.is_dirty());
        assert_eq!(packer.revision(), 1);

        let first_bytes = packer.take_dirty_bytes();
        assert!(first_bytes.is_some());
        assert!(!packer.is_dirty());
        assert!(packer.take_dirty_bytes().is_none());

        // Identical update should not flip dirty or increment revision.
        let changed = packer
            .update(SkyPassConfig::clear_day())
            .expect("same update");
        assert!(!changed);
        assert!(!packer.is_dirty());
        assert_eq!(packer.revision(), 1);

        // Changed update flips dirty and increments revision.
        let changed = packer.update(SkyPassConfig::dusk()).expect("dusk update");
        assert!(changed);
        assert!(packer.is_dirty());
        assert_eq!(packer.revision(), 2);
        assert!(packer.take_dirty_bytes().is_some());
    }
}
