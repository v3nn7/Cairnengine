//! Dynamic time-of-day cycle and weather system with smooth keyframe interpolation.
//!
//! Provides a 24-hour wrapping keyframe timeline controlling sun angle/color,
//! ambient lighting, fog density/color, cloud coverage, wind, and rain/snow
//! intensities, plus smooth preset transitions via [`WeatherModifiers`].

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Number of hours in a full day cycle.
pub const HOURS_PER_DAY: f32 = 24.0;

/// Interpolation curve used between consecutive [`WeatherKeyframe`] entries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WeatherInterpolation {
    /// Piecewise linear interpolation.
    Linear,
    /// Hermite smoothstep interpolation (`t² (3 - 2t)`).
    #[default]
    SmoothStep,
    /// Uniform Catmull-Rom cubic spline across neighboring keyframes.
    CatmullRom,
}

/// High-level weather presets that apply dynamic modifiers over the time-of-day cycle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WeatherPreset {
    /// Clear sky with minimal fog and no precipitation.
    #[default]
    Clear,
    /// Scattered clouds with slightly softened sunlight.
    Cloudy,
    /// Heavy cloud cover with diffused ambient light.
    Overcast,
    /// Dense atmospheric fog with reduced direct sun visibility.
    Foggy,
    /// Active rainfall with overcast lighting and damp haze.
    Rain,
    /// Heavy rainstorm with strong wind, dim sun, and thick fog.
    Storm,
    /// Snowfall with cool diffuse haze and gentle wind.
    Snow,
}

/// A single keyframe on the 24-hour time-of-day cycle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeatherKeyframe {
    /// Time in hours, normalized into `[0.0, 24.0)`.
    pub time_hours: f32,
    /// Sun elevation angle in degrees (`90` = zenith, `0` = horizon, negative = night).
    pub sun_elevation_deg: f32,
    /// Sun compass azimuth angle in degrees (`0` = +Z, `90` = +X).
    pub sun_azimuth_deg: f32,
    /// Linear RGB sun color.
    pub sun_color: Vec3,
    /// Sun light intensity multiplier (`>= 0.0`).
    pub sun_intensity: f32,
    /// Linear RGB ambient/sky light color.
    pub ambient_color: Vec3,
    /// Ambient light intensity multiplier (`>= 0.0`).
    pub ambient_intensity: f32,
    /// Linear RGB fog color.
    pub fog_color: Vec3,
    /// Exponential fog density (`>= 0.0`).
    pub fog_density: f32,
    /// Rain precipitation intensity in `[0.0, 1.0]`.
    pub rain_intensity: f32,
    /// Snow precipitation intensity in `[0.0, 1.0]`.
    pub snow_intensity: f32,
    /// Cloud coverage fraction in `[0.0, 1.0]`.
    pub cloud_coverage: f32,
    /// Relative wind strength (`>= 0.0`).
    pub wind_strength: f32,
}

impl WeatherKeyframe {
    /// Normalizes timestamp, angles, and clamps physical ranges on this keyframe.
    pub fn sanitized(mut self) -> Self {
        self.time_hours = normalize_hours(self.time_hours);
        self.sun_elevation_deg = self.sun_elevation_deg.clamp(-90.0, 90.0);
        self.sun_azimuth_deg = normalize_degrees(self.sun_azimuth_deg);
        self.sun_color = clamp_non_negative_vec3(self.sun_color);
        self.sun_intensity = self.sun_intensity.max(0.0);
        self.ambient_color = clamp_non_negative_vec3(self.ambient_color);
        self.ambient_intensity = self.ambient_intensity.max(0.0);
        self.fog_color = clamp_non_negative_vec3(self.fog_color);
        self.fog_density = self.fog_density.max(0.0);
        self.rain_intensity = self.rain_intensity.clamp(0.0, 1.0);
        self.snow_intensity = self.snow_intensity.clamp(0.0, 1.0);
        self.cloud_coverage = self.cloud_coverage.clamp(0.0, 1.0);
        self.wind_strength = self.wind_strength.max(0.0);
        self
    }

    fn to_state(&self) -> WeatherState {
        let sun_elevation_deg = self.sun_elevation_deg.clamp(-90.0, 90.0);
        let sun_azimuth_deg = normalize_degrees(self.sun_azimuth_deg);
        WeatherState {
            time_hours: normalize_hours(self.time_hours),
            sun_direction: sun_direction_from_angles(sun_elevation_deg, sun_azimuth_deg),
            sun_elevation_deg,
            sun_azimuth_deg,
            sun_color: clamp_non_negative_vec3(self.sun_color),
            sun_intensity: self.sun_intensity.max(0.0),
            ambient_color: clamp_non_negative_vec3(self.ambient_color),
            ambient_intensity: self.ambient_intensity.max(0.0),
            fog_color: clamp_non_negative_vec3(self.fog_color),
            fog_density: self.fog_density.max(0.0),
            rain_intensity: self.rain_intensity.clamp(0.0, 1.0),
            snow_intensity: self.snow_intensity.clamp(0.0, 1.0),
            cloud_coverage: self.cloud_coverage.clamp(0.0, 1.0),
            wind_strength: self.wind_strength.max(0.0),
        }
    }
}

/// Evaluated lighting, atmospheric, and precipitation snapshot for a single instant.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeatherState {
    /// Normalized time of day in `[0.0, 24.0)`.
    pub time_hours: f32,
    /// Unit vector pointing toward the sun in right-handed Y-up space.
    pub sun_direction: Vec3,
    /// Sun elevation angle in degrees.
    pub sun_elevation_deg: f32,
    /// Sun azimuth angle in degrees in `[0.0, 360.0)`.
    pub sun_azimuth_deg: f32,
    /// Linear RGB sun color.
    pub sun_color: Vec3,
    /// Sun light intensity multiplier.
    pub sun_intensity: f32,
    /// Linear RGB ambient light color.
    pub ambient_color: Vec3,
    /// Ambient light intensity multiplier.
    pub ambient_intensity: f32,
    /// Linear RGB fog color.
    pub fog_color: Vec3,
    /// Exponential fog density.
    pub fog_density: f32,
    /// Rain precipitation intensity in `[0.0, 1.0]`.
    pub rain_intensity: f32,
    /// Snow precipitation intensity in `[0.0, 1.0]`.
    pub snow_intensity: f32,
    /// Cloud coverage fraction in `[0.0, 1.0]`.
    pub cloud_coverage: f32,
    /// Relative wind strength (`>= 0.0`).
    pub wind_strength: f32,
}

impl Default for WeatherState {
    fn default() -> Self {
        Self {
            time_hours: 12.0,
            sun_direction: sun_direction_from_angles(65.0, 180.0),
            sun_elevation_deg: 65.0,
            sun_azimuth_deg: 180.0,
            sun_color: Vec3::new(1.0, 0.96, 0.9),
            sun_intensity: 1.0,
            ambient_color: Vec3::new(0.45, 0.58, 0.8),
            ambient_intensity: 0.45,
            fog_color: Vec3::new(0.68, 0.78, 0.92),
            fog_density: 0.002,
            rain_intensity: 0.0,
            snow_intensity: 0.0,
            cloud_coverage: 0.1,
            wind_strength: 0.15,
        }
    }
}

impl WeatherState {
    /// Returns `true` when the sun is above the horizon.
    pub fn is_daytime(&self) -> bool {
        self.sun_elevation_deg > 0.0
    }

    /// Returns `true` during sunrise/sunset twilight (`-12°..=6°`).
    pub fn is_twilight(&self) -> bool {
        (-12.0..=6.0).contains(&self.sun_elevation_deg)
    }

    /// Returns combined rain + snow precipitation clamped to `[0.0, 1.0]`.
    pub fn precipitation_total(&self) -> f32 {
        (self.rain_intensity + self.snow_intensity).clamp(0.0, 1.0)
    }

    /// Linearly blends two weather states by `t` clamped to `[0.0, 1.0]`.
    pub fn blend(a: &Self, b: &Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let sun_elevation_deg = lerp(a.sun_elevation_deg, b.sun_elevation_deg, t);
        let sun_azimuth_deg = lerp_angle_deg(a.sun_azimuth_deg, b.sun_azimuth_deg, t);
        Self {
            time_hours: normalize_hours(lerp_hours(a.time_hours, b.time_hours, t)),
            sun_direction: sun_direction_from_angles(sun_elevation_deg, sun_azimuth_deg),
            sun_elevation_deg,
            sun_azimuth_deg,
            sun_color: a.sun_color.lerp(b.sun_color, t),
            sun_intensity: lerp(a.sun_intensity, b.sun_intensity, t).max(0.0),
            ambient_color: a.ambient_color.lerp(b.ambient_color, t),
            ambient_intensity: lerp(a.ambient_intensity, b.ambient_intensity, t).max(0.0),
            fog_color: a.fog_color.lerp(b.fog_color, t),
            fog_density: lerp(a.fog_density, b.fog_density, t).max(0.0),
            rain_intensity: lerp(a.rain_intensity, b.rain_intensity, t).clamp(0.0, 1.0),
            snow_intensity: lerp(a.snow_intensity, b.snow_intensity, t).clamp(0.0, 1.0),
            cloud_coverage: lerp(a.cloud_coverage, b.cloud_coverage, t).clamp(0.0, 1.0),
            wind_strength: lerp(a.wind_strength, b.wind_strength, t).max(0.0),
        }
    }
}

/// Overlay modifiers applied on top of the evaluated time-of-day state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeatherModifiers {
    /// Multiplier for direct sun intensity.
    pub sun_intensity_scale: f32,
    /// Multiplier for ambient light intensity.
    pub ambient_intensity_scale: f32,
    /// Multiplier for exponential fog density.
    pub fog_density_scale: f32,
    /// Additive exponential fog density offset.
    pub fog_density_offset: f32,
    /// Target fog tint color blended into the base fog color.
    pub fog_color_tint: Vec3,
    /// Blend factor `[0.0, 1.0]` for `fog_color_tint`.
    pub fog_tint_strength: f32,
    /// Rain intensity override blended by max with base keyframe value.
    pub rain_intensity: f32,
    /// Snow intensity override blended by max with base keyframe value.
    pub snow_intensity: f32,
    /// Cloud coverage floor blended by max with base keyframe value.
    pub cloud_coverage: f32,
    /// Additive wind strength offset.
    pub wind_strength_offset: f32,
}

impl Default for WeatherModifiers {
    fn default() -> Self {
        Self::from_preset(WeatherPreset::Clear)
    }
}

impl WeatherModifiers {
    /// Constructs default modifiers for a [`WeatherPreset`].
    pub fn from_preset(preset: WeatherPreset) -> Self {
        match preset {
            WeatherPreset::Clear => Self {
                sun_intensity_scale: 1.0,
                ambient_intensity_scale: 1.0,
                fog_density_scale: 1.0,
                fog_density_offset: 0.0,
                fog_color_tint: Vec3::ONE,
                fog_tint_strength: 0.0,
                rain_intensity: 0.0,
                snow_intensity: 0.0,
                cloud_coverage: 0.0,
                wind_strength_offset: 0.0,
            },
            WeatherPreset::Cloudy => Self {
                sun_intensity_scale: 0.72,
                ambient_intensity_scale: 0.95,
                fog_density_scale: 1.25,
                fog_density_offset: 0.001,
                fog_color_tint: Vec3::new(0.65, 0.7, 0.76),
                fog_tint_strength: 0.25,
                rain_intensity: 0.0,
                snow_intensity: 0.0,
                cloud_coverage: 0.55,
                wind_strength_offset: 0.15,
            },
            WeatherPreset::Overcast => Self {
                sun_intensity_scale: 0.4,
                ambient_intensity_scale: 0.85,
                fog_density_scale: 1.6,
                fog_density_offset: 0.003,
                fog_color_tint: Vec3::new(0.52, 0.56, 0.62),
                fog_tint_strength: 0.5,
                rain_intensity: 0.0,
                snow_intensity: 0.0,
                cloud_coverage: 0.88,
                wind_strength_offset: 0.25,
            },
            WeatherPreset::Foggy => Self {
                sun_intensity_scale: 0.5,
                ambient_intensity_scale: 0.9,
                fog_density_scale: 2.5,
                fog_density_offset: 0.025,
                fog_color_tint: Vec3::new(0.72, 0.76, 0.8),
                fog_tint_strength: 0.75,
                rain_intensity: 0.0,
                snow_intensity: 0.0,
                cloud_coverage: 0.65,
                wind_strength_offset: 0.0,
            },
            WeatherPreset::Rain => Self {
                sun_intensity_scale: 0.35,
                ambient_intensity_scale: 0.78,
                fog_density_scale: 2.0,
                fog_density_offset: 0.009,
                fog_color_tint: Vec3::new(0.38, 0.44, 0.52),
                fog_tint_strength: 0.6,
                rain_intensity: 0.65,
                snow_intensity: 0.0,
                cloud_coverage: 0.92,
                wind_strength_offset: 0.45,
            },
            WeatherPreset::Storm => Self {
                sun_intensity_scale: 0.18,
                ambient_intensity_scale: 0.55,
                fog_density_scale: 2.8,
                fog_density_offset: 0.018,
                fog_color_tint: Vec3::new(0.2, 0.24, 0.3),
                fog_tint_strength: 0.8,
                rain_intensity: 1.0,
                snow_intensity: 0.0,
                cloud_coverage: 1.0,
                wind_strength_offset: 1.15,
            },
            WeatherPreset::Snow => Self {
                sun_intensity_scale: 0.55,
                ambient_intensity_scale: 1.05,
                fog_density_scale: 2.2,
                fog_density_offset: 0.014,
                fog_color_tint: Vec3::new(0.84, 0.88, 0.95),
                fog_tint_strength: 0.7,
                rain_intensity: 0.0,
                snow_intensity: 0.8,
                cloud_coverage: 0.85,
                wind_strength_offset: 0.35,
            },
        }
    }

    /// Smoothly interpolates between two modifier sets.
    pub fn lerp(&self, other: &Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            sun_intensity_scale: lerp(self.sun_intensity_scale, other.sun_intensity_scale, t)
                .max(0.0),
            ambient_intensity_scale: lerp(
                self.ambient_intensity_scale,
                other.ambient_intensity_scale,
                t,
            )
            .max(0.0),
            fog_density_scale: lerp(self.fog_density_scale, other.fog_density_scale, t).max(0.0),
            fog_density_offset: lerp(self.fog_density_offset, other.fog_density_offset, t).max(0.0),
            fog_color_tint: self.fog_color_tint.lerp(other.fog_color_tint, t),
            fog_tint_strength: lerp(self.fog_tint_strength, other.fog_tint_strength, t)
                .clamp(0.0, 1.0),
            rain_intensity: lerp(self.rain_intensity, other.rain_intensity, t).clamp(0.0, 1.0),
            snow_intensity: lerp(self.snow_intensity, other.snow_intensity, t).clamp(0.0, 1.0),
            cloud_coverage: lerp(self.cloud_coverage, other.cloud_coverage, t).clamp(0.0, 1.0),
            wind_strength_offset: lerp(self.wind_strength_offset, other.wind_strength_offset, t)
                .max(0.0),
        }
    }

    /// Applies these modifiers onto a base [`WeatherState`].
    pub fn apply(&self, base: &WeatherState) -> WeatherState {
        let mut out = base.clone();
        out.sun_intensity = (out.sun_intensity * self.sun_intensity_scale.max(0.0)).max(0.0);
        out.ambient_intensity =
            (out.ambient_intensity * self.ambient_intensity_scale.max(0.0)).max(0.0);
        out.fog_density = (out.fog_density * self.fog_density_scale.max(0.0)
            + self.fog_density_offset.max(0.0))
        .max(0.0);
        let tint_strength = self.fog_tint_strength.clamp(0.0, 1.0);
        out.fog_color = clamp_non_negative_vec3(
            out.fog_color
                .lerp(clamp_non_negative_vec3(self.fog_color_tint), tint_strength),
        );
        out.rain_intensity = out.rain_intensity.max(self.rain_intensity).clamp(0.0, 1.0);
        out.snow_intensity = out.snow_intensity.max(self.snow_intensity).clamp(0.0, 1.0);
        out.cloud_coverage = out.cloud_coverage.max(self.cloud_coverage).clamp(0.0, 1.0);
        out.wind_strength = (out.wind_strength + self.wind_strength_offset.max(0.0)).max(0.0);
        out
    }
}

/// Dynamic 24-hour time-of-day cycle and weather preset controller.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeatherSystem {
    keyframes: Vec<WeatherKeyframe>,
    interpolation: WeatherInterpolation,
    // Accumulate frame deltas at higher precision than the sampled state.
    time_hours: f64,
    time_scale: f32,
    paused: bool,
    day_count: u64,
    active_preset: WeatherPreset,
    current_modifiers: WeatherModifiers,
    from_modifiers: WeatherModifiers,
    target_modifiers: WeatherModifiers,
    transition_elapsed: f64,
    transition_duration: f32,
}

impl Default for WeatherSystem {
    fn default() -> Self {
        Self::default_day_cycle()
    }
}

impl WeatherSystem {
    /// Creates a new weather system from the given keyframes, sorting them by time.
    pub fn new(keyframes: Vec<WeatherKeyframe>) -> Self {
        let mut system = Self {
            keyframes: Vec::new(),
            interpolation: WeatherInterpolation::SmoothStep,
            time_hours: 12.0,
            time_scale: 1.0 / 60.0,
            paused: false,
            day_count: 0,
            active_preset: WeatherPreset::Clear,
            current_modifiers: WeatherModifiers::default(),
            from_modifiers: WeatherModifiers::default(),
            target_modifiers: WeatherModifiers::default(),
            transition_elapsed: 0.0,
            transition_duration: 0.0,
        };
        for kf in keyframes {
            system.add_keyframe(kf);
        }
        system
    }

    /// Creates a balanced 24-hour cycle with midnight, dawn, morning, noon, dusk, and night keyframes.
    pub fn default_day_cycle() -> Self {
        Self::new(vec![
            WeatherKeyframe {
                time_hours: 0.0,
                sun_elevation_deg: -60.0,
                sun_azimuth_deg: 0.0,
                sun_color: Vec3::new(0.18, 0.24, 0.45),
                sun_intensity: 0.04,
                ambient_color: Vec3::new(0.06, 0.09, 0.18),
                ambient_intensity: 0.16,
                fog_color: Vec3::new(0.03, 0.05, 0.11),
                fog_density: 0.008,
                rain_intensity: 0.0,
                snow_intensity: 0.0,
                cloud_coverage: 0.15,
                wind_strength: 0.12,
            },
            WeatherKeyframe {
                time_hours: 5.5,
                sun_elevation_deg: 0.0,
                sun_azimuth_deg: 90.0,
                sun_color: Vec3::new(1.0, 0.48, 0.26),
                sun_intensity: 0.48,
                ambient_color: Vec3::new(0.38, 0.34, 0.46),
                ambient_intensity: 0.28,
                fog_color: Vec3::new(0.62, 0.46, 0.42),
                fog_density: 0.011,
                rain_intensity: 0.0,
                snow_intensity: 0.0,
                cloud_coverage: 0.2,
                wind_strength: 0.18,
            },
            WeatherKeyframe {
                time_hours: 8.5,
                sun_elevation_deg: 35.0,
                sun_azimuth_deg: 125.0,
                sun_color: Vec3::new(1.0, 0.9, 0.76),
                sun_intensity: 0.9,
                ambient_color: Vec3::new(0.45, 0.58, 0.78),
                ambient_intensity: 0.42,
                fog_color: Vec3::new(0.7, 0.78, 0.9),
                fog_density: 0.004,
                rain_intensity: 0.0,
                snow_intensity: 0.0,
                cloud_coverage: 0.15,
                wind_strength: 0.2,
            },
            WeatherKeyframe {
                time_hours: 12.0,
                sun_elevation_deg: 72.0,
                sun_azimuth_deg: 180.0,
                sun_color: Vec3::new(1.0, 0.97, 0.92),
                sun_intensity: 1.0,
                ambient_color: Vec3::new(0.48, 0.62, 0.86),
                ambient_intensity: 0.5,
                fog_color: Vec3::new(0.72, 0.82, 0.95),
                fog_density: 0.002,
                rain_intensity: 0.0,
                snow_intensity: 0.0,
                cloud_coverage: 0.1,
                wind_strength: 0.22,
            },
            WeatherKeyframe {
                time_hours: 18.5,
                sun_elevation_deg: 2.0,
                sun_azimuth_deg: 270.0,
                sun_color: Vec3::new(1.0, 0.42, 0.22),
                sun_intensity: 0.52,
                ambient_color: Vec3::new(0.4, 0.28, 0.42),
                ambient_intensity: 0.27,
                fog_color: Vec3::new(0.68, 0.42, 0.34),
                fog_density: 0.009,
                rain_intensity: 0.0,
                snow_intensity: 0.0,
                cloud_coverage: 0.25,
                wind_strength: 0.18,
            },
            WeatherKeyframe {
                time_hours: 21.0,
                sun_elevation_deg: -32.0,
                sun_azimuth_deg: 315.0,
                sun_color: Vec3::new(0.22, 0.3, 0.52),
                sun_intensity: 0.08,
                ambient_color: Vec3::new(0.08, 0.12, 0.24),
                ambient_intensity: 0.18,
                fog_color: Vec3::new(0.05, 0.07, 0.16),
                fog_density: 0.007,
                rain_intensity: 0.0,
                snow_intensity: 0.0,
                cloud_coverage: 0.18,
                wind_strength: 0.14,
            },
        ])
    }

    /// Inserts or replaces a keyframe (replacing if another exists within `1e-4` hours).
    pub fn add_keyframe(&mut self, keyframe: WeatherKeyframe) {
        let kf = keyframe.sanitized();
        if let Some(existing) = self
            .keyframes
            .iter_mut()
            .find(|other| (other.time_hours - kf.time_hours).abs() < 1e-4)
        {
            *existing = kf;
            return;
        }
        self.keyframes.push(kf);
        self.sort_keyframes();
    }

    /// Removes all keyframes.
    pub fn clear_keyframes(&mut self) {
        self.keyframes.clear();
    }

    /// Returns the sorted list of keyframes.
    pub fn keyframes(&self) -> &[WeatherKeyframe] {
        &self.keyframes
    }

    /// Returns the active interpolation mode.
    pub fn interpolation(&self) -> WeatherInterpolation {
        self.interpolation
    }

    /// Sets the interpolation mode used between keyframes.
    pub fn set_interpolation(&mut self, mode: WeatherInterpolation) {
        self.interpolation = mode;
    }

    /// Returns the current normalized time of day in `[0.0, 24.0)`.
    pub fn time_hours(&self) -> f32 {
        // Rounding a late-night instant to f32 must not expose midnight a frame early.
        (self.time_hours as f32).min(HOURS_PER_DAY.next_down())
    }

    /// Sets the current time of day, wrapping into `[0.0, 24.0)`.
    pub fn set_time(&mut self, hours: f32) {
        self.time_hours = f64::from(normalize_hours(hours));
    }

    /// Returns simulated hours per real second.
    pub fn time_scale(&self) -> f32 {
        self.time_scale
    }

    /// Sets simulated hours per real second (negative values run time backward).
    pub fn set_time_scale(&mut self, hours_per_second: f32) {
        self.time_scale = if hours_per_second.is_finite() {
            hours_per_second
        } else {
            0.0
        };
    }

    /// Returns whether the time-of-day clock is paused.
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Pauses or resumes the time-of-day clock.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Returns the number of full forward day wraps elapsed since creation.
    pub fn day_count(&self) -> u64 {
        self.day_count
    }

    /// Returns the currently active weather preset.
    pub fn active_preset(&self) -> WeatherPreset {
        self.active_preset
    }

    /// Returns `true` while blending between weather modifiers.
    pub fn is_transitioning(&self) -> bool {
        self.transition_duration > 0.0
            && self.transition_elapsed < f64::from(self.transition_duration)
    }

    /// Immediately switches weather modifiers to `preset` without blending.
    pub fn set_preset_immediate(&mut self, preset: WeatherPreset) {
        let modifiers = WeatherModifiers::from_preset(preset);
        self.active_preset = preset;
        self.current_modifiers = modifiers.clone();
        self.from_modifiers = modifiers.clone();
        self.target_modifiers = modifiers;
        self.transition_elapsed = 0.0;
        self.transition_duration = 0.0;
    }

    /// Smoothly blends from the current modifiers to `preset` over `duration_seconds`.
    pub fn transition_to_preset(&mut self, preset: WeatherPreset, duration_seconds: f32) {
        self.active_preset = preset;
        self.transition_to_modifiers(WeatherModifiers::from_preset(preset), duration_seconds);
    }

    /// Smoothly blends from the current modifiers to a custom `target` over `duration_seconds`.
    pub fn transition_to_modifiers(&mut self, target: WeatherModifiers, duration_seconds: f32) {
        let duration = if duration_seconds.is_finite() {
            duration_seconds.max(0.0)
        } else {
            0.0
        };
        if duration == 0.0 {
            self.current_modifiers = target.clone();
            self.from_modifiers = target.clone();
            self.target_modifiers = target;
            self.transition_elapsed = 0.0;
            self.transition_duration = 0.0;
            return;
        }
        self.from_modifiers = self.current_modifiers.clone();
        self.target_modifiers = target;
        self.transition_elapsed = 0.0;
        self.transition_duration = duration;
    }

    /// Advances the simulation clock and active weather transition by `dt_seconds`.
    pub fn advance(&mut self, dt_seconds: f32) {
        if !dt_seconds.is_finite() || dt_seconds <= 0.0 {
            return;
        }

        if !self.paused && self.time_scale != 0.0 {
            let day = f64::from(HOURS_PER_DAY);
            let total_hours = self.time_hours + f64::from(dt_seconds) * f64::from(self.time_scale);
            if total_hours >= day {
                let wraps = (total_hours / day).floor() as u64;
                self.day_count = self.day_count.saturating_add(wraps);
            } else if total_hours < 0.0 {
                let backward_wraps = (-total_hours / day).ceil() as u64;
                self.day_count = self.day_count.saturating_sub(backward_wraps);
            }
            self.time_hours = total_hours.rem_euclid(day).min(day.next_down());
        }

        if self.transition_duration > 0.0 {
            self.transition_elapsed += f64::from(dt_seconds);
            let duration = f64::from(self.transition_duration);
            if self.transition_elapsed < duration {
                let t = smoothstep((self.transition_elapsed / duration) as f32);
                self.current_modifiers = self.from_modifiers.lerp(&self.target_modifiers, t);
            } else {
                self.current_modifiers = self.target_modifiers.clone();
                self.transition_duration = 0.0;
                self.transition_elapsed = 0.0;
                self.from_modifiers = self.target_modifiers.clone();
            }
        }
    }

    /// Evaluates the full weather state at the current `time_hours` with active modifiers applied.
    pub fn evaluate(&self) -> WeatherState {
        self.evaluate_at(self.time_hours())
    }

    /// Evaluates the weather state at `time_hours` (wrapped into `[0.0, 24.0)`) with active modifiers.
    pub fn evaluate_at(&self, time_hours: f32) -> WeatherState {
        let base = self.sample_keyframes(normalize_hours(time_hours));
        self.current_modifiers.apply(&base)
    }

    /// Serializes this weather system to pretty JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Deserializes a weather system from JSON, sanitizing and sorting keyframes.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let mut system: Self = serde_json::from_str(json)?;
        let day = f64::from(HOURS_PER_DAY);
        system.time_hours = system.time_hours.rem_euclid(day).min(day.next_down());
        system.keyframes = system
            .keyframes
            .into_iter()
            .map(WeatherKeyframe::sanitized)
            .collect();
        system.sort_keyframes();
        Ok(system)
    }

    fn sort_keyframes(&mut self) {
        self.keyframes
            .sort_by(|a, b| a.time_hours.total_cmp(&b.time_hours));
    }

    fn sample_keyframes(&self, time_hours: f32) -> WeatherState {
        let count = self.keyframes.len();
        if count == 0 {
            let state = WeatherState {
                time_hours,
                ..Default::default()
            };
            return state;
        }
        if count == 1 {
            let mut state = self.keyframes[0].to_state();
            state.time_hours = time_hours;
            return state;
        }

        // Find index `i1` such that `keyframes[i1]` <= time_hours < `keyframes[i2]` (with wrap).
        let mut i2 = self
            .keyframes
            .partition_point(|kf| kf.time_hours <= time_hours);
        let i1 = if i2 == 0 { count - 1 } else { i2 - 1 };
        if i2 == count {
            i2 = 0;
        }

        let k1 = &self.keyframes[i1];
        let k2 = &self.keyframes[i2];

        let span = if i2 > i1 {
            k2.time_hours - k1.time_hours
        } else {
            (HOURS_PER_DAY - k1.time_hours) + k2.time_hours
        };
        let elapsed = if time_hours >= k1.time_hours {
            time_hours - k1.time_hours
        } else {
            (HOURS_PER_DAY - k1.time_hours) + time_hours
        };
        let raw_t = if span > 1e-6 {
            (elapsed / span).clamp(0.0, 1.0)
        } else {
            0.0
        };

        let i0 = if i1 == 0 { count - 1 } else { i1 - 1 };
        let i3 = (i2 + 1) % count;

        match self.interpolation {
            WeatherInterpolation::Linear => interpolate_pair(k1, k2, raw_t, time_hours),
            WeatherInterpolation::SmoothStep => {
                interpolate_pair(k1, k2, smoothstep(raw_t), time_hours)
            }
            WeatherInterpolation::CatmullRom => {
                if count < 3 {
                    interpolate_pair(k1, k2, smoothstep(raw_t), time_hours)
                } else {
                    interpolate_catmull_rom(
                        &self.keyframes[i0],
                        k1,
                        k2,
                        &self.keyframes[i3],
                        raw_t,
                        time_hours,
                    )
                }
            }
        }
    }
}

fn interpolate_pair(
    a: &WeatherKeyframe,
    b: &WeatherKeyframe,
    t: f32,
    time_hours: f32,
) -> WeatherState {
    let sun_elevation_deg = lerp(a.sun_elevation_deg, b.sun_elevation_deg, t).clamp(-90.0, 90.0);
    let sun_azimuth_deg = lerp_angle_deg(a.sun_azimuth_deg, b.sun_azimuth_deg, t);
    WeatherState {
        time_hours,
        sun_direction: sun_direction_from_angles(sun_elevation_deg, sun_azimuth_deg),
        sun_elevation_deg,
        sun_azimuth_deg,
        sun_color: clamp_non_negative_vec3(a.sun_color.lerp(b.sun_color, t)),
        sun_intensity: lerp(a.sun_intensity, b.sun_intensity, t).max(0.0),
        ambient_color: clamp_non_negative_vec3(a.ambient_color.lerp(b.ambient_color, t)),
        ambient_intensity: lerp(a.ambient_intensity, b.ambient_intensity, t).max(0.0),
        fog_color: clamp_non_negative_vec3(a.fog_color.lerp(b.fog_color, t)),
        fog_density: lerp(a.fog_density, b.fog_density, t).max(0.0),
        rain_intensity: lerp(a.rain_intensity, b.rain_intensity, t).clamp(0.0, 1.0),
        snow_intensity: lerp(a.snow_intensity, b.snow_intensity, t).clamp(0.0, 1.0),
        cloud_coverage: lerp(a.cloud_coverage, b.cloud_coverage, t).clamp(0.0, 1.0),
        wind_strength: lerp(a.wind_strength, b.wind_strength, t).max(0.0),
    }
}

fn interpolate_catmull_rom(
    k0: &WeatherKeyframe,
    k1: &WeatherKeyframe,
    k2: &WeatherKeyframe,
    k3: &WeatherKeyframe,
    t: f32,
    time_hours: f32,
) -> WeatherState {
    let sun_elevation_deg = catmull_rom_f32(
        k0.sun_elevation_deg,
        k1.sun_elevation_deg,
        k2.sun_elevation_deg,
        k3.sun_elevation_deg,
        t,
    )
    .clamp(-90.0, 90.0);

    // Unwrap azimuth angles relative to k1 to avoid 360°/0° seam spikes.
    let az1 = k1.sun_azimuth_deg;
    let az0 = unwrap_angle_deg(az1, k0.sun_azimuth_deg);
    let az2 = unwrap_angle_deg(az1, k2.sun_azimuth_deg);
    let az3 = unwrap_angle_deg(az2, k3.sun_azimuth_deg);
    let sun_azimuth_deg = normalize_degrees(catmull_rom_f32(az0, az1, az2, az3, t));

    WeatherState {
        time_hours,
        sun_direction: sun_direction_from_angles(sun_elevation_deg, sun_azimuth_deg),
        sun_elevation_deg,
        sun_azimuth_deg,
        sun_color: clamp_non_negative_vec3(catmull_rom_vec3(
            k0.sun_color,
            k1.sun_color,
            k2.sun_color,
            k3.sun_color,
            t,
        )),
        sun_intensity: catmull_rom_f32(
            k0.sun_intensity,
            k1.sun_intensity,
            k2.sun_intensity,
            k3.sun_intensity,
            t,
        )
        .max(0.0),
        ambient_color: clamp_non_negative_vec3(catmull_rom_vec3(
            k0.ambient_color,
            k1.ambient_color,
            k2.ambient_color,
            k3.ambient_color,
            t,
        )),
        ambient_intensity: catmull_rom_f32(
            k0.ambient_intensity,
            k1.ambient_intensity,
            k2.ambient_intensity,
            k3.ambient_intensity,
            t,
        )
        .max(0.0),
        fog_color: clamp_non_negative_vec3(catmull_rom_vec3(
            k0.fog_color,
            k1.fog_color,
            k2.fog_color,
            k3.fog_color,
            t,
        )),
        fog_density: catmull_rom_f32(
            k0.fog_density,
            k1.fog_density,
            k2.fog_density,
            k3.fog_density,
            t,
        )
        .max(0.0),
        rain_intensity: catmull_rom_f32(
            k0.rain_intensity,
            k1.rain_intensity,
            k2.rain_intensity,
            k3.rain_intensity,
            t,
        )
        .clamp(0.0, 1.0),
        snow_intensity: catmull_rom_f32(
            k0.snow_intensity,
            k1.snow_intensity,
            k2.snow_intensity,
            k3.snow_intensity,
            t,
        )
        .clamp(0.0, 1.0),
        cloud_coverage: catmull_rom_f32(
            k0.cloud_coverage,
            k1.cloud_coverage,
            k2.cloud_coverage,
            k3.cloud_coverage,
            t,
        )
        .clamp(0.0, 1.0),
        wind_strength: catmull_rom_f32(
            k0.wind_strength,
            k1.wind_strength,
            k2.wind_strength,
            k3.wind_strength,
            t,
        )
        .max(0.0),
    }
}

/// Converts solar elevation and azimuth (degrees) into a unit direction vector pointing toward the sun.
pub fn sun_direction_from_angles(elevation_deg: f32, azimuth_deg: f32) -> Vec3 {
    let el = elevation_deg.to_radians();
    let az = azimuth_deg.to_radians();
    let cos_el = el.cos();
    Vec3::new(az.sin() * cos_el, el.sin(), az.cos() * cos_el).normalize_or_zero()
}

/// Wraps any finite hour value into `[0.0, 24.0)`.
pub fn normalize_hours(hours: f32) -> f32 {
    if !hours.is_finite() {
        return 0.0;
    }
    let wrapped = hours.rem_euclid(HOURS_PER_DAY);
    if wrapped >= HOURS_PER_DAY {
        0.0
    } else {
        wrapped
    }
}

/// Wraps any finite angle in degrees into `[0.0, 360.0)`.
pub fn normalize_degrees(deg: f32) -> f32 {
    if !deg.is_finite() {
        return 0.0;
    }
    let wrapped = deg.rem_euclid(360.0);
    if wrapped >= 360.0 { 0.0 } else { wrapped }
}

fn unwrap_angle_deg(reference: f32, angle: f32) -> f32 {
    let delta = (angle - reference + 540.0).rem_euclid(360.0) - 180.0;
    reference + delta
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp_angle_deg(a: f32, b: f32, t: f32) -> f32 {
    let delta = (b - a + 540.0).rem_euclid(360.0) - 180.0;
    normalize_degrees(a + delta * t)
}

fn lerp_hours(a: f32, b: f32, t: f32) -> f32 {
    let delta = (b - a + 36.0).rem_euclid(HOURS_PER_DAY) - 12.0;
    normalize_hours(a + delta * t)
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn catmull_rom_f32(p0: f32, p1: f32, p2: f32, p3: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}

fn catmull_rom_vec3(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f32) -> Vec3 {
    Vec3::new(
        catmull_rom_f32(p0.x, p1.x, p2.x, p3.x, t),
        catmull_rom_f32(p0.y, p1.y, p2.y, p3.y, t),
        catmull_rom_f32(p0.z, p1.z, p2.z, p3.z, t),
    )
}

fn clamp_non_negative_vec3(v: Vec3) -> Vec3 {
    Vec3::new(v.x.max(0.0), v.y.max(0.0), v.z.max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1e-4;

    fn approx(a: f32, b: f32, eps: f32) {
        assert!(
            (a - b).abs() <= eps,
            "expected {a} ≈ {b} (diff {}, eps {eps})",
            (a - b).abs()
        );
    }

    #[test]
    fn normalize_hours_and_degrees_edge_cases() {
        approx(normalize_hours(0.0), 0.0, EPS);
        approx(normalize_hours(24.0), 0.0, EPS);
        approx(normalize_hours(49.5), 1.5, EPS);
        approx(normalize_hours(-1.5), 22.5, EPS);
        approx(normalize_hours(f32::NAN), 0.0, EPS);
        approx(normalize_hours(f32::INFINITY), 0.0, EPS);

        approx(normalize_degrees(360.0), 0.0, EPS);
        approx(normalize_degrees(-90.0), 270.0, EPS);
        approx(normalize_degrees(f32::NEG_INFINITY), 0.0, EPS);
    }

    #[test]
    fn sun_direction_is_unit_and_matches_cardinals() {
        let zenith = sun_direction_from_angles(90.0, 0.0);
        approx(zenith.length(), 1.0, EPS);
        approx(zenith.y, 1.0, EPS);

        let east_horizon = sun_direction_from_angles(0.0, 90.0);
        approx(east_horizon.x, 1.0, EPS);
        approx(east_horizon.y, 0.0, EPS);
        approx(east_horizon.z, 0.0, EPS);

        let north_horizon = sun_direction_from_angles(0.0, 0.0);
        approx(north_horizon.z, 1.0, EPS);
        approx(north_horizon.length(), 1.0, EPS);
    }

    #[test]
    fn default_day_cycle_noon_and_midnight() {
        let sys = WeatherSystem::default_day_cycle();
        let noon = sys.evaluate_at(12.0);
        assert!(noon.is_daytime());
        assert!(!noon.is_twilight());
        approx(noon.sun_intensity, 1.0, EPS);
        approx(noon.sun_direction.length(), 1.0, EPS);

        let midnight = sys.evaluate_at(0.0);
        assert!(!midnight.is_daytime());
        assert!(midnight.sun_intensity < noon.sun_intensity);
        assert!(midnight.ambient_intensity < noon.ambient_intensity);

        let dawn = sys.evaluate_at(5.5);
        assert!(dawn.is_twilight());
    }

    #[test]
    fn wraps_smoothly_across_midnight() {
        let mut sys = WeatherSystem::new(vec![
            WeatherKeyframe {
                time_hours: 22.0,
                sun_elevation_deg: -40.0,
                sun_azimuth_deg: 350.0,
                sun_color: Vec3::new(0.2, 0.2, 0.4),
                sun_intensity: 0.1,
                ambient_color: Vec3::new(0.1, 0.1, 0.2),
                ambient_intensity: 0.2,
                fog_color: Vec3::new(0.05, 0.05, 0.1),
                fog_density: 0.01,
                rain_intensity: 0.0,
                snow_intensity: 0.0,
                cloud_coverage: 0.0,
                wind_strength: 0.2,
            },
            WeatherKeyframe {
                time_hours: 2.0,
                sun_elevation_deg: -40.0,
                sun_azimuth_deg: 10.0,
                sun_color: Vec3::new(0.2, 0.2, 0.4),
                sun_intensity: 0.3,
                ambient_color: Vec3::new(0.1, 0.1, 0.2),
                ambient_intensity: 0.4,
                fog_color: Vec3::new(0.05, 0.05, 0.1),
                fog_density: 0.03,
                rain_intensity: 0.0,
                snow_intensity: 0.0,
                cloud_coverage: 0.0,
                wind_strength: 0.6,
            },
        ]);
        sys.set_interpolation(WeatherInterpolation::Linear);

        let mid = sys.evaluate_at(0.0);
        approx(mid.sun_azimuth_deg, 0.0, EPS);
        approx(mid.sun_intensity, 0.2, EPS);
        approx(mid.ambient_intensity, 0.3, EPS);
        approx(mid.fog_density, 0.02, EPS);
        approx(mid.wind_strength, 0.4, EPS);
    }

    #[test]
    fn interpolation_modes_match_endpoints_and_stay_clamped() {
        let mut sys = WeatherSystem::default_day_cycle();
        for mode in [
            WeatherInterpolation::Linear,
            WeatherInterpolation::SmoothStep,
            WeatherInterpolation::CatmullRom,
        ] {
            sys.set_interpolation(mode);
            let at_noon = sys.evaluate_at(12.0);
            approx(at_noon.sun_intensity, 1.0, EPS);
            approx(at_noon.sun_elevation_deg, 72.0, EPS);

            for hour in 0..96 {
                let s = sys.evaluate_at(hour as f32 * 0.25);
                assert!(s.sun_intensity >= 0.0);
                assert!(s.ambient_intensity >= 0.0);
                assert!(s.fog_density >= 0.0);
                assert!((0.0..=1.0).contains(&s.rain_intensity));
                assert!((0.0..=1.0).contains(&s.snow_intensity));
                assert!((0.0..=1.0).contains(&s.cloud_coverage));
                assert!(s.wind_strength >= 0.0);
                approx(s.sun_direction.length(), 1.0, 1e-3);
            }
        }
    }

    #[test]
    fn zero_and_one_keyframe_fallbacks() {
        let empty = WeatherSystem::new(vec![]);
        let s = empty.evaluate_at(6.0);
        approx(s.time_hours, 6.0, EPS);
        approx(s.sun_direction.length(), 1.0, EPS);

        let single = WeatherSystem::new(vec![WeatherKeyframe {
            time_hours: 10.0,
            sun_elevation_deg: 45.0,
            sun_azimuth_deg: 180.0,
            sun_color: Vec3::ONE,
            sun_intensity: 0.77,
            ambient_color: Vec3::splat(0.5),
            ambient_intensity: 0.33,
            fog_color: Vec3::splat(0.8),
            fog_density: 0.005,
            rain_intensity: 0.2,
            snow_intensity: 0.1,
            cloud_coverage: 0.4,
            wind_strength: 0.5,
        }]);
        let s1 = single.evaluate_at(22.0);
        approx(s1.time_hours, 22.0, EPS);
        approx(s1.sun_intensity, 0.77, EPS);
        approx(s1.precipitation_total(), 0.3, EPS);
    }

    #[test]
    fn advance_tracks_days_pause_and_reverse() {
        let mut sys = WeatherSystem::default_day_cycle();
        sys.set_time(23.0);
        sys.set_time_scale(2.0);
        sys.advance(1.0);
        approx(sys.time_hours(), 1.0, EPS);
        assert_eq!(sys.day_count(), 1);

        sys.set_paused(true);
        sys.advance(10.0);
        approx(sys.time_hours(), 1.0, EPS);
        assert_eq!(sys.day_count(), 1);

        sys.set_paused(false);
        sys.set_time_scale(-2.0);
        sys.advance(1.0);
        approx(sys.time_hours(), 23.0, EPS);
        assert_eq!(sys.day_count(), 0);
    }

    #[test]
    fn preset_transitions_blend_rain_and_fog() {
        let mut sys = WeatherSystem::default_day_cycle();
        sys.set_time(12.0);
        let clear = sys.evaluate();
        assert_eq!(clear.rain_intensity, 0.0);

        sys.transition_to_preset(WeatherPreset::Storm, 4.0);
        assert!(sys.is_transitioning());

        sys.advance(2.0);
        let mid = sys.evaluate();
        assert!(sys.is_transitioning());
        assert!(mid.rain_intensity > 0.2 && mid.rain_intensity < 0.8);
        assert!(mid.fog_density > clear.fog_density);
        assert!(mid.sun_intensity < clear.sun_intensity);

        sys.advance(2.0);
        assert!(!sys.is_transitioning());
        let storm = sys.evaluate();
        approx(storm.rain_intensity, 1.0, EPS);
        approx(storm.cloud_coverage, 1.0, EPS);
        assert_eq!(sys.active_preset(), WeatherPreset::Storm);

        sys.set_preset_immediate(WeatherPreset::Snow);
        let snow = sys.evaluate();
        approx(snow.snow_intensity, 0.8, EPS);
        approx(snow.rain_intensity, 0.0, EPS);
    }

    #[test]
    fn subdividing_frames_preserves_the_clock_and_transition() {
        let mut whole = WeatherSystem::default();
        whole.set_time_scale(1.0 / 65536.0);
        whole.transition_to_preset(WeatherPreset::Storm, 4.0);
        let mut split = whole.clone();
        whole.advance(2.0);
        for _ in 0..128 {
            split.advance(1.0 / 64.0);
        }
        assert!(whole.time_hours() > 12.0);
        assert_eq!(whole.evaluate(), split.evaluate());
    }

    #[test]
    fn midnight_is_reported_only_when_the_day_wraps() {
        let mut weather = WeatherSystem::default();
        let last_hour = HOURS_PER_DAY.next_down();
        weather.set_time(last_hour);
        weather.set_time_scale(1.0);
        let half_step = (HOURS_PER_DAY - last_hour) * 0.5;
        weather.advance(half_step);
        assert_eq!(weather.time_hours(), last_hour);
        assert_eq!(weather.day_count(), 0);
        weather.advance(half_step);
        assert_eq!(weather.time_hours(), 0.0);
        assert_eq!(weather.day_count(), 1);
    }

    #[test]
    fn interrupted_transition_resumes_from_save_and_lands_on_target() {
        let mut weather = WeatherSystem::default();
        weather.set_paused(true);
        weather.transition_to_preset(WeatherPreset::Storm, 2.0);
        weather.advance(0.75);
        let before = weather.evaluate();
        weather.transition_to_preset(WeatherPreset::Snow, 4.0);
        assert_eq!(weather.evaluate(), before);
        weather.advance(1.0);
        let mut loaded = WeatherSystem::from_json(&weather.to_json().unwrap()).unwrap();
        loaded.advance(1.0);
        weather.advance(1.0);
        assert_eq!(loaded.evaluate(), weather.evaluate());
        loaded.advance(2.0);
        weather.advance(5.0);
        assert!(!loaded.is_transitioning());
        assert_eq!(loaded.evaluate(), weather.evaluate());
        weather.set_preset_immediate(WeatherPreset::Snow);
        assert_eq!(loaded.evaluate(), weather.evaluate());
    }

    #[test]
    fn json_roundtrip_preserves_and_sorts_keyframes() {
        let mut sys = WeatherSystem::default_day_cycle();
        sys.set_time(17.25);
        sys.set_interpolation(WeatherInterpolation::CatmullRom);
        sys.set_preset_immediate(WeatherPreset::Rain);

        let json = sys.to_json().expect("serialize");
        let loaded = WeatherSystem::from_json(&json).expect("deserialize");
        assert_eq!(loaded, sys);
    }

    #[test]
    fn weather_state_blend_interpolates_fields() {
        let sys = WeatherSystem::default_day_cycle();
        let a = sys.evaluate_at(0.0);
        let b = sys.evaluate_at(12.0);
        let mid = WeatherState::blend(&a, &b, 0.5);
        approx(
            mid.sun_intensity,
            0.5 * (a.sun_intensity + b.sun_intensity),
            EPS,
        );
        approx(mid.sun_direction.length(), 1.0, EPS);
    }
}
