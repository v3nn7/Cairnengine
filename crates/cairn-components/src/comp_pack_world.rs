//! World-level gameplay and systems components.
//!
//! Provides six standalone, serde-serializable components for world authoring:
//! - [`WeatherZoneComponent`] — localized weather volumes with smooth blending.
//! - [`DayNightHookComponent`] — time-of-day phase hooks and keyframed tint/intensity curves.
//! - [`StreamingAnchorComponent`] — spatial cell streaming priority and load/unload radii.
//! - [`SaveAnchorComponent`] — save/respawn anchor configuration with cooldowns and tagging.
//! - [`ObjectiveMarkerComponent`] — world-space objective markers with distance fading and progress.
//! - [`SecretAreaComponent`] — discoverable secret volumes with proximity hints and rewards.

use glam::{Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Simple axis-aligned volume shape shared by world-space zone components.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ZoneVolumeShape {
    /// Axis-aligned box defined by positive half-extents around the owner origin.
    Box { half_extents: Vec3 },
    /// Sphere defined by radius around the owner origin.
    Sphere { radius: f32 },
    /// Vertical capped cylinder aligned to the +Y axis.
    Cylinder { radius: f32, half_height: f32 },
}

impl Default for ZoneVolumeShape {
    fn default() -> Self {
        Self::Sphere { radius: 10.0 }
    }
}

impl ZoneVolumeShape {
    /// Computes the exact signed distance from `local_pos` to the volume boundary.
    ///
    /// Negative values are inside the volume, zero is on the boundary, and
    /// positive values are outside.
    pub fn signed_distance(&self, local_pos: Vec3) -> f32 {
        match *self {
            Self::Sphere { radius } => local_pos.length() - radius.max(0.0),
            Self::Box { half_extents } => {
                let he = half_extents.max(Vec3::ZERO);
                let q = local_pos.abs() - he;
                q.max(Vec3::ZERO).length() + q.max_element().min(0.0)
            }
            Self::Cylinder {
                radius,
                half_height,
            } => {
                let r = radius.max(0.0);
                let hh = half_height.max(0.0);
                let dxz = (local_pos.x * local_pos.x + local_pos.z * local_pos.z).sqrt() - r;
                let dy = local_pos.y.abs() - hh;
                dxz.max(dy).min(0.0) + Vec2::new(dxz.max(0.0), dy.max(0.0)).length()
            }
        }
    }

    /// Returns `true` if `point` lies inside or on the boundary of this volume
    /// centered at `center`.
    pub fn contains_point(&self, center: Vec3, point: Vec3) -> bool {
        self.signed_distance(point - center) <= 0.0
    }

    /// Computes a normalized `[0.0, 1.0]` blend weight for `point` relative to
    /// `center` with a soft outer falloff of `blend_distance`.
    pub fn blend_weight_at(&self, center: Vec3, point: Vec3, blend_distance: f32) -> f32 {
        let dist = self.signed_distance(point - center);
        if dist <= 0.0 {
            return 1.0;
        }
        if blend_distance <= f32::EPSILON {
            return 0.0;
        }
        (1.0 - dist / blend_distance).clamp(0.0, 1.0)
    }
}

// ---------------------------------------------------------------------------
// 1. WeatherZoneComponent
// ---------------------------------------------------------------------------

/// High-level weather preset applied by a [`WeatherZoneComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum WeatherKind {
    #[default]
    Clear,
    Overcast,
    Rain,
    Storm,
    Snow,
    Fog,
    Sandstorm,
    Windy,
}

/// Localized weather override volume with distance falloff and temporal smoothing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeatherZoneComponent {
    /// Stable identifier for this weather zone.
    pub zone_id: String,
    /// When `false`, the zone contributes zero influence.
    pub enabled: bool,
    /// Higher-priority zones override lower-priority overlapping zones.
    pub priority: i32,
    /// Weather preset active inside the volume.
    pub weather: WeatherKind,
    /// Target weather intensity in `[0.0, 1.0]`.
    pub intensity: f32,
    /// Normalized world-space wind direction vector.
    pub wind_direction: Vec3,
    /// Wind speed in world units per second.
    pub wind_speed: f32,
    /// Ambient temperature inside the zone in degrees Celsius.
    pub temperature_celsius: f32,
    /// Multiplier applied to global atmospheric fog density.
    pub fog_density_multiplier: f32,
    /// Spatial volume defining the core area of the zone.
    pub volume: ZoneVolumeShape,
    /// Outer falloff distance beyond the volume surface.
    pub blend_distance: f32,
    /// Temporal blend speed in units per second.
    pub transition_rate: f32,
    /// Smoothed blend weight in `[0.0, 1.0]`.
    pub current_blend: f32,
    /// Whether indoor shelter volumes should suppress precipitation here.
    pub indoor_suppress: bool,
}

impl Default for WeatherZoneComponent {
    fn default() -> Self {
        Self {
            zone_id: String::new(),
            enabled: true,
            priority: 0,
            weather: WeatherKind::Clear,
            intensity: 1.0,
            wind_direction: Vec3::X,
            wind_speed: 2.0,
            temperature_celsius: 18.0,
            fog_density_multiplier: 1.0,
            volume: ZoneVolumeShape::Sphere { radius: 25.0 },
            blend_distance: 8.0,
            transition_rate: 1.5,
            current_blend: 0.0,
            indoor_suppress: true,
        }
    }
}

impl WeatherZoneComponent {
    /// Creates a new weather zone with the given identifier, weather preset, and intensity.
    pub fn new(zone_id: impl Into<String>, weather: WeatherKind, intensity: f32) -> Self {
        Self {
            zone_id: zone_id.into(),
            weather,
            intensity: intensity.clamp(0.0, 1.0),
            ..Self::default()
        }
    }

    /// Builder-style helper to assign the spatial volume and blend distance.
    pub fn with_volume(mut self, volume: ZoneVolumeShape, blend_distance: f32) -> Self {
        self.volume = volume;
        self.blend_distance = blend_distance.max(0.0);
        self
    }

    /// Returns `true` if `point` lies inside the core weather volume.
    pub fn contains_point(&self, zone_center: Vec3, point: Vec3) -> bool {
        self.volume.contains_point(zone_center, point)
    }

    /// Computes the target spatial blend weight at `listener_pos`.
    pub fn target_blend_at(&self, zone_center: Vec3, listener_pos: Vec3) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        self.volume
            .blend_weight_at(zone_center, listener_pos, self.blend_distance)
    }

    /// Advances `current_blend` toward the target weight at `listener_pos`.
    /// Returns the updated blend weight.
    pub fn update_blend(&mut self, dt: f32, zone_center: Vec3, listener_pos: Vec3) -> f32 {
        let target = self.target_blend_at(zone_center, listener_pos);
        let max_delta = (dt.max(0.0)) * self.transition_rate.max(0.0);
        let diff = target - self.current_blend;
        if diff.abs() <= max_delta {
            self.current_blend = target;
        } else {
            self.current_blend += diff.signum() * max_delta;
        }
        self.current_blend = self.current_blend.clamp(0.0, 1.0);
        self.current_blend
    }

    /// Returns the effective weather intensity (`intensity * current_blend`).
    pub fn effective_intensity(&self) -> f32 {
        self.intensity.clamp(0.0, 1.0) * self.current_blend.clamp(0.0, 1.0)
    }

    /// Returns the effective wind velocity vector scaled by `current_blend`.
    pub fn effective_wind(&self) -> Vec3 {
        let dir = self.wind_direction.normalize_or_zero();
        dir * self.wind_speed.max(0.0) * self.current_blend.clamp(0.0, 1.0)
    }

    /// Returns `true` if this zone currently has non-negligible influence.
    pub fn is_active(&self) -> bool {
        self.enabled && self.current_blend > 1e-4
    }
}

// ---------------------------------------------------------------------------
// 2. DayNightHookComponent
// ---------------------------------------------------------------------------

/// Coarse time-of-day phase used by [`DayNightHookComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TimeOfDayPhase {
    Dawn,
    #[default]
    Day,
    Dusk,
    Night,
}

/// Optional lighting/effect keyframe sampled across a 24-hour cycle.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DayNightKeyframe {
    /// Hour of day in `[0.0, 24.0)`.
    pub hour: f32,
    /// Relative effect/light intensity multiplier.
    pub intensity: f32,
    /// Linear RGB tint color.
    pub color: Vec3,
    /// Scale applied to ambient lighting contribution.
    pub ambient_scale: f32,
}

impl Default for DayNightKeyframe {
    fn default() -> Self {
        Self {
            hour: 12.0,
            intensity: 1.0,
            color: Vec3::ONE,
            ambient_scale: 1.0,
        }
    }
}

/// Connects an entity (lights, audio, VFX, NPC schedules) to the world day/night cycle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DayNightHookComponent {
    /// Whether this hook responds to time-of-day updates.
    pub enabled: bool,
    /// Descriptive label for editors or scripting.
    pub label: String,
    /// Phases during which the hook is considered active.
    pub active_phases: Vec<TimeOfDayPhase>,
    /// Start hour of dawn in `[0.0, 24.0)`.
    pub dawn_hour: f32,
    /// Start hour of full day in `[0.0, 24.0)`.
    pub day_hour: f32,
    /// Start hour of dusk in `[0.0, 24.0)`.
    pub dusk_hour: f32,
    /// Start hour of night in `[0.0, 24.0)`.
    pub night_hour: f32,
    /// Last hour passed to [`Self::update_time`].
    pub current_hour: f32,
    /// Smooth transition window in hours (reserved for curve/event blending).
    pub transition_hours: f32,
    /// Scalar multiplier applied to sampled keyframe intensity.
    pub intensity_multiplier: f32,
    /// Base RGB tint multiplied with keyframe color.
    pub color_tint: Vec3,
    /// Most recently classified phase.
    pub current_phase: TimeOfDayPhase,
    /// Edge flag set when `update_time` crosses a phase boundary.
    pub phase_changed: bool,
    /// Optional event tag emitted when the phase changes.
    pub event_tag: String,
    /// Optional keyframes sorted by hour for smooth tint/intensity sampling.
    pub keyframes: Vec<DayNightKeyframe>,
}

impl Default for DayNightHookComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            label: String::new(),
            active_phases: vec![TimeOfDayPhase::Day],
            dawn_hour: 5.0,
            day_hour: 7.0,
            dusk_hour: 18.0,
            night_hour: 20.0,
            current_hour: 12.0,
            transition_hours: 1.0,
            intensity_multiplier: 1.0,
            color_tint: Vec3::ONE,
            current_phase: TimeOfDayPhase::Day,
            phase_changed: false,
            event_tag: String::new(),
            keyframes: Vec::new(),
        }
    }
}

impl DayNightHookComponent {
    /// Creates a new hook active during the provided phases.
    pub fn new(label: impl Into<String>, active_phases: Vec<TimeOfDayPhase>) -> Self {
        Self {
            label: label.into(),
            active_phases,
            ..Self::default()
        }
    }

    /// Wraps any hour value into `[0.0, 24.0)`.
    pub fn wrap_hour(hour: f32) -> f32 {
        hour.rem_euclid(24.0)
    }

    /// Classifies an hour in `[0.0, 24.0)` into a [`TimeOfDayPhase`] using this hook's thresholds.
    pub fn classify_phase(&self, hour: f32) -> TimeOfDayPhase {
        let h = Self::wrap_hour(hour);
        if h >= self.dawn_hour && h < self.day_hour {
            TimeOfDayPhase::Dawn
        } else if h >= self.day_hour && h < self.dusk_hour {
            TimeOfDayPhase::Day
        } else if h >= self.dusk_hour && h < self.night_hour {
            TimeOfDayPhase::Dusk
        } else {
            TimeOfDayPhase::Night
        }
    }

    /// Updates the hook with the current world hour.
    ///
    /// Returns `Some(new_phase)` when a phase transition occurs.
    pub fn update_time(&mut self, hour: f32) -> Option<TimeOfDayPhase> {
        let wrapped = Self::wrap_hour(hour);
        self.current_hour = wrapped;
        if !self.enabled {
            return None;
        }
        let next = self.classify_phase(wrapped);
        if next != self.current_phase {
            self.current_phase = next;
            self.phase_changed = true;
            Some(next)
        } else {
            None
        }
    }

    /// Clears and returns the `phase_changed` edge flag.
    pub fn consume_phase_change(&mut self) -> bool {
        let changed = self.phase_changed;
        self.phase_changed = false;
        changed
    }

    /// Returns `true` if `phase` is listed in `active_phases`.
    pub fn is_phase_active(&self, phase: TimeOfDayPhase) -> bool {
        self.active_phases.contains(&phase)
    }

    /// Returns `true` if enabled and the current phase is active.
    pub fn is_currently_active(&self) -> bool {
        self.enabled && self.is_phase_active(self.current_phase)
    }

    /// Returns `current_hour` normalized to `[0.0, 1.0)`.
    pub fn normalized_hour(&self) -> f32 {
        Self::wrap_hour(self.current_hour) / 24.0
    }

    /// Samples interpolated `(intensity, color)` from `keyframes` at `hour` (wrapping across midnight).
    /// Falls back to `(intensity_multiplier, color_tint)` when no keyframes are configured.
    pub fn sample_intensity_and_color(&self, hour: f32) -> (f32, Vec3) {
        if self.keyframes.is_empty() {
            return (self.intensity_multiplier, self.color_tint);
        }
        if self.keyframes.len() == 1 {
            let k = self.keyframes[0];
            return (
                k.intensity * self.intensity_multiplier,
                k.color * self.color_tint,
            );
        }

        let mut sorted = self.keyframes.clone();
        sorted.sort_by(|a, b| {
            Self::wrap_hour(a.hour)
                .partial_cmp(&Self::wrap_hour(b.hour))
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let h = Self::wrap_hour(hour);
        let n = sorted.len();
        let mut a = sorted[n - 1];
        let mut b = sorted[0];
        let mut span = (Self::wrap_hour(b.hour) + 24.0) - Self::wrap_hour(a.hour);
        let mut offset = if h >= Self::wrap_hour(a.hour) {
            h - Self::wrap_hour(a.hour)
        } else {
            (h + 24.0) - Self::wrap_hour(a.hour)
        };

        for i in 0..n - 1 {
            let ha = Self::wrap_hour(sorted[i].hour);
            let hb = Self::wrap_hour(sorted[i + 1].hour);
            if h >= ha && h <= hb {
                a = sorted[i];
                b = sorted[i + 1];
                span = hb - ha;
                offset = h - ha;
                break;
            }
        }

        let t = if span > f32::EPSILON {
            (offset / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let intensity = (a.intensity + (b.intensity - a.intensity) * t) * self.intensity_multiplier;
        let color = a.color.lerp(b.color, t) * self.color_tint;
        (intensity, color)
    }
}

// ---------------------------------------------------------------------------
// 3. StreamingAnchorComponent
// ---------------------------------------------------------------------------

/// Streaming priority assigned to a [`StreamingAnchorComponent`].
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum StreamingPriority {
    Low,
    #[default]
    Normal,
    High,
    Critical,
}

/// Marks an entity as a spatial reference point for world/cell streaming.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StreamingAnchorComponent {
    /// Stable identifier for this streaming anchor.
    pub anchor_id: String,
    /// When `false`, streaming systems ignore this anchor.
    pub enabled: bool,
    /// Relative scheduling priority for load requests around this anchor.
    pub priority: StreamingPriority,
    /// Distance within which world cells should be loaded.
    pub load_radius: f32,
    /// Distance beyond which cells may be unloaded (typically larger than `load_radius`).
    pub unload_radius: f32,
    /// Outer distance within which cells are queued for background prefetching.
    pub prefetch_radius: f32,
    /// Uniform grid cell size in world units.
    pub cell_size: f32,
    /// Most recent world position of the anchor.
    pub current_position: Vec3,
    /// Position at which cell membership was last recomputed.
    pub last_update_position: Vec3,
    /// Minimum movement distance required before marking cell membership dirty.
    pub dirty_move_threshold: f32,
    /// Coordinates of cells currently tracked as loaded by this anchor.
    pub loaded_cells: Vec<[i32; 3]>,
    /// Prevents cells owned by this anchor from being evicted under memory pressure.
    pub pinned: bool,
    /// Maximum concurrent async cell loads requested by this anchor.
    pub max_concurrent_loads: u32,
}

impl Default for StreamingAnchorComponent {
    fn default() -> Self {
        Self {
            anchor_id: String::new(),
            enabled: true,
            priority: StreamingPriority::Normal,
            load_radius: 128.0,
            unload_radius: 160.0,
            prefetch_radius: 192.0,
            cell_size: 64.0,
            current_position: Vec3::ZERO,
            last_update_position: Vec3::ZERO,
            dirty_move_threshold: 4.0,
            loaded_cells: Vec::new(),
            pinned: false,
            max_concurrent_loads: 4,
        }
    }
}

impl StreamingAnchorComponent {
    /// Creates a new streaming anchor with the given ID, load radius, and cell size.
    pub fn new(anchor_id: impl Into<String>, load_radius: f32, cell_size: f32) -> Self {
        let lr = load_radius.max(0.0);
        Self {
            anchor_id: anchor_id.into(),
            load_radius: lr,
            unload_radius: lr * 1.25,
            prefetch_radius: lr * 1.5,
            cell_size: cell_size.max(1.0),
            ..Self::default()
        }
    }

    /// Converts a world-space position into integer grid cell coordinates.
    pub fn world_to_cell(&self, pos: Vec3) -> [i32; 3] {
        let size = self.cell_size.max(1e-3);
        [
            (pos.x / size).floor() as i32,
            (pos.y / size).floor() as i32,
            (pos.z / size).floor() as i32,
        ]
    }

    /// Returns the world-space center of the specified cell coordinate.
    pub fn cell_center(&self, cell: [i32; 3]) -> Vec3 {
        let size = self.cell_size.max(1e-3);
        Vec3::new(
            (cell[0] as f32 + 0.5) * size,
            (cell[1] as f32 + 0.5) * size,
            (cell[2] as f32 + 0.5) * size,
        )
    }

    /// Updates `current_position`. Returns `true` if movement exceeded `dirty_move_threshold`,
    /// in which case `last_update_position` is updated as well.
    pub fn update_position(&mut self, pos: Vec3) -> bool {
        self.current_position = pos;
        let moved = pos.distance(self.last_update_position);
        if moved >= self.dirty_move_threshold.max(0.0) {
            self.last_update_position = pos;
            true
        } else {
            false
        }
    }

    /// Returns the Euclidean distance from this anchor to `pos`.
    pub fn distance_to(&self, pos: Vec3) -> f32 {
        self.current_position.distance(pos)
    }

    /// Returns `true` if `pos` is within `load_radius`.
    pub fn should_load(&self, pos: Vec3) -> bool {
        self.enabled && self.distance_to(pos) <= self.load_radius.max(0.0)
    }

    /// Returns `true` if `pos` is outside `unload_radius` and the anchor is not pinned.
    pub fn should_unload(&self, pos: Vec3) -> bool {
        if !self.enabled {
            return true;
        }
        if self.pinned {
            return false;
        }
        self.distance_to(pos) > self.unload_radius.max(self.load_radius.max(0.0))
    }

    /// Returns `true` if `pos` lies in the prefetch ring `(load_radius, prefetch_radius]`.
    pub fn should_prefetch(&self, pos: Vec3) -> bool {
        if !self.enabled {
            return false;
        }
        let d = self.distance_to(pos);
        d > self.load_radius.max(0.0) && d <= self.prefetch_radius.max(0.0)
    }

    /// Computes the horizontal (XZ) grid cells at the anchor's current Y cell whose centers
    /// fall within `load_radius`.
    pub fn desired_cells_xz(&self) -> Vec<[i32; 3]> {
        if !self.enabled {
            return Vec::new();
        }
        let size = self.cell_size.max(1e-3);
        let center_cell = self.world_to_cell(self.current_position);
        let range = (self.load_radius.max(0.0) / size).ceil() as i32;
        let r_sq = self.load_radius.max(0.0) * self.load_radius.max(0.0);
        let mut cells = Vec::new();
        for dx in -range..=range {
            for dz in -range..=range {
                let candidate = [center_cell[0] + dx, center_cell[1], center_cell[2] + dz];
                let cc = self.cell_center(candidate);
                let dist_xz_sq = (cc.x - self.current_position.x).powi(2)
                    + (cc.z - self.current_position.z).powi(2);
                if dist_xz_sq <= r_sq {
                    cells.push(candidate);
                }
            }
        }
        cells
    }

    /// Pins this anchor so its cells remain resident.
    pub fn pin(&mut self) {
        self.pinned = true;
    }

    /// Unpins this anchor so its cells can be evicted normally.
    pub fn unpin(&mut self) {
        self.pinned = false;
    }

    /// Records a cell as loaded if it is not already tracked.
    pub fn mark_cell_loaded(&mut self, cell: [i32; 3]) {
        if !self.loaded_cells.contains(&cell) {
            self.loaded_cells.push(cell);
        }
    }

    /// Removes a cell from the tracked loaded list.
    pub fn mark_cell_unloaded(&mut self, cell: [i32; 3]) {
        self.loaded_cells.retain(|&c| c != cell);
    }

    /// Returns `true` if `cell` is currently tracked as loaded.
    pub fn is_cell_loaded(&self, cell: [i32; 3]) -> bool {
        self.loaded_cells.contains(&cell)
    }
}

// ---------------------------------------------------------------------------
// 4. SaveAnchorComponent
// ---------------------------------------------------------------------------

/// How a [`SaveAnchorComponent`] is triggered during play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SaveAnchorTrigger {
    #[default]
    Manual,
    OnEnter,
    OnInteract,
    OnCheckpoint,
}

/// World-space anchor defining a save point and optional respawn location.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SaveAnchorComponent {
    /// Stable unique identifier for this save anchor.
    pub anchor_id: String,
    /// Human-readable name displayed in save slots or UI prompts.
    pub display_name: String,
    /// Optional preferred save slot name/hint.
    pub slot_hint: String,
    /// When `false`, the anchor cannot trigger saves.
    pub enabled: bool,
    /// Activation trigger mode.
    pub trigger_mode: SaveAnchorTrigger,
    /// Distance within which an actor can interact with or enter this anchor.
    pub interaction_radius: f32,
    /// Minimum delay in seconds between consecutive saves at this anchor.
    pub cooldown_seconds: f32,
    /// Remaining cooldown time in seconds.
    pub cooldown_remaining: f32,
    /// Whether entering the radius triggers an automatic save.
    pub auto_save_on_enter: bool,
    /// When `true`, the anchor only allows a single save until reset.
    pub one_shot: bool,
    /// Total number of times this anchor has triggered a save.
    pub save_count: u32,
    /// Simulation or wall-clock timestamp of the most recent save.
    pub last_saved_timestamp: Option<f64>,
    /// Local-space offset applied to the owner position when respawning.
    pub respawn_offset: Vec3,
    /// Respawn facing direction in radians around +Y.
    pub respawn_yaw_radians: f32,
    /// Arbitrary metadata tags for filtering or scripting.
    pub metadata_tags: Vec<String>,
}

impl Default for SaveAnchorComponent {
    fn default() -> Self {
        Self {
            anchor_id: String::new(),
            display_name: String::new(),
            slot_hint: "autosave".to_string(),
            enabled: true,
            trigger_mode: SaveAnchorTrigger::Manual,
            interaction_radius: 3.0,
            cooldown_seconds: 5.0,
            cooldown_remaining: 0.0,
            auto_save_on_enter: false,
            one_shot: false,
            save_count: 0,
            last_saved_timestamp: None,
            respawn_offset: Vec3::ZERO,
            respawn_yaw_radians: 0.0,
            metadata_tags: Vec::new(),
        }
    }
}

impl SaveAnchorComponent {
    /// Creates a new save anchor with the given identifier and display name.
    pub fn new(anchor_id: impl Into<String>, display_name: impl Into<String>) -> Self {
        Self {
            anchor_id: anchor_id.into(),
            display_name: display_name.into(),
            ..Self::default()
        }
    }

    /// Advances the save cooldown timer by `dt` seconds.
    pub fn tick(&mut self, dt: f32) {
        if self.cooldown_remaining > 0.0 {
            self.cooldown_remaining = (self.cooldown_remaining - dt.max(0.0)).max(0.0);
        }
    }

    /// Returns `true` if this anchor is currently eligible to perform a save.
    pub fn can_save(&self) -> bool {
        self.enabled && self.cooldown_remaining <= 0.0 && !(self.one_shot && self.save_count > 0)
    }

    /// Attempts to trigger a save at `timestamp`.
    ///
    /// On success, increments `save_count`, records `last_saved_timestamp`,
    /// starts the cooldown timer, and returns `true`.
    pub fn try_trigger(&mut self, timestamp: f64) -> bool {
        if !self.can_save() {
            return false;
        }
        self.save_count = self.save_count.saturating_add(1);
        self.last_saved_timestamp = Some(timestamp);
        self.cooldown_remaining = self.cooldown_seconds.max(0.0);
        true
    }

    /// Returns `true` if `actor_pos` is within `interaction_radius` of `anchor_pos`.
    pub fn is_in_range(&self, anchor_pos: Vec3, actor_pos: Vec3) -> bool {
        anchor_pos.distance(actor_pos) <= self.interaction_radius.max(0.0)
    }

    /// Returns the world-space respawn position given the anchor entity position.
    pub fn respawn_position(&self, anchor_pos: Vec3) -> Vec3 {
        anchor_pos + self.respawn_offset
    }

    /// Returns the respawn orientation quaternion.
    pub fn respawn_rotation(&self) -> Quat {
        Quat::from_rotation_y(self.respawn_yaw_radians)
    }

    /// Resets save count, timestamp, and cooldown back to initial values.
    pub fn reset(&mut self) {
        self.save_count = 0;
        self.last_saved_timestamp = None;
        self.cooldown_remaining = 0.0;
    }

    /// Adds a metadata tag if not already present.
    pub fn add_tag(&mut self, tag: impl Into<String>) {
        let tag = tag.into();
        if !self.metadata_tags.contains(&tag) {
            self.metadata_tags.push(tag);
        }
    }

    /// Returns `true` if the anchor carries `tag`.
    pub fn has_tag(&self, tag: &str) -> bool {
        self.metadata_tags.iter().any(|t| t == tag)
    }
}

// ---------------------------------------------------------------------------
// 5. ObjectiveMarkerComponent
// ---------------------------------------------------------------------------

/// Lifecycle state of an [`ObjectiveMarkerComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ObjectiveMarkerState {
    Hidden,
    Inactive,
    #[default]
    Active,
    Tracked,
    Completed,
    Failed,
}

/// Visual icon category for an [`ObjectiveMarkerComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ObjectiveMarkerIcon {
    #[default]
    Primary,
    Secondary,
    Interact,
    Combat,
    Waypoint,
    Extract,
    Custom,
}

/// World-space HUD/compass objective marker attached to a quest target or waypoint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObjectiveMarkerComponent {
    /// Stable identifier linking this marker to a quest/objective system.
    pub objective_id: String,
    /// Short title shown in the HUD or compass tooltip.
    pub title: String,
    /// Optional longer description.
    pub description: String,
    /// Icon category rendered for this marker.
    pub icon: ObjectiveMarkerIcon,
    /// Current marker lifecycle state.
    pub state: ObjectiveMarkerState,
    /// World-space offset relative to the owner entity position.
    pub world_offset: Vec3,
    /// Whether the marker clamps to screen edges when off-screen.
    pub screen_clamp: bool,
    /// Maximum distance at which the marker is visible (`0.0` means unlimited).
    pub max_visible_distance: f32,
    /// Minimum distance at which the marker stays visible.
    pub min_visible_distance: f32,
    /// Distance where smooth fade-out begins (between `min` and `max`).
    pub fade_start_distance: f32,
    /// Display priority when multiple markers overlap.
    pub priority: i32,
    /// Normalized objective completion progress in `[0.0, 1.0]`.
    pub progress: f32,
    /// Cached distance from the viewer to the marker world position.
    pub distance_to_viewer: f32,
    /// Accumulated pulse animation phase in seconds.
    pub pulse_time: f32,
}

impl Default for ObjectiveMarkerComponent {
    fn default() -> Self {
        Self {
            objective_id: String::new(),
            title: String::new(),
            description: String::new(),
            icon: ObjectiveMarkerIcon::Primary,
            state: ObjectiveMarkerState::Active,
            world_offset: Vec3::new(0.0, 2.0, 0.0),
            screen_clamp: true,
            max_visible_distance: 0.0,
            min_visible_distance: 0.0,
            fade_start_distance: 0.0,
            priority: 0,
            progress: 0.0,
            distance_to_viewer: 0.0,
            pulse_time: 0.0,
        }
    }
}

impl ObjectiveMarkerComponent {
    /// Creates a new active objective marker.
    pub fn new(
        objective_id: impl Into<String>,
        title: impl Into<String>,
        icon: ObjectiveMarkerIcon,
    ) -> Self {
        Self {
            objective_id: objective_id.into(),
            title: title.into(),
            icon,
            ..Self::default()
        }
    }

    /// Returns the world-space anchor position for the marker icon.
    pub fn marker_world_position(&self, owner_pos: Vec3) -> Vec3 {
        owner_pos + self.world_offset
    }

    /// Updates the cached viewer distance and pulse animation timer.
    pub fn update_viewer(&mut self, owner_pos: Vec3, viewer_pos: Vec3, dt: f32) {
        self.distance_to_viewer = self.marker_world_position(owner_pos).distance(viewer_pos);
        if self.is_visible() {
            self.pulse_time += dt.max(0.0);
        }
    }

    /// Returns `true` if the marker should currently be rendered.
    pub fn is_visible(&self) -> bool {
        if !matches!(
            self.state,
            ObjectiveMarkerState::Active | ObjectiveMarkerState::Tracked
        ) {
            return false;
        }
        if self.distance_to_viewer < self.min_visible_distance.max(0.0) {
            return false;
        }
        if self.max_visible_distance > 0.0 && self.distance_to_viewer > self.max_visible_distance {
            return false;
        }
        true
    }

    /// Computes normalized opacity `[0.0, 1.0]` at the given distance.
    pub fn opacity_at_distance(&self, dist: f32) -> f32 {
        if !matches!(
            self.state,
            ObjectiveMarkerState::Active | ObjectiveMarkerState::Tracked
        ) {
            return 0.0;
        }
        if dist < self.min_visible_distance.max(0.0) {
            return 0.0;
        }
        if self.max_visible_distance <= 0.0 {
            return 1.0;
        }
        if dist >= self.max_visible_distance {
            return 0.0;
        }
        if self.fade_start_distance > 0.0 && self.fade_start_distance < self.max_visible_distance {
            if dist <= self.fade_start_distance {
                1.0
            } else {
                let span = self.max_visible_distance - self.fade_start_distance;
                (1.0 - (dist - self.fade_start_distance) / span).clamp(0.0, 1.0)
            }
        } else {
            1.0
        }
    }

    /// Transitions the marker to a new lifecycle state.
    pub fn set_state(&mut self, state: ObjectiveMarkerState) {
        self.state = state;
        if state == ObjectiveMarkerState::Completed {
            self.progress = 1.0;
        }
    }

    /// Clamps and sets `progress` in `[0.0, 1.0]`.
    /// Automatically marks the marker `Completed` when reaching `1.0`.
    pub fn set_progress(&mut self, progress: f32) {
        self.progress = progress.clamp(0.0, 1.0);
        if self.progress >= 1.0 && !self.is_terminal() {
            self.state = ObjectiveMarkerState::Completed;
        }
    }

    /// Increments `progress` by `delta` (clamped to `[0.0, 1.0]`).
    pub fn advance_progress(&mut self, delta: f32) {
        self.set_progress(self.progress + delta);
    }

    /// Returns `true` if the marker is `Completed` or `Failed`.
    pub fn is_terminal(&self) -> bool {
        matches!(
            self.state,
            ObjectiveMarkerState::Completed | ObjectiveMarkerState::Failed
        )
    }

    /// Returns `true` if the marker is actively tracked by the player.
    pub fn is_tracked(&self) -> bool {
        self.state == ObjectiveMarkerState::Tracked
    }
}

// ---------------------------------------------------------------------------
// 6. SecretAreaComponent
// ---------------------------------------------------------------------------

/// How a [`SecretAreaComponent`] can be discovered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SecretDiscoveryMode {
    #[default]
    EnterVolume,
    Interact,
    BreakableReveal,
    Scripted,
}

/// Hidden exploration area with proximity hint strength, reveal fading, and one-time rewards.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SecretAreaComponent {
    /// Stable unique identifier for persistence and achievements.
    pub secret_id: String,
    /// Human-readable display name shown upon discovery.
    pub display_name: String,
    /// When `false`, discovery checks ignore this area.
    pub enabled: bool,
    /// Condition required to discover the secret area.
    pub discovery_mode: SecretDiscoveryMode,
    /// Spatial volume defining the secret region.
    pub volume: ZoneVolumeShape,
    /// Whether the player has discovered this secret area.
    pub discovered: bool,
    /// Number of times discovery was triggered.
    pub discovery_count: u32,
    /// Timestamp of the first discovery.
    pub first_discovered_at: Option<f64>,
    /// Optional reward identifier granted when claimed.
    pub reward_id: String,
    /// Whether the associated reward has already been claimed.
    pub reward_claimed: bool,
    /// Experience points awarded on discovery/claim.
    pub xp_reward: u32,
    /// Outer radius beyond the volume surface where proximity hints begin.
    pub hint_radius: f32,
    /// Current proximity hint intensity in `[0.0, 1.0]`.
    pub hint_intensity: f32,
    /// Current visual reveal fade in `[0.0, 1.0]`.
    pub reveal_fade: f32,
    /// Speed at which `reveal_fade` approaches `1.0` after discovery.
    pub reveal_speed: f32,
    /// Arbitrary tags for categorization or filtering.
    pub tags: Vec<String>,
}

impl Default for SecretAreaComponent {
    fn default() -> Self {
        Self {
            secret_id: String::new(),
            display_name: String::new(),
            enabled: true,
            discovery_mode: SecretDiscoveryMode::EnterVolume,
            volume: ZoneVolumeShape::Box {
                half_extents: Vec3::splat(3.0),
            },
            discovered: false,
            discovery_count: 0,
            first_discovered_at: None,
            reward_id: String::new(),
            reward_claimed: false,
            xp_reward: 100,
            hint_radius: 10.0,
            hint_intensity: 0.0,
            reveal_fade: 0.0,
            reveal_speed: 2.0,
            tags: Vec::new(),
        }
    }
}

impl SecretAreaComponent {
    /// Creates a new undiscovered secret area.
    pub fn new(
        secret_id: impl Into<String>,
        display_name: impl Into<String>,
        volume: ZoneVolumeShape,
    ) -> Self {
        Self {
            secret_id: secret_id.into(),
            display_name: display_name.into(),
            volume,
            ..Self::default()
        }
    }

    /// Returns `true` if `point` lies inside the secret volume.
    pub fn contains_point(&self, area_center: Vec3, point: Vec3) -> bool {
        self.volume.contains_point(area_center, point)
    }

    /// Marks the area as discovered at `timestamp`.
    /// Returns `true` only on the first discovery transition.
    pub fn discover(&mut self, timestamp: f64) -> bool {
        if !self.enabled || self.discovered {
            return false;
        }
        self.discovered = true;
        self.discovery_count = self.discovery_count.saturating_add(1);
        if self.first_discovered_at.is_none() {
            self.first_discovered_at = Some(timestamp);
        }
        true
    }

    /// For `EnterVolume` areas, checks whether `actor_pos` is inside and triggers discovery.
    pub fn check_discovery(&mut self, area_center: Vec3, actor_pos: Vec3, timestamp: f64) -> bool {
        if !self.enabled || self.discovered {
            return false;
        }
        if self.discovery_mode == SecretDiscoveryMode::EnterVolume
            && self.contains_point(area_center, actor_pos)
        {
            self.discover(timestamp)
        } else {
            false
        }
    }

    /// Claims the reward if the area has been discovered and the reward is unclaimed.
    /// Returns `Some(&reward_id)` on success.
    pub fn claim_reward(&mut self) -> Option<&str> {
        if !self.discovered || self.reward_claimed || self.reward_id.is_empty() {
            return None;
        }
        self.reward_claimed = true;
        Some(&self.reward_id)
    }

    /// Computes proximity hint strength `[0.0, 1.0]` for an undiscovered secret area.
    pub fn compute_hint_strength(&self, area_center: Vec3, actor_pos: Vec3) -> f32 {
        if !self.enabled || self.discovered || self.hint_radius <= f32::EPSILON {
            return 0.0;
        }
        let dist = self.volume.signed_distance(actor_pos - area_center);
        if dist <= 0.0 {
            1.0
        } else {
            (1.0 - dist / self.hint_radius).clamp(0.0, 1.0)
        }
    }

    /// Advances `hint_intensity` and `reveal_fade` for a simulation step.
    pub fn update(&mut self, dt: f32, area_center: Vec3, actor_pos: Vec3) {
        self.hint_intensity = self.compute_hint_strength(area_center, actor_pos);
        if self.discovered && self.reveal_fade < 1.0 {
            self.reveal_fade =
                (self.reveal_fade + dt.max(0.0) * self.reveal_speed.max(0.0)).clamp(0.0, 1.0);
        }
    }

    /// Returns `true` once the reveal fade animation has completed.
    pub fn is_revealed(&self) -> bool {
        self.discovered && self.reveal_fade >= 1.0 - 1e-4
    }

    /// Resets discovery state, reward claim flag, and visual fade.
    pub fn reset(&mut self) {
        self.discovered = false;
        self.discovery_count = 0;
        self.first_discovered_at = None;
        self.reward_claimed = false;
        self.hint_intensity = 0.0;
        self.reveal_fade = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zone_volume_shapes_signed_distance_and_blend() {
        let sphere = ZoneVolumeShape::Sphere { radius: 5.0 };
        assert!(sphere.contains_point(Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0)));
        assert!(!sphere.contains_point(Vec3::ZERO, Vec3::new(6.0, 0.0, 0.0)));
        assert!(
            (sphere.blend_weight_at(Vec3::ZERO, Vec3::new(7.5, 0.0, 0.0), 5.0) - 0.5).abs() < 1e-5
        );

        let bx = ZoneVolumeShape::Box {
            half_extents: Vec3::new(2.0, 3.0, 4.0),
        };
        assert!(bx.contains_point(Vec3::ZERO, Vec3::new(1.5, 2.5, 3.5)));
        assert!(!bx.contains_point(Vec3::ZERO, Vec3::new(2.5, 0.0, 0.0)));

        let cyl = ZoneVolumeShape::Cylinder {
            radius: 3.0,
            half_height: 4.0,
        };
        assert!(cyl.contains_point(Vec3::ZERO, Vec3::new(2.0, 3.0, 0.0)));
        assert!(!cyl.contains_point(Vec3::ZERO, Vec3::new(2.0, 5.0, 0.0)));
    }

    #[test]
    fn weather_zone_blend_and_serde() {
        let mut zone = WeatherZoneComponent::new("storm_valley", WeatherKind::Storm, 0.8)
            .with_volume(ZoneVolumeShape::Sphere { radius: 10.0 }, 10.0);
        zone.wind_direction = Vec3::new(3.0, 0.0, 4.0);
        zone.wind_speed = 10.0;
        zone.transition_rate = 2.0;

        assert!(!zone.is_active());
        let b = zone.update_blend(0.25, Vec3::ZERO, Vec3::ZERO);
        assert!((b - 0.5).abs() < 1e-5);
        assert!(zone.is_active());
        assert!((zone.effective_intensity() - 0.4).abs() < 1e-5);
        assert!((zone.effective_wind().length() - 5.0).abs() < 1e-5);

        zone.enabled = false;
        assert_eq!(zone.target_blend_at(Vec3::ZERO, Vec3::ZERO), 0.0);

        let json = serde_json::to_string(&zone).unwrap();
        let restored: WeatherZoneComponent = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, zone);
    }

    #[test]
    fn day_night_hook_phases_keyframes_and_serde() {
        let mut hook = DayNightHookComponent::new(
            "street_lamp",
            vec![TimeOfDayPhase::Dusk, TimeOfDayPhase::Night],
        );
        hook.keyframes = vec![
            DayNightKeyframe {
                hour: 20.0,
                intensity: 1.0,
                color: Vec3::new(1.0, 0.8, 0.5),
                ambient_scale: 0.2,
            },
            DayNightKeyframe {
                hour: 4.0,
                intensity: 0.0,
                color: Vec3::new(0.2, 0.3, 0.6),
                ambient_scale: 0.5,
            },
        ];

        assert_eq!(hook.update_time(12.0), None);
        assert!(!hook.is_currently_active());

        assert_eq!(hook.update_time(18.5), Some(TimeOfDayPhase::Dusk));
        assert!(hook.is_currently_active());
        assert!(hook.consume_phase_change());
        assert!(!hook.consume_phase_change());

        // Midnight is halfway between 20:00 and 04:00 (span = 8h).
        let (intensity, color) = hook.sample_intensity_and_color(0.0);
        assert!((intensity - 0.5).abs() < 1e-4);
        assert!((color.x - 0.6).abs() < 1e-4);

        let json = serde_json::to_string(&hook).unwrap();
        let restored: DayNightHookComponent = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, hook);
    }

    #[test]
    fn streaming_anchor_cells_radii_and_serde() {
        let mut anchor = StreamingAnchorComponent::new("player", 50.0, 32.0);
        anchor.dirty_move_threshold = 5.0;

        assert!(!anchor.update_position(Vec3::new(3.0, 0.0, 0.0)));
        assert!(anchor.update_position(Vec3::new(6.0, 0.0, 0.0)));

        let cell = anchor.world_to_cell(anchor.current_position);
        assert_eq!(cell, [0, 0, 0]);
        anchor.mark_cell_loaded(cell);
        anchor.mark_cell_loaded(cell);
        assert_eq!(anchor.loaded_cells.len(), 1);
        assert!(anchor.is_cell_loaded(cell));

        assert!(anchor.should_load(Vec3::new(40.0, 0.0, 0.0)));
        assert!(anchor.should_prefetch(Vec3::new(65.0, 0.0, 0.0)));
        assert!(anchor.should_unload(Vec3::new(100.0, 0.0, 0.0)));

        anchor.pin();
        assert!(!anchor.should_unload(Vec3::new(100.0, 0.0, 0.0)));
        anchor.unpin();

        let desired = anchor.desired_cells_xz();
        assert!(desired.contains(&[0, 0, 0]));

        anchor.mark_cell_unloaded(cell);
        assert!(!anchor.is_cell_loaded(cell));

        let json = serde_json::to_string(&anchor).unwrap();
        let restored: StreamingAnchorComponent = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, anchor);
    }

    #[test]
    fn save_anchor_cooldown_one_shot_and_serde() {
        let mut save = SaveAnchorComponent::new("campfire_01", "Ridge Campfire");
        save.cooldown_seconds = 10.0;
        save.interaction_radius = 4.0;
        save.respawn_offset = Vec3::new(0.0, 0.5, 2.0);
        save.add_tag("outdoor");
        save.add_tag("outdoor");
        assert_eq!(save.metadata_tags.len(), 1);
        assert!(save.has_tag("outdoor"));

        assert!(save.is_in_range(Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0)));
        assert!(save.try_trigger(12.5));
        assert!(!save.can_save());
        assert!(!save.try_trigger(15.0));

        save.tick(10.0);
        assert!(save.can_save());
        save.one_shot = true;
        assert!(!save.can_save());

        assert_eq!(
            save.respawn_position(Vec3::new(1.0, 2.0, 3.0)),
            Vec3::new(1.0, 2.5, 5.0)
        );

        save.reset();
        assert!(save.can_save());
        assert_eq!(save.save_count, 0);

        let json = serde_json::to_string(&save).unwrap();
        let restored: SaveAnchorComponent = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, save);
    }

    #[test]
    fn objective_marker_visibility_progress_and_serde() {
        let mut marker = ObjectiveMarkerComponent::new(
            "q_beacon",
            "Activate Beacon",
            ObjectiveMarkerIcon::Interact,
        );
        marker.max_visible_distance = 100.0;
        marker.fade_start_distance = 60.0;

        marker.update_viewer(Vec3::ZERO, Vec3::new(0.0, 2.0, 80.0), 0.5);
        assert!(marker.is_visible());
        assert!((marker.opacity_at_distance(80.0) - 0.5).abs() < 1e-5);
        assert!((marker.opacity_at_distance(120.0) - 0.0).abs() < 1e-5);

        marker.set_state(ObjectiveMarkerState::Tracked);
        assert!(marker.is_tracked());

        marker.advance_progress(0.4);
        assert!((marker.progress - 0.4).abs() < 1e-5);
        marker.advance_progress(0.8);
        assert_eq!(marker.state, ObjectiveMarkerState::Completed);
        assert!(marker.is_terminal());
        assert!(!marker.is_visible());

        let json = serde_json::to_string(&marker).unwrap();
        let restored: ObjectiveMarkerComponent = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, marker);
    }

    #[test]
    fn secret_area_discovery_reward_hint_and_serde() {
        let mut secret = SecretAreaComponent::new(
            "hidden_shrine",
            "Mossy Shrine",
            ZoneVolumeShape::Box {
                half_extents: Vec3::splat(2.0),
            },
        );
        secret.reward_id = "relic_moss".to_string();
        secret.hint_radius = 10.0;
        secret.reveal_speed = 4.0;

        assert!(secret.claim_reward().is_none());
        secret.update(0.1, Vec3::ZERO, Vec3::new(7.0, 0.0, 0.0));
        assert!((secret.hint_intensity - 0.5).abs() < 1e-5);

        assert!(!secret.check_discovery(Vec3::ZERO, Vec3::new(5.0, 0.0, 0.0), 10.0));
        assert!(secret.check_discovery(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), 20.0));
        assert!(!secret.check_discovery(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), 25.0));

        assert_eq!(secret.claim_reward(), Some("relic_moss"));
        assert!(secret.claim_reward().is_none());

        secret.update(0.5, Vec3::ZERO, Vec3::ZERO);
        assert!(secret.is_revealed());
        assert_eq!(secret.hint_intensity, 0.0);

        secret.reset();
        assert!(!secret.discovered);
        assert!(!secret.reward_claimed);
        assert_eq!(secret.reveal_fade, 0.0);

        let json = serde_json::to_string(&secret).unwrap();
        let restored: SecretAreaComponent = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, secret);
    }
}
