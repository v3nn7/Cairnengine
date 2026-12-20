//! Pure-Rust dope-sheet timeline view-model for editor animation authoring.
//!
//! Provides track and keyframe management (insert, move, delete), stepped/linear/cubic
//! Hermite interpolation, playhead scrubbing, playback advancement with loop range
//! wrapping, snap-to-frame quantization, selection, and viewport coordinate mapping.
//! Completely independent of any UI toolkit.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;

use serde::{Deserialize, Serialize};

/// Unique identifier for a timeline track.
pub type TrackId = u64;

/// Unique identifier for a keyframe within a timeline.
pub type KeyframeId = u64;

/// Epsilon used when comparing keyframe timestamps for equality.
const TIME_EPSILON: f64 = 1e-6;

/// Default frame rate used when initializing a timeline or snap configuration.
pub const DEFAULT_FPS: f64 = 60.0;

/// Interpolation curve used between a keyframe and the next keyframe on a track.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InterpolationMode {
    /// Holds the previous keyframe's value until the next keyframe is reached.
    Step,
    /// Linearly interpolates between adjacent keyframes.
    #[default]
    Linear,
    /// Cubic Hermite interpolation using adjacent keyframe tangents.
    Cubic,
}

/// Incoming and outgoing slopes (`dy / dt`) for cubic Hermite interpolation.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CubicTangents {
    /// Slope entering the keyframe from the left.
    pub in_tangent: f64,
    /// Slope leaving the keyframe to the right.
    pub out_tangent: f64,
}

impl CubicTangents {
    /// Creates tangents with explicit incoming and outgoing slopes.
    #[must_use]
    pub const fn new(in_tangent: f64, out_tangent: f64) -> Self {
        Self {
            in_tangent,
            out_tangent,
        }
    }

    /// Creates smooth (unified) tangents with the same incoming and outgoing slope.
    #[must_use]
    pub const fn uniform(slope: f64) -> Self {
        Self {
            in_tangent: slope,
            out_tangent: slope,
        }
    }

    /// Returns `true` if both slopes are finite numbers.
    #[must_use]
    pub fn is_finite(self) -> bool {
        self.in_tangent.is_finite() && self.out_tangent.is_finite()
    }
}

/// A single keyframe sample on a dope-sheet track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Keyframe {
    /// Unique identifier for this keyframe.
    pub id: KeyframeId,
    /// Timestamp in seconds (non-negative).
    pub time: f64,
    /// Sampled scalar value.
    pub value: f64,
    /// Interpolation mode used from this keyframe to the next.
    pub interpolation: InterpolationMode,
    /// Tangent slopes used when interpolating cubically.
    pub tangents: CubicTangents,
    /// Whether this keyframe is currently selected in the editor view.
    pub selected: bool,
}

/// A single animated property track displayed as a row in the dope sheet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimelineTrack {
    /// Unique identifier for this track.
    pub id: TrackId,
    /// Human-readable label shown in the track header.
    pub name: String,
    /// Target property path (e.g. `"entity.transform.position.x"`).
    pub property_path: String,
    /// When `true`, this track is excluded from audible/active evaluation.
    pub muted: bool,
    /// When any track is soloed, only non-muted solo tracks are active.
    pub solo: bool,
    /// When `true`, keyframe mutations on this track are rejected.
    pub locked: bool,
    /// Whether the track row is collapsed in the dope sheet.
    pub collapsed: bool,
    /// Display color in RGBA8 format.
    pub color_rgba: [u8; 4],
    keyframes: Vec<Keyframe>,
}

impl TimelineTrack {
    /// Creates a new empty track with default flags and a neutral accent color.
    #[must_use]
    pub fn new(id: TrackId, name: impl Into<String>, property_path: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            property_path: property_path.into(),
            muted: false,
            solo: false,
            locked: false,
            collapsed: false,
            color_rgba: [100, 170, 255, 255],
            keyframes: Vec::new(),
        }
    }

    /// Returns all keyframes on this track in ascending time order.
    #[must_use]
    pub fn keyframes(&self) -> &[Keyframe] {
        &self.keyframes
    }

    /// Looks up a keyframe by ID.
    #[must_use]
    pub fn keyframe(&self, id: KeyframeId) -> Option<&Keyframe> {
        self.keyframes.iter().find(|k| k.id == id)
    }

    /// Looks up a mutable keyframe by ID.
    #[must_use]
    pub fn keyframe_mut(&mut self, id: KeyframeId) -> Option<&mut Keyframe> {
        self.keyframes.iter_mut().find(|k| k.id == id)
    }

    /// Finds the first keyframe whose timestamp is within `epsilon` of `time`.
    #[must_use]
    pub fn keyframe_at_time(&self, time: f64, epsilon: f64) -> Option<&Keyframe> {
        let eps = epsilon.max(0.0);
        self.keyframes.iter().find(|k| (k.time - time).abs() <= eps)
    }

    /// Sorts keyframes by ascending time, breaking ties by ascending ID.
    pub fn sort_keyframes(&mut self) {
        self.keyframes
            .sort_by(|a, b| a.time.total_cmp(&b.time).then_with(|| a.id.cmp(&b.id)));
    }

    /// Returns the timestamp of the last keyframe, or `0.0` if the track is empty.
    #[must_use]
    pub fn duration(&self) -> f64 {
        self.keyframes.last().map_or(0.0, |k| k.time)
    }

    /// Returns `(min_time, max_time)` across all keyframes, or `None` if empty.
    #[must_use]
    pub fn time_bounds(&self) -> Option<(f64, f64)> {
        let first = self.keyframes.first()?;
        let last = self.keyframes.last()?;
        Some((first.time, last.time))
    }

    /// Computes smooth Catmull-Rom-style tangents for all keyframes on the track.
    ///
    /// Endpoints receive flat (`0.0`) tangents; interior keyframes use the central
    /// finite difference between their immediate neighbors.
    pub fn compute_auto_tangents(&mut self) {
        let len = self.keyframes.len();
        if len == 0 {
            return;
        }
        if len == 1 {
            self.keyframes[0].tangents = CubicTangents::default();
            return;
        }

        let mut slopes = vec![0.0; len];
        for i in 1..len - 1 {
            let prev = &self.keyframes[i - 1];
            let next = &self.keyframes[i + 1];
            let dt = next.time - prev.time;
            slopes[i] = if dt.abs() > TIME_EPSILON {
                (next.value - prev.value) / dt
            } else {
                0.0
            };
        }

        for (kf, slope) in self.keyframes.iter_mut().zip(slopes) {
            kf.tangents = CubicTangents::uniform(slope);
        }
    }

    /// Evaluates the track's interpolated value at `time`.
    ///
    /// Returns `None` if the track has no keyframes or `time` is not finite.
    /// Times outside `[first, last]` clamp to the nearest boundary keyframe value.
    #[must_use]
    pub fn evaluate(&self, time: f64) -> Option<f64> {
        if !time.is_finite() || self.keyframes.is_empty() {
            return None;
        }

        let first = &self.keyframes[0];
        if time <= first.time {
            return Some(first.value);
        }

        let last = &self.keyframes[self.keyframes.len() - 1];
        if time >= last.time {
            return Some(last.value);
        }

        let upper_idx = self.keyframes.partition_point(|k| k.time <= time);
        let k0 = &self.keyframes[upper_idx - 1];
        let k1 = &self.keyframes[upper_idx];

        let dt = k1.time - k0.time;
        if dt <= TIME_EPSILON {
            return Some(k1.value);
        }

        let u = ((time - k0.time) / dt).clamp(0.0, 1.0);
        let value = match k0.interpolation {
            InterpolationMode::Step => k0.value,
            InterpolationMode::Linear => k0.value + (k1.value - k0.value) * u,
            InterpolationMode::Cubic => cubic_hermite(
                k0.value,
                k0.tangents.out_tangent,
                k1.value,
                k1.tangents.in_tangent,
                dt,
                u,
            ),
        };
        Some(value)
    }
}

/// Evaluates a cubic Hermite segment over `[0, dt]` at normalized parameter `u`.
#[must_use]
fn cubic_hermite(p0: f64, m0: f64, p1: f64, m1: f64, dt: f64, u: f64) -> f64 {
    let u2 = u * u;
    let u3 = u2 * u;
    let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
    let h10 = u3 - 2.0 * u2 + u;
    let h01 = -2.0 * u3 + 3.0 * u2;
    let h11 = u3 - u2;
    h00 * p0 + h10 * (m0 * dt) + h01 * p1 + h11 * (m1 * dt)
}

/// Playback loop region expressed in seconds.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LoopRange {
    /// Inclusive start timestamp in seconds.
    pub start: f64,
    /// Exclusive end timestamp in seconds.
    pub end: f64,
    /// Whether looping is currently enabled.
    pub enabled: bool,
}

impl Default for LoopRange {
    fn default() -> Self {
        Self {
            start: 0.0,
            end: 1.0,
            enabled: false,
        }
    }
}

impl LoopRange {
    /// Creates a new loop range, normalizing ordering if `end < start`.
    #[must_use]
    pub fn new(start: f64, end: f64, enabled: bool) -> Self {
        let s = if start.is_finite() {
            start.max(0.0)
        } else {
            0.0
        };
        let e = if end.is_finite() { end.max(0.0) } else { s };
        let (start, end) = if e < s { (e, s) } else { (s, e) };
        Self {
            start,
            end,
            enabled,
        }
    }

    /// Length of the loop range in seconds.
    #[must_use]
    pub fn length(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }

    /// Returns `true` if the range is finite and has strictly positive length.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.start.is_finite() && self.end.is_finite() && self.end > self.start + TIME_EPSILON
    }

    /// Returns `true` if `time` falls inside `[start, end]`.
    #[must_use]
    pub fn contains(&self, time: f64) -> bool {
        time.is_finite() && time >= self.start && time <= self.end
    }

    /// Wraps `time` into `[start, end)` when looping is enabled and the range is valid.
    #[must_use]
    pub fn wrap_time(&self, time: f64) -> f64 {
        if !self.enabled || !self.is_valid() || !time.is_finite() {
            return time;
        }
        let len = self.length();
        self.start + (time - self.start).rem_euclid(len)
    }
}

/// Configuration for quantizing timestamps to discrete frame boundaries.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SnapConfig {
    /// Whether automatic snap-to-frame is active during scrubbing and edits.
    pub enabled: bool,
    /// Timeline frame rate in frames per second (must be strictly positive).
    pub fps: f64,
}

impl Default for SnapConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            fps: DEFAULT_FPS,
        }
    }
}

impl SnapConfig {
    /// Creates a new snap configuration with the given frame rate and toggle state.
    #[must_use]
    pub fn new(fps: f64, enabled: bool) -> Self {
        let valid_fps = if fps.is_finite() && fps > 0.0 {
            fps
        } else {
            DEFAULT_FPS
        };
        Self {
            enabled,
            fps: valid_fps,
        }
    }

    /// Duration of a single frame in seconds.
    #[must_use]
    pub fn frame_duration(&self) -> f64 {
        if self.fps.is_finite() && self.fps > 0.0 {
            1.0 / self.fps
        } else {
            1.0 / DEFAULT_FPS
        }
    }

    /// Converts a timestamp in seconds to a fractional frame index.
    #[must_use]
    pub fn time_to_frame(&self, time: f64) -> f64 {
        time * self.fps
    }

    /// Converts a frame index to a timestamp in seconds.
    #[must_use]
    pub fn frame_to_time(&self, frame: f64) -> f64 {
        frame * self.frame_duration()
    }

    /// Quantizes `time` to the nearest frame if snapping is enabled.
    #[must_use]
    pub fn snap_time(&self, time: f64) -> f64 {
        if self.enabled {
            self.snap_time_force(time)
        } else {
            time
        }
    }

    /// Quantizes `time` to the nearest frame regardless of [`Self::enabled`].
    #[must_use]
    pub fn snap_time_force(&self, time: f64) -> f64 {
        if !time.is_finite() || !self.fps.is_finite() || self.fps <= 0.0 {
            return time;
        }
        (time * self.fps).round() / self.fps
    }
}

/// Horizontal pan/zoom state mapping between timeline seconds and screen pixels.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimelineViewport {
    /// Timestamp aligned to the left edge of the timeline area.
    pub start_time: f64,
    /// Horizontal scale in pixels per second.
    pub pixels_per_second: f64,
}

impl Default for TimelineViewport {
    fn default() -> Self {
        Self {
            start_time: 0.0,
            pixels_per_second: 100.0,
        }
    }
}

impl TimelineViewport {
    /// Minimum allowed horizontal zoom scale in pixels per second.
    pub const MIN_PIXELS_PER_SECOND: f64 = 1.0;
    /// Maximum allowed horizontal zoom scale in pixels per second.
    pub const MAX_PIXELS_PER_SECOND: f64 = 10_000.0;

    /// Converts a timestamp in seconds to a pixel offset relative to the viewport's left edge.
    #[must_use]
    pub fn time_to_x(&self, time: f64) -> f64 {
        (time - self.start_time) * self.pixels_per_second
    }

    /// Converts a pixel offset relative to the viewport's left edge back to seconds.
    #[must_use]
    pub fn x_to_time(&self, x: f64) -> f64 {
        self.start_time + x / self.pixels_per_second
    }

    /// Returns the visible `(start_time, end_time)` span for a viewport of width `width_px`.
    #[must_use]
    pub fn visible_range(&self, width_px: f64) -> (f64, f64) {
        let end = self.x_to_time(width_px.max(0.0));
        (self.start_time, end)
    }

    /// Pans the viewport horizontally by `delta_seconds`, clamping `start_time >= 0.0`.
    pub fn pan_by_seconds(&mut self, delta_seconds: f64) {
        if delta_seconds.is_finite() {
            self.start_time = (self.start_time + delta_seconds).max(0.0);
        }
    }

    /// Zooms the viewport by `factor` while keeping `anchor_time` stationary on screen.
    pub fn zoom_at(&mut self, anchor_time: f64, factor: f64) {
        if !anchor_time.is_finite() || !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let anchor_x = self.time_to_x(anchor_time);
        self.pixels_per_second = (self.pixels_per_second * factor)
            .clamp(Self::MIN_PIXELS_PER_SECOND, Self::MAX_PIXELS_PER_SECOND);
        self.start_time = (anchor_time - anchor_x / self.pixels_per_second).max(0.0);
    }
}

/// Transport state of the timeline playhead.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PlaybackState {
    /// Playhead is stopped.
    #[default]
    Stopped,
    /// Playhead advances automatically on each [`TimelineModel::advance`] call.
    Playing,
    /// Playhead is paused at its current position.
    Paused,
}

/// Errors returned by validated timeline mutation operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimelineError {
    /// No track exists with the requested ID.
    TrackNotFound(TrackId),
    /// No keyframe exists with the requested ID on the given track.
    KeyframeNotFound {
        track_id: TrackId,
        keyframe_id: KeyframeId,
    },
    /// Attempted to modify keyframes on a locked track.
    TrackLocked(TrackId),
    /// Supplied timestamp was NaN or infinite.
    InvalidTime,
    /// Supplied scalar value or tangent was NaN or infinite.
    InvalidValue,
    /// Supplied loop range was non-finite or had `end <= start`.
    InvalidLoopRange,
    /// Supplied frame rate was non-finite or non-positive.
    InvalidFps,
}

impl fmt::Display for TimelineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TrackNotFound(id) => write!(f, "timeline track {id} not found"),
            Self::KeyframeNotFound {
                track_id,
                keyframe_id,
            } => write!(f, "keyframe {keyframe_id} not found on track {track_id}"),
            Self::TrackLocked(id) => write!(f, "timeline track {id} is locked"),
            Self::InvalidTime => f.write_str("timestamp must be finite"),
            Self::InvalidValue => f.write_str("keyframe value or tangent must be finite"),
            Self::InvalidLoopRange => {
                f.write_str("loop range must be finite with end strictly greater than start")
            }
            Self::InvalidFps => f.write_str("frame rate must be finite and greater than zero"),
        }
    }
}

impl Error for TimelineError {}

/// Complete editor view-model for a dope-sheet timeline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimelineModel {
    next_track_id: TrackId,
    next_keyframe_id: KeyframeId,
    tracks: Vec<TimelineTrack>,
    /// Current playhead timestamp in seconds.
    pub playhead: f64,
    /// Total duration of the timeline in seconds.
    pub duration: f64,
    /// Current transport state.
    pub playback_state: PlaybackState,
    /// Playback speed multiplier (negative values play in reverse).
    pub playback_speed: f64,
    /// Optional loop region for playback.
    pub loop_range: LoopRange,
    /// Snap-to-frame settings.
    pub snap: SnapConfig,
    /// Horizontal pan/zoom viewport state.
    pub viewport: TimelineViewport,
}

impl Default for TimelineModel {
    fn default() -> Self {
        Self::new(5.0, DEFAULT_FPS)
    }
}

impl TimelineModel {
    /// Creates an empty timeline with the given duration (seconds) and frame rate (fps).
    #[must_use]
    pub fn new(duration: f64, fps: f64) -> Self {
        let valid_duration = if duration.is_finite() && duration > 0.0 {
            duration
        } else {
            1.0
        };
        let snap = SnapConfig::new(fps, true);
        Self {
            next_track_id: 1,
            next_keyframe_id: 1,
            tracks: Vec::new(),
            playhead: 0.0,
            duration: valid_duration,
            playback_state: PlaybackState::Stopped,
            playback_speed: 1.0,
            loop_range: LoopRange::new(0.0, valid_duration, false),
            snap,
            viewport: TimelineViewport::default(),
        }
    }

    // -------------------------------------------------------------------------
    // Track management
    // -------------------------------------------------------------------------

    /// Appends a new track and returns its assigned [`TrackId`].
    pub fn add_track(
        &mut self,
        name: impl Into<String>,
        property_path: impl Into<String>,
    ) -> TrackId {
        let id = self.next_track_id;
        self.next_track_id += 1;
        self.tracks
            .push(TimelineTrack::new(id, name, property_path));
        id
    }

    /// Removes a track by ID, returning it if found.
    pub fn remove_track(&mut self, track_id: TrackId) -> Option<TimelineTrack> {
        let idx = self.tracks.iter().position(|t| t.id == track_id)?;
        Some(self.tracks.remove(idx))
    }

    /// Returns all tracks in display order.
    #[must_use]
    pub fn tracks(&self) -> &[TimelineTrack] {
        &self.tracks
    }

    /// Looks up a track by ID.
    #[must_use]
    pub fn track(&self, track_id: TrackId) -> Option<&TimelineTrack> {
        self.tracks.iter().find(|t| t.id == track_id)
    }

    /// Looks up a mutable track by ID.
    #[must_use]
    pub fn track_mut(&mut self, track_id: TrackId) -> Option<&mut TimelineTrack> {
        self.tracks.iter_mut().find(|t| t.id == track_id)
    }

    /// Sets a track's muted flag.
    pub fn set_track_muted(&mut self, track_id: TrackId, muted: bool) -> Result<(), TimelineError> {
        let track = self
            .track_mut(track_id)
            .ok_or(TimelineError::TrackNotFound(track_id))?;
        track.muted = muted;
        Ok(())
    }

    /// Sets a track's solo flag.
    pub fn set_track_solo(&mut self, track_id: TrackId, solo: bool) -> Result<(), TimelineError> {
        let track = self
            .track_mut(track_id)
            .ok_or(TimelineError::TrackNotFound(track_id))?;
        track.solo = solo;
        Ok(())
    }

    /// Sets a track's locked flag.
    pub fn set_track_locked(
        &mut self,
        track_id: TrackId,
        locked: bool,
    ) -> Result<(), TimelineError> {
        let track = self
            .track_mut(track_id)
            .ok_or(TimelineError::TrackNotFound(track_id))?;
        track.locked = locked;
        Ok(())
    }

    /// Returns `true` if the specified track should contribute during evaluation.
    ///
    /// A muted track is never active. If any track has `solo == true`, only soloed
    /// non-muted tracks are active.
    #[must_use]
    pub fn is_track_audible(&self, track_id: TrackId) -> bool {
        let Some(track) = self.track(track_id) else {
            return false;
        };
        if track.muted {
            return false;
        }
        let any_solo = self.tracks.iter().any(|t| t.solo);
        !any_solo || track.solo
    }

    // -------------------------------------------------------------------------
    // Keyframe CRUD
    // -------------------------------------------------------------------------

    /// Inserts a new keyframe onto `track_id` and returns its assigned [`KeyframeId`].
    ///
    /// Timestamps are clamped to `>= 0.0` and snapped to the nearest frame if
    /// [`SnapConfig::enabled`] is `true`.
    pub fn insert_keyframe(
        &mut self,
        track_id: TrackId,
        time: f64,
        value: f64,
        interpolation: InterpolationMode,
    ) -> Result<KeyframeId, TimelineError> {
        if !time.is_finite() {
            return Err(TimelineError::InvalidTime);
        }
        if !value.is_finite() {
            return Err(TimelineError::InvalidValue);
        }
        let final_time = self.normalize_time(time);
        let id = self.next_keyframe_id;
        self.next_keyframe_id += 1;
        let track = self
            .track_mut(track_id)
            .ok_or(TimelineError::TrackNotFound(track_id))?;
        if track.locked {
            return Err(TimelineError::TrackLocked(track_id));
        }

        track.keyframes.push(Keyframe {
            id,
            time: final_time,
            value,
            interpolation,
            tangents: CubicTangents::default(),
            selected: false,
        });
        track.sort_keyframes();
        Ok(id)
    }

    /// Inserts a keyframe at `time`, or updates the existing keyframe at the same
    /// normalized timestamp within `TIME_EPSILON`.
    pub fn upsert_keyframe(
        &mut self,
        track_id: TrackId,
        time: f64,
        value: f64,
        interpolation: InterpolationMode,
    ) -> Result<KeyframeId, TimelineError> {
        if !time.is_finite() {
            return Err(TimelineError::InvalidTime);
        }
        if !value.is_finite() {
            return Err(TimelineError::InvalidValue);
        }
        let final_time = self.normalize_time(time);
        let id = self.next_keyframe_id;
        let track = self
            .track_mut(track_id)
            .ok_or(TimelineError::TrackNotFound(track_id))?;
        if track.locked {
            return Err(TimelineError::TrackLocked(track_id));
        }

        if let Some(existing) = track
            .keyframes
            .iter_mut()
            .find(|k| (k.time - final_time).abs() <= TIME_EPSILON)
        {
            existing.time = final_time;
            existing.value = value;
            existing.interpolation = interpolation;
            return Ok(existing.id);
        }

        track.keyframes.push(Keyframe {
            id,
            time: final_time,
            value,
            interpolation,
            tangents: CubicTangents::default(),
            selected: false,
        });
        track.sort_keyframes();
        self.next_keyframe_id += 1;
        Ok(id)
    }

    /// Moves a keyframe to a new timestamp and value, returning the final normalized timestamp.
    pub fn move_keyframe(
        &mut self,
        track_id: TrackId,
        keyframe_id: KeyframeId,
        new_time: f64,
        new_value: f64,
    ) -> Result<f64, TimelineError> {
        if !new_time.is_finite() {
            return Err(TimelineError::InvalidTime);
        }
        if !new_value.is_finite() {
            return Err(TimelineError::InvalidValue);
        }
        let final_time = self.normalize_time(new_time);
        let track = self
            .track_mut(track_id)
            .ok_or(TimelineError::TrackNotFound(track_id))?;
        if track.locked {
            return Err(TimelineError::TrackLocked(track_id));
        }
        let kf = track
            .keyframe_mut(keyframe_id)
            .ok_or(TimelineError::KeyframeNotFound {
                track_id,
                keyframe_id,
            })?;
        kf.time = final_time;
        kf.value = new_value;
        track.sort_keyframes();
        Ok(final_time)
    }

    /// Translates all selected keyframes on unlocked tracks by `(delta_time, delta_value)`.
    ///
    /// Returns the number of keyframes moved.
    pub fn move_selected_keyframes(&mut self, delta_time: f64, delta_value: f64) -> usize {
        if !delta_time.is_finite() || !delta_value.is_finite() {
            return 0;
        }
        let snap = self.snap;
        let mut moved = 0;
        for track in &mut self.tracks {
            if track.locked {
                continue;
            }
            let mut changed = false;
            for kf in &mut track.keyframes {
                if kf.selected {
                    let target_time = (kf.time + delta_time).max(0.0);
                    kf.time = snap.snap_time(target_time).max(0.0);
                    kf.value += delta_value;
                    moved += 1;
                    changed = true;
                }
            }
            if changed {
                track.sort_keyframes();
            }
        }
        moved
    }

    /// Deletes a single keyframe from a track, returning the removed keyframe.
    pub fn delete_keyframe(
        &mut self,
        track_id: TrackId,
        keyframe_id: KeyframeId,
    ) -> Result<Keyframe, TimelineError> {
        let track = self
            .track_mut(track_id)
            .ok_or(TimelineError::TrackNotFound(track_id))?;
        if track.locked {
            return Err(TimelineError::TrackLocked(track_id));
        }
        let idx = track
            .keyframes
            .iter()
            .position(|k| k.id == keyframe_id)
            .ok_or(TimelineError::KeyframeNotFound {
                track_id,
                keyframe_id,
            })?;
        Ok(track.keyframes.remove(idx))
    }

    /// Deletes all selected keyframes on unlocked tracks and returns how many were removed.
    pub fn delete_selected_keyframes(&mut self) -> usize {
        let mut removed = 0;
        for track in &mut self.tracks {
            if track.locked {
                continue;
            }
            let before = track.keyframes.len();
            track.keyframes.retain(|k| !k.selected);
            removed += before - track.keyframes.len();
        }
        removed
    }

    /// Updates a keyframe's interpolation mode.
    pub fn set_keyframe_interpolation(
        &mut self,
        track_id: TrackId,
        keyframe_id: KeyframeId,
        interpolation: InterpolationMode,
    ) -> Result<(), TimelineError> {
        let track = self
            .track_mut(track_id)
            .ok_or(TimelineError::TrackNotFound(track_id))?;
        if track.locked {
            return Err(TimelineError::TrackLocked(track_id));
        }
        let kf = track
            .keyframe_mut(keyframe_id)
            .ok_or(TimelineError::KeyframeNotFound {
                track_id,
                keyframe_id,
            })?;
        kf.interpolation = interpolation;
        Ok(())
    }

    /// Updates a keyframe's cubic Hermite tangents.
    pub fn set_keyframe_tangents(
        &mut self,
        track_id: TrackId,
        keyframe_id: KeyframeId,
        tangents: CubicTangents,
    ) -> Result<(), TimelineError> {
        if !tangents.is_finite() {
            return Err(TimelineError::InvalidValue);
        }
        let track = self
            .track_mut(track_id)
            .ok_or(TimelineError::TrackNotFound(track_id))?;
        if track.locked {
            return Err(TimelineError::TrackLocked(track_id));
        }
        let kf = track
            .keyframe_mut(keyframe_id)
            .ok_or(TimelineError::KeyframeNotFound {
                track_id,
                keyframe_id,
            })?;
        kf.tangents = tangents;
        Ok(())
    }

    /// Returns the total number of keyframes across all tracks.
    #[must_use]
    pub fn keyframe_count(&self) -> usize {
        self.tracks.iter().map(|t| t.keyframes.len()).sum()
    }

    // -------------------------------------------------------------------------
    // Selection
    // -------------------------------------------------------------------------

    /// Selects a keyframe, optionally preserving existing selection when `additive` is `true`.
    pub fn select_keyframe(
        &mut self,
        track_id: TrackId,
        keyframe_id: KeyframeId,
        additive: bool,
    ) -> Result<(), TimelineError> {
        // Validate target exists before clearing existing selection.
        let track = self
            .track(track_id)
            .ok_or(TimelineError::TrackNotFound(track_id))?;
        if track.keyframe(keyframe_id).is_none() {
            return Err(TimelineError::KeyframeNotFound {
                track_id,
                keyframe_id,
            });
        }

        if !additive {
            self.clear_selection();
        }
        if let Some(kf) = self
            .track_mut(track_id)
            .and_then(|t| t.keyframe_mut(keyframe_id))
        {
            kf.selected = true;
        }
        Ok(())
    }

    /// Box-selects keyframes within `[start_time, end_time]`, optionally restricted to one track.
    pub fn select_keyframes_in_range(
        &mut self,
        track_id: Option<TrackId>,
        start_time: f64,
        end_time: f64,
        additive: bool,
    ) {
        if !start_time.is_finite() || !end_time.is_finite() {
            return;
        }
        let (min_t, max_t) = if end_time < start_time {
            (end_time, start_time)
        } else {
            (start_time, end_time)
        };
        if !additive {
            self.clear_selection();
        }
        for track in &mut self.tracks {
            if track_id.is_some_and(|id| id != track.id) {
                continue;
            }
            for kf in &mut track.keyframes {
                if kf.time >= min_t && kf.time <= max_t {
                    kf.selected = true;
                }
            }
        }
    }

    /// Deselects all keyframes on all tracks.
    pub fn clear_selection(&mut self) {
        for track in &mut self.tracks {
            for kf in &mut track.keyframes {
                kf.selected = false;
            }
        }
    }

    /// Returns `(track_id, keyframe_id)` pairs for every currently selected keyframe.
    #[must_use]
    pub fn selected_keyframes(&self) -> Vec<(TrackId, KeyframeId)> {
        let mut out = Vec::new();
        for track in &self.tracks {
            for kf in &track.keyframes {
                if kf.selected {
                    out.push((track.id, kf.id));
                }
            }
        }
        out
    }

    // -------------------------------------------------------------------------
    // Scrubbing, playback, loop range & snap
    // -------------------------------------------------------------------------

    /// Moves the playhead to `time`, clamping to `[0.0, duration]` and applying snap-to-frame.
    ///
    /// Returns the resulting playhead timestamp.
    pub fn scrub_to(&mut self, time: f64) -> f64 {
        if !time.is_finite() {
            return self.playhead;
        }
        let snapped = self.snap.snap_time(time);
        self.playhead = snapped.clamp(0.0, self.duration);
        self.playhead
    }

    /// Steps the playhead forward or backward by `frames` discrete frame intervals.
    ///
    /// Returns the resulting playhead timestamp.
    pub fn step_frames(&mut self, frames: i64) -> f64 {
        let current_frame = self.snap.time_to_frame(self.playhead).round();
        let target_time = self.snap.frame_to_time(current_frame + frames as f64);
        self.playhead = target_time.clamp(0.0, self.duration);
        self.playhead
    }

    /// Begins playback from the current playhead position.
    pub fn play(&mut self) {
        self.playback_state = PlaybackState::Playing;
    }

    /// Pauses playback at the current playhead position.
    pub fn pause(&mut self) {
        self.playback_state = PlaybackState::Paused;
    }

    /// Stops playback and rewinds to the loop start (if enabled) or `0.0`.
    pub fn stop(&mut self) {
        self.playback_state = PlaybackState::Stopped;
        self.playhead = if self.loop_range.enabled && self.loop_range.is_valid() {
            self.loop_range.start.clamp(0.0, self.duration)
        } else {
            0.0
        };
    }

    /// Advances playback by `dt` seconds when [`PlaybackState::Playing`].
    ///
    /// Respects `playback_speed` and wraps within `loop_range` when enabled and valid.
    /// Without looping, clamps to `[0.0, duration]` and stops at the boundary.
    /// Returns the updated playhead timestamp.
    pub fn advance(&mut self, dt: f64) -> f64 {
        if self.playback_state != PlaybackState::Playing
            || !dt.is_finite()
            || !self.playback_speed.is_finite()
        {
            return self.playhead;
        }

        let next = self.playhead + dt * self.playback_speed;
        if self.loop_range.enabled && self.loop_range.is_valid() {
            self.playhead = self.loop_range.wrap_time(next).clamp(0.0, self.duration);
        } else if next >= self.duration {
            self.playhead = self.duration;
            self.playback_state = PlaybackState::Stopped;
        } else if next <= 0.0 {
            self.playhead = 0.0;
            self.playback_state = PlaybackState::Stopped;
        } else {
            self.playhead = next;
        }
        self.playhead
    }

    /// Configures the loop range and validates that `end > start` and both are finite.
    pub fn set_loop_range(
        &mut self,
        start: f64,
        end: f64,
        enabled: bool,
    ) -> Result<(), TimelineError> {
        if !start.is_finite() || !end.is_finite() || start < 0.0 || end <= start + TIME_EPSILON {
            return Err(TimelineError::InvalidLoopRange);
        }
        self.loop_range = LoopRange {
            start,
            end,
            enabled,
        };
        Ok(())
    }

    /// Toggles loop playback without changing the loop bounds.
    pub fn set_loop_enabled(&mut self, enabled: bool) {
        self.loop_range.enabled = enabled;
    }

    /// Updates the timeline frame rate used for snap-to-frame quantization.
    pub fn set_fps(&mut self, fps: f64) -> Result<(), TimelineError> {
        if !fps.is_finite() || fps <= 0.0 {
            return Err(TimelineError::InvalidFps);
        }
        self.snap.fps = fps;
        Ok(())
    }

    /// Enables or disables automatic snap-to-frame quantization.
    pub fn set_snap_enabled(&mut self, enabled: bool) {
        self.snap.enabled = enabled;
    }

    /// Expands or shrinks `duration` to match the furthest keyframe across all tracks.
    ///
    /// Leaves `duration` unchanged if there are no keyframes.
    pub fn fit_duration_to_content(&mut self) {
        let max_time = self
            .tracks
            .iter()
            .map(TimelineTrack::duration)
            .fold(0.0_f64, f64::max);
        if max_time > 0.0 {
            self.duration = max_time;
            self.playhead = self.playhead.clamp(0.0, self.duration);
        }
    }

    // -------------------------------------------------------------------------
    // Evaluation
    // -------------------------------------------------------------------------

    /// Evaluates a single track at `time`, ignoring mute/solo flags.
    #[must_use]
    pub fn evaluate_track(&self, track_id: TrackId, time: f64) -> Option<f64> {
        self.track(track_id)?.evaluate(time)
    }

    /// Evaluates all audible tracks at the current playhead timestamp.
    #[must_use]
    pub fn evaluate_at_playhead(&self) -> BTreeMap<TrackId, f64> {
        let mut results = BTreeMap::new();
        for track in &self.tracks {
            if !self.is_track_audible(track.id) {
                continue;
            }
            if let Some(value) = track.evaluate(self.playhead) {
                results.insert(track.id, value);
            }
        }
        results
    }

    /// Clamps a timestamp to `>= 0.0` and snaps it to a frame boundary when enabled.
    #[must_use]
    fn normalize_time(&self, time: f64) -> f64 {
        self.snap.snap_time(time.max(0.0)).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-5;

    fn approx_eq(a: f64, b: f64) -> bool {
        (a - b).abs() < EPS
    }

    #[test]
    fn insert_sort_move_delete_keyframes() {
        let mut tl = TimelineModel::new(4.0, 60.0);
        tl.set_snap_enabled(false);
        let track = tl.add_track("Pos X", "transform.position.x");

        let k_end = tl
            .insert_keyframe(track, 2.0, 10.0, InterpolationMode::Linear)
            .expect("insert end");
        let k_start = tl
            .insert_keyframe(track, 0.0, 0.0, InterpolationMode::Linear)
            .expect("insert start");
        let k_mid = tl
            .insert_keyframe(track, 1.0, 5.0, InterpolationMode::Linear)
            .expect("insert mid");

        let kfs = tl.track(track).expect("track").keyframes();
        assert_eq!(kfs.len(), 3);
        assert_eq!(kfs[0].id, k_start);
        assert_eq!(kfs[1].id, k_mid);
        assert_eq!(kfs[2].id, k_end);

        // Move mid keyframe past end and verify re-sorting.
        let moved_time = tl
            .move_keyframe(track, k_mid, 3.0, 15.0)
            .expect("move keyframe");
        assert!(approx_eq(moved_time, 3.0));
        let kfs = tl.track(track).expect("track").keyframes();
        assert_eq!(kfs[2].id, k_mid);
        assert!(approx_eq(kfs[2].value, 15.0));

        // Delete middle (originally end) keyframe.
        let deleted = tl.delete_keyframe(track, k_end).expect("delete");
        assert_eq!(deleted.id, k_end);
        assert_eq!(tl.keyframe_count(), 2);
    }

    #[test]
    fn upsert_replaces_existing_at_same_timestamp() {
        let mut tl = TimelineModel::new(2.0, 30.0);
        let track = tl.add_track("Opacity", "sprite.opacity");

        let id1 = tl
            .upsert_keyframe(track, 1.0, 0.25, InterpolationMode::Linear)
            .expect("insert");
        let id2 = tl
            .upsert_keyframe(track, 1.0, 0.75, InterpolationMode::Step)
            .expect("update");

        assert_eq!(id1, id2);
        assert_eq!(tl.keyframe_count(), 1);
        let kf = tl.track(track).expect("track").keyframe(id1).expect("kf");
        assert!(approx_eq(kf.value, 0.75));
        assert_eq!(kf.interpolation, InterpolationMode::Step);
    }

    #[test]
    fn locked_track_rejects_mutations() {
        let mut tl = TimelineModel::new(2.0, 60.0);
        let track = tl.add_track("Scale", "transform.scale.x");
        let kf = tl
            .insert_keyframe(track, 0.0, 1.0, InterpolationMode::Linear)
            .expect("insert");
        tl.set_track_locked(track, true).expect("lock");

        assert_eq!(
            tl.insert_keyframe(track, 1.0, 2.0, InterpolationMode::Linear),
            Err(TimelineError::TrackLocked(track))
        );
        assert_eq!(
            tl.move_keyframe(track, kf, 0.5, 1.5),
            Err(TimelineError::TrackLocked(track))
        );
        assert_eq!(
            tl.delete_keyframe(track, kf),
            Err(TimelineError::TrackLocked(track))
        );
        assert_eq!(
            tl.set_keyframe_interpolation(track, kf, InterpolationMode::Cubic),
            Err(TimelineError::TrackLocked(track))
        );
        assert_eq!(
            tl.set_keyframe_tangents(track, kf, CubicTangents::uniform(1.0)),
            Err(TimelineError::TrackLocked(track))
        );
    }

    #[test]
    fn linear_and_step_interpolation_and_clamping() {
        let mut tl = TimelineModel::new(3.0, 60.0);
        tl.set_snap_enabled(false);
        let track = tl.add_track("Val", "prop.val");
        tl.insert_keyframe(track, 1.0, 10.0, InterpolationMode::Linear)
            .expect("k0");
        tl.insert_keyframe(track, 2.0, 20.0, InterpolationMode::Step)
            .expect("k1");
        tl.insert_keyframe(track, 3.0, 40.0, InterpolationMode::Linear)
            .expect("k2");

        // Clamped outside range.
        assert!(approx_eq(tl.evaluate_track(track, 0.0).expect("v"), 10.0));
        assert!(approx_eq(tl.evaluate_track(track, 5.0).expect("v"), 40.0));

        // Linear segment [1.0, 2.0].
        assert!(approx_eq(tl.evaluate_track(track, 1.25).expect("v"), 12.5));
        assert!(approx_eq(tl.evaluate_track(track, 1.5).expect("v"), 15.0));

        // Step segment [2.0, 3.0].
        assert!(approx_eq(tl.evaluate_track(track, 2.99).expect("v"), 20.0));
        assert!(approx_eq(tl.evaluate_track(track, 3.0).expect("v"), 40.0));
    }

    #[test]
    fn cubic_hermite_interpolation_matches_expected_curve() {
        let mut tl = TimelineModel::new(2.0, 60.0);
        tl.set_snap_enabled(false);
        let track = tl.add_track("Curve", "prop.curve");

        let k0 = tl
            .insert_keyframe(track, 0.0, 0.0, InterpolationMode::Cubic)
            .expect("k0");
        let k1 = tl
            .insert_keyframe(track, 1.0, 1.0, InterpolationMode::Cubic)
            .expect("k1");

        // Zero tangents produce smoothstep: 3u^2 - 2u^3.
        tl.set_keyframe_tangents(track, k0, CubicTangents::uniform(0.0))
            .expect("t0");
        tl.set_keyframe_tangents(track, k1, CubicTangents::uniform(0.0))
            .expect("t1");
        assert!(approx_eq(tl.evaluate_track(track, 0.0).expect("v"), 0.0));
        assert!(approx_eq(
            tl.evaluate_track(track, 0.25).expect("v"),
            0.15625
        ));
        assert!(approx_eq(tl.evaluate_track(track, 0.5).expect("v"), 0.5));
        assert!(approx_eq(
            tl.evaluate_track(track, 0.75).expect("v"),
            0.84375
        ));
        assert!(approx_eq(tl.evaluate_track(track, 1.0).expect("v"), 1.0));

        // Unit slopes along a line from (0,0) to (1,1) reproduce linear motion exactly.
        tl.set_keyframe_tangents(track, k0, CubicTangents::uniform(1.0))
            .expect("t0");
        tl.set_keyframe_tangents(track, k1, CubicTangents::uniform(1.0))
            .expect("t1");
        assert!(approx_eq(tl.evaluate_track(track, 0.25).expect("v"), 0.25));
        assert!(approx_eq(tl.evaluate_track(track, 0.75).expect("v"), 0.75));
    }

    #[test]
    fn compute_auto_tangents_smooths_interior_points() {
        let mut tl = TimelineModel::new(2.0, 60.0);
        tl.set_snap_enabled(false);
        let track = tl.add_track("Auto", "prop.auto");
        let k0 = tl
            .insert_keyframe(track, 0.0, 0.0, InterpolationMode::Cubic)
            .expect("k0");
        let k1 = tl
            .insert_keyframe(track, 1.0, 2.0, InterpolationMode::Cubic)
            .expect("k1");
        let k2 = tl
            .insert_keyframe(track, 2.0, 4.0, InterpolationMode::Cubic)
            .expect("k2");

        tl.track_mut(track).expect("track").compute_auto_tangents();
        let tr = tl.track(track).expect("track");
        assert!(approx_eq(
            tr.keyframe(k0).expect("k0").tangents.out_tangent,
            0.0
        ));
        assert!(approx_eq(
            tr.keyframe(k1).expect("k1").tangents.in_tangent,
            2.0
        ));
        assert!(approx_eq(
            tr.keyframe(k1).expect("k1").tangents.out_tangent,
            2.0
        ));
        assert!(approx_eq(
            tr.keyframe(k2).expect("k2").tangents.in_tangent,
            0.0
        ));
    }

    #[test]
    fn snap_to_frame_quantizes_scrub_and_insert() {
        let mut tl = TimelineModel::new(2.0, 30.0);
        let track = tl.add_track("Snap", "prop.snap");

        // 0.04s is closest to frame 1 (1/30 = 0.033333...)
        let id = tl
            .insert_keyframe(track, 0.04, 5.0, InterpolationMode::Linear)
            .expect("insert");
        let kf = tl.track(track).expect("track").keyframe(id).expect("kf");
        assert!(approx_eq(kf.time, 1.0 / 30.0));

        // Scrubbing snaps and clamps.
        let p = tl.scrub_to(0.11); // closest to frame 3 (0.10s)
        assert!(approx_eq(p, 0.1));
        assert!(approx_eq(tl.scrub_to(99.0), 2.0));
        assert!(approx_eq(tl.scrub_to(-5.0), 0.0));

        // Stepping discrete frames.
        assert!(approx_eq(tl.step_frames(15), 0.5));
        assert!(approx_eq(tl.step_frames(-5), 10.0 / 30.0));

        // Disable snap for free scrubbing.
        tl.set_snap_enabled(false);
        assert!(approx_eq(tl.scrub_to(0.1234), 0.1234));
    }

    #[test]
    fn loop_range_wraps_playback_forward_and_backward() {
        let mut tl = TimelineModel::new(4.0, 60.0);
        tl.set_snap_enabled(false);
        tl.set_loop_range(1.0, 3.0, true).expect("loop range");

        tl.scrub_to(2.5);
        tl.play();
        let t = tl.advance(0.75); // 2.5 + 0.75 = 3.25 -> wraps to 1.25
        assert!(approx_eq(t, 1.25));
        assert_eq!(tl.playback_state, PlaybackState::Playing);

        // Reverse playback wraps from below start to end.
        tl.playback_speed = -1.0;
        let t_rev = tl.advance(0.5); // 1.25 - 0.5 = 0.75 -> wraps to 2.75
        assert!(approx_eq(t_rev, 2.75));

        // Stop rewinds to loop start when enabled.
        tl.stop();
        assert_eq!(tl.playback_state, PlaybackState::Stopped);
        assert!(approx_eq(tl.playhead, 1.0));

        // Without looping, reaching the end stops playback and clamps.
        tl.set_loop_enabled(false);
        tl.playback_speed = 1.0;
        tl.scrub_to(3.8);
        tl.play();
        assert!(approx_eq(tl.advance(1.0), 4.0));
        assert_eq!(tl.playback_state, PlaybackState::Stopped);
    }

    #[test]
    fn invalid_loop_range_and_fps_are_rejected() {
        let mut tl = TimelineModel::new(2.0, 60.0);
        assert_eq!(
            tl.set_loop_range(2.0, 1.0, true),
            Err(TimelineError::InvalidLoopRange)
        );
        assert_eq!(
            tl.set_loop_range(1.0, 1.0, true),
            Err(TimelineError::InvalidLoopRange)
        );
        assert_eq!(
            tl.set_loop_range(-0.5, 1.0, true),
            Err(TimelineError::InvalidLoopRange)
        );
        assert_eq!(tl.set_fps(0.0), Err(TimelineError::InvalidFps));
        assert_eq!(tl.set_fps(-24.0), Err(TimelineError::InvalidFps));
        assert_eq!(tl.set_fps(f64::NAN), Err(TimelineError::InvalidFps));
    }

    #[test]
    fn selection_move_and_delete_selected() {
        let mut tl = TimelineModel::new(5.0, 60.0);
        tl.set_snap_enabled(false);
        let t1 = tl.add_track("A", "a");
        let t2 = tl.add_track("B", "b");

        let a1 = tl
            .insert_keyframe(t1, 0.5, 1.0, InterpolationMode::Linear)
            .expect("a1");
        let a2 = tl
            .insert_keyframe(t1, 2.5, 2.0, InterpolationMode::Linear)
            .expect("a2");
        let b1 = tl
            .insert_keyframe(t2, 1.0, 10.0, InterpolationMode::Linear)
            .expect("b1");

        tl.select_keyframes_in_range(None, 0.0, 1.5, false);
        let selected = tl.selected_keyframes();
        assert_eq!(selected, vec![(t1, a1), (t2, b1)]);

        assert_eq!(tl.move_selected_keyframes(0.5, 2.0), 2);
        assert!(approx_eq(
            tl.track(t1).expect("t1").keyframe(a1).expect("a1").time,
            1.0
        ));
        assert!(approx_eq(
            tl.track(t2).expect("t2").keyframe(b1).expect("b1").value,
            12.0
        ));

        assert_eq!(tl.delete_selected_keyframes(), 2);
        assert_eq!(tl.keyframe_count(), 1);
        assert!(tl.track(t1).expect("t1").keyframe(a2).is_some());
    }

    #[test]
    fn mute_and_solo_filter_playhead_evaluation() {
        let mut tl = TimelineModel::new(2.0, 60.0);
        tl.set_snap_enabled(false);
        let a = tl.add_track("A", "a");
        let b = tl.add_track("B", "b");
        let c = tl.add_track("C", "c");

        tl.insert_keyframe(a, 0.0, 1.0, InterpolationMode::Linear)
            .expect("a");
        tl.insert_keyframe(b, 0.0, 2.0, InterpolationMode::Linear)
            .expect("b");
        tl.insert_keyframe(c, 0.0, 3.0, InterpolationMode::Linear)
            .expect("c");

        tl.set_track_muted(b, true).expect("mute b");
        let eval = tl.evaluate_at_playhead();
        assert_eq!(eval.len(), 2);
        assert!(eval.contains_key(&a));
        assert!(eval.contains_key(&c));

        tl.set_track_solo(c, true).expect("solo c");
        let eval_solo = tl.evaluate_at_playhead();
        assert_eq!(eval_solo.len(), 1);
        assert_eq!(eval_solo.get(&c).copied(), Some(3.0));
    }

    #[test]
    fn viewport_coordinate_mapping_and_zoom() {
        let mut vp = TimelineViewport::default();
        assert!(approx_eq(vp.time_to_x(1.5), 150.0));
        assert!(approx_eq(vp.x_to_time(250.0), 2.5));
        assert_eq!(vp.visible_range(500.0), (0.0, 5.0));

        let anchor_time = 2.0;
        let anchor_x_before = vp.time_to_x(anchor_time);
        vp.zoom_at(anchor_time, 2.0);
        let anchor_x_after = vp.time_to_x(anchor_time);
        assert!(approx_eq(anchor_x_before, anchor_x_after));
        assert!(approx_eq(vp.pixels_per_second, 200.0));

        vp.pan_by_seconds(-10.0);
        assert!(approx_eq(vp.start_time, 0.0));
    }

    #[test]
    fn serde_round_trip_preserves_model_state() {
        let mut tl = TimelineModel::new(3.0, 24.0);
        let track = tl.add_track("Rot Z", "transform.rotation.z");
        let k0 = tl
            .insert_keyframe(track, 0.0, 0.0, InterpolationMode::Cubic)
            .expect("k0");
        tl.set_keyframe_tangents(track, k0, CubicTangents::new(0.5, 1.5))
            .expect("tangents");
        tl.set_loop_range(0.5, 2.5, true).expect("loop");
        tl.scrub_to(1.0);

        let json = serde_json::to_string(&tl).expect("serialize");
        let restored: TimelineModel = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(tl, restored);
    }
}
