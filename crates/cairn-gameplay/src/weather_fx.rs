//! Weather FX planner for precipitation particle budgets, lightning flash
//! scheduling, and wind gust vector modulation.
//!
//! This module is purely deterministic and engine-agnostic: given a
//! [`WeatherState`], quality settings, and simulation time, [`WeatherFxPlanner`]
//! produces a [`WeatherFxFrame`] describing:
//! - Clamped per-type particle budgets for **rain**, **snow**, and **ash**
//! - A deterministic rolling schedule of **lightning flashes** with sub-flashes
//!   and speed-of-sound thunder delays
//! - Spatially coherent **wind gust** vectors with layered turbulence and sway

use crate::weather::WeatherState as AtmosphereState;
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

/// High-level weather archetype driving precipitation, wind, and lightning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum WeatherKind {
    /// Clear sky with light ambient breeze and no precipitation.
    #[default]
    Clear,
    /// Steady rainfall without electrical activity.
    Rain,
    /// Heavy rain with gusts and scheduled lightning flashes.
    Storm,
    /// Calm to moderate snowfall.
    Snow,
    /// High-wind heavy snowfall with reduced visibility.
    Blizzard,
    /// Volcanic or wildfire ashfall drifting through the air.
    Ashfall,
}

impl WeatherKind {
    /// Default precipitation weights `(rain, snow, ash)` for this archetype.
    #[must_use]
    pub const fn default_precipitation_weights(self) -> (f32, f32, f32) {
        match self {
            Self::Clear => (0.0, 0.0, 0.0),
            Self::Rain => (0.75, 0.0, 0.0),
            Self::Storm => (1.0, 0.0, 0.0),
            Self::Snow => (0.0, 0.7, 0.0),
            Self::Blizzard => (0.0, 1.0, 0.0),
            Self::Ashfall => (0.0, 0.0, 0.85),
        }
    }

    /// Default lightning activity factor in `0.0..=1.0`.
    #[must_use]
    pub const fn default_lightning_activity(self) -> f32 {
        match self {
            Self::Storm => 1.0,
            Self::Blizzard => 0.15,
            Self::Ashfall => 0.25,
            Self::Rain => 0.05,
            Self::Clear | Self::Snow => 0.0,
        }
    }

    /// Default wind intensity multiplier for this archetype.
    #[must_use]
    pub const fn default_wind_scale(self) -> f32 {
        match self {
            Self::Clear => 0.2,
            Self::Rain => 0.55,
            Self::Storm => 1.0,
            Self::Snow => 0.35,
            Self::Blizzard => 1.25,
            Self::Ashfall => 0.45,
        }
    }

    /// Default ambient fog density multiplier for this archetype.
    #[must_use]
    pub const fn default_fog_multiplier(self) -> f32 {
        match self {
            Self::Clear => 1.0,
            Self::Rain => 1.8,
            Self::Storm => 2.6,
            Self::Snow => 2.1,
            Self::Blizzard => 4.0,
            Self::Ashfall => 3.2,
        }
    }
}

/// Precipitation particle family managed by the budget planner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PrecipitationType {
    /// Fast falling streaks affected strongly by gravity and moderately by wind.
    Rain,
    /// Slow drifting flakes with high swirl and low fall speed.
    Snow,
    /// Buoyant embers/ash flakes drifting laterally with upward drafts.
    Ash,
}

/// Quality tier scaling precipitation particle budgets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum WeatherQuality {
    /// Minimal particle count for low-end GPUs or handheld targets.
    Low,
    /// Balanced visual density and cost.
    #[default]
    Medium,
    /// Dense atmospheric precipitation.
    High,
    /// Maximum cinematic particle density.
    Ultra,
}

impl WeatherQuality {
    /// Scalar multiplier applied to requested particle counts.
    #[must_use]
    pub const fn scale(self) -> f32 {
        match self {
            Self::Low => 0.35,
            Self::Medium => 0.65,
            Self::High => 1.0,
            Self::Ultra => 1.4,
        }
    }
}

/// Instantaneous weather parameters consumed by the planner.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WeatherState {
    /// Active weather archetype.
    pub kind: WeatherKind,
    /// Overall intensity in `0.0..=1.0`.
    pub intensity: f32,
    /// Optional explicit rain weight override (`0.0..=1.0`).
    pub rain_weight: f32,
    /// Optional explicit snow weight override (`0.0..=1.0`).
    pub snow_weight: f32,
    /// Optional explicit ash weight override (`0.0..=1.0`).
    pub ash_weight: f32,
    /// Lightning frequency/activity scale in `0.0..=1.0`.
    pub lightning_activity: f32,
    /// Wind strength scale (non-negative).
    pub wind_scale: f32,
    /// Fog density multiplier (at least `1.0`).
    pub fog_multiplier: f32,
}

impl WeatherState {
    /// Builds a preset state from a [`WeatherKind`] and normalized intensity.
    #[must_use]
    pub fn preset(kind: WeatherKind, intensity: f32) -> Self {
        let clamped = clamp_unit(intensity);
        let (r, s, a) = kind.default_precipitation_weights();
        Self {
            kind,
            intensity: clamped,
            rain_weight: r * clamped,
            snow_weight: s * clamped,
            ash_weight: a * clamped,
            lightning_activity: kind.default_lightning_activity() * clamped,
            wind_scale: lerp(0.15, kind.default_wind_scale(), clamped),
            fog_multiplier: lerp(1.0, kind.default_fog_multiplier(), clamped),
        }
    }

    /// Linearly interpolates between two weather states with `t` clamped to `0.0..=1.0`.
    #[must_use]
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let u = clamp_unit(t);
        Self {
            kind: if u < 0.5 { self.kind } else { other.kind },
            intensity: lerp(self.intensity, other.intensity, u),
            rain_weight: lerp(self.rain_weight, other.rain_weight, u),
            snow_weight: lerp(self.snow_weight, other.snow_weight, u),
            ash_weight: lerp(self.ash_weight, other.ash_weight, u),
            lightning_activity: lerp(self.lightning_activity, other.lightning_activity, u),
            wind_scale: lerp(self.wind_scale, other.wind_scale, u),
            fog_multiplier: lerp(self.fog_multiplier, other.fog_multiplier, u),
        }
    }

    /// Smoothly interpolates using cubic Hermite smoothstep.
    #[must_use]
    pub fn smooth_blend(self, other: Self, t: f32) -> Self {
        let u = clamp_unit(t);
        let s = u * u * (3.0 - 2.0 * u);
        self.lerp(other, s)
    }

    /// Clamps all numeric fields into valid finite ranges.
    #[must_use]
    pub fn sanitized(self) -> Self {
        Self {
            kind: self.kind,
            intensity: clamp_unit(self.intensity),
            rain_weight: clamp_unit(self.rain_weight),
            snow_weight: clamp_unit(self.snow_weight),
            ash_weight: clamp_unit(self.ash_weight),
            lightning_activity: clamp_unit(self.lightning_activity),
            wind_scale: sanitize_non_negative(self.wind_scale),
            fog_multiplier: sanitize_non_negative(self.fog_multiplier).max(1.0),
        }
    }
}

impl Default for WeatherState {
    fn default() -> Self {
        Self::preset(WeatherKind::Clear, 0.0)
    }
}

/// Configuration for rain, snow, and ash particle budget computation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ParticleBudgetConfig {
    /// Hard upper bound on combined active particles across all families.
    pub max_total_particles: u32,
    /// Active particle target at full rain weight and `High` quality.
    pub rain_max_active: u32,
    /// Active particle target at full snow weight and `High` quality.
    pub snow_max_active: u32,
    /// Active particle target at full ash weight and `High` quality.
    pub ash_max_active: u32,
    /// Rain particle spawn rate per second at full intensity.
    pub rain_spawn_rate: f32,
    /// Snow particle spawn rate per second at full intensity.
    pub snow_spawn_rate: f32,
    /// Ash particle spawn rate per second at full intensity.
    pub ash_spawn_rate: f32,
    /// Spawn volume radius around the camera in meters.
    pub base_spawn_radius_m: f32,
    /// Global quality tier.
    pub quality: WeatherQuality,
    /// Extra density multiplier when camera is moving slowly (`0.5..=2.0`).
    pub density_scale: f32,
}

impl Default for ParticleBudgetConfig {
    fn default() -> Self {
        Self {
            max_total_particles: 20_000,
            rain_max_active: 16_000,
            snow_max_active: 12_000,
            ash_max_active: 8_000,
            rain_spawn_rate: 8_000.0,
            snow_spawn_rate: 2_400.0,
            ash_spawn_rate: 1_200.0,
            base_spawn_radius_m: 38.0,
            quality: WeatherQuality::Medium,
            density_scale: 1.0,
        }
    }
}

/// Computed emitter budget for a single precipitation family.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ParticleEmitterBudget {
    /// Precipitation family this budget controls.
    pub kind: PrecipitationType,
    /// Maximum concurrent live particles allocated this frame.
    pub active_cap: u32,
    /// Target emission rate in particles per second.
    pub spawn_rate_per_sec: f32,
    /// Nominal vertical fall speed in meters per second (positive downward).
    pub fall_speed_mps: f32,
    /// Minimum and maximum particle world-space size in meters.
    pub size_range_m: [f32; 2],
    /// Opacity multiplier in `0.0..=1.0`.
    pub alpha: f32,
    /// Velocity-aligned stretch length in meters (primarily for rain streaks).
    pub streak_length_m: f32,
    /// Lateral turbulence/swirl coupling factor.
    pub swirl_strength: f32,
    /// Spawn radius around the active camera in meters.
    pub spawn_radius_m: f32,
}

impl ParticleEmitterBudget {
    /// Returns `true` if any particles are budgeted for this family.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active_cap > 0 && self.spawn_rate_per_sec > 0.0
    }
}

/// Combined particle budget plan for rain, snow, and ash.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ParticleBudgetReport {
    /// Rain emitter budget.
    pub rain: ParticleEmitterBudget,
    /// Snow emitter budget.
    pub snow: ParticleEmitterBudget,
    /// Ash emitter budget.
    pub ash: ParticleEmitterBudget,
    /// Sum of allocated `active_cap` values.
    pub total_active_cap: u32,
    /// Configured global maximum active particle count.
    pub max_total_particles: u32,
    /// `true` when requested counts exceeded `max_total_particles` and were clamped.
    pub budget_saturated: bool,
    /// Effective quality multiplier applied.
    pub quality_scale: f32,
}

impl ParticleBudgetReport {
    /// Computes clamped particle budgets for the given weather state and wind speed.
    #[must_use]
    pub fn compute(
        config: &ParticleBudgetConfig,
        state: &WeatherState,
        wind_speed_mps: f32,
    ) -> Self {
        Self::from_weights(
            config,
            state.rain_weight,
            state.snow_weight,
            state.ash_weight,
            wind_speed_mps,
        )
    }

    fn from_weights(
        config: &ParticleBudgetConfig,
        rain_weight: f32,
        snow_weight: f32,
        ash_weight: f32,
        wind_speed_mps: f32,
    ) -> Self {
        let rain_weight = clamp_unit(rain_weight);
        let snow_weight = clamp_unit(snow_weight);
        let ash_weight = clamp_unit(ash_weight);
        let quality_scale = config.quality.scale() * config.density_scale.clamp(0.1, 4.0);
        let wind_speed = sanitize_non_negative(wind_speed_mps);

        let raw_rain =
            (f64::from(config.rain_max_active) * f64::from(rain_weight) * f64::from(quality_scale))
                .round() as u64;
        let raw_snow =
            (f64::from(config.snow_max_active) * f64::from(snow_weight) * f64::from(quality_scale))
                .round() as u64;
        let raw_ash =
            (f64::from(config.ash_max_active) * f64::from(ash_weight) * f64::from(quality_scale))
                .round() as u64;

        let raw_total = raw_rain.saturating_add(raw_snow).saturating_add(raw_ash);
        let cap = u64::from(config.max_total_particles);
        let (alloc_rain, alloc_snow, alloc_ash, saturated) = if cap == 0 {
            (0u32, 0u32, 0u32, raw_total > 0)
        } else if raw_total > cap {
            let scale = cap as f64 / raw_total as f64;
            let mut r = (raw_rain as f64 * scale).floor() as u64;
            let mut sn = (raw_snow as f64 * scale).floor() as u64;
            let mut a = (raw_ash as f64 * scale).floor() as u64;
            let mut remainder = cap.saturating_sub(r + sn + a);

            // Distribute rounding remainder to active families with largest raw demand.
            let mut order = [(0usize, raw_rain), (1, raw_snow), (2, raw_ash)];
            order.sort_by_key(|entry| std::cmp::Reverse(entry.1));
            for (idx, raw) in order {
                if remainder == 0 {
                    break;
                }
                if raw > 0 {
                    match idx {
                        0 => r += 1,
                        1 => sn += 1,
                        _ => a += 1,
                    }
                    remainder -= 1;
                }
            }
            (r as u32, sn as u32, a as u32, true)
        } else {
            (raw_rain as u32, raw_snow as u32, raw_ash as u32, false)
        };

        let clamp_ratio = |alloc: u32, raw: u64| -> f32 {
            if raw == 0 {
                0.0
            } else {
                (alloc as f64 / raw as f64).clamp(0.0, 1.0) as f32
            }
        };

        let radius = sanitize_non_negative(config.base_spawn_radius_m).max(1.0);

        let rain = ParticleEmitterBudget {
            kind: PrecipitationType::Rain,
            active_cap: alloc_rain,
            spawn_rate_per_sec: if alloc_rain == 0 {
                0.0
            } else {
                sanitize_non_negative(config.rain_spawn_rate)
                    * rain_weight
                    * quality_scale
                    * clamp_ratio(alloc_rain, raw_rain)
            },
            fall_speed_mps: lerp(12.0, 21.0, rain_weight),
            size_range_m: [0.015, 0.032],
            alpha: lerp(0.0, 0.72, rain_weight),
            streak_length_m: 0.35 + (wind_speed * 0.04).min(0.95),
            swirl_strength: 0.15,
            spawn_radius_m: radius,
        };

        let snow = ParticleEmitterBudget {
            kind: PrecipitationType::Snow,
            active_cap: alloc_snow,
            spawn_rate_per_sec: if alloc_snow == 0 {
                0.0
            } else {
                sanitize_non_negative(config.snow_spawn_rate)
                    * snow_weight
                    * quality_scale
                    * clamp_ratio(alloc_snow, raw_snow)
            },
            fall_speed_mps: lerp(1.1, 2.6, snow_weight) + (wind_speed * 0.06).min(1.5),
            size_range_m: [0.035, 0.095],
            alpha: lerp(0.0, 0.9, snow_weight),
            streak_length_m: 0.0,
            swirl_strength: 0.85,
            spawn_radius_m: radius * 1.1,
        };

        let ash = ParticleEmitterBudget {
            kind: PrecipitationType::Ash,
            active_cap: alloc_ash,
            spawn_rate_per_sec: if alloc_ash == 0 {
                0.0
            } else {
                sanitize_non_negative(config.ash_spawn_rate)
                    * ash_weight
                    * quality_scale
                    * clamp_ratio(alloc_ash, raw_ash)
            },
            fall_speed_mps: lerp(0.45, 1.35, ash_weight),
            size_range_m: [0.025, 0.08],
            alpha: lerp(0.0, 0.8, ash_weight),
            streak_length_m: 0.0,
            swirl_strength: 1.25,
            spawn_radius_m: radius * 1.2,
        };

        Self {
            rain,
            snow,
            ash,
            total_active_cap: alloc_rain
                .saturating_add(alloc_snow)
                .saturating_add(alloc_ash),
            max_total_particles: config.max_total_particles,
            budget_saturated: saturated,
            quality_scale,
        }
    }
}

/// Configuration for deterministic lightning flash scheduling.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LightningConfig {
    /// Master enable toggle for lightning scheduling.
    pub enabled: bool,
    /// Minimum seconds between strike events at full activity.
    pub min_interval_sec: f32,
    /// Maximum seconds between strike events at full activity.
    pub max_interval_sec: f32,
    /// Nominal duration of a primary flash pulse in seconds.
    pub flash_duration_sec: f32,
    /// Chance in `0.0..=1.0` that a strike includes multiple sub-flashes.
    pub multi_strike_probability: f32,
    /// Maximum number of sub-flashes in one strike event (at least 1).
    pub max_sub_flashes: u32,
    /// Minimum strike distance from the camera in meters.
    pub min_distance_m: f32,
    /// Maximum strike distance from the camera in meters.
    pub max_distance_m: f32,
    /// Thunder propagation delay in seconds per kilometer (~2.92 s/km at 20 °C).
    pub thunder_delay_per_km_sec: f32,
    /// Base flash intensity multiplier before distance attenuation.
    pub base_intensity: f32,
    /// Lookahead horizon in seconds for pre-scheduled lightning events.
    pub lookahead_sec: f32,
}

impl Default for LightningConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            min_interval_sec: 4.5,
            max_interval_sec: 16.0,
            flash_duration_sec: 0.22,
            multi_strike_probability: 0.55,
            max_sub_flashes: 3,
            min_distance_m: 180.0,
            max_distance_m: 2_800.0,
            thunder_delay_per_km_sec: 1_000.0 / 343.0,
            base_intensity: 2.5,
            lookahead_sec: 30.0,
        }
    }
}

/// A single pulse inside a lightning strike event.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LightningSubFlash {
    /// Offset in seconds relative to [`LightningEvent::trigger_time_sec`].
    pub offset_sec: f32,
    /// Duration of this flash pulse in seconds.
    pub duration_sec: f32,
    /// Normalized pulse amplitude multiplier.
    pub intensity: f32,
    /// Linear RGB color tint for this pulse.
    pub color_tint: Vec3,
}

/// Scheduled lightning strike with optional sub-flashes and thunder timing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LightningEvent {
    /// Monotonically increasing unique event identifier.
    pub id: u64,
    /// Simulation timestamp when the primary flash begins.
    pub trigger_time_sec: f32,
    /// Simulation timestamp when the corresponding thunder arrives.
    pub thunder_time_sec: f32,
    /// Distance from the listener/camera in meters.
    pub distance_m: f32,
    /// Normalized horizontal direction vector from listener toward the strike.
    pub direction: Vec2,
    /// Distance-attenuated peak flash intensity.
    pub peak_intensity: f32,
    /// One or more sequential flash pulses belonging to this strike.
    pub sub_flashes: Vec<LightningSubFlash>,
}

impl LightningEvent {
    /// Timestamp when the final sub-flash finishes.
    #[must_use]
    pub fn end_time_sec(&self) -> f32 {
        self.sub_flashes
            .iter()
            .map(|sf| self.trigger_time_sec + sf.offset_sec + sf.duration_sec)
            .fold(self.trigger_time_sec, f32::max)
    }

    /// Evaluates the instantaneous flash contribution at `time_sec`.
    #[must_use]
    pub fn sample_intensity(&self, time_sec: f32) -> f32 {
        if time_sec < self.trigger_time_sec {
            return 0.0;
        }
        let elapsed = time_sec - self.trigger_time_sec;
        let mut best = 0.0f32;
        for sf in &self.sub_flashes {
            if elapsed >= sf.offset_sec
                && elapsed <= sf.offset_sec + sf.duration_sec
                && sf.duration_sec > 0.0
            {
                let u = ((elapsed - sf.offset_sec) / sf.duration_sec).clamp(0.0, 1.0);
                // Fast rise, exponential-like decay for crisp bolt flicker.
                let env = if u < 0.15 {
                    u / 0.15
                } else {
                    (1.0 - (u - 0.15) / 0.85).powf(2.2)
                };
                best = best.max(self.peak_intensity * sf.intensity * env);
            }
        }
        best
    }
}

/// Instantaneous sampled lightning state for rendering and audio triggers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LightningSample {
    /// Active flash brightness contribution for this frame.
    pub flash_intensity: f32,
    /// Dominant linear RGB tint of the active flash.
    pub sky_tint: Vec3,
    /// Active lightning event id if currently flashing.
    pub active_event_id: Option<u64>,
    /// Event ids whose thunder delay elapsed during this step.
    pub thunder_triggered_ids: Vec<u64>,
}

impl Default for LightningSample {
    fn default() -> Self {
        Self {
            flash_intensity: 0.0,
            sky_tint: Vec3::ONE,
            active_event_id: None,
            thunder_triggered_ids: Vec::new(),
        }
    }
}

/// Deterministic lightning flash scheduler with thunder arrival tracking.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LightningScheduler {
    config: LightningConfig,
    rng_state: u64,
    next_id: u64,
    next_schedule_time_sec: f32,
    events: Vec<LightningEvent>,
    dispatched_thunder_ids: Vec<u64>,
}

impl LightningScheduler {
    /// Creates a new scheduler seeded deterministically with `seed`.
    #[must_use]
    pub fn new(config: LightningConfig, seed: u64) -> Self {
        Self {
            config,
            rng_state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
            next_id: 1,
            next_schedule_time_sec: 0.0,
            events: Vec::new(),
            dispatched_thunder_ids: Vec::new(),
        }
    }

    /// Returns the active lightning configuration.
    #[must_use]
    pub const fn config(&self) -> &LightningConfig {
        &self.config
    }

    /// Updates the lightning configuration.
    pub fn set_config(&mut self, config: LightningConfig) {
        self.config = config;
    }

    /// Clears scheduled events and resets the deterministic sequence.
    pub fn reset(&mut self, seed: u64) {
        self.rng_state = if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        };
        self.next_id = 1;
        self.next_schedule_time_sec = 0.0;
        self.events.clear();
        self.dispatched_thunder_ids.clear();
    }

    /// Returns the currently retained upcoming/active lightning events.
    #[must_use]
    pub fn events(&self) -> &[LightningEvent] {
        &self.events
    }

    /// Fills the rolling lookahead schedule up to `current_time_sec + lookahead_sec`
    /// and returns the sampled flash state at `current_time_sec`.
    pub fn sample_and_update(&mut self, current_time_sec: f32, activity: f32) -> LightningSample {
        let now = sanitize_non_negative(current_time_sec);
        let act = clamp_unit(activity);

        if self.config.enabled && act > 0.01 {
            if self.next_schedule_time_sec < now {
                self.next_schedule_time_sec = now + self.roll_interval(act);
            }
            let horizon = now + sanitize_non_negative(self.config.lookahead_sec).max(1.0);
            while self.next_schedule_time_sec <= horizon {
                let trigger_time = self.next_schedule_time_sec;
                let event = self.build_event(trigger_time);
                self.events.push(event);
                self.next_schedule_time_sec += self.roll_interval(act);
            }
        }

        let mut flash_intensity = 0.0f32;
        let mut sky_tint = Vec3::ONE;
        let mut active_event_id = None;
        let mut thunder_triggered_ids = Vec::new();

        for event in &self.events {
            let val = event.sample_intensity(now);
            if val > flash_intensity {
                flash_intensity = val;
                active_event_id = Some(event.id);
                if let Some(first) = event.sub_flashes.first() {
                    sky_tint = first.color_tint;
                }
            }
            if now >= event.thunder_time_sec && !self.dispatched_thunder_ids.contains(&event.id) {
                thunder_triggered_ids.push(event.id);
            }
        }

        self.dispatched_thunder_ids
            .extend_from_slice(&thunder_triggered_ids);

        // Retain events until both their flash and thunder have completed.
        let dispatched = &self.dispatched_thunder_ids;
        self.events
            .retain(|ev| now <= ev.end_time_sec() + 0.25 || !dispatched.contains(&ev.id));

        // Keep dispatched id buffer bounded to ids still tracked in `self.events`.
        let active_ids: Vec<u64> = self.events.iter().map(|e| e.id).collect();
        self.dispatched_thunder_ids
            .retain(|id| active_ids.contains(id));

        LightningSample {
            flash_intensity,
            sky_tint,
            active_event_id,
            thunder_triggered_ids,
        }
    }

    fn roll_interval(&mut self, activity: f32) -> f32 {
        let min_i = sanitize_non_negative(self.config.min_interval_sec).max(0.25);
        let max_i = sanitize_non_negative(self.config.max_interval_sec).max(min_i);
        // Lower activity stretches intervals inversely without blowing up.
        let stretch = 1.0 / activity.clamp(0.1, 1.0);
        let r = self.next_f32();
        lerp(min_i, max_i, r) * stretch
    }

    fn build_event(&mut self, trigger_time_sec: f32) -> LightningEvent {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);

        let min_d = sanitize_non_negative(self.config.min_distance_m).max(10.0);
        let max_d = sanitize_non_negative(self.config.max_distance_m).max(min_d);
        let distance_m = lerp(min_d, max_d, self.next_f32());
        let angle = self.next_f32() * TAU;
        let direction = Vec2::new(angle.cos(), angle.sin());

        let delay_per_m = sanitize_non_negative(self.config.thunder_delay_per_km_sec) * 0.001;
        let thunder_time_sec = trigger_time_sec + distance_m * delay_per_m;

        // Smooth distance falloff so nearby strikes feel dramatically brighter.
        let dist_t = if max_d > min_d {
            ((distance_m - min_d) / (max_d - min_d)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let peak_intensity =
            sanitize_non_negative(self.config.base_intensity) * lerp(1.0, 0.25, dist_t);

        let base_dur = sanitize_non_negative(self.config.flash_duration_sec).max(0.05);
        let max_sub = self.config.max_sub_flashes.max(1);
        let multi = self.next_f32() < clamp_unit(self.config.multi_strike_probability);
        let count = if multi && max_sub > 1 {
            2 + (self.next_u64() as u32 % (max_sub - 1))
        } else {
            1
        };

        let mut sub_flashes = Vec::with_capacity(count as usize);
        let mut offset = 0.0f32;
        for i in 0..count {
            let dur = base_dur * lerp(0.55, 1.15, self.next_f32());
            let amp = if i == 0 {
                1.0
            } else {
                lerp(0.35, 0.85, self.next_f32())
            };
            let blue_shift = lerp(0.92, 1.0, self.next_f32());
            sub_flashes.push(LightningSubFlash {
                offset_sec: offset,
                duration_sec: dur,
                intensity: amp,
                color_tint: Vec3::new(0.82 * blue_shift, 0.89 * blue_shift, 1.0),
            });
            offset += dur + lerp(0.04, 0.16, self.next_f32());
        }

        LightningEvent {
            id,
            trigger_time_sec,
            thunder_time_sec,
            distance_m,
            direction,
            peak_intensity,
            sub_flashes,
        }
    }

    fn next_u64(&mut self) -> u64 {
        // SplitMix64: fast, deterministic, strong avalanche properties.
        self.rng_state = self.rng_state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng_state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_f32(&mut self) -> f32 {
        // Upper 24 bits mapped cleanly into [0.0, 1.0).
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }
}

/// Configuration for wind gust and turbulence modulation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindConfig {
    /// Prevailing horizontal wind direction (normalized internally).
    pub base_direction: Vec3,
    /// Steady baseline wind speed in meters per second.
    pub base_speed_mps: f32,
    /// Additional peak wind speed added at full gust in meters per second.
    pub gust_speed_mps: f32,
    /// Primary gust oscillation frequency in Hertz.
    pub gust_frequency_hz: f32,
    /// Exponent controlling gust sharpness (`1.0` smooth, `> 2.0` punchy spikes).
    pub gust_sharpness: f32,
    /// Amplitude of high-frequency vector turbulence in meters per second.
    pub turbulence_amplitude: f32,
    /// Spatial/temporal turbulence frequency multiplier.
    pub turbulence_frequency_hz: f32,
    /// Peak upward/downward draft contribution in meters per second.
    pub vertical_draft_mps: f32,
    /// Maximum yaw sway applied to the base wind direction in radians.
    pub direction_sway_rad: f32,
}

impl Default for WindConfig {
    fn default() -> Self {
        Self {
            base_direction: Vec3::new(0.8, 0.0, 0.6),
            base_speed_mps: 3.5,
            gust_speed_mps: 9.0,
            gust_frequency_hz: 0.14,
            gust_sharpness: 2.2,
            turbulence_amplitude: 1.6,
            turbulence_frequency_hz: 0.65,
            vertical_draft_mps: 0.45,
            direction_sway_rad: 0.35,
        }
    }
}

/// Instantaneous wind vector sample at a point in space and time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindSample {
    /// Combined world-space wind velocity vector in meters per second.
    pub velocity: Vec3,
    /// Normalized direction of `velocity` (falls back to base direction if zero).
    pub direction: Vec3,
    /// Scalar magnitude of `velocity` in meters per second.
    pub speed_mps: f32,
    /// Normalized gust envelope in `0.0..=1.0`.
    pub gust_factor: f32,
    /// Isolated high-frequency turbulence offset vector.
    pub turbulence: Vec3,
}

/// Deterministic wind field generating coherent gusts and directional sway.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindField {
    config: WindConfig,
}

impl WindField {
    /// Creates a new wind field from the given configuration.
    #[must_use]
    pub const fn new(config: WindConfig) -> Self {
        Self { config }
    }

    /// Returns the wind configuration.
    #[must_use]
    pub const fn config(&self) -> &WindConfig {
        &self.config
    }

    /// Updates the wind configuration.
    pub fn set_config(&mut self, config: WindConfig) {
        self.config = config;
    }

    /// Evaluates the modulated wind vector at `world_pos` and `time_sec` with `wind_scale`.
    #[must_use]
    pub fn sample(&self, time_sec: f32, world_pos: Vec3, wind_scale: f32) -> WindSample {
        let scale = sanitize_non_negative(wind_scale);
        let base_dir = safe_normalize(self.config.base_direction, Vec3::X);

        let gust_freq = sanitize_non_negative(self.config.gust_frequency_hz);
        let turb_freq = sanitize_non_negative(self.config.turbulence_frequency_hz);
        let sharpness = self.config.gust_sharpness.clamp(0.5, 8.0);

        // Coherent spatial phase offset so nearby entities share a moving gust front.
        let spatial_phase = world_pos.dot(base_dir) * 0.025 + world_pos.z * 0.013;
        let t = if time_sec.is_finite() { time_sec } else { 0.0 };

        let wave_a = (TAU * gust_freq * t - spatial_phase).sin();
        let wave_b = (TAU * (gust_freq * 0.53) * t + spatial_phase * 0.7 + 1.1).sin();
        let raw_gust = (0.5 + 0.35 * wave_a + 0.15 * wave_b).clamp(0.0, 1.0);
        let gust_factor = raw_gust.powf(sharpness);

        // Horizontal yaw sway around Y axis.
        let sway_angle =
            (TAU * (gust_freq * 0.41) * t + 0.6).sin() * self.config.direction_sway_rad;
        let (sin_s, cos_s) = sway_angle.sin_cos();
        let swayed_dir = safe_normalize(
            Vec3::new(
                base_dir.x * cos_s - base_dir.z * sin_s,
                base_dir.y,
                base_dir.x * sin_s + base_dir.z * cos_s,
            ),
            base_dir,
        );

        let base_speed = sanitize_non_negative(self.config.base_speed_mps);
        let gust_speed = sanitize_non_negative(self.config.gust_speed_mps);
        let main_speed = (base_speed + gust_speed * gust_factor) * scale;

        let turb_amp = sanitize_non_negative(self.config.turbulence_amplitude) * scale;
        let turb_x = (TAU * turb_freq * t + world_pos.x * 0.08 + world_pos.y * 0.05).sin();
        let turb_z = (TAU * (turb_freq * 1.17) * t + world_pos.z * 0.09 + 2.1).cos();
        let turb_y = (TAU * (turb_freq * 0.83) * t + world_pos.x * 0.04 - world_pos.z * 0.04
            + PI * 0.5)
            .sin();

        let turbulence = Vec3::new(
            turb_x * turb_amp,
            turb_y * sanitize_non_negative(self.config.vertical_draft_mps) * scale,
            turb_z * turb_amp,
        );

        let velocity = swayed_dir * main_speed + turbulence;
        let speed_mps = velocity.length();
        let direction = safe_normalize(velocity, swayed_dir);

        WindSample {
            velocity,
            direction,
            speed_mps,
            gust_factor,
            turbulence,
        }
    }
}

/// Renderer inputs derived from a single evaluated time-of-day and weather snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WeatherRenderParams {
    /// Rain intensity in `0.0..=1.0`, independent of the particle quality tier.
    pub rain_intensity: f32,
    /// Rain and snow emitter budgets, including wind-dependent streak length and fall speed.
    pub particles: ParticleBudgetReport,
    /// Local world-space wind sampled at the camera.
    pub wind: WindSample,
    /// Absolute exponential fog density, with weather modifiers already applied.
    pub fog_density: f32,
    /// Linear RGB fog color after weather tinting.
    pub fog_color: Vec3,
}

impl WeatherRenderParams {
    /// Samples the snapshot returned by [`crate::weather::WeatherSystem::evaluate`].
    /// Pass elapsed simulation seconds for wind animation, including across midnight.
    #[must_use]
    pub fn sample(
        weather: &AtmosphereState,
        time_sec: f32,
        camera_pos: Vec3,
        wind_field: &WindField,
        particle_config: &ParticleBudgetConfig,
    ) -> Self {
        let wind = wind_field.sample(time_sec, camera_pos, weather.wind_strength);
        let particles = ParticleBudgetReport::from_weights(
            particle_config,
            weather.rain_intensity,
            weather.snow_intensity,
            0.0,
            wind.speed_mps,
        );
        Self {
            rain_intensity: clamp_unit(weather.rain_intensity),
            particles,
            wind,
            fog_density: sanitize_non_negative(weather.fog_density),
            fog_color: Vec3::from_array(weather.fog_color.to_array().map(sanitize_non_negative)),
        }
    }
}

/// Aggregated per-frame output produced by [`WeatherFxPlanner`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeatherFxFrame {
    /// Current accumulated planner simulation time in seconds.
    pub time_sec: f32,
    /// Sanitized weather state used for this frame.
    pub state: WeatherState,
    /// Clamped rain, snow, and ash particle budgets.
    pub particles: ParticleBudgetReport,
    /// Modulated wind gust vector evaluated at the camera position.
    pub wind: WindSample,
    /// Sampled lightning flash intensity and newly due thunder ids.
    pub lightning: LightningSample,
    /// Suggested camera exposure boost from active lightning flashes.
    pub exposure_boost: f32,
    /// Suggested fog density multiplier.
    pub fog_density_factor: f32,
    /// Surface wetness delta (`-drying..+wetting`) for the current step.
    pub surface_wetness_delta: f32,
}

/// Unified deterministic Weather FX planner combining particle budgets,
/// lightning scheduling, and wind gust modulation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeatherFxPlanner {
    time_sec: f32,
    state: WeatherState,
    particle_config: ParticleBudgetConfig,
    lightning: LightningScheduler,
    wind: WindField,
}

impl WeatherFxPlanner {
    /// Creates a new planner with the given initial state, configs, and PRNG seed.
    #[must_use]
    pub fn new(
        state: WeatherState,
        particle_config: ParticleBudgetConfig,
        lightning_config: LightningConfig,
        wind_config: WindConfig,
        seed: u64,
    ) -> Self {
        Self {
            time_sec: 0.0,
            state: state.sanitized(),
            particle_config,
            lightning: LightningScheduler::new(lightning_config, seed),
            wind: WindField::new(wind_config),
        }
    }

    /// Creates a planner with sensible defaults for the given weather preset and seed.
    #[must_use]
    pub fn with_preset(kind: WeatherKind, intensity: f32, seed: u64) -> Self {
        Self::new(
            WeatherState::preset(kind, intensity),
            ParticleBudgetConfig::default(),
            LightningConfig::default(),
            WindConfig::default(),
            seed,
        )
    }

    /// Returns the accumulated simulation time in seconds.
    #[must_use]
    pub const fn time_sec(&self) -> f32 {
        self.time_sec
    }

    /// Returns the active weather state.
    #[must_use]
    pub const fn state(&self) -> &WeatherState {
        &self.state
    }

    /// Replaces the active weather state (sanitized automatically).
    pub fn set_state(&mut self, state: WeatherState) {
        self.state = state.sanitized();
    }

    /// Smoothly moves the active state toward `target` using `blend_alpha`.
    pub fn blend_toward(&mut self, target: WeatherState, blend_alpha: f32) {
        self.state = self.state.smooth_blend(target.sanitized(), blend_alpha);
    }

    /// Returns the active particle budget configuration.
    #[must_use]
    pub const fn particle_config(&self) -> &ParticleBudgetConfig {
        &self.particle_config
    }

    /// Replaces the active particle budget configuration.
    pub fn set_particle_config(&mut self, config: ParticleBudgetConfig) {
        self.particle_config = config;
    }

    /// Returns a reference to the lightning scheduler.
    #[must_use]
    pub const fn lightning(&self) -> &LightningScheduler {
        &self.lightning
    }

    /// Returns a reference to the wind field.
    #[must_use]
    pub const fn wind(&self) -> &WindField {
        &self.wind
    }

    /// Resets simulation time and reseeds the lightning scheduler.
    pub fn reset(&mut self, seed: u64) {
        self.time_sec = 0.0;
        self.lightning.reset(seed);
    }

    /// Advances simulation time by `dt_sec` and computes the full FX plan for `camera_pos`.
    pub fn update(&mut self, dt_sec: f32, camera_pos: Vec3) -> WeatherFxFrame {
        let dt = sanitize_non_negative(dt_sec);
        self.time_sec += dt;

        let wind = self
            .wind
            .sample(self.time_sec, camera_pos, self.state.wind_scale);
        let particles =
            ParticleBudgetReport::compute(&self.particle_config, &self.state, wind.speed_mps);
        let lightning = self
            .lightning
            .sample_and_update(self.time_sec, self.state.lightning_activity);

        let exposure_boost = (lightning.flash_intensity * 0.45).min(2.0);
        let surface_wetness_delta = if self.state.rain_weight > 0.02 {
            self.state.rain_weight * 0.12 * dt
        } else {
            -0.025 * dt
        };

        WeatherFxFrame {
            time_sec: self.time_sec,
            state: self.state,
            particles,
            wind,
            lightning,
            exposure_boost,
            fog_density_factor: self.state.fog_multiplier,
            surface_wetness_delta,
        }
    }
}

impl Default for WeatherFxPlanner {
    fn default() -> Self {
        Self::with_preset(WeatherKind::Clear, 0.0, 0xC412_F00D)
    }
}

#[inline]
fn clamp_unit(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[inline]
fn sanitize_non_negative(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn safe_normalize(v: Vec3, fallback: Vec3) -> Vec3 {
    let len_sq = v.length_squared();
    if len_sq.is_finite() && len_sq > 1.0e-8 {
        v / len_sq.sqrt()
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_weather_allocates_zero_precipitation() {
        let planner_state = WeatherState::preset(WeatherKind::Clear, 0.0);
        let report =
            ParticleBudgetReport::compute(&ParticleBudgetConfig::default(), &planner_state, 2.0);
        assert_eq!(report.rain.active_cap, 0);
        assert_eq!(report.snow.active_cap, 0);
        assert_eq!(report.ash.active_cap, 0);
        assert_eq!(report.total_active_cap, 0);
        assert!(!report.budget_saturated);
        assert!(!report.rain.is_active());
    }

    #[test]
    fn particle_budgets_clamp_proportionally_when_saturated() {
        let config = ParticleBudgetConfig {
            max_total_particles: 5_000,
            rain_max_active: 10_000,
            snow_max_active: 6_000,
            ash_max_active: 4_000,
            quality: WeatherQuality::High,
            density_scale: 1.0,
            ..Default::default()
        };
        let state = WeatherState {
            kind: WeatherKind::Storm,
            intensity: 1.0,
            rain_weight: 1.0,
            snow_weight: 1.0,
            ash_weight: 1.0,
            lightning_activity: 0.5,
            wind_scale: 1.0,
            fog_multiplier: 2.0,
        };
        let report = ParticleBudgetReport::compute(&config, &state, 10.0);
        assert!(report.budget_saturated);
        assert_eq!(report.total_active_cap, 5_000);
        assert!(report.rain.active_cap > report.snow.active_cap);
        assert!(report.snow.active_cap > report.ash.active_cap);
    }

    #[test]
    fn quality_tiers_scale_budgets_monotonically() {
        let state = WeatherState::preset(WeatherKind::Snow, 0.9);
        let caps: Vec<u32> = [
            WeatherQuality::Low,
            WeatherQuality::Medium,
            WeatherQuality::High,
            WeatherQuality::Ultra,
        ]
        .into_iter()
        .map(|quality| {
            let cfg = ParticleBudgetConfig {
                max_total_particles: 50_000,
                quality,
                ..Default::default()
            };
            ParticleBudgetReport::compute(&cfg, &state, 4.0)
                .snow
                .active_cap
        })
        .collect();
        assert!(caps[0] < caps[1] && caps[1] < caps[2] && caps[2] < caps[3]);
    }

    #[test]
    fn lightning_schedule_is_deterministic_for_same_seed() {
        let cfg = LightningConfig {
            min_interval_sec: 2.0,
            max_interval_sec: 5.0,
            lookahead_sec: 20.0,
            ..Default::default()
        };
        let mut a = LightningScheduler::new(cfg, 42);
        let mut b = LightningScheduler::new(cfg, 42);

        let _ = a.sample_and_update(0.0, 1.0);
        let _ = b.sample_and_update(0.0, 1.0);
        assert_eq!(a.events(), b.events());
        assert!(!a.events().is_empty());
    }

    #[test]
    fn lightning_flash_peaks_and_triggers_thunder_after_delay() {
        let cfg = LightningConfig {
            enabled: true,
            min_interval_sec: 1.0,
            max_interval_sec: 1.5,
            flash_duration_sec: 0.25,
            min_distance_m: 343.0,
            max_distance_m: 343.0,
            thunder_delay_per_km_sec: 1_000.0 / 343.0,
            lookahead_sec: 10.0,
            ..Default::default()
        };
        let mut scheduler = LightningScheduler::new(cfg, 7);
        let _ = scheduler.sample_and_update(0.0, 1.0);
        let first = scheduler.events()[0].clone();

        assert!((first.thunder_time_sec - (first.trigger_time_sec + 1.0)).abs() < 1.0e-3);
        let peak_t = first.trigger_time_sec + first.sub_flashes[0].duration_sec * 0.15;
        assert!(first.sample_intensity(peak_t) > 0.5);
        assert_eq!(first.sample_intensity(first.trigger_time_sec - 0.1), 0.0);

        let before_thunder = scheduler.sample_and_update(first.thunder_time_sec - 0.05, 1.0);
        assert!(!before_thunder.thunder_triggered_ids.contains(&first.id));

        let at_thunder = scheduler.sample_and_update(first.thunder_time_sec + 0.05, 1.0);
        assert!(at_thunder.thunder_triggered_ids.contains(&first.id));

        // Each event's thunder fires only once.
        let after_thunder = scheduler.sample_and_update(first.thunder_time_sec + 0.2, 1.0);
        assert!(!after_thunder.thunder_triggered_ids.contains(&first.id));
    }

    #[test]
    fn wind_field_modulates_over_time_and_respects_zero_scale() {
        let field = WindField::new(WindConfig::default());
        let calm = field.sample(3.0, Vec3::ZERO, 0.0);
        assert!(calm.speed_mps < 1.0e-5);
        assert_eq!(calm.velocity, Vec3::ZERO);

        let s0 = field.sample(0.0, Vec3::ZERO, 1.0);
        let s1 = field.sample(2.5, Vec3::ZERO, 1.0);
        assert!(s0.speed_mps > 0.0);
        assert!(s1.speed_mps > 0.0);
        assert!(s0.gust_factor >= 0.0 && s0.gust_factor <= 1.0);
        assert!(s1.gust_factor >= 0.0 && s1.gust_factor <= 1.0);
        assert!((s0.velocity - s1.velocity).length() > 0.01);
        assert!((s0.direction.length() - 1.0).abs() < 1.0e-4);
    }

    #[test]
    fn render_params_follow_the_evaluated_transition() {
        use crate::weather::{WeatherPreset, WeatherSystem};

        let mut weather = WeatherSystem::default();
        weather.set_paused(true);
        let field = WindField::new(WindConfig::default());
        let config = ParticleBudgetConfig::default();
        let camera = Vec3::new(10.0, 2.0, -5.0);
        let sample = |state: &AtmosphereState| {
            WeatherRenderParams::sample(state, 2.0, camera, &field, &config)
        };

        let clear = sample(&weather.evaluate());
        weather.transition_to_preset(WeatherPreset::Storm, 4.0);
        assert_eq!(sample(&weather.evaluate()), clear);
        weather.advance(2.0);
        let state = weather.evaluate();
        let mid = sample(&state);
        assert_eq!(mid.rain_intensity, 0.5);
        assert!(mid.particles.rain.is_active());
        assert_eq!(mid.wind, field.sample(2.0, camera, state.wind_strength));
        assert_eq!(mid.fog_density, state.fog_density);
        assert_eq!(mid.fog_color, state.fog_color);
        weather.advance(2.0);
        let storm = sample(&weather.evaluate());
        assert!(clear.particles.rain.active_cap < mid.particles.rain.active_cap);
        assert!(mid.particles.rain.active_cap < storm.particles.rain.active_cap);
        assert!(
            clear.wind.speed_mps < mid.wind.speed_mps && mid.wind.speed_mps < storm.wind.speed_mps
        );
        assert!(clear.fog_density < mid.fog_density && mid.fog_density < storm.fog_density);

        weather.transition_to_preset(WeatherPreset::Snow, 2.0);
        weather.advance(1.0);
        let mixed = sample(&weather.evaluate());
        assert!(mixed.particles.rain.is_active() && mixed.particles.snow.is_active());
    }

    #[test]
    fn planner_update_and_serde_roundtrip() {
        let mut planner = WeatherFxPlanner::with_preset(WeatherKind::Storm, 0.9, 1337);
        let frame = planner.update(0.5, Vec3::new(10.0, 2.0, -5.0));
        assert!(frame.particles.rain.is_active());
        assert!(frame.surface_wetness_delta > 0.0);
        assert!(frame.fog_density_factor > 1.0);

        let json = serde_json::to_string(&frame).expect("serialize WeatherFxFrame");
        let restored: WeatherFxFrame =
            serde_json::from_str(&json).expect("deserialize WeatherFxFrame");
        assert_eq!(frame.particles, restored.particles);
        assert_eq!(frame.state, restored.state);
        assert!((frame.time_sec - restored.time_sec).abs() < 1.0e-5);
    }

    #[test]
    fn negative_or_non_finite_inputs_are_sanitized() {
        let state = WeatherState {
            kind: WeatherKind::Ashfall,
            intensity: f32::NAN,
            rain_weight: -1.0,
            snow_weight: 2.0,
            ash_weight: f32::INFINITY,
            lightning_activity: -0.5,
            wind_scale: f32::NEG_INFINITY,
            fog_multiplier: 0.2,
        }
        .sanitized();
        assert_eq!(state.intensity, 0.0);
        assert_eq!(state.rain_weight, 0.0);
        assert_eq!(state.snow_weight, 1.0);
        assert_eq!(state.ash_weight, 0.0);
        assert_eq!(state.lightning_activity, 0.0);
        assert_eq!(state.wind_scale, 0.0);
        assert_eq!(state.fog_multiplier, 1.0);

        let mut planner = WeatherFxPlanner::default();
        let frame = planner.update(-2.0, Vec3::ZERO);
        assert_eq!(frame.time_sec, 0.0);
    }
}
