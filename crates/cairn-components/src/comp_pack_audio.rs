//! Audio gameplay component pack.
//!
//! Provides six standalone, serde-serializable components for dynamic music,
//! surface-aware footsteps, ambient sound emitters, voice/dialogue emitters,
//! Doppler pitch shifting, and geometry-based audio occlusion.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Linear interpolation helper for `f32`.
#[inline]
fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Converts a decibel attenuation value (e.g. `-6.0`) to a linear gain multiplier.
#[inline]
fn db_to_linear(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}

// ============================================================================
// 1. MusicZoneComponent
// ============================================================================

/// How a [`MusicZoneComponent`] transitions when the listener enters or exits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum MusicTransition {
    /// Smoothly crossfade between outgoing and incoming tracks.
    #[default]
    Crossfade,
    /// Quantize the transition to the next beat boundary using `bpm`.
    BeatSync,
    /// Switch instantly with no fade.
    Immediate,
    /// Fade the outgoing track to silence before fading the new track in.
    FadeOutFadeIn,
}

/// Bounding shape used to evaluate whether a listener is inside a music zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum MusicZoneShape {
    /// Sphere defined by `radius`.
    #[default]
    Sphere,
    /// Axis-aligned box defined by `half_extents`.
    Box,
}

/// Defines a spatial zone that drives adaptive/dynamic background music.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicZoneComponent {
    /// Whether this zone is currently active for evaluation.
    pub enabled: bool,
    /// Identifier of the music track or stem group associated with this zone.
    pub track_id: String,
    /// Higher priority zones preempt lower priority overlapping zones.
    pub priority: i32,
    /// Spatial volume shape.
    pub shape: MusicZoneShape,
    /// Bounding radius in meters (used when `shape == MusicZoneShape::Sphere`).
    pub radius: f32,
    /// Half-extents in meters (used when `shape == MusicZoneShape::Box`).
    pub half_extents: Vec3,
    /// Duration in seconds to fade this zone's music in.
    pub fade_in_sec: f32,
    /// Duration in seconds to fade this zone's music out.
    pub fade_out_sec: f32,
    /// Target normalized volume in `[0.0, 2.0]`.
    pub volume: f32,
    /// Whether the track should loop continuously.
    pub loop_track: bool,
    /// Current runtime blend weight in `[0.0, 1.0]`.
    pub current_weight: f32,
    /// Transition behavior used when entering/exiting the zone.
    pub transition: MusicTransition,
    /// Optional tempo (beats per minute) used for [`MusicTransition::BeatSync`].
    pub bpm: f32,
    /// Optional one-shot stinger clip played on entry.
    pub stinger_id: Option<String>,
    /// Whether lower-priority stingers or cues may temporarily interrupt this track.
    pub interruptible: bool,
    /// Optional ducking amount in decibels applied to lower-priority music stems.
    pub duck_lower_db: f32,
}

impl Default for MusicZoneComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            track_id: String::new(),
            priority: 0,
            shape: MusicZoneShape::Sphere,
            radius: 15.0,
            half_extents: Vec3::splat(10.0),
            fade_in_sec: 1.5,
            fade_out_sec: 2.0,
            volume: 1.0,
            loop_track: true,
            current_weight: 0.0,
            transition: MusicTransition::Crossfade,
            bpm: 120.0,
            stinger_id: None,
            interruptible: true,
            duck_lower_db: -6.0,
        }
    }
}

impl MusicZoneComponent {
    /// Creates a new spherical music zone with the given track identifier and radius.
    pub fn new(track_id: impl Into<String>, radius: f32) -> Self {
        Self {
            track_id: track_id.into(),
            radius: radius.max(0.0),
            ..Self::default()
        }
    }

    /// Returns `true` if `listener_local_pos` (relative to the zone center) falls inside.
    pub fn contains_point(&self, listener_local_pos: Vec3) -> bool {
        if !self.enabled {
            return false;
        }
        match self.shape {
            MusicZoneShape::Sphere => {
                let r = self.radius.max(0.0);
                listener_local_pos.length_squared() <= r * r
            }
            MusicZoneShape::Box => {
                let e = self.half_extents.abs();
                listener_local_pos.x.abs() <= e.x
                    && listener_local_pos.y.abs() <= e.y
                    && listener_local_pos.z.abs() <= e.z
            }
        }
    }

    /// Computes a normalized `[0.0, 1.0]` proximity weight inside the zone.
    /// Returns `0.0` outside the zone or when disabled.
    pub fn target_weight(&self, listener_local_pos: Vec3) -> f32 {
        if self.contains_point(listener_local_pos) {
            1.0
        } else {
            0.0
        }
    }

    /// Advances `current_weight` toward the desired state using fade-in/fade-out timings.
    pub fn update_weight(&mut self, inside: bool, dt: f32) {
        let dt = dt.max(0.0);
        if !self.enabled {
            self.current_weight = 0.0;
            return;
        }
        let target = if inside { 1.0 } else { 0.0 };
        if self.transition == MusicTransition::Immediate {
            self.current_weight = target;
            return;
        }
        if target > self.current_weight {
            if self.fade_in_sec <= f32::EPSILON {
                self.current_weight = 1.0;
            } else {
                self.current_weight = (self.current_weight + dt / self.fade_in_sec).min(1.0);
            }
        } else if target < self.current_weight {
            if self.fade_out_sec <= f32::EPSILON {
                self.current_weight = 0.0;
            } else {
                self.current_weight = (self.current_weight - dt / self.fade_out_sec).max(0.0);
            }
        }
    }

    /// Returns the effective playback volume (`volume * current_weight`).
    pub fn effective_volume(&self) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        self.volume.clamp(0.0, 2.0) * self.current_weight.clamp(0.0, 1.0)
    }

    /// Returns the duration of one beat in seconds based on `bpm`.
    pub fn beat_duration_sec(&self) -> f32 {
        60.0 / self.bpm.max(1.0)
    }

    /// Returns `true` when this zone should preempt `other` based on priority.
    pub fn should_preempt(&self, other: &Self) -> bool {
        self.enabled && (!other.enabled || self.priority > other.priority)
    }

    /// Returns `true` when the zone has a non-zero audible weight.
    pub fn is_audible(&self) -> bool {
        self.enabled && self.current_weight > 0.001 && self.volume > 0.001
    }

    /// Assigns a new track identifier and optionally clears the current weight.
    pub fn set_track(&mut self, track_id: impl Into<String>, reset_weight: bool) {
        self.track_id = track_id.into();
        if reset_weight {
            self.current_weight = 0.0;
        }
    }

    /// Linear gain multiplier for ducking lower-priority music stems.
    pub fn duck_gain(&self) -> f32 {
        db_to_linear(self.duck_lower_db.min(0.0))
    }
}

// ============================================================================
// 2. FootstepSurfaceComponent
// ============================================================================

/// Physical surface material category used for footstep synthesis/selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SurfaceMaterial {
    /// Hard concrete, stone, or pavement.
    #[default]
    Concrete,
    /// Hollow or solid wooden planks.
    Wood,
    /// Metal grating, plate, or hull.
    Metal,
    /// Grass or turf.
    Grass,
    /// Packed dirt or soil.
    Dirt,
    /// Loose gravel or pebbles.
    Gravel,
    /// Soft beach or desert sand.
    Sand,
    /// Crisp or deep snow.
    Snow,
    /// Shallow water or puddles.
    Water,
    /// Thick mud or marsh.
    Mud,
    /// Soft carpet or fabric.
    Carpet,
    /// Glass pane or brittle floor.
    Glass,
    /// Custom surface identified by `custom_tag`.
    Custom,
}

impl SurfaceMaterial {
    /// Returns the baseline noisiness multiplier for this surface.
    pub const fn default_volume_scale(self) -> f32 {
        match self {
            Self::Concrete => 1.0,
            Self::Wood => 0.95,
            Self::Metal => 1.15,
            Self::Grass => 0.60,
            Self::Dirt => 0.75,
            Self::Gravel => 1.05,
            Self::Sand => 0.65,
            Self::Snow => 0.70,
            Self::Water => 1.10,
            Self::Mud => 0.85,
            Self::Carpet => 0.35,
            Self::Glass => 1.0,
            Self::Custom => 1.0,
        }
    }

    /// Returns the baseline audible radius in meters for AI/stealth detection.
    pub const fn default_audible_radius(self) -> f32 {
        match self {
            Self::Concrete => 10.0,
            Self::Wood => 9.5,
            Self::Metal => 14.0,
            Self::Grass => 5.5,
            Self::Dirt => 7.0,
            Self::Gravel => 12.0,
            Self::Sand => 6.0,
            Self::Snow => 6.5,
            Self::Water => 11.5,
            Self::Mud => 8.0,
            Self::Carpet => 3.0,
            Self::Glass => 10.5,
            Self::Custom => 8.0,
        }
    }
}

/// Defines acoustic properties for footsteps triggered on an entity's surface.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FootstepSurfaceComponent {
    /// Whether this surface overrides default footstep audio.
    pub enabled: bool,
    /// Primary material classification.
    pub material: SurfaceMaterial,
    /// Optional custom material tag (used when `material == SurfaceMaterial::Custom`).
    pub custom_tag: String,
    /// Sound bank or cue collection identifier.
    pub sound_bank_id: String,
    /// Volume multiplier applied to footsteps on this surface.
    pub volume_scale: f32,
    /// Symmetric random pitch variance in semitones or ratio delta (`[0.0, 0.5]`).
    pub pitch_variance: f32,
    /// Base audible radius in meters for gameplay/AI sound perception.
    pub audible_radius: f32,
    /// Surface wetness factor in `[0.0, 1.0]`, adding splash loudness.
    pub wetness: f32,
    /// Snow depth in `[0.0, 1.0]`, softening impact and adding crunch.
    pub snow_depth: f32,
    /// Selection priority when multiple surface volumes overlap.
    pub priority: i32,
    /// Minimum interval in seconds between walking footsteps.
    pub walk_cooldown: f32,
    /// Minimum interval in seconds between sprinting footsteps.
    pub sprint_cooldown: f32,
    /// Volume multiplier when crouching.
    pub crouch_volume_multiplier: f32,
    /// Volume multiplier when sprinting.
    pub sprint_volume_multiplier: f32,
    /// Number of audio variants available in `sound_bank_id`.
    pub variant_count: u32,
    /// Last played variant index to avoid immediate repetition.
    pub last_step_index: u32,
}

impl Default for FootstepSurfaceComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            material: SurfaceMaterial::Concrete,
            custom_tag: String::new(),
            sound_bank_id: "sfx/footsteps/concrete".to_string(),
            volume_scale: 1.0,
            pitch_variance: 0.08,
            audible_radius: 10.0,
            wetness: 0.0,
            snow_depth: 0.0,
            priority: 0,
            walk_cooldown: 0.45,
            sprint_cooldown: 0.28,
            crouch_volume_multiplier: 0.35,
            sprint_volume_multiplier: 1.45,
            variant_count: 4,
            last_step_index: 0,
        }
    }
}

impl FootstepSurfaceComponent {
    /// Creates a new footstep surface configured from a [`SurfaceMaterial`].
    pub fn new(material: SurfaceMaterial) -> Self {
        Self {
            material,
            volume_scale: material.default_volume_scale(),
            audible_radius: material.default_audible_radius(),
            ..Self::default()
        }
    }

    /// Sets the sound bank identifier and variant count.
    pub fn with_sound_bank(mut self, bank_id: impl Into<String>, variant_count: u32) -> Self {
        self.sound_bank_id = bank_id.into();
        self.variant_count = variant_count.max(1);
        self
    }

    /// Computes effective step volume for a given movement speed factor
    /// (`crouching` vs `sprinting`).
    pub fn effective_volume(&self, is_crouching: bool, is_sprinting: bool) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        let stance = if is_crouching {
            self.crouch_volume_multiplier
        } else if is_sprinting {
            self.sprint_volume_multiplier
        } else {
            1.0
        };
        let wet_bonus = 1.0 + self.wetness.clamp(0.0, 1.0) * 0.25;
        let snow_damp = 1.0 - self.snow_depth.clamp(0.0, 1.0) * 0.20;
        (self.volume_scale.max(0.0) * stance * wet_bonus * snow_damp).clamp(0.0, 2.5)
    }

    /// Computes the AI/stealth audible radius in meters for the current stance.
    pub fn effective_audible_radius(&self, is_crouching: bool, is_sprinting: bool) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        let stance = if is_crouching {
            self.crouch_volume_multiplier
        } else if is_sprinting {
            self.sprint_volume_multiplier
        } else {
            1.0
        };
        let wet_bonus = 1.0 + self.wetness.clamp(0.0, 1.0) * 0.2;
        self.audible_radius.max(0.0) * stance * wet_bonus
    }

    /// Returns the appropriate cooldown between steps.
    pub fn step_interval(&self, is_sprinting: bool) -> f32 {
        if is_sprinting {
            self.sprint_cooldown.max(0.05)
        } else {
            self.walk_cooldown.max(0.05)
        }
    }

    /// Advances and returns the next deterministic non-repeating variant index.
    pub fn next_variant_index(&mut self) -> u32 {
        let count = self.variant_count.max(1);
        let next = (self.last_step_index + 1) % count;
        self.last_step_index = next;
        next
    }

    /// Computes a deterministic pitch multiplier for `variant_index` within
    /// `[1.0 - pitch_variance, 1.0 + pitch_variance]`.
    pub fn pitch_for_variant(&self, variant_index: u32) -> f32 {
        let count = self.variant_count.max(1);
        let v = self.pitch_variance.clamp(0.0, 0.5);
        if count == 1 || v <= f32::EPSILON {
            return 1.0;
        }
        let t = (variant_index % count) as f32 / (count - 1) as f32;
        lerp_f32(1.0 - v, 1.0 + v, t)
    }

    /// Returns `true` when this surface is considered loud enough to alert guards easily.
    pub fn is_noisy(&self) -> bool {
        self.effective_audible_radius(false, false) >= 10.0
    }

    /// Updates surface wetness clamped to `[0.0, 1.0]`.
    pub fn set_wetness(&mut self, wetness: f32) {
        self.wetness = wetness.clamp(0.0, 1.0);
    }

    /// Updates snow depth clamped to `[0.0, 1.0]`.
    pub fn set_snow_depth(&mut self, depth: f32) {
        self.snow_depth = depth.clamp(0.0, 1.0);
    }
}

// ============================================================================
// 3. AmbienceEmitterComponent
// ============================================================================

/// Time-of-day or environmental schedule for an [`AmbienceEmitterComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum AmbienceSchedule {
    /// Plays regardless of time of day.
    #[default]
    Always,
    /// Plays during daytime (`06:00`–`18:00`).
    Daytime,
    /// Plays during nighttime (`18:00`–`06:00`).
    Nighttime,
    /// Plays during dawn (`05:00`–`08:00`).
    Dawn,
    /// Plays during dusk (`17:00`–`20:00`).
    Dusk,
    /// Uses `[time_of_day_start, time_of_day_end]` in hours `[0.0, 24.0]`.
    Custom,
}

/// Emits looping or intermittent spatial environmental ambience.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AmbienceEmitterComponent {
    /// Whether this emitter is enabled.
    pub enabled: bool,
    /// Audio clip or cue identifier.
    pub clip_id: String,
    /// Base normalized playback volume in `[0.0, 2.0]`.
    pub volume: f32,
    /// Distance in meters at which attenuation begins.
    pub min_distance: f32,
    /// Distance in meters at which the emitter is attenuated to silence.
    pub max_distance: f32,
    /// Whether the clip loops continuously or triggers intermittently.
    pub looping: bool,
    /// Schedule governing when this emitter is active.
    pub schedule: AmbienceSchedule,
    /// Fade duration in seconds when turning on or off.
    pub fade_duration: f32,
    /// Runtime smoothed gain in `[0.0, 1.0]`.
    pub current_gain: f32,
    /// Spatial blend (`0.0` = 2D non-spatial, `1.0` = full 3D positioned).
    pub spatial_blend: f32,
    /// Minimum delay in seconds between intermittent one-shot triggers.
    pub min_interval: f32,
    /// Maximum delay in seconds between intermittent one-shot triggers.
    pub max_interval: f32,
    /// Remaining countdown timer in seconds until the next intermittent trigger.
    pub next_trigger_timer: f32,
    /// Total number of intermittent triggers fired.
    pub trigger_count: u64,
    /// Start hour in `[0.0, 24.0]` for [`AmbienceSchedule::Custom`].
    pub time_of_day_start: f32,
    /// End hour in `[0.0, 24.0]` for [`AmbienceSchedule::Custom`].
    pub time_of_day_end: f32,
    /// Whether playback is currently paused.
    pub paused: bool,
}

impl Default for AmbienceEmitterComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            clip_id: String::new(),
            volume: 0.7,
            min_distance: 2.0,
            max_distance: 25.0,
            looping: true,
            schedule: AmbienceSchedule::Always,
            fade_duration: 1.0,
            current_gain: 0.0,
            spatial_blend: 1.0,
            min_interval: 4.0,
            max_interval: 12.0,
            next_trigger_timer: 4.0,
            trigger_count: 0,
            time_of_day_start: 6.0,
            time_of_day_end: 18.0,
            paused: false,
        }
    }
}

impl AmbienceEmitterComponent {
    /// Creates a new ambience emitter for the given clip and distance range.
    pub fn new(clip_id: impl Into<String>, min_distance: f32, max_distance: f32) -> Self {
        let min_d = min_distance.max(0.0);
        let max_d = max_distance.max(min_d + 0.01);
        Self {
            clip_id: clip_id.into(),
            min_distance: min_d,
            max_distance: max_d,
            ..Self::default()
        }
    }

    /// Returns `true` if `hour` (wrapped to `[0.0, 24.0)`) satisfies the emitter schedule.
    pub fn is_active_at_time(&self, hour: f32) -> bool {
        if !self.enabled || self.paused {
            return false;
        }
        let h = hour.rem_euclid(24.0);
        match self.schedule {
            AmbienceSchedule::Always => true,
            AmbienceSchedule::Daytime => (6.0..18.0).contains(&h),
            AmbienceSchedule::Nighttime => !(6.0..18.0).contains(&h),
            AmbienceSchedule::Dawn => (5.0..8.0).contains(&h),
            AmbienceSchedule::Dusk => (17.0..20.0).contains(&h),
            AmbienceSchedule::Custom => {
                let start = self.time_of_day_start.rem_euclid(24.0);
                let end = self.time_of_day_end.rem_euclid(24.0);
                if start <= end {
                    h >= start && h < end
                } else {
                    // Wraps midnight (e.g. 22:00 to 04:00).
                    h >= start || h < end
                }
            }
        }
    }

    /// Computes linear distance attenuation in `[0.0, 1.0]` for a listener distance.
    pub fn distance_attenuation(&self, distance: f32) -> f32 {
        let min_d = self.min_distance.max(0.0);
        let max_d = self.max_distance.max(min_d + 0.001);
        if distance <= min_d {
            1.0
        } else if distance >= max_d {
            0.0
        } else {
            let t = (distance - min_d) / (max_d - min_d);
            (1.0 - t).clamp(0.0, 1.0)
        }
    }

    /// Advances gain fading and intermittent one-shot timers.
    /// Returns `true` if an intermittent clip should be triggered this frame.
    pub fn update(&mut self, hour: f32, dt: f32) -> bool {
        let dt = dt.max(0.0);
        let active = self.is_active_at_time(hour);
        let target = if active { 1.0 } else { 0.0 };

        if self.fade_duration <= f32::EPSILON {
            self.current_gain = target;
        } else {
            let step = dt / self.fade_duration;
            if target > self.current_gain {
                self.current_gain = (self.current_gain + step).min(1.0);
            } else {
                self.current_gain = (self.current_gain - step).max(0.0);
            }
        }

        if self.looping || !active {
            return false;
        }

        self.next_trigger_timer -= dt;
        if self.next_trigger_timer <= 0.0 {
            self.trigger_count = self.trigger_count.saturating_add(1);
            let min_i = self.min_interval.max(0.05);
            let max_i = self.max_interval.max(min_i);
            // Deterministic midpoint-biased cadence variation without external RNG.
            let phase = (self.trigger_count % 5) as f32 / 4.0;
            self.next_trigger_timer = lerp_f32(min_i, max_i, phase);
            return true;
        }
        false
    }

    /// Computes effective volume at `distance` using current fade gain.
    pub fn effective_volume(&self, distance: f32) -> f32 {
        if !self.enabled || self.paused {
            return 0.0;
        }
        let atten = lerp_f32(
            1.0,
            self.distance_attenuation(distance),
            self.spatial_blend.clamp(0.0, 1.0),
        );
        self.volume.clamp(0.0, 2.0) * self.current_gain.clamp(0.0, 1.0) * atten
    }

    /// Pauses or resumes the emitter.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Resets the intermittent trigger countdown to `min_interval`.
    pub fn reset_timer(&mut self) {
        self.next_trigger_timer = self.min_interval.max(0.05);
    }

    /// Returns `true` if a listener at `distance` can hear this emitter.
    pub fn is_audible_from(&self, distance: f32) -> bool {
        self.effective_volume(distance) > 0.001
    }
}

// ============================================================================
// 4. VoiceEmitterComponent
// ============================================================================

/// Priority tier for voice/dialogue lines.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub enum VoicePriority {
    /// Background chatter or distant crowds.
    Background = 0,
    /// Non-essential ambient remarks.
    Ambient = 1,
    /// Combat barks and status callouts.
    Combat = 2,
    /// Main story or quest dialogue.
    #[default]
    Dialogue = 3,
    /// Critical warnings or unskippable narrative lines.
    Critical = 4,
}

/// Spatial presentation mode for a [`VoiceEmitterComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum VoiceMode {
    /// Positioned in 3D world space with distance attenuation.
    #[default]
    Spatial3D,
    /// Heard at constant volume regardless of listener position.
    NonSpatial2D,
    /// Treated as a filtered radio/comms transmission.
    RadioFilter,
}

/// Manages spoken dialogue, barks, subtitles, lip-sync intensity, and line queueing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceEmitterComponent {
    /// Whether this emitter is active.
    pub enabled: bool,
    /// Character/speaker identifier.
    pub speaker_id: String,
    /// Currently playing dialogue line ID.
    pub current_line_id: Option<String>,
    /// Priority used for interruption and voice ducking.
    pub priority: VoicePriority,
    /// Spatialization mode.
    pub mode: VoiceMode,
    /// Base playback volume in `[0.0, 2.0]`.
    pub volume: f32,
    /// Playback pitch multiplier.
    pub pitch: f32,
    /// Maximum audible distance in meters for [`VoiceMode::Spatial3D`].
    pub max_distance: f32,
    /// Whether speaking ducks lower-priority voices/music.
    pub duck_other_voices: bool,
    /// Normalized mouth-open/lip-sync drive value in `[0.0, 1.0]`.
    pub lip_sync_intensity: f32,
    /// Whether a voice line is currently playing.
    pub is_speaking: bool,
    /// Elapsed playback time in seconds for the current line.
    pub elapsed: f32,
    /// Total duration in seconds for the current line.
    pub duration: f32,
    /// Optional subtitle text associated with the active line.
    pub subtitle_text: String,
    /// Whether a higher-or-equal priority line may interrupt playback.
    pub interruptible: bool,
    /// Localization/language tag (e.g. `"en"`, `"ja"`).
    pub language_tag: String,
    /// FIFO queue of pending line IDs.
    pub queue: Vec<String>,
}

impl Default for VoiceEmitterComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            speaker_id: String::new(),
            current_line_id: None,
            priority: VoicePriority::Dialogue,
            mode: VoiceMode::Spatial3D,
            volume: 1.0,
            pitch: 1.0,
            max_distance: 20.0,
            duck_other_voices: true,
            lip_sync_intensity: 0.0,
            is_speaking: false,
            elapsed: 0.0,
            duration: 0.0,
            subtitle_text: String::new(),
            interruptible: true,
            language_tag: "en".to_string(),
            queue: Vec::new(),
        }
    }
}

impl VoiceEmitterComponent {
    /// Creates a new voice emitter for the specified speaker.
    pub fn new(speaker_id: impl Into<String>) -> Self {
        Self {
            speaker_id: speaker_id.into(),
            ..Self::default()
        }
    }

    /// Starts speaking a new line immediately.
    pub fn speak(
        &mut self,
        line_id: impl Into<String>,
        duration: f32,
        subtitle: impl Into<String>,
    ) {
        self.current_line_id = Some(line_id.into());
        self.duration = duration.max(0.0);
        self.elapsed = 0.0;
        self.subtitle_text = subtitle.into();
        self.is_speaking = self.enabled && self.duration > 0.0;
        self.lip_sync_intensity = if self.is_speaking { 0.5 } else { 0.0 };
    }

    /// Appends a line ID to the pending playback queue.
    pub fn enqueue(&mut self, line_id: impl Into<String>) {
        self.queue.push(line_id.into());
    }

    /// Pops the next queued line ID if any.
    pub fn pop_next_queued(&mut self) -> Option<String> {
        if self.queue.is_empty() {
            None
        } else {
            Some(self.queue.remove(0))
        }
    }

    /// Immediately stops the current line and clears lip-sync intensity.
    pub fn stop(&mut self) {
        self.is_speaking = false;
        self.current_line_id = None;
        self.elapsed = 0.0;
        self.duration = 0.0;
        self.lip_sync_intensity = 0.0;
        self.subtitle_text.clear();
    }

    /// Advances playback time and updates synthetic lip-sync envelope.
    /// Returns `true` when the active line finishes on this tick.
    pub fn advance(&mut self, dt: f32) -> bool {
        if !self.enabled || !self.is_speaking {
            self.lip_sync_intensity = 0.0;
            return false;
        }
        self.elapsed += dt.max(0.0);
        if self.elapsed >= self.duration {
            self.stop();
            return true;
        }
        // Smooth oscillating envelope for placeholder lip-sync animation.
        let wave = (self.elapsed * 14.0).sin().abs();
        self.lip_sync_intensity = (0.2 + wave * 0.7).clamp(0.0, 1.0);
        false
    }

    /// Remaining duration in seconds for the current line.
    pub fn remaining_time(&self) -> f32 {
        if !self.is_speaking {
            0.0
        } else {
            (self.duration - self.elapsed).max(0.0)
        }
    }

    /// Normalized playback progress in `[0.0, 1.0]`.
    pub fn progress(&self) -> f32 {
        if !self.is_speaking || self.duration <= f32::EPSILON {
            0.0
        } else {
            (self.elapsed / self.duration).clamp(0.0, 1.0)
        }
    }

    /// Returns `true` if a line with `incoming_priority` can interrupt the active line.
    pub fn can_interrupt(&self, incoming_priority: VoicePriority) -> bool {
        if !self.is_speaking {
            return true;
        }
        self.interruptible && incoming_priority >= self.priority
    }

    /// Computes distance attenuation gain based on [`VoiceMode`].
    pub fn distance_gain(&self, distance: f32) -> f32 {
        match self.mode {
            VoiceMode::NonSpatial2D | VoiceMode::RadioFilter => 1.0,
            VoiceMode::Spatial3D => {
                let max_d = self.max_distance.max(0.001);
                if distance >= max_d {
                    0.0
                } else {
                    (1.0 - distance.max(0.0) / max_d).clamp(0.0, 1.0)
                }
            }
        }
    }

    /// Returns effective voice volume at `distance`.
    pub fn effective_volume(&self, distance: f32) -> f32 {
        if !self.enabled || !self.is_speaking {
            return 0.0;
        }
        self.volume.clamp(0.0, 2.0) * self.distance_gain(distance)
    }
}

// ============================================================================
// 5. DopplerSourceComponent
// ============================================================================

/// Formula curve used to clamp or shape Doppler pitch shift.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum DopplerCurve {
    /// Standard acoustic formula `(c - v_l) / (c - v_s)` clamped to bounds.
    #[default]
    Physical,
    /// Soft linear approximation around `1.0`.
    Linear,
    /// Hard-clamped high-sensitivity curve for arcade vehicles/projectiles.
    Arcade,
}

/// Computes velocity-driven Doppler pitch shifts for moving audio sources.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DopplerSourceComponent {
    /// Whether Doppler shifting is enabled for this source.
    pub enabled: bool,
    /// Speed of sound in meters per second (default: `343.0` m/s in air).
    pub speed_of_sound: f32,
    /// Scale factor controlling strength of the Doppler effect (`0.0` disables).
    pub doppler_factor: f32,
    /// Minimum allowed pitch multiplier.
    pub min_pitch_shift: f32,
    /// Maximum allowed pitch multiplier.
    pub max_pitch_shift: f32,
    /// Source world-space velocity in m/s.
    pub velocity: Vec3,
    /// Previous sampled world-space position for finite-difference velocity updates.
    pub previous_position: Vec3,
    /// Whether `previous_position` has been initialized.
    pub has_previous_position: bool,
    /// Most recently computed (smoothed) pitch ratio.
    pub last_pitch_ratio: f32,
    /// Exponential smoothing factor in `[0.0, 1.0]` (`1.0` = no smoothing).
    pub smoothing: f32,
    /// Pitch calculation curve.
    pub curve: DopplerCurve,
}

impl Default for DopplerSourceComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            speed_of_sound: 343.0,
            doppler_factor: 1.0,
            min_pitch_shift: 0.5,
            max_pitch_shift: 2.0,
            velocity: Vec3::ZERO,
            previous_position: Vec3::ZERO,
            has_previous_position: false,
            last_pitch_ratio: 1.0,
            smoothing: 0.35,
            curve: DopplerCurve::Physical,
        }
    }
}

impl DopplerSourceComponent {
    /// Creates a new Doppler source with the given `doppler_factor`.
    pub fn new(doppler_factor: f32) -> Self {
        Self {
            doppler_factor: doppler_factor.max(0.0),
            ..Self::default()
        }
    }

    /// Updates `velocity` using finite differences from `current_position`.
    pub fn update_velocity_from_position(&mut self, current_position: Vec3, dt: f32) {
        if self.has_previous_position && dt > f32::EPSILON {
            self.velocity = (current_position - self.previous_position) / dt;
        } else if !self.has_previous_position {
            self.velocity = Vec3::ZERO;
            self.has_previous_position = true;
        }
        self.previous_position = current_position;
    }

    /// Computes radial velocity along the unit vector from source to listener.
    /// Positive means the source is approaching the listener.
    pub fn relative_radial_velocity(
        &self,
        source_pos: Vec3,
        listener_pos: Vec3,
        listener_velocity: Vec3,
    ) -> f32 {
        let to_listener = listener_pos - source_pos;
        let len_sq = to_listener.length_squared();
        if len_sq <= f32::EPSILON {
            return 0.0;
        }
        let dir = to_listener / len_sq.sqrt();
        (self.velocity - listener_velocity).dot(dir)
    }

    /// Computes the raw target pitch ratio for the given positions and listener velocity.
    pub fn compute_pitch_ratio(
        &self,
        source_pos: Vec3,
        listener_pos: Vec3,
        listener_velocity: Vec3,
    ) -> f32 {
        if !self.enabled || self.doppler_factor <= f32::EPSILON {
            return 1.0;
        }
        let c = self.speed_of_sound.max(1.0);
        let to_listener = listener_pos - source_pos;
        let len_sq = to_listener.length_squared();
        if len_sq <= f32::EPSILON {
            return 1.0;
        }
        let dir = to_listener / len_sq.sqrt();
        // Components along line from source -> listener.
        let v_source = self.velocity.dot(dir) * self.doppler_factor;
        let v_listener = listener_velocity.dot(dir) * self.doppler_factor;

        let raw = match self.curve {
            DopplerCurve::Physical => {
                let numer = (c - v_listener).max(1.0);
                let denom = (c - v_source).max(1.0);
                numer / denom
            }
            DopplerCurve::Linear => 1.0 + (v_source - v_listener) / c,
            DopplerCurve::Arcade => {
                let rel = (v_source - v_listener) * 1.5;
                1.0 + rel / c
            }
        };

        let min_p = self.min_pitch_shift.max(0.1);
        let max_p = self.max_pitch_shift.max(min_p);
        raw.clamp(min_p, max_p)
    }

    /// Updates position, velocity, and smoothed `last_pitch_ratio`.
    /// Returns the new pitch ratio.
    pub fn update(
        &mut self,
        source_pos: Vec3,
        listener_pos: Vec3,
        listener_velocity: Vec3,
        dt: f32,
    ) -> f32 {
        self.update_velocity_from_position(source_pos, dt);
        let target = self.compute_pitch_ratio(source_pos, listener_pos, listener_velocity);
        let alpha = self.smoothing.clamp(0.0, 1.0);
        self.last_pitch_ratio = lerp_f32(self.last_pitch_ratio, target, alpha);
        self.last_pitch_ratio
    }

    /// Returns `true` if the source is approaching the listener.
    pub fn is_approaching(
        &self,
        source_pos: Vec3,
        listener_pos: Vec3,
        listener_velocity: Vec3,
    ) -> bool {
        self.relative_radial_velocity(source_pos, listener_pos, listener_velocity) > 0.1
    }

    /// Returns `true` if the source is receding from the listener.
    pub fn is_receding(
        &self,
        source_pos: Vec3,
        listener_pos: Vec3,
        listener_velocity: Vec3,
    ) -> bool {
        self.relative_radial_velocity(source_pos, listener_pos, listener_velocity) < -0.1
    }

    /// Resets position tracking and pitch state.
    pub fn reset_tracking(&mut self) {
        self.velocity = Vec3::ZERO;
        self.previous_position = Vec3::ZERO;
        self.has_previous_position = false;
        self.last_pitch_ratio = 1.0;
    }
}

// ============================================================================
// 6. AudioOccluderComponent
// ============================================================================

/// Acoustic material preset for an [`AudioOccluderComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum OcclusionMaterial {
    /// Essentially transparent to sound.
    Air,
    /// Thin window or partition glass.
    Glass,
    /// Hollow or solid timber wall/door.
    Wood,
    /// Standard interior drywall.
    #[default]
    Drywall,
    /// Masonry brick wall.
    Brick,
    /// Dense poured concrete.
    Concrete,
    /// Heavy metal bulkhead or door.
    Metal,
    /// Underwater barrier.
    Water,
    /// User-defined parameters.
    Custom,
}

impl OcclusionMaterial {
    /// Returns `(occlusion_factor, absorption_high, absorption_low, transmission_loss_db)`.
    pub const fn acoustic_defaults(self) -> (f32, f32, f32, f32) {
        match self {
            Self::Air => (0.0, 0.0, 0.0, 0.0),
            Self::Glass => (0.35, 0.50, 0.15, 6.0),
            Self::Wood => (0.50, 0.60, 0.25, 10.0),
            Self::Drywall => (0.55, 0.68, 0.28, 12.0),
            Self::Brick => (0.78, 0.85, 0.45, 20.0),
            Self::Concrete => (0.88, 0.92, 0.55, 26.0),
            Self::Metal => (0.82, 0.88, 0.40, 22.0),
            Self::Water => (0.65, 0.90, 0.30, 15.0),
            Self::Custom => (0.50, 0.50, 0.25, 10.0),
        }
    }
}

/// Models an acoustic barrier (wall, door, glass pane) that attenuates and
/// low-pass filters sound passing between a source and listener.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioOccluderComponent {
    /// Whether this occluder participates in occlusion queries.
    pub enabled: bool,
    /// Acoustic material preset.
    pub material: OcclusionMaterial,
    /// Overall occlusion strength in `[0.0, 1.0]`.
    pub occlusion_factor: f32,
    /// High-frequency absorption factor in `[0.0, 1.0]`.
    pub absorption_high: f32,
    /// Low-frequency absorption factor in `[0.0, 1.0]`.
    pub absorption_low: f32,
    /// Sound transmission loss in decibels across the nominal thickness.
    pub transmission_loss_db: f32,
    /// Nominal barrier thickness in meters.
    pub thickness_meters: f32,
    /// Optional door/window openness factor (`0.0` = closed, `1.0` = fully open).
    pub portal_open_factor: f32,
    /// Local axis-aligned box half-extents for ray/segment intersection checks.
    pub half_extents: Vec3,
    /// Whether the occluder attenuates sound equally from both sides.
    pub double_sided: bool,
}

impl Default for AudioOccluderComponent {
    fn default() -> Self {
        let (occ, abs_hi, abs_lo, loss_db) = OcclusionMaterial::Drywall.acoustic_defaults();
        Self {
            enabled: true,
            material: OcclusionMaterial::Drywall,
            occlusion_factor: occ,
            absorption_high: abs_hi,
            absorption_low: abs_lo,
            transmission_loss_db: loss_db,
            thickness_meters: 0.2,
            portal_open_factor: 0.0,
            half_extents: Vec3::new(2.0, 1.5, 0.1),
            double_sided: true,
        }
    }
}

impl AudioOccluderComponent {
    /// Creates a new occluder initialized with the defaults of `material`.
    pub fn new(material: OcclusionMaterial) -> Self {
        let (occ, abs_hi, abs_lo, loss_db) = material.acoustic_defaults();
        Self {
            material,
            occlusion_factor: occ,
            absorption_high: abs_hi,
            absorption_low: abs_lo,
            transmission_loss_db: loss_db,
            ..Self::default()
        }
    }

    /// Sets the box half-extents in meters.
    pub fn with_half_extents(mut self, half_extents: Vec3) -> Self {
        self.half_extents = half_extents.abs();
        self
    }

    /// Sets the portal/door openness factor clamped to `[0.0, 1.0]`.
    pub fn set_portal_open(&mut self, open_factor: f32) {
        self.portal_open_factor = open_factor.clamp(0.0, 1.0);
    }

    /// Effective occlusion after accounting for `portal_open_factor` and `enabled`.
    pub fn effective_occlusion(&self) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        let closed = 1.0 - self.portal_open_factor.clamp(0.0, 1.0);
        (self.occlusion_factor.clamp(0.0, 1.0) * closed).clamp(0.0, 1.0)
    }

    /// Effective transmission loss in decibels, accounting for openness.
    pub fn effective_transmission_loss_db(&self) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        let closed = 1.0 - self.portal_open_factor.clamp(0.0, 1.0);
        self.transmission_loss_db.max(0.0) * closed
    }

    /// Linear gain multiplier applied to occluded sound (`1.0` = unoccluded).
    pub fn attenuation_gain(&self) -> f32 {
        let loss_db = self.effective_transmission_loss_db();
        db_to_linear(-loss_db).clamp(0.0, 1.0)
    }

    /// Fraction of acoustic energy transmitted (`1.0 - effective_occlusion`).
    pub fn transmission_factor(&self) -> f32 {
        1.0 - self.effective_occlusion()
    }

    /// Suggested low-pass filter cutoff frequency in Hz for occluded audio.
    /// Ranges from `20_000 Hz` (open) down to `350 Hz` (heavily occluded).
    pub fn effective_low_pass_cutoff_hz(&self) -> f32 {
        let occ = self.effective_occlusion() * self.absorption_high.clamp(0.0, 1.0);
        lerp_f32(20_000.0, 350.0, occ.clamp(0.0, 1.0))
    }

    /// Tests whether a line segment `[start, end]` in occluder-local space
    /// intersects this occluder's axis-aligned bounding box.
    pub fn intersects_segment(&self, start: Vec3, end: Vec3) -> bool {
        if !self.enabled {
            return false;
        }
        let e = self.half_extents.abs();
        let dir = end - start;
        let mut t_min = 0.0_f32;
        let mut t_max = 1.0_f32;

        let axes = [
            (start.x, dir.x, -e.x, e.x),
            (start.y, dir.y, -e.y, e.y),
            (start.z, dir.z, -e.z, e.z),
        ];

        for (s, d, min_b, max_b) in axes {
            if d.abs() <= f32::EPSILON {
                if s < min_b || s > max_b {
                    return false;
                }
            } else {
                let inv_d = 1.0 / d;
                let mut t1 = (min_b - s) * inv_d;
                let mut t2 = (max_b - s) * inv_d;
                if t1 > t2 {
                    std::mem::swap(&mut t1, &mut t2);
                }
                t_min = t_min.max(t1);
                t_max = t_max.min(t2);
                if t_min > t_max {
                    return false;
                }
            }
        }
        true
    }
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    // --- MusicZoneComponent ---

    #[test]
    fn music_zone_sphere_and_box_containment() {
        let mut zone = MusicZoneComponent::new("boss_theme", 10.0);
        assert!(zone.contains_point(Vec3::new(3.0, 4.0, 0.0)));
        assert!(!zone.contains_point(Vec3::new(11.0, 0.0, 0.0)));

        zone.shape = MusicZoneShape::Box;
        zone.half_extents = Vec3::new(4.0, 2.0, 6.0);
        assert!(zone.contains_point(Vec3::new(4.0, -2.0, 5.9)));
        assert!(!zone.contains_point(Vec3::new(4.1, 0.0, 0.0)));

        zone.enabled = false;
        assert!(!zone.contains_point(Vec3::ZERO));
    }

    #[test]
    fn music_zone_fade_and_priority() {
        let mut zone = MusicZoneComponent::new("tavern", 8.0);
        zone.fade_in_sec = 2.0;
        zone.fade_out_sec = 1.0;
        zone.priority = 5;

        zone.update_weight(true, 1.0);
        assert!(approx_eq(zone.current_weight, 0.5, 1e-4));
        zone.update_weight(true, 2.0);
        assert!(approx_eq(zone.current_weight, 1.0, 1e-4));
        assert!(zone.is_audible());

        zone.update_weight(false, 0.5);
        assert!(approx_eq(zone.current_weight, 0.5, 1e-4));

        let other = MusicZoneComponent {
            priority: 2,
            ..MusicZoneComponent::new("overworld", 50.0)
        };
        assert!(zone.should_preempt(&other));
        assert!(!other.should_preempt(&zone));

        zone.transition = MusicTransition::Immediate;
        zone.update_weight(true, 0.01);
        assert!(approx_eq(zone.current_weight, 1.0, 1e-4));
    }

    #[test]
    fn music_zone_serde_roundtrip() {
        let zone = MusicZoneComponent::new("forest", 20.0);
        let json = serde_json::to_string(&zone).expect("serialize music zone");
        let parsed: MusicZoneComponent = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed.track_id, "forest");
        assert!(approx_eq(parsed.radius, 20.0, 1e-5));
    }

    // --- FootstepSurfaceComponent ---

    #[test]
    fn footstep_surface_volumes_and_variants() {
        let mut surface =
            FootstepSurfaceComponent::new(SurfaceMaterial::Metal).with_sound_bank("sfx/metal", 4);
        assert!(surface.is_noisy());
        let walk_v = surface.effective_volume(false, false);
        let crouch_v = surface.effective_volume(true, false);
        let sprint_v = surface.effective_volume(false, true);
        assert!(crouch_v < walk_v);
        assert!(sprint_v > walk_v);

        surface.set_wetness(1.0);
        assert!(surface.effective_volume(false, false) > walk_v);

        let v1 = surface.next_variant_index();
        let v2 = surface.next_variant_index();
        assert_ne!(v1, v2);
        let p0 = surface.pitch_for_variant(0);
        let p3 = surface.pitch_for_variant(3);
        assert!(p0 < p3);
    }

    #[test]
    fn footstep_surface_serde_roundtrip() {
        let surface = FootstepSurfaceComponent::new(SurfaceMaterial::Snow);
        let json = serde_json::to_string(&surface).expect("serialize footstep");
        let parsed: FootstepSurfaceComponent = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed.material, SurfaceMaterial::Snow);
    }

    // --- AmbienceEmitterComponent ---

    #[test]
    fn ambience_schedule_and_attenuation() {
        let mut emitter = AmbienceEmitterComponent::new("amb/owls", 2.0, 12.0);
        emitter.schedule = AmbienceSchedule::Nighttime;
        assert!(emitter.is_active_at_time(23.0));
        assert!(emitter.is_active_at_time(3.0));
        assert!(!emitter.is_active_at_time(12.0));

        assert!(approx_eq(emitter.distance_attenuation(1.0), 1.0, 1e-4));
        assert!(approx_eq(emitter.distance_attenuation(7.0), 0.5, 1e-4));
        assert!(approx_eq(emitter.distance_attenuation(15.0), 0.0, 1e-4));

        emitter.schedule = AmbienceSchedule::Custom;
        emitter.time_of_day_start = 22.0;
        emitter.time_of_day_end = 4.0;
        assert!(emitter.is_active_at_time(23.5));
        assert!(emitter.is_active_at_time(2.0));
        assert!(!emitter.is_active_at_time(10.0));
    }

    #[test]
    fn ambience_intermittent_trigger_and_fade() {
        let mut emitter = AmbienceEmitterComponent::new("amb/drip", 1.0, 10.0);
        emitter.looping = false;
        emitter.fade_duration = 1.0;
        emitter.min_interval = 2.0;
        emitter.max_interval = 4.0;
        emitter.next_trigger_timer = 1.0;

        assert!(!emitter.update(12.0, 0.5));
        assert!(approx_eq(emitter.current_gain, 0.5, 1e-4));
        assert!(emitter.update(12.0, 0.6));
        assert_eq!(emitter.trigger_count, 1);
        assert!(emitter.next_trigger_timer >= 2.0);
    }

    // --- VoiceEmitterComponent ---

    #[test]
    fn voice_emitter_playback_queue_and_priority() {
        let mut voice = VoiceEmitterComponent::new("captain");
        voice.priority = VoicePriority::Combat;
        voice.enqueue("line_02");
        voice.speak("line_01", 2.0, "Hold the gate!");

        assert!(voice.is_speaking);
        assert!(!voice.can_interrupt(VoicePriority::Ambient));
        assert!(voice.can_interrupt(VoicePriority::Dialogue));

        assert!(!voice.advance(1.0));
        assert!(approx_eq(voice.progress(), 0.5, 1e-4));
        assert!(approx_eq(voice.remaining_time(), 1.0, 1e-4));
        assert!(voice.advance(1.5));
        assert!(!voice.is_speaking);
        assert_eq!(voice.pop_next_queued().as_deref(), Some("line_02"));
        assert!(voice.pop_next_queued().is_none());
    }

    #[test]
    fn voice_emitter_mode_distance_gain() {
        let mut voice = VoiceEmitterComponent::new("radio_op");
        voice.max_distance = 10.0;
        voice.mode = VoiceMode::Spatial3D;
        assert!(approx_eq(voice.distance_gain(5.0), 0.5, 1e-4));
        assert!(approx_eq(voice.distance_gain(12.0), 0.0, 1e-4));

        voice.mode = VoiceMode::RadioFilter;
        assert!(approx_eq(voice.distance_gain(500.0), 1.0, 1e-4));
    }

    // --- DopplerSourceComponent ---

    #[test]
    fn doppler_approaching_and_receding() {
        let mut doppler = DopplerSourceComponent::new(1.0);
        doppler.smoothing = 1.0;
        doppler.velocity = Vec3::new(34.3, 0.0, 0.0);

        let approach =
            doppler.compute_pitch_ratio(Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0), Vec3::ZERO);
        let recede =
            doppler.compute_pitch_ratio(Vec3::ZERO, Vec3::new(-10.0, 0.0, 0.0), Vec3::ZERO);
        assert!(approach > 1.0);
        assert!(recede < 1.0);
        assert!(doppler.is_approaching(Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0), Vec3::ZERO));
        assert!(doppler.is_receding(Vec3::ZERO, Vec3::new(-10.0, 0.0, 0.0), Vec3::ZERO));

        let ratio = doppler.update(
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(10.0, 0.0, 0.0),
            Vec3::ZERO,
            0.1,
        );
        assert!(approx_eq(ratio, 1.0, 1e-4));
        let ratio2 = doppler.update(
            Vec3::new(3.0, 0.0, 0.0),
            Vec3::new(10.0, 0.0, 0.0),
            Vec3::ZERO,
            0.1,
        );
        assert!(ratio2 > 1.0);
    }

    #[test]
    fn doppler_serde_roundtrip() {
        let doppler = DopplerSourceComponent::new(1.25);
        let json = serde_json::to_string(&doppler).expect("serialize doppler");
        let parsed: DopplerSourceComponent = serde_json::from_str(&json).expect("deserialize");
        assert!(approx_eq(parsed.doppler_factor, 1.25, 1e-5));
    }

    // --- AudioOccluderComponent ---

    #[test]
    fn audio_occluder_attenuation_and_portal() {
        let mut wall = AudioOccluderComponent::new(OcclusionMaterial::Concrete)
            .with_half_extents(Vec3::new(2.0, 2.0, 0.25));
        let closed_gain = wall.attenuation_gain();
        let closed_cutoff = wall.effective_low_pass_cutoff_hz();
        assert!(closed_gain < 0.2);
        assert!(closed_cutoff < 5_000.0);

        wall.set_portal_open(1.0);
        assert!(approx_eq(wall.effective_occlusion(), 0.0, 1e-4));
        assert!(approx_eq(wall.attenuation_gain(), 1.0, 1e-4));
        assert!(approx_eq(
            wall.effective_low_pass_cutoff_hz(),
            20_000.0,
            1e-2
        ));
    }

    #[test]
    fn audio_occluder_segment_intersection() {
        let wall = AudioOccluderComponent::new(OcclusionMaterial::Brick)
            .with_half_extents(Vec3::new(2.0, 2.0, 0.2));
        // Straight through the wall on Z axis.
        assert!(wall.intersects_segment(Vec3::new(0.0, 0.0, -5.0), Vec3::new(0.0, 0.0, 5.0)));
        // Parallel in front of the wall.
        assert!(!wall.intersects_segment(Vec3::new(-3.0, 0.0, 2.0), Vec3::new(3.0, 0.0, 2.0)));
        // Passing above the wall.
        assert!(!wall.intersects_segment(Vec3::new(0.0, 3.0, -5.0), Vec3::new(0.0, 3.0, 5.0)));
    }

    #[test]
    fn audio_occluder_serde_roundtrip() {
        let wall = AudioOccluderComponent::new(OcclusionMaterial::Glass);
        let json = serde_json::to_string(&wall).expect("serialize occluder");
        let parsed: AudioOccluderComponent = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed.material, OcclusionMaterial::Glass);
    }
}
