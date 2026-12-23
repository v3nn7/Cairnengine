//! In-game clock event scheduler for day/night cycles across multiple days.
//!
//! Tracks the current `(day, hour)` game clock, fires structured [`ClockEvent`]s
//! and registered callbacks when configured hours (dawn, noon, dusk, midnight,
//! or custom events) are crossed, and supports full `serde` state snapshots for
//! save/load persistence.

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;

/// Hours in a single in-game day.
pub const HOURS_PER_DAY: f64 = 24.0;

/// Default real-world seconds per in-game day (24 real minutes = 1 game day).
pub const DEFAULT_SECONDS_PER_DAY: f64 = 1440.0;

/// Wraps an arbitrary hour value into the canonical `[0.0, 24.0)` range.
#[inline]
pub fn normalize_hour(hour: f64) -> f64 {
    if !hour.is_finite() {
        return 0.0;
    }
    let wrapped = hour.rem_euclid(HOURS_PER_DAY);
    if wrapped >= HOURS_PER_DAY {
        0.0
    } else {
        wrapped
    }
}

/// Calendar time-of-day representation broken into hours, minutes, and seconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TimeOfDay {
    /// Hour in `0..=23`.
    pub hour: u8,
    /// Minute in `0..=59`.
    pub minute: u8,
    /// Second in `[0.0, 60.0)`.
    pub second: f32,
}

impl TimeOfDay {
    /// Midnight (`00:00:00`).
    pub const MIDNIGHT: Self = Self {
        hour: 0,
        minute: 0,
        second: 0.0,
    };

    /// Dawn (`06:00:00`).
    pub const DAWN: Self = Self {
        hour: 6,
        minute: 0,
        second: 0.0,
    };

    /// Noon (`12:00:00`).
    pub const NOON: Self = Self {
        hour: 12,
        minute: 0,
        second: 0.0,
    };

    /// Dusk (`18:00:00`).
    pub const DUSK: Self = Self {
        hour: 18,
        minute: 0,
        second: 0.0,
    };

    /// Constructs a [`TimeOfDay`] from fractional hours (wrapped to `[0.0, 24.0)`).
    pub fn from_hours(hours: f64) -> Self {
        let total_seconds = normalize_hour(hours) * 3600.0;
        let hour = ((total_seconds / 3600.0).floor() as u8) % 24;
        let rem_after_hour = total_seconds - f64::from(hour) * 3600.0;
        let minute = ((rem_after_hour / 60.0).floor() as u8).min(59);
        let second = (rem_after_hour - f64::from(minute) * 60.0).clamp(0.0, 59.999_999) as f32;
        Self {
            hour,
            minute,
            second,
        }
    }

    /// Constructs a [`TimeOfDay`] from hour, minute, and second components.
    pub fn from_hms(hour: u8, minute: u8, second: f32) -> Self {
        let total_hours = f64::from(hour) + f64::from(minute) / 60.0 + f64::from(second) / 3600.0;
        Self::from_hours(total_hours)
    }

    /// Returns this time as fractional hours in `[0.0, 24.0)`.
    pub fn as_hours(&self) -> f64 {
        normalize_hour(
            f64::from(self.hour) + f64::from(self.minute) / 60.0 + f64::from(self.second) / 3600.0,
        )
    }

    /// Returns this time normalized to `[0.0, 1.0)`.
    pub fn normalized(&self) -> f64 {
        self.as_hours() / HOURS_PER_DAY
    }
}

impl Default for TimeOfDay {
    fn default() -> Self {
        Self::MIDNIGHT
    }
}

impl fmt::Display for TimeOfDay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:02}:{:02}:{:02}",
            self.hour,
            self.minute,
            self.second.floor() as u32
        )
    }
}

/// Canonical phases of a day/night cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DayPhase {
    Dawn,
    Noon,
    Dusk,
    Midnight,
}

impl DayPhase {
    /// All four canonical phases in chronological order starting from midnight.
    pub const ALL: [Self; 4] = [Self::Midnight, Self::Dawn, Self::Noon, Self::Dusk];

    /// Converts this phase into its corresponding [`ClockEventKind`].
    pub fn to_event_kind(self) -> ClockEventKind {
        match self {
            Self::Dawn => ClockEventKind::Dawn,
            Self::Noon => ClockEventKind::Noon,
            Self::Dusk => ClockEventKind::Dusk,
            Self::Midnight => ClockEventKind::Midnight,
        }
    }

    /// Returns a human-readable lowercase name for this phase.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dawn => "dawn",
            Self::Noon => "noon",
            Self::Dusk => "dusk",
            Self::Midnight => "midnight",
        }
    }
}

/// Configurable hour thresholds for the four canonical day phases.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PhaseConfig {
    pub midnight_hour: f64,
    pub dawn_hour: f64,
    pub noon_hour: f64,
    pub dusk_hour: f64,
}

impl Default for PhaseConfig {
    fn default() -> Self {
        Self {
            midnight_hour: 0.0,
            dawn_hour: 6.0,
            noon_hour: 12.0,
            dusk_hour: 18.0,
        }
    }
}

impl PhaseConfig {
    /// Creates a new [`PhaseConfig`] with hours normalized into `[0.0, 24.0)`.
    pub fn new(midnight_hour: f64, dawn_hour: f64, noon_hour: f64, dusk_hour: f64) -> Self {
        Self {
            midnight_hour: normalize_hour(midnight_hour),
            dawn_hour: normalize_hour(dawn_hour),
            noon_hour: normalize_hour(noon_hour),
            dusk_hour: normalize_hour(dusk_hour),
        }
    }

    /// Returns the configured hour for the given [`DayPhase`].
    pub fn hour_for(&self, phase: DayPhase) -> f64 {
        match phase {
            DayPhase::Midnight => normalize_hour(self.midnight_hour),
            DayPhase::Dawn => normalize_hour(self.dawn_hour),
            DayPhase::Noon => normalize_hour(self.noon_hour),
            DayPhase::Dusk => normalize_hour(self.dusk_hour),
        }
    }

    /// Updates the configured hour for the given [`DayPhase`].
    pub fn set_hour(&mut self, phase: DayPhase, hour: f64) {
        let normalized = normalize_hour(hour);
        match phase {
            DayPhase::Midnight => self.midnight_hour = normalized,
            DayPhase::Dawn => self.dawn_hour = normalized,
            DayPhase::Noon => self.noon_hour = normalized,
            DayPhase::Dusk => self.dusk_hour = normalized,
        }
    }

    /// Determines the active [`DayPhase`] for the given fractional hour.
    ///
    /// Selects the phase whose configured hour was most recently passed
    /// (wrapping around midnight).
    pub fn phase_at(&self, hour: f64) -> DayPhase {
        let h = normalize_hour(hour);
        let mut best_phase = DayPhase::Midnight;
        let mut best_distance = f64::INFINITY;

        for phase in DayPhase::ALL {
            let phase_hour = self.hour_for(phase);
            let distance = (h - phase_hour).rem_euclid(HOURS_PER_DAY);
            if distance < best_distance {
                best_distance = distance;
                best_phase = phase;
            }
        }

        best_phase
    }

    /// World-space unit vector toward the sun (+X at dawn, +Y at noon).
    /// The orbit passes through all four configured hours. Coincident or out-of-order
    /// phases use a uniform 24-hour orbit anchored at dawn.
    pub fn sun_direction_at(&self, hour: f64) -> Vec3 {
        let dawn = self.hour_for(DayPhase::Dawn);
        let since_dawn = |hour| normalize_hour(hour - dawn);
        let elapsed = since_dawn(normalize_hour(hour));
        let anchors = [
            0.0,
            since_dawn(self.hour_for(DayPhase::Noon)),
            since_dawn(self.hour_for(DayPhase::Dusk)),
            since_dawn(self.hour_for(DayPhase::Midnight)),
            HOURS_PER_DAY,
        ];
        let mut quarter = elapsed / 6.0;
        if anchors.windows(2).all(|pair| pair[0] < pair[1]) {
            let i = anchors.partition_point(|&start| start <= elapsed) - 1;
            let span = anchors[i + 1] - anchors[i];
            let t = (elapsed - anchors[i]) / span;
            let longest = anchors.windows(2).map(|p| p[1] - p[0]).fold(0.0, f64::max);
            // A common angular speed at each boundary avoids a jerk when phase lengths differ.
            let smooth = t * t * (3.0 - 2.0 * t);
            quarter = i as f64 + smooth + (t - smooth) * (span / longest);
        }
        let (up, east) = (quarter * std::f64::consts::FRAC_PI_2).sin_cos();
        Vec3::new(east as f32, up as f32, 0.0)
    }

    /// Returns `true` if the four phase hours are strictly distinct.
    pub fn has_distinct_hours(&self) -> bool {
        let hours = [
            normalize_hour(self.midnight_hour),
            normalize_hour(self.dawn_hour),
            normalize_hour(self.noon_hour),
            normalize_hour(self.dusk_hour),
        ];
        for i in 0..hours.len() {
            for j in (i + 1)..hours.len() {
                if (hours[i] - hours[j]).abs() < 1e-6 {
                    return false;
                }
            }
        }
        true
    }
}

/// Unique identifier for a scheduled clock event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ScheduleId(pub u64);

/// Category of a scheduled clock event.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ClockEventKind {
    Dawn,
    Noon,
    Dusk,
    Midnight,
    Custom(String),
}

impl ClockEventKind {
    /// Returns the matching [`DayPhase`] if this is a canonical phase event.
    pub fn as_phase(&self) -> Option<DayPhase> {
        match self {
            Self::Dawn => Some(DayPhase::Dawn),
            Self::Noon => Some(DayPhase::Noon),
            Self::Dusk => Some(DayPhase::Dusk),
            Self::Midnight => Some(DayPhase::Midnight),
            Self::Custom(_) => None,
        }
    }
}

/// Recurrence policy for a scheduled clock event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScheduleRepeat {
    /// Fires every day at the configured hour.
    EveryDay,
    /// Fires on `start_day`, `start_day + interval`, `start_day + 2 * interval`, etc.
    ///
    /// An `interval` of `0` never fires.
    EveryNDays { interval: u64, start_day: u64 },
    /// Fires once on the specified day and is then disabled.
    OnceOnDay { day: u64 },
}

/// Serializable metadata describing a scheduled clock event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScheduledEventDef {
    pub id: ScheduleId,
    pub name: String,
    pub kind: ClockEventKind,
    /// Trigger hour in `[0.0, 24.0)`.
    pub hour: f64,
    pub repeat: ScheduleRepeat,
    pub enabled: bool,
    pub fire_count: u64,
}

/// Payload emitted when a scheduled clock event triggers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClockEvent {
    pub id: ScheduleId,
    pub name: String,
    pub kind: ClockEventKind,
    pub day: u64,
    pub scheduled_hour: f64,
    pub total_days_elapsed: f64,
}

/// Serializable snapshot of a [`DayNightScheduler`]'s state.
///
/// Callbacks are closures and are not serialized; re-register them after
/// calling [`DayNightScheduler::from_snapshot`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DayNightSnapshot {
    pub day: u64,
    pub hour: f64,
    pub seconds_per_game_day: f64,
    pub time_scale: f64,
    pub paused: bool,
    pub phase_config: PhaseConfig,
    pub events: Vec<ScheduledEventDef>,
    pub next_id: u64,
}

// The decimal fields remain readable by older snapshot consumers. The optional
// bit patterns avoid a possible one-ULP shift when a JSON parser reads them.
#[derive(Serialize, Deserialize)]
struct JsonClockSave {
    #[serde(flatten)]
    state: DayNightSnapshot,
    #[serde(default)]
    clock_bits_v1: Option<Vec<u64>>,
}

impl DayNightSnapshot {
    fn clock_values_v1(&mut self) -> impl Iterator<Item = &mut f64> {
        [
            &mut self.hour,
            &mut self.seconds_per_game_day,
            &mut self.time_scale,
            &mut self.phase_config.midnight_hour,
            &mut self.phase_config.dawn_hour,
            &mut self.phase_config.noon_hour,
            &mut self.phase_config.dusk_hour,
        ]
        .into_iter()
        .chain(self.events.iter_mut().map(|event| &mut event.hour))
    }
}

type ClockCallback = Box<dyn FnMut(&ClockEvent) + Send>;

/// In-game clock event scheduler firing events and callbacks across multi-day cycles.
///
/// Events are evaluated over the half-open interval `(previous_time, current_time]`
/// so that landing exactly on a scheduled hour fires it once and subsequent
/// advances past that hour never double-fire.
pub struct DayNightScheduler {
    day: u64,
    hour: f64,
    seconds_per_game_day: f64,
    time_scale: f64,
    paused: bool,
    phase_config: PhaseConfig,
    events: Vec<ScheduledEventDef>,
    callbacks: HashMap<ScheduleId, Vec<ClockCallback>>,
    global_callbacks: Vec<ClockCallback>,
    next_id: u64,
}

impl Default for DayNightScheduler {
    fn default() -> Self {
        Self::new(0, 0.0)
    }
}

impl fmt::Debug for DayNightScheduler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DayNightScheduler")
            .field("day", &self.day)
            .field("hour", &self.hour)
            .field("seconds_per_game_day", &self.seconds_per_game_day)
            .field("time_scale", &self.time_scale)
            .field("paused", &self.paused)
            .field("phase_config", &self.phase_config)
            .field("events", &self.events)
            .field("callback_groups", &self.callbacks.len())
            .field("global_callbacks", &self.global_callbacks.len())
            .field("next_id", &self.next_id)
            .finish()
    }
}

impl DayNightScheduler {
    /// Creates a new scheduler starting at the given day and hour.
    pub fn new(start_day: u64, start_hour: f64) -> Self {
        Self {
            day: start_day,
            hour: normalize_hour(start_hour),
            seconds_per_game_day: DEFAULT_SECONDS_PER_DAY,
            time_scale: 1.0,
            paused: false,
            phase_config: PhaseConfig::default(),
            events: Vec::new(),
            callbacks: HashMap::new(),
            global_callbacks: Vec::new(),
            next_id: 1,
        }
    }

    /// Builder helper to configure real-world seconds per in-game day.
    pub fn with_seconds_per_day(mut self, seconds: f64) -> Self {
        self.set_seconds_per_day(seconds);
        self
    }

    /// Builder helper to configure the canonical phase hours.
    pub fn with_phase_config(mut self, config: PhaseConfig) -> Self {
        self.set_phase_config(config);
        self
    }

    /// Registers daily events for all four canonical phases (midnight, dawn, noon, dusk).
    pub fn register_default_phases(&mut self) -> [ScheduleId; 4] {
        [
            self.schedule_phase(DayPhase::Midnight, ScheduleRepeat::EveryDay),
            self.schedule_phase(DayPhase::Dawn, ScheduleRepeat::EveryDay),
            self.schedule_phase(DayPhase::Noon, ScheduleRepeat::EveryDay),
            self.schedule_phase(DayPhase::Dusk, ScheduleRepeat::EveryDay),
        ]
    }

    /// Schedules a clock event without a callback.
    pub fn schedule(
        &mut self,
        name: impl Into<String>,
        kind: ClockEventKind,
        hour: f64,
        repeat: ScheduleRepeat,
    ) -> ScheduleId {
        let id = ScheduleId(self.next_id);
        self.next_id += 1;
        self.events.push(ScheduledEventDef {
            id,
            name: name.into(),
            kind,
            hour: normalize_hour(hour),
            repeat,
            enabled: true,
            fire_count: 0,
        });
        id
    }

    /// Schedules a clock event and attaches a callback to invoke when it fires.
    pub fn schedule_with_callback(
        &mut self,
        name: impl Into<String>,
        kind: ClockEventKind,
        hour: f64,
        repeat: ScheduleRepeat,
        callback: impl FnMut(&ClockEvent) + Send + 'static,
    ) -> ScheduleId {
        let id = self.schedule(name, kind, hour, repeat);
        self.on_event(id, callback);
        id
    }

    /// Schedules one of the canonical [`DayPhase`] events using the current [`PhaseConfig`].
    pub fn schedule_phase(&mut self, phase: DayPhase, repeat: ScheduleRepeat) -> ScheduleId {
        let hour = self.phase_config.hour_for(phase);
        self.schedule(phase.as_str(), phase.to_event_kind(), hour, repeat)
    }

    /// Attaches a callback to an existing scheduled event.
    ///
    /// Returns `false` if no event with `id` exists.
    pub fn on_event(
        &mut self,
        id: ScheduleId,
        callback: impl FnMut(&ClockEvent) + Send + 'static,
    ) -> bool {
        if !self.events.iter().any(|e| e.id == id) {
            return false;
        }
        self.callbacks
            .entry(id)
            .or_default()
            .push(Box::new(callback));
        true
    }

    /// Registers a global callback invoked for every fired [`ClockEvent`].
    pub fn on_any_event(&mut self, callback: impl FnMut(&ClockEvent) + Send + 'static) {
        self.global_callbacks.push(Box::new(callback));
    }

    /// Removes a scheduled event and its attached callbacks.
    ///
    /// Returns `true` if the event existed and was removed.
    pub fn unschedule(&mut self, id: ScheduleId) -> bool {
        let before = self.events.len();
        self.events.retain(|e| e.id != id);
        self.callbacks.remove(&id);
        self.events.len() != before
    }

    /// Enables or disables a scheduled event without removing it.
    ///
    /// Returns `false` if no event with `id` exists.
    pub fn set_enabled(&mut self, id: ScheduleId, enabled: bool) -> bool {
        if let Some(def) = self.events.iter_mut().find(|e| e.id == id) {
            def.enabled = enabled;
            true
        } else {
            false
        }
    }

    /// Updates the [`PhaseConfig`] and synchronizes the trigger hours of any
    /// already-scheduled canonical phase events (`Dawn`, `Noon`, `Dusk`, `Midnight`).
    pub fn set_phase_config(&mut self, config: PhaseConfig) {
        let normalized = PhaseConfig::new(
            config.midnight_hour,
            config.dawn_hour,
            config.noon_hour,
            config.dusk_hour,
        );
        self.phase_config = normalized;
        for def in &mut self.events {
            if let Some(phase) = def.kind.as_phase() {
                def.hour = normalized.hour_for(phase);
            }
        }
    }

    /// Sets the clock directly without firing any events.
    pub fn set_time(&mut self, day: u64, hour: f64) {
        self.day = day;
        self.hour = normalize_hour(hour);
    }

    /// Sets the clock speed multiplier (clamped to `>= 0.0`).
    pub fn set_time_scale(&mut self, scale: f64) {
        if scale.is_finite() {
            self.time_scale = scale.max(0.0);
        }
    }

    /// Sets the number of real-world seconds per in-game day (must be finite and `> 0.0`).
    pub fn set_seconds_per_day(&mut self, seconds: f64) {
        if seconds.is_finite() && seconds > 0.0 {
            self.seconds_per_game_day = seconds;
        }
    }

    /// Pauses or resumes clock advancement in [`Self::advance`].
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn time_scale(&self) -> f64 {
        self.time_scale
    }

    pub fn seconds_per_day(&self) -> f64 {
        self.seconds_per_game_day
    }

    pub fn day(&self) -> u64 {
        self.day
    }

    pub fn hour(&self) -> f64 {
        self.hour
    }

    pub fn time_of_day(&self) -> TimeOfDay {
        TimeOfDay::from_hours(self.hour)
    }

    /// Returns the current time of day normalized to `[0.0, 1.0)`.
    pub fn normalized_time(&self) -> f64 {
        self.hour / HOURS_PER_DAY
    }

    /// Returns the canonical [`DayPhase`] active at the current clock time.
    pub fn current_phase(&self) -> DayPhase {
        self.phase_config.phase_at(self.hour)
    }

    /// Returns the direction toward the sun for the current game clock (+Y up).
    pub fn sun_direction(&self) -> Vec3 {
        self.phase_config.sun_direction_at(self.hour)
    }

    /// Returns total elapsed in-game hours since day 0, hour 0.
    pub fn total_hours_elapsed(&self) -> f64 {
        self.day as f64 * HOURS_PER_DAY + self.hour
    }

    pub fn phase_config(&self) -> &PhaseConfig {
        &self.phase_config
    }

    pub fn scheduled_events(&self) -> &[ScheduledEventDef] {
        &self.events
    }

    pub fn get_event(&self, id: ScheduleId) -> Option<&ScheduledEventDef> {
        self.events.iter().find(|e| e.id == id)
    }

    pub fn event_count(&self) -> usize {
        self.events.len()
    }

    /// Advances the clock by `delta_seconds` of real time, scaled by `time_scale`
    /// and `seconds_per_game_day`.
    ///
    /// Does nothing when paused or when `delta_seconds <= 0.0` or non-finite.
    pub fn advance(&mut self, delta_seconds: f64) -> Vec<ClockEvent> {
        if self.paused
            || !delta_seconds.is_finite()
            || delta_seconds <= 0.0
            || self.time_scale == 0.0
        {
            return Vec::new();
        }
        let delta_hours =
            (delta_seconds * self.time_scale / self.seconds_per_game_day) * HOURS_PER_DAY;
        self.advance_hours(delta_hours)
    }

    /// Advances the clock directly by `delta_hours` of in-game time and returns
    /// all triggered [`ClockEvent`]s in strict chronological order.
    ///
    /// Also invokes all matching per-event and global callbacks in the same order.
    pub fn advance_hours(&mut self, delta_hours: f64) -> Vec<ClockEvent> {
        if !delta_hours.is_finite() || delta_hours <= 0.0 {
            return Vec::new();
        }

        let raw_end_hour = self.hour + delta_hours;
        let whole_days = (raw_end_hour / HOURS_PER_DAY).floor();
        let Some(mut end_day) = self.day.checked_add(whole_days as u64) else {
            return self.advance_until(u64::MAX, f64::from_bits(HOURS_PER_DAY.to_bits() - 1));
        };
        let mut end_hour = raw_end_hour - whole_days * HOURS_PER_DAY;
        if end_hour >= HOURS_PER_DAY {
            end_day = end_day.saturating_add(1);
            end_hour = 0.0;
        } else if end_hour < 0.0 {
            end_hour = 0.0;
        }

        self.advance_until(end_day, end_hour)
    }

    /// Skips to the next occurrence of a phase, dispatching all events along the way.
    /// Like `advance_hours`, this explicit skip also works while paused. Starting
    /// on the phase itself targets tomorrow. At the day limit tomorrow is unavailable.
    pub fn advance_to_phase(&mut self, phase: DayPhase) -> Vec<ClockEvent> {
        let hour = self.phase_config.hour_for(phase);
        let day = if hour > self.hour {
            self.day
        } else if let Some(tomorrow) = self.day.checked_add(1) {
            tomorrow
        } else {
            return Vec::new();
        };
        self.advance_until(day, hour)
    }

    fn advance_until(&mut self, end_day: u64, end_hour: f64) -> Vec<ClockEvent> {
        let start_day = self.day;
        let start_hour = self.hour;
        self.day = end_day;
        self.hour = end_hour;

        let mut fired: Vec<ClockEvent> = Vec::new();

        for def in &mut self.events {
            if !def.enabled {
                continue;
            }

            let h = def.hour;
            let first_day = if h > start_hour {
                start_day
            } else if let Some(tomorrow) = start_day.checked_add(1) {
                tomorrow
            } else {
                continue;
            };

            let last_day = if h <= end_hour {
                end_day
            } else if end_day > 0 {
                end_day - 1
            } else {
                continue;
            };

            if first_day > last_day {
                continue;
            }

            match def.repeat {
                ScheduleRepeat::EveryDay => {
                    for day in first_day..=last_day {
                        def.fire_count += 1;
                        fired.push(ClockEvent {
                            id: def.id,
                            name: def.name.clone(),
                            kind: def.kind.clone(),
                            day,
                            scheduled_hour: h,
                            total_days_elapsed: day as f64 + h / HOURS_PER_DAY,
                        });
                    }
                }
                ScheduleRepeat::EveryNDays {
                    interval,
                    start_day: repeat_start,
                } => {
                    if interval == 0 {
                        continue;
                    }
                    let effective_first = first_day.max(repeat_start);
                    if effective_first > last_day {
                        continue;
                    }
                    let offset = (effective_first - repeat_start) % interval;
                    let mut day = if offset == 0 {
                        effective_first
                    } else {
                        match effective_first.checked_add(interval - offset) {
                            Some(d) => d,
                            None => continue,
                        }
                    };
                    while day <= last_day {
                        def.fire_count += 1;
                        fired.push(ClockEvent {
                            id: def.id,
                            name: def.name.clone(),
                            kind: def.kind.clone(),
                            day,
                            scheduled_hour: h,
                            total_days_elapsed: day as f64 + h / HOURS_PER_DAY,
                        });
                        match day.checked_add(interval) {
                            Some(next) => day = next,
                            None => break,
                        }
                    }
                }
                ScheduleRepeat::OnceOnDay { day: target_day } => {
                    if target_day >= first_day && target_day <= last_day {
                        def.fire_count += 1;
                        def.enabled = false;
                        fired.push(ClockEvent {
                            id: def.id,
                            name: def.name.clone(),
                            kind: def.kind.clone(),
                            day: target_day,
                            scheduled_hour: h,
                            total_days_elapsed: target_day as f64 + h / HOURS_PER_DAY,
                        });
                    }
                }
            }
        }

        fired.sort_by(|a, b| {
            a.day
                .cmp(&b.day)
                .then_with(|| a.scheduled_hour.total_cmp(&b.scheduled_hour))
                .then_with(|| a.id.cmp(&b.id))
        });

        for event in &fired {
            if let Some(cbs) = self.callbacks.get_mut(&event.id) {
                for cb in cbs.iter_mut() {
                    cb(event);
                }
            }
            for cb in &mut self.global_callbacks {
                cb(event);
            }
        }

        fired
    }

    /// Captures a serializable snapshot of the scheduler's current state.
    pub fn snapshot(&self) -> DayNightSnapshot {
        DayNightSnapshot {
            day: self.day,
            hour: self.hour,
            seconds_per_game_day: self.seconds_per_game_day,
            time_scale: self.time_scale,
            paused: self.paused,
            phase_config: self.phase_config,
            events: self.events.clone(),
            next_id: self.next_id,
        }
    }

    /// Saves the clock and schedules as JSON, preserving exact floating-point values for replay.
    pub fn save_json(&self) -> serde_json::Result<String> {
        let mut state = self.snapshot();
        let bits = state
            .clock_values_v1()
            .map(|value| value.to_bits())
            .collect();
        serde_json::to_string(&JsonClockSave {
            state,
            clock_bits_v1: Some(bits),
        })
    }

    /// Loads a JSON save or a legacy decimal snapshot. Reattach callbacks using their schedule IDs.
    pub fn load_json(json: &str) -> serde_json::Result<Self> {
        use serde::de::Error;
        let JsonClockSave {
            mut state,
            clock_bits_v1,
        } = serde_json::from_str(json)?;
        if let Some(bits) = clock_bits_v1 {
            if bits.len() != state.clock_values_v1().count() {
                return Err(serde_json::Error::custom(
                    "invalid number of clock bit patterns",
                ));
            }
            for (value, bits) in state.clock_values_v1().zip(bits) {
                *value = f64::from_bits(bits);
                if !value.is_finite() {
                    return Err(serde_json::Error::custom("non-finite saved clock value"));
                }
            }
        }
        Ok(Self::from_snapshot(state))
    }

    /// Restores a scheduler from a [`DayNightSnapshot`] (callbacks must be re-attached).
    pub fn from_snapshot(snapshot: DayNightSnapshot) -> Self {
        let mut events = snapshot.events;
        let max_existing = events.iter().map(|e| e.id.0).max().unwrap_or(0);
        for def in &mut events {
            def.hour = normalize_hour(def.hour);
        }
        Self {
            day: snapshot.day,
            hour: normalize_hour(snapshot.hour),
            seconds_per_game_day: if snapshot.seconds_per_game_day.is_finite()
                && snapshot.seconds_per_game_day > 0.0
            {
                snapshot.seconds_per_game_day
            } else {
                DEFAULT_SECONDS_PER_DAY
            },
            time_scale: if snapshot.time_scale.is_finite() {
                snapshot.time_scale.max(0.0)
            } else {
                1.0
            },
            paused: snapshot.paused,
            phase_config: PhaseConfig::new(
                snapshot.phase_config.midnight_hour,
                snapshot.phase_config.dawn_hour,
                snapshot.phase_config.noon_hour,
                snapshot.phase_config.dusk_hour,
            ),
            events,
            callbacks: HashMap::new(),
            global_callbacks: Vec::new(),
            next_id: snapshot.next_id.max(max_existing.saturating_add(1)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn sun_follows_configured_phases_continuously_across_midnight() {
        let config = PhaseConfig::new(3.5, 9.0, 16.25, 23.0);
        let mut clock = DayNightScheduler::new(0, 0.0).with_phase_config(config);
        for (phase, expected) in [
            (DayPhase::Dawn, Vec3::X),
            (DayPhase::Noon, Vec3::Y),
            (DayPhase::Dusk, -Vec3::X),
            (DayPhase::Midnight, -Vec3::Y),
        ] {
            let hour = config.hour_for(phase);
            clock.set_time(0, hour);
            assert!(clock.sun_direction().distance(expected) < 1e-6);
            assert!(config.sun_direction_at(hour - 1e-5).distance(expected) < 1e-4);
            assert!(config.sun_direction_at(hour + 1e-5).distance(expected) < 1e-4);
        }
        assert!(
            config
                .sun_direction_at(23.99999)
                .distance(config.sun_direction_at(0.0))
                < 1e-4
        );
        for i in 0..96 {
            let direction = config.sun_direction_at(f64::from(i) / 4.0);
            assert!((direction.length() - 1.0).abs() < 1e-6);
        }
        let colliding = PhaseConfig::new(0.0, 5.0, 5.0, 18.0);
        assert!(colliding.sun_direction_at(11.0).distance(Vec3::Y) < 1e-6);
    }

    #[test]
    fn skipping_to_phase_uses_exact_hour_and_dispatches_crossed_events_once() {
        let config = PhaseConfig::new(0.0, 6.123456789012345, 12.0, 18.0);
        let mut clock = DayNightScheduler::new(3, 23.0).with_phase_config(config);
        clock.set_paused(true);
        let [midnight, dawn, noon, dusk] = clock.register_default_phases();
        let bell = clock.schedule(
            "bell",
            ClockEventKind::Custom("bell".into()),
            config.dawn_hour,
            ScheduleRepeat::OnceOnDay { day: 4 },
        );
        let events = clock.advance_to_phase(DayPhase::Dawn);
        assert_eq!(
            events.iter().map(|e| e.id).collect::<Vec<_>>(),
            [midnight, dawn, bell]
        );
        assert!(events.iter().all(|e| e.day == 4));
        assert_eq!(clock.hour().to_bits(), config.dawn_hour.to_bits());
        let events = clock.advance_to_phase(DayPhase::Dawn);
        assert_eq!(
            events.iter().map(|e| e.id).collect::<Vec<_>>(),
            [noon, dusk, midnight, dawn]
        );
        assert_eq!(clock.day(), 5);
        assert!(clock.is_paused());
    }

    #[test]
    fn json_resume_replays_fractional_boundaries_and_one_shots() {
        let day = (1_u64 << 54) + 1;
        let threshold = 7.123456789012345_f64;
        let before = f64::from_bits(threshold.to_bits() - 1);
        let mut clock = DayNightScheduler::new(day, 0.0).with_seconds_per_day(713.0987654321);
        clock.set_phase_config(PhaseConfig::new(0.0, threshold, 12.0, 18.0));
        clock.set_time_scale(1.23456789012345);
        let [_, dawn, _, _] = clock.register_default_phases();
        let spent = clock.schedule(
            "early",
            ClockEventKind::Custom("early".into()),
            1.0,
            ScheduleRepeat::OnceOnDay { day },
        );
        let bell = clock.schedule(
            "bell",
            ClockEventKind::Custom("bell".into()),
            threshold,
            ScheduleRepeat::OnceOnDay { day },
        );
        clock.advance_hours(before);
        assert!(!clock.get_event(spent).unwrap().enabled);

        let save = clock.save_json().unwrap();
        let mut resumed = DayNightScheduler::load_json(&save).unwrap();
        assert_eq!(resumed.save_json().unwrap(), save);
        let step = threshold - before;
        let events = clock.advance_hours(step);
        assert_eq!(
            events.iter().map(|event| event.id).collect::<Vec<_>>(),
            [dawn, bell]
        );
        assert_eq!(resumed.advance_hours(step), events);
        for seconds in [0.125, 60.0, 1720.25] {
            assert_eq!(resumed.advance(seconds), clock.advance(seconds));
            assert_eq!(resumed.save_json().unwrap(), clock.save_json().unwrap());
            assert_eq!(resumed.sun_direction(), clock.sun_direction());
        }
        let legacy = serde_json::to_string(&DayNightScheduler::new(2, 6.0).snapshot()).unwrap();
        let old = DayNightScheduler::load_json(&legacy).unwrap();
        assert_eq!((old.day(), old.hour()), (2, 6.0));
    }

    #[test]
    fn normalize_hour_wraps_positive_and_negative() {
        assert!((normalize_hour(0.0) - 0.0).abs() < 1e-12);
        assert!((normalize_hour(24.0) - 0.0).abs() < 1e-12);
        assert!((normalize_hour(25.5) - 1.5).abs() < 1e-12);
        assert!((normalize_hour(-1.0) - 23.0).abs() < 1e-12);
        assert!((normalize_hour(-25.0) - 23.0).abs() < 1e-12);
        assert_eq!(normalize_hour(f64::NAN), 0.0);
        assert_eq!(normalize_hour(f64::INFINITY), 0.0);
    }

    #[test]
    fn time_of_day_conversion_and_display() {
        let t = TimeOfDay::from_hours(18.5);
        assert_eq!(t.hour, 18);
        assert_eq!(t.minute, 30);
        assert!(t.second < 1e-3);
        assert_eq!(t.to_string(), "18:30:00");
        assert!((t.normalized() - (18.5 / 24.0)).abs() < 1e-6);

        let t2 = TimeOfDay::from_hms(6, 15, 42.0);
        assert_eq!(t2.hour, 6);
        assert_eq!(t2.minute, 15);
        assert!((t2.second - 42.0).abs() < 1e-2);
        assert_eq!(t2.to_string(), "06:15:42");
    }

    #[test]
    fn phase_config_lookup_and_distinctness() {
        let cfg = PhaseConfig::default();
        assert!(cfg.has_distinct_hours());
        assert_eq!(cfg.phase_at(0.0), DayPhase::Midnight);
        assert_eq!(cfg.phase_at(5.9), DayPhase::Midnight);
        assert_eq!(cfg.phase_at(6.0), DayPhase::Dawn);
        assert_eq!(cfg.phase_at(11.9), DayPhase::Dawn);
        assert_eq!(cfg.phase_at(12.0), DayPhase::Noon);
        assert_eq!(cfg.phase_at(17.9), DayPhase::Noon);
        assert_eq!(cfg.phase_at(18.0), DayPhase::Dusk);
        assert_eq!(cfg.phase_at(23.9), DayPhase::Dusk);

        let colliding = PhaseConfig::new(0.0, 6.0, 6.0, 18.0);
        assert!(!colliding.has_distinct_hours());
    }

    #[test]
    fn single_day_default_phases_fire_in_order() {
        let mut sched = DayNightScheduler::new(0, 0.0);
        sched.register_default_phases();

        let events = sched.advance_hours(24.0);
        let summary: Vec<(u64, ClockEventKind)> =
            events.into_iter().map(|e| (e.day, e.kind)).collect();
        assert_eq!(
            summary,
            vec![
                (0, ClockEventKind::Dawn),
                (0, ClockEventKind::Noon),
                (0, ClockEventKind::Dusk),
                (1, ClockEventKind::Midnight),
            ]
        );
        assert_eq!(sched.day(), 1);
        assert!((sched.hour() - 0.0).abs() < 1e-9);
    }

    #[test]
    fn multi_day_jump_fires_all_crossed_events_chronologically() {
        let mut sched = DayNightScheduler::new(0, 0.0);
        sched.register_default_phases();

        // Advance 2.5 days = 60 hours -> ends at day 2, hour 12.0
        let events = sched.advance_hours(60.0);
        let summary: Vec<(u64, ClockEventKind)> =
            events.into_iter().map(|e| (e.day, e.kind)).collect();
        assert_eq!(
            summary,
            vec![
                (0, ClockEventKind::Dawn),
                (0, ClockEventKind::Noon),
                (0, ClockEventKind::Dusk),
                (1, ClockEventKind::Midnight),
                (1, ClockEventKind::Dawn),
                (1, ClockEventKind::Noon),
                (1, ClockEventKind::Dusk),
                (2, ClockEventKind::Midnight),
                (2, ClockEventKind::Dawn),
                (2, ClockEventKind::Noon),
            ]
        );
        assert_eq!(sched.day(), 2);
        assert!((sched.hour() - 12.0).abs() < 1e-9);
    }

    #[test]
    fn exact_boundary_does_not_double_fire() {
        let mut sched = DayNightScheduler::new(0, 5.5);
        sched.register_default_phases();

        let e1 = sched.advance_hours(0.5); // lands exactly on 6.0
        assert_eq!(e1.len(), 1);
        assert_eq!(e1[0].kind, ClockEventKind::Dawn);

        let e2 = sched.advance_hours(0.5); // moves to 6.5
        assert!(e2.is_empty());

        let e3 = sched.advance_hours(0.0);
        assert!(e3.is_empty());
    }

    #[test]
    fn once_on_day_fires_once_and_disables() {
        let mut sched = DayNightScheduler::new(0, 0.0);
        let id = sched.schedule(
            "festival",
            ClockEventKind::Custom("festival".into()),
            15.0,
            ScheduleRepeat::OnceOnDay { day: 2 },
        );

        let e1 = sched.advance_hours(24.0 * 4.0);
        assert_eq!(e1.len(), 1);
        assert_eq!(e1[0].id, id);
        assert_eq!(e1[0].day, 2);
        assert!((e1[0].scheduled_hour - 15.0).abs() < 1e-9);

        let def = sched.get_event(id).unwrap();
        assert!(!def.enabled);
        assert_eq!(def.fire_count, 1);

        let e2 = sched.advance_hours(24.0 * 3.0);
        assert!(e2.is_empty());
    }

    #[test]
    fn every_n_days_respects_start_day_and_interval() {
        let mut sched = DayNightScheduler::new(0, 0.0);
        let id = sched.schedule(
            "market",
            ClockEventKind::Custom("market".into()),
            9.0,
            ScheduleRepeat::EveryNDays {
                interval: 3,
                start_day: 2,
            },
        );

        // Advance through day 10, hour 0.0
        let events = sched.advance_hours(24.0 * 10.0);
        let days: Vec<u64> = events.iter().map(|e| e.day).collect();
        assert_eq!(days, vec![2, 5, 8]);
        assert_eq!(sched.get_event(id).unwrap().fire_count, 3);
    }

    #[test]
    fn every_n_days_zero_interval_never_fires() {
        let mut sched = DayNightScheduler::new(0, 0.0);
        sched.schedule(
            "disabled_repeat",
            ClockEventKind::Custom("noop".into()),
            12.0,
            ScheduleRepeat::EveryNDays {
                interval: 0,
                start_day: 0,
            },
        );
        assert!(sched.advance_hours(24.0 * 5.0).is_empty());
    }

    #[test]
    fn callbacks_and_global_callback_fire_in_order() {
        let log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let mut sched = DayNightScheduler::new(0, 0.0);

        let log_dawn = Arc::clone(&log);
        sched.schedule_with_callback(
            "dawn",
            ClockEventKind::Dawn,
            6.0,
            ScheduleRepeat::EveryDay,
            move |e| {
                log_dawn.lock().unwrap().push(format!("cb:dawn:{}", e.day));
            },
        );

        let log_global = Arc::clone(&log);
        sched.on_any_event(move |e| {
            log_global
                .lock()
                .unwrap()
                .push(format!("global:{}:{}", e.name, e.day));
        });

        sched.advance_hours(36.0);
        assert_eq!(
            *log.lock().unwrap(),
            vec!["cb:dawn:0", "global:dawn:0", "cb:dawn:1", "global:dawn:1",]
        );
    }

    #[test]
    fn real_time_advance_respects_pause_and_time_scale() {
        let mut sched = DayNightScheduler::new(0, 0.0).with_seconds_per_day(24.0);
        sched.register_default_phases();

        // 1 real second = 1 game hour at scale 1.0
        sched.set_paused(true);
        assert!(sched.advance(12.0).is_empty());
        assert!((sched.hour() - 0.0).abs() < 1e-9);

        sched.set_paused(false);
        sched.set_time_scale(2.0);
        // 4 real seconds * 2.0 = 8 game hours -> crosses dawn (6.0)
        let events = sched.advance(4.0);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, ClockEventKind::Dawn);
        assert!((sched.hour() - 8.0).abs() < 1e-9);
    }

    #[test]
    fn unschedule_and_disable_control_firing() {
        let mut sched = DayNightScheduler::new(0, 0.0);
        let [midnight, dawn, noon, dusk] = sched.register_default_phases();

        assert!(sched.set_enabled(noon, false));
        assert!(sched.unschedule(dusk));
        assert!(!sched.unschedule(dusk));
        assert!(!sched.on_event(dusk, |_| {}));

        let events = sched.advance_hours(24.0);
        let ids: Vec<ScheduleId> = events.iter().map(|e| e.id).collect();
        assert_eq!(ids, vec![dawn, midnight]);
        assert_eq!(sched.event_count(), 3);
    }

    #[test]
    fn set_phase_config_updates_existing_phase_events() {
        let mut sched = DayNightScheduler::new(0, 0.0);
        sched.register_default_phases();

        sched.set_phase_config(PhaseConfig::new(0.0, 5.0, 13.0, 20.0));
        let events = sched.advance_hours(24.0);
        let hours: Vec<(ClockEventKind, f64)> = events
            .into_iter()
            .map(|e| (e.kind, e.scheduled_hour))
            .collect();
        assert_eq!(
            hours,
            vec![
                (ClockEventKind::Dawn, 5.0),
                (ClockEventKind::Noon, 13.0),
                (ClockEventKind::Dusk, 20.0),
                (ClockEventKind::Midnight, 0.0),
            ]
        );
    }

    #[test]
    fn snapshot_round_trip_via_serde_json() {
        let mut sched = DayNightScheduler::new(3, 10.5).with_seconds_per_day(600.0);
        sched.set_time_scale(4.0);
        sched.set_paused(true);
        sched.register_default_phases();
        sched.schedule(
            "bell",
            ClockEventKind::Custom("bell".into()),
            16.25,
            ScheduleRepeat::EveryNDays {
                interval: 2,
                start_day: 3,
            },
        );

        let snap = sched.snapshot();
        let json = serde_json::to_string(&snap).expect("serialize snapshot");
        let restored_snap: DayNightSnapshot =
            serde_json::from_str(&json).expect("deserialize snapshot");
        let mut restored = DayNightScheduler::from_snapshot(restored_snap);

        assert_eq!(restored.day(), 3);
        assert!((restored.hour() - 10.5).abs() < 1e-9);
        assert!((restored.seconds_per_day() - 600.0).abs() < 1e-9);
        assert!((restored.time_scale() - 4.0).abs() < 1e-9);
        assert!(restored.is_paused());
        assert_eq!(restored.event_count(), 5);

        // Next scheduled ID does not collide with restored IDs.
        let new_id = restored.schedule(
            "extra",
            ClockEventKind::Custom("extra".into()),
            22.0,
            ScheduleRepeat::EveryDay,
        );
        assert_eq!(new_id.0, 6);

        let events = restored.advance_hours(12.0); // 10.5 -> 22.5 on day 3
        let names: Vec<String> = events.into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec!["noon", "bell", "dusk", "extra"]);
    }

    #[test]
    fn set_time_jumps_without_firing_events() {
        let mut sched = DayNightScheduler::new(0, 0.0);
        sched.register_default_phases();
        sched.set_time(5, 19.0);
        assert_eq!(sched.day(), 5);
        assert!((sched.hour() - 19.0).abs() < 1e-9);
        assert_eq!(sched.current_phase(), DayPhase::Dusk);
        assert!((sched.total_hours_elapsed() - 139.0).abs() < 1e-9);

        let events = sched.advance_hours(6.0); // crosses midnight to day 6, hour 1.0
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, ClockEventKind::Midnight);
        assert_eq!(events[0].day, 6);
    }
}
