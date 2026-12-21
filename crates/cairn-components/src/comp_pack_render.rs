//! Rendering, atmosphere, and camera-effect ECS components.
//!
//! Contains six standalone, serde-serializable components:
//! - [`WaterVolumeComponent`]
//! - [`VolumetricFogComponent`]
//! - [`SkyBoxComponent`]
//! - [`SunMoonComponent`]
//! - [`ScreenShakeComponent`]
//! - [`DepthOfFieldComponent`]

use std::f32::consts::{PI, TAU};

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Distance falloff curve used by [`VolumetricFogComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum FogFalloffMode {
    /// Constant density exponential extinction (`exp(-d * density)`).
    Exponential,
    /// Squared exponential extinction (`exp(-(d * density)^2)`).
    #[default]
    ExponentialSquared,
    /// Linear ramp between `start_distance` and `end_distance`.
    Linear,
    /// Exponential extinction modulated by world-space height falloff.
    HeightBased,
}

/// Source mode used by [`SkyBoxComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SkyBoxMode {
    /// Analytic zenith-to-horizon-to-ground gradient sky.
    #[default]
    Procedural,
    /// Six-face cubemap texture asset.
    Cubemap,
    /// Latitude-longitude equirectangular HDR/LDR texture asset.
    Equirectangular,
    /// Flat solid color background derived from `zenith_color`.
    SolidColor,
}

/// Focus strategy used by [`DepthOfFieldComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DepthOfFieldFocusMode {
    /// Fixed focus distance controlled directly by `focus_distance`.
    #[default]
    Manual,
    /// Smoothly tracks `target_focus_distance` (e.g., center-screen raycast).
    AutoFocus,
    /// Smoothly tracks a referenced entity identified by `target_entity_id`.
    TargetEntity,
}

/// Axis-aligned water volume with wave height sampling, optical absorption,
/// and basic buoyancy queries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WaterVolumeComponent {
    /// Whether this water volume is active for rendering and queries.
    pub enabled: bool,
    /// Half-extents of the volume along world X, Y, and Z axes (in meters).
    pub half_extents: Vec3,
    /// Linear RGB tint near the water surface (shallow water).
    pub surface_color: Vec3,
    /// Linear RGB tint at depth (deep water).
    pub deep_color: Vec3,
    /// Base surface opacity in `[0.0, 1.0]`.
    pub opacity: f32,
    /// Index of refraction (`1.333` for pure water).
    pub ior: f32,
    /// Depth in meters over which Beer-Lambert absorption transitions to `deep_color`.
    pub absorption_depth: f32,
    /// Peak vertical wave displacement in meters.
    pub wave_amplitude: f32,
    /// Spatial wave frequency in radians per meter.
    pub wave_frequency: f32,
    /// Wave phase propagation speed in radians per second.
    pub wave_speed: f32,
    /// Horizontal unit direction of primary wave travel (X, Z).
    pub wave_direction: Vec2,
    /// Surface current velocity (X, Z) in meters per second.
    pub flow_velocity: Vec2,
    /// Fluid mass density in kg/m^3 (`1000.0` for freshwater, `1025.0` for seawater).
    pub density: f32,
    /// Linear hydrodynamic drag coefficient applied to submerged bodies.
    pub drag: f32,
    /// Intensity multiplier for projected underwater caustics.
    pub caustics_intensity: f32,
    /// Wave/shoreline height threshold in `[0.0, 1.0]` where foam begins.
    pub foam_threshold: f32,
    /// Accumulated simulation time in seconds for animated waves.
    pub elapsed_time: f32,
}

impl Default for WaterVolumeComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            half_extents: Vec3::new(25.0, 4.0, 25.0),
            surface_color: Vec3::new(0.14, 0.52, 0.62),
            deep_color: Vec3::new(0.02, 0.10, 0.20),
            opacity: 0.85,
            ior: 1.333,
            absorption_depth: 8.0,
            wave_amplitude: 0.15,
            wave_frequency: 0.8,
            wave_speed: 1.8,
            wave_direction: Vec2::new(1.0, 0.0),
            flow_velocity: Vec2::ZERO,
            density: 1000.0,
            drag: 0.5,
            caustics_intensity: 0.6,
            foam_threshold: 0.65,
            elapsed_time: 0.0,
        }
    }
}

impl WaterVolumeComponent {
    /// Advances the wave simulation clock by `dt` seconds.
    pub fn update(&mut self, dt: f32) {
        if !self.enabled || !dt.is_finite() || dt <= 0.0 {
            return;
        }
        self.elapsed_time += dt;
    }

    /// Returns the total axis-aligned volume in cubic meters.
    #[must_use]
    pub fn volume(&self) -> f32 {
        let size = (self.half_extents * 2.0).max(Vec3::ZERO);
        size.x * size.y * size.z
    }

    /// Returns the animated water surface Y coordinate at `world_xz` for a volume
    /// centered at `center`.
    #[must_use]
    pub fn surface_height_at(&self, center: Vec3, world_xz: Vec2) -> f32 {
        let base_surface = center.y + self.half_extents.y.max(0.0);
        if self.wave_amplitude <= 0.0 || self.wave_frequency <= 0.0 {
            return base_surface;
        }
        let dir = safe_normalize_2d(self.wave_direction, Vec2::X);
        let rel = world_xz - Vec2::new(center.x, center.z);
        let primary_phase =
            rel.dot(dir) * self.wave_frequency + self.elapsed_time * self.wave_speed;
        let perp = Vec2::new(-dir.y, dir.x);
        let secondary_phase = rel.dot(perp) * (self.wave_frequency * 1.37)
            + self.elapsed_time * (self.wave_speed * 0.73);
        let displacement =
            (primary_phase.sin() * 0.75 + secondary_phase.sin() * 0.25) * self.wave_amplitude;
        base_surface + displacement
    }

    /// Returns `true` if `point` lies inside the water volume (below the animated surface).
    #[must_use]
    pub fn contains_point(&self, center: Vec3, point: Vec3) -> bool {
        if !self.enabled {
            return false;
        }
        let hx = self.half_extents.x.max(0.0);
        let hy = self.half_extents.y.max(0.0);
        let hz = self.half_extents.z.max(0.0);
        let in_xz = (point.x - center.x).abs() <= hx && (point.z - center.z).abs() <= hz;
        if !in_xz {
            return false;
        }
        let bottom = center.y - hy;
        let top = self.surface_height_at(center, Vec2::new(point.x, point.z));
        point.y >= bottom && point.y <= top
    }

    /// Returns the depth in meters below the animated surface, or `0.0` if above water
    /// or outside the horizontal bounds.
    #[must_use]
    pub fn submerged_depth(&self, center: Vec3, point: Vec3) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        let hx = self.half_extents.x.max(0.0);
        let hz = self.half_extents.z.max(0.0);
        if (point.x - center.x).abs() > hx || (point.z - center.z).abs() > hz {
            return 0.0;
        }
        let top = self.surface_height_at(center, Vec2::new(point.x, point.z));
        (top - point.y).max(0.0)
    }

    /// Computes upward buoyancy force magnitude (`density * gravity * submerged_volume`).
    #[must_use]
    pub fn buoyancy_force(&self, submerged_volume: f32, gravity: f32) -> f32 {
        if !self.enabled || !submerged_volume.is_finite() || !gravity.is_finite() {
            return 0.0;
        }
        self.density.max(0.0) * gravity.abs() * submerged_volume.max(0.0)
    }

    /// Returns the Beer-Lambert blended water tint at a given `depth` in meters.
    #[must_use]
    pub fn color_at_depth(&self, depth: f32) -> Vec3 {
        let d = if depth.is_finite() {
            depth.max(0.0)
        } else {
            0.0
        };
        let scale = self.absorption_depth.max(1e-4);
        let transmittance = (-d / scale).exp().clamp(0.0, 1.0);
        self.deep_color.lerp(self.surface_color, transmittance)
    }

    /// Clamps parameters to valid ranges and replaces non-finite values with defaults.
    pub fn sanitize(&mut self) {
        let defaults = Self::default();
        self.half_extents = sanitize_vec3_min(self.half_extents, defaults.half_extents, 0.0);
        self.surface_color =
            sanitize_vec3_clamped(self.surface_color, defaults.surface_color, 0.0, 16.0);
        self.deep_color = sanitize_vec3_clamped(self.deep_color, defaults.deep_color, 0.0, 16.0);
        self.opacity = sanitize_clamped(self.opacity, defaults.opacity, 0.0, 1.0);
        self.ior = sanitize_clamped(self.ior, defaults.ior, 1.0, 2.5);
        self.absorption_depth =
            sanitize_min(self.absorption_depth, defaults.absorption_depth, 0.01);
        self.wave_amplitude = sanitize_min(self.wave_amplitude, defaults.wave_amplitude, 0.0);
        self.wave_frequency = sanitize_min(self.wave_frequency, defaults.wave_frequency, 0.0);
        self.wave_speed = sanitize_finite(self.wave_speed, defaults.wave_speed);
        self.wave_direction = safe_normalize_2d(self.wave_direction, defaults.wave_direction);
        self.flow_velocity = sanitize_vec2_finite(self.flow_velocity, defaults.flow_velocity);
        self.density = sanitize_min(self.density, defaults.density, 0.0);
        self.drag = sanitize_min(self.drag, defaults.drag, 0.0);
        self.caustics_intensity =
            sanitize_min(self.caustics_intensity, defaults.caustics_intensity, 0.0);
        self.foam_threshold =
            sanitize_clamped(self.foam_threshold, defaults.foam_threshold, 0.0, 1.0);
        self.elapsed_time = sanitize_min(self.elapsed_time, 0.0, 0.0);
    }
}

/// Participating-media volumetric fog configuration with extinction, height
/// falloff, Henyey-Greenstein phase scattering, and wind drift.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VolumetricFogComponent {
    /// Whether volumetric fog is active.
    pub enabled: bool,
    /// Primary in-scattering fog color (linear RGB).
    pub color: Vec3,
    /// Ambient indirect fog fill color (linear RGB).
    pub ambient_color: Vec3,
    /// Global fog density coefficient (`>= 0.0`).
    pub density: f32,
    /// Distance extinction falloff curve.
    pub falloff_mode: FogFalloffMode,
    /// Start distance in meters for linear fog.
    pub start_distance: f32,
    /// End distance in meters where linear fog reaches maximum opacity.
    pub end_distance: f32,
    /// Reference world-space Y altitude for height-based falloff.
    pub base_height: f32,
    /// Rate at which density decays above `base_height` (`>= 0.0`).
    pub height_falloff: f32,
    /// Henyey-Greenstein scattering anisotropy `g` in `[-0.99, 0.99]`.
    pub anisotropy: f32,
    /// Multiplier for directional light in-scattering.
    pub scattering_intensity: f32,
    /// Multiplier for optical extinction.
    pub extinction_scale: f32,
    /// Maximum fog opacity cap in `[0.0, 1.0]`.
    pub max_opacity: f32,
    /// Number of ray-marching integration steps per pixel.
    pub ray_march_steps: u32,
    /// Temporal reprojection blend factor in `[0.0, 1.0]`.
    pub temporal_reprojection: f32,
    /// World-space wind drift velocity in meters per second.
    pub wind_velocity: Vec3,
    /// Spatial frequency of 3D noise density variation.
    pub noise_scale: f32,
    /// Accumulated 3D noise offset driven by `wind_velocity`.
    pub noise_offset: Vec3,
}

impl Default for VolumetricFogComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            color: Vec3::new(0.68, 0.76, 0.86),
            ambient_color: Vec3::new(0.25, 0.30, 0.38),
            density: 0.015,
            falloff_mode: FogFalloffMode::ExponentialSquared,
            start_distance: 10.0,
            end_distance: 250.0,
            base_height: 0.0,
            height_falloff: 0.08,
            anisotropy: 0.55,
            scattering_intensity: 1.0,
            extinction_scale: 1.0,
            max_opacity: 1.0,
            ray_march_steps: 32,
            temporal_reprojection: 0.9,
            wind_velocity: Vec3::new(0.5, 0.0, 0.25),
            noise_scale: 0.05,
            noise_offset: Vec3::ZERO,
        }
    }
}

impl VolumetricFogComponent {
    /// Advances the animated noise offset using `wind_velocity`.
    pub fn update(&mut self, dt: f32) {
        if !self.enabled || !dt.is_finite() || dt <= 0.0 {
            return;
        }
        self.noise_offset += self.wind_velocity * dt;
    }

    /// Computes effective fog density at world altitude `world_y`.
    #[must_use]
    pub fn density_at_height(&self, world_y: f32) -> f32 {
        let base_density = self.density.max(0.0);
        if !matches!(self.falloff_mode, FogFalloffMode::HeightBased) {
            return base_density;
        }
        let delta_y = (world_y - self.base_height).max(0.0);
        base_density * (-delta_y * self.height_falloff.max(0.0)).exp()
    }

    /// Returns optical transmittance in `[0.0, 1.0]` over `distance` meters at `world_y`.
    #[must_use]
    pub fn transmittance(&self, distance: f32, world_y: f32) -> f32 {
        if !self.enabled || !distance.is_finite() || distance <= 0.0 {
            return 1.0;
        }
        let ext = self.extinction_scale.max(0.0);
        let d = distance * ext;
        match self.falloff_mode {
            FogFalloffMode::Exponential => (-d * self.density.max(0.0)).exp().clamp(0.0, 1.0),
            FogFalloffMode::ExponentialSquared => {
                let x = d * self.density.max(0.0);
                (-(x * x)).exp().clamp(0.0, 1.0)
            }
            FogFalloffMode::Linear => {
                let range = (self.end_distance - self.start_distance).max(1e-4);
                let t = ((distance - self.start_distance) / range).clamp(0.0, 1.0);
                (1.0 - t).clamp(0.0, 1.0)
            }
            FogFalloffMode::HeightBased => {
                let local_density = self.density_at_height(world_y);
                (-d * local_density).exp().clamp(0.0, 1.0)
            }
        }
    }

    /// Returns the blended fog factor in `[0.0, max_opacity]` at `distance` and `world_y`.
    #[must_use]
    pub fn fog_factor(&self, distance: f32, world_y: f32) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        let raw = 1.0 - self.transmittance(distance, world_y);
        raw.clamp(0.0, self.max_opacity.clamp(0.0, 1.0))
    }

    /// Evaluates the normalized Henyey-Greenstein phase function for `cos_theta`.
    #[must_use]
    pub fn phase_function(&self, cos_theta: f32) -> f32 {
        let g = self.anisotropy.clamp(-0.99, 0.99);
        let c = if cos_theta.is_finite() {
            cos_theta.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let g2 = g * g;
        let denom = (1.0 + g2 - 2.0 * g * c).max(1e-5);
        (1.0 - g2) / (4.0 * PI * denom.powf(1.5))
    }

    /// Blends `scene_color` with fog color according to `distance` and `world_y`.
    #[must_use]
    pub fn apply_to_color(&self, scene_color: Vec3, distance: f32, world_y: f32) -> Vec3 {
        let factor = self.fog_factor(distance, world_y);
        let fog_rgb = self.color + self.ambient_color * 0.25;
        scene_color.lerp(fog_rgb, factor)
    }

    /// Clamps parameters to valid ranges and replaces non-finite values with defaults.
    pub fn sanitize(&mut self) {
        let defaults = Self::default();
        self.color = sanitize_vec3_clamped(self.color, defaults.color, 0.0, 16.0);
        self.ambient_color =
            sanitize_vec3_clamped(self.ambient_color, defaults.ambient_color, 0.0, 16.0);
        self.density = sanitize_min(self.density, defaults.density, 0.0);
        self.start_distance = sanitize_min(self.start_distance, defaults.start_distance, 0.0);
        self.end_distance = sanitize_min(
            self.end_distance,
            defaults.end_distance,
            self.start_distance,
        );
        self.base_height = sanitize_finite(self.base_height, defaults.base_height);
        self.height_falloff = sanitize_min(self.height_falloff, defaults.height_falloff, 0.0);
        self.anisotropy = sanitize_clamped(self.anisotropy, defaults.anisotropy, -0.99, 0.99);
        self.scattering_intensity = sanitize_min(
            self.scattering_intensity,
            defaults.scattering_intensity,
            0.0,
        );
        self.extinction_scale = sanitize_min(self.extinction_scale, defaults.extinction_scale, 0.0);
        self.max_opacity = sanitize_clamped(self.max_opacity, defaults.max_opacity, 0.0, 1.0);
        self.ray_march_steps = self.ray_march_steps.clamp(4, 256);
        self.temporal_reprojection = sanitize_clamped(
            self.temporal_reprojection,
            defaults.temporal_reprojection,
            0.0,
            1.0,
        );
        self.wind_velocity = sanitize_vec3_finite(self.wind_velocity, defaults.wind_velocity);
        self.noise_scale = sanitize_min(self.noise_scale, defaults.noise_scale, 0.0001);
        self.noise_offset = sanitize_vec3_finite(self.noise_offset, defaults.noise_offset);
    }
}

/// Environment skybox configuration supporting procedural gradients, cubemaps,
/// equirectangular HDRIs, and solid background colors.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkyBoxComponent {
    /// Whether this skybox is rendered.
    pub enabled: bool,
    /// Active skybox rendering mode.
    pub mode: SkyBoxMode,
    /// Optional asset path for cubemap or equirectangular sky textures.
    pub texture_asset: Option<String>,
    /// Sky zenith color (linear RGB) for procedural or solid-color modes.
    pub zenith_color: Vec3,
    /// Sky horizon band color (linear RGB).
    pub horizon_color: Vec3,
    /// Lower hemisphere ground bounce color (linear RGB).
    pub ground_color: Vec3,
    /// Exposure offset in EV stops (`0.0` = neutral, `+1.0` = 2x brighter).
    pub exposure: f32,
    /// Yaw rotation around the world +Y axis in degrees.
    pub rotation_deg: f32,
    /// Multiplicative color tint applied to the final sky sample.
    pub tint: Vec3,
    /// Exponent controlling the sharpness of the horizon-to-zenith gradient.
    pub horizon_exponent: f32,
    /// Relative brightness of the analytic sun disc.
    pub sun_disc_intensity: f32,
    /// Angular diameter of the sun disc in degrees.
    pub sun_disc_size_deg: f32,
    /// Procedural cloud coverage in `[0.0, 1.0]`.
    pub cloud_coverage: f32,
    /// Procedural cloud drift speed multiplier.
    pub cloud_speed: f32,
    /// Accumulated cloud drift phase in radians/units.
    pub cloud_phase: f32,
}

impl Default for SkyBoxComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: SkyBoxMode::Procedural,
            texture_asset: None,
            zenith_color: Vec3::new(0.10, 0.28, 0.65),
            horizon_color: Vec3::new(0.62, 0.74, 0.88),
            ground_color: Vec3::new(0.16, 0.14, 0.12),
            exposure: 0.0,
            rotation_deg: 0.0,
            tint: Vec3::ONE,
            horizon_exponent: 2.2,
            sun_disc_intensity: 8.0,
            sun_disc_size_deg: 0.53,
            cloud_coverage: 0.35,
            cloud_speed: 0.05,
            cloud_phase: 0.0,
        }
    }
}

impl SkyBoxComponent {
    /// Advances procedural cloud animation phase by `dt` seconds.
    pub fn update(&mut self, dt: f32) {
        if !self.enabled || !dt.is_finite() || dt <= 0.0 {
            return;
        }
        self.cloud_phase += self.cloud_speed * dt;
    }

    /// Converts the EV `exposure` offset to a linear brightness multiplier.
    #[must_use]
    pub fn exposure_multiplier(&self) -> f32 {
        let ev = if self.exposure.is_finite() {
            self.exposure.clamp(-16.0, 16.0)
        } else {
            0.0
        };
        2.0_f32.powf(ev)
    }

    /// Rotates a world-space viewing ray into skybox-local space using `rotation_deg`.
    #[must_use]
    pub fn rotate_direction(&self, dir: Vec3) -> Vec3 {
        let normalized = safe_normalize_3d(dir, Vec3::Y);
        let angle = -self.rotation_deg.to_radians();
        let (sin_a, cos_a) = angle.sin_cos();
        Vec3::new(
            normalized.x * cos_a - normalized.z * sin_a,
            normalized.y,
            normalized.x * sin_a + normalized.z * cos_a,
        )
    }

    /// Evaluates the analytic sky color for a world-space viewing direction.
    #[must_use]
    pub fn sample_gradient(&self, dir: Vec3) -> Vec3 {
        let exposure = self.exposure_multiplier();
        if matches!(self.mode, SkyBoxMode::SolidColor) {
            return self.zenith_color * self.tint * exposure;
        }
        let d = safe_normalize_3d(dir, Vec3::Y);
        let exp = self.horizon_exponent.max(0.1);
        let base = if d.y >= 0.0 {
            let t = d.y.clamp(0.0, 1.0).powf(1.0 / exp);
            self.horizon_color.lerp(self.zenith_color, t)
        } else {
            let t = (-d.y).clamp(0.0, 1.0).powf(1.0 / exp);
            self.horizon_color.lerp(self.ground_color, t)
        };
        base * self.tint * exposure
    }

    /// Assigns a sky texture asset and switches to equirectangular or cubemap mode.
    pub fn set_texture(&mut self, asset_path: impl Into<String>, equirectangular: bool) {
        self.texture_asset = Some(asset_path.into());
        self.mode = if equirectangular {
            SkyBoxMode::Equirectangular
        } else {
            SkyBoxMode::Cubemap
        };
    }

    /// Clears any assigned texture asset and reverts to procedural sky mode.
    pub fn clear_texture(&mut self) {
        self.texture_asset = None;
        self.mode = SkyBoxMode::Procedural;
    }

    /// Clamps parameters to valid ranges and replaces non-finite values with defaults.
    pub fn sanitize(&mut self) {
        let defaults = Self::default();
        self.zenith_color =
            sanitize_vec3_clamped(self.zenith_color, defaults.zenith_color, 0.0, 64.0);
        self.horizon_color =
            sanitize_vec3_clamped(self.horizon_color, defaults.horizon_color, 0.0, 64.0);
        self.ground_color =
            sanitize_vec3_clamped(self.ground_color, defaults.ground_color, 0.0, 64.0);
        self.exposure = sanitize_clamped(self.exposure, defaults.exposure, -16.0, 16.0);
        self.rotation_deg =
            sanitize_finite(self.rotation_deg, defaults.rotation_deg).rem_euclid(360.0);
        self.tint = sanitize_vec3_clamped(self.tint, defaults.tint, 0.0, 16.0);
        self.horizon_exponent =
            sanitize_clamped(self.horizon_exponent, defaults.horizon_exponent, 0.1, 16.0);
        self.sun_disc_intensity =
            sanitize_min(self.sun_disc_intensity, defaults.sun_disc_intensity, 0.0);
        self.sun_disc_size_deg = sanitize_clamped(
            self.sun_disc_size_deg,
            defaults.sun_disc_size_deg,
            0.05,
            15.0,
        );
        self.cloud_coverage =
            sanitize_clamped(self.cloud_coverage, defaults.cloud_coverage, 0.0, 1.0);
        self.cloud_speed = sanitize_finite(self.cloud_speed, defaults.cloud_speed);
        self.cloud_phase = sanitize_finite(self.cloud_phase, 0.0);
    }
}

/// Celestial day/night controller computing sun and moon directions, colors,
/// intensities, and lunar phase progression.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SunMoonComponent {
    /// Whether celestial time progression and lighting queries are active.
    pub enabled: bool,
    /// Current solar time of day in hours within `[0.0, 24.0)`.
    pub time_of_day: f32,
    /// Real-time seconds for a full 24-hour cycle (`0.0` pauses automatic progression).
    pub cycle_duration_seconds: f32,
    /// Observer latitude in degrees within `[-90.0, 90.0]`.
    pub latitude_deg: f32,
    /// Axial/seasonal declination offset in degrees within `[-45.0, 45.0]`.
    pub axial_tilt_deg: f32,
    /// Global compass azimuth rotation in degrees.
    pub azimuth_offset_deg: f32,
    /// Peak directional intensity of the sun at zenith.
    pub sun_intensity: f32,
    /// Peak directional intensity of the full moon.
    pub moon_intensity: f32,
    /// Sun color at high elevation (linear RGB).
    pub sun_color_day: Vec3,
    /// Sun color near sunrise and sunset (linear RGB).
    pub sun_color_horizon: Vec3,
    /// Moonlight tint color (linear RGB).
    pub moon_color: Vec3,
    /// Lunar phase in `[0.0, 1.0)` (`0.0` = new moon, `0.5` = full moon).
    pub moon_phase: f32,
    /// Number of in-game days per complete lunar cycle.
    pub lunar_cycle_days: f32,
    /// Number of elapsed full days since start.
    pub day_count: u32,
    /// Whether the active celestial body casts directional shadows.
    pub casts_shadows: bool,
    /// Maximum shadow cascade distance in meters.
    pub shadow_distance: f32,
}

impl Default for SunMoonComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            time_of_day: 10.5,
            cycle_duration_seconds: 1200.0,
            latitude_deg: 35.0,
            axial_tilt_deg: 15.0,
            azimuth_offset_deg: 0.0,
            sun_intensity: 5.0,
            moon_intensity: 0.35,
            sun_color_day: Vec3::new(1.0, 0.96, 0.90),
            sun_color_horizon: Vec3::new(1.0, 0.48, 0.22),
            moon_color: Vec3::new(0.62, 0.72, 0.95),
            moon_phase: 0.5,
            lunar_cycle_days: 29.53,
            day_count: 0,
            casts_shadows: true,
            shadow_distance: 150.0,
        }
    }
}

impl SunMoonComponent {
    /// Advances `time_of_day`, `day_count`, and `moon_phase` by `dt` real seconds.
    pub fn update(&mut self, dt: f32) {
        if !self.enabled || !dt.is_finite() || dt <= 0.0 || self.cycle_duration_seconds <= 0.0 {
            return;
        }
        let delta_hours = (dt / self.cycle_duration_seconds) * 24.0;
        let total_hours = self.time_of_day + delta_hours;
        if total_hours >= 24.0 {
            let days_passed = (total_hours / 24.0).floor() as u32;
            self.day_count = self.day_count.saturating_add(days_passed);
        }
        self.time_of_day = total_hours.rem_euclid(24.0);
        if self.lunar_cycle_days > 0.0 {
            let delta_days = delta_hours / 24.0;
            self.moon_phase =
                (self.moon_phase + delta_days / self.lunar_cycle_days).rem_euclid(1.0);
        }
    }

    /// Sets `time_of_day`, wrapping cleanly into `[0.0, 24.0)`.
    pub fn set_time_of_day(&mut self, hours: f32) {
        if hours.is_finite() {
            self.time_of_day = hours.rem_euclid(24.0);
        }
    }

    /// Returns normalized time of day in `[0.0, 1.0)`.
    #[must_use]
    pub fn normalized_time(&self) -> f32 {
        self.time_of_day.rem_euclid(24.0) / 24.0
    }

    /// Returns the unit vector pointing toward the sun in world space (+Y up).
    #[must_use]
    pub fn sun_direction(&self) -> Vec3 {
        // Hour angle: 0 at solar noon (12:00), -PI/2 at sunrise (06:00), +PI/2 at sunset (18:00).
        let hour_angle = ((self.time_of_day - 12.0) / 24.0) * TAU;
        let lat = self.latitude_deg.clamp(-90.0, 90.0).to_radians();
        let decl = self.axial_tilt_deg.clamp(-45.0, 45.0).to_radians();

        let sin_alt = lat.sin() * decl.sin() + lat.cos() * decl.cos() * hour_angle.cos();
        let cos_alt = (1.0 - sin_alt * sin_alt).max(0.0).sqrt();

        let east = -hour_angle.sin() * decl.cos();
        let north = decl.sin() * lat.cos() - decl.cos() * lat.sin() * hour_angle.cos();
        let horiz = Vec2::new(east, north);
        let horiz_norm = safe_normalize_2d(horiz, Vec2::X);

        let az = self.azimuth_offset_deg.to_radians();
        let (sin_az, cos_az) = az.sin_cos();
        let rx = horiz_norm.x * cos_az - horiz_norm.y * sin_az;
        let rz = horiz_norm.x * sin_az + horiz_norm.y * cos_az;

        safe_normalize_3d(Vec3::new(rx * cos_alt, sin_alt, rz * cos_alt), Vec3::Y)
    }

    /// Returns the unit vector pointing toward the moon (opposite the sun).
    #[must_use]
    pub fn moon_direction(&self) -> Vec3 {
        -self.sun_direction()
    }

    /// Returns the sun's elevation angle above the horizon in degrees.
    #[must_use]
    pub fn sun_elevation_deg(&self) -> f32 {
        self.sun_direction().y.clamp(-1.0, 1.0).asin().to_degrees()
    }

    /// Returns `true` when the sun is above the horizon.
    #[must_use]
    pub fn is_daytime(&self) -> bool {
        self.sun_direction().y > 0.0
    }

    /// Returns lunar illumination fraction in `[0.0, 1.0]` (`0.0` new, `1.0` full).
    #[must_use]
    pub fn moon_illumination(&self) -> f32 {
        0.5 * (1.0 - (self.moon_phase * TAU).cos())
    }

    /// Returns the direction of the currently dominant celestial light source.
    #[must_use]
    pub fn active_light_direction(&self) -> Vec3 {
        if self.is_daytime() {
            self.sun_direction()
        } else {
            self.moon_direction()
        }
    }

    /// Returns the color of the currently dominant celestial light source.
    #[must_use]
    pub fn active_light_color(&self) -> Vec3 {
        let elevation = self.sun_direction().y;
        if elevation > 0.0 {
            let t = (elevation / 0.35).clamp(0.0, 1.0);
            self.sun_color_horizon.lerp(self.sun_color_day, t)
        } else {
            self.moon_color
        }
    }

    /// Returns the intensity of the currently dominant celestial light source.
    #[must_use]
    pub fn active_light_intensity(&self) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        let elevation = self.sun_direction().y;
        if elevation > 0.0 {
            let fade = (elevation / 0.15).clamp(0.0, 1.0);
            self.sun_intensity.max(0.0) * fade
        } else {
            let night_fade = (-elevation / 0.15).clamp(0.0, 1.0);
            self.moon_intensity.max(0.0) * night_fade * self.moon_illumination()
        }
    }

    /// Clamps parameters to valid ranges and replaces non-finite values with defaults.
    pub fn sanitize(&mut self) {
        let defaults = Self::default();
        self.time_of_day = sanitize_finite(self.time_of_day, defaults.time_of_day).rem_euclid(24.0);
        self.cycle_duration_seconds = sanitize_min(
            self.cycle_duration_seconds,
            defaults.cycle_duration_seconds,
            0.0,
        );
        self.latitude_deg = sanitize_clamped(self.latitude_deg, defaults.latitude_deg, -90.0, 90.0);
        self.axial_tilt_deg =
            sanitize_clamped(self.axial_tilt_deg, defaults.axial_tilt_deg, -45.0, 45.0);
        self.azimuth_offset_deg =
            sanitize_finite(self.azimuth_offset_deg, defaults.azimuth_offset_deg).rem_euclid(360.0);
        self.sun_intensity = sanitize_min(self.sun_intensity, defaults.sun_intensity, 0.0);
        self.moon_intensity = sanitize_min(self.moon_intensity, defaults.moon_intensity, 0.0);
        self.sun_color_day =
            sanitize_vec3_clamped(self.sun_color_day, defaults.sun_color_day, 0.0, 16.0);
        self.sun_color_horizon = sanitize_vec3_clamped(
            self.sun_color_horizon,
            defaults.sun_color_horizon,
            0.0,
            16.0,
        );
        self.moon_color = sanitize_vec3_clamped(self.moon_color, defaults.moon_color, 0.0, 16.0);
        self.moon_phase = sanitize_finite(self.moon_phase, defaults.moon_phase).rem_euclid(1.0);
        self.lunar_cycle_days = sanitize_min(self.lunar_cycle_days, defaults.lunar_cycle_days, 0.0);
        self.shadow_distance = sanitize_min(self.shadow_distance, defaults.shadow_distance, 1.0);
    }
}

/// Trauma-based procedural camera shake supporting both translational and
/// rotational offsets with deterministic pseudo-noise.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenShakeComponent {
    /// Whether screen shake is active.
    pub enabled: bool,
    /// Current trauma energy in `[0.0, 1.0]`.
    pub trauma: f32,
    /// Exponent converting trauma to shake amplitude (`2.0` or `3.0` is typical).
    pub trauma_power: f32,
    /// Trauma decay rate in units per second.
    pub decay_rate: f32,
    /// Oscillation frequency in Hz.
    pub frequency: f32,
    /// Maximum local-space translation offset in meters at full intensity.
    pub max_translation: Vec3,
    /// Maximum rotation offset in degrees `(pitch, yaw, roll)` at full intensity.
    pub max_rotation_deg: Vec3,
    /// Deterministic seed differentiating shake axes and instances.
    pub seed: u32,
    /// Accumulated shake clock in seconds.
    pub elapsed_time: f32,
    /// Latest computed translation offset in meters.
    pub current_offset: Vec3,
    /// Latest computed rotation offset in degrees `(pitch, yaw, roll)`.
    pub current_rotation_deg: Vec3,
}

impl Default for ScreenShakeComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            trauma: 0.0,
            trauma_power: 2.0,
            decay_rate: 1.5,
            frequency: 20.0,
            max_translation: Vec3::new(0.25, 0.25, 0.08),
            max_rotation_deg: Vec3::new(2.0, 2.0, 4.0),
            seed: 0xC412_CAFE,
            elapsed_time: 0.0,
            current_offset: Vec3::ZERO,
            current_rotation_deg: Vec3::ZERO,
        }
    }
}

impl ScreenShakeComponent {
    /// Adds `amount` trauma, clamped into `[0.0, 1.0]`.
    pub fn add_trauma(&mut self, amount: f32) {
        if !amount.is_finite() || amount <= 0.0 {
            return;
        }
        self.trauma = (self.trauma + amount).clamp(0.0, 1.0);
    }

    /// Sets trauma directly, clamped into `[0.0, 1.0]`.
    pub fn set_trauma(&mut self, trauma: f32) {
        if trauma.is_finite() {
            self.trauma = trauma.clamp(0.0, 1.0);
        }
    }

    /// Adds distance-attenuated trauma with smooth quadratic falloff inside `max_radius`.
    pub fn add_distance_trauma(&mut self, base_amount: f32, distance: f32, max_radius: f32) {
        if !base_amount.is_finite()
            || !distance.is_finite()
            || !max_radius.is_finite()
            || max_radius <= 0.0
            || distance >= max_radius
        {
            return;
        }
        let atten = (1.0 - (distance.max(0.0) / max_radius)).clamp(0.0, 1.0);
        self.add_trauma(base_amount * atten * atten);
    }

    /// Immediately clears all trauma and resets offsets to zero.
    pub fn clear(&mut self) {
        self.trauma = 0.0;
        self.current_offset = Vec3::ZERO;
        self.current_rotation_deg = Vec3::ZERO;
    }

    /// Returns the effective shake amplitude `trauma.powf(trauma_power)` in `[0.0, 1.0]`.
    #[must_use]
    pub fn intensity(&self) -> f32 {
        let t = self.trauma.clamp(0.0, 1.0);
        t.powf(self.trauma_power.max(0.1))
    }

    /// Returns `true` when shake is enabled and currently producing non-zero trauma.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.enabled && self.trauma > 0.0
    }

    /// Advances shake decay and updates `current_offset` and `current_rotation_deg`.
    pub fn update(&mut self, dt: f32) {
        if !self.enabled || !dt.is_finite() || dt <= 0.0 {
            return;
        }
        if self.trauma <= 0.0 {
            self.current_offset = Vec3::ZERO;
            self.current_rotation_deg = Vec3::ZERO;
            return;
        }
        self.elapsed_time += dt;
        self.trauma = (self.trauma - self.decay_rate.max(0.0) * dt).max(0.0);

        let amp = self.intensity();
        if amp <= 0.0 {
            self.current_offset = Vec3::ZERO;
            self.current_rotation_deg = Vec3::ZERO;
            return;
        }

        let t = self.elapsed_time * self.frequency.max(0.0);
        let n = |channel: u32| {
            smooth_noise_1d(t, self.seed.wrapping_add(channel.wrapping_mul(0x9E37_79B9)))
        };
        self.current_offset = Vec3::new(
            n(0) * self.max_translation.x * amp,
            n(1) * self.max_translation.y * amp,
            n(2) * self.max_translation.z * amp,
        );
        self.current_rotation_deg = Vec3::new(
            n(3) * self.max_rotation_deg.x * amp,
            n(4) * self.max_rotation_deg.y * amp,
            n(5) * self.max_rotation_deg.z * amp,
        );
    }

    /// Clamps parameters to valid ranges and replaces non-finite values with defaults.
    pub fn sanitize(&mut self) {
        let defaults = Self::default();
        self.trauma = sanitize_clamped(self.trauma, defaults.trauma, 0.0, 1.0);
        self.trauma_power = sanitize_clamped(self.trauma_power, defaults.trauma_power, 0.1, 8.0);
        self.decay_rate = sanitize_min(self.decay_rate, defaults.decay_rate, 0.0);
        self.frequency = sanitize_min(self.frequency, defaults.frequency, 0.0);
        self.max_translation =
            sanitize_vec3_min(self.max_translation, defaults.max_translation, 0.0);
        self.max_rotation_deg =
            sanitize_vec3_min(self.max_rotation_deg, defaults.max_rotation_deg, 0.0);
        self.elapsed_time = sanitize_min(self.elapsed_time, 0.0, 0.0);
        self.current_offset = sanitize_vec3_finite(self.current_offset, Vec3::ZERO);
        self.current_rotation_deg = sanitize_vec3_finite(self.current_rotation_deg, Vec3::ZERO);
    }
}

/// Physically inspired thin-lens depth-of-field camera component.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DepthOfFieldComponent {
    /// Whether depth-of-field blurring is enabled.
    pub enabled: bool,
    /// Focus distance selection mode.
    pub focus_mode: DepthOfFieldFocusMode,
    /// Active focus distance from the camera in meters.
    pub focus_distance: f32,
    /// Target distance used by `AutoFocus` and `TargetEntity` smoothing.
    pub target_focus_distance: f32,
    /// Maximum rate at which `focus_distance` approaches `target_focus_distance` (m/s).
    pub focus_speed: f32,
    /// Lens aperture f-stop number (e.g., `1.4`, `2.8`, `5.6`, `16.0`).
    pub aperture_f_stop: f32,
    /// Lens focal length in millimeters.
    pub focal_length_mm: f32,
    /// Vertical sensor size in millimeters (`24.0` for 35mm full frame).
    pub sensor_height_mm: f32,
    /// Maximum blur radius in pixels.
    pub max_blur_radius: f32,
    /// Multiplier for foreground (near-field) blur radius.
    pub near_blur_scale: f32,
    /// Multiplier for background (far-field) blur radius.
    pub far_blur_scale: f32,
    /// Number of iris aperture blades (`0` for circular bokeh, `3..=12` for polygonal).
    pub bokeh_blades: u32,
    /// Rotation angle of polygonal bokeh blades in degrees.
    pub bokeh_rotation_deg: f32,
    /// Optional target entity id when `focus_mode` is `TargetEntity`.
    pub target_entity_id: Option<u64>,
}

impl Default for DepthOfFieldComponent {
    fn default() -> Self {
        Self {
            enabled: false,
            focus_mode: DepthOfFieldFocusMode::Manual,
            focus_distance: 10.0,
            target_focus_distance: 10.0,
            focus_speed: 8.0,
            aperture_f_stop: 4.0,
            focal_length_mm: 50.0,
            sensor_height_mm: 24.0,
            max_blur_radius: 12.0,
            near_blur_scale: 1.0,
            far_blur_scale: 1.0,
            bokeh_blades: 6,
            bokeh_rotation_deg: 0.0,
            target_entity_id: None,
        }
    }
}

impl DepthOfFieldComponent {
    /// Smoothly updates `focus_distance` toward `target_focus_distance` when not in
    /// manual focus mode.
    pub fn update(&mut self, dt: f32) {
        if !self.enabled || !dt.is_finite() || dt <= 0.0 {
            return;
        }
        if matches!(self.focus_mode, DepthOfFieldFocusMode::Manual) {
            return;
        }
        let target = self.target_focus_distance.max(0.01);
        let max_delta = self.focus_speed.max(0.0) * dt;
        let diff = target - self.focus_distance;
        if diff.abs() <= max_delta {
            self.focus_distance = target;
        } else {
            self.focus_distance += diff.signum() * max_delta;
        }
    }

    /// Sets `target_focus_distance` (clamped to `>= 0.01` m).
    pub fn set_focus_target(&mut self, distance: f32) {
        if distance.is_finite() {
            self.target_focus_distance = distance.max(0.01);
        }
    }

    /// Returns the hyperfocal distance in meters using the thin-lens approximation.
    #[must_use]
    pub fn hyperfocal_distance(&self) -> f32 {
        let f_m = self.focal_length_mm.max(1.0) * 0.001;
        let n = self.aperture_f_stop.max(0.7);
        // Classic circle-of-confusion estimate proportional to sensor height (~1/1000 of height).
        let coc_m = (self.sensor_height_mm.max(1.0) * 0.001) / 800.0;
        (f_m * f_m) / (n * coc_m) + f_m
    }

    /// Computes the normalized signed circle of confusion in `[-1.0, 1.0]` at `depth` meters.
    /// Negative values indicate foreground (near) blur; positive values indicate background blur.
    #[must_use]
    pub fn signed_circle_of_confusion(&self, depth: f32) -> f32 {
        if !self.enabled || !depth.is_finite() || depth <= 0.001 {
            return 0.0;
        }
        let focus = self.focus_distance.max(0.01);
        let f_m = self.focal_length_mm.max(1.0) * 0.001;
        let aperture_m = f_m / self.aperture_f_stop.max(0.7);
        let sensor_m = self.sensor_height_mm.max(1.0) * 0.001;

        let denom = (depth * (focus - f_m)).max(1e-5);
        let coc_m = aperture_m * f_m * (depth - focus) / denom;
        // Scale by 25x sensor reciprocal for practical real-time normalized blur range.
        let normalized = (coc_m / sensor_m) * 25.0;
        normalized.clamp(-1.0, 1.0)
    }

    /// Computes the unsigned pixel blur radius at `depth` meters in `[0.0, max_blur_radius]`.
    #[must_use]
    pub fn blur_radius_at_depth(&self, depth: f32) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        let coc = self.signed_circle_of_confusion(depth);
        let scale = if coc < 0.0 {
            self.near_blur_scale.max(0.0)
        } else {
            self.far_blur_scale.max(0.0)
        };
        (coc.abs() * self.max_blur_radius.max(0.0) * scale)
            .clamp(0.0, self.max_blur_radius.max(0.0))
    }

    /// Returns `true` when `depth` is within `tolerance` meters of `focus_distance`.
    #[must_use]
    pub fn is_in_focus(&self, depth: f32, tolerance: f32) -> bool {
        if !depth.is_finite() || !tolerance.is_finite() {
            return false;
        }
        (depth - self.focus_distance).abs() <= tolerance.max(0.0)
    }

    /// Returns `(near_limit, far_limit)` in meters of the acceptable sharpness zone.
    /// `far_limit` is `f32::INFINITY` when focused at or beyond the hyperfocal distance.
    #[must_use]
    pub fn depth_of_field_range(&self) -> (f32, f32) {
        let h = self.hyperfocal_distance();
        let s = self.focus_distance.max(0.01);
        let f_m = self.focal_length_mm.max(1.0) * 0.001;
        let near = (h * s) / (h + (s - f_m)).max(1e-5);
        let far = if s >= h {
            f32::INFINITY
        } else {
            (h * s) / (h - (s - f_m)).max(1e-5)
        };
        (near.max(0.01), far)
    }

    /// Clamps parameters to valid ranges and replaces non-finite values with defaults.
    pub fn sanitize(&mut self) {
        let defaults = Self::default();
        self.focus_distance = sanitize_min(self.focus_distance, defaults.focus_distance, 0.01);
        self.target_focus_distance = sanitize_min(
            self.target_focus_distance,
            defaults.target_focus_distance,
            0.01,
        );
        self.focus_speed = sanitize_min(self.focus_speed, defaults.focus_speed, 0.0);
        self.aperture_f_stop =
            sanitize_clamped(self.aperture_f_stop, defaults.aperture_f_stop, 0.7, 64.0);
        self.focal_length_mm =
            sanitize_clamped(self.focal_length_mm, defaults.focal_length_mm, 8.0, 600.0);
        self.sensor_height_mm =
            sanitize_clamped(self.sensor_height_mm, defaults.sensor_height_mm, 4.0, 70.0);
        self.max_blur_radius = sanitize_min(self.max_blur_radius, defaults.max_blur_radius, 0.0);
        self.near_blur_scale = sanitize_min(self.near_blur_scale, defaults.near_blur_scale, 0.0);
        self.far_blur_scale = sanitize_min(self.far_blur_scale, defaults.far_blur_scale, 0.0);
        self.bokeh_blades = if self.bokeh_blades == 0 {
            0
        } else {
            self.bokeh_blades.clamp(3, 12)
        };
        self.bokeh_rotation_deg =
            sanitize_finite(self.bokeh_rotation_deg, defaults.bokeh_rotation_deg).rem_euclid(360.0);
    }
}

fn sanitize_finite(value: f32, default: f32) -> f32 {
    if value.is_finite() { value } else { default }
}

fn sanitize_min(value: f32, default: f32, min: f32) -> f32 {
    if value.is_finite() {
        value.max(min)
    } else {
        default.max(min)
    }
}

fn sanitize_clamped(value: f32, default: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        default.clamp(min, max)
    }
}

fn sanitize_vec2_finite(value: Vec2, default: Vec2) -> Vec2 {
    Vec2::new(
        sanitize_finite(value.x, default.x),
        sanitize_finite(value.y, default.y),
    )
}

fn sanitize_vec3_finite(value: Vec3, default: Vec3) -> Vec3 {
    Vec3::new(
        sanitize_finite(value.x, default.x),
        sanitize_finite(value.y, default.y),
        sanitize_finite(value.z, default.z),
    )
}

fn sanitize_vec3_min(value: Vec3, default: Vec3, min: f32) -> Vec3 {
    Vec3::new(
        sanitize_min(value.x, default.x, min),
        sanitize_min(value.y, default.y, min),
        sanitize_min(value.z, default.z, min),
    )
}

fn sanitize_vec3_clamped(value: Vec3, default: Vec3, min: f32, max: f32) -> Vec3 {
    Vec3::new(
        sanitize_clamped(value.x, default.x, min, max),
        sanitize_clamped(value.y, default.y, min, max),
        sanitize_clamped(value.z, default.z, min, max),
    )
}

fn safe_normalize_2d(v: Vec2, fallback: Vec2) -> Vec2 {
    if !v.is_finite() {
        return fallback;
    }
    let len_sq = v.length_squared();
    if len_sq > 1e-8 {
        v / len_sq.sqrt()
    } else {
        fallback
    }
}

fn safe_normalize_3d(v: Vec3, fallback: Vec3) -> Vec3 {
    if !v.is_finite() {
        return fallback;
    }
    let len_sq = v.length_squared();
    if len_sq > 1e-8 {
        v / len_sq.sqrt()
    } else {
        fallback
    }
}

fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    x
}

fn hash_to_signed_f32(i: i32, seed: u32) -> f32 {
    let h = hash_u32((i as u32).wrapping_add(seed));
    (h as f32 / u32::MAX as f32) * 2.0 - 1.0
}

fn smooth_noise_1d(x: f32, seed: u32) -> f32 {
    let i = x.floor() as i32;
    let f = x - x.floor();
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash_to_signed_f32(i, seed);
    let b = hash_to_signed_f32(i.wrapping_add(1), seed);
    a + (b - a) * u
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_volume_queries_and_roundtrip() {
        let mut water = WaterVolumeComponent {
            wave_amplitude: 0.0,
            ..Default::default()
        };
        let center = Vec3::new(0.0, 0.0, 0.0);

        assert!((water.volume() - (50.0 * 8.0 * 50.0)).abs() < 1e-3);
        assert!(water.contains_point(center, Vec3::new(0.0, 0.0, 0.0)));
        assert!(!water.contains_point(center, Vec3::new(0.0, 5.0, 0.0)));
        assert!((water.submerged_depth(center, Vec3::new(0.0, 1.0, 0.0)) - 3.0).abs() < 1e-4);
        assert!((water.buoyancy_force(2.0, 9.81) - 19_620.0).abs() < 1.0);

        let shallow = water.color_at_depth(0.0);
        let deep = water.color_at_depth(100.0);
        assert!((shallow - water.surface_color).length() < 1e-4);
        assert!((deep - water.deep_color).length() < 1e-2);

        water.wave_amplitude = 0.25;
        let h0 = water.surface_height_at(center, Vec2::new(3.0, 1.0));
        water.update(0.5);
        let h1 = water.surface_height_at(center, Vec2::new(3.0, 1.0));
        assert!((h1 - h0).abs() > 1e-4);

        water.ior = f32::NAN;
        water.opacity = 5.0;
        water.sanitize();
        assert!((water.ior - 1.333).abs() < 1e-4);
        assert!((water.opacity - 1.0).abs() < 1e-4);

        let json = serde_json::to_string(&water).expect("serialize water");
        let back: WaterVolumeComponent = serde_json::from_str(&json).expect("deserialize water");
        assert_eq!(water, back);
    }

    #[test]
    fn volumetric_fog_modes_and_roundtrip() {
        let mut fog = VolumetricFogComponent::default();
        assert!((fog.transmittance(0.0, 0.0) - 1.0).abs() < 1e-6);
        assert!(fog.fog_factor(50.0, 0.0) > fog.fog_factor(10.0, 0.0));

        fog.falloff_mode = FogFalloffMode::Linear;
        fog.start_distance = 10.0;
        fog.end_distance = 110.0;
        assert!((fog.fog_factor(10.0, 0.0) - 0.0).abs() < 1e-5);
        assert!((fog.fog_factor(60.0, 0.0) - 0.5).abs() < 1e-5);
        assert!((fog.fog_factor(200.0, 0.0) - 1.0).abs() < 1e-5);

        fog.falloff_mode = FogFalloffMode::HeightBased;
        assert!(fog.density_at_height(0.0) > fog.density_at_height(20.0));

        // Forward scattering should exceed back scattering for positive anisotropy.
        assert!(fog.phase_function(1.0) > fog.phase_function(-1.0));

        let before = fog.noise_offset;
        fog.update(2.0);
        assert!(fog.noise_offset != before);

        let json = serde_json::to_string(&fog).expect("serialize fog");
        let back: VolumetricFogComponent = serde_json::from_str(&json).expect("deserialize fog");
        assert_eq!(fog, back);
    }

    #[test]
    fn skybox_gradient_texture_and_roundtrip() {
        let mut sky = SkyBoxComponent::default();
        assert!((sky.exposure_multiplier() - 1.0).abs() < 1e-5);
        sky.exposure = 1.0;
        assert!((sky.exposure_multiplier() - 2.0).abs() < 1e-5);

        sky.exposure = 0.0;
        assert!((sky.sample_gradient(Vec3::Y) - sky.zenith_color).length() < 1e-4);
        assert!((sky.sample_gradient(Vec3::NEG_Y) - sky.ground_color).length() < 1e-4);
        assert!((sky.sample_gradient(Vec3::X) - sky.horizon_color).length() < 1e-4);

        sky.rotation_deg = 90.0;
        let rotated = sky.rotate_direction(Vec3::X);
        assert!((rotated - Vec3::NEG_Z).length() < 1e-4);

        sky.set_texture("assets/sky/noon.hdr", true);
        assert_eq!(sky.mode, SkyBoxMode::Equirectangular);
        assert_eq!(sky.texture_asset.as_deref(), Some("assets/sky/noon.hdr"));

        sky.clear_texture();
        assert_eq!(sky.mode, SkyBoxMode::Procedural);
        assert!(sky.texture_asset.is_none());

        sky.update(1.5);
        assert!(sky.cloud_phase > 0.0);

        let json = serde_json::to_string(&sky).expect("serialize sky");
        let back: SkyBoxComponent = serde_json::from_str(&json).expect("deserialize sky");
        assert_eq!(sky, back);
    }

    #[test]
    fn sun_moon_cycle_and_roundtrip() {
        let mut sm = SunMoonComponent::default();
        sm.set_time_of_day(12.0);
        assert!(sm.is_daytime());
        assert!(sm.sun_elevation_deg() > 0.0);
        assert!((sm.normalized_time() - 0.5).abs() < 1e-5);

        sm.set_time_of_day(0.0);
        assert!(!sm.is_daytime());
        assert!((sm.active_light_direction() - sm.moon_direction()).length() < 1e-5);

        sm.moon_phase = 0.0;
        assert!(sm.moon_illumination().abs() < 1e-5);
        sm.moon_phase = 0.5;
        assert!((sm.moon_illumination() - 1.0).abs() < 1e-5);

        sm.cycle_duration_seconds = 24.0;
        sm.set_time_of_day(23.0);
        let prev_days = sm.day_count;
        sm.update(2.0);
        assert_eq!(sm.day_count, prev_days + 1);
        assert!((sm.time_of_day - 1.0).abs() < 1e-4);

        let json = serde_json::to_string(&sm).expect("serialize sun_moon");
        let back: SunMoonComponent = serde_json::from_str(&json).expect("deserialize sun_moon");
        assert_eq!(sm, back);
    }

    #[test]
    fn screen_shake_trauma_and_roundtrip() {
        let mut shake = ScreenShakeComponent::default();
        assert!(!shake.is_active());

        shake.add_trauma(0.5);
        assert!(shake.is_active());
        assert!((shake.intensity() - 0.25).abs() < 1e-5);

        shake.add_distance_trauma(1.0, 5.0, 10.0);
        assert!((shake.trauma - 0.75).abs() < 1e-5);

        shake.update(0.1);
        assert!(shake.trauma < 0.75);
        assert!(shake.current_offset.length() > 0.0);

        shake.clear();
        assert!(!shake.is_active());
        assert_eq!(shake.current_offset, Vec3::ZERO);
        assert_eq!(shake.current_rotation_deg, Vec3::ZERO);

        shake.add_trauma(2.5);
        assert!((shake.trauma - 1.0).abs() < 1e-5);

        let json = serde_json::to_string(&shake).expect("serialize screen_shake");
        let back: ScreenShakeComponent =
            serde_json::from_str(&json).expect("deserialize screen_shake");
        assert_eq!(shake, back);
    }

    #[test]
    fn depth_of_field_optics_and_roundtrip() {
        let mut dof = DepthOfFieldComponent {
            enabled: true,
            focus_mode: DepthOfFieldFocusMode::AutoFocus,
            focus_distance: 5.0,
            target_focus_distance: 15.0,
            focus_speed: 10.0,
            ..Default::default()
        };

        assert!(dof.is_in_focus(5.0, 0.01));
        assert!(dof.blur_radius_at_depth(5.0).abs() < 1e-4);
        assert!(dof.signed_circle_of_confusion(1.0) < 0.0);
        assert!(dof.signed_circle_of_confusion(50.0) > 0.0);
        assert!(dof.blur_radius_at_depth(50.0) > 0.0);

        let (near, far) = dof.depth_of_field_range();
        assert!(near < dof.focus_distance && far > dof.focus_distance);
        assert!(dof.hyperfocal_distance() > 1.0);

        dof.update(0.5);
        assert!((dof.focus_distance - 10.0).abs() < 1e-4);
        dof.update(1.0);
        assert!((dof.focus_distance - 15.0).abs() < 1e-4);

        dof.bokeh_blades = 2;
        dof.sanitize();
        assert_eq!(dof.bokeh_blades, 3);

        let json = serde_json::to_string(&dof).expect("serialize dof");
        let back: DepthOfFieldComponent = serde_json::from_str(&json).expect("deserialize dof");
        assert_eq!(dof, back);
    }
}
